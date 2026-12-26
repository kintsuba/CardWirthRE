"""An optional display layer never changes the logical captured pixels."""
import tempfile
import json
from pathlib import Path
from eb_blend import capture_request, stage
from eb_timeline import ack, overlay_pixels
from jpdc_mixed_order import fixture, BASE, RED, GREEN
from jpdc_checkpoint import make_inn
from effect_booster import png_pixels
from script_wait import Client
from eb_active_checkpoint import CAPS, suspend, resume
from jpdc import snapshot
from eb_motion import waveform, data_cue


def live_pixels(frame):
    return overlay_pixels({"effect_booster_overlay": frame["effect_booster_live_display"]["image"]})


def verify(root, kind):
    root.mkdir()
    folder=root/"scenario"; summary=fixture(folder,False)
    p=folder/"timed.jpy1"; text=p.read_text(encoding="ascii")
    if kind=="equal": text=text.replace("#ff0000", "#16212c")
    elif kind=="late_party": text=text.replace("animeposition=5,8\nwait=20", "animeposition=5,300\nwait=20")
    elif kind=="late_blend": text=text.replace("[green]\n", "[green]\npaintmode=1\n")
    elif kind=="sound":
        (folder/"test.wav").write_bytes(waveform())
        text=text.replace("[click]", "[sound]\nfilename=test.wav\n[click]").replace("[green]", "[later-sound]\nfilename=test.wav\n[green]")
    p.write_text(text,encoding="ascii")
    original=snapshot(folder)
    inn=root/"inn.json";make_inn(inn)
    opted=kind!="legacy"; live=kind in ("normal","equal","sound")
    first=BASE if kind=="equal" else RED
    with Client() as c:
        enabled=c.result("hello",supported_versions=[1],client_capabilities=list(CAPS)+["effect_booster_live_overlay"])
        assert "effect_booster_live_overlay" in enabled["selected_capabilities"]
        disabled=c.result("hello",supported_versions=[1],client_capabilities=["effect_booster_live_overlay"])
        assert "effect_booster_live_overlay" not in disabled["selected_capabilities"]
        c.result("start",path=str(summary),inn_path=str(inn),member_levels=[2],**CAPS)
        v=c.result("choose",id=0)
        v=c.result("ack_capture",**capture_request(v,stage(BASE)),effect_booster_live_overlay=opted)
        assert v["effect_booster_backdrop"] and ("effect_booster_live_display" in v)==live,kind
        if kind=="equal": assert v.get("effect_booster_clear_overlay") is True
        else: assert overlay_pixels(v)==[[RED]]
        if live: assert live_pixels(v)==[[first]]
        v=ack(c,v)
        if kind=="sound":
            assert data_cue(v)==waveform() and v["effect_booster_live_display"]=={}
        else: assert ("effect_booster_live_display" in v)==live and v["effect_booster_wait_requires_click"]
        suspend(c,inn)
    if live:
        saved=inn.read_bytes()
        for key,value in (("wait_ms",999),("overlay",{"Image":{"x":0,"y":300,"width":1,"height":1,"packed":"AAAA","delta":False}})):
            bad=json.loads(saved); alt=bad["next_checkpoint"]["conversation"]["capture"]["plan"]["playback"]["live"]
            alt["frames"][0][key]=value
            payload=json.dumps(bad).encode("utf8");inn.write_bytes(payload)
            with Client() as c: assert "error" in c.send("resume",inn_path=str(inn),**CAPS)
            assert inn.read_bytes()==payload
        inn.write_bytes(saved)
    with Client() as c:
        v=resume(c,inn)
        assert ("effect_booster_live_display" in v)==live and "effect_booster_resume_backdrop_png_b64" in v
        if live: assert live_pixels(v)==[[first]]
        if kind=="sound":
            assert "effect_booster_sound" not in v
            v=ack(c,v)
            assert v["effect_booster_wait_requires_click"]
        v=ack(c,v,True)
        if kind=="sound":
            assert data_cue(v)==waveform() and v["effect_booster_live_display"]=={}
            v=ack(c,v)
        assert ("effect_booster_live_display" in v)==live
        if live: assert live_pixels(v)==[[GREEN]]
        v=ack(c,v)
        assert v["money"]==12 and v["message"]=="After" and "effect_booster_live_display" not in v
        assert png_pixels(c.send("effect_booster_image",path="before.bmp"))==[[BASE]]
        assert png_pixels(c.send("effect_booster_image",path="during.bmp"))==[[first]]
        if live: assert png_pixels(c.send("effect_booster_image",path="after.bmp"))==[[GREEN]]
    assert original==snapshot(folder)
    print(kind,"passed",flush=True)


if __name__=="__main__":
    with tempfile.TemporaryDirectory() as t:
        for kind in ("normal","equal","sound","late_party","late_blend","legacy"):
            verify(Path(t)/kind,kind)
