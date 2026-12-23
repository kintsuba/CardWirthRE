"""Check classic dialogue and events with python tests/run.py dialogue."""

import json
from pathlib import Path
import os
import struct
import subprocess
import sys
import tempfile

from engine_test_client import ENGINE, ROOT


def number(n):
    return struct.pack("<i", n)


def field(s):
    data = s.encode("cp932") + b"\0"
    return number(len(data)) + data


def classic_cast(name, cast_id, *, level=1, hp=17, max_hp=17, sleeping=False, items=(), beasts=()):
    return (b"\2" + number(0) + field(name) + number(40000 + cast_id) + bytes(10)
            + number(level) + number(0) + field("") + number(hp) + number(max_hp) + bytes(20)
            + number(6) * 6 + bytes(20) + bytes([sleeping]) + number(40 if sleeping else 0)
            + bytes(48) + number(len(items)) + b"".join(items) + number(0)
            + number(len(beasts)) + b"".join(beasts) + number(0))


def node(opcode, name, children, payload=b""):
    return (bytes([opcode]) + field(name) + number(40000 + len(children))
            + b"".join(children) + payload)


def message(name, text, children=()):
    return node(6, name, children, field("") + field(text))


def classic_effect(scope, motions, child=None, *, check=2, success=5, sound="",
                   attribute=4, visual=0):
    payload = (number(0) + bytes([scope, attribute, check]) + number(success)
               + field(sound) + bytes([visual]) + number(len(motions)) + b"".join(motions))
    return node(11, "", [] if child is None else [child], payload)


def click_card(name, flag, text):
    root = node(0, "Start", [message("", text)])
    click = number(1) + root + number(1) + number(1) + field("")
    return (bytes(1) + number(0) + field(name) + number(0) + field("説明")
            + number(1) + click + field(flag) + number(100)
            + number(0) * 2 + field(""))


def check_message_portraits(directory):
    from coupon_roundtrip import CHOOSE, write_classic_area, write_summary
    from next_opening import engine_requests

    tail = message("", "終了")
    for portrait in reversed(["??Selected", "素材/??Unselected", "??Random", "??Selected"]):
        tail = node(6, "", [tail], field(portrait) + field("#I"))
    write_summary(directory, 40000, "メッセージの話者")
    write_classic_area(directory, tail)
    start = dict(command="start", path=str(directory / "Summary.wsm"), member_levels=[2, 2])
    first, other, random, again, end = engine_requests(start, *([CHOOSE] * 4))
    assert {first["speaker_slot"], other["speaker_slot"]} == {0, 1}
    assert random["speaker_slot"] in (0, 1)
    assert again["speaker_slot"] == first["speaker_slot"]
    assert all(r["portrait"] == "" for r in (first, other, random, again))
    assert "speaker_slot" not in end and end["message"] == "終了"
    start["member_levels"] = [2]
    first, random, again, end = engine_requests(start, *([CHOOSE] * 3))
    assert first["speaker_slot"] == random["speaker_slot"] == again["speaker_slot"] == 0
    assert end["message"] == "終了"


def check_character_dialogue(directory):
    from coupon_roundtrip import CHOOSE, write_classic_area, write_summary
    from next_opening import engine_requests

    def dialogue(speaker, lines, children=()):
        payload = speaker + number(len(lines))
        for coupons, text in lines:
            for value in (coupons, text):
                data = value.encode("cp932")
                payload += number(len(data)) + data
        return node(40, "", children, payload)

    rated_speaker = b"\3" + number(2) + field("") + number(-1) + field("＿２") + number(5)
    choices = [message("進む", "選択肢から進みました。"), message("戻る", "別の選択肢です。")]
    blank = dialogue(b"\0", [("", "")], choices)
    skip = dialogue(b"\0", [("存在しない称号", "表示されません")], [blank])
    rated = dialogue(rated_speaker, [
        ("＿２\r\n存在しない称号\r\n", "表示されません"),
        ("＿２\r\n", "二人目の台詞です。\r\n改行します。"),
        ("", "既定の台詞です。"),
    ], [skip])
    unselected = dialogue(b"\2", [("", "選択外です。")], [rated])
    selected = dialogue(b"\0", [("", "選択中です。")], [unselected])
    write_summary(directory, 40000, "クラシックの登場人物の台詞を確認します。")
    write_classic_area(directory, selected)
    start = dict(command="start", path=str(directory / "Summary.wsm"), member_levels=[2, 2])
    first, other, rated, blank, answer = engine_requests(start, *([CHOOSE] * 4))
    assert all("message_layout" not in reply for reply in (first, other, rated, blank, answer))
    assert first["message"] == "選択中です。" and other["message"] == "選択外です。"
    assert {first["speaker_slot"], other["speaker_slot"]} == {0, 1}
    assert rated["speaker_slot"] == 1 and rated["message"] == "二人目の台詞です。\n改行します。"
    assert blank["speaker_slot"] == first["speaker_slot"] and blank["message"] == ""
    assert [choice["label"] for choice in blank["choices"]] == ["進む", "戻る"]
    assert answer["message"] == "選択肢から進みました。" and "speaker_slot" not in answer


def check_classic_scene(directory):
    from coupon_roundtrip import CHOOSE, write_classic_area
    from next_opening import engine_replies

    flag = "扉"

    def image(path, *, x=0, width=632, height=420, mask=False, condition=""):
        return (number(x) + number(0) + number(40000 + width) + number(height)
                + field(path) + bytes([mask]) + field(condition) + b"\0")

    def change(*cells, child):
        return node(8, "", [child], number(len(cells)) + b"".join(cells))

    def branch(name, *children, flag_name=flag):
        return node(15, name, children, field(flag_name))

    directory.mkdir()
    summary = directory / "Summary.wsm"
    summary.write_bytes(number(0) + field("背景と表示") + field("") * 3
                        + number(0) + number(40001) + number(1)
                        + field("進行") + number(0)
                        + field("初期") + field("表示時") + field("変更後") + field("") * 7
                        + number(1)
                        + field(flag) + b"\0" + field("開く") + field("閉じる"))
    text_cell = (number(20) + number(10) + number(60100) + number(32)
                 + b"\2\0" + field("見出し $進行$ %扉%") + field("ＭＳ ゴシック") + number(18)
                 + bytes([255, 255, 255, 255, 0]) + bytes(10) + field(flag) + b"\0")
    color_cell = (number(16) + number(8) + number(60110) + number(40)
                  + bytes([3, 0, 1, 25, 40, 80, 255, 90, 120, 150, 255])
                  + field(flag) + b"\0")
    portrait = (number(120) + number(4) + number(60074) + number(94)
                + bytes([4, 1, 2]) + field(flag) + b"\0")
    missing_battle = change(image("Failed.bmp"), child=node(2, "", [], number(9)))
    fail = node(16, "失敗", [missing_battle], field(flag) + b"\1")
    redisplay = node(64, "", [])
    update = node(18, "", [redisplay], field("進行") + number(2))
    shown = message("", "カードを表示しました。", [node(64, "", [update])])
    show_party = node(49, "", [shown])
    set_first_step = node(18, "", [show_party], field("進行") + number(1))
    set_flag = node(16, "×", [set_first_step], field(flag) + b"\1")
    check = branch("進む", message("○", "フラグが漏れました。"), set_flag)
    welcome = message("×", "パーティーを隠しました。", [fail, check])
    entry = node(50, "", [change(image("Shade.bmp", x=-4, width=64, height=32, mask=True),
                                 color_cell, text_cell, portrait,
                                 child=branch("", message("○", "unexpected"), welcome))])
    replaced = change(image("New.bmp", condition=flag),
                      child=node(50, "", [message("", "背景を差し替えました。")]))
    toggle = node(43, "", [branch("", replaced, flag_name="未定義")], field(flag))
    click = number(1) + toggle + number(1) + number(1) + field("")
    door = (b"\0" + number(0) + field("扉を閉じる") + number(0) + field("")
            + number(1) + click + field(flag) + number(100) + number(0) * 2 + field(""))
    write_classic_area(directory, entry, [door, click_card("案内人", "", "案内人です。")])

    start = dict(command="start", path=str(summary), member_levels=[2, 2])
    opened, error, shown, area, closed, after = engine_replies(
        start, CHOOSE, dict(CHOOSE, id=1), CHOOSE, dict(command="click", id=0), CHOOSE,
    )
    assert "no readable classic v4 WID kind 1 with ID 9" in error["error"], error
    opened, shown, area, closed, after = [reply["result"] for reply in (opened, shown, area, closed, after)]
    assert opened["message"] == "パーティーを隠しました。" and not opened["party_visible"]
    assert len(opened["members"]) == 2
    assert all("card_status" not in member for member in opened["members"])
    base, shade = opened["background_layers"]
    assert base["image_path"] == "Black.bmp"
    assert shade["image_path"] == "Shade.bmp" and shade["x"] == -4 and shade["mask"]
    assert shown["message"] == "カードを表示しました。" and shown["party_visible"]
    assert shown["background_layers"] == [base, shade]
    assert all(member["card_status"]["hp_segments"] == 5 for member in shown["members"])
    assert [card["label"] for card in area["cards"]] == ["扉を閉じる", "案内人"]
    _, _, color, text, portrait_layer = area["background_layers"]
    assert color["rgba"] == [80, 40, 25, 255] and color["end_rgba"] == [150, 120, 90, 255]
    assert text["text"] == "見出し 表示時 開く" and text["font_size"] == 18
    assert portrait_layer == dict(kind="party_portrait", member_slot=1, x=120, y=4,
                                  width=74, height=94, mask=True, foreground=False)
    assert closed["message"] == "背景を差し替えました。" and not closed["party_visible"]
    assert closed["background"]["image_path"] == "New.bmp"
    assert all("card_status" not in member for member in closed["members"])
    assert after["background_layers"] == closed["background_layers"] and after["party_visible"]
    assert [card["label"] for card in after["cards"]] == ["案内人"]
    assert [(c["id"], c["layer"]) for c in area["cards"]] == [(0, 100), (1, 100)]
    assert [(c["id"], c["layer"]) for c in after["cards"]] == [(1, 100)]
    mode = directory / "mode.ini"
    mode.write_text("[Compatibility]\nengine=1.20\n", encoding="ascii")
    try:
        legacy = engine_replies(start, CHOOSE, dict(CHOOSE, id=1), CHOOSE)[-1]["result"]
        assert [c["layer"] for c in legacy["cards"]] == [300, 300]
    finally:
        mode.unlink()


def check_classic_package_and_branches(directory):
    from coupon_roundtrip import CHOOSE, write_classic_area
    from next_opening import engine_replies, engine_requests

    step = "進行"

    def branch(name, children, step_name=step):
        return node(17, name, children, field(step_name))

    def call(id, *children, name=""):
        return node(54, name, children, number(id))

    def write_package(filename, id, first):
        root = node(0, "Start", [first])
        (directory / filename).write_bytes(
            number(0) + field("処理") + number(id) + number(1) + number(1) + root
        )

    directory.mkdir()
    summary = directory / "Summary.wsm"
    summary.write_bytes(number(0) + field("分岐とパッケージ") + field("") * 3
                        + number(0) + number(40001) + number(1)
                        + field(step) + number(2) + field("") * 3 + field("途中")
                        + field("") * 5 + field("完了") + number(0))
    write_package("Package9.wid", 1, message("", "外側は$進行$です。", [call(2)]))
    write_package("package2.WID", 2, node(18, "", [message("", "$未定義$・内側は$進行$です。")],
                                         field(step) + number(99)))
    write_package("Package3.wid", 3, call(3))
    finished = message("9", "呼び出し元に戻りました。", [
        branch("未定義", [message("5", "未定義なら先頭です。"), message("Default", "unexpected")], "未定義"),
        call(3, name="再帰"),
    ])
    continuation = call(999, branch("", [message("Default", "unexpected"), finished]))
    default = node(41, "2", [branch("", [
        message("1", "unexpected"), message("Default", "その他です。", [call(1, continuation)])
    ])], field(step))
    entry = node(48, "", [
        message("×", "人数が足りません。"),
        branch("○", [message("Default", "unexpected"), default]),
    ], number(2))
    write_classic_area(directory, entry)
    start = dict(command="start", path=str(summary), member_levels=[2, 2])
    assert engine_requests(dict(start, member_levels=[2]))[0]["message"] == "人数が足りません。"
    replies = engine_replies(start, *([CHOOSE] * 3), dict(CHOOSE, id=1), CHOOSE)
    messages = [reply["result"]["message"] for reply in replies[:4]]
    assert messages == [
        "その他です。", "外側は途中です。", "$未定義$・内側は完了です。", "呼び出し元に戻りました。",
    ], messages
    assert replies[4]["error"] == "classic event exceeds supported action count"
    assert replies[5]["result"]["message"] == "未定義なら先頭です。"


def check_classic_event_jumps(directory):
    from coupon_roundtrip import CHOOSE, write_summary
    from next_opening import engine_replies

    write_summary(directory, 40000, "スタートとパッケージのリンク")
    summary = directory / "Summary.wsm"
    package = node(0, "Start", [message("", "パッケージです。")])
    (directory / "Package1.wid").write_bytes(
        number(0) + field("処理") + number(1) + number(1) + number(1) + package
    )
    root = node(0, "Start", [node(52, "", [
        message("", "コール元です。", [
            node(53, "進む", [message("", "unexpected")], number(1)),
            node(1, "再帰", [], field("再帰")),
        ]),
    ], field("処理"))])
    subroutine = node(0, "処理", [node(1, "", [message("", "unexpected")], field("移動先"))])
    target = node(0, "移動先", [node(52, "", [
        node(53, "", [message("", "リンク元です。")], number(1)),
    ], field("未定義"))])
    duplicate = node(0, "移動先", [message("", "unexpected")])
    loop = node(0, "再帰", [node(1, "", [], field("再帰"))])
    roots = [root, subroutine, target, duplicate, loop]
    (directory / "Area1.wid").write_bytes(
        bytes(5) + field("入口") + number(40001) + number(1) + number(len(roots))
        + b"".join(roots) + number(1) + number(1) + field("") + bytes(1) + number(0) * 2
    )
    start = dict(command="start", path=str(summary), member_levels=[2, 2])
    replies = engine_replies(start, CHOOSE, CHOOSE, dict(CHOOSE, id=1), CHOOSE, CHOOSE)
    assert [reply["result"]["message"] for reply in replies[:3]] == [
        "パッケージです。", "リンク元です。", "コール元です。",
    ]
    assert replies[3]["error"] == "classic event exceeds supported action count"
    assert replies[4]["result"]["message"] == "パッケージです。"
    assert replies[5]["result"]["phase"] == "area"


def check_classic_member_selection_and_coupon(directory):
    from coupon_roundtrip import CHOOSE, write_classic_area, write_summary
    from next_opening import engine_replies

    returned = node(3, "", [], b"\1")
    removed = node(39, "○", [returned], field("称号") + number(0) + b"\0")
    winner = message("○", "選択中の冒険者が称号を持っています。", [removed])
    branch = node(25, "○", [winner, message("×", "称号がありません。")],
                  field("称号") + number(0) + b"\0")
    branch = node(25, "", [branch, message("×", "MP3非対応です。")],
                  field("＠ＭＰ３") + number(0) + b"\1")
    award = message("", "#Mに称号を付与しました。", [branch])
    for name, points, scope in [
        ("称号", -3, 0), ("称号", 2, 0), ("：一時称号", 0, 2), ("袋の称号", 1, 3),
    ][::-1]:
        award = node(32, "", [award], field(name) + number(points) + bytes([scope]))
    again = node(12, "○", [node(0, "×", [award])], b"\1\0")
    select = node(12, "", [again, message("×", "キャンセルしました。")], b"\0\0")
    wait = node(10, "", [node(10, "", [select], number(-5))], number(3))
    write_summary(directory, 40000, "メンバ選択と称号付与を確認します。")
    write_classic_area(directory, message("", "選択を始めます。", [wait]))
    save = directory / "inn.json"
    start = dict(command="start", path=str(directory / "Summary.wsm"),
                 member_levels=[2, 2], inn_path=str(save))
    cancel = dict(CHOOSE, id=2)
    opening, pending, invalid, second, awarded, matched, finished, reloaded, _, declined = engine_replies(
        start, CHOOSE, dict(CHOOSE, id=3), dict(CHOOSE, id=1), cancel, CHOOSE, CHOOSE, start,
        CHOOSE, cancel,
    )
    assert opening["result"]["phase"] == "message"
    assert pending["result"]["phase"] == "member_selection"
    assert pending["result"]["waits_ms"] == [300, 0]
    assert [choice["id"] for choice in pending["result"]["choices"]] == [0, 1, 2]
    assert invalid["error"] == "unknown party member"
    assert second["result"]["phase"] == "member_selection" and "waits_ms" not in second["result"]
    assert [member["coupons"] for member in awarded["result"]["members"]] == [
        {"：一時称号": 0}, {"：一時称号": 0, "称号": 2},
    ]
    assert matched["result"]["message"] == "選択中の冒険者が称号を持っています。"
    assert finished["result"]["inn_saved"]
    assert [member["coupons"] for member in reloaded["result"]["members"]] == [{}, {}]
    assert declined["result"]["message"] == "キャンセルしました。"



def check_classic_area_change(directory):
    from coupon_roundtrip import CHOOSE, write_classic_area, write_summary
    from next_opening import engine_replies

    write_summary(directory, 40000, "エリア移動を確認します。")
    source_wait = node(10, "", [node(5, "移動", [message("", "移動元の続き")], number(2))],
                       number(2))
    write_classic_area(directory, message("", "出発します。", [source_wait]))
    write_classic_area(directory, node(5, "", [], number(3)), area_id=2)
    missing = node(5, "帰宿", [], number(99))
    back = node(5, "戻る", [], number(1))
    arrival = message("", "着きました。", [missing, back])
    write_classic_area(directory, node(10, "", [arrival], number(3)),
                       [click_card("移動先のカード", "", "案内です。")], area_id=3)

    start = dict(command="start", path=str(directory / "Summary.wsm"),
                 inn_path=str(directory / "inn.json"))
    opening, arrived, returned, again, finished = (
        reply["result"] for reply in engine_replies(start, dict(CHOOSE, progress_events=True), dict(CHOOSE, id=1), CHOOSE, CHOOSE)
    )
    assert opening["message"] == returned["message"] == "出発します。"
    assert arrived["message"] == again["message"] == "着きました。"
    assert arrived["waits_ms"] == [200, 300]
    assert arrived["progress_events"] == [{"kind":"area_entered","area_id":2}, {"kind":"area_entered","area_id":3}]
    assert "progress_events" not in opening and "progress_events" not in again
    assert finished["finished"] and finished["inn_saved"]
    assert "completion_stamps" not in (directory / "inn.json").read_text(encoding="utf-8")

    write_classic_area(directory, node(5, "", [], number(2)), area_id=2)
    _, failed, retried = engine_replies(start, CHOOSE, CHOOSE)
    assert failed["error"] == retried["error"] == "too many consecutive classic area changes"


def check_classic_companions(directory):
    from coupon_roundtrip import CHOOSE, write_classic_area, write_summary
    from next_opening import engine_requests

    write_summary(directory, 40000, "同行者の加入と離脱を確認します。")
    for cast_id in range(1, 8):
        (directory / f"Mate{cast_id}.wid").write_bytes(
            classic_cast(f"同行者{cast_id}", cast_id)
        )
    leave = node(33, "", [node(19, "", [
        message("○", "unexpected"),
        message("×", "離脱しました。", [node(3, "", [], b"\0")]),
    ], number(1))], number(1))
    joined = node(19, "", [
        message("○", "同行中です。", [leave]),
        message("×", "unexpected"),
    ], number(1))
    write_classic_area(directory, joined, area_id=2)
    entry = node(5, "", [], number(2))
    for cast_id in reversed([99, 1, 1, 2, 3, 4, 5, 6, 7]):
        entry = node(26, "", [entry], number(cast_id))
    write_classic_area(directory, entry)

    save = directory / "inn.json"
    start = dict(command="start", path=str(directory / "Summary.wsm"), inn_path=str(save),
                 member_levels=[2, 2])
    joined, left, ended = engine_requests(start, CHOOSE, CHOOSE)
    assert joined["message"] == "同行中です。"
    assert joined["companions"] == [
        dict(id=cast_id, name=f"同行者{cast_id}") for cast_id in range(1, 7)
    ]
    assert len(joined["members"]) == 2
    assert left["message"] == "離脱しました。" and left["companions"] == joined["companions"][1:]
    assert ended["finished"] and ended["inn_saved"] and "companions" not in ended
    saved = json.loads(save.read_text(encoding="utf-8"))
    assert "companions" not in saved
    adventurers = saved["adventurers"]
    assert [member["name"] for member in adventurers] == [f"同行者{cast_id}" for cast_id in range(2, 7)]
    assert len({member["registration"]["id"] for member in adventurers}) == 5
    assert all(member["coupons"]["＠レベル原点"] == 1 for member in adventurers)
    assert len(saved["party"]["members"]) == 2


def check_classic_effect_and_flag(directory):
    from coupon_roundtrip import CHOOSE, write_classic_area, write_summary
    from next_opening import engine_replies

    write_summary(directory, 40000, "エリア移動先の効果とフラグ判定を確認します。")
    summary = directory / "Summary.wsm"
    flag = field("許可")
    summary.write_bytes(summary.read_bytes()[:-20] + number(0) + number(1)
                        + flag + b"\0" + field("") * 2)
    write_classic_area(directory, node(12, "", [
        node(5, "○", [], number(2)),
    ], b"\1\0"))

    def check(name, child, condition=flag):
        return node(65, name, [child], condition)

    def timed(kind, turns):
        return b"\4" + bytes(6) + bytes([kind]) + number(turns)

    enable = node(16, "許可する", [
        check("", message("", "許可しました。")),
    ], flag + b"\1")
    choices = message("", "選択肢を確認します。", [
        check("許可済み", message("", "開きました。")),
        check("未定義", message("", "表示されません。"), field("未定義")),
        enable,
    ])
    paralysis = b"\1" + bytes(6) + b"\0\1" + number(4)
    cure = b"\1" + bytes(6) + b"\1\0" + number(1)
    recovery = classic_effect(6, [paralysis, cure], choices)
    elapse = node(45, "", [recovery])
    selected = classic_effect(0, [timed(0, 10), timed(2, 10)], elapse,
                              sound="効果.wav", visual=2)
    random = classic_effect(1, [timed(4, 7)], selected, sound="ランダム.wav")
    avoided = classic_effect(6, [timed(6, 8)], random, check=0, success=-5, sound="回避.wav")
    max_damage = b"\0" + bytes(6) + b"\1\2" + number(0)
    resisted = classic_effect(6, [timed(6, 8), max_damage], avoided, check=1, success=-5)
    write_classic_area(directory, resisted, [click_card("再確認", "", "操作できます。")], area_id=2)
    start = dict(command="start", path=str(summary), member_levels=[2, 2],
                 inn_path=str(directory / "inn.json"))
    open_menu = dict(CHOOSE, id=1)
    select = dict(CHOOSE, id=2)
    opening, guarded, rejected, set_flag, area = engine_replies(
        start, open_menu, CHOOSE, select, CHOOSE,
    )
    assert opening["result"]["phase"] == "member_selection"
    menu = guarded["result"]
    assert menu["choices"] == [{"id": 2, "label": "許可する"}], menu
    assert menu["sounds"] == ["ランダム.wav", "効果.wav"], menu
    assert rejected["error"] == "invalid choice"
    assert set_flag["result"]["message"] == "許可しました。"
    first, second = area["result"]["skill_members"]
    assert "bind_turns" not in first and "silence_turns" not in first
    assert second["bind_turns"] == second["silence_turns"] == 9
    assert sum(member.get("face_up_turns") == 6 for member in (first, second)) == 1
    assert all("antimagic_turns" not in member for member in (first, second))
    assert all(member["hp"] == member["max_hp"] // 2 for member in (first, second))
    assert first["paralysis"] == second["paralysis"] == 2

    gated_menu = (number(1) + choices + number(1) + number(1) + field(""))
    card = (b"\1" + number(0) + field("再確認") + number(0) + field("")
            + number(1) + gated_menu + field("") + number(100) + number(0) * 2 + field(""))
    write_classic_area(directory, resisted, [card], area_id=2)
    reopened, passed = engine_replies(
        start, open_menu, select, CHOOSE, dict(command="click", id=0), CHOOSE,
    )[-2:]
    assert reopened["result"]["choices"] == [{"id": 0, "label": "許可済み"},
                                            {"id": 2, "label": "許可する"}]
    assert passed["result"]["message"] == "開きました。"


def check_classic_random_ability_and_time(directory):
    from coupon_roundtrip import write_classic_area, write_summary
    from next_opening import engine_replies

    write_summary(directory, 40000, "分岐と時間経過を確認します。")
    save = directory / "inn.json"
    save.write_text(json.dumps({
        "format": "reiwa-cardwirth-inn", "version": 6,
        "party": {"money": 0, "backpack": [], "members": [
            {"name": "裏返し", "coupons": {"：Ｒ": 0, "：残る": 1}, "level": 2},
            {"name": "冒険者", "coupons": {"：切れる": 1, "；残る": 2}, "level": 2,
             "aptitudes": {"physical": [6, 6, 6, 6, 9, 7], "mental": [3, 0, 0, 0, 0]}},
        ]},
    }), encoding="utf-8")

    result = message("×", "判定できる冒険者はいません。")
    ability = node(13, "○", [message("○", "誤った成功"), result],
                   number(1) + b"\1" + number(2) + number(4))
    certain = node(14, "×", [message("×", "誤った失敗"), ability], number(100))
    impossible = node(14, "", [message("○", "誤った成功"), certain], number(0))
    bind = b"\4" + bytes(6) + b"\0" + number(2)
    write_classic_area(directory, node(45, "", [impossible]))
    start = dict(command="start", path=str(directory / "Summary.wsm"), inn_path=str(save))
    opening, = engine_replies(start)
    first, second = opening["result"]["members"]
    assert first["coupons"]["：残る"] == 1
    assert "：切れる" not in second["coupons"] and second["coupons"]["；残る"] == 1

    # The ability check skips the reversed member and the other member is bound.
    write_classic_area(directory, classic_effect(6, [bind], node(45, "", [impossible])),
                       [click_card("確認", "", "確認しました。")])
    hosted, area = engine_replies(start, dict(command="choose", id=0))
    assert hosted["result"]["message"] == "判定できる冒険者はいません。", hosted
    assert area["result"]["skill_members"][1]["bind_turns"] == 1
    assert area["result"]["skill_members"][0]["max_hp"] == 24
    assert area["result"]["skill_members"][1]["max_hp"] == 29


def check_classic_names_and_coupons(directory):
    from coupon_roundtrip import CHOOSE, compact, write_classic_area, write_summary
    from next_opening import engine_requests

    write_summary(directory, 40000, "背景の名前と隊列称号を確かめます。")
    save = directory / "inn.json"
    save.write_text(json.dumps({
        "format": "reiwa-cardwirth-inn", "version": 6, "name": "石畳亭",
        "party": {"name": "二人組", "money": 0, "backpack": [], "members": [
            {"name": "先頭", "coupons": {}}, {"name": "後衛", "coupons": {}},
        ]},
    }), encoding="utf-8")
    text_cell = (number(20) + number(10) + number(60100) + number(32)
                 + b"\x02\x00" + field("#M/#U/#R/#r/#Y/#T/#C/#i") + field("") + number(18)
                 + bytes([255, 255, 255, 255, 0]) + bytes(10) + field("") + b"\x00")
    image = b"\x01\x02\x03"
    embedded = image + b"\x00Original.bmp:INNER_BINARY_IMAGE"
    image_cell = (number(0) * 2 + number(60003) + number(5) + b"\x00\x01\x01\x01"
                  + compact(len(embedded)) + embedded + field("") + b"\x00" + compact(0))
    coupon = field("＿１") + number(2) + b"\x00"
    failure = message("×", "隊列称号が取得できません。")
    gone = node(25, "", [message("○", "剥奪失敗"), message("×", "剥奪成功")], coupon)
    # Choose the second member and temporarily give them the first member's number coupon.
    success = message("○", "隊列称号が取得できました。", [node(39, "", [gone], coupon)])
    show = node(8, "", [node(32, "", [node(25, "", [success, failure], coupon)], coupon)],
                number(2) + text_cell + image_cell)
    write_classic_area(directory, node(12, "", [node(0, "○", [show])], b"\x01\x00"))
    start = dict(command="start", path=str(directory / "Summary.wsm"), inn_path=str(save))
    _, result, removed = engine_requests(start, dict(CHOOSE, id=1), CHOOSE)
    assert result["message"] == "隊列称号が取得できました。", result
    assert removed["message"] == "剥奪成功", removed
    text, embedded_layer = result["background_layers"][-2:]
    selected, other, random, repeated, inn, party, card, literal = text["text"].split("/")
    assert (selected, other, inn, party, card, literal) == ("後衛", "先頭", "石畳亭", "二人組", "", "#i")
    assert random == repeated and random in ("先頭", "後衛")
    assert embedded_layer["kind"] == "embedded_image" and embedded_layer["image_bytes"] == list(image)
    assert embedded_layer["foreground"] and embedded_layer["mask"]
    assert embedded_layer["image_path"] == "Original.bmp"


def check_classic_time_game_over(directory):
    from coupon_roundtrip import CHOOSE, write_classic_area, write_summary
    from next_opening import engine_requests

    write_summary(directory, 40000, "時間経過による全滅を確かめます。")
    save = directory / "inn.json"
    previous = json.dumps({"format": "reiwa-cardwirth-inn", "version": 6,
                           "party": {"money": 10, "backpack": [], "members": [
                               {"name": "冒険者", "coupons": {}},
                           ]}}).encode()
    save.write_bytes(previous)
    reversal = field("：Ｒ") + number(0) + b"\x02"
    gain = node(31, "", [node(32, "", [
        node(45, "", [message("", "全滅後に表示されてはいけない会話")]),
    ], reversal)], number(100))
    write_classic_area(directory, message("", "時間を進めます。", [gain]))
    start = dict(command="start", path=str(directory / "Summary.wsm"), inn_path=str(save))
    _, over = engine_requests(start, CHOOSE)
    assert over["phase"] == "game_over" and over["finished"] and "inn_saved" not in over
    assert save.read_bytes() == previous


def main():
    question = message("", "依頼を受けますか？", [
        message("受ける", "出発します。"), message("断る", "宿に戻ります。"),
    ])
    root = node(0, "Start", [question])
    with tempfile.TemporaryDirectory() as folder:
        directory = Path(folder)
        summary = directory / "Summary.wsm"
        summary.write_bytes(number(0) + field("選択テスト") + field("") * 3
                            + number(0) + number(40001)
                            + number(0) + number(1) + field("秘密")
                            + bytes(1) + field("表示") + field("非表示"))
        (directory / "Area1.wid").write_bytes(
            bytes(5) + field("入口") + number(40001) + number(1) + number(1)
            + root + number(1) + number(1) + field("")
            + bytes(1) + number(2) + click_card("秘密の扉", "秘密", "隠し部屋")
            + click_card("案内人", "", "おかえりなさい。") + number(0)
        )
        for option, expected, other in [(1, "出発します。", "宿に戻ります。"),
                                        (2, "宿に戻ります。", "出発します。")]:
            run = subprocess.run(
                [sys.executable, ROOT / "clients" / "list.py", "--play", summary, ENGINE],
                input=f"{option}\n1\n1\n1\nq\n", capture_output=True,
                encoding="utf-8", env={**os.environ, "PYTHONIOENCODING": "utf-8"}, check=True, timeout=10,
            )
            assert all(s in run.stdout for s in ["依頼を受けますか？", "受ける", "断る", expected])
            assert other not in run.stdout
            assert "秘密の扉" not in run.stdout
            assert run.stdout.count("エリアのカード") == 2
            assert "おかえりなさい。" in run.stdout
        check_message_portraits(directory / "message-portraits")
        check_character_dialogue(directory / "character-dialogue")
        check_classic_scene(directory / "classic-scene")
        check_classic_names_and_coupons(directory / "classic-background-names")
        check_classic_time_game_over(directory / "classic-time-game-over")
        check_classic_package_and_branches(directory / "classic-package")
        check_classic_event_jumps(directory / "classic-jumps")
        check_classic_member_selection_and_coupon(directory / "classic-member-selection")
        check_classic_area_change(directory / "classic-area-change")
        check_classic_companions(directory / "classic-companions")
        check_classic_effect_and_flag(directory / "classic-effects")
        check_classic_random_ability_and_time(directory / "classic-ability-and-time")
    print("Classic dialogue, branches, packages, area changes, companions, effects and time passed")


if __name__ == "__main__":
    main()
