"""WSN auto-spread after movement: Py flag redraw vs next-round removal."""
import json
from pathlib import Path
import tempfile
from zipfile import ZipFile

from wsn_card_move import area, card, event, line, move, position, result


MOVE = move(positiontype="Absolute", x=44, y=66, scale=75, layer=130, cardspeed=0)
SHOW = '<Set type="Flag" flag="Hidden" value="True"/>'
HIDE = '<Set type="Flag" flag="Hidden" value="False"/>'
VANISH = ('<Branch type="RandomSelect"><CastRanges><CastRange>Enemy</CastRange></CastRanges>'
          '<Contents><ContentsLine><Start name="○"/>'
          '<Effect targetm="Selected" effecttype="None" resisttype="Unfail">'
          '<Motions><Motion type="VanishTarget" element="All"/></Motions></Effect>'
          '<Talk type="Message"><Text>Removed</Text></Talk></ContentsLine></Contents></Branch>')


def talk(text):
    return f'<Talk type="Message"><Text>{text}</Text></Talk>'


def fixture(path, *, auto=True, opening=MOVE, round1="", area_opening=""):
    summary = ('<Summary dataVersion="4" wsnversion="4"><Property><Name>Enemy spread</Name>'
               '<Author>Test</Author><StartAreaId>1</StartAreaId></Property>'
               '<Flags><Flag default="False"><Name>Hidden</Name><True>Y</True><False>N</False></Flag>'
               '<Flag default="False"><Name>Other</Name><True>Y</True><False>N</False></Flag></Flags></Summary>')
    enemies = "".join(
        f'<EnemyCard><Property><Id>{i}</Id><CardGroup>Group</CardGroup>'
        f'<Flag>{"Hidden" if i == 3 else ""}</Flag><Location left="{100*i}" top="100"/>'
        '<Size scale="100%"/><Layer>100</Layer></Property></EnemyCard>'
        for i in (1, 2, 3))
    events = event(line(opening), 5)
    if round1:
        events = events.removesuffix("</Events>") + event(line(round1), -1).removeprefix("<Events>")
    battle = ('<Battle><Property><Id>1</Id><Name>Battle</Name></Property>'
              f'<EnemyCards spreadtype="{"Auto" if auto else "Custom"}">{enemies}</EnemyCards>'
              + events + '</Battle>')
    with ZipFile(path, "w") as archive:
        archive.writestr("Summary.xml", summary)
        archive.writestr("Area/01.xml", area(1, card("Fight", 100, 100, click='<Start type="Battle" id="1"/>'), opening=area_opening))
        archive.writestr("Battle/01.xml", battle)
        for i in (1, 2, 3):
            archive.writestr(f"CastCard/{i:02}.xml",
                             f'<CastCard><Property><Id>{i}</Id><Name>Foe {i}</Name>'
                             '<Level>1</Level><Life max="500">500</Life>'
                             '<Status><Bind duration="20"/></Status></Property></CastCard>')


def make_inn(path):
    path.write_text(json.dumps(dict(format="reiwa-cardwirth-inn", version=7,
        name="Spread test", party=dict(money=0, backpack=[],
        members=[dict(name="Test", level=6, coupons={})]))), encoding="utf8")


CLICK = dict(command="click", id=0)
CHOOSE = dict(command="choose", id=0)
TURN = dict(command="start_battle_round")
SUSPEND = dict(command="suspend")


def layout(view, *, auto, ids=None, moved=False):
    battle = view["battle"]
    assert battle["auto_arrange"] == auto, battle
    enemies = battle["enemies"]
    actual_ids = [e["id"] for e in enemies]
    if ids is not None:
        assert actual_ids == ids, battle
    assert actual_ids == sorted(actual_ids), battle
    expected = [(44, 66, 75, 130)] * len(enemies) if moved else [
        ((637 - 100 * len(enemies)) // 2 + 100 * i, 75, 100, 130)
        for i in range(len(enemies))]
    assert [position(e) for e in enemies] == expected, battle
    return actual_ids


def verify(root):
    def run(name, **kwargs):
        path = root / (name + ".wsn")
        inn = root / (name + ".json")
        make_inn(inn)
        fixture(path, **kwargs)
        return (dict(command="start", path=str(path), inn_path=str(inn), visual_playback=True),
                dict(command="resume", inn_path=str(inn)))

    # A different flag or a no-op assignment must not erase explicit moves.
    start, resume = run("unchanged", round1='<Set type="Flag" flag="Other" value="True"/>' + HIDE)
    _, ready, second, _ = result(start, CLICK, TURN, SUSPEND)
    layout(ready, auto=False, ids=[0, 1], moved=True)
    layout(second, auto=False, ids=[0, 1], moved=True)
    restored, = result(resume)
    layout(restored, auto=False, ids=[0, 1], moved=True)
    assert not restored.get("visual_events"), restored

    # Reboot's flag redraw happens in the event, before ready(), including the
    # very first battle event. Scale resets, but sprite layer does not.
    start, resume = run("reinforcements", opening=MOVE + talk("Moved") + SHOW + talk("Shown"),
                        round1=HIDE + talk("Hidden"))
    _, moved, _ = result(start, CLICK, SUSPEND)
    layout(moved, auto=False, ids=[0, 1], moved=True)
    restored, shown, _ = result(resume, CHOOSE, SUSPEND)
    layout(restored, auto=False, ids=[0, 1], moved=True)
    layout(shown, auto=True, ids=[0, 1, 2])
    restored, ready, hidden, second, _ = result(resume, CHOOSE, TURN, CHOOSE, SUSPEND)
    layout(restored, auto=True, ids=[0, 1, 2])
    layout(ready, auto=True, ids=[0, 1, 2])
    layout(hidden, auto=True, ids=[0, 1])
    layout(second, auto=True, ids=[0, 1])
    restored, = result(resume)
    layout(restored, auto=True, ids=[0, 1])
    assert not restored.get("visual_events"), restored

    # Removal without a flag command is different: retain the moved position
    # during the event, reset only when the next round is prepared.
    start, resume = run("vanish", round1=VANISH)
    _, ready, removed, _ = result(start, CLICK, TURN, SUSPEND)
    layout(ready, auto=False, ids=[0, 1], moved=True)
    remaining = layout(removed, auto=False, moved=True)
    assert len(remaining) == 1, removed
    restored, second, _ = result(resume, CHOOSE, SUSPEND)
    layout(restored, auto=False, ids=remaining, moved=True)
    layout(second, auto=True, ids=remaining)
    assert second["battle_round"] == 2, second
    restored, = result(resume)
    layout(restored, auto=True, ids=remaining)
    assert not restored.get("visual_events"), restored

    # Older checkpoints did not store the last spread count. Restore their
    # current visibility without replay, then still detect a new removal.
    start, resume = run("legacy", round1=VANISH)
    _, ready, _ = result(start, CLICK, SUSPEND)
    layout(ready, auto=False, ids=[0, 1], moved=True)
    inn = Path(resume["inn_path"])
    saved = json.loads(inn.read_text(encoding="utf8"))
    round_state = saved["next_checkpoint"]["battle"]["battle"]["round"]
    assert round_state.pop("wsn_spread_count") == 2
    inn.write_text(json.dumps(saved), encoding="utf8")
    restored, removed, second = result(resume, TURN, CHOOSE)
    layout(restored, auto=False, ids=[0, 1], moved=True)
    remaining = layout(removed, auto=False, moved=True)
    layout(second, auto=True, ids=remaining)

    # A subsequent relative move must use the new spread, not stale coordinates.
    start, _ = run("move-again", opening=MOVE + SHOW + move(positiontype="Relative", x=10, y=20, cardspeed=0))
    _, ready = result(start, CLICK)
    assert not ready["battle"]["auto_arrange"]
    assert [position(e) for e in ready["battle"]["enemies"]] == [
        (178, 95, 100, 130), (278, 95, 100, 130), (378, 95, 100, 130)], ready

    # A spread reset also discards the area movement record inherited by the
    # battle. When the scenario returns to the original area it is not reapplied.
    start, _ = run("return-area", area_opening=MOVE, opening=SHOW,
                   round1='<Change type="Area" id="2"/>')
    # Re-entering an area replays its entry event, so use a second area with
    # the same group and no opening move to distinguish inherited positions.
    path = Path(start["path"])
    with ZipFile(path, "a") as archive:
        archive.writestr("Area/02.xml", area(2, card("Returned", 200, 110)))
    _, ready, returned = result(start, CLICK, TURN)
    assert ready["battle"]["auto_arrange"], ready
    assert position(returned["cards"][0]) == (200,110,100,100), returned

    # Author-specified layout remains fixed regardless of visibility changes.
    start, resume = run("custom", auto=False, opening=MOVE + SHOW, round1=HIDE + talk("Hidden"))
    _, ready, hidden, second, _ = result(start, CLICK, TURN, CHOOSE, SUSPEND)
    layout(ready, auto=False, ids=[0, 1, 2], moved=True)
    layout(hidden, auto=False, ids=[0, 1], moved=True)
    layout(second, auto=False, ids=[0, 1], moved=True)
    restored, = result(resume)
    layout(restored, auto=False, ids=[0, 1], moved=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        verify(Path(tmp))
    print("WSN automatic enemy layout, timing and checkpoint passed.")
