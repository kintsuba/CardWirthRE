"""Shared runtime call-depth limits, cold checkpoint restoration and finite chains."""
from pathlib import Path
import json
import tempfile
from zipfile import ZipFile

from coupon_roundtrip import (compact, next_message, next_node, next_text,
                              write_classic_area, write_next_area, write_summary)
from dialogue import field, message, node, number
from engine_test_client import engine_requests
from inn_management import inn_requests
from script_wait import Client

FORMATS=("Classic","NEXT","WSN")

def make_fixture(root, fmt, depth, recurse=False):
    if fmt=="WSN":
        root.mkdir()
        path=root/"depth.wsn"
        def wrap(contents):
            return "<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>"+contents+"</ContentsLine></Contents></Event></Events>"
        def call(i, continuation):
            return f'<Call type="Package" call="{i}"/>'+continuation
        money='<Get type="Money" value="1"/>'
        with ZipFile(path,"w") as archive:
            archive.writestr("Summary.xml",'<Summary dataVersion="4"><Property><Name>Depth</Name><Author>Tester</Author><StartAreaId>1</StartAreaId></Property></Summary>')
            archive.writestr("Area/01.xml",'<Area><Property><Id>1</Id><Name>Entry</Name></Property>'+wrap(call(1,money+'<Talk type="Message"><Text>returned</Text></Talk>'))+'</Area>')
            for i in range(1,depth+1):
                body=call(1,money) if recurse else ('<Talk type="Message"><Text>deep</Text></Talk>' if i==depth else call(i+1,money))
                archive.writestr(f"Package/{i}.xml",f'<Package><Property><Id>{i}</Id><Name>Package {i}</Name></Property>'+wrap(body)+'</Package>')
        return path
    is_next=fmt=="NEXT"
    write_summary(root,70000 if is_next else 40000,"Deep package calls")
    if is_next:
        def call(i,tail):
            return next_node(54,children=[tail],payload=compact(i))
        def money(*tail):
            return next_node(31,children=tail,payload=compact(1))
        talk=next_message
        write_next_area(root,call(1,money(talk("returned"))))
        for i in range(1,depth+1):
            body=call(1,money()) if recurse else (talk("deep") if i==depth else call(i+1,money()))
            pkg=number(7)+next_text(f"Package {i}")+compact(i)+b"\1"+number(0x07000001)+next_node(0,"Start",[body])
            (root/f"Package{i}.wid").write_bytes(pkg)
    else:
        def call(i,tail):
            return node(54,"",[tail],number(i))
        def money(*tail):
            return node(31,"",tail,number(1))
        def talk(text):
            return message("",text)
        write_classic_area(root,call(1,money(talk("returned"))))
        for i in range(1,depth+1):
            body=call(1,money()) if recurse else (talk("deep") if i==depth else call(i+1,money()))
            pkg=number(0)+field(f"Package {i}")+number(i)+number(1)+number(1)+node(0,"Start",[body])
            (root/f"Package{i}.wid").write_bytes(pkg)
    return root/"Summary.wsm"

def result(r):
    assert "result" in r,r
    return r["result"]

def long_finite(root, fmt):
    if fmt == "WSN":
        return  # Covered by wsn_event_budget, including the battle interpreter.
    is_next = fmt == "NEXT"
    write_summary(root, 70000 if is_next else 40000, "100000 finite actions")
    if is_next:
        tail=next_message("done")
        for _ in range(100):
            tail=next_node(54,children=[tail],payload=compact(1))
        routine=next_node(31,payload=compact(1))
        for _ in range(999):
            routine=next_node(31,children=[routine],payload=compact(1))
        write_next_area(root,tail)
        (root/"Package1.wid").write_bytes(
            number(7)+next_text("Work")+b"\1\1"+number(0x07000001)+next_node(0,"Start",[routine]))
    else:
        tail=message("","done")
        for _ in range(100):
            tail=node(54,"",[tail],number(1))
        routine=node(31,"",[],number(1))
        for _ in range(999):
            routine=node(31,"",[routine],number(1))
        write_classic_area(root,tail)
        (root/"Package1.wid").write_bytes(
            number(0)+field("Work")+number(1)+number(1)+number(1)+node(0,"Start",[routine]))
    inn=root/"inn.json"
    req=inn_requests(inn)
    created=result(req("inn_create",name="Tester",initial_shared_money=0))
    result(req("inn_add_member",revision=created["revision"],name="Adventurer"))
    r,=engine_requests(dict(command="start",path=str(root/"Summary.wsm"),inn_path=str(inn)))
    v=result(r)
    assert v["message"]=="done" and v["money"]==100000,(fmt,v)
    print(fmt, "100,000 finite actions complete.",flush=True)

def check_auto_scene_loop(root,fmt):
    if fmt=="WSN":
        root.mkdir()
        path=root/"loop.wsn"
        with ZipFile(path,"w") as archive:
            archive.writestr("Summary.xml",'<Summary dataVersion="4"><Property><Name>Loop</Name><Author>Tester</Author><StartAreaId>1</StartAreaId></Property></Summary>')
            for i in (1,2):
                archive.writestr(f"Area/{i}.xml",f'<Area><Property><Id>{i}</Id><Name>Room</Name></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine><Talk type="Message"><Text>Room {i}</Text></Talk><Change type="Area" id="{3-i}"/></ContentsLine></Contents></Event></Events></Area>')
    else:
        is_next=fmt=="NEXT"
        write_summary(root,70000 if is_next else 40000,"Auto scene loop")
        path=root/"Summary.wsm"
        for i in (1,2):
            if is_next:
                write_next_area(root,next_message(f"Room {i}",next_node(5,payload=compact(3-i))),area_id=i)
            else:
                write_classic_area(root,message("",f"Room {i}",[node(5,"",[],number(3-i))]),area_id=i)
    inn=root/"inn.json"
    req=inn_requests(inn)
    created=result(req("inn_create",name="Tester",initial_shared_money=0))
    result(req("inn_add_member",revision=created["revision"],name="Adventurer"))
    with Client() as c:
        r=c.result("start",path=str(path),inn_path=str(inn))
        for _ in range(128):
            assert r.get("auto_advance_choice")==0,(fmt,r)
            r=c.result("choose",id=0)
        assert c.result("suspend")["phase"]=="suspended"
    with Client() as c:
        r=c.result("resume",inn_path=str(inn))
        for _ in range(128):
            r=c.result("choose",id=0)
        refused=c.send("choose",id=0)
        assert "area changes" in refused.get("error","") or "scene changes" in refused.get("error",""),(fmt,refused)
    print(fmt,"automatic scene loop remains bounded after a cold checkpoint.",flush=True)

def check(root,fmt):


    summary=make_fixture(root/fmt,fmt,80)
    inn=root/f"{fmt}.json"
    req=inn_requests(inn)
    created=result(req("inn_create",name="Tester",initial_shared_money=0))
    result(req("inn_add_member",revision=created["revision"],name="Adventurer"))
    start=dict(command="start",path=str(summary),inn_path=str(inn))
    first,saved=map(result,engine_requests(start,dict(command="suspend")))
    assert first["message"]=="deep" and first["can_save"],(fmt,first)
    initial=first["money"]
    assert saved["phase"]=="suspended",saved
    resume=dict(command="resume",inn_path=str(inn))
    restored,finished=map(result,engine_requests(resume,dict(command="choose",id=0)))
    assert restored["message"]=="deep",restored
    assert finished["message"]=="returned" and finished["money"]==initial+80,(fmt,finished)
    deep=make_fixture(root/f"{fmt}-boundary",fmt,1,recurse=True)
    # Genuine recursive callers must still stop at the common ceiling.
    refused,=engine_requests(dict(command="start",path=str(deep),party_size=1))
    assert "depth" in refused.get("error",""),(fmt,refused)
    print(fmt,"80 distinct package frames restore and unwind in a fresh process; 257 calls are blocked.",flush=True)

if __name__=="__main__":
    with tempfile.TemporaryDirectory() as temp:
        root=Path(temp)
        for fmt in FORMATS:
            check(root,fmt)
            long_finite(root/f"{fmt}-long",fmt)
            check_auto_scene_loop(root/f"{fmt}-scene-loop",fmt)

