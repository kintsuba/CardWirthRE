"""#137: ordinary suspend/resume, saved case replay, version-scoped coverage."""
from pathlib import Path
from tempfile import TemporaryDirectory
import json
from debug_checkpoints import Client,setup,fixture

def treasure(root):
    (root/"Area").mkdir(parents=True);(root/"ItemCard").mkdir()
    summary=root/"Summary.xml"
    summary.write_text('<Summary dataVersion="4"><Property><Name>Treasure</Name><StartAreaId>1</StartAreaId></Property><Flags><Flag default="False"><Name>Opened</Name><True>YES</True><False>NO</False></Flag></Flags></Summary>',encoding="utf8")
    grant='<Get type="Item" id="1" targets="Backpack"/>'
    area=root/"Area"/"1.xml"
    area.write_text('<Area><Property><Id>1</Id><Name>Room</Name></Property><MenuCards><MenuCard><Property><Name>Chest</Name></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><Branch type="Flag" flag="Opened"><Contents><Talk type="Message" name="○"><Text>Already opened</Text></Talk><Talk type="Message" name="×"><Text>Open?</Text><Contents><Start name="Open"><Contents><ContentsLine><Set type="Flag" flag="Opened" value="True"/>'+grant+'<Talk type="Message"><Text>Got treasure</Text></Talk></ContentsLine></Contents></Start><Talk type="Message" name="Leave"><Text>Leaving</Text></Talk></Contents></Talk></Contents></Branch></Contents></Event></Events></MenuCard><MenuCard><Property><Name>Finish</Name></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><End complete="True"/></Contents></Event></Events></MenuCard></MenuCards></Area>',encoding="utf8")
    (root/"ItemCard"/"1.xml").write_text('<ItemCard><Property><Id>1</Id><Name>Treasure</Name><Target>None</Target><EffectType>None</EffectType><ResistType>Unfail</ResistType><UseLimit max="0">0</UseLimit></Property></ItemCard>',encoding="utf8")
    return summary,area

def by(c,v,field,label):
    key="label"
    return c.request("choose" if field=="choices" else "click",id=next(x["id"] for x in v[field] if x[key]==label))

def replay(debug,case,mode="replay",**fields):
    c=Client(debug).__enter__();reconnected=False
    try:
        r=c.request("debug_run",debug_action="start",case_id=case,mode=mode,**fields)
        while r["status"] in ("running","reconnect"):
            if r["status"]=="reconnect":
                previous=c.p.pid;c.__exit__();c=Client(debug).__enter__()
                assert c.p.pid!=previous
                r=c.request("debug_run",debug_action="reconnect",run_id=r["run_id"]);reconnected=True
            else:r=c.request("debug_run",debug_action="step",run_id=r["run_id"])
        r["reconnected"]=reconnected
        return r
    finally:c.__exit__()

def main(root):
    inn=setup(root);original=inn.read_bytes()
    path,area=treasure(root/"Treasure");debug=root/"debug"
    with Client(debug) as c:
        c.request("debug_environment",debug_action="create",source_path=str(inn),name="treasure")
        r=c.request("start",path=str(path))
        r=by(c,r,"cards","Chest");r=by(c,r,"choices","Open")
        assert r["phase"]=="message",r
        r=by(c,r,"choices",r["choices"][0]["label"]);assert r["phase"]=="area",r
        r=c.request("debug_case",debug_action="cycle");assert r["case_resume_check"]["equal"],r["case_resume_check"]
        r=by(c,r,"cards","Chest");assert "Already opened" in r["message"],r
        r=by(c,r,"choices",r["choices"][0]["label"])
        r=by(c,r,"cards","Finish");assert r["finished"],r
        status=c.request("debug_case",debug_action="status");assert status["available"],status
        saved=c.request("debug_case",debug_action="save",name="Treasure");case=saved["id"]
        report=c.request("debug_diagnostics",debug_action="report",sections=["reward"])
        assert report["reward"]["saved"]["card_count"]==1,report
    assert inn.read_bytes()==original
    with Client(debug) as c:
        result=replay(debug,case);assert result["status"]=="passed" and result["reconnected"],result
        cov=c.request("debug_coverage",case_id=case,limit=200);assert cov["known"]>0 and cov["visited"]>0,cov
        assert any(row["state"]=="unvisited" for row in cov["rows"]),cov
        assert next(row for row in cov["rows"] if row["key"]==["area",1])["count"]==2,cov
        assert next(row for row in cov["rows"] if row["key"]==["event",["menu",1,0],0])["count"]==4,cov
        print("coverage",cov["known"],cov["visited"],cov["unknown"],flush=True)
        result=c.request("debug_run",debug_action="start",case_id=case)
        r=c.request("debug_run",debug_action="cancel",run_id=result["run_id"]);assert r["status"]=="cancelled",r
    with Client(debug) as c:
        # Changed second branch grants another item; first difference is after reinspection.
        old=area.read_text(encoding="utf8")
        area.write_text(old.replace('<Talk type="Message" name="○"><Text>Already opened</Text></Talk>','<Start name="○"><Contents><ContentsLine><Get type="Item" id="1" targets="Backpack"/><Talk type="Message"><Text>Already opened</Text></Talk></ContentsLine></Contents></Start>'),encoding="utf8")
        c.request("debug_run",debug_action="start",case_id=case,error="debug_case.rejected")
        r=replay(debug,case,"compare")
        assert r["status"]=="different" and r["step"]>=4,r
        assert any(x["field"]=="rewards" for x in r["first_difference"]["fields"]),r
        oldcov=c.request("debug_coverage",case_id=case,limit=200)
        assert oldcov["fingerprint"]==saved["fingerprint"] and oldcov["known"]==12 and any(x["state"]=="unvisited" for x in oldcov["rows"]),oldcov
        newcov=c.request("debug_coverage",case_id=case,fingerprint=r["fingerprint"],limit=200)
        assert newcov["fingerprint"]!=oldcov["fingerprint"],newcov
        area.write_text(old,encoding="utf8")
    assert inn.read_bytes()==original
    # Same capture saved or duplicated must not double-count its shared prefix.
    with Client(debug) as c:
        case_data=c.request("debug_case",debug_action="read",case_id=case)
        original_coverage=c.request("debug_coverage",case_id=case,limit=200)
        dup=c.request("debug_case",debug_action="duplicate",case_id=case,name="Copy")
        assert c.request("debug_coverage",case_id=case,limit=200)["rows"]==original_coverage["rows"]
        step=next(i+1 for i,v in enumerate(case_data["operations"]) if v["command"]=="cycle")
        expected=case_data["operations"][step-1]["expected"]["resume_check"]
        c.request("debug_case",debug_action="expect",case_id=dup["id"],step=step,field="resume_check",previous=expected,value={"equal":False})
        wrong=replay(debug,dup["id"]);assert wrong["status"]=="different" and wrong["step"]==step,wrong
        c.request("debug_case",debug_action="delete",case_id=dup["id"],name="Copy")
        a=replay(debug,case,"statistics");b=replay(debug,case,"statistics")
        assert a["status"]==b["status"]=="sample_completed" and a["seed"]!=b["seed"],(a,b)
        same=replay(debug,case,"sample_replay",sample_run_id=a["run_id"]);assert same["seed"]==a["seed"] and same["outcome"]==a["outcome"],(same,a)
    alt=root/"alt.json";raw=json.loads(inn.read_bytes());raw["party"]["members"]=raw["party"]["members"][:1];raw["party"]["members"][0]["level"]=7;alt.write_text(json.dumps(raw),encoding="utf8")
    alt_original=alt.read_bytes()
    with Client(debug) as c:
        c.request("debug_environment",debug_action="create",source_path=str(alt),name="One member")
        r=c.request("start",path=str(path));r=by(c,r,"cards","Chest");r=by(c,r,"choices","Leave");r=by(c,r,"choices",r["choices"][0]["label"])
        alternate=c.request("debug_case",debug_action="save",name="Leave chest")["id"]
    with Client(debug) as c:
        cov=c.request("debug_coverage",case_id=case,limit=200);assert cov["visited"]==cov["known"],cov
    cond=replay(debug,case,"condition",condition_case_id=alternate)
    assert cond["status"]=="sample_completed" and cond["condition_case"]==alternate and cond["seed"]!=a["seed"],cond
    assert alt.read_bytes()==alt_original
    # Native branch replay (no static denominator is asserted for binary formats).
    for fmt in ("Classic","NEXT"):
        path=fixture(root/fmt,fmt)
        with Client(debug) as c:
            c.request("debug_environment",debug_action="create",source_path=str(inn),name=fmt)
            r=c.request("start",path=str(path))
            r=by(c,r,"choices","A")
            assert r["phase"]=="message"
            case_id=c.request("debug_case",debug_action="save",name=fmt)["id"]
        v=replay(debug,case_id);assert v["status"]=="passed_prefix",v
        with Client(debug) as c:
            cov=c.request("debug_coverage",case_id=case_id)
            assert cov["known"]>0 and cov["visited"]>0,cov
    # Random opportunities and actual outcomes are independent of the trace ring.
    random=root/"Random";(random/"Area").mkdir(parents=True)
    (random/"Summary.xml").write_text('<Summary dataVersion="4"><Property><Name>Random</Name><StartAreaId>1</StartAreaId></Property></Summary>',encoding="utf8")
    (random/"Area"/"1.xml").write_text('<Area><Property><Id>1</Id></Property><MenuCards><MenuCard><Property><Name>Roll</Name></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><Branch type="Random" value="50"><Contents><Start name="○"><Contents><ContentsLine><Get type="Money" value="1"/><End complete="True"/></ContentsLine></Contents></Start><Start name="×"><Contents><ContentsLine><Get type="Money" value="2"/><End complete="True"/></ContentsLine></Contents></Start></Contents></Branch></Contents></Event></Events></MenuCard></MenuCards></Area>',encoding="utf8")
    with Client(debug) as c:
        c.request("debug_environment",debug_action="create",source_path=str(inn),name="Random")
        r=c.request("start",path=str(random/"Summary.xml"));r=by(c,r,"cards","Roll");assert r["finished"],r
        random_id=c.request("debug_case",debug_action="save",name="Random")["id"]
    samples=[replay(debug,random_id,"statistics") for _ in range(3)]
    assert len({v["seed"]["seed"] for v in samples})==3
    assert all(v["status"]=="sample_completed" and sum(x["count"] for x in v["outcome"]["random_checks"])==1 for v in samples),samples
    # Fixed recorded battle action and actual round count; the samples use
    # the same selected hand policy and stop rather than substituting a card.
    from card_battle_compatibility import fixture as battle_fixture
    from debug_diagnostics import run_input
    battle_root=root/"Battle";battle_root.mkdir()
    battle_path=battle_fixture(battle_root,"WSN",True)
    with Client(debug) as c:
        c.request("debug_environment",debug_action="create",source_path=str(inn),name="Battle")
        r=run_input(c,c.request("start",path=str(battle_path)));assert r["phase"]=="battle",r
        for owner,hand in enumerate(r["battle_hands"]):
            selected=next((i for i,card in enumerate(hand) if card.get("name")=="Probe"),None)
            if selected is not None:c.request("set_battle_action",member_slot=owner,hand_index=selected,enemy_id=0)
        r=run_input(c,c.request("start_battle_round"))
        rcase=c.request("debug_case",debug_action="save",name="Battle")["id"]
    battle=replay(debug,rcase);assert battle["status"] in ("passed","passed_prefix") and battle["outcome"]["rounds"]>=1,battle
    assert inn.read_bytes()==original
    print("PASS WSN treasure, separate RE process resume, modified edition, independent samples, random checks, battle and Classic/NEXT replay")
if __name__=="__main__":
    with TemporaryDirectory() as tmp:main(Path(tmp))
