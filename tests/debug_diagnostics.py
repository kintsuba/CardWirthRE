"""Real isolated RE diagnostics: battle replay, reward rollback, privacy and bounds."""
from pathlib import Path
from tempfile import TemporaryDirectory
import json
from debug_checkpoints import Client,setup
from debug_stepping import until_input
from card_battle_compatibility import fixture as combat_fixture
from suspend_area import wsn_battle_fixture
from wsn_common_functions import fixture as wsn_fixture

def read(c,**kw):return c.request("debug_diagnostics",debug_action="read",**kw)
def all_rows(c,**kw):
    after=0;rows=[]
    for _ in range(10):
        r=read(c,after=after,limit=100,**kw);rows.extend(r.get("rows",[]))
        if not r.get("has_more"):return rows
        assert r["cursor"]>after,r;after=r["cursor"]
    raise AssertionError("pagination")
def run_input(c,r):
    for _ in range(80):
        if r.get("phase") in ("debug_paused","debug_yield"):r,_=until_input(c,r,"resume")
        elif r.get("phase")=="message":r=c.request("choose",id=r["choices"][0]["id"])
        elif r.get("phase")=="wait":r=c.request("ack_wait",wait_id=r["wait_id"])
        else:return r
    raise AssertionError("input loop")

def rewards(root,inn):
    p=root/"rewards.wsn"
    def money(value,kind="Get"):return f'<{kind} type="Money" value="{value}"/>'
    wsn_fixture(p,'<Talk type="Message"><Text>Secret dialogue</Text><Contents>'
        +'<Start name="A"><Contents><ContentsLine>'+money(100)+money(100)+money(40,"Lose")+'<Get type="Gossip" gossip="Secret gossip"/><End complete="True"/></ContentsLine></Contents></Start>'
        +'<Start name="B"><Contents><ContentsLine>'+money(25)+'<End complete="True"/></ContentsLine></Contents></Start>'
        +'</Contents></Talk>')
    with Client(root/"debug") as c:
        c.request("debug_environment",debug_action="create",source_path=str(inn),name="reward")
        r=c.request("start",path=str(p));assert r["phase"]=="message",r
        pt=c.cp("save",name="before")["checkpoint"]
        # Missing resource is recorded without affecting the trial.
        c.request("scenario_material",path="missing.bmp",kind="image")
        assert read(c)["warnings"][0]["reason"]=="missing"
        c.request("scenario_material",path="Black.bmp",kind="image")
        assert any(x["reason"]=="shared_fallback" for x in read(c)["warnings"]),read(c)
        r=c.request("choose",id=next(x["id"] for x in r["choices"] if x["label"]=="A"))
        r=run_input(c,r)
        a=read(c,limit=100);print("reward A",a["saved_rewards"],flush=True)
        moneyrows=[x for x in a["saved_rewards"] if x["key"]["kind"]=="money" and x["key"]["owner"]=="party"]
        assert moneyrows[0]["delta"]==160,a
        changes=[x["data"]["change"]["delta"] for x in all_rows(c,kind="reward") if x["data"]["change"]["key"]=={"kind":"money","owner":"party"}]
        assert changes==[100,100,-40],changes
        report=c.request("debug_diagnostics",debug_action="report",sections=["battle","reward","comparison","warning"])
        assert report["warning_counts_by_reason"]=={"missing":1,"shared_fallback":1},report
        dump=json.dumps(report,ensure_ascii=False)
        assert "Secret" not in dump and str(inn) not in dump and c.keys["environment_id"] not in dump
        r=c.cp("restore",checkpoint_id=pt["id"])
        d=read(c);assert d["saved_rewards"] is None and d["comparison"]["fields"],d
        r=c.request("choose",id=next(x["id"] for x in r["choices"] if x["label"]=="B"))
        r=run_input(c,r);b=read(c,limit=100)
        assert next(x for x in b["saved_rewards"] if x["key"]=={"kind":"money","owner":"party"})["delta"]==25,b
        assert not any(x["data"]["change"]["delta"]==100 for x in all_rows(c,kind="reward")),b
    print("reward sources, saved delta, restore rollback, warnings and privacy passed")

def battle(root,inn,fmt):
    sub=root/fmt;sub.mkdir()
    p=combat_fixture(sub,fmt,True)
    with Client(root/"debug") as c:
        c.request("debug_environment",debug_action="create",source_path=str(inn),name=fmt)
        r=run_input(c,c.request("start",path=str(p)))
        assert r["phase"]=="battle",r
        pt=c.cp("save",name="round")["checkpoint"]
        point=c.request("debug_battle",debug_action="round_point",battle_instance=1,round=1);assert point["exact"],point
        for slot,hand in enumerate(r["battle_hands"]):
            card=next((i for i,x in enumerate(hand) if x.get("name")=="Probe"),None)
            if card is not None:c.request("set_battle_action",member_slot=slot,hand_index=card,enemy_id=0)
        end=run_input(c,c.request("start_battle_round"))
        rows=all_rows(c)
        kinds={x["kind"] for x in rows}
        assert {"battle_start","round","queued_action","action","target_effect","death_event"}.issubset(kinds),kinds
        assert any(x["data"].get("after_hp")==0 for x in rows if x["kind"]=="target_effect"),rows
        results=[x for x in rows if x["kind"]=="action_result" and x["data"]["actor"]["kind"]=="party"]
        assert results and all(x["actor"]==x["data"]["actor"] and "slot" in x["actor"] for x in results),results
        filtered=all_rows(c,actor=results[0]["actor"])
        assert results[0] in filtered,filtered
        a=c.cp("restore",checkpoint_id=pt["id"])
        assert a["battle_hands"]==r["battle_hands"],a
        assert not any(x["kind"]=="action" for x in all_rows(c))
        print(fmt,"battle source, target outcome and restore passed")

def override(root,inn):
    p=wsn_battle_fixture(root/"override")
    cast=p.parent/"CastCard"/"Cast1.xml"
    cast.write_text(cast.read_text(encoding="utf8").replace('<Status><Bind duration="10"/></Status>','').replace('<Life max="12">12</Life>','<Life max="999">999</Life>'),encoding="utf8")
    with Client(root/"debug") as c:
        c.request("debug_environment",debug_action="create",source_path=str(inn),name="override")
        r=run_input(c,c.request("start",path=str(p)))
        assert r["phase"]=="battle",r
        options=c.request("debug_battle",debug_action="read")
        if not options["options"]:
            for slot,hand in enumerate(r["battle_hands"]):
                if hand:c.request("set_battle_action",member_slot=slot,hand_index=0)
            r=run_input(c,c.request("start_battle_round"));assert r["phase"]=="battle",r
            options=c.request("debug_battle",debug_action="read")
        assert options["options"],options
        o=options["options"][0];key={k:options[k] for k in ("battle_instance","battle_id","round","order_generation")}
        req=dict(key,actor=o["actor"],hand_index=o["hand_index"],card=o["card"],target=o["targets"][0])
        c.request("debug_battle",debug_action="set",**(req|{"round":req["round"]+1}),error="debug_diagnostics.rejected")
        checkpoint=c.cp("save",name="order source")["checkpoint"]
        current=c.cp("restore",checkpoint_id=checkpoint["id"])
        assert c.keys["debug_generation"]!=req["order_generation"]
        c.request("debug_battle",debug_action="set",**req,error="debug_diagnostics.rejected")
        fresh=c.request("debug_battle",debug_action="read");assert fresh["options"],fresh
        req["order_generation"]=fresh["order_generation"]
        c.request("debug_battle",debug_action="set",**req)
        report=c.request("debug_diagnostics",debug_action="report",sections=["operations"])
        assert report["intervention"]=={"performed":True,"count":1,"types":{"battle_action":1}},report
        r=run_input(c,c.request("start_battle_round"))
        assert len(all_rows(c,kind="override_applied"))==1
    print("one-use cast override, stale round rejection passed")

def attached_and_origin(root,inn):
    from zipfile import ZipFile
    p=root/"pets.wsn"
    with ZipFile(p,"w") as z:
        z.writestr("Summary.xml",'<Summary dataVersion="4"><Property><Name>Private scenario</Name><StartAreaId>1</StartAreaId></Property></Summary>')
        z.writestr("Area/1.xml",'<Area><Property><Id>1</Id><Name>Room</Name></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine><Get type="Money" value="100"/><Get type="Beast" id="1" targets="Party"/><Talk type="Message"><Text>private dialogue</Text></Talk><End complete="True"/></ContentsLine></Contents></Event></Events></Area>')
        z.writestr("BeastCard/1.xml",'<BeastCard><Property><Id>1</Id><Name>Private pet</Name><Target>Party</Target><EffectType>None</EffectType><ResistType>Unfail</ResistType><Attachment>True</Attachment><UseLimit>5</UseLimit></Property><Motions><Motion type="Heal" element="All" damagetype="Fixed" value="1"/></Motions></BeastCard>')
    with Client(root/"debug") as c:
        c.request("debug_environment",debug_action="create",source_path=str(inn),name="pets")
        r=c.request("start",path=str(p));assert r["phase"]=="message",r
        snap=read(c,include_origins=True,limit=100)
        beast=[v for v in snap["rewards"] if v["key"].get("card_kind")=="beast" and v["key"]["kind"]=="card"]
        assert sum(v["delta"] for v in beast)==3 and not snap["reward_incomplete"],snap
        money=next(v for v in snap["rows"] if v["kind"]=="reward" and v["data"]["change"]["key"]=={"kind":"money","owner":"party"})
        origin=money["source_trace"]
        assert origin["entries"][-1]["location"] is not None,origin
        point=c.cp("save",name="pet point")["checkpoint"]
        r=c.cp("restore",checkpoint_id=point["id"])
        restored=c.request("debug_diagnostics",debug_action="origin",diagnostic_seq=money["seq"])
        assert restored["available"] and restored["trace"]==origin,restored
        rows=all_rows(c,include_origins=True)
        assert next(v for v in rows if v["seq"]==money["seq"])["source_trace"]==origin
        c.request("choose",id=r["choices"][0]["id"])
        saved=read(c,limit=100)
        beasts=[v for v in saved["saved_rewards"] if v["key"].get("card_kind")=="beast" and v["key"]["kind"]=="card"]
        assert sum(v["delta"] for v in beasts)==3 and not saved["reward_incomplete"],saved
        # Verify only one reward per member, not grant + return duplicate.
        assert sum(v["data"]["change"]["delta"] for v in all_rows(c,kind="reward") if v["data"]["change"]["key"].get("card_kind")=="beast" and v["data"]["change"]["key"]["kind"]=="card")==3
        report=c.request("debug_diagnostics",debug_action="report",sections=["reward","operations"])
        assert "Private" not in json.dumps(report) and "private dialogue" not in json.dumps(report),report
        assert report["reward"]["saved"]["card_count"]==3 and report["operations"]["entries"],report
    print("live and persisted attached beasts, archived origin after restore, redacted operations passed")

def intervention_report(root,inn):
    folder=root/"intervene-report";(folder/"Area").mkdir(parents=True)
    (folder/"Summary.xml").write_text('<Summary dataVersion="4"><Property><Name>Private work</Name><StartAreaId>1</StartAreaId></Property><Flags><Flag default="False"><Name>Private flag</Name><True>Y</True><False>N</False></Flag></Flags></Summary>',encoding="utf8")
    (folder/"Area"/"1.xml").write_text('<Area><Property><Id>1</Id><Name>Room</Name></Property><MenuCards><MenuCard><Property><Name>Check</Name></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><Talk type="Message"><Text>Private dialogue</Text></Talk></Contents></Event></Events></MenuCard></MenuCards></Area>',encoding="utf8")
    with Client(root/"debug") as c:
        c.request("debug_environment",debug_action="create",source_path=str(inn),name="report")
        c.request("start",path=str(folder/"Summary.xml"))
        c.cp("intervene",variable_kind="flags",name="Private flag",value=True)
        report=c.request("debug_diagnostics",debug_action="report",sections=[])
        assert report["intervention"]=={"performed":True,"count":1,"types":{"variable_flag":1}},report
        assert "Private flag" not in json.dumps(report),report
    print("intervention metadata always present, even with no selected sections")

def bounds(root,inn):
    p=root/"bounded.wsn"
    wsn_fixture(p,'<ContentsLine>'+'<Get type="Money" value="1"/>'*540+'<Talk type="Message"><Text>Bounded</Text></Talk></ContentsLine>')
    with Client(root/"debug") as c:
        c.request("debug_environment",debug_action="create",source_path=str(inn),name="bounded")
        c.request("debug_step",debug_action="configure",enabled=True,pause=True,conditions=[])
        r=c.request("start",path=str(p))
        assert r["phase"]=="debug_paused" and read(c)["pending"]
        r,_=until_input(c,r,"resume");assert r["phase"]=="message",r
        d=read(c);assert d["dropped"]>0 and d["gap"],d
        assert len(all_rows(c))<=512
        assert next(v for v in d["rewards"] if v["key"]=={"kind":"money","owner":"party"})["delta"]==540,d
    print("bounded history, pending and independent net reward passed")

if __name__=="__main__":
    with TemporaryDirectory() as tmp:
        root=Path(tmp);inn=setup(root);old=inn.read_bytes()
        rewards(root,inn)
        for fmt in ("Classic","NEXT","WSN"):battle(root,inn,fmt)
        override(root,inn)
        bounds(root,inn)
        attached_and_origin(root,inn)
        intervention_report(root,inn)
        assert inn.read_bytes()==old
