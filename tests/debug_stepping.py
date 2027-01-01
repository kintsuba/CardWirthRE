"""Cooperative scenario debugger: real JSONL protocol boundaries and replay."""
from pathlib import Path
from tempfile import TemporaryDirectory
from debug_checkpoints import Client,setup,fixture

def step(c,r,mode):
    return c.request("debug_step",debug_action="continue",continuation_id=r["continuation_id"],mode=mode)

def until_input(c,r,mode="in"):
    stops=[]
    for _ in range(500):
        phase=r.get("phase","finished")
        if phase=="debug_yield":r=step(c,r,"slice")
        elif phase=="debug_paused":
            stops.append(r)
            assert not r["can_save"]
            r=step(c,r,mode)
        else:return r,stops
    raise AssertionError("too many steps")

def packet(root):
    (root/"Area").mkdir(parents=True)
    (root/"Package").mkdir()
    p=root/"Summary.xml"
    p.write_text('<Summary dataVersion="4"><Property><Name>Nested</Name><Author>Tester</Author><StartAreaId>1</StartAreaId></Property><Flags><Flag default="False"><Name>Probe</Name><True>Y</True><False>N</False></Flag></Flags></Summary>',encoding="utf8")
    (root/"Area"/"1.xml").write_text('<Area><Property><Id>1</Id><Name>Root</Name></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine><Start/><Call type="Package" call="2"/><Call type="Package" call="2"/><Talk type="Message"><Text>done</Text></Talk><End complete="True"/></ContentsLine></Contents></Event></Events></Area>',encoding="utf8")
    (root/"Package"/"2.xml").write_text('<Package><Property><Id>2</Id><Name>A</Name></Property><Events><Event><Contents><ContentsLine><Start/><Call type="Package" call="3"/><Get type="Money" value="2"/></ContentsLine></Contents></Event></Events></Package>',encoding="utf8")
    (root/"Package"/"3.xml").write_text('<Package><Property><Id>3</Id><Name>B</Name></Property><Events><Event><Contents><ContentsLine><Start/><Set type="Flag" flag="Probe" value="True"/><Set type="Flag" flag="Probe" value="True"/><Set type="Flag" flag="Probe" value="False"/><Get type="Money" value="3"/><Wait value="1"/></ContentsLine></Contents></Event></Events></Package>',encoding="utf8")
    return p

def open_trial(c,inn,name):
    return c.request("debug_environment",debug_action="create",source_path=str(inn),name=name)

def nested(root,inn):
    p=packet(root/"nested")
    with Client(root/"debug") as c:
        open_trial(c,inn,"baseline")
        baseline=c.request("start",path=str(p))
        if baseline["phase"]=="wait":
            while baseline["phase"]=="wait":baseline=c.request("ack_wait",wait_id=baseline["wait_id"])
        assert baseline["phase"]=="message" and baseline["money"]==10,baseline
    with Client(root/"debug") as c:
        open_trial(c,inn,"step")
        c.request("debug_step",debug_action="configure",enabled=True,pause=True,conditions=[])
        r=c.request("start",path=str(p))
        assert r["phase"]=="debug_paused" and not r["can_save"] and not r["can_step_return"],r
        trace=c.request("debug_trace_read",details=True)
        assert not [x for x in trace["pending_entries"] if x["kind"]=="content"],trace
        status=c.request("debug_step",debug_action="status")
        assert status["continuation_id"]==r["continuation_id"]
        c.request("debug_step",debug_action="continue",mode="return",continuation_id=r["continuation_id"],error="debug_step.rejected")
        c.request("debug_step",debug_action="continue",mode="in",continuation_id=r["continuation_id"]+99,error="debug_step.stale_continuation")
        c.request("debug_step",debug_action="configure",enabled=True,conditions=[dict(id="long",enabled=True,kind="variable",variable_kind="flag",scope="scenario",name="あ"*180)],error="debug_step.rejected")
        assert c.request("debug_step",debug_action="status")["continuation_id"]==r["continuation_id"]
        c.request("debug_step",debug_action="configure",enabled=True,conditions=[dict(id="long",enabled=True,kind="variable",variable_kind="flag",scope="scenario",name="あ"*170+"ab")])
        c.request("debug_step",debug_action="configure",enabled=True,conditions=[])
        c.request("choose",id=0,error="debug_step.rejected")
        c.request("debug_checkpoint",debug_action="restore",checkpoint_id="1"*32,error="debug_step.rejected")
        r=step(c,r,"in")
        assert r["command"]=="PackageCall",r
        first_call=r["position"]
        r=step(c,r,"in")
        assert r["phase"]=="debug_paused" and len(r["frames"])==2,r
        # Enter the nested package and return to A, without repeating the grant.
        r=step(c,r,"in")
        assert r["command"]=="PackageCall" and len(r["frames"])==2,r
        r=step(c,r,"in")
        assert len(r["frames"])==3,r
        b_id=r["frames"][-1]["id"]
        r=step(c,r,"return")
        while r["phase"] in ("wait","debug_yield"):
            r=c.request("ack_wait",wait_id=r["wait_id"]) if r["phase"]=="wait" else step(c,r,"slice")
        assert len(r["frames"])==2 and r["frames"][-1]["id"]!=b_id,r
        r=step(c,r,"in")
        assert len(r["frames"])==1 and r["command"]=="PackageCall",r
        # Step over the second package, including any authored input wait.
        r=step(c,r,"over")
        while r["phase"] in ("wait","debug_yield"):
            r=c.request("ack_wait",wait_id=r["wait_id"]) if r["phase"]=="wait" else step(c,r,"slice")
        assert r["command"]=="Message" and len(r["frames"])==1,r
        r=step(c,r,"in")
        assert r["phase"]=="message" and r["message"]==baseline["message"] and r["money"]==baseline["money"],r
        t=c.request("debug_trace_read",details=True)
        changes=[x for x in t["entries"] if x["kind"]=="variable"]
        assert [(x["before"],x["after"]) for x in changes]==[(False,True),(True,False)]*2,changes
        assert len([x for x in t["entries"] if x["kind"]=="operation" and x["command"]=="start"])==1,t
        r=c.request("choose",id=r["choices"][0]["id"])
        r,_=until_input(c,r)
        assert r["finished"],r
    with Client(root/"debug") as c:
        open_trial(c,inn,"conditions")
        c.request("debug_step",debug_action="configure",enabled=True,pause=False,conditions=[dict(id="flag",enabled=True,kind="variable",variable_kind="flag",scope="scenario",name="Probe")])
        r=c.request("start",path=str(p))
        changes=[]
        for _ in range(50):
            if r["phase"]=="debug_paused":
                changes.extend(x["event"] for x in r["reasons"] if "event" in x)
                r=step(c,r,"resume")
            elif r["phase"]=="debug_yield":r=step(c,r,"slice")
            elif r["phase"]=="wait":r=c.request("ack_wait",wait_id=r["wait_id"])
            else:break
        assert r["phase"]=="message" and r["money"]==10,r
        assert [(x["before"],x["after"]) for x in changes]==[(False,True),(True,False)]*2,changes
    print("WSN nested calls, into/over/return, actual wait/input, variable stops, stale token and exact final result passed")

def basic(root,inn,fmt):
    p=fixture(root/fmt,fmt)
    with Client(root/"debug") as c:
        open_trial(c,inn,fmt)
        c.request("debug_step",debug_action="configure",enabled=True,pause=True,conditions=[])
        r=c.request("start",path=str(p))
        assert r["phase"]=="debug_paused",r
        r,stops=until_input(c,r)
        assert r["phase"]=="message" and stops,r
        r=c.request("choose",id=r["choices"][0]["id"])
        r,stops=until_input(c,r)
        assert r["phase"]=="message" and stops,r
        print(fmt,"initial pause and resume across input passed")

def conditions_and_yield(root,inn):
    from wsn_event_budget import write_fixture
    p=root/"conditions.wsn"
    contents='<ContentsLine><Start/>'+'<Get type="Money" value="1"/>'*200+'<Talk type="Message"><Text>done</Text></Talk></ContentsLine>'
    write_fixture(p,contents,False)
    with Client(root/"debug") as c:
        open_trial(c,inn,"long")
        c.request("debug_step",debug_action="configure",enabled=True,pause=False,conditions=[])
        r=c.request("start",path=str(p))
        assert r["phase"]=="debug_yield",r
        r=step(c,r,"pause");assert r["phase"]=="debug_paused",r
        c.request("debug_step",debug_action="configure",enabled=True,conditions=[dict(id="at",enabled=True,kind="position",location=r["position"],fingerprint=r["source_fingerprint"])])
        r=step(c,r,"resume")
        r,_=until_input(c,r,"resume")
        assert r["phase"]=="message" and r["money"]==200,r
    # Exact variant scalar and actual backpack grants, with no same-value stop.
    from zipfile import ZipFile
    q=root/"grants.wsn"
    with ZipFile(q,"w") as z:
        z.writestr("Summary.xml",'<Summary dataVersion="4"><Property><Name>Grants</Name><Author>Tester</Author><StartAreaId>1</StartAreaId></Property><Variants><Variant defaulttype="Number" defaultvalue="1"><Name>V</Name></Variant></Variants></Summary>')
        z.writestr("Area/1.xml",'<Area><Property><Id>1</Id></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine><Set type="Variant" variant="V"><Expression>2</Expression></Set><Set type="Variant" variant="V"><Expression>2</Expression></Set><Get type="Item" id="1" targets="Backpack"/><Get type="Item" id="1" targets="Backpack"/><Talk type="Message"><Text>done</Text></Talk></ContentsLine></Contents></Event></Events></Area>')
        z.writestr("ItemCard/1.xml",'<ItemCard><Property><Id>1</Id><Name>Loot</Name><Target>None</Target><UseLimit max="10">10</UseLimit></Property></ItemCard>')
    with Client(root/"debug") as c:
        open_trial(c,inn,"grants")
        c.request("debug_step",debug_action="configure",enabled=True,pause=False,conditions=[dict(id="v",enabled=True,kind="variable",variable_kind="variant",scope="scenario",name="V"),dict(id="card",enabled=True,kind="card_gain")])
        r=c.request("start",path=str(q))
        r,stops=until_input(c,r,"resume")
        events=[reason["event"] for stop in stops for reason in stop["reasons"] if "event" in reason]
        assert [e["kind"] for e in events]==["variable","card_gain","card_gain"],events
        assert all(e["gains"][0]["quantity"]==1 for e in events[1:]),events
    print("long slice/manual pause and exact variant/card gain conditions passed")

def keycode_and_taint(root,inn):
    from debug_trace_decisions import build_chest,USE
    for fail in (False,True):
        folder=root/("chest-miss" if fail else "chest-hit");folder.mkdir()
        p=build_chest(folder,fail=fail)
        with Client(root/"debug") as c:
            open_trial(c,inn,folder.name)
            r=c.request("start",path=str(p),numeric_display="numeric")
            assert r["phase"]=="area",r
            c.request("debug_step",debug_action="configure",enabled=True,pause=False,conditions=[dict(id="key",enabled=True,kind="keycode")])
            r=c.request(USE["command"],**{k:v for k,v in USE.items() if k!="command"})
            r,stops=until_input(c,r,"resume")
            adopted=[x["event"] for stop in stops for x in stop["reasons"] if x.get("event",{}).get("kind")=="keycode" and x["event"]["target"]["stage"]=="menu"]
            assert len(adopted)==(0 if fail else 1),adopted
            if adopted:assert adopted[0]["index"]==2,adopted
    p=packet(root/"changed")
    area=p.parent/"Area"/"1.xml"
    area.write_text('<Area><Property><Id>1</Id><Name>Root</Name></Property><MenuCards><MenuCard><Property><Name>Go</Name></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine><Call type="Package" call="2"/><Talk type="Message"><Text>done</Text></Talk></ContentsLine></Contents></Event></Events></MenuCard></MenuCards></Area>',encoding="utf8")
    b=p.parent/"Package"/"2.xml";old=b.read_bytes()
    for off in (False,True):
        with Client(root/"debug") as c:
            open_trial(c,inn,"changed-"+str(off))
            r=c.request("start",path=str(p))
            point=c.cp("save",name="clean")["checkpoint"]
            if off:c.request("debug_trace_set",enabled=False)
            c.request("debug_step",debug_action="configure",enabled=True,pause=True,conditions=[])
            r=c.request("click",id=0);assert r["command"]=="PackageCall",r
            b.write_bytes(old.replace(b'value="2"',b'value="9"'))
            r=step(c,r,"in")
            assert r["phase"]=="debug_paused" and not r["source_verified"],r
            b.write_bytes(old)
            r,stops=until_input(c,r,"resume")
            assert r["phase"]=="message" and r["money"]==12 and not r["can_save"],r
            state=c.cp("list")
            assert state["source_tainted"] and not state["can_save"],state
            c.request("debug_checkpoint",debug_action="save",name="mixed",error="debug_checkpoint.source_changed")
            r=c.cp("restore",checkpoint_id=point["id"]);assert r["can_save"],r
    print("adopted vs rejected keycode; actual changed definition load remains tainted after reverting")

def selection_and_repeat(root,inn):
    from wsn_substitute_flag import scenario
    p=root/"select.wsn"
    opening='<Branch type="Select" method="Manual" targetall="True"><Contents><Talk type="Message" name="&#9675;" path="??Unselected"><Text>Other speaker</Text></Talk><End name="&#215;" complete="False"/></Contents></Branch>'
    scenario(p,"selection","",opening)
    with Client(root/"debug") as c:
        open_trial(c,inn,"selection")
        c.request("debug_step",debug_action="configure",enabled=True,pause=False,conditions=[dict(id="selection",enabled=True,kind="selection")])
        r=c.request("start",path=str(p));assert r["phase"]=="member_selection",r
        r=c.request("choose",id=1)
        r,stops=until_input(c,r,"resume")
        observations=[x["event"] for stop in stops for x in stop["reasons"] if x.get("event",{}).get("kind")=="selection"]
        assert observations and observations[-1]["after"]["slot"]==1,r
        assert r["phase"]=="message" and r["speaker_slot"]!=observations[-1]["after"]["slot"],r
    p=packet(root/"repeat")
    with Client(root/"debug") as c:
        open_trial(c,inn,"repeat")
        c.request("debug_step",debug_action="configure",enabled=True,pause=True,conditions=[])
        r=c.request("start",path=str(p));r=step(c,r,"in");r=step(c,r,"in")
        original=r["frames"][-1]["id"];position=r["position"]
        c.request("debug_step",debug_action="configure",enabled=True,conditions=[dict(id="repeat",enabled=True,kind="position",location=position,fingerprint=r["source_fingerprint"])])
        r=step(c,r,"resume")
        for _ in range(20):
            if r["phase"]=="debug_yield":r=step(c,r,"slice")
            elif r["phase"]=="wait":r=c.request("ack_wait",wait_id=r["wait_id"])
            else:break
        assert r["phase"]=="debug_paused" and r["position"]==position and r["frames"][-1]["id"]!=original,r
        r=step(c,r,"disable")
        while r["phase"]=="wait":r=c.request("ack_wait",wait_id=r["wait_id"])
        assert r["phase"]=="message" and r["money"]==10,r
    print("actual member selection, repeated position and distinct call frame passed")


def review_regressions(root,inn):
    p=packet(root/"terminal")
    area=p.parent/"Area"/"1.xml"
    area.write_text('<Area><Property><Id>1</Id><Name>Root</Name></Property><MenuCards><MenuCard><Property><Name>Go</Name></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine><Start/><Set type="Flag" flag="Probe" value="True"/></ContentsLine></Contents></Event></Events></MenuCard></MenuCards></Area>',encoding="utf8")
    with Client(root/"debug") as c:
        open_trial(c,inn,"terminal")
        c.request("debug_step",debug_action="configure",enabled=True,pause=False,conditions=[dict(id="v",enabled=True,kind="variable",variable_kind="flag",scope="scenario",name="Probe")])
        r,_=until_input(c,c.request("start",path=str(p)),"resume")
        r=c.request("click",id=0)
        while r["phase"]=="debug_yield":r=step(c,r,"slice")
        assert r["phase"]=="debug_paused" and r["at_operation_end"] and not r["can_step_return"],r
        assert r["reasons"][0]["event"]["after"] is True,r
        for mode in ("in","over","return"):
            c.request("debug_step",debug_action="continue",mode=mode,continuation_id=r["continuation_id"],error="debug_step.rejected")
        r=step(c,r,"resume")
        assert r["phase"]=="area",r
        r,stops=until_input(c,c.request("click",id=0),"resume")
        assert r["phase"]=="area" and not stops,(r,stops)
    p=packet(root/"retry")
    b=p.parent/"Package"/"2.xml";old=b.read_bytes()
    with Client(root/"debug") as c:
        open_trial(c,inn,"retry")
        c.request("debug_step",debug_action="configure",enabled=True,pause=True,conditions=[])
        r=c.request("start",path=str(p))
        b.write_bytes(old.replace(b'value="2"',b'value="9"'))
        r=step(c,r,"in");r=step(c,r,"in")
        assert not r["source_verified"],r
        b.write_bytes(old)
        # Disable then complete the pending candidate: the modified load must still invalidate it.
        c.request("debug_step",debug_action="continue",mode="disable",continuation_id=r["continuation_id"],error="debug_checkpoint.source_changed")
        r=c.request("start",path=str(p))
        while r["phase"]=="wait":r=c.request("ack_wait",wait_id=r["wait_id"])
        assert r["phase"]=="message" and r["money"]==10 and r["can_save"],r
    print("terminal condition consumed in same operation, and failed candidate start retries cleanly")

if __name__=="__main__":
    with TemporaryDirectory() as tmp:
        root=Path(tmp);inn=setup(root);original=inn.read_bytes()
        nested(root,inn)
        basic(root,inn,"Classic")
        basic(root,inn,"NEXT")
        conditions_and_yield(root,inn)
        keycode_and_taint(root,inn)
        selection_and_repeat(root,inn)
        review_regressions(root,inn)
        assert inn.read_bytes()==original

