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
        name="Verifier",party=dict(money=0,backpack=[],members=[dict(name="Hero",coupons={},level=3,aptitudes=dict(physical=[8,8,8,8,8,8],mental=[0,0,0,0,0]))]),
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

if __name__=="__main__":
    with TemporaryDirectory() as directory:
        main(Path(directory))
    print("owned WSN card material retained")
