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

if __name__=="__main__":
    chest()
    location()
    expression_and_boundaries()
