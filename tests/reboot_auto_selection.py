"""Experimental Reboot-style orders through the JSONL protocol.

High aptitude differences make choices independent of random die outcomes.
The legacy selector is compared with the same scenario and stays the default.
"""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile

from engine_test_client import engine_requests
from wsn_card_move import event, line

MODE = {"experimental_auto_selection": "reboot"}
ROUND = {"command": "start_battle_round"}


def result(*commands, experimental=True):
    replies = engine_requests(*(dict(command, **MODE) if experimental else command for command in commands))
    assert all("result" in reply for reply in replies), replies
    return [r["result"] for r in replies]


def item(id, name, *, target="Party", motion="Heal", hold=False, spell=False, penalty=False, allrange=False):
    return (f'<ItemCard><Property><Id>{id}</Id><Name>{name}</Name><Level>1</Level>'
            f'<Ability physical="Vit" mental="{"Cheerful" if penalty else "Brave"}"/>'
            f'<Target allrange="{allrange}">{target}</Target><Hold>{hold}</Hold>'
            f'<EffectType spell="{spell}">{"Magic" if spell else "None"}</EffectType>'
            '<ResistType>Unfail</ResistType><UseLimit max="5">5</UseLimit>'
            + ('<KeyCodes>ペナルティ</KeyCodes>' if penalty else '')
            + f'</Property><Motions><Motion type="{motion}" element="All" damagetype="Fixed" value="1"/></Motions></ItemCard>')


def fixture(path, *, penalty=False, allrange=False, beasts=True):
    opening = ''.join(f'<Get type="Item" id="{id}" targets="Party"/>' for id in (1,2,3))
    if beasts:
        opening += '<Get type="Beast" id="1" targets="Party"/>'
    opening += ('<Effect targetm="Party" effecttype="None" resisttype="Unfail"><Motions>'
                '<Motion type="Damage" element="All" damagetype="Fixed" value="10"/>'
                '<Motion type="Silence" element="All" duration="50"/>'
                '<Motion type="AntiMagic" element="All" duration="50"/>'
                '</Motions></Effect><Get type="Cast" id="2" startaction="Now"/><Start type="Battle" id="1"/>')
    cast_pocket = '<ItemCards>' + ''.join(f'<ItemCard><Property><LinkId>{id}</LinkId></Property></ItemCard>' for id in (4,5,6)) + '</ItemCards>'
    with ZipFile(path,"w") as z:
        z.writestr("Summary.xml",'<Summary dataVersion="4" wsnversion="4"><Property><Name>Auto selection</Name><Author>Test</Author><StartAreaId>1</StartAreaId></Property></Summary>')
        z.writestr("Area/01.xml",'<Area><Property><Id>1</Id></Property>'+event(line(opening))+'</Area>')
        z.writestr("Battle/01.xml",'<Battle><Property><Id>1</Id><Name>Battle</Name></Property><EnemyCards><EnemyCard><Property><Id>1</Id></Property></EnemyCard></EnemyCards></Battle>')
        for id in (1,2):
            z.writestr(f"CastCard/{id:02}.xml",f'<CastCard><Property><Id>{id}</Id><Name>Cast {id}</Name><Level>8</Level><Life max="500">500</Life><Ability><Physical dex="1" agl="1" int="1" str="1" vit="80" min="1"/><Mental aggressive="0" cheerful="50" brave="0" cautious="0" trickish="0"/></Ability><Status><Silence duration="50"/><AntiMagic duration="50"/><FaceUp duration="50"/></Status></Property>{cast_pocket}</CastCard>')
        z.writestr("ItemCard/01.xml", item(1,"Held",hold=True,penalty=penalty))
        z.writestr("ItemCard/02.xml", item(2,"Spell",spell=True))
        z.writestr("ItemCard/03.xml", item(3,"Plain",allrange=allrange))
        z.writestr("ItemCard/04.xml", item(4,"Cast Held",target="Enemy",motion="Damage",hold=True,penalty=penalty))
        z.writestr("ItemCard/05.xml", item(5,"Cast Spell",target="Enemy",motion="Damage",spell=True))
        z.writestr("ItemCard/06.xml", item(6,"Cast Plain",target="Enemy",motion="Damage"))
        z.writestr("BeastCard/01.xml",'<BeastCard><Property><Id>1</Id><Name>Pet Heal</Name><Target>Party</Target><EffectType>None</EffectType><ResistType>Unfail</ResistType><Attachment>True</Attachment><UseLimit>5</UseLimit></Property><Motions><Motion type="Heal" element="All" damagetype="Fixed" value="1"/></Motions></BeastCard>')


def create_inn(path):
    party = dict(money=0,backpack=[],members=[dict(name=f"Hero {i}",level=8,coupons={},
        aptitudes=dict(physical=[1,1,1,1,80,1],mental=[0,50,0,0,0])) for i in range(2)])
    path.write_text(json.dumps(dict(format="reiwa-cardwirth-inn",version=7,name="Test",party=party)),encoding="utf8")


def selected(ready):
    return [ready["battle_hands"][i][order["hand_index"]]["name"] for i,order in enumerate(ready["battle_orders"])]


def verify(root, *, penalty=False, allrange=False):
    root.mkdir()
    w=root/"test.wsn"; fixture(w,penalty=penalty,allrange=allrange)
    i=root/"inn.json";create_inn(i)
    start=dict(command="start",path=str(w),inn_path=str(i))
    ready,=result(start)
    assert selected(ready)==(["Held"]*2 if penalty else ["Plain"]*2), (selected(ready),ready)
    assert all(m["hp"] < m["max_hp"] for m in ready["skill_members"]), ready
    if allrange:
        assert all(o.get("target_member_slot") is None for o in ready["battle_orders"]), ready
    else:
        assert {o.get("target_member_slot") for o in ready["battle_orders"]} == {0,1}, ready
    # Pause immediately after selecting default orders. An ordinary resume
    # must retain those orders; explicit manual selection still wins.
    ready, stopped = result(start,dict(command="suspend"))
    assert stopped["phase"]=="suspended",stopped
    resume=dict(command="resume",inn_path=str(i))
    restored,=result(resume,experimental=False)
    assert restored["battle_orders"]==ready["battle_orders"],(restored,ready)
    manual=dict(command="set_battle_action",member_slot=0,hand_index=0)
    _,_,finished=result(resume,manual,ROUND)
    actions=finished["battle_actions"]
    assert any(a["actor"]=={"side":"party","id":0} and a["card"]["id"]==0
               for a in actions if a["card"]["kind"]=="action"),actions
    assert [a["card"]["name"] for a in actions if a["actor"]["side"]=="enemy" and a["card"]["kind"]!="beast"]==(["Cast Held"] if penalty else ["Cast Plain"]),actions
    assert [a["card"]["name"] for a in actions if a["actor"]["side"]=="companion" and a["card"]["kind"]!="beast"]==(["Cast Held"] if penalty else ["Cast Plain"]),actions
    pets=[a for a in actions if a["card"]["name"]=="Pet Heal"]
    assert len(pets)==2 and {a["targets"][0]["target"]["id"] for a in pets}=={0,1}, pets
    print("experimental", "penalty" if penalty else "all-range" if allrange else "holds/silence/priority", selected(ready), flush=True)
    # Fresh start with the flag omitted uses legacy selection and does not
    # change the established enemy/companion first-owned-card preference.
    j=root/"legacy.json";create_inn(j)
    legacy,_,_,done=result(dict(command="start",path=str(w),inn_path=str(j)),
        manual,dict(command="set_battle_action",member_slot=1,hand_index=0),ROUND,experimental=False)
    assert all(name not in ("Held","Plain","Spell") for name in selected(legacy)),legacy
    assert all(a["card"]["name"]=="Cast Held" for a in done["battle_actions"]
        if a["actor"]["side"] in ("enemy","companion") and a["card"]["kind"]!="beast"),done


def verify_skill(root):
    root.mkdir()
    w = root / "skill.wsn"
    i = root / "inn.json"
    create_inn(i)
    fixture(w, beasts=False)
    with ZipFile(w) as archive:
        records = {name:archive.read(name).decode("utf8") for name in archive.namelist()}
    records["Area/01.xml"] = records["Area/01.xml"].replace(
        '<Get type="Item" id="1" targets="Party"/>', '<Get type="Skill" id="1" targets="Party"/>')
    records["Area/01.xml"] = records["Area/01.xml"].replace('<Get type="Item" id="3" targets="Party"/>','')
    for id in (1,2):
        key=f"CastCard/{id:02}.xml"
        records[key]=records[key].replace('<ItemCard><Property><LinkId>4</LinkId></Property></ItemCard>','')
        records[key]=records[key].replace('</CastCard>', '<SkillCards><SkillCard><Property><LinkId>2</LinkId></Property></SkillCard></SkillCards></CastCard>')
        records[key]=records[key].replace('<ItemCard><Property><LinkId>6</LinkId></Property></ItemCard>','')
    def skill(card):
        return card.replace("ItemCard","SkillCard")
    records["SkillCard/01.xml"] = skill(item(1,"Skill Heal"))
    records["SkillCard/02.xml"] = skill(item(2,"Cast Skill",target="Enemy",motion="Damage"))
    deal='<Effect targetm="Party" effecttype="None" resisttype="Unfail"><Motions><Motion type="DealSkillCard" element="All"/></Motions></Effect>'
    for scope in ("Enemy","Npc"):
        deal += (f'<Branch type="RandomSelect"><CastRanges><CastRange>{scope}</CastRange></CastRanges></Branch>'
                 '<Effect name="○" targetm="Selected" effecttype="None" resisttype="Unfail"><Motions><Motion type="DealSkillCard" element="All"/></Motions></Effect>')
    records["Battle/01.xml"] = records["Battle/01.xml"].replace("</Battle>",event(line(deal),5)+"</Battle>")
    with ZipFile(w,"w") as archive:
        for name,xml in records.items():
            archive.writestr(name,xml)
    ready,done=result(dict(command="start",path=str(w),inn_path=str(i)),ROUND)
    assert selected(ready)==["Skill Heal"]*2, ready
    assert [a["card"]["name"] for a in done["battle_actions"] if a["actor"]["side"] in ("enemy","companion")]==["Cast Skill"]*2,done
    assert len([a for a in done["battle_actions"] if a["card"]["name"]=="Skill Heal"])==2,done
    print("experimental skills: forced skill draws for party, enemy and companion",flush=True)


def verify_summon_capacity(root):
    root.mkdir()
    w=root/"summon.wsn"
    fixture(w)
    with ZipFile(w) as archive:
        records={name:archive.read(name).decode("utf8") for name in archive.namelist()}
    records["Area/01.xml"]=records["Area/01.xml"].replace('<Get type="Item" id="1" targets="Party"/>','').replace('<Get type="Item" id="2" targets="Party"/>','')
    records["ItemCard/03.xml"]=item(3,"Summon",target="User").replace(
        '<Motion type="Heal" element="All" damagetype="Fixed" value="1"/>',
        '<Motion type="SummonBeast" element="All"><Beasts><BeastCard><Property><LinkId>1</LinkId></Property></BeastCard></Beasts></Motion>')
    for quantity in (1,3):
        i=root/f"inn-{quantity}.json";create_inn(i)
        with ZipFile(w,"w") as archive:
            for name,xml in records.items():
                if name=="Area/01.xml":
                    xml=xml.replace('<Get type="Beast" id="1" targets="Party"/>',f'<Get type="Beast" id="1" targets="Party" number="{quantity}"/>')
                archive.writestr(name,xml)
        ready,=result(dict(command="start",path=str(w),inn_path=str(i)))
        names=selected(ready)
        assert (names==["Summon"]*2 if quantity==1 else "Summon" not in names), (quantity,names,ready)
    print("experimental summon capacity: allowed with space, excluded when full",flush=True)


def verify_native_formats(root):
    from card_battle_compatibility import fixture
    for mode in ("Classic","NEXT"):
        folder=root/mode
        folder.mkdir()
        summary=fixture(folder,mode,True)
        ready,=result(dict(command="start",path=str(summary),party_size=2,member_levels=[3,3]))
        assert ready["phase"]=="battle",ready
        assert all(ready["battle_hands"][i][o["hand_index"]]["kind"]=="action"
                   for i,o in enumerate(ready["battle_orders"])),ready
    print("Classic/NEXT maintain legacy orders even with the option",flush=True)


if __name__=="__main__":
    hello, invalid = engine_requests(dict(command="hello",client_capabilities=["experimental_auto_selection"]),
        dict(command="hello",experimental_auto_selection="unknown"))
    assert hello["result"]["selected_capabilities"]==["experimental_auto_selection"],hello
    assert "error" in invalid,invalid
    with TemporaryDirectory() as scratch:
        root=Path(scratch)
        verify(root/"normal")
        verify(root/"penalty",penalty=True)
        verify(root/"allrange",allrange=True)
        verify_skill(root/"skill")
        verify_summon_capacity(root/"summons")
        verify_native_formats(root)
