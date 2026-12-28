"""WSN cells and cards retain numeric layers across events, redraw and restart."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile

from script_wait import Client
from background_inheritance import bitmap


def cell(layer, name, flag="", *, image=False):
    bounds = '<Location left="0" top="0"/><Size width="632" height="420"/>'
    flag_xml = f'<Flag>{flag}</Flag>'
    layer_xml = f'<Layer>{layer}</Layer>' if layer is not None else ''
    if image:
        return f'<BgImage cellname="{name}" mask="False"><ImagePath>Material/test.bmp</ImagePath>{bounds}{flag_xml}{layer_xml}</BgImage>'
    return f'<ColorCell cellname="{name}"><BlendMode>Normal</BlendMode><Color r="20" g="80" b="120" a="255"/>{bounds}{flag_xml}{layer_xml}</ColorCell>'


def fixture(path):
    cells = cell(None, "base") + cell(101, "cover", "show") + cell(201, "front")
    events = '<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine><Set type="Flag" flag="show" value="False"/><Redisplay/><Change type="BgImage"><BgImages>' + cell(103, "", image=True) + '</BgImages></Change><Talk type="Message"><Text>Cleared</Text></Talk></ContentsLine></Contents></Event></Events>'
    cards = ''.join(f'<MenuCard><Property><Name>{name}</Name><Location left="{x}" top="20"/><Size scale="100%"/><Layer>{layer}</Layer></Property>{events if name=="lower" else ""}</MenuCard>' for name,x,layer in [('lower',20,100),('above',120,102),('front',220,202)])
    summary = '<Summary dataVersion="4" wsnversion="4"><Property><Name>Layer probe</Name><Author>Test</Author><StartAreaId>1</StartAreaId></Property><Flags><Flag default="True"><Name>show</Name><True>On</True><False>Off</False></Flag></Flags></Summary>'
    area = f'<Area><Property><Id>1</Id><Name>Area</Name></Property><BgImages>{cells}</BgImages><MenuCards spreadtype="Custom">{cards}</MenuCards></Area>'
    with ZipFile(path, "w") as z:
        z.writestr("Summary.xml", summary)
        z.writestr("Area/01.xml", area)
        z.writestr("Material/test.bmp", bitmap((0,0,0)))
    return path


def verify(root):
    path = fixture(root / "probe.wsn")
    inn = root / "inn.json"
    inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn", version=7, name="Layer test", party=dict(money=0,backpack=[],members=[dict(name="Hero",level=1,coupons={})]),adventurers=[])), encoding="utf8")
    with Client() as c:
        v = c.result("start", path=str(path), inn_path=str(inn), visual_playback=True)
        assert [(x["layer"], x["foreground"]) for x in v["background_layers"]] == [(0,False),(101,False),(201,True)], v
        assert [x["layer"] for x in v["cards"]] == [100,102,202], v
        v = c.result("click", id=0)
        assert v["message"] == "Cleared" and [x["layer"] for x in v["background_layers"]] == [0,201,103], v
        assert c.result("suspend")["phase"] == "suspended"
    with Client() as c:
        v = c.result("resume", inn_path=str(inn))
        assert [x["layer"] for x in v["background_layers"]] == [0,201,103], v
        v = c.result("choose", id=0)
        assert [x["layer"] for x in v["cards"]] == [100,102,202], v
        assert [x["layer"] for x in v["background_layers"]] == [0,201,103], v


if __name__ == "__main__":
    with TemporaryDirectory() as temp:
        verify(Path(temp))
    print("WSN numeric background/card layers and checkpoint OK")
