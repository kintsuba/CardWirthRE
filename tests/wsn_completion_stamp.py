"""WSN completion stamp removal, empty/missing stamp, and persistence."""
from pathlib import Path
import json
import tempfile
from engine_test_client import engine_requests
from wsn_common_functions import fixture


def verify(root):
    path = root / "stamp.wsn"
    probe = root / "probe.wsn"
    inn = root / "inn.json"
    inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn", version=7,
        party=dict(money=0, backpack=[], members=[dict(name="Test", coupons={})]),
        completion_stamps=["remove", "keep"])), encoding="utf8")

    def stamp_branch(name, true_msg, false_msg):
        return (f'<Branch type="CompleteStamp" scenario="{name}"><Contents>'
                f'<Talk type="Message" name="○"><Text>{true_msg}</Text></Talk>'
                f'<Talk type="Message" name="×"><Text>{false_msg}</Text></Talk>'
                '</Contents></Branch>')

    contents = ('<ContentsLine><Get type="CompleteStamp" scenario="added"/>'
                '<Lose type="CompleteStamp" scenario="remove"/>'
                '<Lose type="CompleteStamp" scenario="missing"/>'
                '<Lose type="CompleteStamp"/>'
                + stamp_branch("remove", "wrong", "removed") + '</ContentsLine>')
    menu = ('<MenuCards><MenuCard><Property><Name>Exit</Name></Property><Events><Event>'
            '<Ignitions><Number>1</Number></Ignitions><Contents><End complete="False"/></Contents>'
            '</Event></Events></MenuCard></MenuCards>')
    fixture(path, contents, "", menus=menu)

    start = dict(command="start", path=str(path), inn_path=str(inn))
    opened, _, ended = engine_requests(start, dict(command="choose", id=0), dict(command="click", id=0))
    assert opened["result"]["message"] == "removed" and ended["result"]["inn_saved"], (opened, ended)
    saved = json.loads(inn.read_text(encoding="utf8"))
    assert set(saved["completion_stamps"]) == {"keep", "added"}, saved
    for name, expected in (("remove", "absent"), ("keep", "present"), ("added", "present"),
                           ("missing", "absent"), ("", "absent")):
        fixture(probe, stamp_branch(name, "present", "absent"), "", menus=menu)
        loaded, = engine_requests(dict(start, path=str(probe)))
        assert loaded["result"]["message"] == expected, (name, loaded)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        verify(Path(tmp))
    print("WSN completion stamp removal and persistence passed.")
