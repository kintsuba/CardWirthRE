from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile
from engine_test_client import engine_requests

def run():
    with TemporaryDirectory() as tmp:
        path=Path(tmp)/"trace.wsn"
        summary="""<Summary dataVersion="2"><Property><Name>Trace fixture</Name><Author>Test</Author><StartAreaId>1</StartAreaId></Property><Flags><Flag default="False"><Name>probe</Name><True>on</True><False>off</False></Flag></Flags><Steps><Step default="0"><Name>step</Name><Value>zero</Value><Value>one</Value></Step></Steps></Summary>"""
        area="""<Area><Property><Id>1</Id><Name>Trace area</Name></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine><Start/><Talk type="Message"><Text>First</Text></Talk><Call type="Package" call="3"/><Call type="Package" call="3"/><Talk type="Message"><Text>Second</Text></Talk><End complete="True"/></ContentsLine></Contents></Event></Events></Area>"""
        package="""<Package><Property><Id>3</Id><Name>Trace package</Name></Property><Events><Event><Contents><ContentsLine><Start/><Set type="Flag" flag="probe" value="True"/><Set type="Flag" flag="probe" value="True"/><Set type="Flag" flag="probe" value="False"/><Set type="Step" step="step" value="1"/><Set type="Step" step="step" value="0"/></ContentsLine></Contents></Event></Events></Package>"""
        with ZipFile(path,"w") as z:
            for name,xml in (("Summary.xml",summary),("Area/01.xml",area),("Package/03.xml",package)):
                z.writestr(name,xml)
        start={"command":"start","path":str(path),"party_size":2,"member_names":["One","Two"]}
        choose={"command":"choose","id":0}
        read={"command":"debug_trace_read"}
        off={"command":"debug_trace_set","enabled":False}
        normal=engine_requests(start,choose,choose)
        traced=engine_requests(dict(start,debug_trace=True),read,choose,read,read,dict(read,limit=1),dict(read,generation=98765),dict(read,after=99999),dict(choose,id=999),read,choose,read,off,read)
        for index in (0,2,10):
            assert "result" in traced[index],traced[index]
        assert normal[0]==traced[0], (normal[0],traced[0])
        assert normal[1]==traced[2], (normal[1],traced[2])
        assert normal[2]==traced[10], (normal[2],traced[10])
        assert traced[3]==traced[4]
        rows=traced[3]["result"]["entries"]
        changes=[r for r in rows if r["kind"]=="variable"]
        assert [(r["name"],r["before"],r["after"]) for r in changes]==[("probe",False,True),("probe",True,False),("step",0,1),("step",1,0)]*2,changes
        calls=[r for r in rows if r.get("command")=="PackageCall"]
        assert len(calls)==2 and calls[0]["seq"]!=calls[1]["seq"],calls
        assert len([r for r in rows if r["kind"]=="message"])==2
        assert len(traced[5]["result"]["entries"])==1 and traced[5]["result"]["has_more"]
        assert "error" in traced[6] and "error" in traced[7] and "error" in traced[8]
        assert traced[9]["result"]["entries"][-1]["kind"]=="failure"
        assert traced[11]["result"]["enabled"]
        assert not traced[13]["result"]["enabled"]
        mid=engine_requests(start,read,dict(command="debug_trace_set",enabled=True),choose,read,dict(read,limit=201),off,read)
        assert not mid[1]["result"]["enabled"] and mid[2]["result"]["enabled"]
        assert mid[4]["result"]["entries"][0]["command"]=="choose"
        assert mid[5]["error_code"]=="debug_trace.invalid_limit"
        assert not mid[7]["result"]["enabled"]
        print("WSN trace: repeated writes, call identity, read-only, rollback, terminal and disable passed")


def classic_next():
    from coupon_roundtrip import write_summary,write_classic_area,write_next_area,next_node,next_message,next_text
    from dialogue import node,message,field
    with TemporaryDirectory() as tmp:
        base=Path(tmp)
        classic=base/'Classic'
        write_summary(classic,40000,"Trace Classic")
        write_classic_area(classic,node(14,"",[message("○","yes"),message("×","no")],__import__('struct').pack('<i',100)))
        nxt=base/'Next'
        n=next_text("step")
        write_summary(nxt,70000,"Trace NEXT",next_steps=(n+b"\2\5\0",))
        body=next_node(18,children=[next_node(18,children=[next_node(18,children=[next_message("done")],payload=n+b"\0")],payload=n+b"\4")],payload=n+b"\4")
        write_next_area(nxt,body)
        for folder,fmt in ((classic,"Classic"),(nxt,"NEXT")):
            start=dict(command="start",path=str(folder/'Summary.wsm'),party_size=1)
            a,=engine_requests(start)
            b,r=engine_requests(dict(start,debug_trace=True),dict(command="debug_trace_read"))
            assert a==b,(a,b)
            assert "result" in b,b
            rows=r["result"]["entries"]
            assert any(row.get("location",{}).get("format")==fmt for row in rows),rows
            assert any(row["kind"]=="message" for row in rows),rows
            if fmt=="NEXT":
                changes=[(v["before"],v["after"]) for v in rows if v["kind"]=="variable"]
                assert changes==[(0,2),(2,0)],changes
            print(fmt,"trace order and unchanged wire response passed")

def bounded():
    from wsn_event_budget import write_fixture
    with TemporaryDirectory() as tmp:
        p=Path(tmp)/"bounded.wsn"
        contents=('<ContentsLine><Start name="entry"/>'+'<Call type="Start" call="work"/>'*50+
          '<Talk type="Message"><Text>done</Text></Talk></ContentsLine><ContentsLine><Start name="work"/>'+
          '<Get type="Money" value="1"/>'*100+'</ContentsLine>')
        write_fixture(p,contents,False)
        start=dict(command="start",path=str(p),party_size=1,debug_trace=True)
        first,read=engine_requests(start,dict(command="debug_trace_read"))
        assert first["result"]["money"]==5000,first
        result=read["result"]
        assert result["gap"] and result["oldest"]>1 and result["latest"]-result["oldest"]<4096,result
        assert len(result["entries"])==200 and result["has_more"]
        print("Trace ring size and gap passed")


def local_scope():
    from wsn_substitute_flag import scenario, menu, flag, message, make_inn
    with TemporaryDirectory() as tmp:
        root=Path(tmp); path=root/'local.wsn'; inn=root/'inn.json'; make_inn(inn)
        local=flag('target',False,'local',local=True)
        card=('<ItemCard><Property><Id>1</Id><Name>Local</Name><Target>None</Target><UseLimit max="10">10</UseLimit></Property>'
          '<Motions><Motion type="NoEffect"/></Motions><Flags>'+local+'</Flags><Events><Event><Contents><ContentsLine>'
          '<Set type="Flag" flag="target" value="True"/><Set type="Flag" flag="target" value="True"/>'
          '<Set type="Flag" flag="target" value="False"/>'+message("card")+'</ContentsLine></Contents></Event></Events></ItemCard>')
        scenario(path,'local trace',menu("global",'<Set type="Flag" flag="target" value="False"/>'+message("global")),
          '<Get type="Item" id="1" targets="Selected"/>',{'ItemCard/01.xml':card})
        start=dict(command="start",path=str(path),inn_path=str(inn),debug_trace=True)
        reply=engine_requests(start,dict(command="use_item",member_slot=0,item_index=0),dict(command="choose",id=0),
            dict(command="click",id=0),dict(command="debug_trace_read"))
        assert all("result" in r for r in reply),reply
        values=[(r["scope"],r["name"],r["before"],r["after"]) for r in reply[-1]["result"]["entries"] if r["kind"]=="variable"]
        assert values==[("card","target",False,True),("card","target",True,False),("scenario","target",True,False)],values
        print("WSN card-local and scenario same-name flag traces passed")


def selected_and_resume():
    import json
    from wsn_substitute_flag import scenario
    with TemporaryDirectory() as tmp:
        root=Path(tmp); path=root/'select.wsn'; inn=root/'inn.json'
        inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn",version=7,party=dict(money=0,backpack=[],members=[dict(name=n,level=3,coupons={}) for n in ("One","Two")]))),encoding="utf8")
        opening=('<Branch type="Select" method="Manual" targetall="True"><Contents>'
          '<Talk type="Message" name="○" path="??Unselected"><Text>Other speaker</Text></Talk>'
          '<End name="×" complete="False"/></Contents></Branch>')
        scenario(path,'speaker trace','',opening)
        start=dict(command="start",path=str(path),inn_path=str(inn),debug_trace=True)
        read=dict(command="debug_trace_read")
        rows=engine_requests(start,dict(command="choose",id=1),read,dict(command="suspend"),read,dict(command="resume",inn_path=str(inn),debug_trace=True),read)
        assert all("result" in r for r in rows),rows
        trace=rows[2]["result"]
        person=[r for r in trace["entries"] if r["kind"]=="selection"][-1]
        assert person["after"]["slot"]==1 and person["after"]["name"]=="Two",person
        speech=[r for r in trace["entries"] if r["kind"]=="message"][-1]
        assert speech["speaker_slot"]==0 and speech["selected"]["slot"]==1,speech
        assert "debug_trace" not in inn.read_text(encoding="utf8")
        assert not rows[4]["result"]["enabled"] and rows[6]["result"]["generation"]!=trace["generation"],rows
        print("Selected adventurer and actual speaker are distinct; resume starts new generation")


def manual_selection_routes():
    from coupon_roundtrip import write_summary, write_classic_area, write_next_area, next_node, next_message
    from dialogue import node, message
    from wsn_substitute_flag import scenario
    with TemporaryDirectory() as tmp:
        root=Path(tmp)
        classic=root/'Classic'
        write_summary(classic,40000,"Manual selection")
        write_classic_area(classic,node(12,"",[message("×","cancel"),message("○","confirmed")],b"\0\0"))
        nxt=root/'Next'
        write_summary(nxt,70000,"Manual selection")
        write_next_area(nxt,next_node(12,children=[next_message("cancel",name="×"),
            next_message("confirmed",name="○")],payload=b"\0\0"))
        wsn=root/'Manual.wsn'
        scenario(wsn,'Manual selection','',
            '<Branch type="Select" method="Manual" targetall="True"><Contents>'
            '<Talk type="Message" name="×"><Text>cancel</Text></Talk>'
            '<Talk type="Message" name="○"><Text>confirmed</Text></Talk></Contents></Branch>')
        read=dict(command="debug_trace_read")
        on=dict(command="debug_trace_set",enabled=True)
        for path,fmt in ((classic/'Summary.wsm','Classic'),(nxt/'Summary.wsm','NEXT'),(wsn,'WSN')):
            import json
            inn=root/(fmt+".json")
            inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn",version=7,party=dict(money=0,backpack=[],members=[dict(name=n,level=3,coupons={}) for n in ("One","Two")]))),encoding="utf8")
            start=dict(command="start",path=str(path),inn_path=str(inn))
            for choice,child,label in ((1,1,"confirmed"),(2,0,"cancel")):
                choose=dict(command="choose",id=choice)
                normal=engine_requests(start,choose)
                assert normal[0]["result"]["phase"]=="member_selection",normal
                assert normal[1]["result"]["message"]==label,normal
                for mid in (False, True):
                    req=[start,on] if mid else [dict(start,debug_trace=True)]
                    replies=engine_requests(*req,read,dict(command="choose",id=99),read,choose,read)
                    assert replies[0]==normal[0] and replies[-2]==normal[1],replies
                    assert "error" in replies[-4],replies
                    old=replies[-5]["result"]["entries"]
                    failed=replies[-3]["result"]["entries"]
                    assert all(r["kind"] not in ("selection","route") for r in failed[len(old):]),failed
                    rows=replies[-1]["result"]["entries"]
                    change_op=next(r["operation"] for r in reversed(rows) if r["kind"]=="operation" and r["command"]=="choose")
                    operation=[r for r in rows if r["operation"]==change_op]
                    routes=[r for r in operation if r["kind"]=="route"]
                    assert routes and routes[0]["child"]==child,(fmt,mid,choice,rows)
                    changes=[r for r in operation if r["kind"]=="selection"]
                    if choice == 1:
                        assert len(changes)==1 and changes[0]["after"]["slot"]==1,(fmt,mid,rows)
                        assert changes[0]["parent"]==routes[0]["parent"],rows
                    else:
                        assert not changes,(fmt,mid,rows)
                    if mid:
                        assert routes[0]["parent"] is None,rows
                    else:
                        parent=next(r for r in rows if r["seq"]==routes[0]["parent"])
                        assert parent["kind"]=="content" and parent["command"]=="SelectMember",parent
            print(fmt,"manual confirm and cancel routes (initial and mid-wait recording) passed")


def failed_start_restores_trace():
    from wsn_substitute_flag import scenario
    with TemporaryDirectory() as tmp:
        root=Path(tmp)
        path=root/'valid.wsn'
        scenario(path,'Valid','', '<Talk type="Message"><Text>Wait</Text></Talk>')
        read=dict(command="debug_trace_read")
        invalid=dict(command="start",path=str(root/'missing.wsn'),debug_trace=True)
        missing_resume=dict(command="resume",inn_path=str(root/'missing.json'),debug_trace=True)
        start=dict(command="start",path=str(path),party_size=1,debug_trace=True)
        for bad in (invalid,missing_resume):
            fail,after=engine_requests(bad,read)
            assert "error" in fail and after["result"]=={"enabled":False,"generation":None,"entries":[]},(fail,after)
            opened,before,fail,after=engine_requests(start,read,bad,read)
            assert "result" in opened and "error" in fail and before==after,(opened,before,fail,after)
        _,before,fail,after=engine_requests(start,read,dict(invalid,debug_trace=False),read)
        assert "error" in fail and before==after,(before,fail,after)
        import subprocess, json
        from engine_test_client import ENGINE
        request_lines = [dict(version=1, **start), dict(version=1, **read),
            dict(version=999, **invalid), dict(version=1, **read)]
        wire = subprocess.run([ENGINE], input="".join(json.dumps(r)+"\n" for r in request_lines),
            encoding="utf-8",capture_output=True,check=True,timeout=15)
        _,before,fail,after=map(json.loads,wire.stdout.splitlines())
        assert "error" in fail and before==after,(before,fail,after)
        print("Failed start/resume leaves prior trace unchanged, including disabled and invalid-version cases")

if __name__=="__main__":
    run()
    classic_next()
    bounded()
    local_scope()
    selected_and_resume()
    manual_selection_routes()
    failed_start_restores_trace()

