"""WSN grouped relocation: positions, layers, speed, hidden targets, transition and suspension."""
from pathlib import Path
import json
import tempfile
from zipfile import ZipFile
from engine_test_client import engine_requests


def line(s):
    return "<ContentsLine>" + s + "</ContentsLine>"


def event(s, number=1):
    return (f'<Events><Event><Ignitions><Number>{number}</Number></Ignitions>'
            f'<Contents>{s}</Contents></Event></Events>')


def move(**attrs):
    return '<Move type="Card" cardgroup="Group" ' + " ".join(f'{k}="{v}"' for k, v in attrs.items()) + '/>'


def card(name, x, y, *, group="Group", flag="", scale=100, speed="Default", click=""):
    return (f'<MenuCard><Property><Name>{name}</Name><CardGroup>{group}</CardGroup>'
            f'<Flag>{flag}</Flag><Location left="{x}" top="{y}"/><Size scale="{scale}%"/>'
            f'<DealingSpeed>{speed}</DealingSpeed><Layer>100</Layer></Property>'
            + (event(click) if click else "") + '</MenuCard>')


def area(id, cards, opening="", auto=False):
    return (f'<Area><Property><Id>{id}</Id><Name>Area {id}</Name></Property>'
            f'<MenuCards spreadtype="{"Auto" if auto else "Custom"}">{cards}</MenuCards>'
            + (event(opening) if opening else "") + '</Area>')


def fixture(path, *, battle=False):
    hidden = '<Set type="Flag" flag="Hidden" value="True"/><Redisplay/>'
    opening = line(
        move(positiontype="Relative", x=20, y=-10, scale=80, layer=120, cardspeed=5)
        + move(positiontype="Percentage", x=50, y=25, cardspeed=0, overridecardspeed="True")
        + hidden + '<Talk type="Message"><Text>Moved cards remain visible</Text></Talk>')
    change = '<Change type="Area" id="2"/>'
    start_battle = '<Start type="Battle" id="1"/>'
    cards = (card("First", 100, 200, speed=3, click=start_battle if battle else change) +
             card("Hidden", 180, 250, flag="Hidden", speed=7) +
             card("Other", 25, 30, group="Other"))
    summary = ('<Summary dataVersion="4"><Property><Name>Move</Name><Author>Test</Author>'
               '<StartAreaId>1</StartAreaId></Property><Flags><Flag default="False">'
               '<Name>Hidden</Name><True>Y</True><False>N</False></Flag></Flags></Summary>')
    with ZipFile(path, "w") as archive:
        archive.writestr("Summary.xml", summary)
        archive.writestr("Area/01.xml", area(1, cards, "" if battle else opening))
        archive.writestr("Area/02.xml", area(2, card("Group continues", 400, 10, click='<Change type="Area" id="3"/>')))
        archive.writestr("Area/03.xml", area(3, card("Group removed", 400, 10, group="Other", click='<Change type="Area" id="2"/>')))
        if battle:
            foes = "".join(
                f'<EnemyCard><Property><Id>{i}</Id><CardGroup>Group</CardGroup>'
                f'<Flag>{"Hidden" if i==2 else ""}</Flag><Location left="{100*i}" top="{200-i}"/>'
                '<Size scale="100%"/><Layer>100</Layer></Property></EnemyCard>'
                for i in (1, 2))
            battle = ('<Battle><Property><Id>1</Id><Name>Battle</Name></Property>'
                      f'<EnemyCards spreadtype="Custom">{foes}</EnemyCards>'
                      + event(line(move(positiontype="Absolute", x=44, y=66, scale=75, layer=130, cardspeed=5)
                                   + hidden), 5) + '</Battle>')
            archive.writestr("Battle/01.xml", battle)
            for i in (1, 2):
                archive.writestr(f"CastCard/{i:02}.xml", f'<CastCard><Property><Id>{i}</Id><Name>Foe {i}</Name>'
                                 '<Level>1</Level><Life max="30">30</Life></Property></CastCard>')


def result(*commands):
    replies = engine_requests(*commands)
    assert all("result" in reply for reply in replies), replies
    return [reply["result"] for reply in replies]


def position(card):
    return tuple(card[k] for k in ("x", "y", "scale", "layer"))


def verify(root):
    path = root / "move.wsn"
    inn = root / "inn.json"
    start = dict(command="start", path=str(path), inn_path=str(inn), party_size=1, visual_playback=True)
    resume = dict(command="resume", inn_path=str(inn))
    click = dict(command="click", id=0)
    suspend = dict(command="suspend")
    fixture(path)
    first, saved = result(start, suspend)
    assert [position(c) for c in first["scene_cards"]] == [(60,15,80,120),(100,25,80,120),(25,30,100,100)], first
    frames = first["visual_events"]
    assert len(frames)==2, frames
    assert all(f["kind"]=="menu_cards" and f["wsn"] and f["animation"]=="flip" for f in frames)
    assert [f["cards"][0]["speed"] for f in frames] == [3, 0]
    assert all([c["id"] for c in f["cards"]]==[0] for f in frames), frames
    assert [position(f["scene"]["cards"][0]) for f in frames] == [(120,190,80,120),(60,15,80,120)]
    assert all([c["id"] for c in f["scene"]["cards"]]==[0,2] for f in frames)
    restored, idle, retained, reset, back = result(resume, dict(command="choose", id=0), click, click, click)
    assert [position(c) for c in restored["scene_cards"]] == [(60,15,80,120),(100,25,80,120),(25,30,100,100)]
    assert not restored.get("visual_events"), restored
    assert position(retained["cards"][0]) == (60,15,80,120)
    assert position(reset["cards"][0]) == (400,10,100,100)
    assert position(back["cards"][0]) == (400,10,100,100)

    fixture(path, battle=True)
    inn2 = root / "battle-inn.json"
    inn2.write_text(json.dumps(dict(format="reiwa-cardwirth-inn", version=7,
        party=dict(money=0, backpack=[], members=[dict(name="Test", coupons={})]))), encoding="utf8")
    opened, during, saved = result(dict(start, inn_path=str(inn2)), click, suspend)
    assert [position(c) for c in during["battle"]["enemies"]] == [(44,66,75,130),(44,66,75,130)], during
    frames = during["visual_events"]
    assert len(frames)==1 and frames[0]["kind"]=="wsn_enemy_cards", frames
    assert [c["id"] for c in frames[0]["cards"]] == [0], frames
    assert [c["id"] for c in frames[0]["scene"]["battle"]["enemies"]] == [0], frames
    restored, = result(dict(resume, inn_path=str(inn2)))
    assert [position(c) for c in restored["battle"]["enemies"]] == [(44,66,75,130),(44,66,75,130)], restored
    assert not restored.get("visual_events"), restored


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        verify(Path(tmp))
    print("WSN grouped card movement and checkpoint passed.")
