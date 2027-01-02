"""Run after cargo build. Use --fixtures DIRECTORY to write the scenarios."""

import argparse
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import zlib

from engine_test_client import ENGINE, ROOT, engine_requests
from coupon_roundtrip import (
    CHOOSE, compact, next_message, next_node, next_text,
    write_classic_area, write_next_area, write_summary,
)
from dialogue import field, message, node, number


NAME = "旅の手当て"
SKILL = {"kind": "skill", "id": 1, "name": NAME, "quantity": 1}
ITEM = {"id": 1, "name": "検証用のアイテム", "quantity": 2}
CLICK = {"command": "click", "id": 0}


def wdp(data):
    key = b"Test"
    compressor = zlib.compressobj(wbits=-15)
    payload = bytearray(number(len(data)) + compressor.compress(data) + compressor.flush())
    state = list(range(256))
    j = 0
    for i in range(256):
        j = (j + state[i] + key[i % len(key)]) % 256
        state[i], state[j] = state[j], state[i]
    i, j = 1, 0
    for index in range(-256, len(payload)):
        i = (i + 1) % 256
        j = (j + state[i]) % 256
        state[i], state[j] = state[j], state[i]
        if index >= 0:
            payload[index] ^= state[(state[i] + state[j]) % 256]
    return b"WDP\0" + key + payload


def skill_wid(scenario, keycode=""):
    # One self-target recovery motion, with a base magnitude of 5.
    heal = bytes([0, 8, 4, 0, 0, 0, 0, 0, 1]) + number(5)
    return (
        bytes([128, 7, 5]) + number(0) + next_text(NAME) + compact(1)
        + next_text("自分の体力を回復する技能。")
        + bytes([0, 2, 0, 0, 1, 4, 2]) + compact(0) + bytes([0, 1]) + heal
        + bytes(3) + bytes(2) + (b"\1" + next_text(keycode) if keycode else b"\0")
        + bytes(2)
        + next_text(scenario) + next_text("令和版CardWirth")
        + bytes([0, 0, 2, 3, 1])  # Events, hold, level, WID use limit, backpack.
    )


def next_menu(name, event, x, *, y=140, expand_variables=False, group="", flag="",
              image=b"", image_path=None, portrait_slot=None):
    assert image_path is None or portrait_slot is None
    options = 1 if image_path is not None else 2 if portrait_slot is not None else 0
    reference = next_text(image_path) if image_path is not None else (
        bytes([portrait_slot]) if portrait_slot is not None else b"")
    return (
        b"\x80\x07\x00" + number(len(image)) + image + next_text(name) + bytes(2)
        + b"\1" + number(0x07000001) + next_node(0, "Start", [event])
        + b"\1\1\0\0" + next_text(flag) + compact(100) + compact(x * 2) + compact(y * 2)
        + bytes([options | (0x20 if expand_variables else 0)]) + reference + next_text(group)
    )


def classic_menu(name, event, x):
    root = node(0, "Start", [event])
    click = number(1) + root + number(1) + number(1) + field("")
    return (bytes(1) + number(0) + field(name) + number(0) + field("")
            + number(1) + click + field("") + number(100)
            + number(x) + number(140) + field(""))


def create_classic_use_fixture(directory):
    folder = directory / "クラシック技能使用"
    write_summary(folder, 40000, "体力を減らして「旅の手当て」の回復と使用回数を確認します。")
    damage = bytes([0, 8, 5, 0, 0, 0, 0, 1, 1]) + number(5)
    effect = (number(0) + bytes([2, 4, 2]) + number(5) + field("")
              + bytes(1) + number(1) + damage)
    trap = node(11, "軽傷", [], effect)
    leave = node(3, "宿へ戻る", [], bytes(1))
    write_classic_area(
        folder, message("", "「旅の手当て」で、軽傷を負った冒険者を回復できます。"),
        [classic_menu("軽傷を負う", trap, 150), classic_menu("宿へ戻る", leave, 350)],
    )
    return folder / "Summary.wsm"


def create_fixtures(directory):
    next_folder = directory / "NEXT技能受取"
    classic_folder = directory / "クラシック技能持ち帰り確認"
    for folder in (next_folder, classic_folder):
        if folder.exists():
            raise FileExistsError(folder)
    write_summary(next_folder, 70000, "技能カードの持ち帰りを確認します。")
    write_summary(classic_folder, 40000, "持ち帰った技能カードを確認します。")
    leave = next_node(3, "宿へ戻る", payload=b"\0")
    reward = next_message(f"「{NAME}」を習得しました。", leave, name="○")
    missing = next_message(f"「{NAME}」が見つかりません。", name="×")
    check = next_node(21, children=[reward, missing], payload=bytes([1, 1, 6]))
    grant = next_node(28, "受け取る", [check], bytes([1, 1, 3]))
    write_next_area(next_folder, next_message("技能カードを受け取りますか？", grant))
    (next_folder / "Skill1.wid").write_bytes(skill_wid(next_folder.name)[:-1] + b"\0")
    write_classic_area(classic_folder, message("", "荷物袋を確認します。"))
    return next_folder / "Summary.wsm", classic_folder / "Summary.wsm"


def create_use_fixture(directory):
    folder = directory / "NEXT技能使用"
    write_summary(folder, 70000, "体力を減らして「旅の手当て」の回復と使用回数を確認します。")
    damage = bytes([0, 8, 4, 0, 0, 0, 0, 1, 1]) + number(5)
    trap = next_node(11, "軽傷", payload=bytes([0, 2, 4, 2, 0, 0, 0, 1]) + damage)
    leave = next_node(3, "宿へ戻る", payload=b"\0")
    recover = next_node(11, payload=b"\0\2\4\2\0\0\0\1\2\x08\x07\0\0\0\0\0")
    write_next_area(
        folder, next_message("「旅の手当て」で、軽傷を負った冒険者を回復できます。"),
        [next_menu("軽傷を負う", trap, 150), next_menu("宿へ戻る", leave, 350),
         next_menu("技能の使用回数を回復", recover, 250)],
    )
    return folder / "Summary.wsm"


def check_roundtrip(directory):
    next_summary, classic_summary = create_fixtures(directory)
    wid = next_summary.with_name("Skill1.wid")
    original_wid = wid.read_bytes()
    save = directory / "inn.json"
    old_item = bytes([3]) + number(0) + field(ITEM["name"]) + number(40001)
    save.write_text(json.dumps({
        "format": "reiwa-cardwirth-inn", "version": 1,
        "party": {"money": 1200, "backpack": [dict(
            ITEM, origin=str(directory), classic_wid=list(old_item),
        )]},
    }), encoding="utf-8")
    legacy = save.read_bytes()
    classic = {"command": "start", "path": str(classic_summary), "inn_path": str(save)}
    next_start = dict(classic, path=str(next_summary), party_size=2,
                      member_names=["イスカンダル", "アクア"], member_levels=[1, 2])
    learn = dict(CHOOSE, id=1)

    assert engine_requests(classic)[0]["result"]["backpack"] == [ITEM]
    _, prompt, bad_slot, blocked, learned = engine_requests(
        next_start, CHOOSE, dict(learn, id=9), CLICK, learn,
    )
    choice = prompt["result"]
    assert choice["phase"] == "skill_learning" and choice["skill"]["name"] == NAME
    assert choice["backpack"] == [ITEM]
    assert choice["choices"] == [
        {"id": 0, "label": "イスカンダル（Lv1）"}, {"id": 1, "label": "アクア（Lv2）"},
    ]
    assert "unknown party member" in bad_slot["error"] and "not in area" in blocked["error"]
    assert learned["result"]["message"] == f"「{NAME}」を習得しました。"
    assert save.read_bytes() == legacy

    wid.write_bytes(original_wid[:-1])
    failed = engine_requests(next_start, CHOOSE)[-1]
    assert "truncated WID" in failed["error"] and save.read_bytes() == legacy
    wid.write_bytes(original_wid)

    saved = engine_requests(next_start, CHOOSE, learn, CHOOSE)[-1]["result"]
    assert saved["inn_saved"] and saved["backpack"] == [ITEM]
    snapshot = json.loads(save.read_bytes())
    assert snapshot["version"] == 15 and snapshot["adventure_history"]
    [stored_item] = snapshot["party"]["backpack"]
    first, second = snapshot["party"]["members"]
    assert "skills" not in first
    [stored_skill] = second["skills"]
    assert stored_item["kind"] == "classic_item" and bytes(stored_item["classic_wid"]) == old_item
    assert stored_skill["learned"] and bytes(stored_skill["next_wid"]) == original_wid
    assert "remaining_uses" not in stored_skill
    wid.unlink()
    reopened = engine_requests(classic)[0]["result"]
    assert reopened["money"] == 1200 and reopened["backpack"] == [ITEM]
    next_use = create_use_fixture(directory)
    for summary in (next_use, create_classic_use_fixture(directory)):
        use = {"command": "use_skill", "member_slot": 1, "skill_index": 0}
        remove = dict(use, command="unequip_skill")
        _, area, refused, used = engine_requests(dict(classic, path=str(summary)), CHOOSE, remove, use)
        first, second = area["result"]["skill_members"]
        assert first["skills"] == []
        assert second["skills"] == [{"name": NAME, "remaining_uses": 7, "learned": True}]
        assert "荷物袋に移せません" in refused["error"]
        assert used["result"]["skill_members"][1]["skills"][0]["remaining_uses"] == 6

    # Early v2 saves copied the WID limit into a speculative remaining-use counter.
    snapshot["version"] = 2
    second.pop("skills")
    old_skill = dict(legacy_skill(next_summary), remaining_uses=3)
    snapshot["party"]["backpack"].extend([old_skill, old_skill])
    old_v2 = directory / "old-v2.json"
    old_v2.write_text(json.dumps(snapshot), encoding="utf-8")
    restored = engine_requests(dict(classic, inn_path=str(old_v2)))[0]["result"]
    assert restored["backpack"] == [ITEM, SKILL, SKILL]
    output = subprocess.run(
        [sys.executable, "-X", "utf8", ROOT / "clients" / "list.py", "--play",
         "--inn", old_v2, classic_summary, ENGINE],
        input="q\n", capture_output=True, encoding="utf-8", check=True,
    ).stdout
    assert f"荷物袋 {ITEM['name']} ×2、{NAME}、{NAME}" in output.splitlines(), output

    wid.write_bytes(original_wid)
    client_save = directory / "client-inn.json"
    client = [sys.executable, "-X", "utf8", ROOT / "clients" / "list.py",
              "--play", "--inn", client_save]
    output = subprocess.run(
        [*client, "--member-name", "イスカンダル", "--member-name", "アクア",
         next_summary, ENGINE],
        input="1\n2\n1\n", capture_output=True, encoding="utf-8", check=True, timeout=15,
    )
    assert not output.stderr, output.stderr
    assert "習得する冒険者を選んでください。" in output.stdout
    assert "2. アクア（Lv1）" in output.stdout and "宿に保存しました。" in output.stdout
    output = subprocess.run(
        [*client, next_use, ENGINE],
        input="1\nq\n", capture_output=True, encoding="utf-8", check=True, timeout=15,
    )
    assert f"アクアが「{NAME}」を使う" in output.stdout and "荷物袋へ戻す" not in output.stdout


def legacy_skill(summary):
    return dict(SKILL, kind="next_skill", origin=str(summary.parent),
                next_wid=list(skill_wid(summary.parent.name)))


def seed_legacy_skill_save(save, summary, count):
    save.write_text(json.dumps({
        "format": "reiwa-cardwirth-inn", "version": 3,
        "party": {
            "money": 0, "backpack": [legacy_skill(summary)] * count,
            "members": [{"name": None, "coupons": {}, "level": level} for level in (1, 2)],
        },
    }), encoding="utf-8")


def check_skill_search(directory):
    folder = directory / "NEXT技能検索"
    write_summary(folder, 70000, "技能の検索範囲を確認します。")
    definition = skill_wid(folder.name, "応急処置")
    (folder / "Skill1.wid").write_bytes(wdp(definition))
    stored = {
        "id": 1, "name": NAME, "origin": str(folder), "next_wid": list(definition),
    }
    save = directory / "inn.json"
    start = {"command": "start", "path": str(folder / "Summary.wsm"), "inn_path": str(save)}
    branches = [next_message("found", name="○"), next_message("missing", name="×")]
    checks = [
        (21, bytes([1, 1, 6]), ("found", "found", "missing")),
        (21, bytes([1, 1, 7]), ("found", "found", "missing")),
        (21, bytes([1, 1, 5]), ("found", "found", "missing")),
        (21, bytes([1, 1, 1]), ("missing", "found", "missing")),
        (21, bytes([1, 2, 6]), ("missing", "missing", "missing")),
        (71, bytes([4, 1]) + next_text("応急処置"), ("found", "found", "missing")),
        (71, bytes([5, 1]) + next_text(NAME), ("found", "found", "missing")),
        (71, bytes([4, 1]) + next_text("解錠"), ("missing", "missing", "missing")),
    ]
    for opcode, payload, expected in checks:
        write_next_area(folder, next_node(opcode, children=branches, payload=payload))
        for storage, message_text in zip(("shared", "personal", "empty"), expected):
            member = {"name": "エーン", "coupons": {}}
            backpack = []
            if storage == "shared":
                backpack.append(dict(stored, kind="next_skill"))
            elif storage == "personal":
                member["skills"] = [stored]
            save.write_text(json.dumps({
                "format": "reiwa-cardwirth-inn", "version": 3,
                "party": {"money": 0, "backpack": backpack, "members": [member]},
            }), encoding="utf-8")
            reply = engine_requests(start)[0]
            assert reply.get("result", {}).get("message") == message_text, (opcode, storage, reply)

    # The personal bag is searchable without a selected member. An explicit
    # selected-member hand query still finds only that member's skills.
    second_member = {"name": "アクア", "coupons": {}, "skills": [stored]}
    party = {"money": 0, "backpack": [], "members": [member, second_member]}
    save.write_text(json.dumps({
        "format": "reiwa-cardwirth-inn", "version": 3, "party": party,
    }), encoding="utf-8")
    write_next_area(folder, next_node(21, children=branches, payload=bytes([1, 1, 7])))
    reply = engine_requests(start)[0]
    assert reply.get("result", {}).get("message") == "found", reply

    search = next_node(21, "○", branches, bytes([1, 1, 0]))
    for scope in (1, 5):
        # Success selects the second member, making the selected-hand check succeed.
        write_next_area(folder, next_node(21, children=[search, branches[1]],
                                         payload=bytes([1, 1, scope])))
        reply = engine_requests(start)[0]
        assert reply.get("result", {}).get("message") == "found", reply

        # Two members with one copy each do not meet the per-owner count of two.
        party["members"] = [dict(member, skills=[stored]), second_member]
        save.write_text(json.dumps({"format": "reiwa-cardwirth-inn", "version": 3,
                                    "party": party}), encoding="utf-8")
        write_next_area(folder, next_node(21, children=branches, payload=bytes([1, 2, scope])))
        reply = engine_requests(start)[0]
        assert reply.get("result", {}).get("message") == "missing", reply
        party["members"] = [member, second_member]
        save.write_text(json.dumps({"format": "reiwa-cardwirth-inn", "version": 3,
                                    "party": party}), encoding="utf-8")

    for title, message_text in (("＿１", "missing"), ("＿２", "found")):
        select = next_node(25, children=[search], payload=next_text(title) + bytes([0, 1, 0]))
        write_next_area(folder, select)
        reply = engine_requests(start)[0]
        assert reply.get("result", {}).get("message") == message_text, reply


def check_shared_keycodes(directory):
    folder = directory / "NEXTキーコード検索"
    write_summary(folder, 70000, "個人バックパック指定のキーコード判定を確認します。")
    item_name = "錠前開けの道具"
    keycode = "解錠"
    next_item = (
        bytes([128, 7, 3]) + number(0) + next_text(item_name) + compact(1)
        + next_text("検証用のアイテム。") + bytes(15) + b"\1" + next_text(keycode)
        + bytes(2) + next_text(folder.name) + next_text("令和版CardWirth") + bytes(8)
    )
    item_file = folder / "Item1.wid"
    item_file.write_bytes(wdp(next_item))
    classic_item = (
        b"\3" + number(0) + field(ITEM["name"]) + number(40001) + field("説明")
        + bytes(18) + number(1) + bytes([0, 8, 5, 0, 0, 0, 0, 0, 1]) + number(5)
        + bytes(12) + field("") + field("")
        + field("") + field(keycode) + field("") * 3
        + bytes(39)
    )
    save = directory / "inn.json"
    start = {"command": "start", "path": str(folder / "Summary.wsm"), "inn_path": str(save)}
    leave = next_node(3, "宿へ戻る", payload=b"\0")
    branches = [next_message("found", leave, name="○"), next_message("missing", name="×")]

    def search(category, key=keycode, scope=5):
        return next_node(71, children=branches, payload=bytes([scope, category]) + next_text(key))

    # Grant a NEXT item, search the personal-bag scope without a selected
    # member, then reopen the inn with only the saved copy of the card.
    grant = next_node(27, children=[search(0)], payload=bytes([1, 2, 6]))
    call = next_node(54, payload=compact(1))
    write_next_area(folder, call)
    area = folder / "Area1.wid"
    area.write_bytes(wdp(area.read_bytes()))
    (folder / "Battle1.wid").write_bytes(wdp(b"\xff\x07" + next_text("戦闘") + b"\1\0"))
    (folder / "Battle2.wid").write_bytes(b"WDP\0")
    package = (number(7) + next_text("報酬") + b"\1\1"
               + number(0x07000001) + next_node(0, "Start", [grant]))
    (folder / "Package1.wid").write_bytes(wdp(package))
    opening, returned = engine_requests(dict(start, party_size=1), CHOOSE)
    expected_item = {"kind": "item", "id": 1, "name": item_name, "quantity": 2,
                     "remaining_uses": None, "max_uses": 0, "usable": False}
    assert opening.get("result", {}).get("message") == "found", opening
    assert returned["result"]["inn_saved"] and returned["result"]["backpack"] == [expected_item]
    saved = json.loads(save.read_bytes())
    [stored_item] = saved["party"]["backpack"]
    assert stored_item["kind"] == "next_item" and bytes(stored_item["next_wid"]) == next_item

    # IDs differ across formats. Two NEXT copies and one matching classic copy count together.
    same_name_header = b"\3" + number(0) + field(item_name) + number(40009)
    for description, message_text in [("検証用のアイテム。", "found"), ("別のアイテム。", "missing")]:
        classic_copy = {"kind": "classic_item", "id": 9, "name": item_name, "quantity": 1,
                        "origin": str(folder), "classic_wid": list(same_name_header + field(description))}
        saved["party"]["backpack"] = [stored_item, classic_copy]
        save.write_text(json.dumps(saved), encoding="utf-8")
        for scope in (5, 7):
            write_next_area(folder, next_node(20, children=branches, payload=bytes([1, 3, scope])))
            reply = engine_requests(dict(start, party_size=1))[0]
            assert reply.get("result", {}).get("message") == message_text, (scope, reply)

    unrelated = classic_copy
    matching = dict(classic_copy, id=10, quantity=2, classic_wid=list(
        b"\3" + number(0) + field(item_name) + number(40010) + field("検証用のアイテム。")
    ))
    for count, remaining in [(1, [("next_item", 1), ("classic_item", 2)]),
                             (3, [("classic_item", 1)]), (0, []), (5, [])]:
        saved["party"]["backpack"] = [stored_item, unrelated, matching]
        save.write_text(json.dumps(saved), encoding="utf-8")
        remove = next_node(34, children=[leave], payload=b"\1" + compact(count) + b"\7")
        write_next_area(folder, remove)
        reply = engine_requests(dict(start, party_size=1))[0]
        assert reply["result"]["inn_saved"], reply
        stacks = json.loads(save.read_bytes())["party"]["backpack"]
        assert [item for item in stacks if item["id"] == unrelated["id"]] == [unrelated]
        assert [(item["kind"], item["quantity"]) for item in stacks
                if item["id"] != unrelated["id"]] == remaining
    item_file.unlink()

    skill = {"id": 1, "name": NAME, "origin": str(folder), "learned": True,
             "next_wid": list(skill_wid(folder.name, keycode)[:-1] + b"\0")}
    member = {"name": "エーン", "coupons": {}}
    other_member = {"name": "アクア", "coupons": {}}
    classic = dict(ITEM, kind="classic_item", origin=str(folder), classic_wid=list(classic_item))
    for bag, members, category, key, scope, expected in [
        ([stored_item], [member], 2, item_name, 5, "found"),
        ([stored_item], [member], 1, keycode, 5, "missing"),
        ([stored_item], [member], 0, keycode, 0, "missing"),
        ([classic], [member], 0, keycode, 5, "found"),
        ([], [member, dict(other_member, skills=[skill])], 0, keycode, 5, "found"),
        ([], [member, dict(other_member, skills=[skill])], 2, keycode, 5, "missing"),
        ([], [member], 0, keycode, 5, "missing"),
        ([classic], [member], 0, "", 5, "missing"),
    ]:
        saved["party"] = {"money": 0, "backpack": bag, "members": members}
        save.write_text(json.dumps(saved), encoding="utf-8")
        write_next_area(folder, search(category, key, scope))
        reply = engine_requests(start)[0]
        assert reply.get("result", {}).get("message") == expected, (category, key, scope, reply)


def check_skill_use(directory):
    reward, classic = (directory / folder / "Summary.wsm" for folder in (
        "NEXT技能受取", "クラシック技能持ち帰り確認",
    ))
    scenario = create_use_fixture(directory)
    save = directory / "skill-use.json"
    grant = {"command": "start", "path": str(reward), "inn_path": str(save)}
    seed_legacy_skill_save(save, reward, 2)
    reward.with_name("Skill1.wid").unlink()
    start = dict(grant, path=str(scenario))
    equip = {"command": "equip_skill", "member_slot": 0, "backpack_index": 0}
    use = {"command": "use_skill", "member_slot": 0, "skill_index": 0}
    leave = dict(CLICK, id=1)

    before = save.read_bytes()
    _, blocked, _, equipped = engine_requests(start, equip, CHOOSE, equip)
    assert "not in area" in blocked["error"]
    assert equipped["result"]["backpack"] == [SKILL]
    assert save.read_bytes() == before

    _, _, _, _, equipped, injured, *uses, exhausted, recovered, saved = engine_requests(
        start, CHOOSE, equip, dict(equip, member_slot=1), dict(equip, backpack_index=9),
        CLICK, *([use] * 5), use, dict(CLICK, id=2), leave,
    )
    assert "no NEXT skill" in equipped["error"]
    members = injured["result"]["skill_members"]
    first, second = members
    assert (first["level"], second["level"]) == (1, 2)
    assert first["skills"] == [{"name": NAME, "remaining_uses": 5}]
    assert second["skills"] == [{"name": NAME, "remaining_uses": 7}]
    assert 1 <= first["max_hp"] - first["hp"] <= 10
    hp = first["hp"]
    for remaining, reply in zip(range(4, -1, -1), uses):
        result = reply["result"]
        updated, other = result["skill_members"]
        healed = result["skill_used"]["hp_recovered"]
        assert updated["hp"] == hp + healed <= updated["max_hp"]
        assert min(1, updated["max_hp"] - hp) <= healed <= 10
        assert updated["skills"][0]["remaining_uses"] == remaining and other == second
        hp = updated["hp"]
    assert "no uses left" in exhausted["error"]
    first, other = recovered["result"]["skill_members"]
    assert first["hp"] == hp and first["skills"][0]["remaining_uses"] == 5 and other == second
    assert saved["result"]["inn_saved"] and saved["result"]["backpack"] == []
    persisted = json.loads(save.read_bytes())["party"]["members"]
    assert all(len(member["skills"]) == 1 for member in persisted)
    assert all("hp" not in member and "remaining_uses" not in member["skills"][0] for member in persisted)
    assert engine_requests(dict(start, path=str(classic)))[0]["result"]["backpack"] == []
    restored = engine_requests(start, CHOOSE)[-1]["result"]["skill_members"]
    assert all(member["hp"] == member["max_hp"] for member in restored)
    assert [member["skills"][0]["remaining_uses"] for member in restored] == [5, 7]

    client_save = directory / "client-inn.json"
    client_save.write_bytes(before)
    output = subprocess.run(
        [sys.executable, "-X", "utf8", ROOT / "clients" / "list.py", "--play",
         "--inn", client_save, scenario, ENGINE],
        input="1\n4\n1\n" + "4\n" * 5 + "2\n", capture_output=True, encoding="utf-8", check=True,
    )
    assert not output.stderr, output.stderr
    assert "回復しました" in output.stdout
    assert output.stdout.count("回復しました") + output.stdout.count("すでに満タンです") == 5
    assert f"「{NAME}」（残り0回）" in output.stdout
    assert "宿に保存しました。" in output.stdout


def check_classic_skill_use(directory):
    reward, _ = create_fixtures(directory)
    classic = create_classic_use_fixture(directory)
    next_use = create_use_fixture(directory)
    save = directory / "classic-skill-inn.json"
    grant = {"command": "start", "path": str(reward), "inn_path": str(save)}
    seed_legacy_skill_save(save, reward, 1)
    reward.with_name("Skill1.wid").unlink()
    start = dict(grant, path=str(classic))
    equip = {"command": "equip_skill", "member_slot": 1, "backpack_index": 0}
    use = {"command": "use_skill", "member_slot": 1, "skill_index": 0}
    unequip = dict(use, command="unequip_skill")
    leave = dict(CLICK, id=1)

    before = save.read_bytes()
    _, blocked, _, _, injured, healed = engine_requests(start, equip, CHOOSE, equip, CLICK, use)
    assert "not in area" in blocked["error"]
    assert save.read_bytes() == before
    first, second = injured["result"]["skill_members"]
    assert 1 <= second["max_hp"] - second["hp"] <= 10
    assert second["skills"] == [{"name": NAME, "remaining_uses": 7}]
    result = healed["result"]
    assert not result["backpack"]
    assert result["skill_members"][0] == first
    healed_member = result["skill_members"][1]
    assert healed_member["hp"] == second["hp"] + result["skill_used"]["hp_recovered"]
    assert second["hp"] < healed_member["hp"] <= healed_member["max_hp"]

    *_, depleted, refused, saved = engine_requests(
        start, CHOOSE, equip, CLICK, *([use] * 7), use, leave,
    )
    assert depleted["result"]["skill_members"][1]["skills"][0]["remaining_uses"] == 0
    assert "no uses left" in refused["error"]
    assert saved["result"]["inn_saved"]
    for scenario in (classic, next_use):
        _, blocked, resumed, used, invalid, returned, equipped = engine_requests(
            dict(start, path=str(scenario)), unequip, CHOOSE, use, dict(unequip, skill_index=9),
            unequip, equip,
        )
        assert "not in area" in blocked["error"]
        assert "no equipped skill" in invalid["error"]
        resumed = resumed["result"]
        restored = resumed["skill_members"][1]
        assert restored["hp"] == restored["max_hp"]
        assert restored["skills"] == [{"name": NAME, "remaining_uses": 7}]
        assert used["result"]["skill_members"][1]["skills"][0]["remaining_uses"] == 6
        assert returned["result"]["backpack"] == [SKILL]
        assert returned["result"]["skill_members"][1]["skills"] == []
        expected_uses = 6 if scenario == classic else 0
        assert equipped["result"]["skill_members"][1]["skills"][0]["remaining_uses"] == expected_uses

        if scenario == classic:
            *_, after_click = engine_requests(start, CHOOSE, unequip, CLICK, equip)
            assert after_click["result"]["skill_members"][1]["skills"][0]["remaining_uses"] == 0
            _, _, _, removed, other, _, restored, _, closed, exhausted, refused, _, saved = engine_requests(
                start, CHOOSE, use, unequip, dict(equip, member_slot=0),
                dict(unequip, member_slot=0), equip, unequip, {"command": "finish_skill_moves"},
                equip, use, unequip, leave,
            )
            assert removed["result"]["skill_moves_open"]
            assert other["result"]["skill_members"][0]["skills"][0]["remaining_uses"] == 0
            assert restored["result"]["skill_members"][1]["skills"][0]["remaining_uses"] == 6
            assert "skill_moves_open" not in closed["result"]
            assert exhausted["result"]["skill_members"][1]["skills"][0]["remaining_uses"] == 0
        else:
            *_, refused, _, saved = engine_requests(
                dict(start, path=str(scenario)), CHOOSE, use, unequip, equip, use, unequip, leave,
            )
        assert "no uses left" in refused["error"]
        assert saved["result"]["inn_saved"] and saved["result"]["backpack"] == [SKILL]
        persisted = json.loads(save.read_bytes())["party"]
        assert "remaining_uses" not in persisted["backpack"][0]
        assert not persisted["members"][1].get("skills")
        # Reset the skill at the next adventure and save it equipped for the other format.
        *_, refreshed, saved = engine_requests(dict(start, path=str(scenario)), CHOOSE, equip, leave)
        assert refreshed["result"]["skill_members"][1]["skills"][0]["remaining_uses"] == 7
        assert saved["result"]["inn_saved"]

    # Early inns could hold a skill without a registered party.
    legacy = json.loads(before)
    del legacy["party"]["members"]
    legacy_save = directory / "no-roster.json"
    legacy_save.write_text(json.dumps(legacy), encoding="utf-8")
    output = subprocess.run(
        [sys.executable, "-X", "utf8", ROOT / "clients" / "list.py", "--play",
         "--inn", legacy_save, "--member-level", "2", classic, ENGINE],
        input="1\n3\n1\n3\n4\n4\n3\n2\n", capture_output=True, encoding="utf-8", check=True,
        timeout=15,
    )
    assert not output.stderr, output.stderr
    assert "回復しました" in output.stdout and "残り6回" in output.stdout
    assert f"「{NAME}」を荷物袋へ戻す" in output.stdout
    assert "技能の移動を終える" in output.stdout
    assert f"「{NAME}」（残り0回）" in output.stdout
    assert "宿に保存しました。" in output.stdout


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fixtures", type=Path)
    args = parser.parse_args()
    if args.fixtures:
        for summary in (*create_fixtures(args.fixtures), create_use_fixture(args.fixtures),
                        create_classic_use_fixture(args.fixtures)):
            print(summary)
    else:
        with tempfile.TemporaryDirectory() as folder:
            check_roundtrip(Path(folder).resolve())
        with tempfile.TemporaryDirectory() as folder:
            check_skill_search(Path(folder).resolve())
        with tempfile.TemporaryDirectory() as folder:
            check_shared_keycodes(Path(folder).resolve())
        with tempfile.TemporaryDirectory() as folder:
            directory = Path(folder).resolve()
            create_fixtures(directory)
            check_skill_use(directory)
        with tempfile.TemporaryDirectory() as folder:
            check_classic_skill_use(Path(folder).resolve())
        print("Skill learning, cross-format saves, NEXT search, healing and legacy equipment passed")
