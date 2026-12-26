"""Direct and nested JPDC share one ordered JPY1 stage, including static recipes."""
import tempfile
from pathlib import Path
from zipfile import ZipFile
from eb_motion import setup
from eb_blend import capture_request, stage
from eb_timeline import ack, overlay_pixels
from effect_booster import png_pixels
from jpdc import snapshot
from jpdc_checkpoint import make_inn
from script_wait import Client

BASE=(22,33,44,255)
RED=(255,0,0,255)
GREEN=(0,255,0,255)


def cell(path):
    return (f'<BgImage mask="False"><ImagePath>{path}</ImagePath>'
            '<Location left="30" top="20"/><Size width="1" height="1"/></BgImage>')


def fixture(folder, archive):
    folder.mkdir()
    summary=setup(folder,"before.jpdc")
    area=folder/"Area/Area1.xml"
    area.write_text(area.read_text(encoding="utf8").replace("</BgImages>",
        cell("static.jpy1")+cell("timed.jpy1")+cell("after.jpdc")+cell("final.jpy1")+"</BgImages>"),encoding="utf8")
    for name in ("before","static","during","after","final"):
        (folder/f"{name}.jpdc").write_text(
            f"[jpdc:init]\nclip=5,8,1,1\ncopymode=2\nsavefilename={name}.bmp\n",encoding="ascii")
    for name in ("static","final"):
        (folder/f"{name}.jpy1").write_text(f"[init]\nbackwidth=1\nbackheight=1\n[pixel]\nfilename={name}.jpdc\ntransparent=0\n",encoding="ascii")
    (folder/"timed.jpy1").write_text("""[init]
backwidth=1
backheight=1
[first]
width=1
height=1
color=#ff0000
visible=0
transparent=0
animation=1
animeposition=5,8
wait=15
[click]
animation=4
wait=-1
[capture]
filename=during.jpdc
visible=0
transparent=0
[green]
width=1
height=1
color=#00ff00
visible=0
transparent=0
animation=1
animeposition=5,8
wait=20
""",encoding="ascii")
    if archive:
        summary=folder.parent/"test.wsn"
        with ZipFile(summary,"w") as z:
            for f in folder.rglob("*"):
                if f.is_file(): z.write(f,f.relative_to(folder).as_posix())
    return summary


def verify(root, archive):
    root.mkdir()
    folder=root/"scenario"
    summary=fixture(folder,archive)
    inn=root/"inn.json"
    make_inn(inn)
    before=snapshot(folder)
    archive_before=summary.read_bytes() if archive else None
    cfg=dict(inn_path=str(inn),capture_stage=True,effect_booster_playback=True,effect_booster_blend_capture=True)
    def images(client):
        for name,expected in (("before.jpdc",BASE),("before.bmp",BASE),("static.jpy1",BASE),
                              ("during.bmp",RED),("after.jpdc",GREEN),("after.bmp",GREEN),("final.jpy1",GREEN)):
            assert png_pixels(client.send("effect_booster_image",path=name)) == [[expected]],name
    with Client() as client:
        assert client.result("start",path=str(summary),member_levels=[2],**cfg)["message"]=="Before"
        capture=client.result("choose",id=0)
        assert capture["capture_kind"]=="effect_booster_backdrop"
        frame=client.result("ack_capture",**capture_request(capture,stage(BASE)))
        assert frame["effect_booster_wait_ms"]==15 and overlay_pixels(frame)==[[RED]]
        assert "error" in client.send("effect_booster_image",path="after.bmp")
        frame=ack(client,frame)
        assert frame["effect_booster_wait_requires_click"]
        assert "error" in client.send("ack_effect_booster_frame",effect_booster_frame_id=frame["effect_booster_frame_id"])
        frame=ack(client,frame,True)
        assert frame["effect_booster_wait_ms"]==20 and overlay_pixels(frame)==[[GREEN]]
        final=ack(client,frame)
        assert final["message"]=="After" and final["money"]==12 and final["effect_booster_epoch"]==1
        images(client)
        assert client.result("suspend")["phase"]=="suspended"
    with Client() as client:
        resumed=client.result("resume",**cfg)
        assert resumed["message"]=="After" and resumed["money"]==12
        assert "effect_booster_frame_id" not in resumed
        images(client)
    assert snapshot(folder)==before
    if archive: assert summary.read_bytes()==archive_before


if __name__=="__main__":
    with tempfile.TemporaryDirectory() as temp:
        verify(Path(temp)/"directory",False)
        verify(Path(temp)/"archive",True)
    print("Mixed direct, static and timed JPDC: order, click wait, aliases and cold resume passed.")
