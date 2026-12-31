"""Normal returns grow and heal a saved party exactly once, preserving original slots."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile
from xml.etree import ElementTree as ET

from coupon_roundtrip import write_summary, write_next_area, next_node, next_message, write_classic_area, CHOOSE
from dialogue import node, message
from wsn_common_functions import fixture
from engine_test_client import engine_requests


def ok(reply):
    assert "result" in reply, reply
    return reply["result"]


def req(inn, command, **args):
    return ok(engine_requests(dict(command=command, inn_path=str(inn), **args))[0])


def write_inn(path, points, *, level=1, origin=None, ep=0, limit=10, stopped=False,
              stats=True, other=()):
    titles = {"経験": points + 1, "負点": -1, "：除外": 10000, "＠ＥＰ": ep,
              "＠本来の上限":limit}
    if origin is not None:
        titles["＠レベル原点"] = origin
    member = dict(name="同名", level=level, coupons=titles)
    if stats:
        member["aptitudes"] = dict(physical=[6]*6, mental=[0]*5)
    payload = dict(format="reiwa-cardwirth-inn", version=14 if stopped else 7,
                   name="成長の宿", party=dict(money=0, backpack=[], members=[member, *other]))
    if stopped:
        payload["party"]["levelup_suspended"] = True
    path.write_text(json.dumps(payload, ensure_ascii=False), encoding="utf8")


def read_first(path):
    return json.loads(path.read_bytes())["party"]["members"][0]


def scenario_paths(root):
    result = {}
    for complete in (False, True):
        classic = root / f"Classic-{complete}"
        write_summary(classic, 40000, "帰宿")
        write_classic_area(classic, node(3, "", [], bytes([complete])))
        next_ = root / f"NEXT-{complete}"
        write_summary(next_, 70000, "帰宿")
        write_next_area(next_, next_node(3, payload=bytes([complete])))
        wsn = root / f"WSN-{complete}.wsn"
        fixture(wsn, f'<End complete="{complete}"/>')
        result[complete] = [classic / "Summary.wsm", next_ / "Summary.wsm", wsn]
    return result


def finish(inn, scenario):
    return req(inn, "start", path=str(scenario), numeric_display="numeric")


def check_adjusted_pockets(root):
    from next_combat_cards import classic_combat_card, life_motion
    inn = root / "pockets.json"
    write_inn(inn, 6, level=3, origin=3)
    data = json.loads(inn.read_bytes())
    item = classic_combat_card(3, "傷薬", 2, life_motion(0, 0, 2), rarity=1, keycode="リサイクル")
    data["party"]["backpack"] = [dict(kind="classic_item", id=1, name="傷薬",
        quantity=4, origin=str(root), classic_wid=list(item))]
    inn.write_text(json.dumps(data), encoding="utf8")
    for _ in range(4):
        req(inn, "inn_move_card", revision=req(inn, "inn_get")["revision"], source="backpack",
            kind="item", member_slot=0, card_index=0)
    full = json.loads(inn.read_bytes())
    req(inn, "inn_adjust_level", revision=req(inn, "inn_get")["revision"], member_slot=0, level=1)
    inventory = req(inn, "inn_inventory")
    assert len(inventory["pockets"][0]) == 3 and inventory["backpack"][0]["name"] == "傷薬"
    req(inn, "inn_adjust_level", revision=inventory["revision"], member_slot=0, level=3)
    assert len(read_first(inn)["items"]) == 4 and not req(inn, "inn_inventory")["backpack"]
    member = full["party"].pop("members")[0]
    member["registration"] = dict(id=1, profile=dict(sex="男性", age="若者", aptitude="知将型", traits=[]))
    full.update(adventurers=[member], last_adventurer_id=1)
    inn.write_text(json.dumps(full), encoding="utf8")
    state = req(inn, "inn_get")
    for target in (dict(adventurer_id=1, member_slot=0), dict(adventurer_id=2), {}):
        assert "error" in engine_requests(dict(command="inn_adjust_level", inn_path=str(inn),
            revision=state["revision"], level=1, **target))[0]
    req(inn, "inn_adjust_level", revision=state["revision"], adventurer_id=1, level=1)
    saved = json.loads(inn.read_bytes())
    assert len(saved["adventurers"][0]["items"]) == 3 and saved["storage"][0]["name"] == "傷薬"
    assert not saved["party"]["backpack"]
    req(inn, "inn_adjust_level", revision=req(inn, "inn_get")["revision"], adventurer_id=1, level=3)
    assert len(json.loads(inn.read_bytes())["adventurers"][0]["items"]) == 4
    print("Overflow to backpack and waiting adventurer storage passed.")


def check(root):
    check_adjusted_pockets(root)
    fixtures = scenario_paths(root)
    inn = root / "inn.json"
    scenario = next(iter(fixtures.values()))[0]
    write_inn(inn, 12, level=2, origin=3, ep=20, stopped=True)
    current = req(inn, "inn_get")
    assert current["members"][0]["level_limit"] == 3
    unlocked = req(inn, "inn_set_levelup_suspended", suspended=False, revision=current["revision"])
    assert unlocked["members"][0]["level"] == 2
    finish(inn, scenario)
    member = read_first(inn)
    assert member["level"] == 2 and member["coupons"]["＠レベル原点"] == 4
    state = req(inn, "inn_get")
    for level in (0, 5, 1.5):
        assert "error" in engine_requests(dict(command="inn_adjust_level", inn_path=str(inn),
            revision=state["revision"], member_slot=0, level=level))[0]
    req(inn, "inn_adjust_level", revision=state["revision"], member_slot=0, level=4)
    assert read_first(inn)["level"] == 4 and read_first(inn)["coupons"] == member["coupons"]
    assert "error" in engine_requests(dict(command="inn_adjust_level", inn_path=str(inn),
        revision=state["revision"], member_slot=0, level=1))[0]
    write_inn(inn, 20, level=4, ep=30)
    lowered = req(inn, "inn_adjust_level", revision=req(inn, "inn_get")["revision"], member_slot=0, level=1)
    assert lowered["members"][0]["level_limit"] == 4
    req(inn, "inn_adjust_level", revision=lowered["revision"], member_slot=0, level=4)
    finish(inn, scenario)
    assert read_first(inn)["level"] == 5 and read_first(inn)["coupons"]["＠ＥＰ"] == 40
    print("Manual regulation, legacy origin, growth resumption and revision checks passed.")
    for complete, paths in fixtures.items():
        for path in paths:
            for points, level, ep in [(1,1,0), (2,2,10), (5,2,10), (6,3,20), (12,4,30)]:
                write_inn(inn,points)
                original = inn.read_bytes()
                req(inn,"inn_get")  # Access alone never grows.
                assert inn.read_bytes() == original
                result = finish(inn,path)
                assert result["finished"] and result["inn_saved"], result
                [row] = result["return_members"]
                assert row["id"] == row["final_slot"] == 0
                assert (row["level_before"], row["origin_before"], row["origin_after"], row["level_after"], row["ep_gain"]) == (1,1,level,level,ep), row
                assert row["card_status"]["hp"] == row["card_status"]["max_hp"]
                saved = read_first(inn)
                assert saved.get("level",1) == level and saved["coupons"]["＠ＥＰ"] == ep, saved
                assert "：除外" not in saved["coupons"]
                assert saved["coupons"]["経験"] == points + 1
                assert result["return_members"][0]["card_status"]["status_effects"] == []
                again = finish(inn,path)["return_members"][0]
                assert again["ep_gain"] == 0 and again["origin_after"] == level
    print("Classic/NEXT/WSN, both stamp policies, thresholds, recovery and nonduplicate growth passed.")

    # An old party without ability data still grows and has its established
    # fallback HP. Existing level caps and negative scores never lower it.
    wsn = fixtures[False][-1]
    write_inn(inn,12,limit=3,stats=False)
    row, = finish(inn,wsn)["return_members"]
    assert row["level_after"] == 3 and row["ep_gain"] == 20
    data = json.loads(inn.read_bytes()); data["party"]["members"][0]["coupons"]["負点"]=-100
    inn.write_text(json.dumps(data,ensure_ascii=False),encoding="utf8")
    row, = finish(inn,wsn)["return_members"]
    assert row["level_after"] == 3 and row["ep_gain"] == 0
    # Adjusted, suspended, malformed origin and previously awarded EP.
    for current, origin, stopped, after, expected in [
            (2,3,False,2,10), (3,3,True,3,10), (3,1,False,4,10), (1,None,True,1,30)]:
        write_inn(inn,12,level=current,origin=origin,stopped=stopped,ep=20)
        row, = finish(inn,wsn)["return_members"]
        assert row["level_after"] == after and row["origin_after"] == 4 and row["ep_gain"] == expected, row
        assert read_first(inn)["coupons"]["＠ＥＰ"] == 20 + expected
        row2, = finish(inn,wsn)["return_members"]
        assert row2["ep_gain"] == 0 and row2["level_after"] == after
    print("Legacy abilities, caps, negative points, adjusted/suspended levels and old-origin protection passed.")

    # Direct battle-event termination exercises the Classic/WSN bridge:
    # damage, a consumed skill, ordinary title award and the final event.
    combat = root / "combat-return.wsn"
    summary = '<Summary dataVersion="4"><Property><Name>帰宿戦闘</Name><StartAreaId>1</StartAreaId></Property></Summary>'
    area = '<Area><Property><Id>1</Id><Name>入口</Name></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine><Get type="Skill" id="1" targets="Party"/><Start type="Battle" id="1"/></ContentsLine></Contents></Event></Events></Area>'
    battle = '<Battle><Property><Id>1</Id><Name>戦闘</Name></Property><EnemyCards><EnemyCard><Property><Id>1</Id></Property></EnemyCard></EnemyCards><Events><Event><Ignitions><Number>5</Number></Ignitions><Contents><ContentsLine><Effect targetm="Party" level="0" effecttype="Physic" resisttype="Unfail" successrate="5"><Motions><Motion type="Damage" element="All" damagetype="Fixed" value="2"/><Motion type="LoseSkillPower" element="All" damagetype="Normal"/></Motions></Effect><Get type="Coupon" targets="Party" coupon="戦闘達成" value="2"/><End complete="True"/></ContentsLine></Contents></Event></Events></Battle>'
    enemy = '<CastCard><Property><Id>1</Id><Name>番兵</Name><Level>1</Level><Life max="20">20</Life></Property></CastCard>'
    skill = '<SkillCard><Property><Id>1</Id><Name>技</Name><Level>1</Level><Target>None</Target><ResistType>Unfail</ResistType></Property><Motions/></SkillCard>'
    with ZipFile(combat,"w") as archive:
        for filename,text in [("Summary.xml",summary),("Area/01.xml",area),("Battle/01.xml",battle),("CastCard/01.xml",enemy),("SkillCard/01.xml",skill)]:
            archive.writestr(filename,text)
    write_inn(inn,0)
    result=finish(inn,combat)
    assert result["finished"] and result["inn_saved"],result
    row,=result["return_members"]
    assert (row["origin_after"],row["level_after"],row["ep_gain"])==(2,2,10),row
    assert row["card_status"]["hp"]==row["card_status"]["max_hp"],row
    saved=read_first(inn)
    # Equipped skill charges are transient by design; the inn inventory and
    # the next adventure reconstruct full charges from the persisted level.
    assert saved["skills"][0]["name"] == "技",saved
    owned,=req(inn,"inn_inventory")["pockets"][0]
    assert owned["remaining_uses"]==owned["max_uses"]==7,owned
    next_path=root/"next-adventure.wsn"
    fixture(next_path, '<Start/>')
    entered=req(inn,"start",path=str(next_path),numeric_display="numeric")
    assert entered["skill_members"][0]["skills"][0]["remaining_uses"]==7,entered
    assert saved["coupons"]["＠ＥＰ"] == 10,saved
    print("Battle-event termination, damage and depleted skill recovery at grown level passed.")

    # Partial growth never leaks through a failed transaction.
    write_inn(inn,2,other=[dict(name="同名",level=1,coupons={"経験":2,"＠ＥＰ":2**31-1})])
    original=inn.read_bytes()
    response=engine_requests(dict(command="start",path=str(wsn),inn_path=str(inn)))[0]
    assert "error" in response and inn.read_bytes()==original,response
    write_inn(inn,6,other=[dict(name="同名",level=1,coupons={})])
    rows=finish(inn,wsn)["return_members"]
    assert [(r["id"],r["final_slot"],r["level_after"],r["ep_gain"]) for r in rows]==[(0,0,3,20),(1,1,1,0)],rows

    # A saved work session must preserve the original party setting and be
    # reversible; start/suspend/finish after resumption still only grows once.
    write_inn(inn,2)
    state=req(inn,"inn_get")
    edit="1"*32
    req(inn,"inn_edit_begin",edit_id=edit,revision=state["revision"])
    working=req(inn,"inn_get",edit_id=edit)
    state_edit=req(inn,"inn_set_levelup_suspended",revision=working["revision"],edit_id=edit,suspended=True)
    assert state_edit["levelup_suspended"] and not req(inn,"inn_get")["levelup_suspended"]
    req(inn,"inn_edit_discard",edit_id=edit,revision=state_edit["revision"])
    assert not req(inn,"inn_get")["levelup_suspended"]
    stopped=req(inn,"inn_set_levelup_suspended",revision=state["revision"],suspended=True)
    assert stopped["levelup_suspended"] and json.loads(inn.read_bytes())["version"] == 14
    old=inn.read_bytes()
    assert "error" in engine_requests(dict(command="inn_set_levelup_suspended",inn_path=str(inn),revision=state["revision"],suspended=False))[0]
    assert old==inn.read_bytes()

    pause = root/"paused.wsn"
    fixture(pause,'<Talk type="Message"><Text>帰りますか</Text><Contents><End complete="False"/></Contents></Talk>')
    start=dict(command="start",path=str(pause),inn_path=str(inn))
    opened,checkpoint=engine_requests(start,dict(command="suspend"))
    assert "return_members" not in ok(opened) and "return_members" not in ok(checkpoint)
    assert read_first(inn)["coupons"]["＠ＥＰ"]==0
    current=req(inn,"inn_get")
    denied=engine_requests(dict(command="inn_set_levelup_suspended",inn_path=str(inn),revision=current["revision"],suspended=False))[0]
    assert "error" in denied,denied
    resumed,ended=engine_requests(dict(command="resume",inn_path=str(inn)),CHOOSE)
    assert "return_members" not in ok(resumed)
    row,=ok(ended)["return_members"]
    assert row["origin_after"]==2 and row["level_after"]==1 and row["ep_gain"]==10,row
    assert read_first(inn)["coupons"]["＠ＥＰ"]==10 and req(inn,"inn_get")["levelup_suspended"]
    assert finish(inn,wsn)["return_members"][0]["ep_gain"]==0
    print("Atomic failure, duplicate names, edit cancellation, stale revision, suspend/resume and settings passed.")

    # Py roundtrip, with party suspension retained rather than warned away.
    # Register the profile explicitly so standard Py export can represent it.
    exported=root/"export.json"
    state=req(exported,"inn_create",name="Py成長")
    state=req(exported,"inn_register_adventurer",name="成長者",revision=state["revision"],
              profile=dict(sex="男性",age="若者",aptitude="標準型",traits=[]))
    state=req(exported,"inn_enlist_adventurer",revision=state["revision"],adventurer_id=state["adventurers"][0]["id"])
    state=req(exported,"inn_set_levelup_suspended",revision=state["revision"],suspended=True)
    py=root/"Py"
    req(exported,"export_py_inn",destination_path=str(py),revision=state["revision"])
    party=next(py.glob("Party/*/Party.xml"))
    assert ET.parse(party).findtext("Property/SuspendLevelUp")=="True"
    preview=ok(engine_requests(dict(command="inspect_inn_import",source_path=str(py)))[0])
    imported=root/"imported.json"
    state=ok(engine_requests(dict(command="import_inn",source_path=str(py),inn_path=str(imported),revision=preview["revision"]))[0])
    assert state["levelup_suspended"] and json.loads(imported.read_bytes())["version"]==14
    print("Py SuspendLevelUp export and re-import passed.")


if __name__ == "__main__":
    with TemporaryDirectory() as temporary:
        check(Path(temporary))
