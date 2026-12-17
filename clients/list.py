"""Usage: python clients/list.py SCENARIO_DIRECTORY [ENGINE_EXECUTABLE]
       python clients/list.py --preview SUMMARY_FILE [ENGINE_EXECUTABLE]
       python clients/list.py --play SUMMARY_FILE [ENGINE_EXECUTABLE]
"""

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import time


def print_message(result):
    print("".join(span["text"] for span in result["spans"])
          if "spans" in result else result["message"])


def print_battle(result):
    battle = result["battle"]
    round_number = result.get("battle_round")
    suffix = f" 第{round_number}ラウンド" if round_number else ""
    print(f"戦闘「{battle['name']}」{suffix}")
    for enemy in battle["enemies"]:
        status = (f"  Lv{enemy['level']} 生命力 {enemy['hp']}/{enemy['max_hp']}"
                  if "face_up_turns" in enemy else "")
        print(f"  {enemy['name']}{status}")


def battle_choices(result):
    enemies = {enemy["id"]: enemy for enemy in result["battle"]["enemies"]
               if enemy["targetable"]}
    choices = [("ラウンドを開始", None)]
    ally_names = {slot: member["name"] or f"冒険者 {slot + 1}"
                  for slot, member in enumerate(result["skill_members"])
                  if not member.get("vanished")}
    allies = [(name, {"target_member_slot": slot}) for slot, name in ally_names.items()]
    opponents = [(enemy["name"], {"enemy_id": index}) for index, enemy in enemies.items()]
    targets = {"none": [], "ally": allies, "enemy": opponents, "either": allies + opponents}
    for slot, (hand, order) in enumerate(zip(result["battle_hands"], result["battle_orders"])):
        if slot not in ally_names:
            continue
        name = ally_names[slot]
        if order is not None:
            card = item_label(hand[order["hand_index"]])
            enemy = enemies.get(order["enemy_id"])
            ally = order.get("target_member_slot")
            name_of_target = ally_names.get(ally) if ally is not None else enemy["name"] if enemy else None
            action = f"{card} → {name_of_target}" if name_of_target else card
        else:
            action = "行動なし"
        print(f"  {name} 生命力 {member['hp']}/{member['max_hp']}  {action}")
        cards = [(item_label(card), index) for index, card in enumerate(hand)
                 if card.get("target") == "none" or targets.get(card.get("target"))]
        if cards:
            choices.append((f"{name}の行動を選ぶ", (slot, cards)))
    if result.get("can_escape"):
        choices.append(("逃走する", "escape"))
    choices.extend(save_choices(result))
    choice = pick(choices)
    if isinstance(choice, dict):
        return choice
    if choice is None:
        return {"command": "start_battle_round"}
    if choice == "escape":
        return {"command": "escape_battle"}
    slot, cards = choice
    index = pick(cards)
    request = {"command": "set_battle_action", "member_slot": slot, "hand_index": index}
    target = result["battle_hands"][slot][index]["target"]
    if target != "none":
        request.update(pick(targets[target]))
    return request


def save_choices(result):
    if not result.get("can_save"):
        return []
    return [
        ("冒険を保存する", {"command": "save_adventure"}),
        ("保存して中断する", {"command": "suspend"}),
    ]


def pick(choices):
    if not choices:
        print("選べる操作がありません。")
    for number, (label, _) in enumerate(choices, start=1):
        print(f"{number}. {label}")
    while True:
        selection = input("番号（qで終了）> ").strip()
        if selection.lower() == "q":
            raise EOFError
        try:
            number = int(selection)
        except ValueError:
            number = 0
        if 1 <= number <= len(choices):
            return choices[number - 1][1]
        if choices:
            print(f"1～{len(choices)}の番号を入力してください。")


def print_battle_actions(result, previous):
    def actor_name(actor):
        slot = actor["id"]
        if actor["side"] == "party":
            members = previous.get("skill_members", [])
            return (members[slot].get("name") if slot < len(members) else None) or f"冒険者 {slot + 1}"
        if actor["side"] == "companion":
            if actor.get("name"):
                return actor["name"]
            for source in (result, previous):
                for companion in source.get("companions", []):
                    if companion["id"] == slot:
                        return companion["name"]
            return f"同行者 {slot}"
        for source in (result, previous):
            for enemy in source.get("battle", {}).get("enemies", []):
                if enemy["id"] == slot:
                    return enemy["name"]
        return f"敵 {slot + 1}"

    for action in result.get("battle_actions", []):
        line = f"{actor_name(action['actor'])}「{action['card']['name']}」"
        if target := action.get("target"):
            line += f" → {actor_name(target)}"
        if "damage" in action:
            line += f"  {action['damage']}ダメージ"
        if "hp_recovered" in action:
            line += f"  {action['hp_recovered']}回復"
        effects = {
            "immune": "効果なし", "avoided": "回避",
            "confusion": "混乱カードを配布", "target_inactive": "対象が非生存",
        }
        if action.get("effect") in effects:
            line += f"  {effects[action['effect']]}"
        print(line)
    if result.get("battle_result") in ("victory", "defeat"):
        print("勝利しました。" if result["battle_result"] == "victory" else "敗北しました。")


def skill_actions(result):
    restrictions = result.get("restrictions", {})
    backpack_locked = restrictions.get("backpack", False)
    backpack = [] if backpack_locked else result.get("backpack", [])
    skills = [(index, card) for index, card in enumerate(backpack) if card.get("kind") == "skill"]
    removals = []
    for slot, member in enumerate(result.get("skill_members", [])):
        if member.get("vanished"):
            continue
        name = member["name"] or f"冒険者 {slot + 1}"
        if member["skills"] or skills:
            print(f"{name} 体力 {member['hp']}/{member['max_hp']}")
        for index, card in enumerate(member["skills"]):
            if card["remaining_uses"] and member["active"] and card.get("target", "none"):
                yield (
                    f"{name}が「{card['name']}」を使う（残り{card['remaining_uses']}回）",
                    {"command": "use_skill", "member_slot": slot, "skill_index": index,
                     **({"choose_ally": True} if card.get("target") == "ally" else {})},
                )
            else:
                print(f"{name}の「{card['name']}」（残り{card['remaining_uses']}回）")
            if not backpack_locked and not card.get("learned"):
                removals.append((
                    f"{name}の「{card['name']}」を荷物袋へ戻す",
                    {"command": "unequip_skill", "member_slot": slot, "skill_index": index},
                ))
        for index, card in skills:
            yield (
                f"{name}に「{card['name']}」を装備する",
                {"command": "equip_skill", "member_slot": slot, "backpack_index": index},
            )
    yield from removals


def item_label(card):
    label = card["name"]
    if "remaining_uses" in card:
        uses = card["remaining_uses"]
        label += "（回数制限なし）" if uses is None else f"（残り{uses}回）"
    return label


def item_actions(result):
    restrictions = result.get("restrictions", {})
    backpack_locked = restrictions.get("backpack", False)
    backpack = [] if backpack_locked else [
        (index, card) for index, card in enumerate(result.get("backpack", [])) if card.get("kind") == "item"
    ] + [(card["backpack_index"], card) for card in result.get("backpack_items", [])]
    for slot, status in enumerate(result.get("skill_members", [])):
        if status.get("vanished"):
            continue
        name = status["name"] or f"冒険者 {slot + 1}"
        members = result.get("members", [])
        items = members[slot].get("items", []) if slot < len(members) else []
        for index, card in enumerate(items):
            label = item_label(card)
            if status["active"] and card.get("usable") and card.get("target", "none") and card["remaining_uses"] != 0:
                yield (
                    f"{name}が「{label}」を使う",
                    {"command": "use_item", "member_slot": slot, "item_index": index,
                     **({"choose_ally": True} if card.get("target") == "ally" else {})},
                )
            if not backpack_locked:
                yield (
                    f"{name}の「{label}」を荷物袋へ戻す",
                    {"command": "unequip_item", "member_slot": slot, "item_index": index},
                )
        for index, card in backpack:
            yield (
                f"{name}に「{item_label(card)}」を渡す",
                {"command": "equip_item", "member_slot": slot, "backpack_index": index},
            )


def play(engine, request):
    party = None
    shown_backpack = None
    shown_member_items = []
    info_cards = []
    companions = []
    result = {}
    last_battle = {}
    show_initial_party = "money" in request or "inn_path" in request
    with subprocess.Popen(
        [engine], stdin=subprocess.PIPE, stdout=subprocess.PIPE, encoding="utf-8",
    ) as process:
        try:
            while True:
                process.stdin.write(json.dumps(request) + "\n")
                process.stdin.flush()
                line = process.stdout.readline()
                if not line:
                    sys.exit("The engine closed the play session without a response.")
                reply = json.loads(line)
                if "error" in reply:
                    if request["command"] in ("start", "resume"):
                        sys.exit(reply["error"])
                    print(reply["error"], file=sys.stderr)
                elif reply["result"].get("adventure_saved"):
                    print("冒険を保存しました。")
                    if reply["result"].get("phase") == "suspended":
                        return
                else:
                    result = reply["result"]
                    for millis in result.get("waits_ms", ()):
                        time.sleep(millis / 1000)
                    print_battle_actions(result, last_battle)
                    if "battle" in result and "skill_members" in result:
                        last_battle = result
                    if used := result.get("skill_used") or result.get("item_used"):
                        recovered = used["hp_recovered"]
                        print(f"体力が {recovered} 回復しました。" if recovered else "体力はすでに満タンです。")
                    if "info_cards" in result and result["info_cards"] != info_cards:
                        info_cards = result["info_cards"]
                        print("情報カード")
                        if not info_cards:
                            print("  なし")
                        for card in info_cards:
                            print(f"  {card['name']}\n{card['description']}")
                    if "companions" in result and result["companions"] != companions:
                        companions = result["companions"]
                        names = "、".join(companion["name"] for companion in companions)
                        print(f"同行者 {names or 'なし'}")
                    if "money" in result:
                        updated_party = result["money"], result["backpack"]
                        money, backpack = updated_party
                        backpack_locked = result.get("restrictions", {}).get("backpack", False)
                        if updated_party != party and (party is not None or show_initial_party or backpack):
                            print(f"所持金 {money}sp")
                        if backpack_locked:
                            shown_backpack = None
                        elif backpack != shown_backpack and (party is not None or show_initial_party or backpack):
                            items = "、".join(
                                item["name"] if item.get("kind") == "skill"
                                else f"{item_label(item)} ×{item['quantity']}"
                                for item in backpack
                            )
                            print(f"荷物袋 {items or '空'}")
                            shown_backpack = backpack
                        party = updated_party
                    if "members" in result:
                        member_items = [
                            None if member.get("vanished") else (
                                member["name"] or f"冒険者 {slot + 1}",
                                [item_label(item) for item in member.get("items", [])],
                            )
                            for slot, member in enumerate(result["members"])
                        ]
                        for slot, entry in enumerate(member_items):
                            if entry is None:
                                continue
                            name, items = entry
                            previous = shown_member_items[slot] if slot < len(shown_member_items) else None
                            if items != (previous[1] if previous else []):
                                print(f"{name}のアイテム {'、'.join(items) or 'なし'}")
                        shown_member_items = member_items
                if result["finished"]:
                    if result.get("inn_saved"):
                        print("宿に保存しました。")
                    return
                phase = result.get("phase")
                if "battle" in result:
                    print_battle(result)
                if phase == "area":
                    camp_open = result.get("camp_open", False)
                    if camp_open:
                        print("キャンプ")
                        choices = [("テーブルに戻る", {"command": "close_camp"})]
                    else:
                        print("エリアのカード")
                        choices = [
                            (card["label"], {"command": "click", "id": card["id"]})
                            for card in result["cards"]
                        ]
                    choices.extend(skill_actions(result))
                    choices.extend(item_actions(result))
                    if not camp_open and result.get("restrictions", {}).get("camp") is False:
                        choices.append(("キャンプを開く", {"command": "open_camp"}))
                    if result.get("skill_moves_open"):
                        choices.append(("技能の移動を終える", {"command": "finish_skill_moves"}))
                elif phase == "battle":
                    request = {"version": 1, **battle_choices(result)}
                    continue
                else:
                    print_message(result)
                    if phase == "skill_learning":
                        print("習得する冒険者を選んでください。")
                    choices = [
                        (choice["label"], {"command": "choose", "id": choice["id"]})
                        for choice in result["choices"]
                    ]
                choices.extend(save_choices(result))
                request = {"version": 1, **pick(choices)}
                if request.pop("choose_ally", False):
                    request["target_member_slot"] = pick([
                        (member["name"] or f"冒険者 {slot + 1}", slot)
                        for slot, member in enumerate(result["skill_members"])
                        if not member.get("vanished")
                    ])
        except (EOFError, KeyboardInterrupt):
            return


def main():
    parser = argparse.ArgumentParser(description="CardWirth テキストクライアント")
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--preview", action="store_true")
    modes.add_argument("--play", action="store_true")
    modes.add_argument("--resume", action="store_true", help="宿のJSONファイルから冒険を再開")
    modes.add_argument("--discard-adventure", action="store_true", help="中断した冒険を破棄して宿に戻る")
    parser.add_argument("--party-size", type=int, choices=range(1, 7))
    parser.add_argument("--money", type=int, help="新しいパーティーの所持金（sp）")
    parser.add_argument("--inn", help="宿を保存するJSONファイル")
    parser.add_argument("--classic-party-profiles", help="冒険者の適性と付帯召喚を読むクラシックの .wpt")
    parser.add_argument("--inn-name", help="メッセージに差し込む宿名")
    parser.add_argument("--members", type=Path, help="隊列順の称号リストを記したJSONファイル")
    parser.add_argument("--member-name", action="append", help="隊列順に指定する冒険者名（複数回指定可）")
    parser.add_argument("--member-level", action="append", type=int, help="隊列順に指定する冒険者のレベル（省略時は1）")
    parser.add_argument("path")
    parser.add_argument("engine", nargs="?")
    args = parser.parse_args()
    if (args.party_size is not None or args.members or args.member_name or args.member_level) and not (args.preview or args.play):
        parser.error("人数・称号・冒険者名・レベルは --preview または --play と一緒に指定してください")
    if args.money is not None and not (args.preview or args.play):
        parser.error("--money は --preview または --play と一緒に指定してください")
    if args.inn is not None and not args.play:
        parser.error("--inn は --play と一緒に指定してください")
    if args.classic_party_profiles is not None and not args.play:
        parser.error("--classic-party-profiles は --play と一緒に指定してください")
    if args.inn_name is not None and not (args.preview or args.play):
        parser.error("--inn-name は --preview または --play と一緒に指定してください")
    root = Path(__file__).resolve().parents[1]
    binary = "cardwirth-engine.exe" if os.name == "nt" else "cardwirth-engine"
    engine = args.engine or root / "target" / "debug" / binary
    if args.resume:
        play(engine, {"version": 1, "command": "resume", "inn_path": args.path})
        return
    if args.discard_adventure:
        print(f"対象の宿 {args.path}")
        try:
            confirmation = input("冒険中の進行と成果を破棄し、出発前の状態に戻しますか？ [y/N] ")
        except EOFError:
            confirmation = ""
        if confirmation.strip().lower() != "y":
            print("中止しました。")
            return
        request = {"version": 1, "command": "discard_adventure", "inn_path": args.path}
    elif args.preview or args.play:
        request = {
            "version": 1, "command": "start" if args.play else "preview", "path": args.path,
        }
        if args.party_size is not None:
            request["party_size"] = args.party_size
        if args.money is not None:
            request["money"] = args.money
        if args.inn is not None:
            request["inn_path"] = args.inn
        if args.inn_name is not None:
            request["inn_name"] = args.inn_name
        if args.classic_party_profiles is not None:
            request["classic_party_profiles_path"] = args.classic_party_profiles
        if args.members:
            try:
                members = json.loads(args.members.read_text(encoding="utf-8-sig"))
            except (OSError, ValueError) as error:
                parser.error(str(error))
            if not isinstance(members, list):
                parser.error("--members は隊列順の配列で指定してください")
            request["member_coupons"] = members
            request.setdefault("party_size", len(members))
        if args.member_name:
            request["member_names"] = args.member_name
            request.setdefault("party_size", len(args.member_name))
        if args.member_level:
            if any(not 1 <= level <= 255 for level in args.member_level):
                parser.error("--member-level は1～255の整数で指定してください")
            request["member_levels"] = args.member_level
            request.setdefault("party_size", len(args.member_level))
    else:
        request = {"version": 1, "command": "list", "directory": args.path}
    if args.play:
        play(engine, request)
        return
    run = subprocess.run(
        [engine], input=json.dumps(request) + "\n", capture_output=True,
        encoding="utf-8", check=True,
    )
    reply = json.loads(run.stdout)
    if "error" in reply:
        sys.exit(reply["error"])
    if args.discard_adventure:
        print("中断した冒険を破棄し、宿に戻りました。")
        return
    if args.preview:
        result = reply["result"]
        if "battle" in result:
            print_battle(result)
        if result.get("phase") == "area":
            print("エリアのカード")
            for card in result["cards"]:
                print(card["label"])
        elif result.get("phase") != "battle":
            print_message(result)
            for choice in result.get("choices", []):
                print(f"  {choice['label']}")
        return
    for row in reply["result"]["scenarios"]:
        label = f"[{row['format']}] {row['title']}" if "title" in row else f"[{row['error']}]"
        print(f"{label}\t{row['path']}")


if __name__ == "__main__":
    main()
