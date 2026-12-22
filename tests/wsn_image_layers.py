"""Py ordered art in menu cards and inventory persists across folder/archive and restart."""
import tempfile
from pathlib import Path
from zipfile import ZipFile
from engine_test_client import engine_requests
from wsn_scenario import ART

SECOND = ART[:-4] + b"\x16\x99\x22\x00"
SUMMARY = '<Summary dataVersion="4"><Property><Name>画像合成</Name><Author>検証</Author><StartAreaId>1</StartAreaId></Property></Summary>'
LAYERS = '<ImagePaths><ImagePath>Material/a.bmp</ImagePath><ImagePath positiontype="Center">Material/b.bmp</ImagePath></ImagePaths>'
AREA = f'''<Area><Property><Id>1</Id><Name>入口</Name></Property><MenuCards>
<MenuCard><Property><Name>重ね札</Name>{LAYERS}</Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine><Get type="Item" id="1" targets="Backpack"/><End complete="True"/></ContentsLine></Contents></Event></Events></MenuCard>
<MenuCard><Property><Name>単独札</Name><ImagePath>Material/a.bmp</ImagePath></Property></MenuCard>
</MenuCards></Area>'''
ITEM = f'<ItemCard><Property><Id>1</Id><Name>重ね札</Name>{LAYERS}<UseLimit>0</UseLimit></Property></ItemCard>'


def check(path, save):
    opening, end = engine_requests(dict(command="start",path=str(path),inn_path=str(save),member_levels=[1]),dict(command="click",id=0))
    cards=opening["result"]["cards"]
    assert cards[0]["image"] == list(ART), cards
    assert "image_layers" not in cards[1], cards[1]
    def assert_layers(layers):
        assert [x["image"] for x in layers]==[list(ART),list(SECOND)], layers
        assert [x["position"] for x in layers]==["default","center"], layers
    assert_layers(cards[0]["image_layers"])
    assert end["result"]["inn_saved"], end
    inventory, = engine_requests(dict(command="inn_inventory",inn_path=str(save)))
    assert_layers(inventory["result"]["backpack"][0]["image_layers"])


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as tmp:
        root=Path(tmp)
        files={"Summary.xml":SUMMARY.encode(),"Area/01.xml":AREA.encode(),"ItemCard/01.xml":ITEM.encode(),"Material/a.bmp":ART,"Material/b.bmp":SECOND}
        folder=root/"folder"
        for name, data in files.items():
            p=folder/name; p.parent.mkdir(parents=True,exist_ok=True); p.write_bytes(data)
        archive=root/"archive.wsn"
        with ZipFile(archive,'w') as f:
            for name,data in files.items(): f.writestr(name,data)
        check(folder/"Summary.xml",root/"folder.json")
        check(archive,root/"archive.json")
    print("WSN ordered menu and saved inventory image layers passed")
