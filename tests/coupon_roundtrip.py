"""Run after cargo build. Use --fixtures DIRECTORY to write the two minimal scenarios."""

import argparse
import json
from pathlib import Path
import tempfile

from engine_test_client import engine_requests
from dialogue import field, message, node, number


REWARD = "朝の案内人"
TIMED = ("：進行中", "；進行中")
CHOOSE = {"command": "choose", "id": 0}


def without_details(rows):
    return [{k: v for k, v in row.items() if k not in ("details", "card_status")} for row in rows]

def compact(n):
    result = bytearray()
    while n >= 128:
        result.append((n & 127) | 128)
        n >>= 7
    result.append(n)
    return bytes(result)


def next_text(text):
    encoded = text.encode("cp932")
    return compact(len(encoded)) + encoded


def next_node(opcode, name="", children=(), payload=b""):
    return (bytes([opcode]) + field(name) + number(70000 + len(children))
            + b"".join(children) + payload)


def next_message(text, *children, name=""):
    return next_node(6, name, children, b"\0" + next_text(text))


def write_summary(folder, version, description, *, next_steps=()):
    folder.mkdir(parents=True)
    description = (description + "\r\n").encode("cp932")
    summary = (number(0) + field(folder.name)
               + number(len(description)) + description + field("令和版CardWirth") + number(0)
               + number(0) + number(version + 1))
    if version == 70000:
        summary += bytes(20) + compact(len(next_steps)) + b"".join(next_steps)
        summary += bytes(3)  # Flag count, minimum level, maximum level.
    else:
        summary += bytes(20)
    (folder / "Summary.wsm").write_bytes(summary)


def write_next_area(folder, opening, menu=(), *, area_id=1, auto_arrange=True):
    # CWXEditor always emits a background cell in classic and NEXT areas.
    background = (b"\1" + number(0) * 2 + number(70632) + number(420)
                  + bytes(4) + next_text("Black.bmp") + bytes(3))
    area = (b"\xff\x07" + next_text("入口" if area_id == 1 else "移動先")
            + compact(area_id) + b"\1"
            + number(0x07000001) + next_node(0, "Start", [opening])
            + b"\1\1\0\0" + bytes([not auto_arrange])
            + compact(len(menu)) + b"".join(menu) + background)
    (folder / f"Area{area_id}.wid").write_bytes(area)


def write_classic_area(folder, opening, menu=(), *, area_id=1):
    background = (number(1) + number(0) * 2 + number(40632) + number(420)
                  + field("Black.bmp") + bytes(1) + field("") + bytes(1))
    area = (bytes(5) + field("入口" if area_id == 1 else "移動先") + number(40000 + area_id)
            + number(1) + number(1) + node(0, "Start", [opening])
            + number(1) + number(1) + number(0)
            + bytes(1) + number(len(menu)) + b"".join(menu) + background)
    (folder / f"Area{area_id}.wid").write_bytes(area)


def create_fixtures(directory):
    next_path = directory / "NEXT称号付与"
    classic_path = directory / "クラシック称号分岐"
    for folder in (next_path, classic_path):
        if folder.exists():
            raise FileExistsError(folder)
    for folder, version in ((next_path, 70000), (classic_path, 40000)):
        write_summary(folder, version, "称号の持ち帰りを確認する検証用シナリオです。")

    returned = next_node(3, "宿へ戻る", payload=b"\0")
    award = next_message("称号を受け取りました。", returned)
    for name, points in reversed([(REWARD, 3), *((name, 0) for name in TIMED)]):
        award = next_node(32, "○" if name == REWARD else "", [award],
                          next_text(name) + compact(points * 2) + b"\0\0")
    select_second = next_node(25, "受け取る", [award], next_text("＿２") + b"\0\1\0")
    opening = next_message("称号を受け取りますか？", select_second)
    write_next_area(next_path, opening)

    coupon = field(REWARD) + number(0)
    all_members = node(25, "", [
        message("○", "全員が称号を持っています。"),
        message("×", "称号を持たない仲間もいます。"),
    ], coupon + b"\2")
    branch = node(25, "", [
        message("○", "朝の案内人がいます。", [all_members]),
        message("×", "朝の案内人がいません。"),
    ], coupon + b"\1")
    write_classic_area(classic_path, branch)
    return next_path / "Summary.wsm", classic_path / "Summary.wsm"


def check_roundtrip(directory):
    next_summary, classic_summary = create_fixtures(directory)
    save = directory / "inn.json"
    old_inn = {"format": "reiwa-cardwirth-inn", "version": 1,
               "party": {"money": 1200, "backpack": []}}
    save.write_text(json.dumps(old_inn), encoding="utf-8")
    old_bytes = save.read_bytes()
    initial_members = {"party_size": 2, "member_names": ["テスト", "テスト"],
                       "member_coupons": [[], []]}
    next_start = {"command": "start", "path": str(next_summary), "inn_path": str(save)}
    classic_start = dict(next_start, path=str(classic_summary))

    # A grant before leaving is visible in the scenario but is not written.
    opened, pending = (reply["result"] for reply in
                       engine_requests(dict(next_start, **initial_members), CHOOSE))
    assert opened["background"]["image_path"] == "Black.bmp"
    assert pending["members"][1]["coupons"] == {REWARD: 3, **dict.fromkeys(TIMED, 0)}
    assert save.read_bytes() == old_bytes

    seeded = engine_requests(dict(next_start, **initial_members), CHOOSE, CHOOSE)
    assert seeded[-1]["result"]["inn_saved"]
    assert without_details(seeded[-1]["result"]["members"]) == [
        {"name": "テスト", "coupons": {}}, {"name": "テスト", "coupons": {REWARD: 3, "＠レベル原点":2, "＠ＥＰ":10, "＠レベル上限":10}},
    ]
    before_classic = save.read_bytes()

    # Reload without member arguments, and also with the original empty title
    # lists. Neither launch loses the earned title or moves it to the first slot.
    resumed, = engine_requests(next_start)
    stale_args, = engine_requests(dict(next_start, **initial_members))
    for reply in (resumed, stale_args):
        assert without_details(reply["result"]["members"]) == without_details(seeded[-1]["result"]["members"])
    assert "match the saved inn party" in engine_requests(dict(next_start, party_size=1))[0]["error"]

    opened, all_members = engine_requests(classic_start, CHOOSE)
    assert opened["result"]["message"] == "朝の案内人がいます。"
    assert all_members["result"]["message"] == "称号を持たない仲間もいます。"
    assert opened["result"]["money"] == 1200 and opened["result"]["backpack"] == []
    assert save.read_bytes() == before_classic

    no_reward = json.loads(before_classic)
    no_reward["party"]["members"][1]["coupons"] = {}
    unawarded = directory / "unawarded.json"
    unawarded.write_text(json.dumps(no_reward), encoding="utf-8")
    absent, = engine_requests(dict(classic_start, inn_path=str(unawarded)))
    assert absent["result"]["message"] == "朝の案内人がいません。"


def check_party_grant(directory):
    folder = directory / "NEXTパーティ称号付与"
    write_summary(folder, 70000, "パーティ全体への称号付与を確認します。")

    returned = next_node(3, "宿へ戻る", payload=b"\0")
    branch = next_node(25, "", [
        next_message("全員が時限称号を持っています。", returned, name="○"),
        next_message("時限称号がありません。", name="×"),
    ], next_text(TIMED[0]) + b"\0\2\0")
    mark = next_node(32, "", [branch], next_text("案内役") + b"\1\0\0")
    timed = next_node(32, "○", [mark], next_text(TIMED[0]) + b"\0\2\0")
    select = next_node(25, "", [timed], next_text("＿２") + b"\0\1\0")
    award = next_node(32, "", [select], next_text(REWARD) + b"\6\2\0")
    write_next_area(folder, award)

    save = directory / "party-inn.json"
    start = {"command": "start", "path": str(folder / "Summary.wsm"),
             "inn_path": str(save)}
    opened, returned = (reply["result"] for reply in engine_requests(
        dict(start, party_size=2, member_names=["一人目", "二人目"]), CHOOSE))
    assert opened["message"] == "全員が時限称号を持っています。"
    assert without_details(opened["members"]) == [
        {"name": "一人目", "coupons": {REWARD: 3, TIMED[0]: 0}},
        {"name": "二人目", "coupons": {REWARD: 3, TIMED[0]: 0, "案内役": -1}},
    ]
    assert returned["inn_saved"]
    assert without_details(returned["members"]) == [
        {"name": "一人目", "coupons": {REWARD: 3, "＠レベル原点":2, "＠ＥＰ":10, "＠レベル上限":10}},
        {"name": "二人目", "coupons": {REWARD: 3, "案内役": -1, "＠レベル原点":2, "＠ＥＰ":10, "＠レベル上限":10}},
    ]
    classic = directory / "クラシック称号分岐" / "Summary.wsm"
    _, checked = engine_requests(dict(start, path=str(classic)), CHOOSE)
    assert checked["result"]["message"] == "全員が称号を持っています。"


def check_removal(directory):
    folder = directory / "NEXT称号剥奪"
    write_summary(folder, 70000, "選択中の冒険者とパーティ全員から称号を取り除きます。")

    returned = next_node(3, "宿へ戻る", payload=b"\0")
    branch = next_node(25, "", [
        next_message("二人目から時限称号が消えました。", returned, name="○"),
        next_message("選択中の冒険者に時限称号が残っています。", name="×"),
    ], next_text(TIMED[0]) + b"\0\0\1")
    absent = next_node(39, "", [branch], next_text("未取得") + b"\0\2\0")
    party = next_node(39, "", [absent], next_text(REWARD) + b"\0\2\0")
    selected = next_node(39, "○", [party], next_text(TIMED[0]) + b"\6\0\0")
    select = next_node(25, "", [selected], next_text("＿２") + b"\0\1\0")
    write_next_area(folder, select)

    save = directory / "removal-inn.json"
    start = {"command": "start", "path": str(folder / "Summary.wsm"), "inn_path": str(save)}
    opened, returned = (reply["result"] for reply in engine_requests(
        dict(start, party_size=2, member_coupons=[
            [REWARD, TIMED[0], "残す称号"], [REWARD, TIMED[0]],
        ]), CHOOSE))
    assert opened["message"] == "二人目から時限称号が消えました。"
    first, second = opened["members"]
    assert set(first["coupons"]) == {TIMED[0], "残す称号"}
    assert second["coupons"] == {}
    assert returned["inn_saved"]
    classic = directory / "クラシック称号分岐" / "Summary.wsm"
    checked, = engine_requests(dict(start, path=str(classic)))
    assert checked["result"]["message"] == "朝の案内人がいません。"
    assert set(checked["result"]["members"][0]["coupons"]) == {"残す称号"}


def write_classic_stamp_fixture(folder):
    write_summary(folder, 40000, "宿名と終了済み印を確認します。")
    record = field(folder.name + "・調査記録")
    finish = node(3, "済印を付けて終了", [], b"\1")
    leave = node(3, "済印なしで終了", [], b"\0")
    award = node(31, "済印を付けて終了", [finish], number(800))
    removed = node(57, "", [
        message("○", "調査記録の印が残っています。", [leave]),
        message("×", "調査記録の印が消えました。", [award, leave]),
    ], record)
    remove = node(59, "印を消す", [removed], record)
    added = node(57, "", [
        message("○", "調査記録の印が付きました。", [remove]),
        message("×", "調査記録の印が付きませんでした。", [leave]),
    ], record)
    add = node(58, "印を付ける", [added], record)
    opening = node(57, "", [
        message("○", "#Yの記録には、このシナリオの済印があります。", [add]),
        message("×", "#Yの記録には、このシナリオの済印がありません。", [add]),
    ], field(folder.name))
    write_classic_area(folder, opening)
    return folder / "Summary.wsm"


def check_stamp_roundtrip(directory):
    classic = write_classic_stamp_fixture(directory / "クラシック宿名と済印")
    next_folder = directory / "NEXT済印引き継ぎ"
    write_summary(next_folder, 70000, "クラシックの終了済み印と宿名を確認します。")
    title = next_text(classic.parent.name)
    remove = next_node(59, "印を消して帰宿", [next_node(3, payload=b"\0")], title)
    write_next_area(next_folder, next_node(57, children=[
        next_message("#yに済印があります。", remove, name="○"),
        next_message("#Yに済印がありません。", name="×"),
    ], payload=title))
    start = {"command": "start", "path": str(classic),
             "inn_path": str(directory / "stamp-inn.json")}
    next_start = dict(start, path=str(next_folder / "Summary.wsm"), party_size=2)
    leave = {"command": "choose", "id": 1}

    def display(reply):
        return "".join(span["text"] for span in reply["result"]["spans"])

    opened, = engine_requests(start)
    assert display(opened) == "宿の記録には、このシナリオの済印がありません。"
    *_, returned = engine_requests(dict(start, inn_name="旅人の宿"), CHOOSE, CHOOSE, leave)
    assert returned["result"]["inn_saved"]
    missing, = engine_requests(next_start)
    assert display(missing) == "旅人の宿に済印がありません。"
    assert missing["result"]["money"] == 0
    opened, added, removed, returned = engine_requests(start, CHOOSE, CHOOSE, CHOOSE)
    assert display(opened) == "旅人の宿の記録には、このシナリオの済印がありません。"
    assert display(added) == "調査記録の印が付きました。"
    assert display(removed) == "調査記録の印が消えました。"
    assert returned["result"]["inn_saved"]
    assert json.loads(Path(start["inn_path"]).read_text(encoding="utf-8"))["completion_stamps"] == [classic.parent.name]

    reopened, = engine_requests(start)
    assert display(reopened) == "旅人の宿の記録には、このシナリオの済印があります。"
    read_by_next, deleted = engine_requests(next_start, CHOOSE)
    assert display(read_by_next) == "旅人の宿に済印があります。"
    assert read_by_next["result"]["money"] == 800
    assert deleted["result"]["inn_saved"]
    reopened, = engine_requests(start)
    assert display(reopened) == "旅人の宿の記録には、このシナリオの済印がありません。"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fixtures", type=Path)
    args = parser.parse_args()
    if args.fixtures:
        for summary in create_fixtures(args.fixtures):
            print(summary)
    else:
        with tempfile.TemporaryDirectory() as folder:
            check_roundtrip(Path(folder))
            check_party_grant(Path(folder))
            check_removal(Path(folder))
            check_stamp_roundtrip(Path(folder))
        print("Coupons, completion stamps and inn names round-trip across Classic and NEXT")
