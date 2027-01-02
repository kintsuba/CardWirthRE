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

def speaker_treasure(root):
    path,area=treasure(root)
    (root/"Package").mkdir()
    pack=root/"Package"/"2.xml"
    area.write_text(area.read_text(encoding="utf8").replace('<Get type="Item"','<Call type="Package" call="2"/><Get type="Item"').replace('<Talk type="Message"><Text>Got treasure','<Talk type="Message" path="??Selected"><Text>Got treasure'),encoding="utf8")
    pack.write_text('<Package><Property><Id>2</Id><Name>Speaker</Name></Property><Events><Event><Contents><ContentsLine><Start/><Branch type="Coupon" coupon="Warrior" targets="Random"><Contents><Start name="&#9675;"/><Start name="&#215;"/></Contents></Branch></ContentsLine></Contents></Event></Events></Package>',encoding="utf8")
    return path,area,pack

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

def archive_compare(root, inn, path, area):
    from zipfile import ZipFile
    import hashlib
    archive = root / "cases.zip"
    debug = root / "archive-debug"
    def pack(label):
        with ZipFile(archive, "w") as z:
            for file in path.parent.rglob("*"):
                if file.is_file():
                    data = file.read_bytes()
                    if file == area:
                        data = data.replace(b"Chest", label)
                    z.writestr("Treasure/" + file.relative_to(path.parent).as_posix(), data)
    pack(b"Chest")
    revision = hashlib.sha256(archive.read_bytes()).hexdigest()
    with Client(debug) as c:
        c.request("debug_environment", debug_action="create", source_path=str(inn), name="archive")
        view = c.request("start", path=str(archive), archive_member="Treasure/Summary.xml",
                         archive_revision=revision, scenario_version="poster:packed:" + revision)
        by(c, view, "cards", "Chest")
        case = c.request("debug_case", debug_action="save", name="archive")["id"]
    result = replay(debug, case, "compare")
    assert result["status"] == "passed_prefix", result
    pack(b"New Chest")
    with Client(debug) as c:
        c.request("debug_run", debug_action="start", case_id=case, error="debug_case.rejected")
    result = replay(debug, case, "compare")
    assert result["status"] == "different" and result["step"] == 0, result
    assert any(d["field"] == "cards" for d in result["first_difference"]["fields"]), result

def main(root):
    inn=setup(root);original=inn.read_bytes()
    path,area=treasure(root/"Treasure");debug=root/"debug"
    archive_compare(root, inn, path, area)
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

def review_regressions(root):
    root.mkdir()
    inn=setup(root);original=inn.read_bytes();debug=root/"debug"
    path,area=treasure(root/"Damage")
    grant='<Get type="Item" id="1" targets="Backpack"/>'
    effect='<Effect targetm="Party" resisttype="Unfail" effecttype="None" visual="None"><Motions><Motion type="Damage" damagetype="Fixed" value="1"/></Motions></Effect>'
    old=area.read_text(encoding="utf8").replace(grant,effect)
    area.write_text(old,encoding="utf8")
    with Client(debug) as c:
        c.request("debug_environment",debug_action="create",source_path=str(inn),name="damage")
        r=c.request("start",path=str(path))
        r=by(c,r,"cards","Chest");r=by(c,r,"choices","Open")
        r=by(c,r,"choices",r["choices"][0]["label"])
        r=c.request("debug_case",debug_action="cycle")
        assert r["case_resume_check"]["equal"],r["case_resume_check"]
        saved=c.request("debug_case",debug_action="save",name="damage");case=saved["id"]
    with Client(debug) as c:
        data=c.request("debug_case",debug_action="read",case_id=case)
        assert data["case"]["observed_finished"] is False
        assert data["case"]["initial"]["members"][0]["status"]["hp"]>data["operations"][1]["expected"]["members"][0]["status"]["hp"]
        oldcov=c.request("debug_coverage",case_id=case)
        step=len(data["operations"])
        c.request("debug_case",debug_action="expect",case_id=case,step=step,field="finished",previous=False,value=True)
        newcov=c.request("debug_coverage",case_id=case)
        assert oldcov["complete_trials"]==newcov["complete_trials"]==0 and oldcov["partial_trials"]==newcov["partial_trials"]==1,(oldcov,newcov)
        c.request("debug_case",debug_action="expect",case_id=case,step=step,field="finished",previous=True,value=False)
    r=replay(debug,case);assert r["status"]=="passed_prefix",r
    area.write_text(old.replace('value="1"/>','value="8"/>'),encoding="utf8")
    r=replay(debug,case,"compare");assert r["status"]=="different",r
    diff=next(x for x in r["first_difference"]["fields"] if x["field"]=="members")
    assert diff["expected"][0]["status"]["hp"]!=diff["actual"][0]["status"]["hp"],diff
    area.write_text(old,encoding="utf8")
    # A source edit before ordinary resume is permanently latched even when reverted.
    with Client(debug) as c:
        c.request("debug_environment",debug_action="create",source_path=str(inn),name="source")
        r=c.request("start",path=str(path));r=by(c,r,"cards","Chest")
        area.write_text(old.replace("Chest","Edited"),encoding="utf8")
        c.request("debug_case",debug_action="cycle",error="debug_checkpoint.source_changed")
        area.write_text(old,encoding="utf8")
        assert c.request("debug_case",debug_action="status")["available"] is False
        c.request("debug_case",debug_action="save",name="mixed",error="debug_case.rejected")
        assert c.cp("list")["source_verified"] is False
    # Fill the managed store without running 256 scenarios. Capacity is global,
    # an individual deletion belongs to its case, and deleting a case cascades.
    folder=debug/"cases"
    with Client(debug) as c:
        dup=c.request("debug_case",debug_action="duplicate",case_id=case,name="Copy")["id"]
        current=c.request("debug_run",debug_action="list",case_id=case)["runs"]
        template=json.loads((folder/(current[0]["run_id"]+".result")).read_bytes())
        n=len(list(folder.glob("*.result")))
        for i in range(256-n):
            data=dict(template,run_id=f"{i:032x}",case_id=case)
            (folder/(data["run_id"]+".result")).write_text(json.dumps(data),encoding="utf8")
        cap=c.request("debug_case",debug_action="list")["result_capacity"];assert cap==dict(limit=256,used=256,remaining=0),cap
        c.request("debug_run",debug_action="start",case_id=dup,error="debug_case.rejected")
        c.request("debug_run",debug_action="delete",case_id=dup,run_id=current[0]["run_id"],error="debug_case.rejected")
        out=c.request("debug_run",debug_action="delete",case_id=case,run_id=current[0]["run_id"])
        assert out["deleted_results"]==1 and out["result_capacity"]["remaining"]==1,out
        r=replay(debug,dup);assert r["status"]=="passed_prefix",r
        d=c.request("debug_case",debug_action="delete",case_id=case,name="damage")
        assert d["deleted_results"]==255 and d["result_capacity"]["used"]==1,d
        r=replay(debug,dup,"statistics");assert r["status"]=="sample_completed",r
        d=c.request("debug_run",debug_action="delete_all",case_id=dup)
        assert d["deleted_results"]==2 and d["result_capacity"]["remaining"]==256,d
        # Legacy orphan with no case can be reclaimed globally.
        orphan=dict(template,run_id="f"*32)
        (folder/(orphan["run_id"]+".result")).write_text(json.dumps(orphan),encoding="utf8")
        header=c.request("debug_run",debug_action="list",all=True)["runs"][0]
        assert header["case_id"]==case and "outcome" not in header and "first_difference" not in header,header
        d=c.request("debug_run",debug_action="delete_all",all=True)
        assert d["deleted_results"]==1 and d["result_capacity"]["used"]==0,d
    # Older records cannot claim reliable member comparisons or observed completion.
    p=folder/(dup+".case");old_case=json.loads(p.read_bytes());old_case.pop("observed_finished")
    old_case["observed"]={json.dumps(["area",1],separators=(",",":")):1}
    p.write_text(json.dumps(old_case),encoding="utf8")
    with Client(debug) as c:
        assert c.request("debug_case",debug_action="read",case_id=dup)["case"]["requires_rerecord"]
        cov=c.request("debug_coverage",case_id=dup);assert cov["unknown_trials"]==1 and cov["complete_trials"]==0,cov
        c.request("debug_run",debug_action="start",case_id=dup,mode="compare",error="debug_case.rejected")
    assert inn.read_bytes()==original
    print("PASS review: member HP comparison, source taint, immutable completion, capacity and scoped deletion",flush=True)

def speaker_and_step_regressions(root):
    root.mkdir()
    inn=setup(root);debug=root/"debug"
    raw=json.loads(inn.read_bytes())
    for i,label in enumerate(("Thief","Warrior","Mage")):raw["party"]["members"][i]["coupons"]={label:1}
    inn.write_text(json.dumps(raw),encoding="utf8");original=inn.read_bytes()
    path,area,pack=speaker_treasure(root/"game")
    source=pack.read_text(encoding="utf8");authored=area.read_text(encoding="utf8")
    def open_chest(c):
        c.request("debug_environment",debug_action="create",source_path=str(inn),name="author")
        r=c.request("start",path=str(path));r=by(c,r,"cards","Chest")
        return by(c,r,"choices","Open")
    def record(name,expected_slot):
        with Client(debug) as c:
            r=open_chest(c)
            assert r.get("speaker_slot")==expected_slot,r
            before=c.request("debug_case",debug_action="status")
            assert before["available"]
            assert not c.request("debug_step",debug_action="status")["enabled"]
            c.request("debug_step",debug_action="configure",enabled=False)
            c.request("debug_step",debug_action="configure",enabled=True,conditions=[{}],error="debug_step.rejected")
            c.request("debug_step",debug_action="continue",error="debug_step.stale_continuation")
            assert c.request("debug_case",debug_action="status")==before
            saved=c.request("debug_case",debug_action="save",name=name)
            with Client(debug) as manager:
                data=manager.request("debug_case",debug_action="read",case_id=saved["id"])
            assert not data["case"]["requires_rerecord"]
            expected=data["operations"][1]["expected"]
            assert expected["selected"]=={"kind":"party","slot":1},expected
            assert expected["speaker"]==({"kind":"party","slot":expected_slot} if expected_slot is not None else None),expected
            # Ordinary conversation suspend/resume preserves independent identities.
            r=c.request("debug_case",debug_action="cycle")
            assert r["case_resume_check"]["equal"],r["case_resume_check"]
            saved=c.request("debug_case",debug_action="save",name=name+" after cycle")
            return saved["id"]
    case=record("warrior",1)
    r=replay(debug,case);assert r["status"]=="passed_prefix" and r["reconnected"],r
    pack.write_text(source.replace("Warrior","Thief"),encoding="utf8")
    r=replay(debug,case,"compare")
    assert r["status"]=="different" and r["step"]==2,r
    fields={v["field"]:v for v in r["first_difference"]["fields"]}
    for field in ("speaker","selected"):
        assert fields[field]["expected"]=={"kind":"party","slot":1} and fields[field]["actual"]=={"kind":"party","slot":0},fields
    # Same speaker text and same selection, change the portrait speaker alone.
    pack.write_text(source,encoding="utf8")
    area.write_text(authored.replace('path="??Selected"','path="??Unselected"'),encoding="utf8")
    r=replay(debug,case,"compare")
    assert r["status"]=="different" and r["step"]==2,r
    fields={v["field"]:v for v in r["first_difference"]["fields"]}
    assert "speaker" in fields and "selected" not in fields,fields
    # A selection change without a character speaker is also observable.
    area.write_text(authored.replace(' path="??Selected"',''),encoding="utf8")
    silent=record("selection without speaker",None)
    pack.write_text(source.replace("Warrior","Thief"),encoding="utf8")
    r=replay(debug,silent,"compare")
    assert r["status"]=="different" and r["step"]==2,r
    fields={v["field"]:v for v in r["first_difference"]["fields"]}
    assert "selected" in fields and "speaker" not in fields,fields
    # Cases from the previous schema preserve observed coverage but cannot
    # claim strict equality of speaker/selection, even if completion exists.
    with Client(debug) as c:
        legacy=c.request("debug_case",debug_action="duplicate",case_id=case,name="old schema")["id"]
        p=debug/"cases"/(legacy+".case");row=json.loads(p.read_bytes())
        row["steps"][1]["expected"].pop("speaker")
        p.write_text(json.dumps(row),encoding="utf8")
        assert c.request("debug_case",debug_action="read",case_id=legacy)["case"]["requires_rerecord"]
        c.request("debug_run",debug_action="start",case_id=legacy,mode="compare",error="debug_case.rejected")
    # A real debugger enable invalidates the recording, even if disabled later.
    pack.write_text(source,encoding="utf8");area.write_text(authored,encoding="utf8")
    with Client(debug) as c:
        open_chest(c)
        c.request("debug_step",debug_action="configure",enabled=True,pause=False,conditions=[])
        assert not c.request("debug_case",debug_action="status")["available"]
        c.request("debug_step",debug_action="configure",enabled=False)
        c.request("debug_case",debug_action="save",name="stepped",error="debug_case.rejected")
    with Client(debug) as c:
        c.request("debug_environment",debug_action="create",source_path=str(inn),name="already stepping")
        c.request("debug_step",debug_action="configure",enabled=True,pause=False,conditions=[])
        r=c.request("start",path=str(path));r=by(c,r,"cards","Chest")
        assert not c.request("debug_case",debug_action="status")["available"]
    # Both binary interpreters also preserve speaker and selection independently.
    from dialogue import field,node
    from coupon_roundtrip import write_summary,write_classic_area,write_next_area,next_node,next_text,next_message
    for fmt in ("Classic","NEXT"):
        folder=root/fmt
        write_summary(folder,40000 if fmt=="Classic" else 70000,fmt)
        if fmt=="Classic":
            tail=node(6,"",[],field("")+field("End"))
            other=lambda token:node(6,"",[tail],field(token)+field("Same words"))
            write=lambda token:write_classic_area(folder,node(6,"",[other(token)],field("??Selected")+field("First")))
            before,after="??Unselected","??Selected"
        else:
            tail=next_message("End")
            def talk(n,line,child,select=False):
                return next_node(40,children=[child],payload=bytes([n,1])+next_text("")+next_text(line)+bytes([select]))
            write=lambda token:write_next_area(folder,talk(1,"First",talk(token,"Same words",tail),True))
            before,after=2,0
        write(before)
        with Client(debug) as c:
            c.request("debug_environment",debug_action="create",source_path=str(inn),name=fmt)
            start=c.request("start",path=str(folder/"Summary.wsm"))
            other_view=c.request("choose",id=start["choices"][0]["id"])
            assert start["speaker_slot"]!=other_view["speaker_slot"],(fmt,start,other_view)
            case=c.request("debug_case",debug_action="save",name=fmt)["id"]
        with Client(debug) as manager:
            data=manager.request("debug_case",debug_action="read",case_id=case)
        initial=data["case"]["initial"];actual=data["operations"][0]["expected"]
        assert initial["speaker"]==initial["selected"]==actual["selected"],(fmt,initial,actual)
        assert actual["speaker"]=={"kind":"party","slot":other_view["speaker_slot"]},actual
        assert replay(debug,case)["status"]=="passed_prefix"
        write(after)
        result=replay(debug,case,"compare")
        assert result["status"]=="different" and result["step"]==1,result
        fields={v["field"] for v in result["first_difference"]["fields"]}
        assert "speaker" in fields and "selected" not in fields,(fmt,fields)
    assert inn.read_bytes()==original
    print("PASS review: independent speaker/selected comparison (WSN, Classic, NEXT), ordinary resume, legacy case protection and read-only step status",flush=True)

if __name__=="__main__":
    with TemporaryDirectory() as tmp:
        main(Path(tmp));review_regressions(Path(tmp)/"review");speaker_and_step_regressions(Path(tmp)/"author")
