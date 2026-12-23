"""Drive true scripted wait boundaries through the engine JSONL protocol."""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile

from coupon_roundtrip import (CHOOSE, compact, next_message, next_node, next_text,
                              write_classic_area, write_next_area, write_summary)
from dialogue import field, message, node, number
from engine_test_client import ENGINE, encode_request


class Client:
    def __enter__(self):
        self.proc = subprocess.Popen([ENGINE], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                     encoding="utf-8")
        return self

    def __exit__(self, *exc):
        self.proc.stdin.close()
        try:
            self.proc.wait(timeout=8)
        finally:
            if self.proc.poll() is None:
                self.proc.kill()

    def send(self, command, **args):
        self.proc.stdin.write(encode_request(dict(command=command, **args)))
        self.proc.stdin.flush()
        line = self.proc.stdout.readline()
        assert line, "engine disconnected"
        return json.loads(line)

    def result(self, command, **args):
        reply = self.send(command, **args)
        assert "error" not in reply, reply
        return reply["result"]


def make_fixture(folder, format):
    if format == "WSN":
        (folder / "Area").mkdir(parents=True)
        path = folder / "Summary.xml"
        path.write_text('<Summary dataVersion="4"><Property><Name>Wait protocol</Name><Author>Verifier</Author><StartAreaId>1</StartAreaId></Property></Summary>', encoding="utf8")
        def color(r, b):
            return f'''<Change type="BgImage"><BgImages><ColorCell><BlendMode>Normal</BlendMode>
            <Color r="{r}" g="0" b="{b}" a="255"/><Location left="0" top="0"/>
            <Size width="632" height="420"/></ColorCell></BgImages></Change>'''
        (folder / "Area/Area1.xml").write_text(f"""<Area><Property><Id>1</Id><Name>Start</Name></Property><Events><Event>
        <Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>
        <Talk type="Message"><Text>Opening</Text></Talk>
        <Get type="Money" value="7"/>{color(255, 0)}<Wait value="2"/>
        <Get type="Money" value="11"/>{color(0, 255)}<Wait value="0"/><Wait value="3"/>
        <Get type="Money" value="13"/><Talk type="Message"><Text>Finished waiting</Text></Talk>
        <End complete="True"/></ContentsLine></Contents></Event></Events></Area>""", encoding="utf8")
        return path

    next_format = format == "NEXT"
    factory = next_node if next_format else node
    def action(op, child=None, payload=b""):
        return factory(op, "", [] if child is None else [child], payload)
    def line(text, child):
        return next_message(text, child) if next_format else message("", text, [child])
    def wait(raw, child):
        code = (raw * 2 if raw >= 0 else -2 * raw - 1)
        return action(10, child, compact(code) if next_format else number(raw))
    def money(n, child):
        return action(31, child, compact(n) if next_format else number(n))
    # Completion is controlled by the author-authored prompt after the second wait.
    ending = action(3, payload=b"\x01")
    last = line("Finished waiting", ending)
    chain = line("Opening", money(7, wait(2, money(11, wait(0, wait(
        -275 if next_format else 3, money(13, last)))))))
    write_summary(folder, 70000 if next_format else 40000, "Wait protocol")
    (write_next_area if next_format else write_classic_area)(folder, chain)
    return folder / "Summary.wsm"


def test_format(folder, format):
    path = make_fixture(folder, format)
    inn = folder / "Inn.json"
    inn.write_text(json.dumps({"format":"reiwa-cardwirth-inn","version":7,"name":"Wait Inn",
        "party":{"members":[{"name":"Verifier","coupons":{},"level":3}],"money":40,"backpack":[]},
        "adventurers":[],"gossips":[],"completion_stamps":[],"last_adventurer_id":0}), encoding="utf8")
    original = inn.read_bytes()
    request = dict(path=str(path), inn_path=str(inn))
    second_duration = 275 if format == "NEXT" else 300

    with Client() as client:
        assert client.result("start", **request, yield_waits=True, visual_playback=True)["message"] == "Opening"
        first = client.result(**CHOOSE)
        assert first["phase"] == "wait" and first["wait_ms"] == 200 and first["money"] == 47, first
        assert first["can_save"] is False and first["finished"] is False and "choices" not in first and first["scene_cards"] == []
        assert all(event["kind"] != "wait" for event in first.get("visual_events", []))
        if format == "WSN":
            assert first["background_layers"][-1]["rgba"] == [255, 0, 0, 255]
        first_id = first["wait_id"]
        assert "error" in client.send("ack_wait", wait_id=first_id + 100)
        assert "error" in client.send("suspend")
        assert "error" in client.send("save_adventure")
        assert "error" in client.send("click", id=0)
        assert "error" in client.send(**CHOOSE)
        assert inn.read_bytes() == original, "wait mutated the saved inn"
        second = client.result("ack_wait", wait_id=first_id)
        assert second["phase"] == "wait" and second["wait_ms"] == second_duration and second["money"] == 58, second
        assert first_id != second["wait_id"]
        if format == "WSN":
            assert second["background_layers"][-1]["rgba"] == [0, 0, 255, 255]
        assert "error" in client.send("ack_wait", wait_id=first_id)
        done = client.result("ack_wait", wait_id=second["wait_id"])
        assert done["phase"] == "message" and done["message"] == "Finished waiting" and done["money"] == 71, done
        assert "error" in client.send("ack_wait", wait_id=second["wait_id"])
        assert inn.read_bytes() == original
        assert client.result(**CHOOSE)["finished"] is True
    assert inn.read_bytes() != original

    inn.write_bytes(original)
    with Client() as client:
        client.result("start", **request, yield_waits=True)
        assert client.result(**CHOOSE)["phase"] == "wait"
    # Closing a connection at a wait aborts without implicitly acknowledging or saving it.
    assert inn.read_bytes() == original
    with Client() as client:
        client.result("start", **request)
        old = client.result(**CHOOSE)
        assert old["phase"] == "message" and old["waits_ms"] == [200, 0, second_duration], old
        assert old["money"] == 71 and "wait_id" not in old

    with Client() as client:
        client.result("start", **request, yield_waits=True)
        client.result("suspend")
    with Client() as client:
        assert client.result("resume", inn_path=str(inn), yield_waits=True)["message"] == "Opening"
        assert client.result(**CHOOSE)["phase"] == "wait"
    with Client() as client:
        client.result("resume", inn_path=str(inn))
        assert client.result(**CHOOSE)["waits_ms"] == [200, 0, second_duration]


def check_scene_budget(folder, format, waits):
    is_next = format == "NEXT"
    write_summary(folder, 70000 if is_next else 40000, "Scene transition budget")
    write_area = write_next_area if is_next else write_classic_area
    factory = next_node if is_next else node
    def switch(area):
        change = factory(5, "", [], compact(area) if is_next else number(area))
        if not waits:
            return change
        return factory(10, "", [change], compact(2) if is_next else number(1))
    write_area(folder, switch(2), area_id=1)
    write_area(folder, switch(1), area_id=2)
    start = dict(path=str(folder / "Summary.wsm"), member_levels=[2], party_size=1, yield_waits=True)
    with Client() as client:
        reply = client.send("start", **start)
        if waits:
            for _ in range(257):
                view = reply["result"]
                assert view["phase"] == "wait"
                reply = client.send("ack_wait", wait_id=view["wait_id"])
        assert "area changes" in reply.get("error", "") or "scene changes" in reply.get("error", ""), reply


def check_classic_wait_in_package(folder):
    from dialogue import field
    write_summary(folder, 40000, "Preserve the caller across a wait.")
    after = message("", "Caller resumed")
    call = node(54, "Call", [after], number(5))
    write_classic_area(folder, message("", "Opening", [call]))
    delay = node(10, "", [], number(2))
    package = (number(0) + field("Package") + number(5) + number(1)
               + number(1) + node(0, "", [delay]))
    (folder / "Package5.wid").write_bytes(package)
    with Client() as client:
        client.result("start", path=str(folder / "Summary.wsm"), yield_waits=True)
        wait = client.result(**CHOOSE)
        assert wait["phase"] == "wait"
        assert client.result("ack_wait", wait_id=wait["wait_id"])["message"] == "Caller resumed"


def check_battle_wait(folder, format):
    from dialogue import classic_cast
    from next_combat_cards import battle, cast, classic_event, enemy, event
    is_next = format == "NEXT"
    write_summary(folder, 70000 if is_next else 40000, "Wait during opening battle event.")
    if is_next:
        write_next_area(folder, next_message("Opening", next_node(2, payload=compact(1))))
        opening = next_node(10, children=[next_message("Battle continued")], payload=compact(4))
        (folder / "Battle1.wid").write_bytes(battle("Practice", 1, [event(opening, ignition=5)], [enemy(1, 315)]))
        (folder / "Mate1.wid").write_bytes(cast("Sleepy foe", 1, True))
    else:
        write_classic_area(folder, message("", "Opening", [node(2, "", [], number(1))]))
        opening = node(10, "", [message("", "Battle continued")], number(2))
        (folder / "Battle1.wid").write_bytes(
            b"\1" + bytes(4) + field("Practice") + number(40001) + number(1)
            + classic_event(5, opening) + b"\1" + number(1)
            + number(1) + number(0) + field("") + number(100) + number(250)
            + number(100) + b"\0" + field("DefBattle.mid")
        )
        (folder / "Mate1.wid").write_bytes(classic_cast("Sleepy foe", 1, sleeping=True))
    with Client() as client:
        client.result("start", path=str(folder / "Summary.wsm"), yield_waits=True,
                      party_size=1, member_levels=[2])
        wait = client.result(**CHOOSE)
        assert wait["phase"] == "wait" and wait["wait_ms"] == 200, wait
        assert len(wait["battle"]["enemies"]) == 1
        assert "error" in client.send("start_battle_round")
        assert "error" in client.send("suspend")
        resumed = client.result("ack_wait", wait_id=wait["wait_id"])
        assert resumed["message"] == "Battle continued"
        assert resumed["battle"]["id"] == wait["battle"]["id"]


def check_next_action_budget(folder):
    """A long cutscene may yield repeatedly, but each segment and the event remain bounded."""
    step = next_text("Frames")
    slices = 160  # 160 * 1024 no-ops exceeds the 131,072-action synchronous budget.

    def build(name, delay, repeat_forever=False, first_wait=False):
        case = folder / name
        write_summary(case, 70000, "Bounded NEXT wait budget",
                      next_steps=(step + b"\x02" + compact(slices + 1) + b"\x00",))
        again = next_node(1, payload=next_text("Start"))
        loop = next_node(41, children=[again], payload=step)
        loop = next_node(10, children=[loop], payload=compact(delay))
        for _ in range(1024):
            loop = next_node(0, children=[loop])
        # Observable state changes detect both repeating and skipping an iteration.
        loop = next_node(31, "Default", [loop], compact(1))
        branches = [loop]
        if first_wait:
            step_once = next_node(41, children=[again], payload=step)
            branches.append(next_node(10, "0", [step_once], compact(1)))
        if not repeat_forever:
            branches.append(next_message("Credits complete", name=str(slices)))
        write_next_area(case, next_node(17, children=branches, payload=step))
        return str(case / "Summary.wsm")

    finite = build("finite", delay=1)  # Signed NEXT wait value -1: one millisecond.
    inn = folder / "Inn.json"
    inn.write_text(json.dumps({"format": "reiwa-cardwirth-inn", "version": 7,
        "name": "Wait Inn", "party": {"members": [{"name": "Verifier",
            "coupons": {}, "level": 3}], "money": 40, "backpack": []},
        "adventurers": [], "gossips": [], "completion_stamps": [],
        "last_adventurer_id": 0}), encoding="utf8")
    with Client() as client:
        view = client.result("start", path=finite, yield_waits=True, inn_path=str(inn))
        initial_money = 40
        for number in range(1, slices + 1):
            assert view["phase"] == "wait" and view["wait_ms"] == 1, view
            assert view["money"] == initial_money + number, view
            view = client.result("ack_wait", wait_id=view["wait_id"])
        assert view["message"] == "Credits complete" and view["money"] == initial_money + slices, view

    def assert_action_limit(reply):
        assert "NEXT event exceeds supported action count" in reply.get("error", ""), reply

    with Client() as client:
        assert_action_limit(client.send("start", path=finite, party_size=1))

    # A previous positive wait cannot waive the limit on a later silent segment.
    silent_segment = build("wait-then-silent", delay=0, first_wait=True)
    with Client() as client:
        view = client.result("start", path=silent_segment, yield_waits=True, party_size=1)
        assert view["phase"] == "wait", view
        assert_action_limit(client.send("ack_wait", wait_id=view["wait_id"]))

    zero_wait = build("zero-wait", delay=0, repeat_forever=True)
    with Client() as client:
        assert_action_limit(client.send("start", path=zero_wait, yield_waits=True, party_size=1))

    endless = build("positive-wait", delay=1, repeat_forever=True)
    with Client() as client:
        reply = client.send("start", path=endless, yield_waits=True, party_size=1)
        for number in range(1, 1_100):
            if "error" in reply:
                # The expanded budget must permit the finite case and still stop
                # this repeating event even though every iteration really yields.
                assert number > slices, reply
                assert_action_limit(reply)
                break
            view = reply["result"]
            assert view["phase"] == "wait", view
            reply = client.send("ack_wait", wait_id=view["wait_id"])
        else:
            raise AssertionError("endless NEXT wait loop was not stopped")


def check_real(summary):
    with Client() as client:
        opened = client.result("start", path=str(summary), yield_waits=True)
        assert opened["phase"] == "message"
        view = client.result(**CHOOSE)
        first_ids, backgrounds = set(), set()
        for _ in range(40):
            assert view["phase"] == "wait" and view["wait_ms"] > 0, view
            assert view["wait_id"] not in first_ids
            first_ids.add(view["wait_id"])
            backgrounds.add(json.dumps(view.get("background_layers"), sort_keys=True))
            view = client.result("ack_wait", wait_id=view["wait_id"])
        assert len(backgrounds) > 1, "expected authored visual changes"
    print(f"Real scenario: 40 ordered wait boundaries across {len(backgrounds)} pre-wait scenes; aborted without completing.")


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--real-summary", type=Path)
    args = ap.parse_args()
    with tempfile.TemporaryDirectory() as folder:
        for fmt in ["Classic", "NEXT", "WSN"]:
            test_format(Path(folder) / fmt, fmt)
        check_classic_wait_in_package(Path(folder) / "Classic package")
        check_next_action_budget(Path(folder) / "NEXT actions")
        for fmt in ["Classic", "NEXT"]:
            check_battle_wait(Path(folder) / f"battle-{fmt}", fmt)
            for waits in [False, True]:
                check_scene_budget(Path(folder) / f"budget-{fmt}-{waits}", fmt, waits)

    if args.real_summary:
        check_real(args.real_summary)
    print("Scripted waits in Classic, NEXT and WSN: ordered state, no replay, abort, and legacy contract passed.")
