"""Exercise Classic / WSN checkpoint continuation in fresh engine processes."""
from pathlib import Path
from tempfile import TemporaryDirectory

from coupon_roundtrip import write_classic_area, write_summary
from dialogue import field, message, node, number
from engine_test_client import engine_requests
from inn_management import inn_requests


def classic(root):
    write_summary(root, 40000, "Classic suspend checkpoint")
    # Package call preserves caller continuation while waiting for a package choice.
    tail = message("", "Caller resumed", [node(3, "Finish", [], b"\0")])
    call = node(54, "Enter package", [tail], number(5))
    write_classic_area(root, message("", "Opening", [call]))
    package = (number(0) + field("Package") + number(5) + number(1)
               + number(1) + node(0, "", [message("", "Package paused", [node(0, "Next", [], b"")])]))
    (root / "Package5.wid").write_bytes(package)
    return root / "Summary.wsm", root / "Package5.wid"


def wsn(root):
    (root / "Area").mkdir(parents=True)
    (root / "Package").mkdir()
    summary = root / "Summary.xml"
    summary.write_text("""<Summary dataVersion="4"><Property><Name>WSN Suspend</Name>
        <Author>Verifier</Author><StartAreaId>1</StartAreaId></Property></Summary>""",
        encoding="utf8")
    package = root / "Package" / "Package5.xml"
    package.write_text("""<Package><Property><Id>5</Id><Name>Package</Name></Property>
        <Events><Event><Contents><ContentsLine>
        <Talk type="Message"><Text>Package paused</Text></Talk>
        </ContentsLine></Contents></Event></Events></Package>""", encoding="utf8")
    (root / "Area" / "Area1.xml").write_text("""<Area><Property><Id>1</Id><Name>Starting area</Name></Property>
        <Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>
        <Talk type="Message"><Text>Opening</Text></Talk>
        <Get type="Money" value="19"/>
        <Call type="Package" call="5"/>
        <Talk type="Message"><Text>Caller resumed</Text></Talk>
        <End complete="True"/>
        </ContentsLine></Contents></Event></Events></Area>""", encoding="utf8")
    return summary, package


def result(sent):
    assert "result" in sent, sent
    return sent["result"]


def cmd(code, **fields):
    return dict(command=code, **fields)


def choose(response, label=None):
    choices = response["choices"]
    if label is not None:
        choices = [c for c in choices if c["label"] == label]
    assert len(choices) == 1, choices
    return cmd("choose", id=choices[0]["id"])


def send(*commands):
    return list(map(result, engine_requests(*commands)))


def main(root, fixture, fmt, use_edit):
    path = root / f"{fmt}-inn.json"
    summary, package = fixture(root / fmt)
    inn = inn_requests(path)
    state = result(inn("inn_create", name="Verifier", initial_shared_money=4000))
    state = result(inn("inn_add_member", revision=state["revision"], name="Adventurer"))
    initial = path.read_bytes()
    eq = {"inn_path": str(path)}
    if use_edit:
        eq["edit_id"] = "9" * 32
        result(inn("inn_edit_begin", revision=state["revision"], edit_id=eq["edit_id"]))
    start = cmd("start", path=str(summary), **eq)
    resume = cmd("resume", **eq)
    suspend = cmd("suspend")
    opening = send(start)[0]
    assert opening["phase"] == "message" and opening["can_save"], opening
    opening, paused, stopped = send(start, choose(opening), suspend)
    assert paused["message"] == "Package paused" and paused["can_save"], paused
    assert stopped["phase"] == "suspended"
    if use_edit:
        assert path.read_bytes() == initial
        assert not result(inn("inn_get"))["has_checkpoint"]
        assert result(inn("inn_edit_status", edit_id=eq["edit_id"]))["has_checkpoint"]

    old = package.read_bytes()
    package.write_bytes(old + b" ")
    changed, = engine_requests(resume)
    assert "changed" in changed.get("error", ""), changed
    package.write_bytes(old)

    restored, caller = send(resume, choose(paused))
    assert restored["scenario_format"] == fmt and Path(restored["scenario_path"]).samefile(summary)
    assert restored["message"] == paused["message"] and restored["choices"] == paused["choices"]
    assert caller["message"] == "Caller resumed", caller
    opened, caller2, done = send(resume, choose(paused), choose(caller))
    assert caller2["message"] == caller["message"] and done["finished"] and done["inn_saved"]
    if use_edit:
        assert path.read_bytes() == initial
        work = result(inn("inn_edit_status", edit_id=eq["edit_id"]))
        assert not work["has_checkpoint"] and work["money"] == 4019, work


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        root = Path(directory)
        main(root, classic, "Classic", False)
        main(root, wsn, "WSN", True)
    print("Classic and WSN dialogue suspend/resume passed")
