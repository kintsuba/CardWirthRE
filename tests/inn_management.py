"""Exercise the inn management protocol across process restarts."""

import json
from pathlib import Path
import tempfile

from coupon_roundtrip import CHOOSE, next_message, next_node, write_next_area, write_summary
from engine_test_client import engine_requests


def inn_requests(path):
    def request(command, **fields):
        reply, = engine_requests(dict(command=command, inn_path=str(path), **fields))
        return reply

    return request


def check_management(directory):
    path = directory / "宿.json"
    request = inn_requests(path)
    assert "error" in request("inn_get") and not path.exists()
    assert "error" in request("inn_create", name=" \t ") and not path.exists()
    empty = request("inn_create", name=" 風待ち亭 ")["result"]
    assert empty == dict(name="風待ち亭", money=0, members=[], has_checkpoint=False,
                         revision=empty["revision"])
    original = path.read_bytes()
    assert "error" in request("inn_create", name="別の宿")
    assert path.read_bytes() == original

    state = empty
    names = ["ニナ", "ユイ", "レン", "スズ", "ヒナ", "カイ"]
    for count, name in enumerate(names, 1):
        added = request("inn_add_member", name=name, revision=state["revision"])["result"]
        assert [member["name"] for member in added["members"]] == names[:count]
        assert added["revision"] != state["revision"]
        assert request("inn_get")["result"] == added
        state = added

    original = path.read_bytes()
    assert "error" in request("inn_add_member", name="七人目", revision=state["revision"])
    for invalid in ([0], [0, 1, 2, 3, 4, 4], [0, 1, 2, 3, 4, 6], [0, 1, 2, 3, 4, -1]):
        assert "error" in request("inn_reorder", order=invalid, revision=state["revision"])
    assert path.read_bytes() == original

    order = list(reversed(range(6)))
    reordered = request("inn_reorder", order=order, revision=state["revision"])["result"]
    assert reordered["members"] == [dict(name=name, level=1) for name in reversed(names)]
    assert request("inn_get")["result"] == reordered
    assert "changed by another session" in request("inn_reorder", order=order,
                                                   revision=state["revision"])["error"]
    assert request("inn_get")["result"] == reordered

    folder = directory / "編成確認"
    write_summary(folder, 70000, "宿の隊列から冒険を開始します。")
    write_next_area(folder, next_node(0))
    started, suspended = engine_requests(
        dict(command="start", path=str(folder / "Summary.wsm"), inn_path=str(path)),
        dict(command="suspend"),
    )
    assert [member["name"] for member in started["result"]["members"]] == names[::-1]
    assert suspended["result"]["phase"] == "suspended"
    checkpoint = request("inn_get")["result"]
    assert checkpoint["has_checkpoint"]
    original = path.read_bytes()
    for command, fields in (("inn_add_member", dict(name="追加")),
                            ("inn_reorder", dict(order=order))):
        assert "saved NEXT adventure" in request(command, revision=checkpoint["revision"],
                                                  **fields)["error"]
    assert path.read_bytes() == original


def check_existing_inn(directory):
    path = directory / "旧い宿.json"
    request = inn_requests(path)
    member = dict(name=None, coupons={"街道の案内人": 3}, level=2, skills=[])
    path.write_text(json.dumps({
        "format": "reiwa-cardwirth-inn", "version": 1,
        "party": {"money": 500, "backpack": [], "members": [member]},
        "gossips": ["港の噂"], "completion_stamps": ["港の冒険"],
    }), encoding="utf-8")
    legacy = request("inn_get")["result"]
    assert legacy["name"] is None
    assert legacy["members"] == [{"name": None, "level": 2}]
    assert legacy["money"] == 500

    folder = directory / "同時に操作する冒険"
    write_summary(folder, 70000, "別の処理による宿の更新を確認します。")
    write_next_area(folder, next_message("冒険から帰宿します。", next_node(3, payload=b"\0")))
    opened, changed, returned = engine_requests(
        dict(command="start", path=str(folder / "Summary.wsm"), inn_path=str(path)),
        dict(command="inn_add_member", inn_path=str(path), name="ネネ", revision=legacy["revision"]),
        CHOOSE,
    )
    assert opened["result"]["message"] == "冒険から帰宿します。"
    assert changed["result"]["members"][-1]["name"] == "ネネ"
    assert "changed by another session" in returned["error"]
    saved = json.loads(path.read_bytes())
    assert saved["party"]["members"][0]["coupons"] == member["coupons"]
    assert saved["gossips"] == ["港の噂"] and saved["completion_stamps"] == ["港の冒険"]


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        check_management(Path(folder))
        check_existing_inn(Path(folder))
    print("Inn creation, registration, reordering, restart, and concurrent writes passed")
