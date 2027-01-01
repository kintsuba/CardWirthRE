"""Issue #133 decision detail and verified editor-location contract."""
import json
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile
from engine_test_client import ENGINE, engine_requests, encode_request
from field_card_consumption import fixture
from coupon_roundtrip import write_summary,write_classic_area,write_next_area,next_message
from dialogue import message

READ=dict(command="debug_trace_read",details=True)
USE=dict(command="use_item",member_slot=0,item_index=0,target_menu_id=0)

def build_chest(root, order=(0,1,2), fail=False):
    zpath=root/"chest.wsn"
    texts=[
        '<Branch type="Flag" flag="TrapCleared"><Contents><Talk type="Message" name="○"><Text>open</Text></Talk><Talk type="Message" name="×"><Text>trap</Text></Talk></Contents></Branch>',
        '<Branch type="Flag" flag="TrapCleared"><Contents><Talk type="Message" name="○"><Text>open</Text></Talk><Talk type="Message" name="×"><Text>trap</Text></Talk></Contents></Branch>',
        '<Talk type="Message"><Text>silver</Text></Talk>']
    keys=[("All","Unlock\nGold"),("Or","Unlock\nSpare"),("Or","Silver")]
    if fail: keys=[("All","Gold"),("Or","Spare"),("Or","Other")]
    events=[]
    for i in order:
        mode,codes=keys[i]
        events.append(f'<Event><Ignitions><KeyCodes matchingtype="{mode}">{codes}</KeyCodes></Ignitions><Contents>{texts[i]}</Contents></Event>')
    fixture(zpath,menu_event="".join(events))
    directory=root/"unpacked";directory.mkdir()
    with ZipFile(zpath) as z:
        for name in z.namelist():
            raw=z.read(name)
            if name=="Summary.xml":
                raw=raw.replace(b"</Flags>",b'<Flag default="False"><Name>TrapCleared</Name><True>Y</True><False>N</False></Flag></Flags>')
            elif name=="Area/01.xml":
                raw=raw.replace(b'<Get type="Item" id="1" targets="Party"/>',b'<Get type="Item" id="1" targets="Party"/><Set type="Flag" flag="TrapCleared" value="True"/><Set type="Flag" flag="TrapCleared" value="False"/>')
            elif name=="ItemCard/01.xml":
                raw=raw.replace(b"ProbeKey",b"Unlock\nSilver")
            target=directory/name;target.parent.mkdir(parents=True,exist_ok=True);target.write_bytes(raw)
    return directory/"Summary.xml"

def chest():
    for order,fail,expected in [((0,1,2),False,2),((2,0,1),False,1),((0,1,2),True,None)]:
        with TemporaryDirectory() as tmp:
            path=build_chest(Path(tmp),order,fail)
            start=dict(command="start",path=str(path),party_size=1,member_levels=[3])
            normal=engine_requests(start,USE)
            traced=engine_requests(dict(start,debug_trace=True),USE,READ,dict(command="debug_trace_read"),READ)
            assert traced[:2]==normal,(normal,traced[:2])
            assert traced[2]==traced[4]
            assert all("details" not in r for r in traced[3]["result"]["entries"])
            rows=traced[2]["result"]["entries"]
            menu=next(d for r in rows for d in r.get("details",[]) if d["kind"]=="keycode_ignition" and d["target"]["stage"]=="menu")
            assert menu["adopted"]["index"]==expected if expected is not None else menu["adopted"] is None,menu
            if expected==2:
                assert menu["candidate_count"]==4 and menu["unevaluated"]==1,menu
                assert menu["candidates"][1]["status"]=="rejected",menu
                assert [c["matched"] for c in menu["candidates"][1]["conditions"]]==[True,False],menu
                assert menu["adopted"]["unevaluated"]==1,menu
                ref=next(d for r in rows for d in r.get("details",[]) if d["kind"]=="reference" and d["name"]=="TrapCleared")
                assert ref["value"] is False and ref["scope"]=="scenario",ref
            print("chest ignition",order,fail,"passed")

def location():
    with TemporaryDirectory() as tmp:
        root=Path(tmp)
        classic=root/"Classic";write_summary(classic,40000,"Trace");write_classic_area(classic,message("","Classic"))
        nxt=root/"NEXT";write_summary(nxt,70000,"Trace");write_next_area(nxt,next_message("NEXT"))
        wsn=build_chest(root)
        for path,fmt in ((classic/"Summary.wsm","Classic"),(nxt/"Summary.wsm","NEXT"),(wsn,"WSN")):
            start=dict(command="start",path=str(path),party_size=1,member_levels=[3],debug_trace=True)
            with subprocess.Popen([ENGINE],stdin=subprocess.PIPE,stdout=subprocess.PIPE,encoding="utf8") as process:
                def req(r):
                    process.stdin.write(encode_request(r));process.stdin.flush();return json.loads(process.stdout.readline())
                opened=req(start);assert "result" in opened,opened
                if fmt=="WSN":assert "result" in req(USE)
                read=req(READ)["result"];rows=read["entries"];gen=read["generation"]
                if fmt=="WSN":
                    row=next(r for r in rows if any(d["kind"]=="keycode_ignition" and d["target"]["stage"]=="menu" for d in r.get("details",[])))
                    index=next(i for i,d in enumerate(row["details"]) if d["kind"]=="keycode_ignition" and d["target"]["stage"]=="menu")
                    loc=dict(command="debug_trace_location",generation=gen,seq=row["seq"],detail=index,candidate=2)
                    expected="area:id:1/menucard:0/event:2"
                else:
                    row=next(r for r in rows if r.get("command")=="Message")
                    loc=dict(command="debug_trace_location",generation=gen,seq=row["seq"])
                    expected="area:id:1/event:0/:0/:0"
                result=req(loc)["result"]
                assert result["available"] and result["cwxpath"]==expected,(fmt,result,rows)
                # A reread must not execute or change the trace.
                assert req(READ)["result"]==read
                # Any relevant definition change disables the link even if size is unchanged.
                raw=path.read_bytes();path.write_bytes(raw+b" ")
                changed=req(loc)["result"];assert changed=={"available":False,"reason":"source_changed"},changed
                path.write_bytes(raw)
                assert req(loc)["result"]==result
                assert "error" in req(dict(loc,generation=gen+1))
                process.stdin.close()
            print(fmt,"editor path, digest, stale generation passed")


def expression_and_boundaries():
    from wsn_common_functions import fixture as wsn_fixture
    from xml.sax.saxutils import escape
    with TemporaryDirectory() as tmp:
        root=Path(tmp);path=root/"expression.wsn"
        definitions='<Variants><Variant defaulttype="Number" defaultvalue="1"><Name>V</Name></Variant></Variants>'
        branch='<Branch type="Variant"><Expression>'+escape('VAR("V") + VAR("V") = 4')+'</Expression><Contents><Talk type="Message" name="○"><Text>yes</Text></Talk><Talk type="Message" name="×"><Text>no</Text></Talk></Contents></Branch>'
        body='<ContentsLine><Start/><Set type="Variant" variant="V"><Expression>VAR("V") + 1</Expression></Set><Set type="Variant" variant="V"><Expression>VAR("V")</Expression></Set>'+branch+'</ContentsLine>'
        wsn_fixture(path,body,definitions)
        start=dict(command="start",path=str(path),party_size=1)
        normal,=engine_requests(start)
        traced,read=engine_requests(dict(start,debug_trace=True),READ)
        assert normal==traced,(normal,traced)
        rows=read["result"]["entries"]
        changes=[r for r in rows if r["kind"]=="variable" and r["variable_kind"]=="variant"]
        assert len(changes)==1 and changes[0]["before"]["value"]==1 and changes[0]["after"]["value"]==2,changes
        row=next(r for r in rows if r.get("command")=="BranchWsnVariable")
        refs=[d for d in row["details"] if d["kind"]=="reference"]
        assert len(refs)==2 and all(r["name"]=="V" and r["value"]["value"]==2 for r in refs),row
        archived=engine_requests(dict(start,debug_trace=True),READ,dict(command="debug_trace_location",generation=1,seq=1))
        assert archived[-1]["result"]=={"available":False,"reason":"archive"},archived[-1]
        print("variant changes, duplicate expression references, archived editor rejection passed")

def review_regressions():
    with TemporaryDirectory() as tmp:
        path=build_chest(Path(tmp))
        area=path.parent/"Area/01.xml"
        initial=area.read_text(encoding="utf8")
        flag='<Branch type="Flag" flag="TrapCleared">'
        start=dict(command="start",path=str(path),party_size=1,member_levels=[3])
        def run(xml):
            area.write_text(xml,encoding="utf8")
            normal=engine_requests(start,USE)
            traced=engine_requests(dict(start,debug_trace=True),USE,READ)
            assert normal==traced[:2],(normal,traced[:2])
            return traced[2]["result"]["entries"]
        for required in (1,2):
            rows=run(initial.replace(flag,f'<Branch type="Item" id="1" number="{required}" targets="Party">'))
            detail=next(d for r in rows for d in r.get("details",[]) if d.get("condition")=="owned_card")
            values=detail["values"]
            assert detail["result"]==(required==1),detail
            assert values["card_id"]==1 and values["required"]==required and values["scope"]=="Party",detail
            assert values["holders"][0]["count"]==1 and values["holders"][0]["holder"]=={"kind":"party","slot":0},detail
        rows=run(initial.replace(flag,'<Branch type="Coupon" coupon="Test" targets="Party">'))
        detail=next(d for r in rows for d in r.get("details",[]) if d.get("condition")=="coupon")
        values=detail["values"]
        assert detail["result"] is False and values["scope"]=="Party" and values["names"]==["Test"],detail
        assert values["targets"][0]["target"]=={"kind":"party","slot":0},detail
        assert values["targets"][0]["conditions"][0]["matched"] is False,detail
        for xml,expected in (
            (initial.replace("Unlock\nSpare","A\nB\nC\nD\nUnlock"),True),
            (initial.replace("Unlock\nGold","Unlock\nUnlock\nUnlock\nUnlock\nGold"),False)
        ):
            rows=run(xml)
            menu=next(d for r in rows for d in r.get("details",[]) if d.get("kind")=="keycode_ignition" and d["target"]["stage"]=="menu")
            candidate=menu["adopted"] if expected else next(c for c in menu["candidates"] if c.get("evaluated")==5)
            assert candidate["conditions_truncated"] and candidate["conditions_omitted"]==1,candidate
            assert candidate["conditions"][-1]["index"]==4 and candidate["conditions"][-1]["matched"] is expected,candidate
        print("review: WSN ownership/coupon scope and actual count; decisive fifth keycode passed")

        # A check in a menu card's WSN event is interpreted through the
        # separate runtime frame. Verify its actual CWXPath, not the parent.
        import wsn_flag_value as f
        original='<Branch type="Flag" flag="TrapCleared"><Contents><Talk type="Message" name="\u25cb"><Text>open</Text></Talk><Talk type="Message" name="\u00d7"><Text>trap</Text></Talk></Contents></Branch>'
        body=f.comparison(f.branches(),"TrapCleared","TrapCleared")
        assert original in initial
        area.write_text(initial.replace(original,body),encoding="utf8")
        with subprocess.Popen([ENGINE],stdin=subprocess.PIPE,stdout=subprocess.PIPE,encoding="utf8") as process:
            def req(r):
                process.stdin.write(encode_request(r));process.stdin.flush();return json.loads(process.stdout.readline())
            assert "result" in req(dict(start,debug_trace=True))
            assert req(USE)["result"]["message"]=="equal"
            read=req(READ)["result"];rows=read["entries"]
            compare=next(r for r in rows if r.get("command")=="WsnCompareFlags")
            check=next(r for r in rows if r.get("command")=="CheckFlag" and r.get("check_only"))
            assert check["parent"]==compare["seq"]
            loc=req(dict(command="debug_trace_location",generation=read["generation"],seq=check["seq"]))["result"]
            assert loc=={"available":True,"cwxpath":"area:id:1/menucard:0/event:2/:0/:1"},loc
            process.stdin.close()
        print("review: menu-card runtime check CWXPath passed")

    import wsn_flag_value as f
    with TemporaryDirectory() as tmp:
        root=Path(tmp);z=root/"check.wsn"
        f.fixture(z,{"from":"True","to":"True"},opening="<ContentsLine><Start/>"+f.comparison(f.branches())+"</ContentsLine>")
        with ZipFile(z) as a:a.extractall(root)
        start=dict(command="start",path=str(root/"Summary.xml"),party_size=1)
        normal,=engine_requests(start)
        with subprocess.Popen([ENGINE],stdin=subprocess.PIPE,stdout=subprocess.PIPE,encoding="utf8") as process:
            def req(r):
                process.stdin.write(encode_request(r));process.stdin.flush();return json.loads(process.stdout.readline())
            traced=req(dict(start,debug_trace=True));assert traced==normal,(traced,normal)
            read=req(READ)["result"]
            rows=read["entries"]
            compare=next(r for r in rows if r.get("command")=="WsnCompareFlags")
            references=[d["name"] for d in compare["details"] if d["kind"]=="reference"]
            assert references==["from","to"],compare
            check=next(r for r in rows if r.get("command")=="CheckFlag" and r.get("check_only"))
            assert check["parent"]==compare["seq"] and any(d["kind"]=="reference" and d["name"]=="disabled" and d["value"] is False for d in check["details"]),check
            def get(row):
                r=req(dict(command="debug_trace_location",generation=read["generation"],seq=row["seq"]))["result"]
                assert r["available"],r
                return r["cwxpath"]
            assert get(compare)=="area:id:1/event:0/:0/:0",compare
            assert get(check)=="area:id:1/event:0/:0/:0/:1",check
            legacy=req(dict(command="debug_trace_read"))["result"]
            assert not any(r.get("check_only") for r in legacy["entries"])
            assert legacy["cursor"]==read["cursor"] and not legacy["has_more"]
            process.stdin.close()
        print("review: comparison references and rejected child check CWXPath passed")

    # The separate card/battle interpreter resolves card-local flag names. A
    # rejected check must not attach to its comparison's row in that path either.
    with TemporaryDirectory() as tmp:
        root=Path(tmp);path=root/"card-local.wsn";inn=root/"inn.json"
        inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn",version=7,
            party=dict(money=0,backpack=[],members=[dict(name="Test",coupons={})]))),encoding="utf8")
        card=('<ItemCard><Property><Id>1</Id><Name>Compare</Name><Target>None</Target>'
            '<UseLimit max="10">10</UseLimit></Property>'+f.flags({"from":"True"})+
            '<Events><Event><Contents>'+f.comparison(f.branches())+'</Contents></Event></Events></ItemCard>')
        f.fixture(path,{"from":"False","to":"True"},card=card)
        start=dict(command="start",path=str(path),inn_path=str(inn),debug_trace=True)
        replies=engine_requests(start,dict(command="click",id=0),dict(command="use_item",member_slot=0,item_index=0),READ)
        assert replies[2]["result"]["message"]=="equal",replies[2]
        rows=replies[-1]["result"]["entries"]
        compare=next(r for r in rows if r.get("command")=="WsnCompareFlags")
        refs=[(d["name"],d["scope"],d["value"]) for d in compare["details"] if d["kind"]=="reference"]
        assert refs==[("from","card",True),("to","scenario",True)],compare
        check=next(r for r in rows if r.get("command")=="CheckFlag" and r.get("check_only"))
        assert check["location"]["path"]!=compare["location"]["path"] and check["parent"]==compare["seq"],check
        print("review: card-local and scenario references with distinct child check passed")

if __name__=="__main__":
    chest()
    location()
    expression_and_boundaries()
    review_regressions()
