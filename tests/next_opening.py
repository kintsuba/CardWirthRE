"""Check NEXT events. Pass RyuneTantei v1.00.2's Summary.wsm for opening checks too."""

import io
import json
from pathlib import Path
import struct
import sys
import tempfile
import wave

from coupon_roundtrip import (
    CHOOSE, compact, next_message, next_node, next_text, node, write_classic_area,
    write_next_area, write_summary,
)
from dialogue import number
from engine_test_client import engine_requests as engine_replies
from skill_roundtrip import NAME, next_menu, skill_wid


def engine_requests(*requests):
    replies = engine_replies(*requests)
    for reply in replies:
        assert "error" not in reply, reply
    return [reply["result"] for reply in replies]


def check_dialogue_gray_colors(folder):
    write_summary(folder, 70000, "会話の文字色")
    write_next_area(folder, next_message("手前&L（冬の荒地、か。）\n&d暗い&W通常&?未定義"))
    [view] = engine_requests(dict(command="start", path=str(folder / "Summary.wsm"), party_size=2))
    assert view["spans"] == [
        {"color": "white", "text": "手前"},
        {"color": "light_gray", "text": "（冬の荒地、か。）\n"},
        {"color": "dark_gray", "text": "暗い"},
        {"color": "white", "text": "通常&?未定義"},
    ], view


def check_opt_in_progress_events(folder):
    write_summary(folder, 70000, "進行通知")
    move = lambda destination: next_node(5, payload=compact(destination))
    write_next_area(folder, next_message("出発", move(2)))
    write_next_area(folder, move(3), area_id=2)
    write_next_area(folder, next_message("到着"), area_id=3)
    start = dict(command="start", path=str(folder / "Summary.wsm"), party_size=2)
    opened, arrived, following = engine_requests(
        start, dict(CHOOSE, progress_events=True), CHOOSE,
    )
    assert "progress_events" not in opened and "progress_events" not in following
    assert arrived["message"] == "到着"
    assert arrived["progress_events"] == [
        {"kind":"area_entered","area_id":2}, {"kind":"area_entered","area_id":3},
    ]


def check_unselected_coupon_retains_target(folder):
    write_summary(folder, 70000, "選択中の称号分岐")
    marker = next_text("検証印") + bytes([0, 0, 0])

    def report(first, second, branch):
        return next_message(f"{first}/{second}/#m", name=branch)

    def second(first, branch):
        return next_node(25, branch, [report(first, "○", "○"), report(first, "×", "×")], marker)

    write_next_area(folder, next_node(25, children=[second("○", "○"), second("×", "×")], payload=marker))
    for names, coupons in ((["印あり", "印なし"], [["検証印"], []]),
                           (["印なし", "印あり"], [[], ["検証印"]]),
                           (["印あり"], [["検証印"]])):
        [view] = engine_requests(dict(command="start", path=str(folder / "Summary.wsm"),
                                      party_size=len(names), member_names=names, member_coupons=coupons))
        shown = "".join(span["text"] for span in view["spans"])
        assert shown in {"○/○/印あり", "×/×/印なし"}, view
        if len(names) == 1:
            assert shown == "○/○/印あり"


def menu_test_bmp(blue, green, red):
    # A 1x1 BMP with a trailing zero padding byte catches string-field truncation.
    pixels = bytes([blue, green, red, 0])
    return (b"BM" + struct.pack("<IHHI", 54 + len(pixels), 0, 0, 54)
            + struct.pack("<IiiHHIIiiII", 40, 1, 1, 1, 24, 0, len(pixels), 0, 0, 0, 0)
            + pixels)


def check_menu_embedded_images(folder):
    write_summary(folder, 70000, "NEXT menu card embedded images")
    summary = folder / "Summary.wsm"
    red, blue = menu_test_bmp(0, 0, 255), menu_test_bmp(255, 0, 0)
    event = next_message("Clicked")
    write_next_area(folder, next_node(0), [
        next_menu("Red", event, 50, image=red),
        next_menu("Blue", event, 150, image=blue + b"\0Blue.bmp:INNER_BINARY_IMAGE"),
        next_menu("Empty", event, 250),
        next_menu("File", event, 350, image=red, image_path="External.bmp"),
        next_menu("Party", event, 450, image=blue, portrait_slot=1),
        next_menu("Oversize", event, 550, image=b"x" * (2 * 1024 * 1024 + 1)),
    ], auto_arrange=False)
    start = dict(command="start", path=str(summary), party_size=1, visual_playback=True)
    opened, clicked = engine_requests(start, dict(command="click", id=0))
    assert opened["phase"] == "area" and clicked["message"] == "Clicked"
    cards = opened["cards"]
    assert bytes(cards[0]["image"]) == red and cards[0]["image_path"] == ""
    assert bytes(cards[1]["image"]) == blue and cards[1]["image_path"] == ""
    assert all("image" not in card for card in cards[2:]), cards[2:]
    assert cards[3]["image_path"] == "External.bmp"
    assert cards[4]["image_path"] == cards[5]["image_path"] == ""
    assert bytes(clicked["scene_cards"][0]["image"]) == red


def check_menu_visibility_with_missing_flag(folder):
    write_summary(folder, 70000, "表示フラグ")
    summary = folder / "Summary.wsm"
    flags = b"".join(next_text(name) + bytes([default]) + next_text("はい") + next_text("いいえ")
                     for name, default in (("表示", 1), ("非表示", 0)))
    summary.write_bytes(summary.read_bytes()[:-3] + compact(2) + flags + bytes(2))
    menus = [next_menu(name, next_message(name), x, flag=flag)
             for name, x, flag in (("未定義のカード", 50, "設定\\未定義"),
                                   ("オンのカード", 150, "表示"), ("オフのカード", 250, "非表示"))]
    write_next_area(folder, next_message("準備"), menus)
    start = dict(command="start", path=str(summary), party_size=2)
    _, opened, selected = engine_requests(start, CHOOSE, dict(command="click", id=0))
    assert [card["label"] for card in opened["cards"]] == ["未定義のカード", "オンのカード"], opened
    assert selected["message"] == "未定義のカード"
    write_next_area(folder, next_node(16, payload=next_text("設定\\未定義") + b"\x01"), menus)
    [failed] = engine_replies(start)
    assert "undefined NEXT flag" in failed["error"], failed


def check_area_lookup_with_corrupt_wid(folder):
    write_summary(folder, 70000, "破損したWIDがある場合のエリア検索を確認します。")
    start = dict(command="start", path=str(folder / "Summary.wsm"), party_size=2)
    area = folder / "Area1.wid"
    corrupt = folder / "Area2.wid"
    corrupt.write_bytes(b"\xff\x07" + next_text("途中で切れたエリア"))

    write_next_area(folder, next_message("正常なエリアを開始しました。"))
    assert engine_requests(start)[0]["message"] == "正常なエリアを開始しました。"

    duplicate = folder / "Area3.wid"
    duplicate.write_bytes(area.read_bytes())
    error = engine_replies(start)[0]["error"]
    assert "duplicate NEXT area ID 1" in error, error
    duplicate.unlink()

    area.write_bytes(b"\xff\x07" + next_text("本文のないエリア") + compact(1))
    error = engine_replies(start)[0]["error"]
    assert area.name in error, error

    area.unlink()
    error = engine_replies(start)[0]["error"]
    assert "no readable NEXT v7 area with ID 1" in error, error
    assert corrupt.name in error and "WID ID" in error, error

    corrupt.unlink()
    error = engine_replies(start)[0]["error"]
    assert error == "no readable NEXT v7 area with ID 1", error


def check_return_without_area_zero(folder):
    write_summary(folder, 70000, "NEXT area 0 return")
    summary = folder / "Summary.wsm"
    inn = folder.parent / "no-area-zero.json"
    move = lambda destination: next_node(5, payload=compact(destination))
    click = dict(command="click", id=0)
    start = dict(command="start", path=str(summary), party_size=2, inn_path=str(inn))

    # The riverside module returns to the inn if there is no area zero.
    write_next_area(folder, next_node(0), [next_menu("Return", move(0), 50)])
    opened, ended = engine_requests(start, click)
    assert opened["phase"] == "area"
    assert ended["finished"] and ended["inn_saved"], ended
    assert "completion_stamps" not in json.loads(inn.read_bytes())

    # A real area zero takes precedence over the standalone return.
    write_next_area(folder, next_message("Area zero exists"), area_id=0)
    _, entered = engine_requests(start, click)
    assert not entered["finished"] and entered["message"] == "Area zero exists", entered

    area_zero = folder / "Area0.wid"
    area_zero.write_bytes(b"\xff\x07" + next_text("Broken Area 0") + compact(0))
    error = engine_replies(start, click)[-1]["error"]
    assert "Area0.wid" in error, error
    area_zero.unlink()

    # Other missing destinations still report an error.
    write_next_area(folder, next_node(0), [next_menu("Return", move(2), 50)])
    error = engine_replies(start, click)[-1]["error"]
    assert "no readable NEXT v7 area with ID 2" in error, error

    # The fallback is only for an in-scenario transition, not opening a file.
    write_next_area(folder, next_node(0), area_id=1)
    old = summary.read_bytes()
    index = old.index(number(70001))
    summary.write_bytes(old[:index] + number(70000) + old[index + 4:])
    error = engine_replies(start)[0]["error"]
    assert "no readable NEXT v7 area with ID 0" in error, error


def check_flag_branches(folder):
    write_summary(folder, 70000, "フラグ分岐を確認します。")
    summary = folder / "Summary.wsm"
    flag = next_text("調査済み")
    summary.write_bytes(summary.read_bytes()[:-4] + b"\0\1" + flag + b"\0\0\0")

    def branch(on, off):
        return next_node(15, children=[on, off], payload=flag)

    toggled = branch(next_message("予期しない結果", name="○"),
                     next_message("反転後はオフ", name="×"))
    toggle = next_node(43, children=[toggled], payload=flag)
    changed = branch(next_message("設定後はオン", toggle, name="○"),
                     next_message("予期しない結果", name="×"))
    set_flag = next_node(16, children=[changed], payload=flag + b"\1")
    initial = branch(next_message("予期しない結果", name="○"),
                     next_message("初期値はオフ", set_flag, name="×"))
    write_next_area(folder, next_node(15, payload=next_text("未定義"), children=[
        next_message("先頭の分岐", initial, name="先頭"),
        next_message("予期しない結果", name="×"),
    ]))
    replies = engine_requests({"command": "start", "path": str(summary), "party_size": 2},
                              CHOOSE, CHOOSE, CHOOSE)
    assert [reply["message"] for reply in replies] == [
        "先頭の分岐", "初期値はオフ", "設定後はオン", "反転後はオフ",
    ]


def write_variable_comparison_fixture(folder):
    write_summary(folder, 70000, "フラグの代入と、フラグ・ステップの比較を確認します。")
    summary = folder / "Summary.wsm"
    source, destination, left, right = map(next_text, ("元", "先", "左", "右"))
    flags = source + b"\1\0\0" + destination + b"\0\0\0"
    steps = left + b"\2\4\0" + right + b"\2\4\1"
    summary.write_bytes(summary.read_bytes()[:-4] + b"\2" + steps + b"\2" + flags + b"\0\0")

    def compare(opcode, operands, expected, labels, continuation=None):
        branches = [
            next_message(label, *([continuation] if branch == expected and continuation else []),
                         name=branch)
            for branch, label in labels
        ]
        return next_node(opcode, children=branches, payload=operands)

    step_labels = [("<", "左 < 右"), ("=", "左 = 右"), (">", "左 > 右")]
    greater = compare(68, left + right, ">", step_labels)
    increment = next_node(41, children=[greater], payload=left)
    equal = compare(68, left + right, "=", step_labels, increment)
    increment = next_node(41, children=[equal], payload=left)
    less = compare(68, left + right, "<", step_labels, increment)
    flag_labels = [("○", "フラグは同じ"), ("×", "フラグは異なる")]
    matching = compare(69, source + destination, "○", flag_labels, less)
    copy_flag = next_node(67, children=[matching], payload=source + destination)
    opening = compare(69, source + destination, "×", flag_labels, copy_flag)
    write_next_area(folder, opening)
    return summary


def check_variable_comparison_fixture(folder):
    summary = write_variable_comparison_fixture(folder)
    start = {"command": "start", "path": str(summary), "party_size": 2}
    replies = engine_requests(start, *([CHOOSE] * 4))
    assert [reply["message"] for reply in replies] == [
        "フラグは異なる", "フラグは同じ", "左 < 右", "左 = 右", "左 > 右",
    ]


def write_cast_and_background_fixture(folder):
    write_summary(folder, 70000, "背景セルの移動と置換、ランダム選択を確認します。")

    def cell(name, x, y, width, height, rgb):
        red, green, blue = rgb
        return (struct.pack("<iiii", x, y, 70000 + width, height)
                + b"\3\0\0\0" + bytes((blue, green, red, 255))
                + b"\0\0" + next_text(name))

    def cells(*entries):
        return compact(len(entries)) + b"".join(entries)

    def select(conditions, success, failure):
        return next_node(70, children=[success, failure], payload=conditions)

    def speaker(message, branch, *children):
        return next_node(6, branch, children, b"\1" + next_text("??Selected") + next_text(message))

    def unexpected(branch):
        return next_message("予期しない分岐です。", name=branch)

    board = next_text("四角")
    blue = cell("下地", 0, 0, 632, 420, (30, 60, 100))
    orange = cell("四角", 26, 12, 100, 36, (235, 160, 40))
    second = cell("四角", 150, 12, 50, 36, (235, 160, 40))
    green = cell("緑", 390, 12, 126, 36, (40, 175, 90))
    white = cell("白", 450, 20, 86, 20, (255, 255, 255))
    red = cell("赤", 510, 12, 72, 36, (190, 50, 50))

    enter_battle = next_node(2, payload=compact(1))
    no_enemy = select(b"\2\0", unexpected("○"),
                      speaker("戦闘前は敵を選べません。選択中は #I です。", "×", enter_battle))
    any_party = select(b"\1\0", speaker("#I を選びました。", "○", no_enemy), unexpected("×"))
    replaced = next_message("オレンジの四角を緑と白に置き換えました。", any_party)
    replace = next_node(76, children=[replaced], payload=board + cells(green, white))
    moved = next_message("オレンジの四角が移動し、横幅が半分になりました。", replace)
    # Relative offset (+340, +3) and percentage size (50%, 100%).
    transform = b"\3\1" + compact(680) + compact(6) + b"\2" + compact(100) + compact(200)
    move = next_node(74, children=[moved], payload=board + transform)
    opening = next_node(8, children=[next_message("オレンジの四角を二つ表示しました。", move)],
                        payload=cells(blue, orange, second, red))
    write_next_area(folder, opening)

    end = next_node(3, payload=b"\0")
    poison = select(b"\2\2\x08", speaker("毒状態の敵は #I です。", "○", end), unexpected("×"))
    band = select(b"\2\1\3\3", speaker("レベル3の敵は #I です。", "○", poison),
                  unexpected("×"))
    event = (number(0x07000001) + next_node(0, "Start", [band]) + b"\1\5\0\0")
    enemies = []
    for cast, name, x, level, poisoned, flag in [
        (1, "見張り", 150, 3, 0, ""), (2, "毒の番兵", 300, 2, 5, ""),
        (3, "隠れた敵", 450, 3, 5, "非表示"),
    ]:
        encoded_flag = flag.encode("cp932") + b"\0"
        enemies.append(compact(cast) + number(0) + number(len(encoded_flag)) + encoded_flag
                       + number(100) + number(x) + number(100) + b"\0")
        record = (b"\x80\x07\x02" + number(0) + next_text(name) + compact(cast)
                  + bytes(2) + compact(level) + next_text("TEXT\r\n検証用の敵。")
                  + b"\x10\x10\0" + compact(poisoned) + bytes(3)
                  + bytes([6] * 6) + bytes(24))
        (folder / f"Mate{cast}.wid").write_bytes(record)
    battle = (b"\xff\x07" + next_text("条件選択の検証") + b"\1\1" + event
              + b"\1" + compact(len(enemies)) + b"".join(enemies) + next_text("DefBattle.mid"))
    (folder / "Battle1.wid").write_bytes(battle)
    summary = folder / "Summary.wsm"
    hidden = next_text("非表示") + b"\0\0\0"
    summary.write_bytes(summary.read_bytes()[:-4] + b"\0\1" + hidden + b"\0\0")
    return summary


def check_cast_and_background_fixture(folder):
    summary = write_cast_and_background_fixture(folder)
    start = dict(command="start", path=str(summary), party_size=2, member_names=["ナギ", "ソラ"])
    opening, moved, replaced, party, retained, level, poison, ended = engine_requests(
        start, *([CHOOSE] * 7),
    )

    def bounds(view):
        return [(layer["x"], layer["y"], layer["width"], layer["height"])
                for layer in view["background_layers"]]

    assert bounds(opening)[-3:] == [(26, 12, 100, 36), (150, 12, 50, 36), (510, 12, 72, 36)]
    assert bounds(moved)[-3:] == [(366, 15, 50, 36), (490, 15, 25, 36), (510, 12, 72, 36)]
    assert bounds(replaced)[-3:] == [(390, 12, 126, 36), (450, 20, 86, 20), (510, 12, 72, 36)]
    assert party["speaker_slot"] in (0, 1)
    assert retained["speaker_slot"] == party["speaker_slot"]
    assert level["speaker_enemy_id"] == 0
    assert poison["speaker_enemy_id"] == 1
    assert ended["finished"]


def write_menu_controls_fixture(folder):
    write_summary(folder, 70000, "メニューカードの移動、操作制限、セリフの話者を確認します。")
    write_test_item(folder, "確認用カード", "操作制限の確認用です。")

    def dialogue(speaker, line, child, *, select=False):
        payload = bytes([speaker, 1]) + next_text("") + next_text(line) + bytes([select])
        return next_node(40, children=[child], payload=payload)

    def restrict(bits, *children):
        return next_node(78, children=children, payload=bytes([bits]))

    unlocked = restrict(6, next_message("荷物袋の制限だけ解除しました。"))
    retained = dialogue(0, "最初に話した冒険者です。", unlocked)
    other = dialogue(2, "選択中ではない冒険者です。", retained)
    talk = dialogue(1, "ランダムに選ばれた冒険者です。", other, select=True)
    move = next_node(
        77, children=[restrict(7, next_message("2枚を右上に動かし、3つの操作を制限しました。"))],
        payload=next_text("移動組") + b"\0\1\1" + compact(80 * 2) + compact(20 * 2 - 1),
    )
    give_item = next_node(27, children=[move], payload=b"\1\1\6")
    already_given = next_node(20, children=[
        next_node(0, "○", children=[move]),
        next_node(0, "×", children=[give_item]),
    ], payload=b"\1\1\6")
    finish = next_node(34, children=[next_node(3, payload=b"\0")], payload=b"\1\1\6")
    menus = [
        next_menu("移動と制限", already_given, 40, group="移動組"),
        next_menu("話者の確認", talk, 160, group="移動組"),
        next_menu("隣の部屋へ", next_node(5, payload=compact(2)), 390),
        next_menu("宿に戻る", finish, 500),
    ]
    write_next_area(folder, next_node(0), menus, auto_arrange=False)
    write_next_area(folder, next_message("隣の部屋でもセーブとキャンプの制限が続きます。"), [
        next_menu("解除して戻る", restrict(0, next_node(5, payload=compact(1))), 240),
    ], area_id=2, auto_arrange=False)
    return folder / "Summary.wsm"


def check_menu_controls_fixture(folder):
    summary = write_menu_controls_fixture(folder)
    start = dict(command="start", path=str(summary), party_size=2)
    click = lambda id: dict(command="click", id=id)
    equip = dict(command="equip_skill", member_slot=0, backpack_index=0)
    equip_item = dict(command="equip_item", member_slot=0, backpack_index=0)
    opened, _, moved, blocked, random, other, retained, _, unlocked, equipped, _, neighboring, returned, ended = (
        engine_replies(start, click(0), CHOOSE, equip, click(1), CHOOSE, CHOOSE, CHOOSE, CHOOSE,
                       equip_item, click(2), CHOOSE, click(0), click(3))
    )
    assert "disabled backpack access" in blocked["error"]
    assert equipped["result"]["members"][0]["items"][0]["name"] == "確認用カード"
    for reply in (opened, moved, random, other, retained, unlocked, neighboring, returned):
        assert "error" not in reply, reply
    opened, moved, random, other, retained, unlocked, neighboring, returned = (
        reply["result"] for reply in (opened, moved, random, other, retained, unlocked, neighboring, returned)
    )

    def positions(view):
        return [(card["id"], card["x"], card["y"]) for card in view["cards"]]

    stationary = [(2, 390, 140), (3, 500, 140)]
    assert positions(opened) == positions(returned) == [(0, 40, 140), (1, 160, 140), *stationary]
    assert positions(moved) == positions(unlocked) == [(0, 120, 120), (1, 240, 120), *stationary]
    assert moved["restrictions"] == {"backpack": True, "save": True, "camp": True}
    assert unlocked["restrictions"] == neighboring["restrictions"] == {
        "backpack": False, "save": True, "camp": True,
    }
    assert returned["restrictions"] == {"backpack": False, "save": False, "camp": False}
    assert unlocked["backpack"][0]["name"] == "確認用カード"
    open_camp = dict(command="open_camp")
    opened, camp, hidden, table, _, locked, blocked = engine_replies(
        start, open_camp, click(0), dict(command="close_camp"),
        click(0), CHOOSE, open_camp,
    )
    assert camp["result"]["camp_open"]
    assert "close camp" in hidden["error"]
    assert not table["result"]["camp_open"]
    assert table["result"]["cards"] == opened["result"]["cards"]
    assert locked["result"]["restrictions"]["camp"]
    assert "disabled camp access" in blocked["error"]
    assert ended["result"]["finished"] and ended["result"]["backpack"] == []
    assert random["speaker_slot"] == retained["speaker_slot"]
    assert other["speaker_slot"] == 1 - random["speaker_slot"]
    _, random, retained = engine_requests(dict(start, party_size=1), click(1), CHOOSE)
    assert random["speaker_slot"] == retained["speaker_slot"] == 0
    assert retained["message"] == "最初に話した冒険者です。"


def write_scene_assets_fixture(folder):
    write_summary(folder, 70000, "背景の画像、カードの移動、効果の対象と音を確認します。")
    pixels = bytes([40, 170, 240]) * (100 * 30)
    image = (struct.pack("<2sIHHI", b"BM", 54 + len(pixels), 0, 0, 54)
             + struct.pack("<IiiHHIIiiII", 40, 100, 30, 1, 24, 0, len(pixels), 0, 0, 0, 0)
             + pixels)
    (folder / "Orange.bmp").write_bytes(image)
    tone_file = io.BytesIO()
    with wave.open(tone_file, "wb") as tone:
        tone.setparams((1, 1, 8000, 0, "NONE", "not compressed"))
        tone.writeframes(bytes([160] * 9 + [96] * 9) * 120)
    sound = tone_file.getvalue()
    embedded_sound = b"\2" + compact(len(sound)) + sound

    def cell(name, x, y, width, height, payload):
        return (struct.pack("<iiii", x, y, width + 70000, height) + payload
                + b"\0\0" + next_text(name))

    portrait = cell("肖像", 130, 8, 75, 95, b"\4\1\1\2")
    start_x, moved_x = 14, 225
    orange = cell("帯", start_x, 8, 100, 30, bytes(4) + next_text("Orange.bmp"))
    embedded = cell("埋め込み", 330, 8, 100, 30, b"\0\0\0\1" + compact(len(image)) + image)
    replacement = next_node(76, children=[next_message("左の帯を先頭の冒険者の画像に置き換えました。")],
                            payload=next_text("帯") + b"\1"
                            + cell("先頭", moved_x, 8, 75, 95, b"\4\1\0\1"))
    movement = (b"\3\1" + compact((moved_x - start_x) * 2) + b"\0"
                + b"\1" + compact(20 * 2) + compact(10 * 2))
    after_move = next_node(10, payload=compact(2),
                           children=[next_message("左の帯だけを右にずらしました。", replacement)])
    background_move = next_node(74, payload=next_text("帯") + movement,
                                children=[after_move])

    def menu_move(animation, dx, child):
        return next_node(77, children=[child],
                         payload=next_text("移動組") + bytes([animation, 1, 1])
                         + compact(dx * 2) + b"\0")

    slide = menu_move(0, 40, next_message("移動設定0でカードを動かしました。"))
    flip = menu_move(1, 40, next_message("移動設定1でカードを動かしました。"))
    # Damage rolls at least 3 and recovery rolls at most 2.
    damage = bytes([0, 8, 4, 0, 0, 0, 0, 1, 1]) + number(11)

    def effect(scope, child):
        return next_node(11, children=[child], payload=bytes([0, scope, 4, 2, 0])
                         + embedded_sound + b"\0\1" + damage)

    card_event = effect(3, next_message("カードを使った相手だけが傷を負います。"))
    heal = bytes([0, 8, 4, 0, 0, 0, 0, 0, 1]) + number(1)
    item = (b"\x80\7\3" + number(0) + next_text("音の鳴るカード") + b"\1"
            + next_text("選んだ冒険者に効果があるアイテムです。")
            + bytes([0, 2, 0, 0, 2, 4, 2, 0, 0, 1]) + heal + bytes(3)
            + embedded_sound + b"\1" + next_text("TestTone.wav") + bytes(3)
            + next_text(folder.name) + next_text("令和版CardWirth")
            + b"\1" + number(0x07000001) + next_node(0, "Start", [card_event])
            + bytes(7))
    (folder / "Item1.wid").write_bytes(item)
    (folder / "TestTone.wav").write_bytes(sound)
    grant = next_node(27, children=[next_message("『音の鳴るカード』を手札に配りました。")],
                      payload=b"\1\1\2")
    # CWXEditor inserts a full-area empty image before overlays that inherit the background.
    empty = b"\1\0"  # Length-prefixed empty string with a terminator.
    inherit = struct.pack("<iiii", 0, 0, 70632, 420) + bytes(4) + empty * 2 + b"\0" + empty
    opening = next_node(8, children=[next_message("背景継承セルあり。"
                                                  "OKで左の帯を右にずらします。", background_move)],
                        payload=b"\4" + inherit + orange + portrait + embedded)
    write_next_area(folder, opening, [
        next_menu("移動設定0", slide, 125, group="移動組"),
        next_menu("移動設定1", flip, 230, group="移動組"),
        next_menu("カードを受け取る", grant, 390),
        next_menu("ランダム効果", effect(1, next_message("一人が傷を負い、音が鳴ります。")), 505),
        next_menu("宿に戻る", next_node(3, payload=b"\0"), 505, y=260),
    ], auto_arrange=False)
    return folder / "Summary.wsm", image, sound


def check_scene_assets_fixture(folder):
    summary, image, sound = write_scene_assets_fixture(folder)
    start = dict(command="start", path=str(summary), party_size=2, member_levels=[2, 2])

    def click(card_id):
        return dict(command="click", id=card_id)

    use_item = dict(command="use_item", member_slot=0, item_index=0, target_member_slot=1)
    opened, moved, replaced, _, slide, _, flip, _, _, _, used, healed, random, ready, end = (
        engine_requests(start, CHOOSE, CHOOSE, CHOOSE, click(0), CHOOSE,
                        click(1), CHOOSE, click(2), CHOOSE, use_item, CHOOSE, click(3), CHOOSE,
                        click(4))
    )
    base, orange, portrait, embedded = opened["background_layers"]
    assert base["image_path"] == "Black.bmp"
    assert orange["image_path"] == "Orange.bmp"
    assert embedded["kind"] == "embedded_image" and bytes(embedded["image_bytes"]) == image
    assert portrait["kind"] == "party_portrait" and portrait["member_slot"] == 1
    assert portrait["mask"] and portrait["foreground"]
    assert moved["movements"] == [{
        "kind": "background",
        "layers": [{
            "index": 1, "from": dict(x=14, y=8, width=100, height=30),
            "to": dict(x=225, y=8, width=120, height=40),
        }],
    }]
    assert moved["background_layers"][1]["x"] == 225
    assert "visual_events" not in moved
    assert [layer["member_slot"] for layer in replaced["background_layers"][1:3]] == [0, 1]
    assert replaced["background_layers"][1]["x"] == 225
    assert replaced["background_layers"][3] == embedded
    assert "movements" not in replaced
    for view, animation, offset in [(slide, "slide", 0), (flip, "flip", 40)]:
        assert view["movements"] == [{
            "kind": "menu_cards",
            "animation": animation,
            "cards": [
                {"id": card_id, "from": dict(x=x + offset, y=140),
                 "to": dict(x=x + offset + 40, y=140)}
                for card_id, x in [(0, 125), (1, 230)]
            ],
        }]
    _, visual_move, _, _, visual_slide, _, visual_flip = engine_requests(
        dict(start, visual_playback=True), CHOOSE, CHOOSE, CHOOSE, click(0), CHOOSE, click(1),
    )
    movement, wait = visual_move["visual_events"]
    assert wait["kind"] == "wait" and wait["millis"] == 100
    assert wait["scene"] == movement["scene"]
    assert movement["scene"]["background_layers"][1]["x"] == 225
    assert movement["scene"]["background_layers"][1]["width"] == 120
    assert visual_move["scene_cards"][0]["label"] == "移動設定0"
    for view, animation, x in [(visual_slide, "slide", 165), (visual_flip, "flip", 205)]:
        movement, = view["visual_events"]
        assert movement["animation"] == animation
        assert movement["scene"]["cards"][0]["x"] == view["scene_cards"][0]["x"] == x
    assert used["message"] == "カードを使った相手だけが傷を負います。"
    first, second = healed["skill_members"]
    assert first["hp"] == first["max_hp"] and second["hp"] < second["max_hp"]
    assert used["embedded_sounds"] == [dict(before_sound_index=0, sound_bytes=list(sound))] * 2
    assert healed["sounds"] == [] and healed["embedded_sounds"] == [dict(before_sound_index=0, sound_bytes=list(sound))]
    assert sum(a["hp"] != b["hp"] for a, b in zip(healed["skill_members"],
                                                ready["skill_members"])) == 1
    assert bytes(random["embedded_sounds"][0]["sound_bytes"]) == sound
    assert "embedded_sounds" not in ready
    assert end["finished"]


def write_variable_fixture(folder):
    write_summary(folder, 70000, "カード名と選択肢の変数判定を確認します。")
    summary = folder / "Summary.wsm"
    state, stage, count = map(next_text, ("状態", "段階", "回数"))
    flags = (state + b"\0" + next_text("済") + next_text("未")
             + next_text("補助") + b"\1" + next_text("次") + next_text("前"))
    steps = (stage + b"\x81\2\3" + next_text("初") + next_text("%補助%")
             + next_text("終") + b"\0" + count + b"\2\4\1")
    summary.write_bytes(summary.read_bytes()[:-4] + b"\2" + steps + b"\2" + flags + b"\0\0")

    def check_step(value, comparison, label, *children):
        return next_node(72, label, children, stage + compact(value * 2) + bytes([comparison]))

    end = next_message("判定完了。カード名を確認してください。")
    done = next_message("フラグとステップの判定結果です。",
                        next_node(65, "フラグ成立", [end], state),
                        check_step(0, 1, "不一致成立", end),
                        check_step(0, 2, "小なり成立", end),
                        check_step(2, 3, "大なり成立", end),
                        check_step(0, 3, "表示されない大なり", end))
    set_flag = next_node(16, children=[done], payload=state + b"\1")
    set_count = next_node(41, children=[set_flag], payload=count)
    set_stage = next_node(41, children=[set_count], payload=stage)
    opening = next_message("「進める」を選んでください。",
                           next_node(65, "表示されないフラグ", [end], state),
                           check_step(1, 0, "表示されない一致", end),
                           check_step(0, 0, "進める", set_stage))
    menu = next_menu("%状態% $段階$ $回数$", opening, 220, expand_variables=True)
    write_next_area(folder, next_node(64), [menu])
    return summary


def check_variable_fixture(folder):
    summary = write_variable_fixture(folder)
    start = {"command": "start", "path": str(summary), "party_size": 2}
    click = {"command": "click", "id": 0}
    area, first, second, last, updated = engine_requests(
        start, click, {"command": "choose", "id": 2}, CHOOSE, CHOOSE,
    )
    assert area["cards"][0]["label"] == "未 初 1"
    assert first["choices"] == [{"id": 2, "label": "進める"}]
    assert [choice["label"] for choice in second["choices"]] == [
        "フラグ成立", "不一致成立", "小なり成立", "大なり成立",
    ]
    assert last["message"] == "判定完了。カード名を確認してください。"
    assert updated["cards"][0]["label"] == "済 次 2"


def write_event_fixture(folder):
    write_summary(folder, 70000, "確率分岐、所持金、会話の変数表示を確認します。")
    summary = folder / "Summary.wsm"
    flag, stage = map(next_text, ("結果", "段階"))
    flag_data = flag + b"\0" + next_text("成功") + next_text("準備中")
    step_data = stage + b"\x81\2\3" + b"".join(map(next_text, ("開始", "%結果%", "終了"))) + b"\0"
    summary.write_bytes(summary.read_bytes()[:-4] + b"\1" + step_data + b"\1" + flag_data + b"\0\0")

    def command(opcode, amount, child):
        return next_node(opcode, children=[child], payload=compact(amount))

    def branch(opcode, amount, succeeds, *children):
        success = next_message("予期しない分岐", name="○")
        failure = next_message("予期しない分岐", name="×")
        expected = next_node(64, "○" if succeeds else "×", children)
        return next_node(opcode, children=[expected if succeeds else success,
                                           failure if succeeds else expected],
                         payload=compact(amount))

    end = next_node(3, payload=b"\0")
    balance = branch(24, 40, False, next_message("40sp未満になりました。", end))
    deduct = command(38, 61, balance)
    enough = branch(24, 100, True, next_message(
        "100sp以上あります。結果は「$段階$」、フラグは「%結果%」。", deduct,
    ))
    grant = command(31, 100, enough)
    advance = next_node(41, children=[grant], payload=stage)
    set_flag = next_node(16, children=[advance], payload=flag + b"\1")
    certain = branch(14, 100, True, next_message("100%の分岐は成功。", set_flag))
    opening = branch(14, 0, False, next_message("0%の分岐は失敗。段階は「$段階$」。", certain))
    write_next_area(folder, opening)
    return summary


def check_event_fixture(folder):
    summary = write_event_fixture(folder)
    save = folder.parent / "event-inn.json"
    *messages, returned = engine_requests(
        {"command": "start", "path": str(summary), "inn_path": str(save), "party_size": 2},
        *([CHOOSE] * 4),
    )
    assert [(reply["message"], reply["money"]) for reply in messages] == [
        ("0%の分岐は失敗。段階は「開始」。", 0),
        ("100%の分岐は成功。", 0),
        ("100sp以上あります。結果は「成功」、フラグは「成功」。", 100),
        ("40sp未満になりました。", 39),
    ]
    assert returned["inn_saved"] and json.loads(save.read_bytes())["party"]["money"] == 39


def write_test_item(folder, name, description, keycode=""):
    keycodes = (b"\1" + next_text(keycode)) if keycode else b"\0"
    item = (b"\x80\7\3" + number(0) + next_text(name) + compact(1)
            + next_text(description) + bytes(15) + keycodes + bytes(2)
            + next_text(folder.name) + next_text("令和版CardWirth") + bytes(8))
    (folder / "Item1.wid").write_bytes(item)


def write_item_overflow_probe(folder):
    write_summary(folder, 70000, "手札の上限を超えるアイテムを配り、荷物袋を調べます。")
    write_test_item(folder, "配布確認の木札", "手札からあふれた分を調べるためのアイテムです。")
    check_bag = next_node(20, children=[
        next_message("共有荷物袋に余りがあります。", name="○"),
        next_message("共有荷物袋に余りはありません。", name="×"),
    ], payload=b"\1\1\3")
    give = next_node(27, children=[check_bag], payload=b"\1\x0a\2")
    write_next_area(folder, next_node(0, "Start"), [
        next_menu("アイテムを10枚ずつ配る", give, 260),
        next_menu("宿に戻る", next_node(3, payload=b"\0"), 365),
    ], auto_arrange=False)
    return folder / "Summary.wsm"


def check_item_overflow_probe(summary):
    start = dict(command="start", path=str(summary), party_size=1, member_levels=[2])
    _, distributed, area = engine_requests(start, dict(command="click", id=0), CHOOSE)
    assert distributed["message"] == "共有荷物袋に余りがあります。"
    assert len(area["members"][0]["items"]) == 3
    assert area["backpack"][0]["quantity"] == 7


def write_equipped_item_fixture(folder, copies=1):
    write_summary(folder, 70000, "冒険者の手札にアイテムを渡し、持ち主を調べて回収します。")
    write_test_item(folder, "調査員の木札", "調査員の目印です。", "調査員の印")

    def branch(op, payload, expected, continuation):
        nodes = [continuation if label == expected else next_message("判定が想定と異なります。")
                 for label in ("○", "×")]
        return next_node(op, children=[next_node(0, label, [node])
                                       for label, node in zip(("○", "×"), nodes)],
                         payload=payload)

    returned = next_node(3, payload=b"\0")
    found_second = next_message("残った木札の持ち主は #M です。", returned)
    find_remaining = branch(20, b"\1\1\1", "○", found_second)
    party_missing = branch(20, b"\1\1\2", "×", find_remaining)
    remove_selected = next_node(34, children=[party_missing], payload=b"\1\0\0")
    found_first = next_message("最初に見つかった木札の持ち主は #M です。", remove_selected)
    find_keycode = branch(71, b"\1\2" + next_text("調査員の印"), "○", found_first)
    in_bag = branch(20, b"\1\1\6", "○" if copies > 3 else "×", find_keycode)
    in_party = branch(20, b"\1\1\2", "○", in_bag)
    all_owned = branch(20, b"\1" + compact(copies * 2) + b"\4", "○", in_party)
    give = next_node(27, children=[all_owned], payload=b"\1" + compact(copies) + b"\2")
    write_next_area(folder, next_message("確認用の木札を渡します。", give))
    return folder / "Summary.wsm"


def check_equipped_item_fixture(folder):
    for count in (1, 4):
        case = folder / str(count)
        summary = write_equipped_item_fixture(case, count)
        save = case / "inn.json"
        start = {"command": "start", "path": str(summary), "party_size": 2,
                 "member_names": ["先頭", "二人目"], "member_levels": [2, 2],
                 "inn_path": str(save)}
        _, first, second, returned = engine_requests(start, CHOOSE, CHOOSE, CHOOSE)
        item = {"kind": "item", "id": 1, "name": "調査員の木札",
                "remaining_uses": None, "max_uses": 0, "usable": False}
        assert first["spans"] == [{"color": "white", "text": "最初に見つかった木札の持ち主は 先頭 です。"}], first
        assert [member["items"] for member in first["members"]] == [[item] * min(count, 3)] * 2
        expected_bag = [dict(item, quantity=2)] if count == 4 else []
        assert first["backpack"] == expected_bag
        assert second["spans"] == [{"color": "white", "text": "残った木札の持ち主は 二人目 です。"}], second
        assert not second["members"][0].get("items")
        assert returned["inn_saved"]

        other = folder / f"reload-{count}"
        write_summary(other, 70000, "別作品からアイテムの持ち主を調べます。")
        write_test_item(other, item["name"], "調査員の目印です。")
        write_next_area(other, next_node(20, children=[
            next_message("木札の持ち主は #M です。", name="○"),
            next_message("木札が見つかりません。", name="×"),
        ], payload=b"\1\1\1"))
        reloaded, = engine_requests(dict(start, path=str(other / "Summary.wsm")))
        assert reloaded["spans"] == [{"color": "white", "text": "木札の持ち主は 二人目 です。"}], reloaded
        assert reloaded["members"][1]["items"] == [item] * min(count, 3)


def write_healing_items(folder):
    heal = bytes([0, 8, 4, 0, 0, 0, 0, 0, 1]) + number(2)
    for item_id, name, uses, recycle in (
        (1, "二回の傷薬", 2, False),
        (2, "常備の傷薬", 0, False),
        (3, "再利用の傷薬", 1, True),
    ):
        keycodes = b"\1" + next_text("リサイクル") if recycle else b"\0"
        item = (b"\x80\7\3" + number(0) + next_text(name) + compact(item_id)
                + next_text("使った冒険者の生命力を回復します。")
                + bytes([0, 2, 0, 0, 1, 4, 2, 0, 0, 1]) + heal + bytes(5)
                + keycodes + bytes(2) + next_text(folder.name) + next_text("令和版CardWirth")
                + bytes([0, 0, uses, uses, 0, 0, 0, 0]))
        (folder / f"Item{item_id}.wid").write_bytes(item)


def check_member_card_use_with_camp_locked(folder):
    write_summary(folder, 70000, "キャンプ制限中に冒険者の手札を使います。")
    write_healing_items(folder)
    (folder / "Skill1.wid").write_bytes(skill_wid(folder.name)[:-1] + b"\0")
    grant_skill = next_node(28, payload=b"\1\1\3")
    grant_item = next_node(27, children=[grant_skill], payload=b"\1\1\3")
    lock = next_node(78, payload=b"\5")
    write_next_area(folder, grant_item, [next_menu("操作を制限する", lock, 140)])

    start = dict(command="start", path=str(folder / "Summary.wsm"), member_levels=[2], party_size=1)
    equip = dict(command="equip_item", member_slot=0, backpack_index=0)
    use_item = dict(command="use_item", member_slot=0, item_index=0)
    use_skill = dict(command="use_skill", member_slot=0, skill_index=0)
    _, _, _, locked, used_skill, used_item = engine_requests(
        start, CHOOSE, equip, dict(command="click", id=0), use_skill, use_item,
    )
    assert locked["restrictions"] == {"backpack": True, "save": False, "camp": True}
    assert used_skill["skill_used"]["skill_index"] == 0
    assert used_item["item_used"]["item_index"] == 0
    assert used_item["members"][0]["items"][0]["remaining_uses"] == 1


def write_item_use_fixture(folder):
    write_summary(folder, 70000, "アイテムの回復効果と使用回数、荷物袋との移動を確認します。")
    write_healing_items(folder)
    damage = bytes([0, 8, 4, 0, 0, 0, 0, 1, 1]) + number(8)
    opening = next_message("冒険者は負傷しています。傷薬を受け取って、荷物袋から手札に移してください。")
    opening = next_node(11, children=[opening], payload=b"\0\2\4\2\0\0\0\1" + damage)
    give_recycle = next_node(27, payload=b"\3\1\3")
    give_unlimited = next_node(27, children=[give_recycle], payload=b"\2\1\3")
    give_limited = next_node(27, children=[give_unlimited], payload=b"\1\2\3")
    restock = next_menu("傷薬を受け取る", give_limited, 140)
    leave = next_menu("宿に戻る", next_node(3, payload=b"\0"), 260)
    write_next_area(folder, opening, [restock, leave])
    return folder / "Summary.wsm"


def check_item_use_fixture(folder):
    summary = write_item_use_fixture(folder)
    start = dict(command="start", path=str(summary), party_size=1, member_levels=[2],
                 inn_path=str(folder / "inn.json"))
    grant = dict(command="click", id=0)
    leave = dict(command="click", id=1)

    def equip(backpack_index):
        return dict(command="equip_item", member_slot=0, backpack_index=backpack_index)

    use = dict(command="use_item", member_slot=0, item_index=0)
    unequip = dict(use, command="unequip_item")
    use_recycle = dict(use, item_index=1)
    use_last = dict(use, item_index=2)
    replies = engine_replies(
        start, equip(0), CHOOSE, grant, equip(0), use, unequip, equip(3), use,
        equip(1), use, use, equip(1), use_recycle, use_recycle, equip(0), use_last,
        dict(unequip, item_index=2), leave,
    )
    assert "not in area" in replies[1]["error"]
    assert "no uses left" in replies[14]["error"]
    (_, ready, stocked, equipped, healed, stored, reequipped, consumed, unlimited,
     free1, free2, _, recycled, _, _, bagged, saved) = (
        reply["result"] for reply in replies if "result" in reply
    )
    hp = ready["skill_members"][0]["hp"]
    assert [card["remaining_uses"] for card in stocked["backpack"]] == [2, None, 1]
    assert equipped["backpack"][0]["quantity"] == 1
    recovered = healed["item_used"]["hp_recovered"]
    assert 1 <= recovered <= 4
    assert healed["skill_members"][0]["hp"] == hp + recovered
    assert healed["members"][0]["items"][0]["remaining_uses"] == 1
    assert [(card["quantity"], card["remaining_uses"]) for card in stored["backpack"]
            if card["id"] == 1] == [(1, 2), (1, 1)]
    assert reequipped["members"][0]["items"][0]["remaining_uses"] == 1
    assert not consumed["members"][0].get("items")
    assert unlimited["members"][0]["items"][0]["remaining_uses"] is None
    assert free1["members"][0]["items"] == free2["members"][0]["items"]
    assert recycled["members"][0]["items"][-1]["remaining_uses"] == 0
    assert bagged["backpack"][0]["remaining_uses"] == 1
    assert saved["inn_saved"]
    reloaded, = engine_requests(start)
    assert reloaded["backpack"] == saved["backpack"]
    assert reloaded["members"][0]["items"] == saved["members"][0]["items"]


def write_battle_item_fixture(folder, *, remove_item=False):
    write_summary(folder, 70000, "戦闘中に傷薬を使い、手札と帰宿後の残り回数を確認します。")
    write_healing_items(folder)

    def damage(scope, magnitude, *children):
        motion = bytes([0, 8, 4, 0, 0, 0, 0, 1, 1]) + number(magnitude)
        return next_node(11, children=children, payload=bytes([0, scope, 4, 2, 0, 0, 0, 1]) + motion)

    opening = next_message("傷薬を手札に配りました。眠っている番兵との戦闘で試してください。")
    opening = damage(2, 8, opening)
    for item_id in (2, 3, 1):
        opening = next_node(27, children=[opening], payload=bytes([item_id, 1, 2]))
    write_next_area(folder, opening, [
        next_menu("番兵と戦う", next_node(2, payload=b"\1"), 140),
        next_menu("宿に戻る", next_node(3, payload=b"\0"), 260),
    ])

    def triggered(ignition, action):
        return (number(0x07000001) + next_node(0, "Start", [action])
                + b"\1" + compact(ignition & 0xffffffff) + b"\0\0")

    mark = "眠り番の印"
    mark_text = mark.encode("cp932") + b"\0"
    victory = next_node(25, children=[
        next_node(0, "○", [damage(0, 500)]),
        next_message("番兵が見つかりません。", name="×"),
    ], payload=next_text(mark) + b"\0\3\0")
    events = [triggered(-4, victory), triggered(1, next_message("戦闘が終わりました。"))]
    if remove_item:
        events.append(triggered(-2, next_node(34, payload=b"\1\0\2")))
    enemy = b"\1" + number(0) + number(1) + b"\0" + number(100) + number(250) + number(100) + b"\0"
    battle = (b"\xff\7" + next_text("眠っている番兵") + b"\1" + compact(len(events))
              + b"".join(events) + b"\1\1" + enemy + next_text("DefBattle.mid"))
    (folder / "Battle1.wid").write_bytes(battle)
    cast = (b"\x80\7\2" + number(0) + next_text("番兵") + b"\1"
            + bytes(2) + b"\1" + next_text("TEXT\r\n傷薬の確認用。")
            + bytes([100, 100, 0, 0, 19, 0, 0])
            + bytes([6] * 6) + bytes(5) + bytes([1, 20, 0, 0, 0])
            + bytes(13) + b"\1" + number(len(mark_text)) + mark_text + number(0))
    (folder / "Mate1.wid").write_bytes(cast)
    return folder / "Summary.wsm"


def check_battle_item_fixture(folder, *, remove_item=False):
    summary = write_battle_item_fixture(folder, remove_item=remove_item)
    start = dict(command="start", path=str(summary), party_size=1, member_levels=[2],
                 inn_path=str(folder / "inn.json"))
    run_round = dict(command="start_battle_round")

    def use(index):
        return dict(command="set_battle_action", member_slot=0, hand_index=index)

    def items(result):
        return [(card["slot"], card["name"], card["remaining_uses"], card.get("target"))
                for card in result["battle_hands"][0] if card["kind"] == "item"]

    limited = "二回の傷薬"
    recycle = "再利用の傷薬"
    unlimited = "常備の傷薬"
    next_item = 2 if remove_item else 1
    replies = engine_replies(
        start, CHOOSE, dict(command="click", id=0), dict(use(1), enemy_id=0),
        use(1), run_round, use(next_item), run_round, use(next_item), run_round,
        use(1), run_round, CHOOSE, dict(command="click", id=1),
    )
    assert "invalid battle target" in replies[3]["error"]
    assert "no uses left" in replies[10]["error"]
    _, ready, first, _, second, _, third, _, fourth, won, _, saved = (
        reply["result"] for reply in replies if "result" in reply
    )
    assert items(first) == [(0, limited, 2, "none"), (1, recycle, 1, "none"),
                            (2, unlimited, None, "none")]
    assert items(second)[0] == (0, limited, 1, "none")
    action, = second["battle_actions"]
    assert action["card"]["name"] == limited
    assert 1 <= action["hp_recovered"] <= 4
    assert (second["skill_members"][0]["hp"]
            == ready["skill_members"][0]["hp"] + action["hp_recovered"])
    assert items(third) == [(0, recycle, 0 if remove_item else 1, None if remove_item else "none"),
                            (1, unlimited, None, "none")]
    assert [action["card"]["name"] for action in third["battle_actions"]] == [
        recycle if remove_item else limited,
    ]
    assert [action["card"]["name"] for action in fourth["battle_actions"]] == [
        unlimited if remove_item else recycle,
    ]
    assert items(fourth) == [(0, recycle, 0, None), (1, unlimited, None, "none")]
    assert won["battle_result"] == "victory", won
    assert saved["inn_saved"]
    assert [(item["name"], item["remaining_uses"]) for item in saved["members"][0]["items"]] == [
        (recycle, 0), (unlimited, None),
    ]
    reloaded, = engine_requests(start | {"path": str(write_item_use_fixture(folder / "reload"))})
    assert reloaded["members"][0]["items"] == saved["members"][0]["items"]
    if remove_item:
        *_, after_removal = engine_requests(
            start | {"inn_path": str(folder / "second-inn.json")}, CHOOSE, dict(command="click", id=0),
            use(1), run_round, use(1), run_round,
        )
        assert not after_removal.get("battle_actions"), after_removal
        assert items(after_removal)[0] == (0, recycle, 1, "none")


def write_branch_fixture(folder, average_threshold=3):
    write_summary(folder, 70000, "レベル、ステップ、アイテムの所持分岐を確認します。")
    summary = folder / "Summary.wsm"
    step = next_text("進み具合")
    # One numeric step (three values, default 1), no flags, and no level limits.
    summary.write_bytes(summary.read_bytes()[:-4] + b"\1" + step + b"\2\3\1\0\0\0")
    write_test_item(folder, "分岐確認の木札", "分岐テスト用のアイテム。")

    def branch(opcode, payload, succeeds, message, continuation):
        children = [next_message("予期しない分岐", name="○"),
                    next_message("予期しない分岐", name="×")]
        children[int(not succeeds)] = next_message(message, continuation, name="○" if succeeds else "×")
        return next_node(opcode, children=children, payload=payload)

    end = next_node(3, payload=b"\0")
    too_few = branch(20, b"\1\3\4", False, "木札は3枚未満です。", end)
    enough = branch(20, b"\1\2\4", True, "木札が2枚以上あります。", too_few)
    grant = next_node(27, children=[enough], payload=b"\1\2\6")
    reached = branch(44, step + compact(2 * 2), True, "ステップが2に達しました。", grant)
    advance = next_node(41, children=[reached], payload=step)
    below = branch(44, step + compact(2 * 2), False, "ステップは2未満です。", advance)
    average = branch(46, b"\1" + compact(average_threshold), False,
                     f"平均レベルは{average_threshold}未満です。", below)
    selected = branch(46, b"\0\2", True, "二人目はレベル2以上です。", average)
    choose_second = next_node(25, children=[next_node(64, "○", [selected])],
                              payload=next_text("＿２") + b"\0\1\0")
    write_next_area(folder, choose_second)
    return summary


def check_branch_fixture(folder):
    for first_level, threshold in ((1, 2), (2, 3)):
        case = folder / str(first_level)
        summary = write_branch_fixture(case, average_threshold=threshold)
        *messages, returned = engine_requests({"command": "start", "path": str(summary),
                                               "party_size": 2, "member_levels": [first_level, 2],
                                               "inn_path": str(case / "inn.json")},
                                              *([CHOOSE] * 6))
        assert [reply["message"] for reply in messages] == [
            "二人目はレベル2以上です。", f"平均レベルは{threshold}未満です。",
            "ステップは2未満です。", "ステップが2に達しました。",
            "木札が2枚以上あります。", "木札は3枚未満です。",
        ]
        assert returned["backpack"] == [{
            "kind": "item", "id": 1, "name": "分岐確認の木札", "quantity": 2,
            "remaining_uses": None, "max_uses": 0, "usable": False,
        }]


def write_field_search_fixture(folder):
    write_summary(folder, 70000, "フィールド全体でアイテムと技能を調べます。")
    write_test_item(folder, "探索確認の木札", "所持判定用のアイテム。")
    (folder / "Skill1.wid").write_bytes(skill_wid(folder.name)[:-1] + b"\0")

    def branch(opcode, count, scope, found, missing):
        return next_node(opcode, children=[next_message(found, name="○"),
                                          next_message(missing, name="×")],
                         payload=bytes([1, count, scope]))

    skill = branch(21, 1, 5, "フィールドに技能があります。", "技能が見つかりません。")
    random = branch(21, 1, 1, "技能を持つ冒険者がいます。", "手札に技能がありません。")
    item = branch(20, 2, 5, "フィールドに木札が2枚あります。", "木札が2枚未満です。")
    grant_skill = next_node(28, children=[next_message(f"「{NAME}」を受け取りました。")],
                            payload=b"\1\1\3")
    grant_item = next_node(27, children=[grant_skill], payload=b"\1\2\6")
    write_next_area(folder, grant_item, [next_menu("木札を探す", item, 110),
                                        next_menu("技能を探す", skill, 245),
                                        next_menu("技能の持ち主を探す", random, 380)])
    return folder / "Summary.wsm"


def check_field_search_fixture(folder):
    summary = write_field_search_fixture(folder)
    actions = [dict(command="click", id=slot) for slot in range(3)]
    prompt, received, _, item, _, skill, _, holder = engine_requests(
        {"command": "start", "path": str(summary), "party_size": 2},
        dict(CHOOSE, id=1), CHOOSE, actions[0], CHOOSE, actions[1], CHOOSE, actions[2],
    )
    assert prompt["phase"] == "skill_learning"
    assert received["message"] == f"「{NAME}」を受け取りました。"
    assert item["message"] == "フィールドに木札が2枚あります。"
    assert skill["message"] == "フィールドに技能があります。"
    assert holder["message"] == "技能を持つ冒険者がいます。"


def write_battle_card_search_fixture(folder, *, teach_party=False):
    write_summary(folder, 70000, "敵のアイテム・技能と召喚獣のキーコードを調べます。")
    write_test_item(folder, "見張りの木札", "見張りが預かっている木札。", "木札の印")
    item = (folder / "Item1.wid").read_bytes()
    decoy = item.replace(next_text("見張りが預かっている木札。"), next_text("別の木札。"))
    skill = skill_wid(folder.name, "見張りの型").replace(next_text(NAME), next_text("見張りの型"))
    (folder / "Skill1.wid").write_bytes(skill)
    beast = beast_wid(folder.name, "小さな見張り", "召喚獣の確認用。", "召喚獣の印")

    def check(opcode, payload, expected, continuation):
        error = next_message("予期しない分岐です。")
        yes, no = (continuation, error) if expected else (error, continuation)
        return next_node(opcode, children=[next_node(0, "○", [yes]), next_node(0, "×", [no])],
                         payload=payload)

    def key(scope, category, code, expected, continuation):
        return check(71, bytes([scope, category]) + next_text(code), expected, continuation)

    start_battle = next_node(2, payload=b"\1")
    skill_search = check(21, b"\1\1\2", teach_party, next_message(
        "全員が技能を持っています。" if teach_party else "全員が技能を持っているわけではありません。",
        start_battle,
    ))
    summon = bytes([8, 8, 4, 0, 0, 0, 0]) + number(1) + beast
    key_search = key(1, 3, "召喚獣の印", True, key(
        0, 3, "召喚獣の印", True, key(4, 3, "召喚獣の印", False,
                                  next_message("召喚獣の印は手札だけで見つかりました。")),
    ))
    summon_party = next_node(11, children=[key_search], payload=b"\0\2\4\2\0\0\1\1" + summon)
    opening = next_message("技能とキーコードを確認するカードを選んでください。")
    if teach_party:
        for _ in range(2):
            opening = next_node(28, children=[opening], payload=b"\1\1\3")
    write_next_area(folder, opening, [
        next_menu("召喚獣の印", summon_party, 160),
        next_menu("見張りと戦う", skill_search, 310),
        next_menu("宿に戻る", next_node(3, payload=b"\0"), 460),
    ])

    end = next_message("敵の木札を取り除きました。同名の別の木札は残りました。",
                       next_node(3, payload=b"\0"))
    after_removal = check(20, b"\1\1\5", False, key(0, 2, "木札の印", True, end))
    remove = next_node(34, children=[after_removal], payload=b"\1\1\5")
    item_search = check(20, b"\1\2\5", False, check(
        20, b"\1\1\5", True, check(
            20, b"\1\1\0", True, next_message("見張りの木札が見つかりました。", remove),
        ),
    ))
    enemy_skill = check(21, b"\1\1\0", True, key(
        0, 1, "見張りの型", True, next_message("見張りの技能と印が見つかりました。", item_search),
    ))
    find_enemy = next_node(70, children=[
        next_node(0, "○", [enemy_skill]), next_message("予期しない分岐です。", name="×"),
    ], payload=b"\2\0")
    battle_opening = find_enemy if teach_party else check(21, b"\1\1\5", True, find_enemy)
    trigger = number(0x07000001) + next_node(0, "Start", [battle_opening]) + b"\1\5\0\0"
    enemy = b"\1" + number(0) + number(1) + b"\0" + number(100) + number(250) + number(100) + b"\0"
    (folder / "Battle1.wid").write_bytes(b"\xff\7" + next_text("見張りとの戦闘") + b"\1\1"
                                        + trigger + b"\1\1" + enemy + next_text(""))
    cast = (b"\x80\7\2" + number(0) + next_text("見張り") + b"\1"
            + bytes(2) + b"\2" + next_text("TEXT\r\nカードの確認用。")
            + bytes([100, 100, 0, 0, 19, 0, 0]) + bytes([6] * 6)
            + bytes(5) + bytes([1, 20]) + bytes(12)
            + b"\2" + item + decoy + b"\1" + skill + b"\0\0\0")
    (folder / "Mate1.wid").write_bytes(cast)
    return folder / "Summary.wsm"


def check_battle_card_search_fixture(folder):
    for teach_party in (False, True):
        summary = write_battle_card_search_fixture(folder / str(teach_party), teach_party=teach_party)
        learn = [dict(CHOOSE, id=0), dict(CHOOSE, id=1)] if teach_party else []
        *_, summoned, _, party, skill, item, removed, finished = engine_requests(
            dict(command="start", path=str(summary), party_size=2, member_levels=[2, 2]), *learn,
            CHOOSE, dict(command="click", id=0), CHOOSE, dict(command="click", id=1),
            CHOOSE, CHOOSE, CHOOSE, CHOOSE,
        )
        assert summoned["message"] == "召喚獣の印は手札だけで見つかりました。"
        assert party["message"] == ("全員が技能を持っています。" if teach_party
                                    else "全員が技能を持っているわけではありません。")
        assert skill["message"] == "見張りの技能と印が見つかりました。"
        assert item["message"] == "見張りの木札が見つかりました。"
        assert removed["message"] == "敵の木札を取り除きました。同名の別の木札は残りました。"
        assert finished["finished"] and not removed.get("backpack")


def write_battle_fixture(folder):
    write_summary(folder, 70000, "戦闘開始、敵カード、戦闘分岐を確認します。")
    summary = folder / "Summary.wsm"
    reinforcement = next_text("援軍")
    flags = reinforcement + b"\0" + next_text("援軍の番兵") + next_text("待機中")
    summary.write_bytes(summary.read_bytes()[:-4] + b"\0\1" + flags + b"\0\0")

    def battle_branch(*children):
        return next_node(56, children=children)

    start_battle = next_node(2, payload=compact(1))
    notice = next_text("警戒表示")
    bar = (struct.pack("<iiii", 16, 12, 70120, 24)
           + b"\3\0\0\0" + bytes((36, 140, 228, 255)) + b"\0\0" + notice)
    before_battle = battle_branch(
        next_message("予期しない戦闘分岐", name="1"),
        next_message("ここは戦闘前です。", name="Default"),
    )
    write_next_area(folder, next_node(8, children=[before_battle], payload=b"\1" + bar),
                    [next_menu("戦闘に入る", start_battle, 250)])

    def triggered(ignition, content):
        return (number(0x07000001) + next_node(0, "Start", [content])
                + b"\1" + compact(ignition) + b"\0\0")

    def enemy(x, *, flag="", name=None):
        name_option = b"\0" if name is None else b"\4" + next_text(name)
        flag_bytes = flag.encode("cp932") + b"\0"
        return (compact(1) + number(0) + number(len(flag_bytes)) + flag_bytes
                + number(100) + number(x) + number(100) + name_option)

    ready = next_node(75, children=[next_message("援軍が現れました。")], payload=notice)
    show = next_node(16, children=[next_node(64, children=[ready])],
                     payload=reinforcement + b"\1")
    opening = battle_branch(
        next_message("戦闘開始の分岐に入りました。", show, name="1"),
        next_message("予期しない戦闘分岐", name="Default"),
    )
    opening = next_node(55, children=[
        next_node(0, "1", [opening]),
        next_message("戦闘前のエリアが参照できませんでした。", name="Default"),
    ])
    other_event = triggered(1, next_message("勝利イベントです。"))
    battle = (b"\xff\x07" + next_text("番兵との遭遇") + b"\1\2"
              + other_event + triggered(5, opening)
              + b"\1\2" + enemy(170) + enemy(340, flag="援軍", name="%援軍%")
              + next_text("DefBattle.mid"))
    (folder / "Battle1.wid").write_bytes(battle)

    cast = (b"\x80\x07\x02" + number(0) + next_text("番兵") + b"\1"
            + bytes(2) + b"\1" + next_text("TEXT\r\n戦闘を確認するための番兵。")
            + b"\x10\x10" + bytes(5) + bytes([6] * 6) + bytes(24))
    (folder / "Mate1.wid").write_bytes(cast)
    return summary


def write_exploration_fixture(folder):
    write_summary(folder, 70000, "キーコード分岐、中毒の効果、効果中断を確認します。")
    keycode = "探索の手当て"
    write_test_item(folder, keycode, "荷物袋に置く確認用のアイテム。")
    (folder / "Skill1.wid").write_bytes(skill_wid(folder.name, keycode)[:-1] + b"\0")

    def branch(opcode, payload, yes, no):
        return next_node(opcode, children=[yes, no], payload=payload)

    def fail(name):
        return next_message("予期しない分岐です。", name=name)

    def poison_effect(kind, mode, amount, child):
        motion = bytes([1, 8, 7, 0, 0, 0, 0, kind, mode]) + number(amount)
        return next_node(11, children=[child], payload=b"\0\0\4\2\0\0\1\1" + motion)

    interrupt = next_node(51)
    cured = branch(47, b"\x08\0", fail("○"),
                   next_message("解毒できました。", interrupt, name="×"))
    cure = poison_effect(3, 2, 0, cured)
    injured = branch(47, b"\4\0", fail("○"),
                     next_message("時間経過で生命力が減りました。", cure, name="×"))
    tick = next_node(45, children=[injured])
    poisoned = branch(47, b"\x08\0",
                      next_message("中毒になりました。", tick, name="○"), fail("×"))
    poison = poison_effect(2, 1, 5, poisoned)
    found = next_node(40, "○", [poison],
                      payload=b"\0\1" + next_text("") + next_text("私が技能を持っています。") + b"\0")
    search_member = branch(71, b"\1\0" + next_text(keycode),
                           found, fail("×"))
    package = (number(7) + next_text("探索の確認") + b"\1\1"
               + number(0x07000001) + next_node(0, "Start", [search_member]))
    (folder / "Package1.wid").write_bytes(package)
    call = next_node(54, children=[next_message("呼び出し元に戻りました。")], payload=b"\1")

    search_bag_only = branch(71, b"\1\2" + next_text(keycode), fail("○"),
                             next_message("冒険者の手札にアイテムはありません。", name="×"))
    grant_skill = next_node(28, children=[next_message("準備できました。")], payload=b"\1\1\3")
    grant_item = next_node(27, children=[grant_skill], payload=b"\1\1\6")
    write_next_area(folder, grant_item, [next_menu("荷物袋との区別", search_bag_only, 120),
                                        next_menu("探索する", call, 330)])
    return folder / "Summary.wsm"


def check_exploration_fixture(folder):
    summary = write_exploration_fixture(folder)
    replies = engine_requests(
        {"command": "start", "path": str(summary), "party_size": 2,
         "member_names": ["ナギ", "ソラ"]},
        dict(CHOOSE, id=1), CHOOSE, dict(command="click", id=0), CHOOSE,
        dict(command="click", id=1), *([CHOOSE] * 4),
    )
    assert replies[0]["phase"] == "skill_learning"
    assert [replies[index]["message"] for index in (1, 3, 5, 6, 7, 8)] == [
        "準備できました。", "冒険者の手札にアイテムはありません。", "私が技能を持っています。",
        "中毒になりました。", "時間経過で生命力が減りました。", "解毒できました。",
    ]
    assert replies[5]["speaker_slot"] == 1
    assert replies[9]["phase"] == "area"
    assert [card["label"] for card in replies[9]["cards"]] == ["荷物袋との区別", "探索する"]
    first, second = replies[9]["skill_members"]
    assert first["hp"] == first["max_hp"] and second["hp"] < second["max_hp"]


def write_ability_fixture(folder):
    write_summary(folder, 70000, "メンバ選択、能力判定、エリア分岐を確認します。")
    move = next_node(5, payload=b"\2")
    ability = next_node(13, "○", [
        next_message("#mは判定に成功しました。", move, name="○"),
        next_message("#mは判定に失敗しました。", move, name="×"),
    ], payload=b"\4\0\2\x09")  # Difficulty 2, selected, agility, untrickish.
    cancel = next_message("選択を取り消しました。", name="×")
    manual = next_node(12, children=[ability, cancel], payload=b"\0\0")
    random = next_node(12, children=[
        next_message("#mが選ばれました。", name="○"),
        next_message("候補がいません。", name="×"),
    ], payload=b"\1\1")
    write_next_area(folder, next_message("判定の準備ができました。"), [
        next_menu("判定する", manual, 140),
        next_menu("お任せで選ぶ", random, 350),
    ])
    fallback = next_node(55, children=[
        next_message("予期しないエリアです。", name="1"),
        next_message("その他の分岐に進みました。", name="Default"),
    ])
    arrival = next_node(55, children=[
        next_message("予期しないエリアです。", name="1"),
        next_message("移動先のエリアです。", fallback, name="2"),
        next_message("予期しないその他の分岐です。", name="Default"),
    ])
    write_next_area(folder, arrival, area_id=2)
    return folder / "Summary.wsm"


def check_ability_fixture(folder):
    summary = write_ability_fixture(folder)
    manual = dict(command="click", id=0)
    random = dict(command="click", id=1)
    replies = engine_requests(
        {"command": "start", "path": str(summary), "party_size": 2,
         "member_names": ["ナギ", "ソラ"], "member_levels": [2, 2]},
        CHOOSE, random, CHOOSE, manual, dict(CHOOSE, id=2), CHOOSE, manual,
        dict(CHOOSE, id=1), CHOOSE, CHOOSE, CHOOSE,
    )
    assert replies[2]["spans"][0]["text"] in ("ナギが選ばれました。", "ソラが選ばれました。")
    assert replies[4]["phase"] == "member_selection"
    assert replies[4]["choices"] == [
        {"id": 0, "label": "ナギ"}, {"id": 1, "label": "ソラ"}, {"id": 2, "label": "キャンセル"},
    ]
    assert replies[5]["message"] == "選択を取り消しました。"
    assert replies[8]["spans"][0]["text"] in ("ソラは判定に成功しました。", "ソラは判定に失敗しました。")
    assert [reply["message"] for reply in replies[9:11]] == [
        "移動先のエリアです。", "その他の分岐に進みました。",
    ]
    assert replies[11]["phase"] == "area"


def write_field_effect_fixture(folder):
    write_summary(folder, 70000, "フィールドの称号分岐と効果の対象を確認します。")
    summary = folder / "Summary.wsm"
    flag = next_text("奥の番兵")
    flags = flag + b"\0" + next_text("表示中") + next_text("待機中")
    summary.write_bytes(summary.read_bytes()[:-4] + b"\0\1" + flags + b"\0\0")

    def coupon(opcode, name, scope, *children):
        return next_node(opcode, children=children,
                         payload=next_text(name) + bytes([0, scope, 0]))

    def check_coupon(name, scope, yes, no):
        return coupon(25, name, scope, next_node(0, "○", [yes]), next_node(0, "×", [no]))

    failure = next_message("予期しない分岐です。")
    battle_start = next_node(2, payload=b"\1")
    ready = next_message("#mが傷を負いました。", battle_start, name="×")
    injured = next_node(47, children=[next_message("ダメージなし。", name="○"), ready],
                        payload=b"\4\0")
    sound_path = "TestTone.wav"
    damage = bytes([0, 8, 7, 0, 0, 0, 0, 1, 1]) + number(2)
    effect = next_node(11, children=[injured],
                       payload=b"\0\0\0\2\0\1" + next_text(sound_path) + b"\1\1" + damage)
    with wave.open(str(folder / sound_path), "wb") as sound:
        sound.setparams((1, 1, 8000, 0, "NONE", "not compressed"))
        sound.writeframes(bytes([160] * 9 + [96] * 9) * 120)
    search = check_coupon("＿２", 3, effect, failure)
    write_next_area(folder, next_message("確認の準備ができました。"),
                    [next_menu("調べる", search, 140)])

    mark = "番兵の印"
    last = check_coupon(mark, 3, next_message("奥の番兵にも印があります。"), failure)
    reveal = next_node(16, children=[last], payload=flag + b"\1")
    hidden = check_coupon(mark, 3, failure,
                          next_message("見えている番兵の印を消しました。", reveal))
    replacement = "確認済みの印"
    granted = coupon(32, replacement, 0, check_coupon(replacement, 0, hidden, failure))
    removed = coupon(39, mark, 0, check_coupon(mark, 0, failure, granted))
    opening = check_coupon(mark, 3, next_message("番兵に印があります。", removed), failure)

    def enemy(flag_name, x):
        flag_text = flag_name.encode("cp932") + b"\0"
        return (b"\1" + number(0) + number(len(flag_text)) + flag_text
                + number(100) + number(x) + number(100) + b"\0")

    battle_opening = number(0x07000001) + next_node(0, "Start", [opening]) + b"\1\5\0\0"
    battle = (b"\xff\7" + next_text("番兵との遭遇") + b"\1\1" + battle_opening
              + b"\1\2" + enemy("", 170) + enemy("奥の番兵", 340) + next_text("DefBattle.mid"))
    (folder / "Battle1.wid").write_bytes(battle)
    mark_text = mark.encode("cp932") + b"\0"
    cast = (b"\x80\7\2" + number(0) + next_text("番兵") + b"\1"
            + bytes(2) + b"\1" + next_text("TEXT\r\n確認用の番兵。")
            + b"\x10\x10" + bytes(5) + bytes([6] * 6) + bytes(23)
            + b"\1" + number(len(mark_text)) + mark_text + number(0))
    (folder / "Mate1.wid").write_bytes(cast)
    return summary


def check_field_effect_fixture(folder):
    summary = write_field_effect_fixture(folder)
    replies = engine_requests(
        {"command": "start", "path": str(summary), "party_size": 2,
         "member_names": ["ナギ", "ソラ"], "member_coupons": [[], []]},
        CHOOSE, dict(command="click", id=0), CHOOSE, CHOOSE, CHOOSE, CHOOSE,
    )
    damage, found, removed, revealed, finished_entry = replies[2:]
    assert damage["spans"][0]["text"] == "ソラが傷を負いました。"
    assert damage["sounds"] == ["TestTone.wav"]
    assert [found["message"], removed["message"], revealed["message"]] == [
        "番兵に印があります。", "見えている番兵の印を消しました。", "奥の番兵にも印があります。",
    ]
    assert len(removed["battle"]["enemies"]) == 1
    assert len(revealed["battle"]["enemies"]) == 2
    first, second = finished_entry["skill_members"]
    assert first["hp"] == first["max_hp"]
    assert 1 <= second["max_hp"] - second["hp"] <= 4


def write_battle_hand_fixture(folder):
    write_summary(folder, 70000, "戦闘開始時の暴露、手札消去とカード配布を確認します。")
    (folder / "Skill1.wid").write_bytes(skill_wid(folder.name)[:-1] + b"\0")
    grant = next_node(28, children=[next_message("戦闘の準備ができました。")],
                      payload=b"\1\1\3")
    battle_start = next_node(2, payload=b"\1")
    write_next_area(folder, grant, [next_menu("番兵と戦う", battle_start, 250)])

    def motion(kind, subtype, parameters=b""):
        return bytes([kind, 8, 7, 0, 0, 0, 0, subtype]) + parameters

    def effect(scope, motions, child=None):
        payload = bytes([0, scope, 4, 2, 0, 0, 1, len(motions)]) + b"".join(motions)
        return next_node(11, children=() if child is None else [child], payload=payload)

    def status(code, scope, yes, no):
        return next_node(47, children=[next_node(0, "○", [yes]), next_node(0, "×", [no])],
                         payload=bytes([code, scope]))

    failure = next_message("予期しない分岐です。")
    ready = effect(2, [motion(7, 1), motion(6, 1), motion(7, 7)])
    party_expired = status(17, 1, failure, ready)
    tick = next_node(45, children=[party_expired])
    party_exposed = status(17, 2, tick, failure)
    check_time = effect(2, [motion(4, 4, number(1))], party_exposed)

    exposed = status(17, 0, next_message("番兵が暴露状態になりました。", check_time), failure)
    expose = effect(0, [motion(4, 4, number(3)), motion(4, 4, number(1))], exposed)
    concealed = status(17, 0, failure, next_message("番兵の暴露を解除しました。", expose))
    cured = status(8, 0, failure, concealed)
    clear = effect(0, [motion(4, 5, number(0)), motion(1, 3, b"\1" + number(1))], cured)
    mark = "番兵の印"
    opening = next_node(25, children=[
        next_message("番兵は最初から暴露状態です。", clear, name="○"),
        next_message("番兵が見つかりません。", name="×"),
    ], payload=next_text(mark) + b"\0\3\0")
    triggered = number(0x07000001) + next_node(0, "Start", [opening]) + b"\1\5\0\0"
    enemy = b"\1" + number(0) + number(1) + b"\0" + number(100) + number(250) + number(100) + b"\0"
    battle = (b"\xff\7" + next_text("番兵との遭遇") + b"\1\1" + triggered
              + b"\1\1" + enemy + next_text("DefBattle.mid"))
    (folder / "Battle1.wid").write_bytes(battle)
    mark_text = mark.encode("cp932") + b"\0"
    cast = (b"\x80\7\2" + number(0) + next_text("番兵") + b"\1"
            + bytes(2) + b"\1" + next_text("TEXT\r\n確認用の番兵。")
            + bytes([12, 16, 0, 1]) + bytes(3) + bytes([6] * 6) + bytes(9) + b"\1"
            + bytes(13) + b"\1" + number(len(mark_text)) + mark_text + number(0))
    (folder / "Mate1.wid").write_bytes(cast)
    return folder / "Summary.wsm"


def check_battle_hand_fixture(folder):
    summary = write_battle_hand_fixture(folder)
    replies = engine_requests(
        {"command": "start", "path": str(summary), "party_size": 2, "member_coupons": [[], []]},
        dict(CHOOSE, id=1), CHOOSE, dict(command="click", id=0), CHOOSE, CHOOSE, CHOOSE,
    )
    initial, concealed, exposed, battle = replies[3:]
    assert initial["battle"]["enemies"][0]["face_up_turns"] == 1
    assert initial["battle"]["enemies"][0]["hp"] == 12
    assert concealed["message"] == "番兵の暴露を解除しました。"
    hidden = concealed["battle"]["enemies"][0]
    assert hidden["injury"] == "injured"
    assert "face_up" not in hidden.get("status_effects", [])
    assert "face_up" in initial["battle"]["enemies"][0]["status_effects"]
    assert not {"hp", "max_hp", "face_up_turns"} & hidden.keys()
    assert exposed["message"] == "番兵が暴露状態になりました。"
    assert battle["phase"] == "battle"
    assert battle["battle"]["enemies"][0]["face_up_turns"] == 3
    assert not any("face_up_turns" in member for member in battle["skill_members"])
    first, second = battle["battle_hands"]
    assert len(first) == len(second) == 5
    for hand in (first, second):
        assert [card["id"] for card in hand[:2]] == [0, 2]
    assert {k: v for k, v in second[2].items() if k not in ("description", "scenario", "author")} == {
        "kind": "skill", "slot": 0, "name": "旅の手当て", "target": "none", "max_uses": 5,
    }


def write_battle_round_fixture(folder, *, ending="victory", enemy_asleep=False):
    write_summary(folder, 70000, "戦闘の行動選択、ラウンドイベントと勝敗を確認します。")
    (folder / "Skill1.wid").write_bytes(skill_wid(folder.name)[:-1] + b"\0")
    grant = next_node(28, children=[next_message("戦闘の準備ができました。")],
                      payload=b"\1\1\3")
    music = next_node(7, children=[grant], payload=next_text("DefInn.mid"))
    write_next_area(folder, music, [
        next_menu("番兵と戦う", next_node(2, payload=b"\1"), 250),
    ])

    def triggered(ignition, action):
        return (number(0x07000001) + next_node(0, "Start", [action])
                + b"\1" + compact(ignition & 0xffffffff) + b"\0\0")

    def effect(scope, motions, *children):
        payload = bytes([0, scope, 4, 2, 0, 0, 1, len(motions)]) + b"".join(motions)
        return next_node(11, children=children, payload=payload)

    def motion(kind, subtype, properties=b""):
        return bytes([kind, 8, 7, 0, 0, 0, 0, subtype]) + properties

    mark = "番兵の印"
    mark_text = mark.encode("cp932") + b"\0"
    opening = effect(2, [motion(7, 1), motion(7, 7)])
    damage = motion(0, 1, b"\1" + number(500))
    victory = next_node(25, children=[
        next_node(0, "○", [effect(0, [damage])]),
        next_message("番兵が見つかりません。", name="×"),
    ], payload=next_text(mark) + b"\0\3\0")
    second = victory if ending in ("victory", "combat-victory") else effect(2, [damage])
    second = next_node(73, children=[
        next_node(0, "○", [second]),
        next_message("ラウンド番号が一致しません。", name="×"),
    ], payload=b"\0\2")
    battle_id = next_node(56, children=[
        next_node(0, "1"),
        next_message("戦闘番号が一致しません。", name="Default"),
    ])
    events = [
        triggered(5, opening),
        triggered(-1, next_message("第1ラウンドを開始します。")),
        triggered(-2, next_message("第2ラウンドを開始します。", second)),
        triggered(1, next_message("番兵に勝利しました。", battle_id)),
    ]
    if ending != "no-defeat-event":
        events.append(triggered(3, next_message("番兵に敗北しました。")))
    enemy = b"\1" + number(0) + number(1) + b"\0" + number(100) + number(250) + number(100) + b"\0"
    battle = (b"\xff\7" + next_text("番兵との遭遇") + b"\1" + compact(len(events))
              + b"".join(events) + b"\1\1" + enemy + next_text("DefBattle.mid"))
    (folder / "Battle1.wid").write_bytes(battle)
    hp = 1 if ending == "combat-victory" else 100
    cast = (b"\x80\7\2" + number(0) + next_text("番兵") + b"\1"
            + bytes(2) + b"\1" + next_text("TEXT\r\nラウンド進行を確認するための番兵。")
            + bytes([hp, hp, 0, 0, 19, 0, 0])
            + bytes([6] * 6) + bytes(5) + bytes([enemy_asleep, enemy_asleep, 0, 0, 3])
            + bytes(13) + b"\1" + number(len(mark_text)) + mark_text + number(0))
    (folder / "Mate1.wid").write_bytes(cast)
    return folder / "Summary.wsm"


def check_battle_round_fixture(folder, ending):
    summary = write_battle_round_fixture(folder, ending=ending)
    inn = folder / "inn.json"
    attack = dict(command="set_battle_action", member_slot=0, hand_index=1, enemy_id=0)
    exchange = dict(command="set_battle_action", member_slot=0, hand_index=0)
    heal = dict(command="set_battle_action", member_slot=1, hand_index=2)
    turn = dict(command="start_battle_round")
    tail = [CHOOSE] if ending != "no-defeat-event" else []
    replies = engine_replies(
        dict(command="start", path=str(summary), party_size=2, member_levels=[2, 2],
             inn_path=str(inn)),
        dict(CHOOSE, id=1), CHOOSE, dict(command="click", id=0), attack,
        dict(attack, enemy_id=4), exchange,
        attack if ending != "no-defeat-event" else exchange, heal,
        turn, turn, CHOOSE,
        turn, CHOOSE, *tail,
    )
    assert [i for i, r in enumerate(replies) if "error" in r] == [5, 10], replies
    started, selected, _, exchanged, reselected, healed, first_event, _, first_round, second_event, result, *rest = [
        r.get("result") for r in replies[3:]
    ]
    assert started["battle_round"] == 1
    assert started["battle"]["enemies"][0]["face_up_turns"] == 3
    assert selected["battle_orders"][0] == {"hand_index": 1, "enemy_id": 0}
    assert exchanged["battle_orders"][0] == {"hand_index": 0, "enemy_id": None}
    expected = exchanged if ending == "no-defeat-event" else selected
    assert reselected["battle_orders"] == expected["battle_orders"]
    assert healed["battle_hands"] == started["battle_hands"]
    assert first_event["message"] == "第1ラウンドを開始します。" and "battle_actions" not in first_event
    actions = {action["actor"]["id"]: action for action in first_round["battle_actions"]
               if action["actor"]["side"] == "party"}
    if ending == "no-defeat-event":
        assert actions[0]["card"]["id"] == 0
        assert first_round["battle_hands"][0][0]["id"] == 0
        assert first_round["battle"]["enemies"][0]["hp"] == 100
    else:
        assert actions[0]["card"]["id"] == 2 and actions[0]["damage"] > 0
        assert actions[1]["card"]["name"] == "旅の手当て" and "hp_recovered" in actions[1]
        assert first_round["skill_members"][1]["skills"][0]["remaining_uses"] == (
            started["skill_members"][1]["skills"][0]["remaining_uses"] - 1
        )
        assert first_round["battle"]["enemies"][0]["hp"] == 100 - actions[0]["damage"]
    assert first_round["battle_round"] == 2
    assert first_round["battle"]["enemies"][0]["face_up_turns"] == 2
    assert second_event["message"] == "第2ラウンドを開始します。"
    assert result["battle_result"] == ("victory" if ending == "victory" else "defeat")
    assert "battle" not in result and result["bgm"] == ["DefInn.mid"]
    if ending == "victory":
        assert result["message"] == "番兵に勝利しました。" and rest[0]["phase"] == "area"
    elif ending == "defeat":
        assert result["message"] == "番兵に敗北しました。" and rest[0]["phase"] == "battle_defeat"
    else:
        assert result["phase"] == "battle_defeat" and result["finished"]
    assert not inn.exists()


def check_sleeping_enemy(folder):
    summary = write_battle_round_fixture(folder, ending="combat-victory", enemy_asleep=True)
    replies = engine_requests(
        {"command": "start", "path": str(summary), "party_size": 2}, dict(CHOOSE, id=1), CHOOSE,
        dict(command="click", id=0),
        dict(command="set_battle_action", member_slot=0, hand_index=1, enemy_id=0),
        dict(command="start_battle_round"), CHOOSE,
    )
    started = replies[3]
    enemy = started["battle"]["enemies"][0]
    assert "sleep" in enemy["status_effects"]
    assert not enemy["active"] and enemy["targetable"] and enemy["mentality"] == "sleep"
    assert replies[-1]["message"] == "番兵に勝利しました。"


def check_combat_victory(folder):
    summary = write_battle_round_fixture(folder, ending="combat-victory")
    _, _, _, _, _, _, won, area = engine_requests(
        dict(command="start", path=str(summary), party_size=2, member_levels=[2, 2]),
        dict(CHOOSE, id=1), CHOOSE, dict(command="click", id=0),
        dict(command="set_battle_action", member_slot=0, hand_index=1, enemy_id=0),
        dict(command="start_battle_round"), CHOOSE, CHOOSE,
    )
    assert won["battle_result"] == "victory" and won["message"] == "番兵に勝利しました。"
    assert won["battle_actions"][-1]["damage"] == 1
    assert area["phase"] == "area"


def check_battle_fixture(folder):
    summary = write_battle_fixture(folder)
    start = {"command": "start", "path": str(summary), "party_size": 2}
    click = {"command": "click", "id": 0}
    outside, area, entering, reinforcement, battle = engine_requests(
        start, CHOOSE, click, CHOOSE, CHOOSE,
    )
    assert outside["message"] == "ここは戦闘前です。" and "battle" not in outside
    assert area["phase"] == "area"
    assert entering["message"] == "戦闘開始の分岐に入りました。"
    assert entering["bgm"] == ["DefBattle.mid"]
    assert entering["background_layers"] == area["background_layers"]
    base, notice = entering["background_layers"]
    assert base["image_path"] == "Black.bmp" and notice["kind"] == "color"
    assert entering["battle"] == {
        "id": 1, "name": "番兵との遭遇", "auto_arrange": False,
        "enemies": [
            {"id": 0, "cast_id": 1, "name": "番兵", "scale": 100, "x": 170, "y": 100,
             "portrait_slot": None, "injury": "healthy", "layer": 100},
        ],
    }, entering["battle"]
    assert reinforcement["message"] == "援軍が現れました。"
    assert reinforcement["background"]["image_path"] == "Black.bmp"
    assert reinforcement["background_layers"] == area["background_layers"][:1]
    assert battle["phase"] == "battle" and not battle["finished"]
    assert "cards" not in battle and not battle["bgm"]
    assert all(enemy["active"] for enemy in battle["battle"]["enemies"])
    assert reinforcement["battle"]["name"] == battle["battle"]["name"]
    assert [(enemy["id"], enemy["name"]) for enemy in battle["battle"]["enemies"]] == [
        (0, "番兵"), (1, "援軍の番兵"),
    ]


def beast_wid(scenario, name, description, keycode=""):
    # NEXT v7 BeastCard with a self-target recovery effect and three uses.
    heal = bytes([0, 8, 4, 0, 0, 0, 0, 0, 1]) + number(5)
    keycodes = b"\1" + next_text(keycode) if keycode else b"\0"
    return (b"\x80\7\6" + number(0) + next_text(name) + b"\1" + next_text(description)
            + bytes([0, 2, 0, 0, 1, 4, 2, 0, 0, 1]) + heal + bytes(5) + keycodes
            + bytes(2) + next_text(scenario) + next_text("令和版CardWirth") + b"\0\0\3\1")


def write_beast_backpack_fixture(folder, *, reward=True):
    write_summary(folder, 70000, "召喚獣の受け取り、所持判定、削除を確認します。")
    beast = "小さな守り手"
    wid = beast_wid(folder.name, beast, "持ち帰りを確認するための召喚獣。")
    (folder / "Beast1.wid").write_bytes(wid)
    (folder / "Beast2.wid").write_bytes(
        wid.replace(next_text(beast) + b"\1", next_text(beast) + b"\2")
           .replace(next_text("持ち帰りを確認するための召喚獣。"), next_text("同名の別カード。"))
    )

    def branch(quantity, yes, no, *, card=1, scope=6):
        return next_node(23, children=[
            next_message(yes, name="○"),
            next_message(no, name="×"),
        ], payload=bytes([card, quantity, scope]))

    grant = next_node(30, children=[next_message("荷物袋に召喚獣を2枚入れました。")],
                      payload=b"\1\2\6")
    remove_one = next_node(37, children=[
        branch(2, "2枚以上あります。", "2枚はありません。"),
    ], payload=b"\1\1\6")
    remove_all = next_node(37, children=[
        branch(1, "まだあります。", "すべてなくなりました。"),
    ], payload=b"\1\0\6")
    menus = [
        next_menu("受け取る", grant, 90),
        next_menu("所持を調べる", branch(2, "2枚以上あります。", "2枚はありません。"), 205),
        next_menu("1枚失う", remove_one, 320),
        next_menu("すべて失う", remove_all, 435),
        next_menu("宿へ戻る", next_node(3, payload=b"\0"), 550),
    ] if reward else [
        next_menu("持ち帰りを調べる", branch(2, "持ち帰れました。", "持ち帰れていません。",
                                                   scope=7), 200),
        next_menu("同名の別カードを調べる", branch(1, "別カードがあります。",
                                                      "別カードはありません。", card=2), 410),
    ]
    write_next_area(folder, next_node(0), menus)
    return folder / "Summary.wsm"


def check_beast_backpack_fixture(folder):
    award = write_beast_backpack_fixture(folder / "reward")
    other = write_beast_backpack_fixture(folder / "other", reward=False)
    inn = folder / "inn.json"

    def start(summary):
        return dict(command="start", path=str(summary), party_size=2, inn_path=str(inn))

    def click(card):
        return dict(command="click", id=card)

    def stack(quantity):
        return [{"kind": "beast", "id": 1, "name": "小さな守り手", "quantity": quantity}]

    _, absent, _, grant, _, present, _, one, _, removed, _, grant_again, _, saved = engine_requests(
        start(award), click(1), CHOOSE, click(0), CHOOSE, click(1), CHOOSE, click(2),
        CHOOSE, click(3), CHOOSE, click(0), CHOOSE, click(4),
    )
    assert absent["message"] == "2枚はありません。" and absent["backpack"] == []
    assert grant["backpack"] == stack(2) == present["backpack"]
    assert present["message"] == "2枚以上あります。"
    assert one["message"] == "2枚はありません。" and one["backpack"] == stack(1)
    assert removed["message"] == "すべてなくなりました。" and removed["backpack"] == []
    assert saved["inn_saved"] and grant_again["backpack"] == stack(2)

    loaded, found, _, different = engine_requests(start(other), click(0), CHOOSE, click(1))
    assert loaded["backpack"] == stack(2) == found["backpack"]
    assert found["message"] == "持ち帰れました。"
    assert different["message"] == "別カードはありません。"


def write_attachment_and_vanish_fixture(folder, *, party_vanish=False):
    summary = write_battle_round_fixture(folder, ending="victory")
    # Standalone BeastCard with unlimited uses and the attachment end flag.
    beast = beast_wid(folder.name, "常駐の守り手", "召喚獣欄に残るか確認するためのカード。")
    (folder / "Beast1.wid").write_bytes(beast[:-2] + b"\0\0")

    def branch(payload, yes, no):
        return next_node(25, children=[next_node(0, "○", [yes]), next_node(0, "×", [no])],
                         payload=payload)

    def first(action):
        return branch(next_text("＿１") + b"\0\1\0", action, next_message("先頭を選べません。"))

    def coupon(op, name, value, scope, absent, child):
        return next_node(op, children=[child],
                         payload=next_text(name) + compact(value * 2) + bytes([scope, absent]))

    def vanish(child=None):
        motion = bytes([6, 8, 7, 0, 0, 0, 0, 0])
        return next_node(11, children=[child] if child else [],
                         payload=b"\0\0\4\2\0\0\1\1" + motion)

    mark = "検証用・称号条件"
    face_up = coupon(39, "：Ｒ", 0, 2, 0, next_message("先頭の裏返しを解除しました。"))
    face_down = coupon(32, "：Ｒ", 0, 0, 0, next_message("先頭を裏返しました。"))
    kept = branch(next_text(mark) + b"\0\0\0",
                  next_message("剥奪後も称号が残りました。", first(face_down)),
                  next_message("称号が消えました。", first(face_down)))
    removed = coupon(39, mark, 0, 0, 1, kept)
    conditional = coupon(32, mark, 1, 0, 0, coupon(32, mark, 2, 0, 1,
                  branch(next_text(mark) + b"\0\0\0", removed,
                         next_message("付与した称号が見つかりません。", first(face_down)))))
    grant = next_node(30, children=[next_message("先頭に常駐の守り手を付与しました。")],
                      payload=b"\1\1\0")
    present = next_node(23, children=[
        next_message("先頭に常駐の守り手がいます。", name="○"),
        next_message("先頭に常駐の守り手がいません。", name="×"),
    ], payload=b"\1\1\0")
    menus = [
        next_menu("称号と裏返し", first(conditional), 55),
        next_menu("召喚獣を付与", first(grant), 155),
        next_menu("召喚獣を調べる", first(present), 255),
        next_menu("番兵を消去", next_node(2, payload=b"\1"), 355),
        next_menu("宿へ戻る", next_node(3, payload=b"\0"), 455),
        next_menu("裏返しを解除", face_up, 555),
    ]
    if party_vanish:
        menus.append(next_menu("先頭消去", first(vanish()), 555))
    write_next_area(folder, next_message("2人パーティーで確認してください。"), menus)
    opening = branch(next_text("番兵の印") + b"\0\3\0", vanish(),
                     next_message("番兵を選べません。"))

    def ignition(key, action):
        return number(0x07000001) + next_node(0, "Start", [action]) + b"\1" + bytes([key, 0, 0])

    events = ignition(5, opening) + ignition(1, next_message("番兵を消去して勝利しました。"))
    enemy = b"\1" + number(0) + number(1) + b"\0" + number(100) + number(250) + number(100) + b"\0"
    (folder / "Battle1.wid").write_bytes(
        b"\xff\7" + next_text("番兵との遭遇") + b"\1\2" + events
        + b"\1\1" + enemy + next_text("DefBattle.mid")
    )
    return summary


def check_attachment_and_vanish_fixture(folder):
    summary = write_attachment_and_vanish_fixture(folder, party_vanish=True)
    save = folder / "inn.json"
    start = dict(command="start", path=str(summary), inn_path=str(save))
    def click(card):
        return dict(command="click", id=card)

    _, _, removed, _, down, _, up, _, reward, empty_battle, won, _, saved = engine_requests(
        dict(start, party_size=2, member_coupons=[[], []], member_names=["ナギ", "ソラ"]),
        CHOOSE, click(0), CHOOSE, CHOOSE, click(5), CHOOSE, click(1), CHOOSE, click(3),
        dict(command="start_battle_round"), CHOOSE, click(4),
    )
    assert removed["message"] == "称号が消えました。", removed
    assert down["skill_members"][0]["reversed"] and not down["skill_members"][1].get("reversed")
    assert not down["skill_members"][0]["active"]
    assert down["members"][0]["card_status"] == {"reversed": True}
    assert down["members"][1]["card_status"]["hp_segments"] == 5
    assert not up["skill_members"][0].get("reversed")
    assert up["members"][0]["card_status"]["hp_segments"] == 5
    assert reward["skill_members"][0]["beasts"] == [{"name": "常駐の守り手", "remaining_uses": None}]
    assert empty_battle["phase"] == "battle" and empty_battle["battle_round"] == 1
    assert not empty_battle["battle"]["enemies"] and "battle_result" not in empty_battle
    assert won["message"] == "番兵を消去して勝利しました。"
    assert saved["inn_saved"]
    members = json.loads(save.read_text(encoding="utf-8"))["party"]["members"]
    assert "検証用・称号条件" not in members[0]["coupons"]
    classic = folder / "classic"
    write_summary(classic, 40000, "常駐の召喚獣を読み込む確認用です。")
    write_classic_area(classic, node(0, "Start", []))
    classical, = engine_requests(dict(start, path=str(classic / "Summary.wsm")))
    assert classical["skill_members"][0]["beasts"] == reward["skill_members"][0]["beasts"]

    _, _, found, _, vanished, returned = engine_requests(
        start, CHOOSE, click(2), CHOOSE, click(6), click(4),
    )
    assert found["message"] == "先頭に常駐の守り手がいます。"
    assert vanished["skill_members"][0]["vanished"] and returned["inn_saved"]
    assert vanished["members"][0] == {"vanished": True, "card_status": {"vanished": True}}
    assert "card_status" not in returned["members"][0]
    members = json.loads(save.read_text(encoding="utf-8"))["party"]["members"]
    assert [member["name"] for member in members] == ["ソラ"]
    album = engine_requests(dict(command="inn_album", inn_path=str(save)))[0]["entries"]
    assert [entry["name"] for entry in album] == ["ナギ"], album


def write_pocket_rewards_fixture(folder):
    write_summary(folder, 70000, "召喚獣と技能の配布、戦闘中の称号の範囲を確認します。")
    beast = beast_wid(folder.name, "番犬", "所持範囲を確認する召喚獣。")
    (folder / "Beast1.wid").write_bytes(beast)
    skill_record = skill_wid(folder.name).replace(next_text(NAME), next_text("検証用の手当て"), 1)
    (folder / "Skill1.wid").write_bytes(skill_record[:-1] + b"\0")
    write_test_item(folder, "範囲確認のカード", "アイテムの所持範囲を確認します。")

    def branch(op, payload, expected, continuation, failure="予期しない分岐です。", *, after_failure=()):
        error = next_message(failure, *after_failure)
        yes, no = (continuation, error) if expected else (error, continuation)
        return next_node(op, children=[next_node(0, "○", [yes]), next_node(0, "×", [no])],
                         payload=payload)

    def card(op, count, scope, continuation):
        return next_node(op, children=[continuation], payload=bytes([1, count, scope]))

    def pocket(op, count, scope, expected, continuation):
        return branch(op, bytes([1, count, scope]), expected, continuation)

    def coupon(name, scope, expected, continuation, failure="予期しない分岐です。"):
        return branch(25, next_text(name) + bytes([0, scope, 0]), expected, continuation, failure)

    final_beast = next_message("先頭の召喚獣を失い、もう一人と荷物袋には残りました。")
    mixed = card(30, 1, 6, pocket(23, 2, 4, True, pocket(23, 2, 5, False, final_beast)))
    removed = pocket(23, 1, 0, False, pocket(23, 1, 2, False, mixed))
    party_beast = card(30, 1, 2, pocket(23, 1, 2, True,
                        coupon("＿１", 1, True, card(37, 0, 0, removed))))

    more_skills = card(28, 2, 6, next_message("荷物袋を指定して、さらに2枚配布しました。"))
    skill = card(28, 1, 2, branch(
        21, b"\1\1\2", True,
        next_message("全員指定で配布しました。全員の技能欄にあります。", more_skills),
        "全員指定で配布しました。全員の技能欄にはありません。",
        after_failure=(more_skills,),
    ))
    items = next_message("アイテムの判定と喪失の順序を確認しました。")
    for op, count, scope, expected in reversed([
        (27, 1, 2, None),  # One copy for each member.
        (27, 1, 3, None),  # One more in the backpack.
        (20, 2, 2, False),  # The first member without enough copies is selected.
        (20, 2, 5, False),  # Field checks individual holders and backpack.
        (20, 2, 4, True),  # Party and backpack can satisfy the count together.
        (34, 1, 0, None),  # Uses the selection left by the failed check.
        (20, 1, 0, False),
        (20, 1, 1, True),  # Now only the second member can satisfy this.
        (34, 1, 4, None),  # Party pockets are cleared before the backpack.
        (20, 1, 0, False),
        (20, 1, 3, True),
    ]):
        items = card(op, count, scope, items) if expected is None else pocket(op, count, scope, expected, items)

    lost_skills = next_message("技能を全員から1枚ずつ失いました。")
    lost_skills = card(35, 1, 2, pocket(21, 1, 2, True, pocket(21, 2, 1, False, lost_skills)))
    write_next_area(folder, next_node(0), [
        next_menu("召喚獣を配る", party_beast, 100),
        next_menu("技能を伝授する", skill, 245),
        next_menu("戦って称号を調べる", next_node(2, payload=b"\1"), 390),
        next_menu("宿に戻る", next_node(3, payload=b"\0"), 535),
        next_menu("アイテムの所持範囲を調べる", items, 100),
        next_menu("技能を失う", lost_skills, 245),
    ])

    mark = "範囲確認の印"
    finish = next_node(3, payload=b"\0")

    def check_enemy(continuation, failure, *, after_failure=()):
        return branch(70, b"\2\0", True, continuation, failure, after_failure=after_failure)

    def change_mark(op, scope, continuation):
        value = 2 if op == 32 else 0  # Signed compact representation of 1 or 0.
        return next_node(op, children=[continuation], payload=next_text(mark) + bytes([value, scope, 0]))

    def report_mark(scope, present, found, missing, continuation):
        return branch(25, next_text(mark) + bytes([0, scope, 0]), present,
                      next_message(found, continuation), missing, after_failure=(continuation,))

    cleanup = change_mark(39, 2, finish)
    after_remove = report_mark(1, False, "全体から剥奪後、味方に称号なし。",
                               "全体から剥奪後も、味方に称号あり。", cleanup)
    removed = check_enemy(report_mark(0, False, "全体から剥奪後、敵に称号なし。",
                                      "全体から剥奪後も、敵に称号あり。", after_remove),
                          "剥奪後の敵を選べませんでした。", after_failure=(after_remove,))
    remove = change_mark(39, 5, removed)
    control = change_mark(32, 2, report_mark(2, True, "味方全員に直接付与すると、全員に称号あり。",
                                           "味方全員に直接付与しても、全員には称号なし。", remove))
    enemy_mark = check_enemy(report_mark(0, True, "全体に付与後、敵に称号あり。",
                                         "全体に付与後、敵に称号なし。", control),
                             "付与後の敵を選べませんでした。", after_failure=(control,))
    some_party = report_mark(1, True, "全体に付与後、一部の味方に称号あり。",
                             "全体に付与後、味方に称号なし。", enemy_mark)
    all_party = next_message("全体に付与後、味方全員に称号あり。", enemy_mark)
    grant = change_mark(32, 5, next_node(25, children=[
        next_node(0, "○", [all_party]), next_node(0, "×", [some_party]),
    ], payload=next_text(mark) + b"\0\2\0"))
    package = (number(7) + next_text("称号判定") + b"\1\1"
               + number(0x07000001) + next_node(0, "Start", [grant]))
    (folder / "Package1.wid").write_bytes(package)
    check_coupons = next_node(54, payload=b"\1")

    def check_beast(scope, expected, continuation, failure):
        return branch(23, bytes([1, 1, scope]), expected, continuation, failure,
                      after_failure=(check_coupons,))

    checked = next_message("敵の召喚獣の付与・所持・喪失を確認しました。", check_coupons)
    lost = check_beast(0, False, checked, "フィールド全体から除いても、敵に召喚獣が残っています。")
    # Re-select a party member first. The field branch must select the enemy before the selected loss check.
    field = coupon("＿１", 1, True, check_beast(5, True,
        check_beast(0, True, card(37, 0, 5, lost), "フィールド判定で敵が選ばれませんでした。"),
        "フィールド全体で敵の召喚獣を見つけられませんでした。"))
    enemy_beast = card(30, 1, 0, check_beast(0, True, field, "選んだ敵に召喚獣を付与できませんでした。"))
    opening = card(37, 0, 4, check_enemy(
        enemy_beast, "召喚獣確認用の敵を選べませんでした。", after_failure=(check_coupons,),
    ))
    trigger = number(0x07000001) + next_node(0, "Start", [opening]) + b"\1\5\0\0"
    enemy = b"\1" + number(0) + number(1) + b"\0" + number(100) + number(250) + number(100) + b"\0"
    (folder / "Battle1.wid").write_bytes(b"\xff\7" + next_text("称号の確認") + b"\1\1"
                                        + trigger + b"\1\1" + enemy + next_text(""))
    cast = (b"\x80\7\2" + number(0) + next_text("番兵") + b"\1"
            + bytes(2) + b"\2" + next_text("TEXT\r\n確認用の番兵。")
            + bytes([100, 100, 0, 0, 19, 0, 0]) + bytes([6] * 6)
            + bytes(5) + bytes([1, 20]) + bytes(17))
    (folder / "Mate1.wid").write_bytes(cast)
    return folder / "Summary.wsm"


def check_pocket_rewards_fixture(folder):
    summary = write_pocket_rewards_fixture(folder)
    start = dict(command="start", path=str(summary), party_size=2, member_levels=[2, 2],
                 inn_path=str(folder.parent / "pocket-rewards.json"))
    def click(index):
        return dict(command="click", id=index)

    (_, beast, beast_area, party_skill, first, second, skills, skill_area,
     lost_skills, after_loss, items, after_items, enemy_beast, *battle) = engine_requests(
        start, click(0), CHOOSE, click(1), CHOOSE, dict(CHOOSE, id=0), dict(CHOOSE, id=1),
        CHOOSE, click(5), CHOOSE, click(4), CHOOSE, click(2), *([CHOOSE] * 6),
    )
    assert beast["message"] == "先頭の召喚獣を失い、もう一人と荷物袋には残りました。"
    assert not beast_area["skill_members"][0].get("beasts")
    assert beast_area["skill_members"][1]["beasts"]
    assert beast["backpack"] == [{"kind": "beast", "id": 1, "name": "番犬", "quantity": 1}]
    assert party_skill["message"] == "全員指定で配布しました。全員の技能欄にあります。"
    assert first["phase"] == second["phase"] == "skill_learning"
    assert all(len(member["skills"]) == 2 for member in skill_area["skill_members"])
    assert skills["message"] == "荷物袋を指定して、さらに2枚配布しました。"
    assert skills["backpack"] == beast["backpack"]
    assert lost_skills["message"] == "技能を全員から1枚ずつ失いました。"
    assert all(len(member["skills"]) == 1 for member in after_loss["skill_members"])
    assert items["message"] == "アイテムの判定と喪失の順序を確認しました。"
    bag_beast, bag_item = items["backpack"]
    assert [bag_beast] == beast["backpack"]
    assert (bag_item["kind"], bag_item["name"], bag_item["quantity"]) == ("item", "範囲確認のカード", 1)
    assert all(not member.get("items") for member in after_items["skill_members"])
    assert enemy_beast["message"] == "敵の召喚獣の付与・所持・喪失を確認しました。"
    assert [step["message"] for step in battle[:-1]] == [
        "全体に付与後、味方に称号なし。",
        "全体に付与後、敵に称号なし。",
        "味方全員に直接付与すると、全員に称号あり。",
        "全体から剥奪後、敵に称号なし。",
        "全体から剥奪後も、味方に称号あり。",
    ]
    assert battle[-1]["finished"]


def write_card_records_fixture(folder):
    write_summary(folder, 70000, "召喚効果のあるアイテム、召喚獣のキーコード、情報カードを確認します。")
    beast = beast_wid(folder.name, "小さな守り手", "回復を行う召喚獣。", "守り手の印")
    summon = bytes([8, 8, 4, 0, 0, 0, 0]) + number(1) + beast
    (folder / "Beast1.wid").write_bytes(beast)
    item = (b"\x80\7\3" + number(0) + next_text("召喚の鈴") + b"\1"
            + next_text("守り手を召喚する鈴。")
            + bytes([0, 2, 0, 0, 1, 4, 2, 0, 0, 1]) + summon + bytes(5)
            + b"\1" + next_text("鈴の印") + bytes(2)
            + next_text(folder.name) + next_text("令和版CardWirth") + b"\0\0\3\3" + bytes(4))
    (folder / "Item1.wid").write_bytes(item)
    (folder / "Info1.wid").write_bytes(
        b"\x80\7\4" + number(0) + next_text("調査メモ") + b"\1" + next_text("入口に鈴がある。")
    )

    def branch(op, payload, found, missing):
        return next_node(op, children=[next_message(found, name="○"), next_message(missing, name="×")],
                         payload=payload)

    def keycode(category, key, found, missing):
        return branch(71, bytes([2, category]) + next_text(key), found, missing)

    info = branch(22, b"\1", "調査メモがあります。", "調査メモはありません。")
    receive_item = next_node(27, children=[
        keycode(2, "鈴の印", "鈴を受け取りました。", "鈴が見つかりません。")
    ], payload=b"\1\1\6")
    receive_beast = next_node(30, children=[
        keycode(3, "守り手の印", "召喚獣の印が見つかりました。", "召喚獣の印が見つかりません。")
    ], payload=b"\1\1\6")
    menus = [
        next_menu("鈴を受け取る", receive_item, 60),
        next_menu("召喚獣を受け取る", receive_beast, 160),
        next_menu("メモを読む", next_node(29, children=[info], payload=b"\1"), 260),
        next_menu("メモを捨てる", next_node(36, children=[info], payload=b"\1"), 365),
        next_menu("メモを探す", info, 470),
        next_menu("宿に戻る", next_node(3, payload=b"\0"), 565),
    ]
    write_next_area(folder, next_node(0), menus)
    return folder / "Summary.wsm"


def check_card_records_fixture(folder):
    summary = write_card_records_fixture(folder)
    start = dict(command="start", path=str(summary), inn_path=str(folder.parent / "records.json"),
                 party_size=2)

    def click(card):
        return dict(command="click", id=card)

    _, item, _, beast, _, info, _, repeated, _, removed, _, acquired, _, ended = engine_requests(
        start, click(0), CHOOSE, click(1), CHOOSE, click(2), CHOOSE, click(2), CHOOSE,
        click(3), CHOOSE, click(2), CHOOSE, click(5),
    )
    assert item["message"] == "鈴を受け取りました。"
    assert [card["name"] for card in item["backpack"]] == ["召喚の鈴"]
    assert beast["message"] == "召喚獣の印が見つかりました。"
    assert [card["name"] for card in beast["backpack"]] == ["召喚の鈴", "小さな守り手"]
    assert info["message"] == "調査メモがあります。"
    assert info["info_cards"] == repeated["info_cards"] == acquired["info_cards"] == [
        {"id": 1, "name": "調査メモ", "description": "入口に鈴がある。"}
    ]
    assert removed["message"] == "調査メモはありません。" and removed["info_cards"] == []
    assert ended["inn_saved"] and "info_cards" not in ended
    loaded, absent = engine_requests(start, click(4))
    assert loaded["backpack"] == beast["backpack"]
    assert absent["message"] == "調査メモはありません。" and "info_cards" not in absent

    invalid = folder / "Item1.wid"
    invalid.write_bytes(invalid.read_bytes().split(b"\x80\7\6")[0] + b"\x80\7\6")
    _, rejected = engine_replies(dict(command="start", path=str(summary), party_size=2), click(0))
    assert "Item1.wid" in rejected["error"] and "truncated" in rejected["error"]


def write_stamp_fixture(folder):
    write_summary(folder, 70000, "登場人物の顔と終了済み印を確認します。")
    mark = next_text(f"{folder.name}・調査記録")

    def stamp_branch(title, found, missing):
        return next_node(57, children=[next_message(found, name="○"),
                                       next_message(missing, name="×")], payload=title)

    def portrait(target, message, *children, name=""):
        return next_node(6, name, children, b"\1" + next_text(target) + next_text(message))

    random = portrait("??Random", "#Iが声をかけました。#Mさん！")
    other = portrait("??Unselected", "#Iです。#Mさん、こんにちは。", random)
    selected = portrait("??Selected", "#Iです。", other, name="○")
    speakers = next_node(12, children=[selected, next_node(0, "×")], payload=b"\0\0")
    branch = stamp_branch(mark, "調査記録に済印があります。", "調査記録に済印はありません。")
    menus = [
        next_menu("話す", speakers, 60),
        next_menu("調査記録に印を付ける", next_node(58, children=[branch], payload=mark), 160),
        next_menu("調査記録の印を消す", next_node(59, children=[branch], payload=mark), 260),
        next_menu("このシナリオの印を見る", stamp_branch(next_text(folder.name),
                  "このシナリオに済印があります。", "このシナリオに済印はありません。"), 365),
        next_menu("済印を付けて終了", next_node(3, payload=b"\1"), 470),
        next_menu("済印を付けずに終了", next_node(3, payload=b"\0"), 565),
    ]
    write_next_area(folder, next_node(0), menus)
    return folder / "Summary.wsm"


def check_stamp_fixture(folder):
    summary = write_stamp_fixture(folder)
    inn = folder.parent / "stamps.json"
    start = dict(command="start", path=str(summary), inn_path=str(inn), party_size=2,
                 member_names=["リナ", "レン"])

    def click(id):
        return dict(command="click", id=id)

    assert engine_requests(start, click(5))[-1]["inn_saved"]
    assert "completion_stamps" not in json.loads(inn.read_text(encoding="utf-8"))
    replies = engine_requests(start, click(0), CHOOSE, CHOOSE, CHOOSE, CHOOSE)
    assert [(reply["speaker_slot"], reply["spans"][0]["text"]) for reply in replies[2:4]] == [
        (0, "リナです。"), (1, "レンです。リナさん、こんにちは。"),
    ]
    random_name = start["member_names"][replies[4]["speaker_slot"]]
    assert replies[4]["spans"][0]["text"] == f"{random_name}が声をかけました。リナさん！"
    replies = engine_requests(start, click(1), CHOOSE, click(2), CHOOSE,
                              click(1), CHOOSE, click(4))
    assert replies[1]["message"] == "調査記録に済印があります。"
    assert replies[3]["message"] == "調査記録に済印はありません。"
    assert replies[-1]["inn_saved"]
    assert set(json.loads(inn.read_bytes())["completion_stamps"]) == {
        folder.name, f"{folder.name}・調査記録",
    }
    assert engine_requests(start, click(3))[-1]["message"] == "このシナリオに済印があります。"
    assert engine_requests(start, click(2), CHOOSE, click(5))[-1]["inn_saved"]
    assert json.loads(inn.read_bytes())["completion_stamps"] == [folder.name]


def write_turn_fixture(folder, *, deep_tree=False):
    write_summary(folder, 70000, "アイテムの回収と時限称号を確認します。")
    write_test_item(folder, "回収確認の木札", "回収テスト用のアイテム。")
    limited = next_text("：回収確認・2ターン")
    unlimited = next_text("；回収確認・期限なし")

    def branch(opcode, payload, expected, continuation):
        correct = "○" if expected else "×"
        wrong = "×" if expected else "○"
        return next_node(opcode, children=[next_message("予期しない分岐", name=wrong),
                                          next_node(64, correct, [continuation])], payload=payload)

    def has_coupon(coupon, expected, continuation):
        return branch(25, coupon + b"\0\2\0", expected, continuation)

    end = next_node(3, payload=b"\0")
    done = next_message("2ターンの称号が消え、期限なしの称号は残りました。", end)
    after_two = has_coupon(limited, False, has_coupon(unlimited, True, done))
    after_one = next_message("1ターン後、2ターンの称号は残っています。",
                             next_node(45, children=[after_two]))
    tick = next_node(45, children=[has_coupon(limited, True, after_one)])
    grant_unlimited = next_node(32, children=[tick], payload=unlimited + b"\0\2\0")
    grant_limited = next_node(32, children=[grant_unlimited], payload=limited + b"\4\2\0")
    empty = branch(20, b"\1\1\4", False,
                   next_message("残りの木札をすべて回収しました。", grant_limited))
    remove_all = next_node(34, children=[empty], payload=b"\1\0\4")
    one_left = branch(20, b"\1\1\4", True,
                      next_message("木札を1枚回収し、残りは1枚です。", remove_all))
    partial = branch(20, b"\1\2\4", False, one_left)
    remove_one = next_node(34, children=[partial], payload=b"\1\1\4")
    opening = next_node(27, children=[remove_one], payload=b"\1\2\6")
    if deep_tree:
        # Exercise a tree as deep as Ichirizuka Package39.wid in the engine test.
        for _ in range(86):
            opening = next_node(64, children=[opening])
    write_next_area(folder, next_message("木札の回収と時限称号を確認します。", opening))
    return folder / "Summary.wsm"


def check_turn_fixture(folder):
    for depth in ("normal", "deep"):
        case = folder / depth
        summary = write_turn_fixture(case, deep_tree=(depth == "deep"))
        start = {"command": "start", "path": str(summary), "inn_path": str(case / "inn.json"),
                 "party_size": 1}
        *messages, returned = engine_requests(start, *([CHOOSE] * 5))
        assert [reply["message"] for reply in messages] == [
            "木札の回収と時限称号を確認します。",
            "木札を1枚回収し、残りは1枚です。", "残りの木札をすべて回収しました。",
            "1ターン後、2ターンの称号は残っています。", "2ターンの称号が消え、期限なしの称号は残りました。",
        ]
        assert returned["inn_saved"] and returned["backpack"] == []


def write_background_recovery_fixture(folder):
    write_summary(folder, 70000, "背景の重なりと生命力の回復を確認します。")

    for name, width, height, color in [
        ("Blue.bmp", 632, 420, b"\x6e\x40\x20"), ("Orange.bmp", 124, 32, b"\x28\xa0\xeb"),
    ]:
        pixels = color * (width * height)
        header = struct.pack("<2sIHHI", b"BM", 54 + len(pixels), 0, 0, 54)
        info = struct.pack("<IiiHHIIiiII", 40, width, height, 1, 24, 0, len(pixels), 0, 0, 0, 0)
        (folder / name).write_bytes(header + info + pixels)

    def cell(x, y, width, height, body):
        return struct.pack("<iiii", x, y, 70000 + width, height) + body + b"\0\0\0"

    def background(continuation, *cells):
        return next_node(8, children=[continuation], payload=compact(len(cells)) + b"".join(cells))

    blue = cell(0, 0, 632, 420, bytes(4) + next_text("Blue.bmp"))
    orange = cell(480, 12, 124, 32, bytes(4) + next_text("Orange.bmp"))
    gradient = cell(16, 10, 300, 34, b"\3\0\0\1" + bytes((160, 48, 128, 255, 16, 66, 22, 255)))
    title = cell(24, 12, 280, 30, b"\2\0\0" + next_text("背景セル確認")
                 + next_text("MS Gothic") + b"\x18\xff\xff\xff\xff\0\xc8\1\0\0\0")

    def effect(motion, continuation):
        return next_node(11, children=[continuation], payload=b"\0\2\4\2\0\0\0\1" + motion)

    end = next_node(3, payload=b"\0")
    healthy = next_node(47, children=[next_message("生命力が全回復しました。", end, name="○"),
                                      next_message("回復後も負傷しています。", name="×")], payload=b"\4\2")
    heal = effect(b"\0\x08\x07\0\0\0\0\0\2" + number(0), healthy)
    injured = next_node(47, children=[next_message("負傷しました。", heal, name="×"),
                                      next_message("生命力が減っていません。", name="○")], payload=b"\4\2")
    damage = effect(b"\0\x08\x07\0\0\0\0\1\1" + number(10), injured)
    overlay = background(next_message("紫から緑の帯と白い文字を表示しました。", damage), gradient, title)
    layers = background(next_message("青い背景にオレンジの四角を重ねました。", overlay), blue, orange)
    write_next_area(folder, next_message("背景と回復を確認します。", layers))
    return folder / "Summary.wsm"


def check_background_recovery_fixture(folder):
    summary = write_background_recovery_fixture(folder)
    opening, images, overlay, injured, healed, returned = engine_requests(
        {"command": "start", "path": str(summary), "party_size": 2}, *([CHOOSE] * 5),
    )
    assert opening["background"]["image_path"] == "Black.bmp"
    assert [layer["image_path"] for layer in images["background_layers"]] == ["Blue.bmp", "Orange.bmp"]
    old, square, color, text = overlay["background_layers"]
    assert [old, square] == images["background_layers"]
    assert (color["kind"], color["gradient"], color["rgba"], color["end_rgba"]) == (
        "color", 1, [128, 48, 160, 255], [22, 66, 16, 255],
    )
    assert (text["kind"], text["text"], text["font_size"]) == ("text", "背景セル確認", 24)
    assert injured["message"] == "負傷しました。"
    assert healed["message"] == "生命力が全回復しました。"
    assert returned["finished"]


def check_step_changes(directory):
    step = next_text("進み具合")
    changes = [(41, 2), (41, 2), (42, 1), (42, 0), (42, 0)]
    for kind in (1, 2):
        folder = directory / str(kind)
        labels = b"".join(map(next_text, ("開始", "途中", "完了"))) if kind == 1 else b""
        write_summary(folder, 70000, "ステップ増減を確認します。",
                      next_steps=(step + bytes([kind, 3]) + labels + b"\1",))
        summary = folder / "Summary.wsm"
        opening = next_message("完了")
        for opcode, expected in reversed(changes):
            branches = [next_message(str(expected), opening, name=str(expected)),
                        next_message("予期しない値", name="Default")]
            branch = next_node(17, children=branches, payload=step)
            opening = next_node(opcode, children=[branch], payload=step)
        # Reboot continues when an increment/decrement references an absent step.
        for opcode in (41, 42):
            opening = next_node(opcode, children=[opening], payload=next_text("未定義"))
        write_next_area(folder, opening)
        replies = engine_requests({"command": "start", "path": str(summary), "party_size": 2},
                                  *([CHOOSE] * len(changes)))
        assert [reply["message"] for reply in replies] == [str(n) for _, n in changes] + ["完了"]


def check_step_substitution(folder):
    source, destination, member = map(next_text, ("元", "先", "メンバー番号"))
    selected = next_text("??SelectedPlayer")
    labels = b"".join(map(next_text, ("開始", "途中", "完了")))
    steps = (source + b"\2\5\4", destination + b"\1\3" + labels + b"\0",
             member + b"\2\7\1")
    write_summary(folder, 70000, "ステップ代入を確認します。", next_steps=steps)
    summary = folder / "Summary.wsm"

    def assign_and_branch(src, dest, outcomes, name=""):
        branch = next_node(17, payload=dest, children=outcomes)
        return next_node(66, name, [branch], src + dest)

    original = next_node(17, name="2", payload=source, children=[
        next_message("コピーと上限を確認", name="4"),
    ])
    copy = assign_and_branch(source, destination, [original])
    selected_copy = assign_and_branch(selected, member, [
        next_message("選択中の番号を確認", copy, name="2"),
    ], name="○")
    select_second = next_node(25, "確認", [selected_copy], next_text("＿２") + b"\0\1\0")
    write_next_area(folder, assign_and_branch(selected, member, [
        next_message("選択なし", select_second, name="0"),
    ]))
    replies = engine_requests({"command": "start", "path": str(summary), "party_size": 2},
                              CHOOSE, CHOOSE)
    assert [reply["message"] for reply in replies] == [
        "選択なし", "選択中の番号を確認", "コピーと上限を確認",
    ]


def write_step_ability_time_fixture(folder):
    numeric, labeled = map(next_text, ("数値", "段階"))
    labels = b"".join(map(next_text, ("初", "中", "終")))
    steps = (numeric + b"\2\5\0", labeled + b"\1\3" + labels + b"\0")
    write_summary(folder, 70000, "ランダム値の代入、眠り時の能力判定、時間経過による全滅を確認します。",
                  next_steps=steps)
    summary = folder / "Summary.wsm"

    def random_step(step, continuation):
        return next_node(66, children=[continuation], payload=next_text("??Random") + step)

    def effect(motion, continuation):
        return next_node(
            11, children=[continuation], payload=b"\0\2\4\2\0\0\1\1" + motion,
        )

    def ability(target, success, failure):
        return next_node(13, children=[success, failure], payload=bytes([2, target, 2, 4]))

    sleep = bytes([3, 8, 7, 0, 0, 0, 0, 0]) + number(3)
    reset = bytes([3, 8, 7, 0, 0, 0, 0, 5]) + number(0)
    # Clear sleep after the check so the other menu entries start from the same state.
    inclusive = ability(
        4, next_message("眠りを含む判定に #m が成功しました。", effect(reset, next_node(0)), name="○"),
        next_message("眠りを含む判定は失敗しました。", effect(reset, next_node(0)), name="×"),
    )
    ordinary = ability(
        1, next_message("予期しない成功です。", name="○"),
        next_message("全員眠っているので通常の判定は失敗しました。", inclusive, name="×"),
    )

    poison = bytes([1, 8, 7, 0, 0, 0, 0, 2, 1]) + number(40)
    tick = next_message("全滅しなかった場合だけ表示されます。")
    for _ in range(8):
        tick = next_node(45, children=[tick])
    poisoned = effect(poison, tick)
    poisoned = next_node(31, children=[poisoned], payload=b"\1")
    confirm_field = next_message("中毒の時間経過で全滅を確認します。", poisoned)
    write_next_area(folder, next_message("確認するカードを選んでください。"), [
        next_menu("ランダム代入", random_step(numeric, random_step(
            labeled, next_message("数値 $数値$ ・段階 $段階$"),
        )), 100),
        next_menu("眠りと判定", effect(sleep, ordinary), 235),
        next_menu("探索で時間経過", confirm_field, 365),
        next_menu("戦闘で時間経過", next_node(2, payload=b"\1"), 500),
    ])

    def triggered(ignition, action):
        return (number(0x07000001) + next_node(0, "Start", [action])
                + b"\1" + compact(ignition) + b"\0\0")

    events = triggered(5, poisoned) + triggered(3, next_message("敗北イベントに進みました。"))
    enemy = b"\1" + number(0) + number(1) + b"\0" + number(100) + number(250) + number(100) + b"\0"
    battle = (b"\xff\7" + next_text("中毒の確認") + b"\1\2" + events
              + b"\1\1" + enemy + next_text(""))
    (folder / "Battle1.wid").write_bytes(battle)
    cast = (b"\x80\7\2" + number(0) + next_text("番兵") + b"\1"
            + bytes(2) + b"\1" + next_text("TEXT\r\n時間経過の確認用。")
            + bytes([100, 100, 0, 0, 19, 0, 0]) + bytes([6] * 6)
            + bytes(5) + bytes([1, 20, 0, 0, 0]) + bytes(13) + b"\0" + number(0))
    (folder / "Mate1.wid").write_bytes(cast)
    return summary


def check_step_ability_time_fixture(folder):
    summary = write_step_ability_time_fixture(folder)
    inn = folder.parent / "inn.json"
    before = json.dumps({
        "format": "reiwa-cardwirth-inn", "version": 6,
        "party": {"money": 0, "backpack": [], "members": [
            {"name": name, "level": 2, "coupons": {},
             "aptitudes": {"physical": [6, 10, 6, 6, 6, 6], "mental": [0, 2, 0, 0, 0]}}
            for name in ("ナギ", "ソラ")
        ]},
    }).encode()
    inn.write_bytes(before)
    start = {"command": "start", "path": str(summary), "inn_path": str(inn)}

    def click(card_id):
        return {"command": "click", "id": card_id}

    replies = engine_requests(start, CHOOSE, click(0), CHOOSE, click(1), CHOOSE, CHOOSE,
                              click(2), CHOOSE)
    assert replies[2]["message"] in {
        f"数値 {number} ・段階 {label}" for number in range(5) for label in ("初", "中", "終")
    }
    assert replies[4]["message"] == "全員眠っているので通常の判定は失敗しました。"
    assert replies[5]["spans"][0]["text"] in (
        "眠りを含む判定に ナギ が成功しました。",
        "眠りを含む判定に ソラ が成功しました。",
        "眠りを含む判定は失敗しました。",
    )
    assert replies[-1]["phase"] == "game_over" and replies[-1]["finished"]
    assert inn.read_bytes() == before

    defeat, ended = engine_requests(start, CHOOSE, click(3), CHOOSE)[-2:]
    assert defeat["message"] == "敗北イベントに進みました。"
    assert ended["phase"] == "battle_defeat" and ended["finished"]
    assert inn.read_bytes() == before


def check_status_branches(folder):
    write_summary(folder, 70000, "状態分岐を確認します。")

    def branch(status, scope, expected, label, continuation=None):
        chosen = "○" if expected else "×"
        other = "×" if expected else "○"
        children = () if continuation is None else (continuation,)
        return next_node(47, payload=bytes([status, scope]), children=[
            next_message("予期しない結果", name=other),
            next_message(label, *children, name=chosen),
        ])

    checks = [
        (2, 0, True, "未選択時は行動可能な二人目"),
        (5, 0, True, "二人目は軽傷"),
        (3, 1, True, "非生存の一人目を選択"),
        (1, 0, True, "一人目は行動不可"),
        (3, 2, False, "全員が非生存ではない"),
        (0, 0, True, "全員判定で不一致の二人目を選択"),
        (7, 0, False, "二人目は意識不明ではない"),
    ]
    opening = None
    for status, scope, expected, label in reversed(checks):
        opening = branch(status, scope, expected, label, opening)

    # At least 17 damage (17d10) downs level 1, while even 170 leaves level 30 lightly injured.
    damage = bytes([0, 8, 4, 0, 0, 0, 0, 1, 1]) + number(85)
    trap = next_node(11, children=[opening], payload=bytes([0, 2, 4, 2, 0, 0, 0, 1]) + damage)
    write_next_area(folder, branch(4, 2, True, "全員が健康", trap))
    replies = engine_requests({
        "command": "start", "path": str(folder / "Summary.wsm"),
        "party_size": 2, "member_levels": [1, 30],
    }, *([CHOOSE] * len(checks)))
    assert [reply["message"] for reply in replies] == ["全員が健康"] + [check[3] for check in checks]


def write_ailments_fixture(folder):
    write_summary(folder, 70000, "麻痺、精神状態、魔法による状態異常の付与と解除を確認します。")
    failure = next_message("予期しない分岐です。")

    def check(conditions, continuation):
        for condition, expected in reversed(conditions):
            yes, no = (continuation, failure) if expected else (failure, continuation)
            continuation = next_node(47, children=[
                next_node(0, "○", [yes]), next_node(0, "×", [no]),
            ], payload=bytes([condition, 0]))
        return continuation

    def motion(kind, action, value, mode=b""):
        return bytes([kind, 8, 7, 0, 0, 0, 0, action]) + mode + number(value)

    def effect(motions, continuation):
        return next_node(11, children=[continuation],
                         payload=bytes([0, 0, 4, 2, 0, 0, 1, len(motions)]) + b"".join(motions))

    def select_first(continuation):
        return next_node(25, children=[next_node(0, "○", [continuation]), next_node(0, "×", [failure])],
                         payload=next_text("＿１") + b"\0\1\0")

    cured = check([(11, False), (0, True)], next_message("麻痺が解除されました。"))
    cure = effect([motion(1, 1, 0, b"\2")], cured)
    paralyzed = check([(11, True), (3, True), (7, False)],
                      next_message("麻痺で行動できなくなりました。", cure))
    paralyze = effect([motion(1, 0, 3, b"\1")], paralyzed)

    awake = check([(9, False), (0, True)], next_message("ダメージで目が覚めました。"))
    damage = effect([motion(0, 1, 1, b"\1")], awake)
    sleeping = check([(9, True), (12, False), (1, True), (2, True)],
                     next_message("混乱から眠りに変わりました。", damage))
    sleep = effect([motion(3, 0, 3)], sleeping)
    confused = check([(12, True), (0, True)], next_message("混乱しました。", sleep))
    confuse = effect([motion(3, 1, 3)], confused)

    expired = check([(10, False), (16, False), (18, False), (0, True)],
                    next_message("時間経過で沈黙と魔法無効が解除されました。"))
    tick = next_node(45, children=[expired])
    remaining = check([(10, False), (16, True), (18, True), (0, True)],
                      next_message("呪縛だけ解除されました。", tick))
    release = effect([motion(4, 1, 0)], remaining)
    afflicted = check([(10, True), (16, True), (18, True), (1, True), (2, True)],
                      next_message("呪縛・沈黙・魔法無効が有効です。", release))
    magic = effect([motion(4, action, 1) for action in (0, 2, 6)], afflicted)

    write_next_area(folder, next_message("左の冒険者で状態異常を確認します。"), [
        next_menu("麻痺と治療", select_first(paralyze), 80),
        next_menu("混乱と眠り", select_first(confuse), 260),
        next_menu("呪縛と沈黙", select_first(magic), 440),
        next_menu("宿に戻る", next_node(3, payload=b"\0"), 530),
    ])
    return folder / "Summary.wsm"


def check_ailments_fixture(folder):
    summary = write_ailments_fixture(folder)
    replies = engine_requests(
        {"command": "start", "path": str(summary), "party_size": 2}, CHOOSE,
        dict(command="click", id=0), CHOOSE, CHOOSE,
        dict(command="click", id=1), CHOOSE, CHOOSE, CHOOSE,
        dict(command="click", id=2), CHOOSE, CHOOSE, CHOOSE, dict(command="click", id=3),
    )
    paralysis, cured, _, confusion, sleep, awake, _, bound, released, expired, _, end = replies[2:]
    assert [reply["message"] for reply in (paralysis, cured, confusion, sleep, awake, bound, released, expired)] == [
        "麻痺で行動できなくなりました。", "麻痺が解除されました。", "混乱しました。",
        "混乱から眠りに変わりました。", "ダメージで目が覚めました。", "呪縛・沈黙・魔法無効が有効です。",
        "呪縛だけ解除されました。", "時間経過で沈黙と魔法無効が解除されました。",
    ]
    assert end["finished"]


def write_enhancements_fixture(folder):
    write_summary(folder, 70000, "行動力・回避力・抵抗力の修正を左の冒険者で確認します。")
    failure = next_message("予期しない分岐です。")

    def check(status, expected, continuation):
        yes, no = (continuation, failure) if expected else (failure, continuation)
        return next_node(47, children=[next_node(0, "○", [yes]), next_node(0, "×", [no])],
                         payload=bytes([status, 0]))

    def effect(motion, continuation, *, check_type=2):
        return next_node(11, children=[continuation],
                         payload=bytes([0, 0, 4, check_type, 0, 0, 1, 1]) + motion)

    def motion(kind, subtype, properties):
        return bytes([kind, 8, 7, 0, 0, 0, 0, subtype]) + properties

    def enhance(kind, value, turns, continuation):
        return effect(motion(5, kind, struct.pack("<iI", value, turns)), continuation)

    def select_first(continuation):
        return next_node(25, children=[next_node(0, "○", [continuation]), next_node(0, "×", [failure])],
                         payload=next_text("＿１") + b"\0\1\0")

    expired = check(23, False, next_message("時間経過で行動力低下が解除されました。"))
    lower = check(19, False, check(23, True, next_message(
        "行動力の上昇を低下で上書きしました。", next_node(45, children=[expired]),
    )))
    action = enhance(0, 5, 3, check(19, True, next_message(
        "行動力が上昇しました。", enhance(0, -5, 1, lower),
    )))

    poison = motion(1, 2, b"\1" + number(3))
    cure = motion(1, 3, b"\2" + number(0))

    def test_defense(kind, up, down, name, blocked):
        applied = check(down, True, check(8, True, next_message(f"{name}が低下し、中毒になりました。",
                        effect(cure, enhance(kind, 0, 0, next_node(0))))))
        lowered = enhance(kind, -10, 5, effect(poison, applied, check_type=kind - 1))
        higher = check(up, True, check(8, False, next_message(blocked, lowered)))
        return enhance(kind, 10, 5, effect(poison, higher, check_type=kind - 1))

    avoidance = test_defense(1, 20, 24, "回避力", "回避力が上昇し、中毒を回避しました。")
    resistance = test_defense(2, 21, 25, "抵抗力", "抵抗力が上昇し、中毒に抵抗しました。")
    write_next_area(folder, next_message("左の冒険者で能力修正を確認します。"), [
        next_menu("行動力", select_first(action), 80),
        next_menu("回避力", select_first(avoidance), 260),
        next_menu("抵抗力", select_first(resistance), 440),
        next_menu("宿に戻る", next_node(3, payload=b"\0"), 530),
    ])
    return folder / "Summary.wsm"


def check_enhancements_fixture(folder):
    summary = write_enhancements_fixture(folder)
    replies = engine_requests(
        {"command": "start", "path": str(summary), "party_size": 2}, CHOOSE,
        dict(command="click", id=0), CHOOSE, CHOOSE, CHOOSE,
        dict(command="click", id=1), CHOOSE, CHOOSE,
        dict(command="click", id=2), CHOOSE, CHOOSE, dict(command="click", id=3),
    )
    messages = [reply["message"] for reply in replies[2:] if reply.get("phase") == "message"]
    assert messages == [
        "行動力が上昇しました。",
        "行動力の上昇を低下で上書きしました。",
        "時間経過で行動力低下が解除されました。",
        "回避力が上昇し、中毒を回避しました。",
        "回避力が低下し、中毒になりました。",
        "抵抗力が上昇し、中毒に抵抗しました。",
        "抵抗力が低下し、中毒になりました。",
    ], messages
    assert replies[-1]["finished"]


def write_effect_attributes_fixture(folder):
    write_summary(folder, 70000, "魔法無効、炎への耐性、冷気への弱点を確認します。")
    failure = next_message("予期しない分岐です。")

    def check(status, expected, continuation, *, scope=0):
        yes, no = (continuation, failure) if expected else (failure, continuation)
        return next_node(47, children=[next_node(0, "○", [yes]), next_node(0, "×", [no])],
                         payload=bytes([status, scope]))

    def effect(attribute, motions, continuation, *, scope=0):
        return next_node(11, children=[continuation],
                         payload=bytes([0, scope, attribute, 2, 0, 0, 1, len(motions)])
                         + b"".join(motions))

    def motion(kind, subtype, properties, *, element=0):
        return bytes([kind, 8, 7, 0, 0, 0, element, subtype]) + properties

    def select(coupon, continuation):
        return next_node(25, children=[next_node(0, "○", [continuation]), next_node(0, "×", [failure])],
                         payload=next_text(coupon) + b"\0\3\0")

    bind = motion(4, 0, number(5))
    unbind = motion(4, 1, number(0))
    antimagic = motion(4, 6, number(5))
    remove_antimagic = motion(4, 7, number(0))

    start_battle = next_node(2, payload=b"\1")
    ready = next_message("魔法無効中は魔法を防ぎ、魔法的物理は通りました。", start_battle)
    party = effect(4, [unbind, remove_antimagic], ready, scope=2)
    party = effect(2, [bind], check(10, True, party, scope=2), scope=2)
    for attribute in (3, 1):
        party = effect(attribute, [bind], check(10, False, party, scope=1), scope=2)
    party = effect(4, [antimagic], party, scope=2)
    exit_scenario = next_node(3, payload=b"\0")
    write_next_area(folder, next_message("効果の属性を順番に確認します。"), [
        next_menu("確認する", party, 250),
        next_menu("宿に戻る", exit_scenario, 430),
    ])

    ice_damage = motion(0, 1, b"\1" + number(1), element=6)
    weak = "冷気に弱い番兵"
    normal = "普通の番兵"
    done = next_message("冷気に弱い番兵だけが倒れました。", exit_scenario)
    damage = effect(4, [ice_damage], check(7, True, done))
    control = effect(4, [ice_damage], check(7, False, select(weak, damage)))
    elements_ok = next_message("番兵は炎の中毒を防ぎ、冷気の暴露は受けました。",
                               select(normal, control))
    fire_poison = motion(1, 2, b"\1" + number(3), element=5)
    ice_expose = motion(4, 4, number(5), element=6)
    elements = effect(4, [fire_poison, ice_expose],
                      check(8, False, check(17, True, elements_ok)))
    enemy_checks = effect(4, [bind], check(10, True, elements))
    for attribute in (3, 2, 1, 0):
        enemy_checks = effect(attribute, [bind], check(10, False, enemy_checks))
    opening = select(weak, enemy_checks)
    triggered = number(0x07000001) + next_node(0, "Start", [opening]) + b"\1\5\0\0"
    enemies = b"".join(
        compact(cast_id) + number(0) + number(1) + b"\0"
        + number(100) + number(x) + number(100) + b"\0"
        for cast_id, x in ((1, 170), (2, 340))
    )
    battle = (b"\xff\7" + next_text("属性の確認") + b"\1\1" + triggered
              + b"\1\2" + enemies + next_text("DefBattle.mid"))
    (folder / "Battle1.wid").write_bytes(battle)
    for cast_id, name, traits in [(1, weak, bytes([0x43, 2])), (2, normal, bytes(2))]:
        coupon = name.encode("cp932") + b"\0"
        cast = (b"\x80\7\2" + number(0) + next_text(name) + compact(cast_id) + traits
                + b"\1" + next_text("TEXT\r\n属性確認用の番兵。")
                + bytes([3, 3]) + bytes(5) + bytes([6] * 6) + bytes(23)
                + b"\1" + number(len(coupon)) + coupon + number(0))
        (folder / f"Mate{cast_id}.wid").write_bytes(cast)
    return folder / "Summary.wsm"


def check_effect_attributes_fixture(folder):
    summary = write_effect_attributes_fixture(folder)
    opening, _, magic, elements, weakness, finished = engine_requests(
        dict(command="start", path=str(summary), party_size=2, member_coupons=[[], []]), CHOOSE,
        dict(command="click", id=0), CHOOSE, CHOOSE, CHOOSE,
    )
    assert opening["phase"] == "message"
    assert magic["message"] == "魔法無効中は魔法を防ぎ、魔法的物理は通りました。", magic
    assert elements["message"] == "番兵は炎の中毒を防ぎ、冷気の暴露は受けました。", elements
    assert elements["battle"]["enemies"][0]["face_up_turns"] == 6
    assert weakness["message"] == "冷気に弱い番兵だけが倒れました。", weakness
    assert finished["finished"]


def check_rated_dialogue(folder):
    write_summary(folder, 70000, "称号で話者を選びます。")

    def dialogue(lines, continuation=None, *, name="", initial=0, weights=None, options=0):
        payload = b"\0" if weights is None else b"\3" + compact(len(weights) + 1)
        if weights is not None:
            for coupon, score in [("", initial), *weights]:
                signed = score * 2 if score >= 0 else -score * 2 - 1
                payload += next_text(coupon) + compact(signed)
        payload += compact(len(lines))
        for required, line in lines:
            payload += next_text(required) + next_text(line)
        payload += bytes([options])
        return next_node(40, name, payload=payload,
                         children=[] if continuation is None else [continuation])

    selected = dialogue([("", "選択中の話者")])
    empty = dialogue([("", "")], selected, weights=[("＿２", 5)], options=1)
    skipped = dialogue([("", "評価値が0以下なら表示しない")], empty,
                       initial=-1, weights=[("＿１", 1)], options=1)
    check_unchanged = dialogue([("", "選択が変わっていない")], skipped)
    rated = dialogue([("調査役\r\n＿２", "称号に応じたセリフ"), ("", "既定のセリフ")],
                     check_unchanged, name="○", initial=1,
                     weights=[("調査役", 5), ("＿１", 8), ("不向き", -5)])
    opening = next_node(25, children=[rated], payload=next_text("＿１") + b"\0\1\0")
    write_next_area(folder, opening)
    replies = engine_requests({
        "command": "start", "path": str(folder / "Summary.wsm"),
        "party_size": 2, "member_coupons": [["不向き"], ["調査役"]],
    }, CHOOSE, CHOOSE)
    assert all("message_layout" not in reply for reply in replies)
    assert [(reply["speaker_slot"], reply["message"]) for reply in replies] == [
        (1, "称号に応じたセリフ"), (0, "選択が変わっていない"), (1, "選択中の話者"),
    ]


def check_ordered_menu_movement_checkpoint(root):
    """Hidden cards move internally but are never sent to the presenter early."""
    from inn_management import inn_requests

    folder = root / "scenario"
    write_summary(folder, 70000, "Ordered NEXT card movement")
    summary = folder / "Summary.wsm"
    flag = next_text("show-hidden")
    summary.write_bytes(summary.read_bytes()[:-4] + b"\0\1" + flag + b"\0\0\0")

    def move(mode, dx, child):
        return next_node(77, children=[child],
                         payload=next_text("group") + bytes([mode, 1, 1])
                         + compact(dx * 2) + b"\0")

    def coords(cards):
        return {card["id"]: (card["x"], card["y"]) for card in cards}

    reveal = next_node(16, children=[next_message("Revealed")], payload=flag + b"\1")
    movement = move(0, 20, move(1, 30, next_message("Moved", move(0, 10, reveal))))
    red, blue = menu_test_bmp(0, 0, 255), menu_test_bmp(255, 0, 0)
    write_next_area(folder, next_message("Opening", movement), [
        next_menu("Visible", next_message("Visible click"), 100, group="group", image=red),
        next_menu("Hidden", next_message("Hidden click"), 250, group="group", flag="show-hidden"),
        next_menu("Static", next_message("Static click"), 400, image=blue),
    ], auto_arrange=False)
    inn_path = root / "inn.json"
    inn = inn_requests(inn_path)
    created = inn("inn_create", name="Movement verifier", initial_shared_money=0)["result"]
    inn("inn_add_member", revision=created["revision"], name="Verifier")["result"]
    request = dict(inn_path=str(inn_path), visual_playback=True)
    opened, moved, suspended = engine_requests(
        dict(command="start", path=str(summary), **request), CHOOSE, dict(command="suspend"))
    assert opened["message"] == "Opening"
    assert moved["message"] == "Moved" and moved["can_save"]
    assert suspended["phase"] == "suspended"
    assert coords(opened["scene_cards"]) == {0: (100, 140), 2: (400, 140)}
    steps = moved["visual_events"]
    assert [step["animation"] for step in steps] == ["slide", "flip"], steps
    for step, start, end in zip(steps, (100, 120), (120, 150)):
        assert step["cards"] == [{"id": 0, "from": {"x": start, "y": 140},
                                  "to": {"x": end, "y": 140}}]
        assert coords(step["scene"]["cards"]) == {0: (end, 140), 2: (400, 140)}
        assert [bytes(card["image"]) for card in step["scene"]["cards"]] == [red, blue]
    assert coords(moved["scene_cards"]) == {0: (150, 140), 2: (400, 140)}
    restored, revealed = engine_requests(dict(command="resume", **request), CHOOSE)
    assert restored["message"] == moved["message"]
    assert coords(restored["scene_cards"]) == coords(moved["scene_cards"])
    assert [bytes(card["image"]) for card in restored["scene_cards"]] == [red, blue]
    assert not restored.get("visual_events") and not restored.get("movements")
    assert revealed["message"] == "Revealed"
    assert coords(revealed["scene_cards"]) == {0: (160, 140), 1: (310, 140), 2: (400, 140)}

    legacy_path = root / "legacy.json"
    legacy = inn_requests(legacy_path)
    state = legacy("inn_create", name="Legacy verifier", initial_shared_money=0)["result"]
    legacy("inn_add_member", revision=state["revision"], name="Verifier")["result"]
    legacy_inn = dict(inn_path=str(legacy_path))
    _, moved, suspended = engine_requests(
        dict(command="start", path=str(summary), **legacy_inn), CHOOSE, dict(command="suspend"))
    assert "visual_events" not in moved and suspended["phase"] == "suspended"
    saved = legacy_path.read_bytes()
    restored, revealed = engine_requests(
        dict(command="resume", visual_playback=True, **legacy_inn), CHOOSE)
    assert restored["message"] == "Moved"
    assert not restored.get("visual_events") and not restored.get("movements")
    assert legacy_path.read_bytes() == saved
    future, = revealed["visual_events"]
    assert future["animation"] == "slide"
    assert future["cards"] == [{"id": 0, "from": {"x": 150, "y": 140},
                                "to": {"x": 160, "y": 140}}]
    assert coords(revealed["scene_cards"]) == {0: (160, 140), 1: (310, 140), 2: (400, 140)}


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        check_menu_embedded_images(Path(folder) / "menu-embedded-images")
        check_menu_visibility_with_missing_flag(Path(folder) / "menu-undefined-flag")
        check_unselected_coupon_retains_target(Path(folder) / "selected-coupon")
        check_dialogue_gray_colors(Path(folder) / "dialogue-colors")
        with tempfile.TemporaryDirectory() as progress:
            check_opt_in_progress_events(Path(progress) / "scenario")
        check_area_lookup_with_corrupt_wid(Path(folder) / "wid-lookup")
        check_return_without_area_zero(Path(folder) / "return-without-area-zero")
        check_flag_branches(Path(folder) / "flags")
        check_variable_comparison_fixture(Path(folder) / "variable-comparison")
        check_cast_and_background_fixture(Path(folder) / "cast-and-background")
        check_menu_controls_fixture(Path(folder) / "menu-controls")
        check_scene_assets_fixture(Path(folder) / "scene-assets")
        check_ordered_menu_movement_checkpoint(Path(folder) / "ordered-menu-checkpoint")
        check_item_overflow_probe(write_item_overflow_probe(Path(folder) / "item-overflow"))
        check_variable_fixture(Path(folder) / "variables")
        check_event_fixture(Path(folder) / "events")
        check_branch_fixture(Path(folder) / "branches")
        check_field_search_fixture(Path(folder) / "field-search")
        check_battle_card_search_fixture(Path(folder) / "battle-card-search")
        check_equipped_item_fixture(Path(folder) / "equipped-item")
        check_item_use_fixture(Path(folder) / "item-use")
        check_member_card_use_with_camp_locked(Path(folder) / "camp-locked-card-use")
        check_battle_item_fixture(Path(folder) / "battle-item")
        check_battle_item_fixture(Path(folder) / "battle-item-removal", remove_item=True)
        check_battle_fixture(Path(folder) / "battle")
        check_exploration_fixture(Path(folder) / "exploration")
        check_ability_fixture(Path(folder) / "ability")
        check_field_effect_fixture(Path(folder) / "field_effect")
        check_battle_hand_fixture(Path(folder) / "battle_hand")
        for ending in ("victory", "defeat", "no-defeat-event"):
            check_battle_round_fixture(Path(folder) / ending, ending)
        check_combat_victory(Path(folder) / "combat-victory")
        check_sleeping_enemy(Path(folder) / "sleeping-enemy")
        check_beast_backpack_fixture(Path(folder) / "beast-backpack")
        check_attachment_and_vanish_fixture(Path(folder) / "attachment-and-vanish")
        check_card_records_fixture(Path(folder) / "card-records")
        check_pocket_rewards_fixture(Path(folder) / "pocket-rewards")
        check_stamp_fixture(Path(folder) / "stamps")
        check_turn_fixture(Path(folder) / "turns")
        check_background_recovery_fixture(Path(folder) / "background-recovery")
        check_step_changes(Path(folder))
        check_step_substitution(Path(folder) / "substitution")
        check_step_ability_time_fixture(Path(folder) / "step-ability-time")
        check_status_branches(Path(folder) / "status")
        check_ailments_fixture(Path(folder) / "ailments")
        check_enhancements_fixture(Path(folder) / "enhancements")
        check_effect_attributes_fixture(Path(folder) / "effect-attributes")
        check_rated_dialogue(Path(folder) / "dialogue")
    print("NEXT event checks passed")
    if len(sys.argv) == 1:
        sys.exit(0)
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    try:
        from next_opening_local import check_original_opening
    except ModuleNotFoundError as error:
        if error.name != "next_opening_local":
            raise
        sys.exit("Original scenario comparisons require the local next_opening_local.py script.")
    check_original_opening(sys.argv[1])
