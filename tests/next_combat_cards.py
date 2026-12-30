"""Exercise targeted cards, event continuation, summons, enemy items and escape."""

import argparse
import json
from pathlib import Path
import struct
import subprocess
import sys
import tempfile

from coupon_roundtrip import CHOOSE, compact, next_message, next_node, next_text, write_classic_area, write_next_area, write_summary
from dialogue import classic_cast, classic_effect, field, node, number
from engine_test_client import ENGINE, ROOT
from next_opening import engine_replies, engine_requests
from skill_roundtrip import next_menu, skill_wid


TITLE = "NEXT戦闘とカード"
CLASSIC_TITLE = "クラシック戦闘・再検証"
COMPANION_TITLE = "NEXT同行キャスト"
HEAL = "仲間の傷薬"
ATTACK = "一斉攻撃のカード"
BEAST = "灯火の精"
ENEMY_ITEM = "番人の小石"


def tree(action):
    return number(0x07000001) + next_node(0, "Start", [action])


def event(action, *, ignition=None, keycode=None):
    return (tree(action) + (b"\0" if ignition is None else b"\1" + compact(ignition))
            + b"\0" + next_text(keycode or ""))


def life_motion(action, value, mode=1):
    return bytes([0, 8, 4, 0, 0, 0, 0, action, mode]) + number(value)


def effect(scope, motion, *children, visual=0):
    return next_node(11, children=children, payload=bytes([0, scope, 4, 2, 0, 0, visual, 1]) + motion)


def card(folder, kind, card_id, name, target, motion, *, uses=1, all_targets=False, events=(), keycodes=(), visual=0):
    body = (bytes([128, 7, kind]) + number(0) + next_text(name) + compact(card_id)
            + next_text("TEXT\r\n戦闘カードの確認用です。")
            + bytes([0, 2, 0, all_targets, target, 4, 2, 0, visual, 1]) + motion + bytes(5)
            + compact(len(keycodes)) + b"".join(map(next_text, keycodes))
            + bytes(2) + next_text(folder.name) + next_text("令和版CardWirth")
            + compact(len(events)) + b"".join(map(tree, events)))
    if kind == 6:
        return body + bytes([0, uses, 1])
    return body + bytes([0, uses, uses, 0, 0, 0, 0])


def enemy(cast_id, x, events=()):
    return (compact(cast_id) + number(len(events)) + b"".join(events)
            + number(1) + b"\0" + number(100) + number(x) + number(100) + b"\0")


def cast(name, cast_id, sleeping, items=(), *, image=b""):
    return (b"\x80\7\2" + number(len(image)) + image + next_text(name) + compact(cast_id)
            + bytes(2) + b"\1" + next_text("TEXT\r\n戦闘の確認用です。")
            + bytes([20, 20, 0, 0, 0, 0, 0]) + bytes([6] * 6) + bytes(5)
            + bytes([sleeping, 20 if sleeping else 0, 0, 0, 0, 0]) + bytes(8)
            + compact(len(items)) + b"".join(items) + bytes(4))


def battle(name, battle_id, events, enemies):
    return (b"\xff\7" + next_text(name) + compact(battle_id) + compact(len(events))
            + b"".join(events) + bytes([1, len(enemies)]) + b"".join(enemies)
            + next_text("DefBattle.mid"))


def write_companion_fixture(folder):
    write_summary(folder, 70000, "同行キャストの加入・選択・離脱を確認します。")
    (folder / "Mate1.wid").write_bytes(cast("道案内人", 1, False))

    def branch(opcode, payload, success, failure):
        return next_node(opcode, children=[success, failure], payload=payload)

    def unexpected(name):
        return next_message("予期しない分岐です。", name=name)

    gone = branch(70, b"\4\0", unexpected("○"),
                  next_message("離脱後は同行者を選べません。", name="×"))
    absent = branch(19, b"\1", unexpected("○"),
                    next_message("道案内人が離脱しました。", gone, name="×"))
    leave = next_node(33, children=[absent], payload=b"\1")
    speech = next_node(6, "○", payload=b"\1" + next_text("??Selected")
                       + next_text("選ばれたのは #I です。"))
    select = branch(70, b"\4\1\1\1", speech, unexpected("×"))
    filtered = branch(70, b"\4\1\2\2", unexpected("○"),
                      next_message("レベル2の同行者はいません。", select, name="×"))
    present = branch(19, b"\1", next_message("道案内人が加わりました。", filtered, name="○"),
                     unexpected("×"))
    join = next_node(26, children=[present], payload=b"\1")
    write_next_area(folder, next_node(0), [
        next_menu("同行を頼む", join, 150),
        next_menu("別れる", leave, 300),
        next_menu("宿へ戻る", next_node(3, payload=b"\0"), 450),
    ])
    return folder / "Summary.wsm"


def verify_companion_fixture(summary):
    start = dict(command="start", path=str(summary), party_size=2)
    join = dict(command="click", id=0)
    leave = dict(command="click", id=1)
    opened, present, filtered, selected, _, repeated, _, _, _, absent, gone = engine_requests(
        start, join, CHOOSE, CHOOSE, CHOOSE, join, CHOOSE, CHOOSE, CHOOSE, leave, CHOOSE,
    )
    assert opened.get("companions", []) == []
    assert present["companions"] == repeated["companions"] == [dict(id=1, name="道案内人")]
    assert present["message"] == "道案内人が加わりました。"
    assert filtered["message"] == "レベル2の同行者はいません。"
    assert selected["speaker_companion_id"] == 1
    assert selected["spans"] == [{"color": "white", "text": "選ばれたのは 道案内人 です。"}]
    assert absent["companions"] == []
    assert absent["message"] == "道案内人が離脱しました。"
    assert gone["message"] == "離脱後は同行者を選べません。"


def write_fixture(folder):
    write_summary(folder, 70000, "仲間への回復、全体攻撃、使用時・死亡時イベント、召喚獣、逃走を確認します。")
    (folder / "Item1.wid").write_bytes(card(folder, 3, 1, HEAL, 2, life_motion(0, 0, 2), visual=1))
    (folder / "Item2.wid").write_bytes(card(
        folder, 3, 2, ATTACK, 3, life_motion(1, 500), all_targets=True, visual=2,
        events=[next_message("攻撃カードの使用時イベントです。")], keycodes=["訓練攻撃"],
    ))
    pending = next_message("全員が負傷しています。傷薬で仲間一人を治し、一斉攻撃のカードを戦闘で使ってください。")
    pending = effect(2, life_motion(1, 8), pending, visual=3)
    for item_id in (2, 1):
        pending = next_node(27, children=[pending], payload=bytes([item_id, 1, 2]))
    write_next_area(folder, pending, [
        next_menu("カードの訓練", next_node(2, payload=b"\1"), 110),
        next_menu("召喚と逃走の訓練", next_node(2, payload=b"\2"), 230),
        next_menu("宿に戻る", next_node(3, payload=b"\0"), 350),
    ])
    write_next_area(folder, next_message("逃走イベントで訓練場を出ました。"),
                    [next_menu("宿に戻る", next_node(3, payload=b"\0"), 250)], area_id=2)
    on_hit = event(next_message("番人が攻撃のキーコードに反応しました。"), keycode="訓練攻撃")
    on_death = event(next_message("番人の死亡時イベントです。"), ignition=1)
    (folder / "Battle1.wid").write_bytes(battle("カードの訓練", 1, [
        event(next_message("戦闘が攻撃のキーコードに反応しました。"), keycode="訓練攻撃"),
        event(next_message("カードの訓練に勝利しました。"), ignition=1),
    ], [enemy(1, 200, [on_hit, on_death]), enemy(1, 320, [on_death])]))
    portrait = classic_image()[4:] + b"\0Mate1.bmp:INNER_BINARY_IMAGE"
    (folder / "Mate1.wid").write_bytes(cast("眠る番人", 1, True, image=portrait))
    spirit = card(folder, 6, 1, BEAST, 3, life_motion(1, 1), all_targets=True)
    summon = bytes([8, 8, 4, 0, 0, 0, 0]) + number(1) + spirit
    (folder / "Battle2.wid").write_bytes(battle("召喚と逃走の訓練", 2, [
        event(effect(2, summon, next_message("灯火の精が付きました。ラウンドを開始してから逃走してください。")), ignition=5),
        event(next_message("逃走イベントです。", next_node(5, payload=b"\2")), ignition=2),
    ], [enemy(2, 250)]))
    rock = card(folder, 3, 1, ENEMY_ITEM, 3, life_motion(1, 1), all_targets=True)
    (folder / "Mate2.wid").write_bytes(cast("小石を持つ番人", 2, False, [rock]))
    return folder / "Summary.wsm"


def verify_fixture(summary):
    start = dict(command="start", path=str(summary), visual_playback=True, party_size=2, member_levels=[2, 2],
                 member_names=["先頭", "二人目"])
    use = dict(command="use_item", member_slot=0, item_index=0)
    enter = dict(command="click", id=0)
    select = dict(command="set_battle_action", member_slot=0, hand_index=1)
    exchange_first = dict(select, hand_index=0)
    exchange_second = dict(exchange_first, member_slot=1)
    round_start = dict(command="start_battle_round")
    replies = engine_replies(start, CHOOSE, use, dict(use, target_member_slot=1), enter,
                             select, exchange_second, round_start, *([CHOOSE] * 6))
    assert "invalid card target" in replies[2]["error"], replies
    results = [reply["result"] for reply in replies if "result" in reply]
    ready, healed, combat = results[1:4]
    def visuals(view):
        return [event for event in view.get("visual_events", []) if event["kind"] == "card_effect"]

    assert visuals(results[0]) == [
        dict(kind="card_effect", style="vertical", outcome="applied", target=dict(side="party", id=id))
        for id in (0, 1)
    ], results[0]
    assert visuals(healed) == [
        dict(kind="card_effect", style="reverse", outcome="applied", target=dict(side="party", id=1))
    ], healed
    assert not visuals(ready) and not visuals(combat)
    assert ready["members"][0]["items"][0]["target"] == "ally", ready
    assert healed["skill_members"][0]["hp"] == ready["skill_members"][0]["hp"], healed
    assert healed["skill_members"][1]["hp"] == healed["skill_members"][1]["max_hp"], healed
    recovered, = healed["item_used"]["targets"]
    assert recovered["target"] == dict(side="party", id=1)
    assert recovered["outcome"] == "applied" and recovered["hp_recovered"] > 0, recovered
    assert [e["kind"] for e in healed["visual_events"]] == ["card_use", "card_effect", "card_result"], healed
    assert healed["visual_events"][0]["card"] == {"name": HEAL, "kind": "item"}
    assert healed["visual_events"][-1]["life"] == "heal"
    hand = combat["battle_hands"][0][1]
    assert hand["name"] == ATTACK, combat
    assert hand["description"] == "戦闘カードの確認用です。"
    assert hand["scenario"] == summary.parent.name and hand["author"] == "令和版CardWirth"
    assert "image" not in hand
    assert all(bytes(enemy["image"]) == classic_image()[4:] and "hp" not in enemy
               for enemy in combat["battle"]["enemies"]), combat
    assert len(results) == len(replies) - 1, [r["error"] for r in replies if "error" in r]
    assert [result["message"] for result in results[6:-1]] == [
        "攻撃カードの使用時イベントです。", "戦闘が攻撃のキーコードに反応しました。",
        "番人が攻撃のキーコードに反応しました。", "番人の死亡時イベントです。",
        "番人の死亡時イベントです。", "カードの訓練に勝利しました。",
    ], results
    assert results[6]["members"][0]["items"][0]["remaining_uses"] == 1
    won = results[-2]
    assert won["battle_result"] == "victory", won
    assert not won["members"][0].get("items"), won
    attacks = [action for result in results for action in result.get("battle_actions", [])
               if action["card"]["name"] == ATTACK]
    attack, = attacks
    assert [entry["target"] for entry in attack["targets"]] == [
        dict(side="enemy", id=0), dict(side="enemy", id=1),
    ]
    assert all(entry["outcome"] == "applied" and entry["damage"] > 0
               for entry in attack["targets"]), attack
    def enemy_visuals(result):
        return [event for event in visuals(result) if event["target"]["side"] == "enemy"]

    assert [event for result in results[6:] for event in enemy_visuals(result)] == [
        dict(kind="card_effect", style="horizontal", outcome="applied", target=dict(side="enemy", id=id))
        for id in (0, 1)
    ], results[6:]
    assert [len(enemy_visuals(result)) for result in results[6:11]] == [0, 0, 0, 1, 1], results[6:11]
    attack_uses = [e for e in results[6]["visual_events"] if e["kind"] == "card_use" and e["card"]["name"] == ATTACK]
    assert len(attack_uses) == 1, results[6]
    cues = [e for reply in results[6:] for e in reply.get("visual_events", []) if e["kind"] == "card_result" and e["target"]["side"] == "enemy"]
    assert [(e["target"]["id"], e["life"]) for e in cues] == [(0,"damage"),(1,"damage")], cues
    no_playback, = engine_requests(dict(start, visual_playback=False))
    assert "visual_events" not in no_playback, no_playback

    *_, after_round, escape, arrival, area = engine_requests(
        start, CHOOSE, dict(enter, id=1), CHOOSE, exchange_first, exchange_second,
        round_start, dict(command="escape_battle"),
        CHOOSE, CHOOSE,
    )
    logged = [action["card"]["name"] for action in after_round["battle_actions"]]
    assert logged.count(BEAST) == 2 and logged.count(ENEMY_ITEM) == 1, logged
    assert sorted(
        event["target"]["id"] for event in visuals(after_round)
        if event["style"] == "reverse" and event["target"]["side"] == "party"
    ) == [0, 1], after_round
    assert escape["message"] == "逃走イベントです。", escape
    assert arrival["message"] == "逃走イベントで訓練場を出ました。", arrival
    assert area["phase"] == "area" and "battle" not in area, area


def classic_image():
    width, height, stride = 74, 94, 76
    palette = bytes([54, 48, 36, 0, 176, 161, 115, 0]) + bytes(254 * 4)
    pixels = b"".join(
        bytes(int(5 <= x < width - 5 and 5 <= y < height - 5) for x in range(stride))
        for y in range(height)
    )
    offset = 14 + 40 + len(palette)
    size = offset + len(pixels)
    header = struct.pack("<2sIHHI", b"BM", size, 0, 0, offset)
    info = struct.pack("<IiiHHIIiiII", 40, width, height, 1, 8, 0, len(pixels), 0, 0, 256, 0)
    return number(size) + header + info + palette + pixels


def classic_multiline(text):
    data = text.encode("cp932")
    return number(len(data)) + data


def classic_message(text, *children):
    return node(6, "", children, field("") + classic_multiline(text))


def classic_event(ignition, action):
    return number(1) + node(0, "Start", [action]) + number(1) + number(ignition) + number(0)


def classic_combat_card(kind, name, target, motion, *, card_id=1, rarity=0, keycode=""):
    no_sound = field("（なし）")
    return (bytes([kind]) + number(0) + field(name) + number(40000 + card_id) + field("")
            + number(0) + number(1) + bytes([0, 0, target, 4, 2]) + number(0)
            + b"\0" + number(1) + motion + bytes(12) + no_sound * 2
            + field(keycode) + field("") * 4 + bytes([rarity]) + field("") * 2 + number(0) + b"\0"
            + (number(1) * 2 + bytes(16) if kind == 3 else number(0)))


def classic_combat_menu(name, action, x, image):
    return (b"\0" + image + field(name) + number(40000) + field("")
            + number(1) + classic_event(1, action) + field("") + number(100)
            + number(x) + number(140) + field(""))


def verify_classic_effect_visual(folder):
    write_summary(folder, 40000, "Classic card visual regression.")
    damage = bytes([0, 8, 5, 0, 0, 0, 0, 1, 1]) + number(2)
    action = classic_effect(2, [damage], classic_message("Classic effect follows."),
                            visual=1)
    write_classic_area(folder, action, [])
    first, area = engine_requests(dict(command="start", path=str(folder / "Summary.wsm"),
                                       member_levels=[2], visual_playback=True), CHOOSE)
    assert first["message"] == "Classic effect follows.", first
    assert first["visual_events"] == [
        dict(kind="card_effect", style="reverse", outcome="applied",
             target=dict(side="party", id=0))
    ], first
    assert not area["visual_events"], area


def write_classic_fixture(folder, *, check_packages=False):
    write_summary(folder, 40000, "クラシックの戦闘と勝利後のイベント、帰宿を確認します。")
    summary = folder / "Summary.wsm"
    image = classic_image()
    summary.write_bytes(image + summary.read_bytes()[4:])

    begin_training = classic_message("訓練を始めます。")
    battle_start = node(2, "", [], number(1))
    return_to_inn = node(3, "", [], b"\1")
    victory = classic_message("番人に勝利しました。")
    if check_packages:
        step = field("訓練")
        steps = number(1) + step + number(0) + field("") * 10 + number(0)
        summary.write_bytes(summary.read_bytes()[:-20] + steps)
        set_step = node(18, "", [], step + number(1))
        (folder / "Package1.wid").write_bytes(
            number(0) + field("訓練記録") + number(1) + number(1) + number(2)
            + node(0, "Start", [node(1, "", [], field("記録"))])
            + node(0, "記録", [set_step])
        )
        begin_training = node(48, "", [
            node(54, "○", [begin_training], number(1)),
        ], number(2))
        silence = b"\4" + bytes(6) + b"\2" + number(10)
        begin_training = classic_effect(0, [silence], begin_training, sound="開始.wav")
        selected_coupon = field("一時の相棒") + number(1) + b"\0"
        remove = node(39, "○", [begin_training], selected_coupon)
        branch = node(25, "", [remove, node(3, "×", [], b"\0")], selected_coupon)
        give = node(32, "", [branch], selected_coupon)
        award = node(32, "○", [give], field("訓練の相棒") + number(2) + b"\0")
        begin_training = node(10, "", [node(12, "", [award], b"\1\1")], number(2))
        change_companion = node(33, "○", [node(26, "", [begin_training], number(1))], number(2))
        begin_training = node(19, "", [change_companion], number(2))
        battle_start = node(26, "", [battle_start], number(2))
        (folder / "Mate2.wid").write_bytes(classic_cast("訓練案内人", 2))
        return_to_inn = node(17, "", [node(3, "1", [], b"\1")], step)
        select_departure = node(12, "", [node(5, "○", [], number(2))], b"\1\0")
        victory = node(6, "", [select_departure],
                       field("") + classic_multiline("番人に勝利しました。"))
        face_up = b"\4" + bytes(6) + b"\4" + number(7)
        arrival = classic_effect(0, [face_up], classic_message("訓練場の外へ出ました。"))
        write_classic_area(folder, arrival, [
            classic_combat_menu("宿へ戻る", return_to_inn, 350, image),
        ], area_id=2)

    no_sound = field("（なし）")
    damage = (number(1) + bytes([2, 4, 2]) + number(5) + no_sound
              + b"\0" + number(1) + life_motion(1, 5))
    opening = node(11, "", [classic_message("荷物袋の傷薬を先頭に渡し、仲間一人を回復してから番人と戦ってください。")], damage)
    give = node(27, "", [opening], number(1) + number(1) + b"\3")
    write_classic_area(folder, classic_message("「傷薬を受け取る」を選んで準備してください。"), [
        classic_combat_menu("訓練を始める", battle_start, 120, image),
        classic_combat_menu("宿へ戻る", return_to_inn, 350, image),
        classic_combat_menu("傷薬を受け取る", give, 235, image),
    ])

    body = (b"\1" + bytes(4) + field("眠る番人との戦闘") + number(40001)
            + number(2) + classic_event(5, begin_training)
            + classic_event(1, victory)
            + b"\1" + number(1) + number(1) + number(1)
            + classic_event(1, classic_message("番人が倒れました。"))
            + field("") + number(100) + number(250) + number(100) + b"\0" + field("DefBattle.mid"))
    (folder / "Battle1.wid").write_bytes(body)
    body = (b"\2" + image + field("眠る番人") + number(40001) + bytes(10)
            + number(1) + number(0) + classic_multiline("TEXT\r\n訓練用の番人です。")
            + number(1) + number(17) + bytes(20)
            + number(6) * 6 + bytes(20) + b"\1" + number(40) + bytes(64))
    (folder / "Mate1.wid").write_bytes(body)
    potion = (b"\3" + image + field(HEAL) + number(40001) + field("仲間一人の生命力を回復します。")
              + number(0) + number(1) + bytes([0, 0, 2, 4, 2])
              + number(0) + b"\0" + number(1) + life_motion(0, 0, 2)
              + bytes(12) + no_sound * 2 + field("") * 5 + b"\0" + field(folder.name) + field("令和版CardWirth")
              + number(0) + b"\0" + number(2) * 2 + bytes(16))
    (folder / "Item1.wid").write_bytes(potion)
    return summary


def verify_classic_fixture(summary):
    save = summary.parent.parent / "combat-inn.json"
    start = dict(command="start", path=str(summary), member_levels=[2, 2], inn_path=str(save), visual_playback=True)
    enter = dict(command="click", id=0)
    with subprocess.Popen([ENGINE], stdin=subprocess.PIPE, stdout=subprocess.PIPE, encoding="utf-8") as process:
        def request(data):
            process.stdin.write(json.dumps(dict(version=1, **data)) + "\n")
            process.stdin.flush()
            reply = json.loads(process.stdout.readline())
            assert "error" not in reply, reply
            return reply["result"]

        assert request(start)["message"] == "「傷薬を受け取る」を選んで準備してください。"
        city = request(CHOOSE)
        assert not city["backpack"]
        assert [card["id"] for card in city["cards"]] == [0, 1, 2]
        for card in city["cards"]:
            assert card["image_path"] == "" and bytes(card["image"]) == classic_image()[4:]
        preparation = request(dict(enter, id=2))
        assert preparation["backpack_items"][0]["max_uses"] == 2, preparation
        initial = request(CHOOSE)
        assert initial["backpack_items"][0]["max_uses"] == 2, initial
        equip = request(dict(command="equip_item", member_slot=0, backpack_index=0))
        assert equip["members"][0]["items"][0]["target"] == "ally", equip
        healed = request(dict(command="use_item", member_slot=0, item_index=0, target_member_slot=1))
        assert healed["members"][0]["items"][0]["remaining_uses"] == 1, healed
        assert healed["skill_members"][1]["hp"] == healed["skill_members"][1]["max_hp"], healed
        assert any(e["kind"] == "card_use" for e in healed["visual_events"]), healed
        assert any(e["kind"] == "card_result" and e.get("life") == "heal" for e in healed["visual_events"]), healed
        opening = request(enter)
        assert opening["message"] == "訓練を始めます。", opening
        assert opening["companions"] == [dict(id=1, name="眠る番人")], opening
        assert opening["waits_ms"] == [200], opening
        assert opening["sounds"] == ["開始.wav"], opening
        assert sorted(member["coupons"].get("訓練の相棒", 0) for member in opening["members"]) == [0, 2]
        assert all("一時の相棒" not in member["coupons"] for member in opening["members"])
        assert opening["background_layers"] == healed["background_layers"]
        battle = request(CHOOSE)
        assert bytes(battle["battle"]["enemies"][0]["image"]) == classic_image()[4:], battle
        assert len(battle["members"]) == len(battle["skill_members"]) == 2
        for member, status in zip(battle["members"], battle["skill_members"]):
            assert status.get("silence_turns", 0) == (10 if "訓練の相棒" in member["coupons"] else 0)
        for _ in range(20):
            previous = battle
            battle = request(dict(command="start_battle_round"))
            if battle.get("message") == "番人が倒れました。":
                break
            assert battle["phase"] == "battle", battle
        else:
            raise AssertionError("No attack hit the sleeping enemy in 20 rounds")
        victory = request(CHOOSE)
        assert request(CHOOSE)["phase"] == "member_selection"
        arrival = request(dict(CHOOSE, id=1))
        assert arrival["message"] == "訓練場の外へ出ました。", arrival
        assert arrival["companions"] == opening["companions"], arrival
        area = request(CHOOSE)
        assert [card["label"] for card in area["cards"]] == ["宿へ戻る"], area
        assert [status.get("face_up_turns", 0) for status in area["skill_members"]] == [0, 7], area
        assert [member.get("silence_turns") for member in area["skill_members"]] == [
            member.get("silence_turns") for member in previous["skill_members"]
        ], area
        saved = request(dict(enter, id=0))
        assert victory["message"] == "番人に勝利しました。" and victory["battle_result"] == "victory", victory
        assert area["phase"] == "area" and saved["finished"] and saved["inn_saved"], (area, saved)
        assert area["background_layers"] == opening["background_layers"] and area["party_visible"]
        process.stdin.close()
        assert process.wait(timeout=5) == 0
    reloaded, = engine_requests(start)
    assert reloaded["members"][0]["items"][0]["remaining_uses"] == 1, reloaded


def verify_classic_item_grant(folder):
    write_summary(folder, 40000, "アイテムの配布先と手札上限を確認します。")
    item_name = "渡された傷薬"
    (folder / "Item1.wid").write_bytes(
        classic_combat_card(3, item_name, 2, life_motion(0, 0, 2))
    )
    enemy_coupon = field("番人の印") + number(0)
    (folder / "Mate1.wid").write_bytes(
        classic_cast("番人", 1)[:-4] + number(1) + enemy_coupon
    )

    def give(scope, quantity, child):
        return node(27, "", [child], number(1) + number(quantity) + bytes([scope]))

    start_battle = node(2, "", [], number(1))
    received = node(6, "", [start_battle], field("") + classic_multiline("配布しました。"))
    to_bag = give(4, 2, received)
    to_party = give(2, 2, to_bag)
    unhide = node(39, "", [to_party], field("：Ｒ") + number(0) + b"\0")
    to_random = give(1, 1, unhide)
    hide = node(32, "", [to_random], field("：Ｒ") + number(0) + b"\0")
    to_selected = give(0, 2, hide)
    select = node(12, "", [node(0, "○", [to_selected])], b"\0\0")
    write_classic_area(folder, select)
    failed = classic_message("敵のアイテムを確認できませんでした。")
    succeeded = classic_message("戦闘中にも配布しました。")
    selected_item = number(1) * 2 + b"\0"
    after_removal = classic_boolean(20, selected_item, failed, succeeded)
    remove_enemy_items = node(34, "", [after_removal], number(1) + number(0) + b"\0")
    to_enemy = give(0, 4, classic_boolean(20, selected_item, remove_enemy_items, failed))
    selected_enemy = node(25, "○", [node(0, "○", [to_enemy])], enemy_coupon + b"\0")
    find_enemy = node(25, "", [selected_enemy], enemy_coupon + b"\3")
    (folder / "Battle1.wid").write_bytes(
        b"\1" + bytes(4) + field("配布確認") + number(40001)
        + number(1) + classic_event(5, give(2, 1, find_enemy))
        + b"\1" + number(1) + number(1) + number(0)
        + field("") + number(100) + number(250) + number(100) + b"\0" + field("")
    )
    start = dict(command="start", path=str(folder / "Summary.wsm"), member_levels=[2, 2])
    select_first = dict(command="choose", id=0)
    opening, area, battle, hands = engine_requests(start, select_first, CHOOSE, CHOOSE)
    assert opening["phase"] == "member_selection"
    assert area["message"] == "配布しました。"
    assert battle["message"] == "戦闘中にも配布しました。"
    for view, bag_count in [(area, 3), (battle, 6)]:
        assert [[item["name"] for item in member["items"]] for member in view["members"]] == [
            [item_name] * 3, [item_name] * 3,
        ]
        assert view["backpack"][0]["quantity"] == bag_count
    assert all(sum(card["kind"] == "item" for card in hand) == 3
               for hand in hands["battle_hands"]), hands


def write_classic_branch_fixture(folder):
    write_summary(folder, 40000, "ステップ・フラグ・現在地の分岐を確認します。")
    summary = folder / "Summary.wsm"
    image = classic_image()
    source, destination = field("元のステップ"), field("先のステップ")
    steps = number(2) + b"".join(
        name + number(value) + field("") * 10
        for name, value in ((source, 2), (destination, 0))
    )
    on, copied = field("元のフラグ"), field("先のフラグ")
    flags = number(2) + on + b"\1" + field("") * 2 + copied + b"\0" + field("") * 2
    summary.write_bytes(image + summary.read_bytes()[4:-20] + steps + flags + bytes(8))

    battle = node(2, "", [], number(3))
    done = node(3, "", [], b"\0")
    check = node(72, "=", [classic_message("ステップは2です。")],
                 destination + number(1) + b"\2")
    compare = node(68, "", [check, node(0, ">", [classic_message("代入に失敗しました。")])],
                   source + destination)
    copy = node(66, "○", [compare], source + destination)
    threshold = node(44, "", [copy, node(0, "×", [classic_message("上下分岐に失敗しました。")])],
                     source + number(2))

    def compare_flags(equal, child):
        expected, unexpected = ("○", "×") if equal else ("×", "○")
        return node(69, "", [
            node(0, expected, [child]),
            node(0, unexpected, [classic_message("フラグの分岐に失敗しました。")]),
        ], on + copied)

    flag_result = compare_flags(True, classic_message("フラグは両方オンです。"))
    copy_flag = node(67, "", [flag_result], on + copied)
    flag_test = node(16, "", [compare_flags(False, copy_flag)], copied + b"\0")

    def at(opcode, branches):
        return node(opcode, "", [node(0, label, [child]) for label, child in branches])

    failure = classic_message("場所の分岐に失敗しました。")
    outside = at(55, [
        ("2", failure),
        ("1", at(56, [("3", failure), ("Default", classic_message("エリア1です。戦闘中ではありません。"))])),
        ("Default", failure),
    ])
    menu = [
        classic_combat_menu("ステップ", threshold, 100, image),
        classic_combat_menu("戦闘へ", battle, 215, image),
        classic_combat_menu("宿へ戻る", done, 330, image),
        classic_combat_menu("フラグ", flag_test, 445, image),
    ]
    write_classic_area(folder, outside, menu)
    after = at(55, [
        ("1", failure),
        ("Default", at(56, [
            ("3", classic_message("移動先でも戦闘3が選ばれました。")),
            ("Default", classic_message("移動先です。戦闘中ではありません。")),
        ])),
    ])
    return_card = classic_combat_menu("ここから帰る", done, 330, image)
    write_classic_area(folder, after, [return_card], area_id=2)

    enemy = classic_cast("番人", 1, sleeping=True)
    (folder / "Mate1.wid").write_bytes(enemy[:1] + image + enemy[5:])
    attack = classic_combat_card(3, "試験のカード", 3, life_motion(1, 50, 0))
    (folder / "Item1.wid").write_bytes(attack[:1] + image + attack[5:])
    # A false CheckStep filters the first branch with the same label.
    fail = node(72, "○", [classic_message("判定に失敗しました。")],
                destination + number(2) + b"\1")
    passed = node(72, "○", [classic_message("戦闘でもステップは2です。")],
                  destination + number(2) + b"\0")
    opening_variables = compare_flags(True, node(44, "", [fail, passed], destination + number(2)))
    battle_start = at(55, [
        ("1", at(56, [("Default", failure), ("3", opening_variables)])),
        ("Default", failure),
    ])
    opening = node(27, "", [battle_start], number(1) + number(1) + b"\2")
    move = node(5, "", [], number(2))
    victory = at(56, [
        ("3", node(6, "", [move], field("") + classic_multiline("戦闘3に勝利しました。"))),
        ("Default", failure),
    ])
    (folder / "Battle3.wid").write_bytes(
        b"\1" + bytes(4) + field("分岐確認") + number(40003)
        + number(2) + classic_event(5, opening) + classic_event(1, victory)
        + b"\1" + number(1) + number(1) + number(0)
        + field("") + number(100) + number(250) + number(100) + b"\0" + field("")
    )
    return summary


def verify_classic_branch_fixture(summary):
    start = dict(command="start", path=str(summary), member_levels=[2])
    requests = (
        start, CHOOSE, dict(command="click", id=0), CHOOSE, dict(command="click", id=3), CHOOSE,
        dict(command="click", id=1), CHOOSE,
    )
    outside, _, steps, _, flags, _, battle, ready = engine_requests(*requests)
    assert outside["message"] == "エリア1です。戦闘中ではありません。", outside
    assert steps["message"] == "ステップは2です。", steps
    assert flags["message"] == "フラグは両方オンです。", flags
    repeated = engine_requests(*requests[:6], dict(command="click", id=3))[-1]
    assert repeated["message"] == flags["message"], repeated
    assert battle["message"] == "戦闘でもステップは2です。", battle
    hand = next(i for i, card in enumerate(ready["battle_hands"][0]) if card["name"] == "試験のカード")
    order = dict(command="set_battle_action", member_slot=0, hand_index=hand, enemy_id=0)
    *_, won, moved, destination, returned = engine_requests(
        *requests, order, dict(command="start_battle_round"), CHOOSE, CHOOSE,
        dict(command="click", id=0),
    )
    assert won["message"] == "戦闘3に勝利しました。", won
    assert moved["message"] == "移動先です。戦闘中ではありません。", moved
    assert [card["label"] for card in destination["cards"]] == ["ここから帰る"], destination
    assert returned["finished"], returned


def classic_boolean(opcode, payload, yes, no):
    return node(opcode, "", [node(0, "○", [yes]), node(0, "×", [no])], payload)


def write_classic_condition_fixture(folder):
    write_summary(folder, 40000, "冒険者と戦闘の条件分岐を確認します。")
    summary = folder / "Summary.wsm"
    image = classic_image()
    summary.write_bytes(image + summary.read_bytes()[4:])
    level = classic_boolean(
        46, b"\1" + number(2), classic_message("平均レベルは2以上です。"),
        classic_message("平均レベルは2未満です。"),
    )
    sleep = bytes([3, 8, 4, 0, 0, 0, 0, 0]) + number(8)
    wake = bytes([3, 8, 4, 0, 0, 0, 0, 5]) + number(0)

    def status_check(scope, expected, child):
        failed = classic_effect(2, [wake], classic_message("眠りの判定に失敗しました。"))
        yes, no = (child, failed) if expected else (failed, child)
        return classic_boolean(47, bytes([9, scope]), yes, no)

    success = classic_effect(2, [wake], classic_message("眠っているのは一人だけです。"))
    status = classic_effect(1, [sleep], status_check(1, True, status_check(
        0, True, status_check(2, False, status_check(0, False, success)),
    )))

    def check_round(comparison, reference, yes, no):
        return classic_boolean(73, bytes([comparison]) + number(reference), yes, no)

    failed = classic_message("ラウンドの判定に失敗しました。")
    enter = check_round(0, 0, failed, node(2, "", [], number(1)))
    first = check_round(0, 1, classic_message("第1ラウンドです。"), failed)
    end = node(3, "", [], b"\0")
    second_message = node(6, "", [end], field("") + classic_multiline("第2ラウンドです。"))
    second = check_round(1, 1, check_round(2, 3, second_message, failed), failed)
    write_classic_area(folder, classic_message("条件分岐を確認します。"), [
        classic_combat_menu("平均レベル", level, 115, image),
        classic_combat_menu("状態を調べる", status, 235, image),
        classic_combat_menu("戦闘へ", enter, 355, image),
        classic_combat_menu("宿へ戻る", end, 475, image),
    ])
    enemy = classic_cast("眠っている的", 1, hp=1000, max_hp=1000, sleeping=True)
    (folder / "Mate1.wid").write_bytes(enemy[:1] + image + enemy[5:])
    (folder / "Battle1.wid").write_bytes(
        b"\1" + bytes(4) + field("ラウンド確認") + number(40001)
        + number(2) + classic_event(-1, first) + classic_event(-2, second)
        + b"\1" + number(1) + number(1) + number(0)
        + field("") + number(100) + number(250) + number(100) + b"\0" + field("")
    )
    return summary


def verify_classic_level_branch(summary):
    start = dict(command="start", path=str(summary), party_size=2)
    click = dict(command="click", id=0)
    for levels, expected in (
        ([1, 3], "平均レベルは2以上です。"),
        ([1, 2], "平均レベルは2未満です。"),
    ):
        *_, result = engine_requests(dict(start, member_levels=levels), CHOOSE, click)
        assert result["message"] == expected, result


def verify_classic_status_branch(summary):
    start = dict(command="start", path=str(summary), member_levels=[2, 2])
    click = dict(command="click", id=1)
    *_, result, _, repeated = engine_requests(start, CHOOSE, click, CHOOSE, click)
    for view in (result, repeated):
        assert view["message"] == "眠っているのは一人だけです。", view


def verify_classic_round_branch(summary):
    start = dict(command="start", path=str(summary), member_levels=[2, 2])
    play = dict(command="start_battle_round")
    *_, first, _, second, returned = engine_requests(
        start, CHOOSE, dict(command="click", id=2), play, CHOOSE, play, CHOOSE,
    )
    assert first["message"] == "第1ラウンドです。", first
    assert second["message"] == "第2ラウンドです。", second
    assert returned["finished"], returned


def write_classic_search_fixture(folder):
    write_summary(folder, 40000, "選択と所持分岐を確認します。")
    summary = folder / "Summary.wsm"
    image = classic_image()
    summary.write_bytes(image + summary.read_bytes()[4:])
    failed = classic_message("ランダム選択に失敗しました。")
    succeeded = classic_message("眠っているレベル2の道案内人を選びました。")
    verify_selection = classic_boolean(25, field("道案内") + number(0) + b"\0", succeeded, failed)
    no_match = classic_boolean(70, b"\4\1" + number(3) * 2, failed, verify_selection)
    select = classic_boolean(70, b"\4\3" + number(2) * 2 + b"\t", no_match, failed)
    join = node(26, "", [select], number(1))
    companion = classic_cast("道案内人", 1, level=2, sleeping=True)
    (folder / "Mate1.wid").write_bytes(
        companion[:1] + image + companion[5:-4] + number(1) + field("道案内") + number(0)
    )
    item = classic_combat_card(3, "通行証", 1, life_motion(0, 0, 2), keycode="通行許可")
    (folder / "Item1.wid").write_bytes(item[:1] + image + item[5:])
    failed_keycode = classic_message("キーコードの判定に失敗しました。")
    found = classic_message("アイテムのキーコード「通行許可」が見つかりました。")
    items_only = classic_boolean(71, b"\2\2" + field("通行許可"), found, failed_keycode)
    skills_only = classic_boolean(71, b"\2\1" + field("通行許可"), failed_keycode, items_only)
    issue_pass = node(27, "", [skills_only], number(1) * 2 + b"\3")

    item = classic_combat_card(3, "見回りのカード", 1, life_motion(0, 0, 2), card_id=2)
    (folder / "Item2.wid").write_bytes(item[:1] + image + item[5:])
    failed_item = classic_message("アイテムの所持・喪失の判定に失敗しました。")
    done = classic_message("荷物袋と手札を調べ、見回りのカードをすべて取り除きました。")

    def item_payload(quantity, scope):
        return number(2) + number(quantity) + bytes([scope])

    confirm_none = classic_boolean(20, item_payload(1, 4), failed_item, done)
    clear_bag = node(34, "", [confirm_none], item_payload(0, 3))
    bag_still_has_one = classic_boolean(20, item_payload(1, 3), clear_bag, failed_item)
    check_one_removed = classic_boolean(20, item_payload(2, 4), failed_item, bag_still_has_one)
    remove_one = node(34, "", [check_one_removed], item_payload(1, 4))
    confirm_both = classic_boolean(20, item_payload(2, 4), remove_one, failed_item)
    to_bag = node(27, "", [confirm_both], item_payload(1, 3))
    distribute = node(27, "", [to_bag], item_payload(1, 1))

    write_classic_area(folder, classic_message("選択と所持分岐を確認します。"), [
        classic_combat_menu("道案内人を選ぶ", join, 115, image),
        classic_combat_menu("キーコード確認", issue_pass, 235, image),
        classic_combat_menu("アイテムを確かめる", distribute, 355, image),
        classic_combat_menu("宿へ戻る", node(3, "", [], b"\0"), 475, image),
    ])
    return summary


def verify_classic_search_fixture(summary):
    start = dict(command="start", path=str(summary), member_levels=[2, 2])
    *_, selected = engine_requests(start, CHOOSE, dict(command="click", id=0))
    assert selected["message"] == "眠っているレベル2の道案内人を選びました。", selected
    *_, found = engine_requests(start, CHOOSE, dict(command="click", id=1))
    assert found["message"] == "アイテムのキーコード「通行許可」が見つかりました。", found
    click = dict(command="click", id=2)
    *_, first, _, repeated = engine_requests(start, CHOOSE, click, CHOOSE, click)
    for result in (first, repeated):
        assert result["message"] == "荷物袋と手札を調べ、見回りのカードをすべて取り除きました。", result
        assert not result["backpack"] and not any(member.get("items") for member in result["members"]), result


def write_classic_beast_fixture(folder):
    write_summary(folder, 40000, "召喚獣の入手・所持・喪失を確認します。")
    summary = folder / "Summary.wsm"
    image = classic_image()
    summary.write_bytes(image + summary.read_bytes()[4:])
    beast = classic_combat_card(6, "旅の守り手", 1, life_motion(0, 0, 2), keycode="旅の守護")
    (folder / "Beast1.wid").write_bytes(beast[:1] + image + beast[5:-4] + number(3))
    def payload(quantity, scope):
        return number(1) + number(quantity) + bytes([scope])

    keycode = classic_boolean(
        71, b"\2\3" + field("旅の守護"),
        classic_message("荷物袋に守護のキーコードあり。"),
        classic_message("荷物袋に守護のキーコードなし。"),
    )
    bag = classic_boolean(
        23, payload(1, 3),
        classic_message("荷物袋に召喚獣あり。", keycode),
        classic_message("荷物袋に召喚獣なし。", keycode),
    )
    at_least_one = classic_boolean(
        23, payload(1, 1),
        classic_message("一部の冒険者に召喚獣あり。", bag),
        classic_message("冒険者に召喚獣なし。", bag),
    )
    party = classic_boolean(
        23, payload(1, 2), classic_message("全員に召喚獣あり。", bag), at_least_one,
    )
    grant = node(37, "", [node(30, "", [party], payload(1, 4))], payload(0, 4))
    direct = node(30, "", [classic_boolean(
        23, payload(1, 2), classic_message("全員に直接召喚獣を配りました。"),
        classic_message("全員への直接配布に失敗しました。"),
    )], payload(1, 2))
    removed = classic_message("全員と荷物袋から召喚獣がいなくなりました。")
    remaining = classic_message("召喚獣がまだ残っています。")
    remove = node(37, "", [classic_boolean(23, payload(1, 4), remaining, removed)], payload(0, 4))
    write_classic_area(folder, classic_message("召喚獣の付与先を個別に調べます。"), [
        classic_combat_menu("召喚獣を得る", grant, 115, image),
        classic_combat_menu("召喚獣を除く", remove, 235, image),
        classic_combat_menu("全員に配る", direct, 355, image),
        classic_combat_menu("宿へ戻る", node(3, "", [], b"\0"), 475, image),
    ])
    return summary


def verify_classic_beast_fixture(summary):
    with tempfile.TemporaryDirectory() as folder:
        check_classic_beast_roundtrip(summary, Path(folder) / "inn.json")


def check_classic_beast_roundtrip(summary, save):
    start = dict(command="start", path=str(summary), member_levels=[2, 2], inn_path=str(save))
    click = lambda id: dict(command="click", id=id)
    _, _, party, bag, keycode, after_bag, direct, granted, returned = engine_requests(
        start, CHOOSE, click(0), CHOOSE, CHOOSE, CHOOSE, click(2), CHOOSE, click(3),
    )
    assert party["message"] == "冒険者に召喚獣なし。", party
    assert not any(member.get("beasts") for member in after_bag["skill_members"]), after_bag
    assert direct["message"] == "全員に直接召喚獣を配りました。", direct
    assert bag["message"] == "荷物袋に召喚獣あり。", bag
    assert keycode["message"] == "荷物袋に守護のキーコードあり。", keycode
    assert granted["backpack"] == [{"kind": "beast", "id": 1, "name": "旅の守り手", "quantity": 1}]
    assert all(member["beasts"] == [{"name": "旅の守り手", "remaining_uses": 3}]
               for member in granted["skill_members"]), granted
    assert returned["inn_saved"], returned
    _, reopened, message, removed, returned = engine_requests(start, CHOOSE, click(1), CHOOSE, click(3))
    assert reopened["backpack"] == granted["backpack"], reopened
    assert reopened["skill_members"] == granted["skill_members"], reopened
    assert message["message"] == "全員と荷物袋から召喚獣がいなくなりました。", message
    assert not removed["backpack"] and not any(member.get("beasts") for member in removed["skill_members"])
    assert returned["inn_saved"], returned
    saved_party = json.loads(save.read_bytes())["party"]
    assert not saved_party["backpack"] and not any(member.get("classic_attachments") for member in saved_party["members"])


def write_classic_skill_fixture(folder):
    write_summary(folder, 40000, "技能の入手・所持・喪失を確認します。")
    summary = folder / "Summary.wsm"
    image = classic_image()
    summary.write_bytes(image + summary.read_bytes()[4:])
    for card_id, name in enumerate(("旅の手当て", "薬草の知識"), 1):
        skill = classic_combat_card(5, name, 1, life_motion(0, 0, 2), card_id=card_id)
        (folder / f"Skill{card_id}.wid").write_bytes(skill[:1] + image + skill[5:-4] + number(1) * 2)

    def payload(card_id, quantity, scope):
        return number(card_id) + number(quantity) + bytes([scope])

    failure = classic_message("技能の所持判定に失敗しました。")

    def branch(card_id, quantity, scope, success, *, found=True):
        yes, no = (success, failure) if found else (failure, success)
        return classic_boolean(21, payload(card_id, quantity, scope), yes, no)

    taught = classic_message("全員が旅の手当てを覚えました。")
    direct = node(28, "", [branch(1, 1, 2, taught)], payload(1, 1, 2))
    direct = node(35, "", [direct], payload(1, 0, 4))
    checked = classic_message("薬草の知識が2枚見つかりました。")
    shared = node(28, "", [branch(2, 2, 3, checked)], payload(2, 2, 4))
    shared = node(35, "", [shared], payload(2, 0, 4))
    check_removed = classic_boolean(
        21, payload(2, 1, 4),
        classic_message("薬草の知識が残っています。"),
        classic_message("薬草の知識はすべてなくなりました。"),
    )
    remove_shared = node(35, "", [check_removed], payload(2, 0, 3))
    at_least_one = classic_boolean(
        21, payload(1, 1, 1),
        classic_message("旅の手当ては一部の冒険者に残っています。", remove_shared),
        classic_message("旅の手当ては誰にも残っていません。", remove_shared),
    )
    check_party = classic_boolean(
        21, payload(1, 1, 2),
        classic_message("旅の手当ては全員に残っています。", remove_shared),
        at_least_one,
    )
    remove = node(35, "", [check_party], payload(1, 1, 2))
    write_classic_area(folder, classic_message("技能を失った後、残った技能を個別に調べます。"), [
        classic_combat_menu("技能を伝授", direct, 115, image),
        classic_combat_menu("技能を受取", shared, 235, image),
        classic_combat_menu("技能を忘却", remove, 355, image),
        classic_combat_menu("宿へ戻る", node(3, "", [], b"\0"), 475, image),
    ])
    return summary


def verify_classic_skill_fixture(summary):
    with tempfile.TemporaryDirectory() as folder:
        save = Path(folder) / "inn.json"
        start = dict(command="start", path=str(summary), member_levels=[2, 2], inn_path=str(save))
        click = lambda id: dict(command="click", id=id)
        choose_second = dict(command="choose", id=1)
        use = dict(command="use_skill", member_slot=0, skill_index=0)
        leave = click(3)
        _, _, direct, _, used, first, second, receive, prepared, returned = engine_requests(
            start, CHOOSE, click(0), CHOOSE, use, click(1), CHOOSE, choose_second, CHOOSE, leave,
        )
        assert direct["message"] == "全員が旅の手当てを覚えました。", direct
        assert used["skill_members"][0]["skills"][0]["remaining_uses"] == 6, used
        assert first["phase"] == second["phase"] == "skill_learning"
        assert first["skill"]["name"] == "薬草の知識" and len(first["choices"]) == 2, first
        assert receive["message"] == "薬草の知識が2枚見つかりました。", receive
        assert not prepared["backpack"] and returned["inn_saved"]
        assert all(len(member["skills"]) == 2 for member in prepared["skill_members"]), prepared
        assert "荷物袋に移せません" in engine_replies(
            start, CHOOSE, dict(command="unequip_skill", member_slot=0, skill_index=0),
        )[-1]["error"]
        _, reopened, party, shared, area, _ = engine_requests(start, CHOOSE, click(2), CHOOSE, CHOOSE, leave)
        assert reopened["skill_members"][0]["skills"][0]["remaining_uses"] == 7, reopened
        assert party["message"] == "旅の手当ては一部の冒険者に残っています。", party
        assert shared["message"] == "薬草の知識はすべてなくなりました。", shared
        assert [card["name"] for member in area["skill_members"] for card in member["skills"]] == ["旅の手当て"], area


def verify_classic_battle_skill_learning(folder):
    summary = write_classic_skill_fixture(folder)
    image = classic_image()
    write_classic_area(folder, classic_message("訓練を始めます。"), [
        classic_combat_menu("戦闘へ", node(2, "", [], number(1)), 250, image),
    ])
    enemy = classic_cast("眠る番人", 1, sleeping=True)
    (folder / "Mate1.wid").write_bytes(enemy[:1] + image + enemy[5:])
    payload = number(1) + number(2) + b"\3"
    ready = classic_message("戦闘中に技能を覚えました。")
    failed = classic_message("戦闘中の技能を確認できません。")
    removed = node(35, "", [classic_boolean(21, payload, failed, ready)], payload)
    grant = node(28, "", [classic_boolean(21, payload, removed, failed)], number(1) + number(2) + b"\5")
    (folder / "Battle1.wid").write_bytes(
        b"\1" + bytes(4) + field("戦闘中の技能習得") + number(40001)
        + number(1) + classic_event(5, grant) + b"\1" + number(1) * 2 + number(0)
        + field("") + number(100) + number(250) + number(100) + b"\0" + field("")
    )
    start = dict(command="start", path=str(summary), member_levels=[2, 2])
    _, _, first, second, checked = engine_requests(start, CHOOSE, dict(command="click", id=0), CHOOSE, CHOOSE)
    assert first["phase"] == second["phase"] == "skill_learning"
    assert checked["message"] == "戦闘中に技能を覚えました。", checked


def verify_classic_information_cards(folder):
    write_summary(folder, 40000, "情報カードを入手し、戦闘とエリアをまたいで確認します。")
    (folder / "Info1.wid").write_bytes(
        b"\4" + number(0) + field("道案内") + number(40001) + field("東の道へ。\r\n橋を渡る。")
    )
    (folder / "Info2.wid").write_bytes(
        b"\6" + number(0) + field("合図") + number(20002) + field("鐘を鳴らす。")
    )

    def change(opcode, card_id, child):
        return node(opcode, "", [child], number(card_id))

    def branch(card_id, *, present, child):
        expected, unexpected = ("○", "×") if present else ("×", "○")
        failure = classic_message("予期しない所持判定です。")
        return node(22, "", [node(0, expected, [child]), node(0, unexpected, [failure])], number(card_id))

    empty = branch(1, present=False, child=classic_message("情報カードはまだありません。"))
    entry = change(29, 99, branch(99, present=False, child=empty))
    gain_directions = change(29, 1, classic_message("道案内を得ました。"))
    write_classic_area(folder, entry, [
        classic_combat_menu("情報を得る", gain_directions, 100, classic_image()),
        classic_combat_menu("戦闘へ", node(2, "", [], number(1)), 200, classic_image()),
    ])
    no_directions = branch(1, present=False, child=classic_message("合図だけを引き継ぎました。"))
    no_signal = branch(2, present=False, child=classic_message("合図を失いました。"))
    return_with_directions = change(29, 1, node(3, "", [], b"\0"))
    write_classic_area(folder, branch(2, present=True, child=no_directions), [
        classic_combat_menu("合図を失う", change(36, 2, no_signal), 100, classic_image()),
        classic_combat_menu("宿へ戻る", return_with_directions, 200, classic_image()),
    ], area_id=2)
    (folder / "Mate1.wid").write_bytes(classic_cast("番人", 1, sleeping=True))
    battle_opening = branch(1, present=True, child=change(29, 2, change(
        29, 1, classic_message("情報カードを並べ直しました。"),
    )))
    battle_round = change(36, 1, node(5, "", [], number(2)))
    (folder / "Battle1.wid").write_bytes(
        b"\1" + bytes(4) + field("情報カード確認") + number(40001)
        + number(2) + classic_event(5, battle_opening) + classic_event(-1, battle_round)
        + b"\1" + number(1) + number(1) + number(0)
        + field("") + number(100) + number(250) + number(100) + b"\0" + field("")
    )

    start = dict(command="start", path=str(folder / "Summary.wsm"), member_levels=[2],
                 inn_path=str(folder / "inn.json"))
    first, second = dict(command="click", id=0), dict(command="click", id=1)
    opening, _, granted, _, battle, _, arrived, _, removed, _, ended, reopened = engine_requests(
        start, CHOOSE, first, CHOOSE, second, CHOOSE, dict(command="start_battle_round"),
        CHOOSE, first, CHOOSE, second, start,
    )
    directions = dict(id=1, name="道案内", description="東の道へ。\n橋を渡る。")
    signal = dict(id=2, name="合図", description="鐘を鳴らす。")
    assert opening["message"] == "情報カードはまだありません。" and opening["info_cards"] == []
    assert granted["info_cards"] == [directions], granted
    assert battle["message"] == "情報カードを並べ直しました。"
    assert battle["info_cards"] == [directions, signal], battle
    assert arrived["message"] == "合図だけを引き継ぎました。" and arrived["info_cards"] == [signal]
    assert removed["message"] == "合図を失いました。" and removed["info_cards"] == []
    assert ended["inn_saved"] and "info_cards" not in ended
    assert reopened["message"] == opening["message"] and reopened["info_cards"] == []
    assert "info_cards" not in (folder / "inn.json").read_text(encoding="utf-8")


def verify_classic_area_summon(folder):
    write_summary(folder, 40000, "エリアと戦闘の間で召喚獣を引き継ぎます。")
    spirit = (classic_combat_card(6, "訓練の精霊", 3, life_motion(1, 4))[:-4]
              + number(3))
    summon = b"\x08" + bytes(6) + number(1) + spirit
    dismiss = b"\x06" + bytes(6) + b"\x02"
    write_classic_area(folder, classic_effect(0, [summon]), [
        classic_combat_menu("訓練を始める", node(2, "", [], number(1)), 120, classic_image()),
    ])
    paralysis = b"\1" + bytes(6) + b"\0\1" + number(4)
    extra_summon = classic_effect(0, [paralysis, summon, summon])
    loss = classic_effect(0, [life_motion(1, 0, 2)],
                          classic_effect(0, [life_motion(0, 0, 2)]))
    write_classic_area(folder, node(0, "", []), [
        classic_combat_menu("召喚を解除", classic_effect(0, [dismiss]), 120, classic_image()),
        classic_combat_menu("追加召喚", extra_summon, 220, classic_image()),
        classic_combat_menu("意識不明と回復", loss, 320, classic_image()),
    ], area_id=2)
    (folder / "Mate1.wid").write_bytes(
        classic_cast("眠っている的", 1, hp=1000, max_hp=1000, sleeping=True)
    )
    (folder / "Battle1.wid").write_bytes(
        b"\x01" + bytes(4) + field("召喚獣との戦闘") + number(40001)
        + number(1) + classic_event(-2, node(5, "", [], number(2)))
        + b"\x01" + number(1) + number(1) + number(0)
        + field("") + number(100) + number(250) + number(100) + b"\x00" + field("")
    )
    start = dict(command="start", path=str(folder / "Summary.wsm"), member_levels=[2])
    play = dict(command="start_battle_round")
    click = dict(command="click", id=0)
    area, battle, acted, returned, dismissed = engine_requests(start, click, play, play, click)
    for view, remaining in ((area, 3), (battle, 3), (acted, 2), (returned, 2)):
        assert view["skill_members"][0]["beasts"] == [
            dict(name="訓練の精霊", remaining_uses=remaining)
        ], view
    assert "beasts" not in dismissed["skill_members"][0], dismissed

    # A paralyzed level 4 owner can fill both slots, then loses both when knocked out.
    start["member_levels"] = [4]
    _, _, _, _, added, recovered = engine_requests(
        start, click, play, play, dict(click, id=1), dict(click, id=2)
    )
    member = added["skill_members"][0]
    assert member["paralysis"] == 4, member
    assert [beast["remaining_uses"] for beast in member["beasts"]] == [2, 3], member
    member = recovered["skill_members"][0]
    assert member["hp"] == member["max_hp"] and "beasts" not in member, member


def verify_classic_companion_rounds(folder):
    write_summary(folder, 40000, "同行者の戦闘行動を確認します。")
    write_classic_area(folder, node(2, "", [], number(1)))
    (folder / "Mate1.wid").write_bytes(
        classic_cast("眠っている的", 1, hp=1000, max_hp=1000, sleeping=True)
    )
    (folder / "Mate2.wid").write_bytes(classic_cast(
        "案内人", 2, hp=5, items=[
            classic_combat_card(3, "一度きりの投石", 3, life_motion(1, 4)),
        ], beasts=[
            classic_combat_card(6, "自分の傷を治す精霊", 1, life_motion(0, 0, 2)),
        ],
    ))
    presence = node(19, "", [
        node(6, "○", [], field("") + classic_multiline("案内人が同行しました。")),
    ], number(2))
    join = node(26, "", [presence], number(2))
    rejoin = node(33, "", [join], number(2))
    (folder / "Battle1.wid").write_bytes(
        b"\1" + bytes(4) + field("同行者との戦闘") + number(40001)
        + number(2) + classic_event(-1, join) + classic_event(-4, rejoin)
        + b"\1" + number(1) + number(1) + number(0)
        + field("") + number(100) + number(250) + number(100) + b"\0" + field("")
    )
    start = dict(command="start", path=str(folder / "Summary.wsm"), member_levels=[2, 2])
    play = dict(command="start_battle_round")
    initial, joined, first, second, third, rejoined, fourth, fifth = engine_requests(
        start, play, CHOOSE, play, play, play, CHOOSE, play
    )
    assert initial["phase"] == "battle" and initial["companions"] == [], initial
    assert joined["message"] == rejoined["message"] == "案内人が同行しました。"
    assert joined["companions"] == rejoined["companions"] == [dict(id=2, name="案内人")]

    def companion_actions(view):
        return [action for action in view.get("battle_actions", [])
                if action["actor"]["side"] == "companion"]

    assert not companion_actions(first) and not companion_actions(fourth), (first, fourth)
    for view in (second, fifth):
        heal, attack = companion_actions(view)
        assert heal["actor"] == dict(side="companion", id=2, name="案内人"), heal
        assert heal["target"] == dict(side="companion", id=2) and heal["hp_recovered"] == 12, heal
        assert attack["card"]["name"] == "一度きりの投石", attack
        assert attack["target"] == dict(side="enemy", id=0) and attack["damage"] > 0, attack
        assert len(view["skill_members"]) == 2
    assert all(action["card"]["name"] not in ("一度きりの投石", "自分の傷を治す精霊")
               for action in companion_actions(third)), third


def verify_classic_party_profiles(folder):
    write_summary(folder, 40000, "クラシックの適性と付帯召喚を取り込みます。")
    dismiss = b"\x06" + bytes(6) + b"\x02"
    bind = b"\x04" + bytes(6) + b"\x00" + number(3)
    status_change = classic_effect(
        6, [dismiss, life_motion(1, 0, 2), bind, life_motion(0, 0, 2)],
    )
    write_classic_area(folder, status_change, [
        classic_combat_menu("帰宿", node(3, "", [], b"\x00"), 120, classic_image()),
    ])

    def beast(name, attached, uses, *, recycle=False):
        old = classic_combat_card(6, name, 3, life_motion(1, 1))
        if recycle:
            old = old.replace(field("") * 5 + b"\0" + field("") * 2,
                              field("リサイクル") + field("") * 4 + b"\0" + field("") * 2)
        return (b"\x00" + old[1:5 + len(field(name))] + number(50001)
                + old[9 + len(field(name)):-4] + number(4)
                + number(uses) + bytes([not attached]))

    def adventurer(name, stats, beasts, maximum=0):
        flags = bytes(6) + bytes([1, 0, 0, 1]) if maximum else bytes(10)
        bonuses = [2, -3, 4] if maximum else [0] * 3
        portrait = classic_image() + bytes(1)
        return (number(len(portrait)) + portrait + field(name) + number(50000) + flags + number(2)
                + field("TEXT\\n宿の案内役") + number(maximum) * 2 + bytes(8) + b"".join(map(number, bonuses)) + b"".join(map(number, stats)) + bytes(1 + 13 * 4)
                + number(0) * 2 + number(len(beasts)) + b"".join(beasts)
                + number(2) + field("確認済み") + number(1) + field("確認済み") + number(5) + b"\x00")

    traits = [6, 6, 6, 6, 9, 7, -3, 0, 1, 2, 3]
    source = folder / "試験隊.wpt"
    raw = (b" \x00\x00\x00\x05" + adventurer("案内役", traits, [
        beast("付帯する精霊", True, 0), beast("一時召喚", False, 2),
        beast("二度きりの精霊", True, 2), beast("使い切った精霊", True, 1, recycle=True),
    ]) + adventurer("同行者", [6] * 6 + [0] * 5, [], maximum=12) + bytes(3)
        + field("試験隊") + number(0) * 3 + b"\x00")
    source.write_bytes(raw)
    save = folder / "inn.json"
    start = dict(command="start", path=str(folder / "Summary.wsm"), inn_path=str(save))
    click = dict(command="click", id=0)
    view, returned, reloaded = engine_requests(
        dict(start, classic_party_profiles_path=str(source)), click, start,
    )
    assert returned["inn_saved"] and source.read_bytes() == raw
    for result in (view, reloaded):
        first, second = result["skill_members"]
        assert (first["max_hp"], second["max_hp"]) == (29, 12), result
        assert "bind_turns" not in first and "bind_turns" not in second, result
        assert first["beasts"] == [
            dict(name="付帯する精霊", remaining_uses=None),
            dict(name="二度きりの精霊", remaining_uses=2),
            dict(name="使い切った精霊", remaining_uses=1),
        ], first
        assert "beasts" not in second
    members = json.loads(save.read_text(encoding="utf-8"))["party"]["members"]
    assert members[0]["aptitudes"] == dict(physical=traits[:6], mental=traits[6:])
    assert members[0]["coupons"] == {"確認済み": 5}
    assert members[0]["source_profile"] == dict(
        portraits=[list(classic_image() + bytes(1))], description="宿の案内役",
        original_coupons=[["確認済み", 1], ["確認済み", 5]])
    assert members[1]["aptitudes"]["innate"] == dict(flags=64, weaknesses=2, avoidance=2, resistance=-3, defense=4)
    assert members[1]["aptitudes"]["life"] == dict(level=2, maximum=12, coefficient=0.5)

    write_classic_area(folder, status_change, [
        classic_combat_menu("訓練", node(2, "", [], number(1)), 120, classic_image()),
        classic_combat_menu("帰宿", node(3, "", [], b"\x00"), 220, classic_image()),
    ])
    write_classic_area(folder, node(0, "", []), [
        classic_combat_menu("帰宿", node(3, "", [], b"\x00"), 120, classic_image()),
    ], area_id=2)
    (folder / "Mate1.wid").write_bytes(classic_cast("的", 1, hp=1000, max_hp=1000, sleeping=True))
    (folder / "Battle1.wid").write_bytes(
        b"\x01" + bytes(4) + field("付帯召喚の訓練") + number(40001)
        + number(1) + classic_event(-2, node(5, "", [], number(2)))
        + b"\x01" + number(1) + number(1) + number(0)
        + field("") + number(100) + number(250) + number(100) + b"\x00" + field("")
    )
    play = dict(command="start_battle_round")
    leave = play
    return_to_inn = click
    _, _, used, _, _, reloaded = engine_requests(start, click, play, leave, return_to_inn, start)
    assert used["skill_members"][0]["beasts"] == reloaded["skill_members"][0]["beasts"] == [
        dict(name="付帯する精霊", remaining_uses=None),
        dict(name="二度きりの精霊", remaining_uses=1),
        dict(name="使い切った精霊", remaining_uses=0),
    ], (used, reloaded)
    _, _, spent, _, _, reloaded = engine_requests(start, click, play, leave, return_to_inn, start)
    assert spent["skill_members"][0]["beasts"] == reloaded["skill_members"][0]["beasts"] == [
        dict(name="付帯する精霊", remaining_uses=None),
        dict(name="使い切った精霊", remaining_uses=0),
    ], (spent, reloaded)
    summoned = {action["card"]["name"] for action in spent["battle_actions"]
                if action["card"]["kind"] == "beast"}
    assert summoned == {"付帯する精霊", "二度きりの精霊"}, spent


def verify_classic_vanish_target(folder):
    write_summary(folder, 40000, "対象消去と帰宿時の保存を確認します。")
    vanish = b"\x06" + bytes(7)
    end = node(3, "", [], b"\x01")
    def select_member(child):
        return node(12, "", [node(0, "○", [child])], b"\x01\x00")
    remove = classic_effect(0, [life_motion(1, 0, 2), vanish])
    write_classic_area(folder, node(0, "", []), [
        classic_combat_menu("消去", select_member(remove), 120, classic_image()),
        classic_combat_menu("帰宿", end, 220, classic_image()),
        classic_combat_menu("消去して帰宿", select_member(classic_effect(0, [vanish], end)),
                            320, classic_image()),
        classic_combat_menu("戦闘", node(2, "", [], number(1)), 420, classic_image()),
        classic_combat_menu("全員消去", classic_effect(6, [vanish], end), 520, classic_image()),
    ])
    names = ["隊長", "消える人", "三人目"]
    start = dict(command="start", path=str(folder / "Summary.wsm"), member_levels=[2, 2, 2])
    click = dict(command="click", id=0)
    choose_second = dict(command="choose", id=1)
    end_click = dict(click, id=1)
    save = folder / "inn.json"
    saved_start = dict(start, inn_path=str(save))
    initial_save = json.dumps({
        "format": "reiwa-cardwirth-inn", "version": 6,
        "party": {"money": 0, "backpack": [], "members": [
            {"name": name, "level": 2, "coupons": {}} for name in names
        ]},
    }).encode("utf-8")
    save.write_bytes(initial_save)
    _, menu, removed, returned = engine_requests(saved_start, click, choose_second, end_click)
    assert any(choice["id"] == 1 for choice in menu["choices"]), menu
    assert [member.get("name") for member in removed["skill_members"]] == ["隊長", None, "三人目"], removed
    assert removed["skill_members"][1]["vanished"] and removed["members"][1] == {"vanished": True, "card_status": {"vanished": True}}
    assert returned["inn_saved"]
    assert [(r["id"],r["final_slot"]) for r in returned["return_members"]] == [(0,0),(2,1)], returned
    def saved_members():
        return [member["name"] for member in json.loads(save.read_text(encoding="utf-8"))["party"]["members"]]
    assert saved_members() == ["隊長", "三人目"]
    album = engine_requests(dict(command="inn_album", inn_path=str(save)))[0]["entries"]
    assert [(entry["name"], entry["level"]) for entry in album] == [("消える人", 2)], album
    assert "＿死亡" in album[0]["coupons"]
    _, reopened = engine_requests(dict(command="start", path=start["path"], inn_path=str(save)), click)
    assert [choice["label"] for choice in reopened["choices"][:2]] == ["隊長", "三人目"], reopened

    suppressed = json.loads(initial_save)
    suppressed["party"]["members"][1]["coupons"]["＿消滅予約"] = 0
    save.write_text(json.dumps(suppressed), encoding="utf-8")
    _, _, _, returned = engine_requests(saved_start, click, choose_second, end_click)
    assert returned["inn_saved"] and saved_members() == ["隊長", "三人目"]
    assert not engine_requests(dict(command="inn_album", inn_path=str(save)))[0]["entries"]

    save.write_bytes(initial_save)
    (folder / "mode.ini").write_text(
        "[Compatibility]\nenableVanishMemberCancellation=True\n", encoding="ascii",
    )
    _, _, returned = engine_requests(saved_start, dict(click, id=2), choose_second)
    assert returned["inn_saved"] and saved_members() == names
    assert [r["id"] for r in returned["return_members"]] == [0,1,2], returned
    assert not engine_requests(dict(command="inn_album", inn_path=str(save)))[0]["entries"]
    _, _, _, returned = engine_requests(saved_start, click, choose_second, end_click)
    assert returned["inn_saved"] and saved_members() == ["隊長", "三人目"]
    previous_save = save.read_bytes()
    _, over = engine_requests(dict(command="start", path=start["path"], inn_path=str(save)), dict(click, id=4))
    assert over["phase"] == "game_over" and save.read_bytes() == previous_save, over

    (folder / "mode.ini").unlink()
    (folder / "Mate1.wid").write_bytes(classic_cast("消える的", 1))
    (folder / "Mate2.wid").write_bytes(
        classic_cast("残る的", 2, hp=1000, max_hp=1000, sleeping=True),
    )
    blade = classic_combat_card(3, "消去のカード", 3, vanish)
    (folder / "Item1.wid").write_bytes(blade)
    death = classic_event(1, classic_message("消えた敵の死亡イベント"))
    (folder / "Battle1.wid").write_bytes(
        b"\x01" + bytes(4) + field("対象消去") + number(40001)
        + number(1) + classic_event(5, node(27, "", [], number(1) + number(1) + b"\x02"))
        + b"\x01" + number(2)
        + number(1) + number(1) + death + field("") + number(100) + number(250) + number(100) + b"\x00"
        + number(2) + number(0) + field("") + number(100) + number(350) + number(100) + b"\x00"
        + field("")
    )
    begin = dict(click, id=3)
    _, battle = engine_requests(start, begin)
    hand = next(index for index, card in enumerate(battle["battle_hands"][0])
                if card["name"] == "消去のカード")
    order = dict(command="set_battle_action", member_slot=0, hand_index=hand, enemy_id=0)
    _, _, _, death_message, after = engine_requests(
        start, begin, order, dict(command="start_battle_round"), CHOOSE,
    )
    assert death_message["message"] == "消えた敵の死亡イベント", death_message
    assert [enemy["id"] for enemy in after["battle"]["enemies"]] == [1], after

    (folder / "Battle1.wid").write_bytes(
        b"\x01" + bytes(4) + field("対象消去による敗北") + number(40001)
        + number(2) + classic_event(5, classic_effect(6, [vanish]))
        + classic_event(3, node(6, "", [end], field("") + classic_multiline("敗北イベント")))
        + b"\x01" + number(1) + number(2) + number(0)
        + field("") + number(100) + number(350) + number(100) + b"\x00" + field("")
    )
    _, defeated, over = engine_requests(
        dict(command="start", path=start["path"], inn_path=str(save)), begin, CHOOSE,
    )
    assert defeated["message"] == "敗北イベント", defeated
    assert over["phase"] == "game_over" and save.read_bytes() == previous_save, over


def verify_classic_vanished_card_owner(folder):
    write_summary(folder, 40000, "カードの使用者が消去されたときの使用回数を確認します。")
    vanish = b"\x06" + bytes(7)
    for index, (name, rarity, motion) in enumerate([
        ("消去するプレミアカード", 2, vanish),
        ("残るプレミアカード", 2, life_motion(0, 1)),
        ("レアカード", 1, life_motion(0, 1)),
    ], 1):
        card = classic_combat_card(3, name, 1, motion, rarity=rarity)
        offset = 5 + len(field(name))
        card = card[:offset] + number(40000 + index) + card[offset + 4:]
        (folder / f"Item{index}.wid").write_bytes(card)
    gifts = node(0, "", [])
    for item in reversed(range(1, 4)):
        gifts = node(27, "", [gifts], number(item) + number(1) + b"\x02")
    write_classic_area(folder, gifts)
    start = dict(command="start", path=str(folder / "Summary.wsm"), member_levels=[2, 2])
    use = dict(command="use_item", member_slot=0, item_index=0)
    use_other = dict(use, member_slot=1, item_index=1)
    initial, after, refused, other = engine_replies(start, use, use, use_other)
    assert all("result" in reply for reply in (initial, after, other)), (initial, after, other)
    assert "error" in refused, refused
    assert after["result"]["skill_members"][0]["vanished"]
    assert [card["name"] for card in after["result"]["backpack"]] == ["残るプレミアカード"]
    assert other["result"]["item_used"]["member_slot"] == 1


def verify_classic_companion_vanish(folder):
    write_summary(folder, 40000, "同行者の対象消去を確認します。")
    write_classic_area(folder, node(26, "", [node(2, "", [], number(1))], number(2)))
    (folder / "Mate1.wid").write_bytes(classic_cast("的", 1, hp=1000, max_hp=1000, sleeping=True))
    (folder / "Mate2.wid").write_bytes(classic_cast("案内人", 2, beasts=[
        classic_combat_card(6, "姿を消す精霊", 1, b"\x06" + bytes(7)),
    ]))
    (folder / "Battle1.wid").write_bytes(
        b"\x01" + bytes(4) + field("同行者の対象消去") + number(40001)
        + number(0) + b"\x01" + number(1) + number(1) + number(0)
        + field("") + number(100) + number(250) + number(100) + b"\x00" + field("")
    )
    start = dict(command="start", path=str(folder / "Summary.wsm"), member_levels=[2, 2])
    play = dict(command="start_battle_round")
    opening, after, following = engine_requests(start, play, play)
    assert opening["companions"] == [dict(id=2, name="案内人")], opening
    assert after["companions"] == following["companions"] == [], (after, following)
    (folder / "mode.ini").write_text("[Compatibility]\nengine=1.50\n", encoding="ascii")
    _, after, following = engine_requests(start, play, play)
    assert after["companions"] == following["companions"] == opening["companions"]
    assert all(action["actor"]["side"] != "companion" for action in following.get("battle_actions", []))


def verify_classic_time_defeat(folder):
    write_summary(folder, 40000, "戦闘イベントの時間経過による敗北を確かめます。")
    write_classic_area(folder, node(2, "", [], number(1)))
    (folder / "Mate1.wid").write_bytes(classic_cast("番人", 1, hp=1000, max_hp=1000))
    reverse = node(32, "", [
        node(45, "", [classic_message("敗北処理で中断される会話")]),
    ], field("：Ｒ") + number(0) + b"\x02")
    (folder / "Battle1.wid").write_bytes(
        b"\x01" + bytes(4) + field("敗北確認") + number(40001)
        + number(2) + classic_event(5, reverse) + classic_event(3, classic_message("敗北イベント"))
        + b"\x01" + number(1) + number(1) + number(0)
        + field("") + number(100) + number(250) + number(100) + b"\x00" + field("")
    )
    save = folder / "inn.json"
    start = dict(command="start", path=str(folder / "Summary.wsm"), inn_path=str(save), member_levels=[2])
    message, defeat = engine_requests(start, CHOOSE)
    assert message["message"] == "敗北イベント", message
    assert defeat["phase"] == "battle_defeat" and defeat["finished"], defeat
    assert not save.exists()


def write_event_end_fixture(folder):
    write_summary(folder, 70000, "技能喪失、戦闘判定、ゲームオーバーを確認します。")
    (folder / "Skill1.wid").write_bytes(skill_wid(folder.name))

    def in_battle(yes, no):
        return next_node(63, children=[next_node(0, "○", [yes]), next_node(0, "×", [no])])

    def lose_skill(count, scope, child):
        return next_node(35, children=[child], payload=bytes([1, count, scope]))

    absent = next_node(21, children=[
        next_message("技能が残っています。", name="○"),
        next_message("技能をすべて失いました。", name="×"),
    ], payload=b"\1\1\4")
    grant = next_node(28, children=[
        next_message("全員に技能を2枚ずつ配りました。"),
    ], payload=b"\1\2\2")
    write_next_area(folder, in_battle(
        next_message("開始時の判定エラーです。"), next_message("探索中です。"),
    ), [
        next_menu("技能を配る", grant, 35),
        next_menu("技能を1枚失う", lose_skill(1, 2, next_message("全員が技能を1枚ずつ失いました。")), 145),
        next_menu("技能をすべて失う", lose_skill(0, 2, absent), 245),
        next_menu("戦闘中に終了", next_node(2, payload=b"\1"), 365),
        next_menu("ゲームオーバー", next_node(4), 465),
        next_menu("敗北イベントなし", next_node(2, payload=b"\2"), 530),
    ])
    opening = in_battle(
        next_message("戦闘中です。", next_node(4)), next_message("戦闘中の判定エラーです。"),
    )
    defeat = in_battle(
        next_message("敗北時の判定エラーです。"),
        next_message("ゲームオーバー後に敗北イベントへ進みました。"),
    )
    (folder / "Mate1.wid").write_bytes(cast("番人", 1, False))
    (folder / "Battle1.wid").write_bytes(battle("敗北確認", 1, [
        event(opening, ignition=5), event(defeat, ignition=3),
    ], [enemy(1, 250)]))
    (folder / "Battle2.wid").write_bytes(battle("強制敗北", 2, [
        event(next_node(4), ignition=5),
    ], [enemy(1, 250)]))
    return folder / "Summary.wsm"


def verify_event_end_fixture(summary):
    start = dict(command="start", path=str(summary), party_size=2, member_levels=[2, 2])

    def click(index):
        return dict(command="click", id=index)

    def skill_counts(view):
        return [len(member["skills"]) for member in view["skill_members"]]

    opening, _, _, granted, _, removed, cleared_msg, cleared, combat, game_over = engine_requests(
        start, CHOOSE, click(0), CHOOSE, click(1), CHOOSE, click(2), CHOOSE,
        click(3), CHOOSE,
    )
    assert opening["message"] == "探索中です。"
    assert skill_counts(granted) == [2, 2]
    assert skill_counts(removed) == [1, 1]
    assert skill_counts(cleared) == [0, 0] and cleared_msg["message"] == "技能をすべて失いました。"
    assert combat["message"] == "戦闘中です。"
    assert game_over["phase"] == "game_over" and game_over["finished"]
    _, _, exploration_game_over = engine_requests(start, CHOOSE, click(4))
    assert exploration_game_over["phase"] == "game_over" and exploration_game_over["finished"]
    _, _, terminal = engine_requests(start, CHOOSE, click(5))
    assert terminal["phase"] == "game_over" and terminal["finished"]


def verify_classic_event_end(folder):
    write_summary(folder, 40000, "戦闘中かどうかと強制敗北を確認します。")
    start = dict(command="start", path=str(folder / "Summary.wsm"), member_levels=[2])
    battle_start = node(2, "", [], number(1))
    write_classic_area(folder, node(63, "", [
        classic_message("開始時の判定エラーです。"),
        node(0, "×", [battle_start]),
    ]))
    (folder / "Mate1.wid").write_bytes(classic_cast("番人", 1, hp=1000, max_hp=1000))
    in_battle = node(63, "", [
        node(0, "○", [node(4, "", [])]),
        node(0, "×", [classic_message("戦闘中の判定エラーです。")]),
    ])
    (folder / "Battle1.wid").write_bytes(
        b"\x01" + bytes(4) + field("敗北確認") + number(40001)
        + number(2) + classic_event(5, in_battle) + classic_event(3, classic_message("敗北イベント"))
        + b"\x01" + number(1) + number(1) + number(0)
        + field("") + number(100) + number(250) + number(100) + b"\x00" + field("")
    )
    message, returned = engine_requests(start, CHOOSE)
    assert message["message"] == "敗北イベント" and returned["phase"] == "area"
    write_classic_area(folder, node(4, "", []))
    end, = engine_requests(start)
    assert end["phase"] == "game_over" and end["finished"]


def verify_checkpoint(folder):
    write_summary(folder, 70000, "NEXTの保存と再開を確認します。")
    summary = folder / "Summary.wsm"
    (folder / "Skill1.wid").write_bytes(skill_wid(folder.name)[:-1] + b"\0")
    (folder / "Beast1.wid").write_bytes(
        card(folder, 6, 1, BEAST, 3, life_motion(1, 1), uses=3)
    )
    item = card(folder, 3, 1, ENEMY_ITEM, 3, life_motion(1, 1), uses=2)
    (folder / "Mate1.wid").write_bytes(cast("案内人", 1, False, [item]))
    writes = next_node(31, children=[next_node(28, payload=b"\1\1\3")], payload=b"\5")
    damage = effect(2, life_motion(0, 7), writes)
    join = next_node(26, children=[damage], payload=b"\1")
    opening = next_node(7, children=[join], payload=next_text("DefInn.mid"))
    to_area = next_node(5, payload=b"\2")
    write_next_area(folder, next_node(31, payload=b"\7"), [next_menu("奥へ", to_area, 120)])
    group = "移動組"
    unlock = next_node(78, payload=b"\0")
    lock = next_node(78, payload=b"\2")
    move = next_node(77, children=[unlock],
                     payload=next_text(group) + b"\0\1\1" + compact(60) + compact(0))
    select = next_node(70, payload=b"\4\0", children=[
        next_node(0, "○", children=[next_node(28, payload=b"\1\1\0")]),
        next_message("同行者が見つかりません。", name="×"),
    ])
    prepare = next_node(30, children=[select], payload=b"\1\1\2")
    speaker = next_node(6, payload=b"\1" + next_text("??Selected") + next_text("#I です。"))
    talk = next_node(70, payload=b"\4\0", children=[
        next_node(0, "○", children=[speaker]),
        next_message("同行者が見つかりません。", name="×"),
    ])
    write_next_area(folder, opening, [
        next_menu("保存を禁止", lock, 40),
        next_menu("解除して移動", move, 130, group=group),
        next_menu("召喚して同行者を選ぶ", prepare, 230),
        next_menu("話者を調べる", talk, 340),
        next_menu("宿へ戻る", next_node(3, payload=b"\0"), 460),
    ], area_id=2, auto_arrange=False)

    inn = folder / "inn.json"
    start = dict(command="start", path=str(summary), inn_path=str(inn), party_size=1)
    save = dict(command="save_adventure")
    suspend = dict(command="suspend")
    resume = dict(command="resume", inn_path=str(inn))

    def click(index):
        return dict(command="click", id=index)

    use = dict(command="use_skill", member_slot=0, skill_index=0)
    first, learning, ready, used, locked, no_save, no_suspend = engine_replies(
        start, click(0), CHOOSE, use, click(0), save, suspend,
    )
    assert first["result"]["money"] == 7 and learning["result"]["phase"] == "skill_learning"
    assert learning["result"]["can_save"] and not inn.exists()
    assert locked["result"]["can_save"] is False
    assert all("disabled saving" in reply["error"] for reply in (no_save, no_suspend))
    assert used["result"]["skill_members"][0]["skills"][0]["remaining_uses"] == (
        ready["result"]["skill_members"][0]["skills"][0]["remaining_uses"] - 1
    )

    inventory = dict(command="adventure_inventory")
    *_, outside_camp = engine_replies(start, inventory)
    assert "camp is not open" in outside_camp["error"]

    *_, prepared, camp, carried, saved, suspended = engine_requests(
        start, click(0), CHOOSE, use, click(0), click(1), click(2),
        dict(command="open_camp"), inventory, save, suspend,
    )
    assert camp["camp_open"] and camp["can_save"]
    assert len(carried["pockets"]) == 1
    assert any(card["kind"] == "skill" for card in carried["pockets"][0])
    assert saved["adventure_saved"] and suspended["phase"] == "suspended"
    snapshot = json.loads(inn.read_bytes())
    assert snapshot["party"]["money"] == 0
    guide, = snapshot["next_checkpoint"]["companions"]
    assert len(guide["items"]) == len(guide["skills"]) == 1
    assert prepared["skill_members"][0]["beasts"] == [{"name": BEAST, "remaining_uses": 3}]
    assert "use resume" in engine_replies(start)[0]["error"]

    resumed, closed, spoken, _, returned = engine_requests(
        resume, dict(command="close_camp"), click(3), CHOOSE, click(4),
    )
    for field in ("cards", "companions", "skill_members", "members", "money"):
        assert resumed[field] == prepared[field], field
    assert Path(resumed["scenario_path"]).samefile(summary)
    assert resumed["cards"][1]["x"] == 160 and resumed["money"] == 12
    assert resumed["bgm"] == ["DefInn.mid"] and resumed["camp_open"] and not closed["camp_open"]
    assert spoken["speaker_companion_id"] == 1 and returned["inn_saved"]
    snapshot = json.loads(inn.read_bytes())
    assert snapshot["party"]["money"] == 12 and "next_checkpoint" not in snapshot
    assert "no saved NEXT adventure" in engine_replies(resume)[0]["error"]

    baseline = snapshot
    _, suspended = engine_requests(start, suspend)
    assert suspended["phase"] == "suspended"
    info = dict(command="inn_get", inn_path=str(inn))
    old_revision = engine_replies(info)[0]["result"]["revision"]
    # A different connection replaces the checkpoint after the UI began
    # confirming the prior version. The prior revision must not erase it.
    _, _, suspended = engine_requests(resume, dict(command="open_camp"), suspend)
    assert suspended["phase"] == "suspended"
    before_discard = inn.read_bytes()
    current = engine_replies(info)[0]["result"]
    assert current["revision"] != old_revision and current["supports_revisioned_discard"]
    discard_old = dict(command="discard_adventure", inn_path=str(inn), revision=old_revision)
    assert "changed by another session" in engine_replies(discard_old)[0]["error"]
    assert inn.read_bytes() == before_discard
    checkpoint = json.loads(before_discard)["next_checkpoint"]
    assert checkpoint["inn_state"]["party"]["money"] == 19
    summary.rename(folder / "Summary.moved")
    assert "error" in engine_replies(resume)[0]

    other = folder / "別の冒険"
    write_summary(other, 70000, "復旧した宿で別の冒険を始めます。")
    write_next_area(other, next_node(0))
    other_start = dict(start, path=str(other / "Summary.wsm"))
    assert "discard_adventure" in engine_replies(other_start)[0]["error"]

    command = [sys.executable, "-X", "utf8", ROOT / "clients" / "list.py",
               "--discard-adventure", inn, ENGINE]
    cancelled = subprocess.run(command, input="\n", capture_output=True, encoding="utf-8",
                               check=True, timeout=15)
    assert "中止しました" in cancelled.stdout and inn.read_bytes() == before_discard
    discarded = subprocess.run(command, input="y\n", capture_output=True, encoding="utf-8",
                               check=True, timeout=15)
    assert "宿に戻りました" in discarded.stdout and json.loads(inn.read_bytes()) == baseline
    recovered, = engine_requests(other_start)
    assert recovered["money"] == baseline["party"]["money"]
    discard = dict(command="discard_adventure", inn_path=str(inn))
    assert "no saved adventure" in engine_replies(discard)[0]["error"]


def verify_interaction_checkpoint(folder):
    summary = write_fixture(folder)
    inn = folder / "interaction-inn.json"
    start = dict(command="start", path=str(summary), inn_path=str(inn), party_size=2,
                 member_levels=[2, 2], member_names=["first", "second"])
    resume = dict(command="resume", inn_path=str(inn))
    suspend = dict(command="suspend")
    click = dict(command="click", id=0)
    before, suspended = engine_requests(start, suspend)
    assert before["phase"] == "message" and before["can_save"], before
    assert suspended["phase"] == "suspended"
    checkpoint = json.loads(inn.read_bytes())["next_checkpoint"]
    assert checkpoint["version"] == 2 and checkpoint["pending"]["frames"]
    after, ready, entered = engine_requests(resume, CHOOSE, click)
    for key in ("message", "choices", "members"):
        assert after[key] == before[key], key
    assert len(ready["members"][0]["items"]) == 2, ready
    assert entered["phase"] == "battle" and entered["can_save"], entered
    assert "auto_advance_choice" not in entered

    order = dict(command="set_battle_action", member_slot=0, hand_index=2)
    # Resume the original prompt again, set an action from the actual hand
    # and suspend without running the selected action.
    _, _, entered = engine_requests(resume, CHOOSE, click)
    order["hand_index"] = next(i for i, card in enumerate(entered["battle_hands"][0])
                               if card["name"] == ATTACK)
    # Keep the second member from defeating an enemy before the saved card is used.
    exchange_second = dict(command="set_battle_action", member_slot=1, hand_index=0)
    _, _, _, _, selected, suspended = engine_requests(resume, CHOOSE, click, exchange_second, order, suspend)
    assert selected["can_save"] and suspended["phase"] == "suspended"
    restored, usage = engine_requests(resume, dict(command="start_battle_round"))
    for key in ("battle_hands", "battle_orders", "battle", "members", "skill_members"):
        assert restored.get(key) == selected.get(key), (key, restored.get(key), selected.get(key))
    assert usage["message"] == "攻撃カードの使用時イベントです。", usage
    assert usage["auto_advance_choice"] == 0

    # A card event can itself wait for UI input while a battle is resolving.
    # Continue both the card's effect and the remaining battle event sequence
    # after a completely new process (rather than replaying the chosen action).
    _, during_use, paused = engine_requests(resume, dict(command="start_battle_round"), suspend)
    assert during_use["can_save"] and paused["phase"] == "suspended", during_use
    restored_use, during_keycode, paused_again = engine_requests(resume, CHOOSE, suspend)
    assert restored_use["message"] == during_use["message"]
    assert restored_use["auto_advance_choice"] == 0
    assert during_keycode["message"] == "戦闘が攻撃のキーコードに反応しました。"
    assert paused_again["phase"] == "suspended"
    restored_keycode, *continuations = engine_requests(resume, *([CHOOSE] * 5))
    assert restored_keycode["message"] == during_keycode["message"]
    assert [r["message"] for r in continuations[:-1]] == [
        "番人が攻撃のキーコードに反応しました。", "番人の死亡時イベントです。",
        "番人の死亡時イベントです。", "カードの訓練に勝利しました。",
    ]
    assert not continuations[-1]["members"][0].get("items") or all(
        item["name"] != ATTACK for item in continuations[-1]["members"][0]["items"])

    # Files changed since suspension must be rejected without changing the inn.
    saved = inn.read_bytes()
    area = folder / "Area1.wid"
    area.write_bytes(area.read_bytes() + b"edited")
    rejected, = engine_replies(resume)
    assert "changed" in rejected["error"] and inn.read_bytes() == saved, rejected


def verify_lock_at_interaction(folder):
    write_summary(folder, 70000, "NEXT checkpoint lock")
    summary = folder / "Summary.wsm"
    lock = next_node(78, payload=b"\2", children=[next_message("Locked")])
    write_next_area(folder, lock)
    inn = folder / "lock.json"
    first, denied = engine_replies(dict(command="start", path=str(summary), inn_path=str(inn), party_size=1),
                                  dict(command="suspend"))
    assert first["result"]["phase"] == "message"
    assert not first["result"]["can_save"] and "disabled saving" in denied["error"]
    assert not inn.exists()


def verify_package_manual_checkpoint(folder):
    from defeat_acceptance import saved_inn
    from engine_test_client import engine_requests as raw_requests
    write_summary(folder, 70000, "NEXT package manual checkpoint")
    summary = folder / "Summary.wsm"
    package = number(7) + next_text("Pack") + b"\1\1" + tree(next_message("Inside"))
    (folder / "Package1.wid").write_bytes(package)
    call = next_node(54, children=[next_message("Returned")], payload=b"\1")
    write_next_area(folder, call)
    inn = folder / "manual-inn.json"
    baseline = saved_inn(inn)
    get = dict(command="inn_get", inn_path=str(inn))
    revision = raw_requests(get)[0]["result"]["revision"]
    edit = dict(edit_id="d1" * 16)
    assert "result" in raw_requests(dict(get, command="inn_edit_begin", revision=revision, **edit))[0]
    prompt, suspended = engine_requests(dict(get, command="start", path=str(summary), **edit),
                                        dict(command="suspend"))
    assert prompt["message"] == "Inside" and prompt["can_save"] and suspended["phase"] == "suspended"
    assert inn.read_bytes() == baseline
    prompt, returned = engine_requests(dict(get, command="resume", **edit), CHOOSE)
    assert prompt["message"] == "Inside" and returned["message"] == "Returned"
    assert inn.read_bytes() == baseline


def verify_foreign_wsn_checkpoint(folder):
    from defeat_acceptance import saved_inn
    write_summary(folder, 70000, "NEXT foreign card checkpoint")
    write_next_area(folder, next_node(0), [next_menu("Return", next_node(3, payload=b"\0"), 200)])
    summary = folder / "Summary.wsm"
    inn = folder / "foreign-inn.json"
    card = """<ItemCard><Property><Id>1</Id><Name>Imported WSN card</Name>
<Target>None</Target><UseLimit max="10">10</UseLimit></Property>
<Variants><Variant defaulttype="Number" defaultvalue="0" initialize="None"><Name>counter</Name></Variant></Variants>
<Events><Event><Contents><ContentsLine><Start/>
<Set type="Variant" variant="counter"><Expression>VAR("counter") + 7</Expression></Set>
<Talk type="Message"><Text>Counter @counter@</Text></Talk>
<Set type="Variant" variant="counter"><Expression>VAR("counter") + 2</Expression></Set>
<Talk type="Message"><Text>Counter @counter@</Text></Talk>
</ContentsLine></Contents></Event></Events></ItemCard>"""
    old = json.loads(saved_inn(inn))
    old["party"]["members"][0]["items"] = [dict(id=1, name="Imported WSN card", quantity=1,
        origin=str(folder / "offline.wsn"), wsn=dict(xml=card, image=[], scenario=["Origin", "Author"]))]
    inn.write_text(json.dumps(old), encoding="utf-8")
    start = dict(command="start", path=str(summary), inn_path=str(inn))
    resume = dict(command="resume", inn_path=str(inn))
    use = dict(command="use_item", member_slot=0, item_index=0)
    suspend = dict(command="suspend")
    _, before, paused = engine_requests(start, use, suspend)
    assert before["message"] == "Counter 7" and before["can_save"], before
    assert paused["phase"] == "suspended"
    resumed, during, paused = engine_requests(resume, CHOOSE, suspend)
    assert resumed["message"] == "Counter 7" and during["message"] == "Counter 9"
    assert during["can_save"] and paused["phase"] == "suspended"
    resumed, _, again = engine_requests(resume, CHOOSE, use)
    assert resumed["message"] == "Counter 9" and again["message"] == "Counter 16", again
    finished, returned = engine_requests(resume, CHOOSE, dict(command="click", id=0))[-2:]
    assert returned["inn_saved"]
    assert finished["members"][0]["items"][0]["remaining_uses"] == 9

    # An imported WSN skill uses the same local-variable checkpoint path.
    skill = dict(id=1, name="Imported WSN card", learned=True, next_wid=[],
                 origin=str(folder / "offline.wsn"),
                 wsn=dict(xml=card.replace("ItemCard", "SkillCard"), image=[],
                          scenario=["Origin", "Author"]))
    old["party"]["members"][0]["items"] = []
    old["party"]["members"][0]["skills"] = [skill]
    inn.write_text(json.dumps(old), encoding="utf-8")
    use_skill = dict(command="use_skill", member_slot=0, skill_index=0)
    _, before, paused = engine_requests(start, use_skill, suspend)
    assert before["message"] == "Counter 7" and before["can_save"]
    assert paused["phase"] == "suspended"
    resumed, later = engine_requests(resume, CHOOSE)
    assert resumed["message"] == "Counter 7" and later["message"] == "Counter 9"

    # The restored active beast must share its local state with the exact
    # attached beast instance, so a later invocation sees its prior changes.
    old["party"]["members"][0]["skills"] = []
    beast_xml = card.replace("ItemCard", "BeastCard").replace(
        '<UseLimit max="10">10</UseLimit>', '<UseLimit>5</UseLimit><Attachment>True</Attachment>')
    old["party"]["members"][0]["wsn_attachments"] = [dict(id=1,
        name="Imported WSN card", quantity=1, origin=str(folder / "offline.wsn"),
        wsn=dict(xml=beast_xml, image=[], scenario=["Origin", "Author"]))]
    inn.write_text(json.dumps(old), encoding="utf-8")
    write_next_area(folder, next_node(0), [next_menu("Fight", next_node(2, payload=b"\1"), 200)])
    (folder / "Battle1.wid").write_bytes(battle("Beast test", 1, [], [enemy(1, 220)]))
    (folder / "Mate1.wid").write_bytes(cast("Sleeping target", 1, True))
    run_round = dict(command="start_battle_round")
    exchange = lambda slot: dict(command="set_battle_action", member_slot=slot, hand_index=0)
    *_, during, paused = engine_requests(start, dict(command="click", id=0), exchange(0), exchange(1), run_round, suspend)
    assert during["message"] == "Counter 7" and during["can_save"]
    assert paused["phase"] == "suspended"
    restored, during, next_round, *_, again = engine_requests(resume, CHOOSE, CHOOSE,
        exchange(0), exchange(1), run_round)
    assert restored["message"] == "Counter 7" and during["message"] == "Counter 9"
    assert next_round["phase"] == "battle" and again["message"] == "Counter 16", again


def verify_linked_wsn_checkpoint(folder):
    from defeat_acceptance import saved_inn
    from zipfile import ZipFile
    write_summary(folder, 70000, "NEXT linked WSN checkpoint")
    write_next_area(folder, next_node(0))
    summary, inn, source = [folder / name for name in ("Summary.wsm", "linked-inn.json", "source.wsn")]

    def publish_beast(name):
        with ZipFile(source, "w") as zip:
            zip.writestr("Summary.xml", "<Summary/>")
            zip.writestr("BeastCard/7.xml", f"""<BeastCard><Property><Id>7</Id>
<Name>{name}</Name><Target>None</Target><UseLimit>1</UseLimit></Property></BeastCard>""")

    publish_beast("Original beast")
    card = """<ItemCard><Property><Id>1</Id><Name>Linked item</Name>
<Target>None</Target><UseLimit max="5">5</UseLimit></Property>
<Motions><Motion type="SummonBeast" element="All"><Beasts><BeastCard>
<Property><LinkId>7</LinkId></Property></BeastCard></Beasts></Motion></Motions>
<Events><Event><Contents><Talk type="Message"><Text>Linked card prompt</Text></Talk>
</Contents></Event></Events></ItemCard>"""
    old = json.loads(saved_inn(inn))
    old["party"]["members"][0]["items"] = [dict(id=1, name="Linked item", quantity=1,
        origin=str(source), wsn=dict(xml=card, image=[], scenario=["Origin", "Author"]))]
    inn.write_text(json.dumps(old), encoding="utf-8")
    _, prompt, paused = engine_requests(dict(command="start", path=str(summary), inn_path=str(inn)),
        dict(command="use_item", member_slot=0, item_index=0), dict(command="suspend"))
    assert prompt["message"] == "Linked card prompt" and paused["phase"] == "suspended"
    resume = dict(command="resume", inn_path=str(inn))
    assert engine_requests(resume)[0]["message"] == prompt["message"]
    saved = inn.read_bytes()
    publish_beast("Revised beast")
    refused, = engine_replies(resume)
    assert "linked WSN card records changed" in refused["error"] and inn.read_bytes() == saved, refused



def verify_selected_battle_dialogue(folder, *, classic):
    """A selected enemy's dialogue still uses its own coupon/portrait after a wait."""
    marker = "番人の目印"
    special = "選ばれた番人の台詞"
    ending = "番人は選択されたまま"
    def dialogue(label, rows, child=None):
        children = [] if child is None else [child]
        if classic:
            payload = b"\0" + number(len(rows)) + b"".join(
                classic_multiline(value) for pair in rows for value in pair)
            return node(40, label, children, payload)
        payload = b"\0" + compact(len(rows)) + b"".join(
            next_text(value) for pair in rows for value in pair)
        return next_node(40, label, children, payload + b"\1")

    repeat = dialogue("", [(marker, ending)])
    line = dialogue("", [(marker, special), ("", "別の人物の台詞")], repeat)
    write_summary(folder, 40000 if classic else 70000, "戦闘で選択したキャラクターの台詞")
    if classic:
        wait = node(10, "", [line], number(1))
        grant = node(32, "○", [wait], field(marker) + number(1) + b"\0")
        select = node(70, "", [grant], b"\2\0")
        (folder / "Mate1.wid").write_bytes(classic_cast("番人", 1))
        (folder / "Battle1.wid").write_bytes(
            b"\1" + bytes(4) + field("戦闘台詞") + number(40001)
            + number(1) + classic_event(4, select)
            + b"\1" + number(1) + number(1) + number(0)
            + field("") + number(100) + number(250) + number(100) + b"\0" + field("")
        )
        write_classic_area(folder, node(0, "", []), [
            classic_combat_menu("戦闘開始", node(2, "", [], number(1)), 250, number(0)),
        ])
    else:
        wait = next_node(10, children=[line], payload=compact(2))
        grant = next_node(32, "○", [wait], next_text(marker) + b"\2\0\0")
        select = next_node(70, children=[grant], payload=b"\2\0")
        (folder / "Mate1.wid").write_bytes(cast("番人", 1, False))
        (folder / "Battle1.wid").write_bytes(
            battle("戦闘台詞", 1, [event(select, ignition=4)], [enemy(1, 250)])
        )
        write_next_area(folder, next_node(0), [
            next_menu("戦闘開始", next_node(2, payload=b"\1"), 250),
        ])

    from script_wait import Client

    for yield_waits in (False, True):
        with Client() as client:
            client.result("start", path=str(folder / "Summary.wsm"),
                          party_size=2, member_levels=[2, 3], yield_waits=yield_waits)
            client.result("click", id=0)
            first = client.result("start_battle_round")
            if yield_waits:
                first = client.result("ack_wait", wait_id=first["wait_id"])
            second = client.result("choose", id=0)
            for response, expected in ((first, special), (second, ending)):
                assert response["message"] == expected, response
                assert response["speaker_enemy_id"] == 0 and "speaker_slot" not in response, response


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fixtures", type=Path)
    parser.add_argument("--event-end-fixture", type=Path)
    parser.add_argument("--classic-branch-fixture", type=Path)
    parser.add_argument("--classic-condition-fixture", type=Path)
    parser.add_argument("--classic-search-fixture", type=Path)
    parser.add_argument("--classic-beast-fixture", type=Path)
    parser.add_argument("--classic-skill-fixture", type=Path)
    args = parser.parse_args()
    if args.classic_skill_fixture:
        verify_classic_skill_fixture(write_classic_skill_fixture(args.classic_skill_fixture))
    elif args.classic_beast_fixture:
        verify_classic_beast_fixture(write_classic_beast_fixture(args.classic_beast_fixture))
    elif args.classic_search_fixture:
        verify_classic_search_fixture(write_classic_search_fixture(args.classic_search_fixture))
    elif args.classic_condition_fixture:
        conditions = write_classic_condition_fixture(args.classic_condition_fixture)
        verify_classic_level_branch(conditions)
        verify_classic_status_branch(conditions)
        verify_classic_round_branch(conditions)
    elif args.classic_branch_fixture:
        verify_classic_branch_fixture(write_classic_branch_fixture(args.classic_branch_fixture))
    elif args.event_end_fixture:
        verify_event_end_fixture(write_event_end_fixture(args.event_end_fixture))
    elif args.fixtures:
        verify_fixture(write_fixture(args.fixtures / TITLE))
        write_classic_fixture(args.fixtures / CLASSIC_TITLE)
        verify_companion_fixture(write_companion_fixture(args.fixtures / COMPANION_TITLE))
    else:
        with tempfile.TemporaryDirectory() as folder:
            verify_fixture(write_fixture(Path(folder) / TITLE))
            verify_companion_fixture(write_companion_fixture(Path(folder) / COMPANION_TITLE))
            verify_classic_fixture(write_classic_fixture(Path(folder) / CLASSIC_TITLE, check_packages=True))
            verify_selected_battle_dialogue(Path(folder) / "Classic selected dialogue", classic=True)
            verify_selected_battle_dialogue(Path(folder) / "NEXT selected dialogue", classic=False)
            verify_classic_effect_visual(Path(folder) / "Classic Effect")
            verify_classic_item_grant(Path(folder) / "クラシック道具配布")
            verify_classic_information_cards(Path(folder) / "クラシック情報カード")
            verify_classic_branch_fixture(write_classic_branch_fixture(Path(folder) / "クラシック分岐"))
            conditions = write_classic_condition_fixture(Path(folder) / "クラシック条件分岐")
            verify_classic_level_branch(conditions)
            verify_classic_status_branch(conditions)
            verify_classic_round_branch(conditions)
            verify_classic_search_fixture(write_classic_search_fixture(Path(folder) / "クラシック選択と所持"))
            verify_classic_beast_fixture(write_classic_beast_fixture(Path(folder) / "クラシック召喚獣"))
            verify_classic_skill_fixture(write_classic_skill_fixture(Path(folder) / "クラシック技能"))
            verify_classic_battle_skill_learning(Path(folder) / "戦闘中の技能習得")
            verify_classic_area_summon(Path(folder) / "クラシック召喚の引継ぎ")
            verify_classic_companion_rounds(Path(folder) / "同行者の戦闘")
            verify_classic_party_profiles(Path(folder) / "クラシック冒険者の取り込み")
            verify_classic_time_defeat(Path(folder) / "クラシック時間経過と敗北")
            verify_classic_event_end(Path(folder) / "クラシック戦闘判定と敗北")
            verify_event_end_fixture(write_event_end_fixture(Path(folder) / "NEXT技能喪失と戦闘判定"))
            verify_classic_vanish_target(Path(folder) / "クラシック対象消去")
            verify_classic_vanished_card_owner(Path(folder) / "対象消去と使用中のアイテム")
            verify_classic_companion_vanish(Path(folder) / "同行者の対象消去")
            verify_checkpoint(Path(folder) / "NEXT中断再開")
            verify_interaction_checkpoint(Path(folder) / "NEXT interaction checkpoint")
            verify_lock_at_interaction(Path(folder) / "NEXT suspension lock")
            verify_package_manual_checkpoint(Path(folder) / "NEXT package checkpoint")
            verify_foreign_wsn_checkpoint(Path(folder) / "NEXT foreign WSN checkpoint")
            verify_linked_wsn_checkpoint(Path(folder) / "NEXT linked WSN checkpoint")
    print("Classic and NEXT combat cards, battle events, summons and escape passed")
