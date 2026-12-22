"""Card material durability across acquisition, deleted source and foreign scenario."""
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile
import json
import base64
from xml.etree import ElementTree as ET
from script_wait import Client

SUMMARY = '<Summary dataVersion="4"><Property><Name>{}</Name><Author>Verifier</Author><StartAreaId>1</StartAreaId></Property></Summary>'
AREA = '<Area><Property><Id>1</Id><Name>Room</Name></Property>{}</Area>'
EVENT = '<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>{}</ContentsLine></Contents></Event></Events>'
CARD = '''<ItemCard><Property><Id>1</Id><Name>Source item</Name><ImagePath>Image.bmp</ImagePath>
<Target>User</Target><UseLimit max="5">5</UseLimit><SoundPath>Unique.wav</SoundPath><SoundPath2>Unique.wav</SoundPath2></Property>
<Motions><Motion type="SummonBeast" element="All"><Beasts><BeastCard><Property><LinkId>7</LinkId></Property></BeastCard></Beasts></Motion></Motions>
<Events><Event><Contents><ContentsLine><Play type="Sound" path="Unique.wav" channel="1" volume="37"/><Talk type="Message" path="Image.bmp"><Text>Source prompt</Text></Talk></ContentsLine></Contents></Event></Events></ItemCard>'''
BEAST = '<BeastCard><Property><Id>7</Id><Name>Source beast</Name><Target>None</Target><UseLimit>1</UseLimit><SoundPath>Beast.wav</SoundPath></Property></BeastCard>'
MATERIAL = b"RIFF-owned-audio"
IMAGE = b"BM-owned-image"
BEAST_AUDIO = b"RIFF-beast-audio"

def create(path, title, opening="", source=False):
    with ZipFile(path, "w") as z:
        z.writestr("Summary.xml", SUMMARY.format(title))
        z.writestr("Area/01.xml", AREA.format(EVENT.format(opening) if opening else ""))
        z.writestr("Unique.wav", MATERIAL if source else b"RIFF-wrong-audio")
        z.writestr("Image.bmp", IMAGE if source else b"BM-wrong-image")
        if source:
            z.writestr("ItemCard/1.xml", CARD)
            z.writestr("BeastCard/7.xml", BEAST)
            z.writestr("Beast.wav", BEAST_AUDIO)

def main(root):
    source = root/"source.wsn"; foreign = root/"foreign.wsn"; inn=root/"test.json"
    create(source, "Origin", '<Get type="Item" id="1" targets="Selected"/><End complete="True"/>', True)
    create(foreign, "Other")
    inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn",version=7,
        name="Verifier",party=dict(name="Party",money=0,backpack=[],members=[dict(name="Hero",coupons={},level=3,aptitudes=dict(physical=[8,8,8,8,8,8],mental=[0,0,0,0,0]),source_profile=dict(portraits=[]))]),
        adventurers=[],gossips=[],completion_stamps=[],last_adventurer_id=0)), encoding="utf8")
    with Client() as c:
        v=c.result("start",path=str(source),inn_path=str(inn))
        assert v["finished"],v
    saved=json.loads(inn.read_text("utf8"))
    owned=saved["party"]["members"][0]["items"][0]["wsn"]
    assert bytes(owned["image"])==IMAGE
    assert bytes(owned["materials"]["files"]["Unique.wav"])==MATERIAL
    assert bytes(owned["materials"]["files"]["Beast.wav"])==BEAST_AUDIO
    assert "Source beast" in owned["xml"] and "LinkId" not in owned["xml"]
    source.unlink()
    with Client() as c:
        revision=c.result("inn_get",inn_path=str(inn))["revision"]
        # Native Classic/NEXT transfer cannot write owned cards at all, even
        # with consent to omit unrelated Py variables. Never drop them silently.
        before=inn.read_bytes()
        blocked=root/"Verifier"
        for command in ("inspect_next_transfer_inn","export_next_transfer_inn"):
            denied=c.send(command,inn_path=str(inn),destination_path=str(blocked),revision=revision,allow_py_omissions=True)
            assert denied["error_code"]=="inn.next_transfer_blocked" and "所有カード" in denied["error"],denied
            assert not blocked.exists() and before==inn.read_bytes()
        dest=root/"Py export"
        c.result("export_py_inn",inn_path=str(inn),destination_path=str(dest),revision=revision)
        card=next(n for file in dest.rglob("*.xml") for n in ET.parse(file).iter("ItemCard") if n.findtext("Property/Name")=="Source item")
        for tag, expected in (("ImagePath", IMAGE), ("SoundPath", MATERIAL), ("SoundPath2",MATERIAL)):
            assert (dest/card.findtext("Property/"+tag)).read_bytes()==expected
        assert (dest/card.findtext(".//BeastCard/Property/SoundPath")).read_bytes()==BEAST_AUDIO
        assert (dest/card.find(".//Play").get("path")).read_bytes()==MATERIAL
        assert (dest/card.find(".//Talk").get("path")).read_bytes()==IMAGE
        preview=c.result("inspect_inn_import",source_path=str(dest))
        assert not preview["warnings"],preview
        imported=root/"imported.json"
        c.result("import_inn",source_path=str(dest),inn_path=str(imported),revision=preview["revision"])
    with Client() as c:
        initial=c.result("start",path=str(foreign),inn_path=str(inn))
        assert initial["phase"]=="area", initial
        playing=c.result("use_item",member_slot=0,item_index=0)
        assert playing["message"]=="Source prompt", playing
        data=[bytes(e["sound_bytes"]) for e in playing.get("embedded_sounds",[])]
        assert MATERIAL in data, (data,playing)
        assert bytes(playing["portrait_image"])==IMAGE, playing
        assert not playing["portrait"]
        assert any(e.get("channel")==1 and e.get("volume")==37 and base64.b64decode(e.get("data_base64",""))==MATERIAL for e in playing["audio"]), playing
        c.result("suspend")
    with Client() as c:
        resumed=c.result("resume",inn_path=str(inn))
        assert resumed["message"]=="Source prompt",resumed
        result=c.result("choose",id=0)
        assert "error" not in result
        assert result.get("phase")=="area",result

def binary_case(root, classic):
    import shutil
    from coupon_roundtrip import write_summary, write_classic_area, write_next_area, next_node, compact, next_text
    from dialogue import field, node, number
    from next_combat_cards import classic_combat_card, life_motion
    from next_opening import write_healing_items
    source=root/("Classic source" if classic else "NEXT source")
    other=root/("Classic foreign" if classic else "NEXT foreign")
    version=40000 if classic else 70000
    write_summary(source,version,"Acquire test")
    write_summary(other,version,"Foreign test")
    if classic:
        record=classic_combat_card(3,"Retained",1,life_motion(0,0,2))
        no_sound=field("（なし）")
        assert no_sound*2 in record
        record=record.replace(no_sound*2,field("Unique.wav")+no_sound,1)
        (source/"Item1.wid").write_bytes(record)
        write_classic_area(source,node(27,"",[node(3,"",[],b"\1")],number(1)*2+b"\0"))
        write_classic_area(other,node(0,"",[]))
    else:
        write_healing_items(source)
        file=source/"Item1.wid";record=file.read_bytes()
        # The record uses a single motion followed by enhancement/sound/keys:
        # replace first empty sound kind with explicit relative wave.
        marker=bytes([0,8,4,0,0,0,0,0,1])+number(2)+bytes(5)
        assert marker in record
        record=record.replace(marker,marker[:-2]+b"\1"+next_text("Unique.wav")+b"\0",1)
        file.write_bytes(record)
        write_next_area(source,next_node(27,children=[next_node(3,payload=b"\1")],payload=b"\1\1\0"))
        write_next_area(other,next_node(0))
    (source/"Unique.wav").write_bytes(MATERIAL)
    (other/"Unique.wav").write_bytes(b"RIFF-wrong-audio")
    inn=root/(("classic" if classic else "next")+".json")
    inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn",version=7,name="Verifier",
        party=dict(money=0,backpack=[],members=[dict(name="Hero",coupons={},level=3)]),
        adventurers=[],gossips=[],completion_stamps=[],last_adventurer_id=0)),encoding="utf8")
    with Client() as c:
        received=c.result("start",path=str(source/"Summary.wsm"),inn_path=str(inn))
        assert received["finished"], received
    saved=json.loads(inn.read_text("utf8"))
    raw=saved["party"]["members"][0]["items"][0]
    assert bytes(raw["materials"]["files"]["Unique.wav"])==MATERIAL,raw
    shutil.rmtree(source)
    with Client() as c:
        v=c.result("start",path=str(other/"Summary.wsm"),inn_path=str(inn))
        assert v["phase"]=="area", v
        playing=c.result("use_item",member_slot=0,item_index=0)
        data=[bytes(e["sound_bytes"]) for e in playing.get("embedded_sounds",[])]
        assert MATERIAL in data,(classic,playing)

def attachment_case(root, classic):
    import shutil
    from coupon_roundtrip import write_summary, write_classic_area, write_next_area, next_node, next_text
    from dialogue import field, node, number
    from next_combat_cards import classic_combat_card, life_motion, card
    source=root/("Classic beast source" if classic else "NEXT beast source")
    write_summary(source,40000 if classic else 70000,"Acquire beast")
    if classic:
        record=classic_combat_card(6,"Retained beast",1,life_motion(0,0,2))
        no_sound=field("（なし）")
        record=record.replace(no_sound*2,field("Unique.wav")+no_sound,1)
        write_classic_area(source,node(30,"",[node(3,"",[],b"\1")],number(1)*2+b"\2"))
    else:
        heal=life_motion(0,2)
        record=card(source,6,1,"Retained beast",1,heal,uses=0)
        marker=heal+bytes(5)
        record=record.replace(marker,marker[:-2]+b"\1"+next_text("Unique.wav")+b"\0",1)
        write_next_area(source,next_node(30,children=[next_node(3,payload=b"\1")],payload=b"\1\1\2"))
    (source/"Beast1.wid").write_bytes(record)
    (source/"Unique.wav").write_bytes(MATERIAL)
    inn=root/(("classic" if classic else "next")+"-beast.json")
    inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn",version=7,name="Verifier",
        party=dict(money=0,backpack=[],members=[dict(name="Hero",coupons={},level=3,
          aptitudes=dict(physical=[8]*6,mental=[0]*5))]),adventurers=[],gossips=[],completion_stamps=[],
        last_adventurer_id=0)),encoding="utf8")
    with Client() as c:
        received=c.result("start",path=str(source/"Summary.wsm"),inn_path=str(inn))
        assert received["finished"],received
    key="classic" if classic else "next"
    def verify():
        saved=json.loads(inn.read_text("utf8"))["party"]["members"][0]
        assert bytes(saved["binary_attachment_materials"][key][0]["files"]["Unique.wav"])==MATERIAL,saved
    verify()
    shutil.rmtree(source)
    with Client() as c:
        rev=c.result("inn_get",inn_path=str(inn))["revision"]
        moved=c.result("inn_move_card",inn_path=str(inn),revision=rev,source="member",member_slot=0,kind="beast",card_index=0)
        saved=json.loads(inn.read_text("utf8"))["party"]["backpack"][0]
        assert bytes(saved["materials"]["files"]["Unique.wav"])==MATERIAL,saved
        moved=c.result("inn_move_card",inn_path=str(inn),revision=moved["revision"],source="backpack",member_slot=0,kind="beast",card_index=0)
        verify()
        dest=root/(key+"-beast-export")
        c.result("export_py_inn",inn_path=str(inn),destination_path=str(dest),revision=moved["revision"])
        beast=next(n for file in dest.rglob("*.xml") for n in ET.parse(file).iter("BeastCard") if n.findtext("Property/Name")=="Retained beast")
        assert (dest/beast.findtext("Property/SoundPath")).read_bytes()==MATERIAL

if __name__=="__main__":
    with TemporaryDirectory() as directory:
        main(Path(directory))
        binary_case(Path(directory),True)
        binary_case(Path(directory),False)
        attachment_case(Path(directory),True)
        attachment_case(Path(directory),False)
    print("owned WSN card material retained")
