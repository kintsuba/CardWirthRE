"""Test the public battle view for exposed and concealed enemy pockets."""
from pathlib import Path
import sys
import tempfile

from coupon_roundtrip import CHOOSE, compact, next_node, next_text, write_next_area, write_summary
from dialogue import classic_cast, number
from next_combat_cards import classic_combat_card, life_motion
from next_opening import beast_wid, engine_requests, write_test_item
from skill_roundtrip import NAME, next_menu, skill_wid
from suspend_area import classic_battle_fixture, wsn_battle_fixture


def next_fixture(folder, reversed_duration=1):
    write_summary(folder, 70000, "暴露中の敵の所持札を確認します。")
    write_next_area(folder, next_node(0), [
        next_menu("番兵と戦う", next_node(2, payload=b"\1"), 250),
    ])

    def enemy(cast_id, x):
        flag = b"hidden\0" if cast_id == 5 else b"\0"
        return (compact(cast_id) + number(0) + number(len(flag)) + flag
                + number(100) + number(x) + number(100) + b"\0")

    (folder / "Battle1.wid").write_bytes(
        b"\xff\7" + next_text("暴露状態の確認") + b"\1\0\1\5"
        + b"".join(enemy(cast_id, x) for cast_id, x in enumerate((76, 204, 332, 460, 512), start=1))
        + next_text("DefBattle.mid")
    )
    write_test_item(folder, "番兵の薬", "番兵が持つ道具。")
    item = (folder / "Item1.wid").read_bytes()
    skill = skill_wid(folder.name)
    beast = beast_wid(folder.name, "小さな使い魔", "番兵に従う召喚獣。")
    for cast_id, name, duration, reversed_, has_cards in (
        (1, "暴露された番兵", 1, False, True),
        (2, "未暴露の番兵", 0, False, True),
        (3, "反転した番兵", reversed_duration, True, True),
        (4, "手ぶらの番兵", 1, False, False),
        (5, "非表示の番兵", 1, False, True),
    ):
        coupons = b"\1" + (
            b"\1" + number(len(mark := "：Ｒ".encode("cp932") + b"\0")) + mark + number(0)
            if reversed_ else b"\0"
        )
        pockets = b"".join(b"\1" + card for card in (item, skill, beast)) if has_cards else bytes(3)
        cast = (b"\x80\7\2" + number(0) + next_text(name) + compact(cast_id)
                + bytes(2) + b"\1" + next_text("TEXT\r\n確認用の番兵。")
                + bytes([100, 100, 0, 0, 0, 0, 0]) + bytes([6] * 6)
                + bytes(9) + bytes([duration, 0]) + bytes(8)
                + pockets + coupons)
        (folder / f"Mate{cast_id}.wid").write_bytes(cast)
    return folder / "Summary.wsm"


def check_next(folder):
    summary = next_fixture(folder)
    replies = engine_requests(dict(command="start", path=str(summary), party_size=2,
                                   member_coupons=[[], []]),
                              dict(command="click", id=0),
                              dict(command="start_battle_round"))
    battle = replies[1]
    assert battle["phase"] == "battle", battle
    enemy, concealed, reversed_, empty = battle["battle"]["enemies"]
    assert enemy["face_up_turns"] == 1 and enemy["hp"] == 100, enemy
    cards = enemy["owned_cards"]
    assert [(c["kind"], c["index"], c["name"]) for c in cards] == [
        ("skill", 0, NAME), ("item", 0, "番兵の薬"), ("beast", 0, "小さな使い魔")
    ], cards
    assert all(not c["movable"] and c["description"] and c["author"] and c["scenario"]
               for c in cards), cards
    assert cards[2]["remaining_uses"] == 3, cards
    assert "owned_cards" not in concealed, concealed
    assert reversed_["reversed"] and "owned_cards" not in reversed_, reversed_
    assert empty["owned_cards"] == [], empty
    later = replies[2]["battle"]["enemies"][0]
    assert "owned_cards" not in later and "face_up_turns" not in later, later


def check_classic(folder):
    summary = classic_battle_fixture(folder)
    cast = classic_cast("Enemy", 1, hp=100, max_hp=100)
    # The tail begins with four dwords for Bind/Silence/FaceUp/AntiMagic,
    # then eight enhancement dwords and four pocket/coupon counts.
    assert cast[-64:] == bytes(64)
    item = classic_combat_card(3, "番兵の薬", 1, life_motion(0, 0, 2))
    (folder / "Mate1.wid").write_bytes(
        cast[:-56] + number(1) + cast[-52:-16] + number(1) + item + bytes(12)
    )
    start, ready, later = engine_requests(
        dict(command="start", path=str(summary), party_size=2),
        CHOOSE, dict(command="start_battle_round"),
    )
    for view in (start, ready):
        enemy = view["battle"]["enemies"][0]
        assert [card["name"] for card in enemy["owned_cards"]] == ["番兵の薬"], enemy
    assert "owned_cards" not in later["battle"]["enemies"][0], later


def check_wsn(folder):
    summary = wsn_battle_fixture(folder)
    (folder / "CastCard" / "Cast1.xml").write_text("""<CastCard><Property>
        <Id>1</Id><Name>Enemy</Name><Level>1</Level><Life max="100">100</Life>
        <Status><Bind duration="10"/><FaceUp duration="1"/></Status>
        </Property><ItemCards><ItemCard><Property>
        <Id>1</Id><Name>番兵の薬</Name><Description>退避用の薬。</Description>
        <Scenario>検証用シナリオ</Scenario><Author>検証用作者</Author>
        <Target>None</Target><UseLimit max="3">2</UseLimit>
        </Property></ItemCard></ItemCards></CastCard>""", encoding="utf8")
    start, ready, later = engine_requests(
        dict(command="start", path=str(summary), party_size=2),
        CHOOSE, dict(command="start_battle_round"),
    )
    for view in (start, ready):
        enemy = view["battle"]["enemies"][0]
        (item,) = enemy["owned_cards"]
        assert (item["name"], item["kind"], item["description"], item["scenario"],
                item["author"], item["remaining_uses"]) == (
            "番兵の薬", "item", "退避用の薬。", "検証用シナリオ", "検証用作者", 2
        ), item
    assert "owned_cards" not in later["battle"]["enemies"][0], later


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "--fixture":
        print(next_fixture(Path(sys.argv[2])))
    else:
        with tempfile.TemporaryDirectory() as work:
            check_next(Path(work) / "NEXT暴露")
            check_classic(Path(work) / "Classic暴露")
            check_wsn(Path(work) / "WSN暴露")
        print("Classic/NEXT/WSN: exposed owned cards and expiry OK; NEXT concealment, reversal and hidden/empty pockets")
