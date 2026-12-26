"""Drive ordered JPY1 playback and JPDC reuse through the production JSONL entry point."""
import argparse
import base64
from pathlib import Path
import tempfile

from effect_booster import png_pixels
from jpdc import snapshot
from script_wait import Client


def overlay_pixels(view):
    image = view["effect_booster_overlay"]
    return png_pixels({"result": {"width": image["width"], "height": image["height"], "png": list(base64.b64decode(image["png_b64"]))}})


def ack(client, step, click=False):
    return client.result("ack_effect_booster_frame",
                         effect_booster_frame_id=step["effect_booster_frame_id"],
                         effect_booster_clicked=click)


def author_background(path):
    return f"""<Change type="BgImage"><BgImages><BgImage mask="False"><ImagePath>{path}</ImagePath>
        <Location left="3" top="5"/><Size width="10" height="10"/></BgImage></BgImages></Change>"""


def synthetic(folder):
    (folder / 'Area').mkdir()
    summary = folder / 'Summary.xml'
    summary.write_text("""<Summary dataVersion="4"><Property><Name>Ordered JPY</Name>
    <Author>Verifier</Author><StartAreaId>1</StartAreaId></Property></Summary>""", encoding="utf8")
    (folder / "timeline.jpy1").write_text("""[init]
backwidth=10
backheight=10
backcolor=#081018
[first]
width=3
height=3
color=#ff0000
transparent=0
position=1,2
animeposition=12,45
animeclip=13,46,1,1
animation=1
wait=25
[hold]
animation=4
wait=-1
[temporary]
width=2
height=2
color=#00ff00
transparent=0
visible=0
animeposition=13,46
animation=2
wait=30
[restore]
width=1
height=1
color=#0000ff
visible=0
transparent=0
animeposition=20,19
animation=3
""", encoding='ascii')
    (folder / "nested.jpy1").write_text("""[init]
filename=timeline.jpy1
animation=4
wait=-1
""", encoding='ascii')
    (folder / 'Area/Area1.xml').write_text(f"""<Area><Property><Id>1</Id><Name>Stage</Name></Property>
    <Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>
    <Change type="BgImage"><BgImages><ColorCell><BlendMode>Normal</BlendMode>
    <Color r="0" g="0" b="0" a="255"/><Location left="0" top="0"/>
    <Size width="632" height="420"/></ColorCell></BgImages></Change>
    <Talk type="Message"><Text>Before</Text></Talk>
    <Get type="Money" value="7"/>{author_background("nested.jpy1")}
    <Get type="Money" value="11"/><Talk type="Message"><Text>After</Text></Talk>
    <Wait value="3"/><Talk type="Message"><Text>After ordinary wait</Text></Talk>
    </ContentsLine></Contents></Event></Events></Area>""", encoding='utf8')
    original = snapshot(folder)
    req = dict(path=str(summary), member_levels=[2], yield_waits=True)
    with Client() as client:
        client.result("start", **req)
        assert client.result("choose", id=0)["message"] == "After"
    with Client() as client:
        client.result("start", **req, effect_booster_playback=True)
        frame = client.result("choose", id=0)
        assert frame["phase"] == "effect_booster_playback" and frame["can_save"] is False
        assert "effect_booster_backdrop" not in frame
        assert frame["money"] == 7 and frame["effect_booster_wait_ms"] == 25
        assert frame["effect_booster_wait_requires_click"] is False
        assert not any(layer.get("image_path") == "nested.jpy1" for layer in frame["background_layers"])
        assert overlay_pixels(frame) == [[(255, 0, 0, 255)]]
        assert (frame["effect_booster_overlay"]["x"], frame["effect_booster_overlay"]["y"]) == (13, 46)
        old_id = frame["effect_booster_frame_id"]
        for command, kwargs in [
            ("choose", {"id": 0}), ("ack_wait", {"wait_id": old_id}),
            ("ack_effect_booster_frame", {"effect_booster_frame_id": old_id + 500}),
        ]:
            assert "error" in client.send(command, **kwargs)
        frame = ack(client, frame)
        assert frame["effect_booster_wait_requires_click"] is True
        assert frame["effect_booster_wait_ms"] == 0 and frame["money"] == 7
        assert overlay_pixels(frame) == [[(255,0,0,255)]]
        assert "error" in client.send("ack_effect_booster_frame", effect_booster_frame_id=old_id)
        assert "requires explicit click" in client.send("ack_effect_booster_frame",
            effect_booster_frame_id=frame["effect_booster_frame_id"])["error"]
        frame=ack(client, frame, True)
        assert frame["effect_booster_wait_ms"] == 30 and overlay_pixels(frame)[0][0] == (0,255,0,255)
        frame=ack(client,frame)
        assert frame["effect_booster_wait_ms"] == 0
        pixels = overlay_pixels(frame)
        assert pixels[0][-1] == (0,0,255,255) and pixels[-1][0] == (255,0,0,255)
        frame=ack(client,frame)
        assert frame["effect_booster_wait_requires_click"] is True
        assert "error" in client.send("ack_effect_booster_frame", effect_booster_frame_id=frame["effect_booster_frame_id"])
        after=ack(client,frame,True)
        assert after["message"] == "After" and after["money"] == 18 and after["effect_booster_clear_overlay"] is True
        rendered = png_pixels(client.send("effect_booster_image", path="nested.jpy1"))
        assert rendered[2][1] == (255,0,0,255) and rendered[0][0] == (8,16,24,255)
        ordinary = client.result("choose", id=0)
        assert ordinary["phase"] == "wait" and ordinary["wait_ms"] == 300
        assert client.result("ack_wait",wait_id=ordinary["wait_id"])["message"] == "After ordinary wait"
    assert snapshot(folder) == original


def binary_fixture(folder, is_next):
    from coupon_roundtrip import compact, field, next_message, next_node, next_text, node, number
    from coupon_roundtrip import message, write_classic_area, write_next_area, write_summary
    write_summary(folder, 70000 if is_next else 40000, "Temporal JPY1")
    (folder / "hold.jpy1").write_text("[init]\nbackwidth=1\nbackheight=1\nanimation=4\nwait=-1\n", encoding="ascii")
    coords = number(0) * 2 + number(70001 if is_next else 40001) + number(1)
    if is_next:
        payload = compact(1) + coords + bytes(4) + next_text("hold.jpy1") + bytes(3)
        switch = next_node(8, children=[next_message("After")], payload=payload)
        write_next_area(folder, next_message("Before", switch))
    else:
        payload = number(1) + coords + field("hold.jpy1") + bytes(1) + field("") + bytes(1)
        switch = node(8, "", [message("", "After")], payload)
        write_classic_area(folder, message("", "Before", [switch]))
    with Client() as client:
        client.result("start", path=str(folder / "Summary.wsm"), effect_booster_playback=True,
                      member_levels=[2], party_size=1)
        frame = client.result("choose", id=0)
        assert frame["phase"] == "effect_booster_playback" and frame["effect_booster_wait_requires_click"]
        assert "error" in client.send("ack_effect_booster_frame", effect_booster_frame_id=frame["effect_booster_frame_id"])
        result = ack(client, frame, True)
        assert result["message"] == "After" and result.get("effect_booster_clear_overlay")


def real(summary):
    before = snapshot(summary.parent)
    with Client() as client:
        intro = client.result("start", path=str(summary), capture_stage=True,
                              effect_booster_playback=True, member_levels=[2]*6)
        assert intro["phase"]=="message"
        first = client.result("choose", id=0)
        assert first["phase"] == "capture_stage" and len(first["capture_paths"]) == 6
        # Simulated stage pixels: six distinguishable solid portraits at actual PCCell positions.
        portraits = [(90+i*19, 18+i*21, 20+i*15, 255) for i in range(6)]
        stage = bytearray(632*420*4)
        def paint(pixels,x,y):
            for row, line in enumerate(pixels):
                offset = ((y+row)*632+x)*4
                stage[offset:offset+len(line)*4] = b"".join(map(bytes,line))
        def capture(view):
            return client.result("ack_capture", capture_id=view["capture_id"], width=632,height=420,
                                 rgba_b64=base64.b64encode(stage).decode("ascii"))
        def gray(r,g,b,a):
            lum=(306*r+601*g+117*b)>>10
            return (lum,lum,lum,a)
        expected=[gray(*color) for color in portraits]
        for i,rgba in enumerate(portraits):
            paint([[(10,20,30,255) if x<2 or y<2 else rgba for x in range(74)] for y in range(94)],i*75,0)
        frame=capture(first)
        ids=set()
        for i in range(6):
            assert frame["phase"]=="effect_booster_playback" and frame["effect_booster_epoch"]==1
            ids.add(frame["effect_booster_frame_id"])
            assert overlay_pixels(frame)[10][10] == expected[i], (i, overlay_pixels(frame)[10][10],expected[i])
            frame=ack(client,frame)
        assert len(ids)==6 and frame["phase"]=="capture_stage" and len(frame["capture_paths"])==6
        assert frame["capture_mode"]==2 and frame["effect_booster_clear_overlay"] is True
        assets=[layer for layer in frame["background_layers"] if layer.get("image_path","").lower().endswith("jpy1")]
        assert len(assets)==6
        for i,layer in enumerate(assets):
            assert layer["x"]==i*75 and layer["y"]==95
            pixels=png_pixels(client.send("effect_booster_image", path=layer["image_path"], mask=layer["mask"]))
            assert pixels[10][10]==expected[i], (i,pixels[10][10],expected[i],layer)
            paint(pixels,layer["x"],layer["y"])
        ready=capture(frame)
        assert ready["phase"]=="message" and "\u5f79\u5272\u3092\u8a2d\u5b9a" in ready["message"]
        assert ready["effect_booster_epoch"]==2
        for i,color in enumerate(expected):
            pixels=png_pixels(client.send("effect_booster_image", path=f"Material/Material/PC{i+1} - コピー.bmp"))
            assert pixels[10][10]==color, (i,pixels[10][10],color)
    assert snapshot(summary.parent)==before
    print("Real Py opening: six distinct source colors, six ordered filtered tiles, six processed virtual recaptures, role setup.")


def full_stage_fade(folder):
    """A 30-frame, 1s full-screen fade is finite authored work, not a large static raster."""
    (folder / "Area").mkdir(parents=True)
    summary = folder / "Summary.xml"
    summary.write_text("""<Summary dataVersion="4"><Property><Name>Timed full-stage fade</Name>
        <Author>Verifier</Author><StartAreaId>1</StartAreaId></Property></Summary>""", encoding="utf8")
    (folder / "Area/Area1.xml").write_text(f"""<Area><Property><Id>1</Id><Name>Stage</Name></Property>
        <Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>
        {author_background("fade.jpy1")}<Talk type="Message"><Text>After full-screen fade</Text></Talk>
        </ContentsLine></Contents></Event></Events></Area>""", encoding="utf8")
    def write_fade(wait, width=632, height=420, count=30, animation=3):
        script = (f"[init]\nbackwidth={width}\nbackheight={height}\nbackcolor=#000000\n"
                  f"[base]\nwidth={width}\nheight={height}\ncolor=#000000\nsavecache=1\n")
        for i in range(1, count + 1):
            script += (f"[frame{i}]\nloadcache=1\ntransparent=0\npaintmode=3\n"
                       f"alpha={i * 255 // count}\nanimation={animation}\nwait={wait}\n")
        (folder / "fade.jpy1").write_text(script, encoding="ascii")
    req = dict(path=str(summary), member_levels=[2], effect_booster_playback=True, effect_booster_screen_overlay=True)
    write_fade(33)
    with Client() as c:
        frame = c.result("start", **req)
        for i in range(1, 31):
            assert frame["phase"] == "effect_booster_playback", frame.get("phase")
            assert frame["effect_booster_wait_ms"] == 33
            assert frame["effect_booster_screen_display"]["rgba"] == [0, 0, 0, i * 255 // 30]
            if i in (1, 15, 30):
                image = overlay_pixels(frame)
                assert (len(image), len(image[0])) == (420, 632)
                assert image[0][0] == (0, 0, 0, i * 255 // 30), (i, image[0][0])
            frame = ack(c, frame)
        assert frame["message"] == "After full-screen fade"
        rendered = c.result("effect_booster_image", path="fade.jpy1")
        assert (rendered["width"], rendered["height"]) == (632, 420)
        assert png_pixels({"result": rendered})[0][0] == (0, 0, 0, 255)
    # Identical zero-wait work cannot borrow timed allowance. Nor can a
    # static section with an unrelated wait (animation=0).
    for wait, animation in ((0, 3), (33, 0)):
        write_fade(wait, animation=animation)
        with Client() as c:
            reply = c.send("start", **req)
            if "error" not in reply:
                reply = c.send("effect_booster_image", path="fade.jpy1")
            assert "pixel work limit exceeded" in reply.get("error", ""), reply
    # Large timed work exceeds the unchanged ordinary + bounded extra budget.
    # Suppress playback here so the static completed raster exercises exactly
    # the same scoped timed-credit guard independent of PNG/draw frame limits.
    write_fade(33, width=1024, height=1024, count=40)
    area = folder / "Area/Area1.xml"
    area.write_text(area.read_text(encoding="utf8").replace(author_background("fade.jpy1"), ""),
                    encoding="utf8")
    with Client() as c:
        c.result("start", **req)
        reply = c.send("effect_booster_image", path="fade.jpy1")
        assert "pixel work limit exceeded" in reply.get("error", ""), reply
    # Two finite 40-frame full-stage recipes in a single composite must still
    # hit the aggregate limit; a recursive child cannot renew that budget.
    write_fade(33, count=40)
    (folder / "nested-fades.jpy1").write_text(
        "[init]\nbackwidth=632\nbackheight=420\n"
        "[first]\nfilename=fade.jpy1\n[second]\nfilename=fade.jpy1\n", encoding="ascii")
    with Client() as c:
        c.result("start", **req)
        reply = c.send("effect_booster_image", path="nested-fades.jpy1")
        assert "pixel work limit exceeded" in reply.get("error", ""), reply


def many_small_frames(folder):
    """Multiple finite recipes may exceed 128 acknowledgements, not byte or pixel budgets."""
    from eb_motion import setup
    folder.mkdir()
    summary=setup(folder)
    recipe=folder/"effect.jpy1"
    def write(count):
        children=[]
        for start in range(0,count,80):
            name=f"part{start}.jpy1"
            children.append(f"[part{start}]\nfilename={name}\nvisible=0\n")
            (folder/name).write_text("[init]\nbackwidth=1\nbackheight=1\n" + "".join(
                f"[frame{i}]\nwidth=1\nheight=1\ncolor=#123456\nvisible=0\ntransparent=0\nanimation=3\nanimeposition={i%32},0\nwait=1\n"
                for i in range(start,min(start+80,count))),encoding="ascii")
        recipe.write_text("[init]\nbackwidth=1\nbackheight=1\n"+"".join(children),encoding="ascii")
    req=dict(path=str(summary),member_levels=[2],effect_booster_playback=True)
    write(300)
    with Client() as c:
        c.result("start",**req)
        frame=c.result("choose",id=0)
        for i in range(300):
            assert frame["phase"]=="effect_booster_playback"
            assert frame["effect_booster_overlay"]["x"]==i%32 and frame["effect_booster_wait_ms"]==1
            frame=ack(c,frame)
        assert frame["message"]=="After"
    write(513)
    with Client() as c:
        c.result("start",**req)
        assert "frame count limit exceeded" in c.send("choose",id=0)["error"]


def photographic_fade(folder):
    """Repeated full-stage rasters fit the existing PNG budget losslessly."""
    import random
    import struct
    import zlib
    from eb_motion import setup
    folder.mkdir()
    summary=setup(folder,"photo.jpy1")
    w,h=632,420
    randomizer=random.Random(103)
    rgb=[]
    for y in range(h):
        start=[randomizer.randrange(256) for _ in range(3)]
        step=[randomizer.randrange(1,128) for _ in range(3)]
        rgb.append([tuple((start[c]+x*step[c])%256 for c in range(3)) for x in range(w)])
    rows=b"".join(bytes(channel for pixel in row for channel in reversed(pixel)) for row in reversed(rgb))
    bmp=struct.pack("<2sIHHI",b"BM",54+len(rows),0,0,54)+struct.pack("<IiiHHIIiiII",40,w,h,1,24,0,len(rows),0,0,0,0)+rows
    (folder/"source.bmp").write_bytes(bmp)
    raw=b"".join(b"\0"+bytes(c for pixel in row for c in (*pixel,255)) for row in rgb)
    # A finite photographic-like sequence exceeded the previous 8 MiB
    # encoded frame cap with unfiltered scanlines.
    count=30
    assert len(zlib.compress(raw,1))*count > 8*1024*1024
    recipe="[init]\nbackwidth=632\nbackheight=420\n[seed]\nfilename=source.bmp\nvisible=0\ntransparent=0\nsavecache=1\n"
    for i in range(1,count+1):
        recipe+=f"[frame{i}]\nloadcache=1\ntransparent=0\nvisible=0\npaintmode=3\nalpha={i*255//count}\nanimation=3\nwait=33\n"
    (folder/"photo.jpy1").write_text(recipe,encoding="ascii")
    with Client() as c:
        c.result("start",path=str(summary),member_levels=[2],effect_booster_playback=True)
        frame=c.result("choose",id=0)
        total=0
        for i in range(1,count+1):
            assert frame["phase"]=="effect_booster_playback" and frame["effect_booster_wait_ms"]==33
            total+=len(base64.b64decode(frame["effect_booster_overlay"]["png_b64"]))
            if i in (1,15,30):
                pixels=overlay_pixels(frame)
                for x,y in ((0,0),(251,120),(631,419)):
                    assert pixels[y][x]==(*rgb[y][x],i*255//count)
            frame=ack(c,frame)
        assert frame["message"]=="After" and total < 8*1024*1024
    print("Lossless full-stage gradient fade: 30 frames, bounded PNG data, exact RGBA samples.")


def actual_wait_asset(path, folder):
    # Only the authored recipe is reused. We do not claim to have played to its original event.
    (folder / "Area").mkdir()
    summary = folder / "Summary.xml"
    summary.write_text('<Summary dataVersion="4"><Property><Name>Authored wait probe</Name><Author>Verifier</Author><StartAreaId>1</StartAreaId></Property></Summary>',encoding='utf8')
    (folder / "source.jpy1").write_bytes(path.read_bytes())
    (folder / "Area/Area1.xml").write_text(f"""<Area><Property><Id>1</Id><Name>Stage</Name></Property>
    <Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>
    {author_background("source.jpy1")}<Talk type="Message"><Text>After real wait</Text></Talk>
    </ContentsLine></Contents></Event></Events></Area>""",encoding='utf8')
    with Client() as c:
        frame=c.result("start",path=str(summary),member_levels=[2],effect_booster_playback=True)
        assert frame["phase"]=="effect_booster_playback" and frame["effect_booster_wait_ms"]==1000
        assert frame["effect_booster_wait_requires_click"] is False and frame["effect_booster_clear_overlay"] is True
        assert ack(c,frame)["message"]=="After real wait"
    print("Real 1-second JPY1 asset: transparent stage, 1000ms boundary, then authored synthetic continuation.")


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--real-summary",type=Path)
    parser.add_argument("--wait-asset",type=Path)
    args=parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        synthetic(Path(tmp))
        binary_fixture(Path(tmp)/"classic", False)
        binary_fixture(Path(tmp)/"next", True)
        full_stage_fade(Path(tmp)/"full-stage")
        photographic_fade(Path(tmp)/"photographic")
        many_small_frames(Path(tmp)/"many-small")
    if args.wait_asset:
        with tempfile.TemporaryDirectory() as tmp:
            actual_wait_asset(args.wait_asset, Path(tmp))
    if args.real_summary:
        real(args.real_summary)
    print("Ordered JPY1 playback, clipped overlays, timed/click waits, and one-time ack verified.")
