"""Same JPDC root can be captured at multiple points without aliasing cells."""
import tempfile,json
from pathlib import Path
from eb_blend import capture_request,stage
from eb_timeline import ack,overlay_pixels
from jpdc_mixed_order import fixture, BASE, RED, GREEN
from jpdc_checkpoint import make_inn
from effect_booster import png_pixels
from script_wait import Client
from jpdc import snapshot
from eb_active_checkpoint import CAPS,suspend,resume


def verify(root):
    root.mkdir()
    folder=root/"scenario"; summary=fixture(folder,False)
    area=folder/"Area/Area1.xml"
    s=area.read_text(encoding="utf8").replace("before.jpdc","shared.jpdc").replace("after.jpdc","shared.jpdc")
    area.write_text(s,encoding="utf8")
    (folder/"shared.jpdc").write_text("[jpdc:init]\nclip=5,8,1,1\ncopymode=2\nsavefilename=shared.bmp\n",encoding="ascii")
    for path,original in (("static.jpy1","static.jpdc"),("timed.jpy1","during.jpdc")):
        file=folder/path
        file.write_text(file.read_text(encoding="utf8").replace(original,"shared.jpdc"),encoding="utf8")
    before=snapshot(folder)
    inn=root/"inn.json";make_inn(inn)
    def assert_images(c,view):
        keys=[layer["image_path"] for layer in view["background_layers"]
              if layer.get("image_path","").startswith("_reiwa-jpdc-order/cell/")]
        assert len(keys)==2 and keys[0]!=keys[1],keys
        for key,color in zip(keys,(BASE,GREEN)):
            assert png_pixels(c.send("effect_booster_image",path=key)) == [[color]],key
        assert png_pixels(c.send("effect_booster_image",path="static.jpy1"))==[[BASE]]
        assert png_pixels(c.send("effect_booster_image",path="shared.bmp"))==[[GREEN]]
        assert "error" in c.send("effect_booster_image",path="_reiwa-jpdc-order/cell/999/1.jpdc")
        return keys
    with Client() as c:
        c.result("start",path=str(summary),inn_path=str(inn),member_levels=[2],**CAPS)
        capture=c.result("choose",id=0)
        frame=c.result("ack_capture",**capture_request(capture,stage(BASE)))
        assert overlay_pixels(frame)==[[RED]]
        frame=ack(c,frame)
        suspend(c,inn)
    with Client() as c:
        frame=resume(c,inn)
        assert frame["effect_booster_wait_requires_click"]
        frame=ack(c,frame,True)
        final=ack(c,frame)
        assert final["message"]=="After"
        keys=assert_images(c,final)
        c.result("suspend")
    with Client() as c:
        v=c.result("resume",inn_path=str(inn),capture_stage=True,effect_booster_playback=True,effect_booster_blend_capture=True)
        assert v["message"]=="After" and assert_images(c,v)==keys
    assert snapshot(folder)==before
    print("Repeated direct + nested JPDC: distinct per-cell pixels, original alias and cold resume passed.")


if __name__=="__main__":
    with tempfile.TemporaryDirectory() as temp:
        verify(Path(temp)/"case")
