"""Run after cargo build to check Classic and NEXT inn gossips."""

import json
from pathlib import Path
import tempfile

from engine_test_client import engine_requests
from coupon_roundtrip import CHOOSE, next_message, next_node, next_text
from coupon_roundtrip import write_classic_area, write_next_area, write_summary
from dialogue import field, message, node


GOSSIP = "街道の噂"
REPLACEMENT = "港の噂"


def check_gossips(directory):
    next_folder = directory / "next"
    classic_folder = directory / "classic"
    preview_folder = directory / "preview"
    for folder, version in ((next_folder, 70000), (classic_folder, 40000),
                            (preview_folder, 70000)):
        write_summary(folder, version, "ゴシップの引き継ぎを確認します。")

    n_end = next_node(3, payload=b"\0")
    c_end = node(3, "", [], b"\0")
    added = next_message("冒険中に取得を確認", n_end, name="○")
    missing = next_message("未取得", name="×")
    check_added = next_node(60, children=[added, missing], payload=next_text(GOSSIP))
    duplicate = next_node(61, children=[check_added], payload=next_text(GOSSIP))
    grant = next_node(61, "取得する", [duplicate], next_text(GOSSIP))
    check_replacement = next_node(60, "×", [
        next_message("別形式で交換済み", name="○"),
        next_message("ゴシップなし", grant, name="×"),
    ], next_text(REPLACEMENT))
    write_next_area(next_folder, next_node(60, children=[
        next_message("取得済み", name="○"), check_replacement,
    ], payload=next_text(GOSSIP)))

    check_removed = node(60, "", [
        message("○", "削除に失敗"),
        message("×", "冒険中に削除を確認", [c_end]),
    ], field(GOSSIP))
    replace = node(61, "", [check_removed], field(REPLACEMENT))
    remove = node(62, "", [replace], field(GOSSIP))
    write_classic_area(classic_folder, node(60, "", [
        message("○", "NEXTで取得済み", [remove]),
        message("×", "未取得"),
    ], field(GOSSIP)))
    write_next_area(preview_folder, next_node(62, children=[n_end],
                                             payload=next_text(REPLACEMENT)))

    save = directory / "inn.json"
    save.write_text(json.dumps({
        "format": "reiwa-cardwirth-inn", "version": 5,
        "party": {"money": 400, "backpack": []},
    }), encoding="utf-8")
    next_start = {"command": "start", "path": str(next_folder / "Summary.wsm"),
                  "inn_path": str(save), "party_size": 1}
    classic_start = dict(next_start, path=str(classic_folder / "Summary.wsm"))

    old = save.read_bytes()
    opened, added_before_return = engine_requests(next_start, CHOOSE)
    assert opened["result"]["message"] == "ゴシップなし", opened
    assert added_before_return["result"]["message"] == "冒険中に取得を確認", added_before_return
    assert save.read_bytes() == old
    *_, returned = engine_requests(next_start, CHOOSE, CHOOSE)
    assert returned["result"]["inn_saved"], returned
    saved = save.read_bytes()
    assert json.loads(saved)["gossips"] == [GOSSIP]

    opened, removed_before_return = engine_requests(classic_start, CHOOSE)
    assert opened["result"]["message"] == "NEXTで取得済み", opened
    assert removed_before_return["result"]["message"] == "冒険中に削除を確認", removed_before_return
    assert save.read_bytes() == saved
    *_, returned = engine_requests(classic_start, CHOOSE, CHOOSE)
    assert returned["result"]["inn_saved"], returned
    saved = save.read_bytes()
    assert json.loads(saved)["gossips"] == [REPLACEMENT]
    reopened, = engine_requests(next_start)
    assert reopened["result"]["message"] == "別形式で交換済み", reopened
    assert reopened["result"]["money"] == 400

    deletion = dict(next_start, path=str(preview_folder / "Summary.wsm"))
    preview, = engine_requests(dict(deletion, command="preview"))
    assert preview["error"] == "inn_path requires a play session", preview
    assert save.read_bytes() == saved
    returned, = engine_requests(deletion)
    assert returned["result"]["inn_saved"], returned
    reopened, = engine_requests(next_start)
    assert reopened["result"]["message"] == "ゴシップなし", reopened


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        check_gossips(Path(folder))
    print("Classic and NEXT gossip changes, return, restart and preview passed")
