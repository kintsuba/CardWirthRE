"""Scaled WSN source selection, logical image metadata, owned sidecar persistence."""
from pathlib import Path
import json
import struct
import os
import tempfile
from zipfile import ZipFile
from engine_test_client import engine_requests

def bmp(size, pixel):
    stride=(size*3+3)//4*4
    pixels=(pixel*size+bytes(stride-size*3))*size
    return b"BM"+struct.pack("<IHHI",54+len(pixels),0,0,54)+struct.pack("<IiiHHIIiiII",40,size,size,1,24,0,len(pixels),0,0,0,0)+pixels

BASE=bmp(2,b"\x33\x44\x55")
HIGH=bmp(4,b"\x56\x67\x78")
HIGH4=bmp(8,b"\x98\x87\x76")
OVERSIZE=b"BM"+bytes(2*1024*1024)
SUMMARY='<Summary dataVersion="4" scaledimage="{scaled}"><Property><Name>Density</Name><Author>Test</Author><StartAreaId>1</StartAreaId><ImagePath>Material/one.bmp</ImagePath></Property></Summary>'
CARD='<ItemCard scaledimage="{scaled}"><Property><Id>{id}</Id><Name>Card{id}</Name><ImagePath>Material/one.bmp</ImagePath><Target>None</Target><UseLimit>1</UseLimit></Property></ItemCard>'
AREA='''<Area><Property><Id>1</Id><Name>Area</Name></Property>
<BgImages><BgImage mask="False"><ImagePath>Material/one.bmp</ImagePath><Location left="0" top="0"/><Size width="632" height="420"/></BgImage></BgImages>
<MenuCards><MenuCard><Property><Name>Scaled menu</Name><ImagePath>Material/one.bmp</ImagePath></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>
<Talk type="Message" path="Material/one.bmp"><Text>Ordinary</Text></Talk>
<Talk type="Message"><ImagePaths><ImagePath positiontype="Center">Material/one.bmp</ImagePath><ImagePath>Material/two.bmp</ImagePath></ImagePaths><Text>Centered</Text></Talk>
<Get type="Item" id="1" targets="Backpack"/><Get type="Item" id="2" targets="Backpack"/><End complete="True"/>
</ContentsLine></Contents></Event></Events></MenuCard><MenuCard><Property><Name>Missing sidecar</Name><ImagePath>Material/two.bmp</ImagePath></Property></MenuCard></MenuCards></Area>'''

def fixture(root, scaled):
    d={"Summary.xml":SUMMARY.format(scaled=scaled).encode(),"Area/01.xml":AREA.encode(),
       "ItemCard/01.xml":CARD.format(scaled="True",id=1).encode(),"ItemCard/02.xml":CARD.format(scaled="False",id=2).encode(),
       "Material/one.bmp":BASE,"Material/one.x2.bmp":HIGH,"Material/one.x4.bmp":HIGH4,
       "Material/one.x8.bmp":OVERSIZE,"Material/two.bmp":BASE}
    folder=root/("folder"+scaled); folder.mkdir()
    for key, value in d.items():
        p=folder/key;p.parent.mkdir(parents=True,exist_ok=True);p.write_bytes(value)
    archive=root/("archive"+scaled+".wsn")
    with ZipFile(archive,"w") as z:
        for key,value in d.items():z.writestr(key,value)
    return folder/"Summary.xml", archive

def assert_layer(layer,scaled=True):
    assert layer["density"]==1 and bytes(layer["image"])==BASE
    assert [(v["density"],bytes(v["image"])) for v in layer.get("variants",[])]==([(2,HIGH),(4,HIGH4)] if scaled else [])

def check(path, inn, scaled):
    start, ordinary, centered, finish = (v["result"] for v in engine_requests(
        dict(command="start",path=str(path),inn_path=str(inn),member_levels=[1]),
        dict(command="click",id=0),dict(command="choose",id=0),dict(command="choose",id=0)))
    menu=start["cards"][0]
    assert bytes(menu["image"])==BASE
    assert "image_layers" not in start["cards"][1]
    bg=start["background_layers"][0]
    assert bytes(bg["image_bytes"])==BASE
    assert [(v["density"],bytes(v["image"])) for v in bg.get("image_variants",[])]==([(2,HIGH),(4,HIGH4)] if scaled else [])
    summary,=engine_requests(dict(command="scenario_image",path=str(path)))
    assert bytes(summary["result"]["image"])==BASE
    assert [(v["density"],bytes(v["image"])) for v in summary["result"].get("image_variants",[])]==([(2,HIGH),(4,HIGH4)] if scaled else [])
    assert (bg["width"], bg["height"])==(632,420)
    if scaled:
        assert_layer(menu["image_layers"][0])
        assert_layer(ordinary["portrait_layers"][0])
    else:
        assert "image_layers" not in menu
        assert bytes(ordinary["portrait_image"])==BASE
    layers=centered["portrait_layers"]
    assert [(x["density"],x["position"]) for x in layers]==[(1,"center"),(1,"default")]
    assert_layer(layers[0],scaled)
    assert_layer(layers[1],False)
    assert finish["inn_saved"]
    party=json.loads(inn.read_text("utf8"))["party"]
    owned=[card["wsn"] for card in party["backpack"]]
    assert bytes(owned[0]["image"])==BASE
    assert bytes(owned[0]["materials"]["files"]["Material/one.x2.bmp"])==HIGH
    assert bytes(owned[0]["materials"]["files"]["Material/one.x4.bmp"])==HIGH4
    assert "Material/one.x8.bmp" not in owned[0]["materials"]["files"]
    assert_layer(owned[0]["image_layers"][0])
    assert "Material/one.x2.bmp" not in owned[1]["materials"]["files"]
    assert not owned[1].get("image_layers")
    inventory,=engine_requests(dict(command="inn_inventory",inn_path=str(inn)))
    assert_layer(inventory["result"]["backpack"][0]["image_layers"][0])
    # Previously stored 2x-only card art is restored to a 1x base from retained bytes.
    saved=json.loads(inn.read_text("utf8"))
    old=saved["party"]["backpack"][0]["wsn"]["image_layers"][0]
    old.update(density=2,image=list(HIGH));old.pop("variants")
    inn.write_text(json.dumps(saved),encoding="utf8")
    inventory,=engine_requests(dict(command="inn_inventory",inn_path=str(inn)))
    assert_layer(inventory["result"]["backpack"][0]["image_layers"][0])

def shared_check(root):
    # File extension replacement and exact sibling provenance. A shared pack's
    # sidecar must not override a scenario-local base, or borrow from a different pack.
    shared=root/"shared"; table=shared/"Data/Table";table.mkdir(parents=True)
    (table/"one.png").write_bytes(BASE);(table/"one.x2.png").write_bytes(HIGH)
    other=shared/"Data/Skin/Classic/Table";other.mkdir(parents=True)
    (other/"one.x4.png").write_bytes(HIGH4)
    (table/"two.bmp").write_bytes(BASE);(table/"two.x2.bmp").write_bytes(HIGH)
    scenario=root/"shared-scenario";scenario.mkdir();(scenario/"Area").mkdir()
    (scenario/"Summary.xml").write_text(SUMMARY.format(scaled="False"),encoding="utf8")
    (scenario/"Area/01.xml").write_text(AREA.replace("Material/one.bmp","Material/one"),encoding="utf8")
    (scenario/"Material").mkdir();(scenario/"Material/two.bmp").write_bytes(BASE)
    os.environ["CARDWIRTH_MATERIAL_ROOT"]=str(shared)
    try:
        start,=engine_requests(dict(command="start",path=str(scenario/"Summary.xml"),member_levels=[1]))
        menu=start["result"]["cards"][0]
        assert bytes(menu["image"])==BASE
        assert [(v["density"],bytes(v["image"])) for v in menu["image_layers"][0]["variants"]]==[(2,HIGH)]
        assert "image_layers" not in start["result"]["cards"][1]
        summary,=engine_requests(dict(command="scenario_image",path=str(scenario/"Summary.xml")))
        assert [(v["density"],bytes(v["image"])) for v in summary["result"]["image_variants"]]==[(2,HIGH)]
    finally:os.environ.pop("CARDWIRTH_MATERIAL_ROOT",None)

if __name__=="__main__":
    with tempfile.TemporaryDirectory() as tmp:
        root=Path(tmp)
        for scaled in ("True","False"):
            for i,p in enumerate(fixture(root,scaled)):
                check(p,root/(scaled+str(i)+".json"),scaled=="True")
        shared_check(root)
    print("WSN exact base+2x+4x variants, bounds, oversize fallback, retained and shared provenance passed")
