"""Uniform full-stage effects keep the real game layout; exact raster is still available."""
import tempfile,json
from pathlib import Path
from dialogue_large_glyphs import bmp
from eb_motion import setup, waveform, data_cue
from eb_blend import capture_request,stage
from eb_timeline import ack
from eb_active_checkpoint import CAPS,suspend,resume
from jpdc_checkpoint import make_inn
from jpdc import snapshot
from script_wait import Client


def fixture(folder,kind):
    folder.mkdir();summary=setup(folder)
    (folder/'tone.wav').write_bytes(waveform())
    paint=1 if kind=='blend' else 3
    second=2 if kind=='blend' else 3
    size=631 if kind=='partial' else 632
    src=f'''[init]
backwidth=632
backheight=420
[first]
width=632
height=420
color=#000000
transparent=0
visible=0
paintmode={paint}
alpha=128
animation=3
animeposition=0,0
wait=-1
[sound]
filename=tone.wav
[second]
width={size}
height=420
color=#{'336699' if kind=='badblend' else 'ffffff'}
transparent=0
visible=0
paintmode={1 if kind=='badblend' else second}
alpha=64
animation=3
animeposition=0,0
wait=-1
'''
    if kind=='pattern':
        width, height = 632, 420
        image = bytearray(bmp(width, height, (255, 255, 255)))
        # Bottom-up 24-bit BMP with a 54-byte header and BGR pixels.
        stride = (width * 3 + 3) & ~3
        offset = 54 + (height - 1 - 20) * stride + 30 * 3
        image[offset:offset + 3] = bytes((170, 90, 30))
        (folder / 'pattern.bmp').write_bytes(image)
        src=src.replace('width=632\nheight=420\ncolor=#ffffff','filename=pattern.bmp')
    (folder/'effect.jpy1').write_text(src,encoding='ascii');return summary


def verify(root,kind):
    root.mkdir();folder=root/'scenario';summary=fixture(folder,kind);original=snapshot(folder)
    inn=root/'check.json';make_inn(inn);active=kind in ('fade','blend')
    caps=dict(CAPS,effect_booster_screen_overlay=kind!='legacy')
    with Client() as c:
        c.result('start',path=str(summary),inn_path=str(inn),member_levels=[2],**caps)
        v=c.result('choose',id=0)
        if v['phase']=='capture_stage':v=c.result('ack_capture',**capture_request(v,stage((22,33,44,255))))
        assert ('effect_booster_screen_display' in v)==active,(kind,v.keys())
        assert v['effect_booster_wait_requires_click']
        if active: assert v['effect_booster_screen_display']['rgba']==[0,0,0,255 if kind=='blend' else 128],v['effect_booster_screen_display']
        v=ack(c,v,True);assert data_cue(v)==waveform()
        if active:assert v['effect_booster_screen_display']=={}
        suspend(c,inn)
    with Client() as c:
        v=c.result('resume',inn_path=str(inn),**caps);assert 'effect_booster_sound' not in v
        assert ('effect_booster_screen_display' in v)==active
        if active: assert v['effect_booster_screen_display']['rgba']==[0,0,0,255 if kind=='blend' else 128]
        v=ack(c,v);assert v['effect_booster_wait_requires_click']
        if active: assert v['effect_booster_screen_display']['rgba']==[255,255,255,255 if kind=='blend' else 64],v['effect_booster_screen_display']
        v=ack(c,v,True);assert v['message']=='After' and 'effect_booster_screen_display' not in v
    assert original==snapshot(folder)
    print(kind,'passed',flush=True)


if __name__=='__main__':
    with tempfile.TemporaryDirectory() as t:
        for kind in ('fade','blend','partial','pattern','badblend','legacy'):
            verify(Path(t)/kind,kind)
