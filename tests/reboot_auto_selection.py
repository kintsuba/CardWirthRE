"""Experimental Reboot-style orders through the JSONL protocol.

High aptitude differences make choices independent of random die outcomes.
The legacy selector is compared with the same scenario and stays the default.
"""
import json
import os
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


def verify_mixed_effects(root):
    root.mkdir()
    for injured, silenced, allrange in ((False,False,False),(False,True,False),(True,False,True),(True,True,False)):
        path=root/f"mixed-{injured}-{silenced}-{allrange}.wsn";fixture(path,beasts=False)
        def adjust(records):
            opening=records["Area/01.xml"].replace('<Get type="Item" id="1" targets="Party"/>','').replace('<Get type="Item" id="2" targets="Party"/>','')
            if not injured:opening=opening.replace('<Motion type="Damage" element="All" damagetype="Fixed" value="10"/>','')
            if not silenced:opening=opening.replace('<Motion type="Silence" element="All" duration="50"/>','')
            records["Area/01.xml"]=opening
            records["ItemCard/03.xml"]=item(3,"Mixed",allrange=allrange).replace('</Motions>','<Motion type="DisSilence" element="All"/></Motions>')
        rewrite(path,adjust)
        inn=root/(path.stem+'.json');create_inn(inn)
        ready,=result(dict(command="start",path=str(path),inn_path=str(inn)))
        names=selected(ready)
        assert (names==["Mixed"]*2 if injured or silenced else "Mixed" not in names),(injured,silenced,allrange,names)
        if allrange:assert all(o.get('target_member_slot') is None for o in ready['battle_orders']),ready
        print('mixed heal/status',injured,silenced,allrange,names,flush=True)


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


def rewrite(path, adjust):
    with ZipFile(path) as archive:
        records = {name: archive.read(name).decode("utf8") for name in archive.namelist()}
    adjust(records)
    with ZipFile(path,"w") as archive:
        for name,xml in records.items():
            archive.writestr(name,xml)


def verify_hold_all(root):
    root.mkdir()
    for penalty in (False, True):
        path=root/f"hold-{penalty}.wsn"; fixture(path,penalty=penalty,beasts=False)
        def adjust(records):
            for id in (1,2):
                key=f"CastCard/{id:02}.xml"
                records[key]=records[key].replace('<ItemCards>','<ItemCards hold_all="True">')
        rewrite(path,adjust)
        inn=root/f"hold-{penalty}.json";create_inn(inn)
        data=json.loads(inn.read_text(encoding="utf8"))
        for m in data["party"]["members"]: m["auto_hold_pockets"]=[False,True]
        inn.write_text(json.dumps(data),encoding="utf8")
        first,stop=result(dict(command="start",path=str(path),inn_path=str(inn)),dict(command="suspend"))
        if penalty: assert selected(first)==["Held"]*2,first
        else:
            assert all(o is None or first["battle_hands"][i][o["hand_index"]]["kind"]!="item"
                       for i,o in enumerate(first["battle_orders"])),first
        saved=json.loads(inn.read_text(encoding="utf8"))["next_checkpoint"]
        assert saved["battle"]["battle"]["enemies"]["0"]["auto_hold_pockets"]==[False,True],saved
        _,done=result(dict(command="resume",inn_path=str(inn)),ROUND)
        cast=[a for a in done["battle_actions"] if a["actor"]["side"] in ("enemy","companion")]
        if penalty: assert [a["card"]["name"] for a in cast]==["Cast Held"]*2,cast
        else: assert all(a["card"]["kind"]!="item" for a in cast),cast
    print("owner-wide hold and penalty exception, after resume",flush=True)


def verify_noeffect(root):
    root.mkdir()
    path=root/"noeffect.wsn";fixture(path,beasts=False)
    def adjust(records):
        records["ItemCard/03.xml"] = item(3,"NoEffect",motion="NoEffect")
    rewrite(path,adjust)
    inn=root/"inn.json";create_inn(inn)
    first,=result(dict(command="start",path=str(path),inn_path=str(inn)))
    assert selected(first)==["NoEffect"]*2,first
    print("authored NoEffect remains auto-selectable",flush=True)


def verify_mind(root):
    root.mkdir()
    for mentality, ids in (("Overheat",{2}),("Panic",{5,6}),("Brave",{1,2,3})):
        path=root/f"{mentality}.wsn";fixture(path,beasts=False)
        def adjust(records):
            opening=records["Area/01.xml"]
            for id in (1,2,3):
                opening=opening.replace(f'<Get type="Item" id="{id}" targets="Party"/>','')
            opening=opening.replace('</Motions></Effect>',f'<Motion type="{mentality}" element="All" duration="50"/></Motions></Effect>')
            records["Area/01.xml"]=opening
        rewrite(path,adjust)
        inn=root/f"{mentality}.json";create_inn(inn)
        first,stop=result(dict(command="start",path=str(path),inn_path=str(inn)),dict(command="suspend"))
        for hand in first["battle_hands"]:
            assert hand[0]["id"]==0 and len(hand)>2,hand
            assert {c["id"] for c in hand[1:]} <= ids,(mentality,hand)
        restored,=result(dict(command="resume",inn_path=str(inn)))
        assert restored["battle_hands"]==first["battle_hands"],(first,restored)
        print("mental draws",mentality,flush=True)
    path=root/"reserved.wsn";fixture(path,beasts=False)
    def adjust(records):
        opening=records["Area/01.xml"]
        for id in (1,2,3):
            opening=opening.replace(f'<Get type="Item" id="{id}" targets="Party"/>','')
        records["Area/01.xml"]=opening.replace('</Motions></Effect>','<Motion type="Overheat" element="All" duration="50"/></Motions></Effect>')
        deal='<Effect targetm="Party" effecttype="None" resisttype="Unfail"><Motions><Motion type="DealAttackCard" element="All"/></Motions></Effect>'
        records["Battle/01.xml"]=records["Battle/01.xml"].replace("</Battle>",event(deal,5)+"</Battle>")
    rewrite(path,adjust)
    inn=root/"reserved.json";create_inn(inn)
    first,=result(dict(command="start",path=str(path),inn_path=str(inn)))
    for hand in first["battle_hands"]:
        assert hand[1]["id"]==1 and all(c["id"]==2 for c in hand[2:]),hand
    print("explicit deal before mental draws",flush=True)


def verify_skin_penalty(root):
    root.mkdir()
    path=root/"penalty.wsn";fixture(path,penalty=True,beasts=False)
    def adjust(records):
        for name in ("ItemCard/01.xml","ItemCard/04.xml"):
            records[name]=records[name].replace("ペナルティ","CustomPenalty")
    rewrite(path,adjust)
    skin=root/"Skin"/"Custom";skin.mkdir(parents=True)
    (skin/"Skin.xml").write_text('<Skin dataVersion="11"><Property><Name>Custom</Name><Type>MedievalFantasy</Type></Property><Messages><Message key="penalty_keycode">CustomPenalty</Message></Messages></Skin>',encoding="utf8")
    inn=root/"inn.json";create_inn(inn)
    data=json.loads(inn.read_text(encoding="utf8"));data.update(version=13,skin=dict(id="Custom",type="MedievalFantasy"))
    inn.write_text(json.dumps(data),encoding="utf8")
    prev=os.environ.get("CARDWIRTH_SKIN_ROOT")
    os.environ["CARDWIRTH_SKIN_ROOT"]=str(skin.parent)
    try:
        first,=result(dict(command="start",path=str(path),inn_path=str(inn)))
        assert selected(first)==["Held"]*2,first
    finally:
        if prev is None: os.environ.pop("CARDWIRTH_SKIN_ROOT",None)
        else: os.environ["CARDWIRTH_SKIN_ROOT"]=prev
    print("localized skin penalty keycode",flush=True)


def verify_enemy_actions(root):
    root.mkdir()
    path=root/"restricted.wsn";fixture(path,beasts=False)
    def adjust(records):
        records["CastCard/01.xml"]=records["CastCard/01.xml"].replace('<ItemCards>','<ItemCards hold_all="True">')
        allowed='<Actions>'+''.join(f'<Action id="{i}">{str(i==2)}</Action>' for i in range(-1,8))+'</Actions>'
        records["Battle/01.xml"]=records["Battle/01.xml"].replace('<EnemyCard>','<EnemyCard escape="True">').replace('</Id></Property></EnemyCard>',f'</Id>{allowed}</Property></EnemyCard>')
    rewrite(path,adjust)
    inn=root/"inn.json";create_inn(inn)
    manual=[dict(command="set_battle_action",member_slot=i,hand_index=0) for i in range(2)]
    first,_,_,done=result(dict(command="start",path=str(path),inn_path=str(inn)),*manual,ROUND)
    enemies=[a["card"] for a in done["battle_actions"] if a["actor"]["side"]=="enemy"]
    assert len(enemies)==1 and enemies[0]["kind"]=="action" and enemies[0]["id"]==2,enemies
    print("WSN4 action mask overrides legacy escape and exchange",flush=True)


def verify_runaway(root):
    root.mkdir()
    path=root/"runaway.wsn";fixture(path,beasts=False)
    def adjust(records):
        records["Area/01.xml"]=records["Area/01.xml"].replace('<Get type="Cast" id="2" startaction="Now"/>','')
        ignition=('<Events><Event><Ignitions><KeyCodes>逃走</KeyCodes></Ignitions><Contents>'
                  '<Talk type="Message"><Text>Enemy escape</Text></Talk></Contents></Event>'
                  '<Event><Ignitions><Number>1</Number></Ignitions><Contents>'
                  '<Talk type="Message"><Text>Unexpected death event</Text></Talk></Contents></Event></Events>')
        records["Battle/01.xml"]=records["Battle/01.xml"].replace('<EnemyCard>','<EnemyCard escape="True">').replace('</EnemyCard>',ignition+'</EnemyCard>')
    rewrite(path,adjust)
    inn=root/"inn.json";create_inn(inn)
    first,stop=result(dict(command="start",path=str(path),inn_path=str(inn)),dict(command="suspend"))
    saved=json.loads(inn.read_text(encoding="utf8"))
    deck=saved["next_checkpoint"]["battle"]["battle"]["enemies"]["0"]["deck"]
    # Force the one action in an otherwise valid suspended battle; no random
    # draw is required to reliably exercise escape, keycode and resume.
    deck["hand"]=[{"Action":7}]
    inn.write_text(json.dumps(saved),encoding="utf8")
    resume=dict(command="resume",inn_path=str(inn))
    manual=[dict(command="set_battle_action",member_slot=i,hand_index=0) for i in range(2)]
    _,_,_,paused,stop=result(resume,*manual,ROUND,dict(command="suspend"))
    assert paused["message"]=="Enemy escape" and stop["phase"]=="suspended",(paused,stop)
    restored,done=result(resume,dict(command="choose",id=0),experimental=False)
    assert restored["message"]=="Enemy escape" and done["phase"]=="area",(restored,done)
    print("fallback enemy escape, keycode pause, no death event, resumed with option off",flush=True)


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
        verify_mixed_effects(root/"mixed")
        verify_native_formats(root)
        verify_hold_all(root/"hold-all")
        verify_noeffect(root/"noeffect")
        verify_mind(root/"mind")
        verify_skin_penalty(root/"localized-penalty")
        verify_enemy_actions(root/"actions")
        verify_runaway(root/"runaway")
