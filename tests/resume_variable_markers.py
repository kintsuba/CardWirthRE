"""Legacy intentional '=' marker restores defaults only on idle Classic/NEXT resume."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory

from background_inheritance import binary_cells, bitmap
from coupon_roundtrip import compact, next_message, next_node, next_text
from dialogue import field, message, node, number
from engine_test_client import engine_requests
from inn_management import inn_requests
from suspend_area import result

MARKED = r"Day\=Night"
COUNTER = "=Counter"
COORDINATE = r"Scene\Map_(x,y)=(1,2)"
NORMAL = "Normal"


def binary_fixture(root, is_next, marked=True, pause=False):
    root.mkdir()
    flags = (MARKED if marked else "Day", COORDINATE, NORMAL)
    step = COUNTER if marked else "Counter=(1,2)"
    text, count = (next_text, compact) if is_next else (field, number)
    content = next_node if is_next else node
    summary = (number(0) + field("Resume marker") + field("Regression") + field("Verifier")
               + field("") + number(0) + number(70001 if is_next else 40001))
    if is_next:
        summary += bytes(20) + compact(1) + text(step) + bytes([2, 10, 1])
    else:
        summary += number(1) + text(step) + number(1) + b"".join(text(str(i)) for i in range(10))
    summary += count(len(flags)) + b"".join(text(flag) + b"\0" + text("On") + text("Off") for flag in flags)
    summary += bytes(2 if is_next else 12)
    path = root / "Summary.wsm"
    path.write_bytes(summary)
    # Show the marker background, then set other flags without Redisplay.
    children = ([next_message("Paused") if is_next else message("", "Paused")] if pause else [])
    end = content(16, "", children, text(NORMAL) + b"\1")
    coord = content(16, "", [end], text(COORDINATE) + b"\1")
    redraw = content(64, "", [coord])
    flag = content(16, "", [redraw], text(flags[0]) + b"\1")
    change = content(18, "", [flag], text(step) + (compact(6) if is_next else number(3)))
    if is_next:
        area = (b"\xff\x07" + next_text("Area") + compact(1) + b"\1"
                + number(0x07000001) + content(0, "Start", [change]) + b"\1\1\0\0\0\0")
    else:
        area = (bytes(5) + field("Area") + number(40001) + number(1) * 2
                + content(0, "Start", [change]) + number(1) * 2 + bytes(9))
    cells = (("Base", 0, 632, False, ""), ("Marked", 30, 60, True, flags[0]),
             ("Coordinate", 100, 60, True, COORDINATE), ("Normal", 200, 60, True, NORMAL))
    (root / "Area1.wid").write_bytes(area + binary_cells(cells, is_next=is_next))
    for name, *_ in cells:
        (root / (name + ".bmp")).write_bytes(bitmap((20, 40, 60)))
    return path, flags[0], step


def check(root, fmt, marked, pause=False):
    summary, flag, step = binary_fixture(root, fmt == "NEXT", marked, pause)
    inn_path = root / "test-inn.json"
    inn = inn_requests(inn_path)
    state = result(inn("inn_create", name="Tester", initial_shared_money=4000))
    result(inn("inn_add_member", revision=state["revision"], name="Tester"))
    start = dict(command="start", path=str(summary), inn_path=str(inn_path))
    resume = dict(command="resume", inn_path=str(inn_path))
    suspend = dict(command="suspend")

    def images(view):
        return [cell["image_path"] for cell in view["background_layers"]]

    def values():
        saved = json.loads(inn_path.read_text(encoding="utf8"))["next_checkpoint"]
        if fmt == "NEXT":
            saved = saved["variables"]
        return [saved["flags"][name]["value"] for name in (flag, COORDINATE, NORMAL)] + [saved["steps"][step]["value"]]

    opened, stopped = map(result, engine_requests(start, suspend))
    assert opened["phase"] == ("message" if pause else "area") and stopped["phase"] == "suspended", (opened, stopped)
    assert "Marked.bmp" in images(opened), opened
    assert values() == [True, True, True, 3], values()
    resumed, stopped = map(result, engine_requests(resume, suspend))
    assert stopped["phase"] == "suspended"
    assert values() == ([False, True, True, 1] if marked and not pause else [True, True, True, 3]), values()
    if marked and not pause:
        assert images(resumed) == ["Base.bmp", "Coordinate.bmp", "Normal.bmp"], resumed
    else:
        assert images(resumed) == images(opened), (opened, resumed)


def check_wsn(root):
    root.mkdir()
    (root / "Area").mkdir()
    summary = root / "Summary.xml"
    summary.write_text(f'<Summary dataVersion="4"><Property><Name>WSN marker</Name><Author>Verifier</Author><StartAreaId>1</StartAreaId></Property><Flags><Flag default="False"><Name>{MARKED}</Name><True>On</True><False>Off</False></Flag></Flags><Steps><Step default="1"><Name>{COUNTER}</Name>' + '<Value/>' * 10 + '</Step></Steps></Summary>', encoding="utf8")
    (root / "Area" / "Area1.xml").write_text(f'<Area><Property><Id>1</Id><Name>Area</Name></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine><Set type="Flag" flag="{MARKED}" value="True"/><Set type="Step" step="{COUNTER}" value="3"/></ContentsLine></Contents></Event></Events></Area>', encoding="utf8")
    inn_path = root / "test.json"
    inn = inn_requests(inn_path)
    state = result(inn("inn_create", name="Tester", initial_shared_money=4000))
    result(inn("inn_add_member", revision=state["revision"], name="Tester"))
    start = dict(command="start", path=str(summary), inn_path=str(inn_path))
    resume = dict(command="resume", inn_path=str(inn_path))
    suspend = dict(command="suspend")
    for command in (start, resume):
        opened, stopped = map(result, engine_requests(command, suspend))
        assert opened["phase"] == "area" and stopped["phase"] == "suspended", (opened, stopped)
        saved = json.loads(inn_path.read_text(encoding="utf8"))["next_checkpoint"]
        assert saved["flags"][MARKED]["value"] is True and saved["steps"][COUNTER]["value"] == 3, saved


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        for fmt in ("Classic", "NEXT"):
            for marked in (True, False):
                check(Path(directory) / f"{fmt}-{marked}", fmt, marked)
            check(Path(directory) / f"{fmt}-paused", fmt, True, pause=True)
        check_wsn(Path(directory) / "WSN")
    print("Classic/NEXT marker, coordinate-name, paused conversation and WSN resume: OK")
