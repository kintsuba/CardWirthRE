"""Scaled WSN source selection, logical image metadata, owned sidecar persistence."""
from pathlib import Path
import json
import struct
import tempfile
from zipfile import ZipFile
from engine_test_client import engine_requests

def bmp(size, pixel):
    stride=(size*3+3)//4*4
    pixels=(pixel*size+bytes(stride-size*3))*size
    return b"BM"+struct.pack("<IHHI",54+len(pixels),0,0,54)+struct.pack("<IiiHHIIiiII",40,size,size,1,24,0,len(pixels),0,0,0,0)+pixels

BASE=bmp(2,b"\x33\x44\x55")
HIGH=bmp(4,b"\x56\x67\x78")
SUMMARY='<Summary dataVersion="4" scaledimage="{scaled}"><Property><Name>Density</Name><Author>Test</Author><StartAreaId>1</StartAreaId></Property></Summary>'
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
       "Material/one.bmp":BASE,"Material/one.x2.bmp":HIGH,"Material/two.bmp":BASE}
    folder=root/("folder"+scaled); folder.mkdir()
    for key, value in d.items():
        p=folder/key;p.parent.mkdir(parents=True,exist_ok=True);p.write_bytes(value)
    archive=root/("archive"+scaled+".wsn")
    with ZipFile(archive,"w") as z:
        for key,value in d.items():z.writestr(key,value)
    return folder/"Summary.xml", archive

def check(path, inn, scaled):
    start, ordinary, centered, finish = (v["result"] for v in engine_requests(
        dict(command="start",path=str(path),inn_path=str(inn),member_levels=[1]),
        dict(command="click",id=0),dict(command="choose",id=0),dict(command="choose",id=0)))
    menu=start["cards"][0]
    assert bytes(menu["image"])==BASE
    assert "image_layers" not in start["cards"][1]
    bg=start["background_layers"][0]
    assert bytes(bg["image_bytes"])==(HIGH if scaled else BASE)
    assert (bg["width"], bg["height"])==(632,420)
    if scaled:
        assert menu["image_layers"][0]["density"]==2 and bytes(menu["image_layers"][0]["image"])==HIGH
        assert ordinary["portrait_layers"][0]["density"]==2 and bytes(ordinary["portrait_layers"][0]["image"])==HIGH
    else:
        assert "image_layers" not in menu
        assert bytes(ordinary["portrait_image"])==BASE
    layers=centered["portrait_layers"]
    assert [(x["density"],x["position"]) for x in layers]==[(2 if scaled else 1,"center"),(1,"default")]
    assert bytes(layers[0]["image"])==(HIGH if scaled else BASE)
    assert finish["inn_saved"]
    party=json.loads(inn.read_text("utf8"))["party"]
    owned=[card["wsn"] for card in party["backpack"]]
    assert bytes(owned[0]["image"])==BASE
    assert bytes(owned[0]["materials"]["files"]["Material/one.x2.bmp"])==HIGH
    assert owned[0]["image_layers"][0]["density"]==2
    assert "Material/one.x2.bmp" not in owned[1]["materials"]["files"]
    assert not owned[1].get("image_layers")
    inventory,=engine_requests(dict(command="inn_inventory",inn_path=str(inn)))
    assert inventory["result"]["backpack"][0]["image_layers"][0]["density"]==2

if __name__=="__main__":
    with tempfile.TemporaryDirectory() as tmp:
        root=Path(tmp)
        for scaled in ("True","False"):
            for i,p in enumerate(fixture(root,scaled)):
                check(p,root/(scaled+str(i)+".json"),scaled=="True")
    print("WSN 2x sources, ordinary/center message, background, archived and owned layers passed")
