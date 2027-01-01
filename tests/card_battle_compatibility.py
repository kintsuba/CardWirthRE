"""Issue #17: fixed scenarios for target death, ignition, spending and victory.

These tests record RE behavior, not native Classic/NEXT emulator equivalence.
"""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile
from zipfile import ZipFile

from engine_test_client import ENGINE
from coupon_roundtrip import next_node, next_message, write_summary, write_next_area, write_classic_area
from dialogue import classic_cast, field, node, number
from next_combat_cards import (card, cast, battle, enemy, event, life_motion,
                               classic_combat_card, classic_event, classic_message)


NAME = "Probe"
KEY = "ProbeKey"
CHOOSE = dict(command="choose", id=0)


def classic_key_event(key, message):
    return number(1) + node(0, "Start", [classic_message(message)]) + number(0) + field(key)


def fixture(root, mode, match, *, revive=False):
    trigger = KEY if match else "Different"
    if mode == "WSN":
        path = root / "probe.wsn"
        grant = '<Get type="Item" id="1" targets="Party"/>'
        if revive:
            grant += '<Get type="Item" id="2" targets="Party"/>'
        start = '<Start type="Battle" id="1"/>'
        def message(text, *, key=None, num=None):
            ignition = f"<KeyCodes>{key}</KeyCodes>" if key else f"<Number>{num}</Number>"
            return f"<Event><Ignitions>{ignition}</Ignitions><Contents><Talk type='Message'><Text>{text}</Text></Talk></Contents></Event>"
        summary = '<Summary dataVersion="4" wsnversion="4"><Property><Name>Probe</Name><Author>Test</Author><StartAreaId>1</StartAreaId></Property></Summary>'
        area = '<Area><Property><Id>1</Id><Name>Probe</Name></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>' + grant + start + '</ContentsLine></Contents></Event></Events></Area>'
        enemies = "".join(f'<EnemyCard><Property><Id>{i}</Id><Location left="{i*150}" top="100"/></Property><Events>'
                           + message(f"hit-{i}",key=trigger) + message(f"dead-{i}",num=1)
                          + message(f"fail-{i}",key=trigger+"×") + message(f"success-{i}",key=trigger+"○")
                          + '</Events></EnemyCard>'
                          for i in (1,2))
        b = '<Battle><Property><Id>1</Id><Name>Probe</Name></Property><EnemyCards spreadtype="Custom">' + enemies + '</EnemyCards><Events>' + message("global",key=trigger) + message("victory",num=1) + '</Events></Battle>'
        item = '<ItemCard><Property><Id>1</Id><Name>Probe</Name><Target>Enemy</Target><EffectType>None</EffectType><ResistType>Unfail</ResistType><UseLimit max="2">2</UseLimit><KeyCodes>ProbeKey</KeyCodes></Property><Motions><Motion type="Damage" element="All" damagetype="Fixed" value="500"/></Motions></ItemCard>'
        with ZipFile(path,"w") as z:
            for f,xml in (("Summary.xml",summary),("Area/01.xml",area),("Battle/01.xml",b),("ItemCard/01.xml",item)):
                z.writestr(f,xml)
            if revive:
                z.writestr("ItemCard/02.xml",item.replace("<Id>1</Id><Name>Probe</Name>","<Id>2</Id><Name>Revive</Name>").replace('type="Damage"','type="Heal"'))
            for i in (1,2):
                z.writestr(f"CastCard/{i:02}.xml",f'<CastCard><Property><Id>{i}</Id><Name>Enemy {i}</Name><Level>1</Level><Life max="20">20</Life><Status><Bind duration="100"/></Status></Property></CastCard>')
        return path
    path = root / mode
    write_summary(path, 40000 if mode=="Classic" else 70000, "Battle target and consumption probe")
    if mode == "Classic":
        item = classic_combat_card(3, NAME, 3, life_motion(1, 500), keycode=KEY)
        (path/"Item1.wid").write_bytes(item[:-24] + number(2)*2 + bytes(16))
        write_classic_area(path,node(27,"",[node(2,"",[],number(1))],number(1)*2+b"\2"))
        def e(i):
            return (number(i)+number(2)+classic_key_event(trigger,f"hit-{i}")
                    + classic_event(1,classic_message(f"dead-{i}"))+field("")+number(100)+number(i*150)+number(100)+b"\0")
        (path/"Battle1.wid").write_bytes(b"\1"+bytes(4)+field("Probe")+number(40001)+number(2)
            +classic_key_event(trigger,"global")+classic_event(1,classic_message("victory"))
            +b"\1"+number(2)+e(1)+e(2)+field(""))
        for i in (1,2):
            (path/f"Mate{i}.wid").write_bytes(classic_cast(f"Enemy {i}",i,sleeping=True,hp=20,max_hp=20))
    else:
        (path/"Item1.wid").write_bytes(card(path,3,1,NAME,3,life_motion(1,500),uses=2,keycodes=[KEY]))
        write_next_area(path,next_node(27,children=[next_node(2,payload=b"\1")],payload=b"\1\1\2"))
        (path/"Battle1.wid").write_bytes(battle("Probe",1,[event(next_message("global"),keycode=trigger),
          event(next_message("victory"),ignition=1)], [enemy(i,150*i,[event(next_message(f"hit-{i}"),keycode=trigger),
          event(next_message(f"dead-{i}"),ignition=1)]) for i in (1,2)]))
        for i in (1,2):
            (path/f"Mate{i}.wid").write_bytes(cast(f"Enemy {i}",i,True))
    return path/"Summary.wsm"


def observe(path, mode, *, revive=False, trace=None):
    with subprocess.Popen([ENGINE], stdin=subprocess.PIPE,stdout=subprocess.PIPE,encoding="utf8") as p:
        def ask(command,**kw):
            p.stdin.write(json.dumps(dict(version=1,command=command,**kw))+"\n");p.stdin.flush()
            r=json.loads(p.stdout.readline());assert "result" in r,r
            if trace is not None:trace.append({"request":dict(command=command,**kw),"result":r["result"]})
            return r["result"]
        def resolve(view):
            messages, actions = [], []
            for _ in range(20):
                actions.extend(view.get("battle_actions",[]))
                if view["phase"]!="message": return view,messages,actions
                messages.append(view["message"])
                view=ask(**CHOOSE)
            raise AssertionError("event loop")
        ready=ask("start",path=str(path),party_size=2,member_levels=[3,3])
        ready,msg,_=resolve(ready)
        assert ready["phase"]=="battle",ready
        def uses(v):
            return [next((item["remaining_uses"] for item in m.get("items",[]) if item["name"]==NAME),0) for m in v["members"]]
        assert uses(ready)==[2,2],ready
        for slot,hand in enumerate(ready["battle_hands"]):
            idx=next(i for i,c in enumerate(hand) if c["name"]==NAME)
            ask("set_battle_action",member_slot=slot,hand_index=idx,enemy_id=0)
        end,messages,actions=resolve(ask("start_battle_round"))
        assert end["phase"]=="battle" and end["battle_round"]==2,end
        assert uses(end)==[1,1],end
        hits=[a for a in actions if a["card"]["name"]==NAME]
        assert len(hits)==2,hits
        assert [entry["target"]["id"] for a in hits for entry in a["targets"]]==[0,0],hits
        assert sum(a.get("damage",0)>0 for a in hits)==1,hits
        assert end["battle"]["enemies"][0]["targetable"]==False and end["battle"]["enemies"][1]["targetable"]==True,end
        if revive:
            hand=end["battle_hands"][0]
            idx=next(i for i,c in enumerate(hand) if c["name"]=="Revive")
            ask("set_battle_action",member_slot=0,hand_index=idx,enemy_id=0)
            ask("set_battle_action",member_slot=1,hand_index=0)
            recovered,recovery_messages,_=resolve(ask("start_battle_round"))
            assert recovery_messages==["global","hit-1","success-1"],recovery_messages
            assert recovered["battle"]["enemies"][0]["targetable"],recovered
            print("WSN recovery of unconscious enemy still ignites",flush=True)
            return
        for slot,hand in enumerate(end["battle_hands"]):
            idx=next(i for i,c in enumerate(hand) if c["name"]==NAME)
            ask("set_battle_action",member_slot=slot,hand_index=idx,enemy_id=1)
        final,win_messages,win_actions=resolve(ask("start_battle_round"))
        assert "victory" in win_messages,(final,win_messages)
        return dict(round1=messages,uses=uses(end),actions=hits,round2=win_messages,final=final["phase"])


def verify_field(root, mode, target, break_consume=None):
    """A card used outside battle without a matching event still spends one."""
    root.mkdir()
    if mode=="WSN":
        path=root/"field.wsn"
        with ZipFile(path,"w") as z:
            z.writestr("Summary.xml",'<Summary dataVersion="4" wsnversion="4"><Property><Name>Field probe</Name><StartAreaId>1</StartAreaId></Property></Summary>')
            z.writestr("Area/01.xml",'<Area><Property><Id>1</Id><Name>Field</Name></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><Get type="Item" id="1" targets="Selected"/></Contents></Event></Events></Area>')
            interruption = "" if break_consume is None else (
                '<Events><Event><Contents><Effect type="Break" consumecard="'
                +str(break_consume)+'"/></Contents></Event></Events>')
            z.writestr("ItemCard/01.xml",f'<ItemCard><Property><Id>1</Id><Name>Probe</Name><Target>{["None","User"][target]}</Target><EffectType>None</EffectType><ResistType>Unfail</ResistType><UseLimit max="2">2</UseLimit><KeyCodes>ProbeKey</KeyCodes></Property><Motions><Motion type="Heal" element="All" damagetype="Fixed" value="1"/></Motions>{interruption}</ItemCard>')
    else:
        folder=root/"field"
        write_summary(folder,40000 if mode=="Classic" else 70000,"Field probe")
        path=folder/"Summary.wsm"
        if mode=="Classic":
            item=classic_combat_card(3,NAME,target,life_motion(0,1),keycode=KEY)
            (folder/"Item1.wid").write_bytes(item[:-24]+number(2)*2+bytes(16))
            write_classic_area(folder,node(27,"",[],number(1)*2+b"\0"))
        else:
            (folder/"Item1.wid").write_bytes(card(folder,3,1,NAME,target,life_motion(0,1),uses=2,keycodes=[KEY]))
            write_next_area(folder,next_node(27,payload=b"\1\1\0"))
    from engine_test_client import engine_requests
    before,after = engine_requests(dict(command="start",path=str(path),party_size=1,member_levels=[3]),
                                   dict(command="use_item",member_slot=0,item_index=0))
    assert "result" in before and "result" in after,(before,after)
    before,after=before["result"],after["result"]
    assert before["members"][0]["items"][0]["remaining_uses"]==2,before
    expected_uses=2 if break_consume is False else 1
    assert after["members"][0]["items"][0]["remaining_uses"]==expected_uses,after
    assert before["skill_members"][0]["hp"]==after["skill_members"][0]["hp"],after
    assert before["phase"]==after["phase"]=="area",after
    if break_consume is not None:
        assert after["item_used"]["effect"]=="interrupted",after
        print(mode,"EffectBreak consumecard",break_consume,"2 ->",expected_uses,flush=True)
    else:
        print(mode, "field", ["None","User"][target], "2 -> 1, no HP change",flush=True)


def verify_break_battle(root, kind, consume):
    """The unspent flag survives an interrupted event and a saved battle."""
    from engine_test_client import engine_requests
    from wsn_card_move import result, event as wsn_event, line
    root.mkdir()
    path=root/"break.wsn"
    inn=root/"inn.json"
    inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn",version=7,name="Test",
        party=dict(money=0,backpack=[],members=[dict(name="Test",level=3,coupons={})]))),encoding="utf8")
    attr="" if consume is None else f' consumecard="{consume}"'
    command='<Effect type="Break"'+attr+'/>'
    grant=f'<Get type="{kind}" id="1" targets="Party"/><Start type="Battle" id="1"/>'
    talk='<Talk type="Message"><Text>Before break</Text></Talk>'
    with ZipFile(path,"w") as z:
        z.writestr("Summary.xml",'<Summary dataVersion="4" wsnversion="4"><Property><Name>Break test</Name><Author>Test</Author><StartAreaId>1</StartAreaId></Property></Summary>')
        z.writestr("Area/01.xml",'<Area><Property><Id>1</Id><Name>Test</Name></Property>'+wsn_event(line(grant))+'</Area>')
        pre='<Effect targetm="Party" effecttype="None" resisttype="Unfail"><Motions><Motion type="DealSkillCard" element="All"/></Motions></Effect>' if kind=="Skill" else "<Start/>"
        z.writestr("Battle/01.xml",'<Battle><Property><Id>1</Id><Name>Test</Name></Property><EnemyCards><EnemyCard><Property><Id>1</Id></Property></EnemyCard></EnemyCards>'+wsn_event(line(pre),5)+'</Battle>')
        z.writestr("CastCard/01.xml",'<CastCard><Property><Id>1</Id><Name>Enemy</Name><Level>1</Level><Life max="50">50</Life><Status><Bind duration="50"/></Status></Property></CastCard>')
        tag=kind+"Card"
        z.writestr(f"{tag}/01.xml",f'<{tag}><Property><Id>1</Id><Name>Probe</Name><Level>1</Level><Target>Enemy</Target><EffectType>None</EffectType><ResistType>Unfail</ResistType><UseLimit max="2">2</UseLimit></Property><Motions><Motion type="Damage" element="All" damagetype="Fixed" value="500"/></Motions>'+wsn_event(line(talk+command)) +f'</{tag}>')
    def uses(view):
        return (view["members"][0]["items"][0] if kind=="Item" else view["skill_members"][0]["skills"][0])["remaining_uses"]
    start=dict(command="start",path=str(path),inn_path=str(inn))
    ready,saved=result(start,dict(command="suspend"))
    count=uses(ready)
    assert count>1,ready
    idx=next(i for i,c in enumerate(ready["battle_hands"][0]) if c["name"]=="Probe")
    resume=dict(command="resume",inn_path=str(inn))
    _,_,pending,_=result(resume,dict(command="set_battle_action",member_slot=0,hand_index=idx,enemy_id=0),
                         dict(command="start_battle_round"),dict(command="suspend"))
    assert pending["message"]=="Before break",pending
    restored,finished=result(resume,CHOOSE)
    assert restored["message"]=="Before break",restored
    assert finished["phase"]=="battle" and finished["battle_round"]==2,finished
    assert uses(finished)==count-int(consume is not False),finished
    action,=[a for a in finished["battle_actions"] if a["card"]["name"]=="Probe"]
    assert action["effect"]=="interrupted",action
    assert finished["battle"]["enemies"][0]["targetable"],finished
    print("WSN battle",kind,"consumecard",consume,"uses",count,"->",uses(finished),"after resume",flush=True)


def verify(root):
    for mode in ("Classic","NEXT","WSN"):
        for match in (True,False):
            directory=root/(mode+str(match));directory.mkdir()
            observed=observe(fixture(directory,mode,match),mode)
            # WSN follows Reboot. Leave the unverified native Classic/NEXT
            # pre-ignition behavior unchanged pending native comparison.
            expected = ["global","hit-1","dead-1","global"] if match else ["dead-1"]
            if match and mode!="WSN":
                expected.append("hit-1")
            assert observed["round1"] == expected, observed
            assert observed["round2"] == (["global","hit-2","dead-2","victory"] if match else ["dead-2","victory"]), observed
            assert observed["final"]=="area",observed
            print(mode, match, "uses", observed["uses"], "round1", observed["round1"],
                  "round2", observed["round2"], flush=True)
        for target in (0,1):
            verify_field(root/(mode+"field"+str(target)),mode,target)
    for consume in (False,True):
        verify_field(root/("WSNBreak"+str(consume)),"WSN",0,consume)
    directory=root/"recovery";directory.mkdir()
    observe(fixture(directory,"WSN",True,revive=True),"WSN",revive=True)
    for kind in ("Item","Skill"):
        for consume in (False,True,None):
            verify_break_battle(root/(kind+"Break"+str(consume)),kind,consume)


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--export",type=Path,help="Write minimal scenarios to a new directory for native testing.")
    parser.add_argument("--record",type=Path,help="Record the six engine observations and full protocol transcript, not a native comparison.")
    args=parser.parse_args()
    if args.record:
        args.record.mkdir(parents=True)
        for mode in ("Classic","NEXT","WSN"):
            for match in (True,False):
                directory=args.record/(mode+str(match));directory.mkdir()
                scenario=fixture(directory,mode,match);trace=[]
                observation=observe(scenario.resolve(),mode,trace=trace)
                (directory/"RE-observation.json").write_text(json.dumps(dict(observation=observation,trace=trace),ensure_ascii=False,indent=2),encoding="utf8")
    elif args.export:
        args.export.mkdir(parents=True)
        for mode in ("Classic","NEXT","WSN"):
            for match in (True,False):
                directory=args.export/(mode+str(match));directory.mkdir()
                print(fixture(directory,mode,match))
    else:
        with tempfile.TemporaryDirectory() as tmp:
            verify(Path(tmp))
