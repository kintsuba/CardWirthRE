"""Transfer old and new skill cards through inn and camp without losing ownership."""
import json, tempfile
from pathlib import Path
from engine_test_client import engine_requests
from inn_management import inn_requests
from skill_roundtrip import NAME, skill_wid, create_use_fixture, create_classic_use_fixture, CHOOSE
from next_combat_cards import write_classic_skill_fixture, verify_classic_skill_fixture, verify_classic_battle_skill_learning


def run(root):
    classic = write_classic_skill_fixture(root / "classic")
    raw = (classic.parent / "Skill1.wid").read_bytes()
    def binary(data, name=NAME, learned=True):
        return dict(id=1,name=name,origin=str(root),next_wid=list(data),learned=learned)
    legacy_classic = binary(raw)
    legacy_next = binary(skill_wid(root.name))
    locked_next = binary(skill_wid(root.name)[:-1]+b"\0")
    legacy_wsn = dict(id=2,name="旧WSN技能",origin=str(root),next_wid=[],learned=True,
        wsn=dict(image=[],xml='<SkillCard dataVersion="4"><Property><Id>2</Id><Name>旧WSN技能</Name><Level>1</Level><Premium>Normal</Premium></Property></SkillCard>'))
    def member(name, skills, level=1): return dict(name=name,level=level,coupons={},skills=skills)
    def save(path, members, bag=()):
        path.write_text(json.dumps(dict(format="reiwa-cardwirth-inn",version=8,name="技能確認の宿",party=dict(money=0,members=members,backpack=list(bag)),shared_money=0,storage=[]),ensure_ascii=False),encoding="utf8")
    path=root/"legacy.json";save(path,[member("剣士",[legacy_classic, legacy_next,legacy_wsn,locked_next]),member("魔術師",[],6)])
    q=inn_requests(path);original=path.read_bytes()
    view=q("inn_inventory")["result"];assert path.read_bytes()==original
    assert [c["movable"] for c in view["pockets"][0]]==[True,True,True,False],view
    def move(v,source,slot,index): return q("inn_move_card",revision=v["revision"],source=source,member_slot=slot,kind="skill",card_index=index)
    assert "error" in move(view,"member",0,3);assert path.read_bytes()==original
    v=move(view,"member",0,0)["result"]
    assert "error" in move(view,"backpack",1,0)
    stored=json.loads(path.read_bytes())["party"]["backpack"][0];assert not stored.get("learned") and stored["next_wid"]==list(raw)
    v=q("inn_move_storage_cards",revision=v["revision"],source="backpack",moves=[dict(kind="skill",card_index=0,quantity=1)])["result"]
    assert len(v["storage"])==1 and not v["backpack"]
    v=q("inn_move_storage_cards",revision=v["revision"],source="storage",moves=[dict(kind="skill",card_index=0,quantity=1)])["result"]
    v=move(v,"backpack",1,0)["result"]
    assert q("inn_inventory")["result"]==v and len(v["pockets"][1])==1 and len(v["pockets"][0])==3
    v=move(v,"member",0,1)["result"];v=move(v,"backpack",1,0)["result"]
    assert v["pockets"][1][1]["name"]=="旧WSN技能"
    # A normal, unmarked overfull save is not accepted; legacy flags allow only
    # the old owners to remain over capacity, not a new addition.
    other=root/"overflow.json";save(other,[member("A",[legacy_next]*4),member("B",[])],[dict(legacy_next,kind="next_skill",learned=False)])
    q2=inn_requests(other);v=q2("inn_inventory")["result"];before=other.read_bytes()
    assert "error" in q2("inn_move_card",revision=v["revision"],source="backpack",member_slot=0,kind="skill",card_index=0)
    assert other.read_bytes()==before
    v=q2("inn_move_card",revision=v["revision"],source="member",member_slot=0,kind="skill",card_index=0)["result"]
    assert len(v["pockets"][0])==3
    bad=root/"bad.json";save(bad,[member("A",[dict(legacy_next,learned=False)]*4)]);assert "error" in inn_requests(bad)("inn_inventory")
    # Camp movement uses the original return count only within one organization;
    # an unused backpack skill and a new recipient start at zero.
    for summary in (create_classic_use_fixture(root), create_use_fixture(root)):
        camp=root/(summary.parent.name+".json");save(camp,[member("A",[legacy_next],2),member("B",[],6)],[dict(legacy_next,kind="next_skill",learned=False)])
        start=dict(command="start",path=str(summary),inn_path=str(camp))
        use=dict(command="use_skill",member_slot=0,skill_index=0)
        prefix=[start,CHOOSE,use]
        if summary.parent.name.startswith("NEXT"):prefix.append(dict(command="open_camp"))
        unequip=dict(command="unequip_skill",member_slot=0,skill_index=0,camp_skill_transfer=True)
        equip=dict(command="equip_skill",member_slot=0,backpack_index=1,camp_skill_transfer=True)
        finish=dict(command="finish_skill_moves")
        requests=prefix+[dict(command="adventure_inventory"),unequip,dict(equip,member_slot=1),dict(unequip,member_slot=1),equip,unequip,finish,equip,dict(equip,backpack_index=0),dict(command="adventure_inventory")]
        replies=engine_requests(*requests)[len(prefix):]
        assert all("result" in r for r in replies),replies
        views=[r["result"] for r in replies]
        assert views[0]["supports_skill_moves"] and views[0]["pockets"][0][0]["movable"]
        assert views[2]["skill_members"][1]["skills"][0]["remaining_uses"]==0
        assert views[4]["skill_members"][0]["skills"][0]["remaining_uses"]==6
        assert views[7]["skill_members"][0]["skills"][0]["remaining_uses"]==0
        assert views[8]["skill_members"][0]["skills"][1]["remaining_uses"]==0
    # Py-Reboot scope rules: combined/field grants go to the shared bag,
    # while a selected recipient receives only as many as their pocket permits.
    from zipfile import ZipFile
    from wsn_environment import summary as wsn_summary, area as wsn_area, event as wsn_event
    for scope in ("Backpack", "PartyAndBackpack", "Field", "Selected"):
        scenario=root/(scope+".wsn")
        with ZipFile(scenario,"w") as z:
            z.writestr("Summary.xml",wsn_summary())
            z.writestr("Area/01.xml",wsn_area(1,opening=wsn_event(1,f'<Get type="Skill" id="1" number="4" targets="{scope}"/>')))
            z.writestr("SkillCard/01.xml",'<SkillCard><Property><Id>1</Id><Name>範囲技能</Name><Level>1</Level><Premium>Normal</Premium></Property></SkillCard>')
        state=root/(scope+".json");save(state,[member("A",[])] if scope=="Selected" else [member("A",[]),member("B",[])])
        start=dict(command="start",path=str(scenario),inn_path=str(state))
        replies=engine_requests(start,dict(command="adventure_inventory"))
        assert all("result" in r for r in replies),replies
        inv=replies[1]["result"]
        expected=1 if scope=="Selected" else 4
        assert len(inv["backpack"])==expected and sum(map(len,inv["pockets"]))==4-expected, (scope,inv)
        if scope=="Selected":
            owner=next(i for i,pocket in enumerate(inv["pockets"]) if pocket)
            remove=dict(command="unequip_skill",member_slot=owner,skill_index=0,camp_skill_transfer=True)
            equip=dict(command="equip_skill",member_slot=owner,backpack_index=1,camp_skill_transfer=True)
            r=engine_requests(start,remove,dict(command="finish_skill_moves"),dict(command="suspend"))
            assert all("result" in v for v in r),r
            r=engine_requests(dict(command="resume",inn_path=str(state)),equip,dict(command="adventure_inventory"))
            assert all("result" in v for v in r),r
            assert r[2]["result"]["pockets"][owner][-1]["remaining_uses"]==0 and len(r[2]["result"]["backpack"])==1,r
    verify_classic_skill_fixture(classic)
    verify_classic_battle_skill_learning(root / "battle")

if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as d:run(Path(d).resolve())
    print("PASS transferable skills, legacy save, storage, camp, Classic grants")
