"""Cold resumes at every EffectBooster presentation boundary (opt-in client)."""
from pathlib import Path
import tempfile
import json
from eb_blend import capture_request, stage
from eb_timeline import ack, overlay_pixels
from jpdc_mixed_order import fixture, BASE, RED, GREEN
from jpdc_checkpoint import make_inn, make_fixture
from effect_booster import png_pixels
from script_wait import Client
from jpdc import snapshot
from eb_replace import fixture as replace_fixture
from eb_motion import setup, waveform, data_cue

CAPS=dict(capture_stage=True,effect_booster_playback=True,effect_booster_blend_capture=True,effect_booster_checkpoint=True)
CHOOSE=dict(command="choose",id=0)


def suspend(c,inn):
    assert c.result("suspend")["phase"]=="suspended"
    saved=inn.read_bytes()
    with Client() as old:
        assert "error" in old.send("resume",inn_path=str(inn),capture_stage=True,
            effect_booster_playback=True,effect_booster_blend_capture=True)
    assert inn.read_bytes()==saved


def resume(c,inn):
    v=c.result("resume",inn_path=str(inn),**CAPS)
    assert v["can_save"] is True,v
    return v


def mixed(root,archive):
    root.mkdir()
    folder=root/"scenario"
    summary=fixture(folder,archive)
    inn=root/"inn.json";make_inn(inn)
    before=snapshot(folder)
    with Client() as c:
        c.result("start",path=str(summary),inn_path=str(inn),member_levels=[2],**CAPS)
        capture=c.result("choose",id=0)
        assert capture["can_save"] and capture["capture_kind"]=="effect_booster_backdrop"
        suspend(c,inn)
    with Client() as c:
        capture=resume(c,inn)
        assert capture["capture_kind"]=="effect_booster_backdrop"
        frame=c.result("ack_capture",**capture_request(capture,stage(BASE)))
        assert frame["can_save"] and overlay_pixels(frame)==[[RED]] and frame["money"]==5
        assert "error" in c.send("effect_booster_image",path="after.bmp")
        suspend(c,inn)
    with Client() as c:
        frame=resume(c,inn)
        assert frame["effect_booster_wait_ms"]==15 and overlay_pixels(frame)==[[RED]]
        assert "effect_booster_resume_backdrop_png_b64" in frame
        frame=ack(c,frame)
        assert frame["can_save"] and frame["effect_booster_wait_requires_click"]
        suspend(c,inn)
    with Client() as c:
        frame=resume(c,inn)
        assert frame["effect_booster_wait_requires_click"] and overlay_pixels(frame)==[[RED]]
        assert "error" in c.send("ack_effect_booster_frame",effect_booster_frame_id=frame["effect_booster_frame_id"])
        frame=ack(c,frame,True)
        assert frame["can_save"] and overlay_pixels(frame)==[[GREEN]]
        suspend(c,inn)
    with Client() as c:
        frame=resume(c,inn)
        assert frame["effect_booster_wait_ms"]==20 and overlay_pixels(frame)==[[GREEN]]
        final=ack(c,frame)
        assert final["message"]=="After" and final["money"]==12 and final["effect_booster_epoch"]==1
        assert png_pixels(c.send("effect_booster_image",path="before.bmp"))==[[BASE]]
        assert png_pixels(c.send("effect_booster_image",path="during.bmp"))==[[RED]]
        assert png_pixels(c.send("effect_booster_image",path="after.bmp"))==[[GREEN]]
    assert snapshot(folder)==before
    print("mixed",archive,"capture + all 3 frames restored",flush=True)


def binary(root,format):
    root.mkdir()
    folder=root/"scenario"
    summary,path,alias,reuse=make_fixture(folder,format)
    inn=root/"inn.json";make_inn(inn)
    before=snapshot(folder)
    with Client() as c:
        c.result("start",path=str(summary),inn_path=str(inn),member_levels=[2],**CAPS)
        v=c.result("choose",id=0)
        assert v["phase"]=="capture_stage" and v["can_save"],v
        suspend(c,inn)
    with Client() as c:
        v=resume(c,inn)
        assert v["phase"]=="capture_stage"
        v=c.result("ack_capture",**capture_request(v,stage(BASE)))
        assert v["phase"]=="effect_booster_playback" and v["can_save"],v
        suspend(c,inn)
    with Client() as c:
        v=resume(c,inn)
        assert v["effect_booster_wait_requires_click"] and overlay_pixels(v)==[[BASE]],v
        v=ack(c,v,True)
        assert "After" in v["message"] and png_pixels(c.send("effect_booster_image",path=alias))==[[BASE]]
    assert snapshot(folder)==before
    print(format,"direct capture + click wait restored",flush=True)


def battle(root):
    root.mkdir()
    folder=root/"scenario"
    summary=replace_fixture(folder,True)
    inn=root/"inn.json";make_inn(inn)
    with Client() as c:
        c.result("start",path=str(summary),inn_path=str(inn),member_levels=[2],**CAPS)
        v=c.result("choose",id=0)
        assert v["can_save"] and v["capture_kind"]=="effect_booster_backdrop"
        v=c.result("ack_capture",**capture_request(v,stage(BASE)))
        assert v["can_save"] and v["effect_booster_wait_requires_click"]
        suspend(c,inn)
    with Client() as c:
        v=resume(c,inn)
        assert v["effect_booster_wait_requires_click"] and overlay_pixels(v)==[[RED]]
        v=ack(c,v,True)
        assert v["message"]=="After" and v["money"]==12
    print("WSN battle restored",flush=True)

def audio_and_corruption(root):
    root.mkdir()
    folder=root/"scenario";folder.mkdir()
    summary=setup(folder)
    (folder/"test.wav").write_bytes(waveform())
    (folder/"effect.jpy1").write_text("""[init]
backwidth=1
backheight=1
[first]
width=1
height=1
color=#ff0000
transparent=0
animation=3
animeposition=5,8
wait=10
[sound]
filename=test.wav
[click]
animation=4
wait=-1
[later-sound]
filename=test.wav
[second]
width=1
height=1
color=#00ff00
transparent=0
animation=3
animeposition=5,8
wait=10
""",encoding="ascii")
    inn=root/"inn.json";make_inn(inn)
    with Client() as c:
        c.result("start",path=str(summary),inn_path=str(inn),member_levels=[2],**CAPS)
        frame=c.result("choose",id=0)
        frame=ack(c,frame)
        assert frame["can_save"] and data_cue(frame)==waveform()
        suspend(c,inn)
    saved=inn.read_bytes()
    data=json.loads(saved)
    cp=data["next_checkpoint"]
    assert cp["version"]==6
    plan=cp["conversation"]["capture"]["plan"]
    for mutation in ("version","revision","geometry","compression"):
        corrupt=json.loads(saved)
        cp=corrupt["next_checkpoint"]
        plan=cp["conversation"]["capture"]["plan"]
        if mutation=="version": cp["version"]=4
        elif mutation=="revision": plan["source_revision"]="0"*64
        elif mutation=="geometry": plan["playback"]["frames"][0]["overlay"]["Image"]["width"]=99999
        else: plan["playback"]["frames"][0]["overlay"]["Image"]["packed"]="AAAA"
        bad=json.dumps(corrupt).encode("utf8")
        inn.write_bytes(bad)
        with Client() as c:
            assert "error" in c.send("resume",inn_path=str(inn),**CAPS),mutation
        assert inn.read_bytes()==bad
    inn.write_bytes(saved)
    with Client() as c:
        frame=resume(c,inn)
        assert "effect_booster_sound" not in frame and overlay_pixels(frame)==[[RED]]
        frame=ack(c,frame)
        assert frame["effect_booster_wait_requires_click"]
        frame=ack(c,frame,True)
        assert data_cue(frame)==waveform()
        frame=ack(c,frame)
        assert overlay_pixels(frame)==[[GREEN]]
        assert ack(c,frame)["message"]=="After"
    print("Active sound-only frame: no repeated WAV, next WAV retained; corrupted checkpoints refused.",flush=True)


if __name__=="__main__":
    with tempfile.TemporaryDirectory() as temp:
        root=Path(temp)
        mixed(root/"WSN",False)
        mixed(root/"archive",True)
        binary(root/"Classic","Classic")
        binary(root/"NEXT","NEXT")
        battle(root/"battle")
        audio_and_corruption(root/"audio")
