"""NEXT 1.60-15 inn records, without distributed assets."""
import json
import struct
import xml.etree.ElementTree as ET
from coupon_roundtrip import next_message
from pathlib import Path
from tempfile import TemporaryDirectory

from dialogue import field, number
from engine_test_client import engine_requests
from next_combat_cards import cast, next_text, card, life_motion


def run(root):
    src = root / "試験宿"
    src.mkdir()
    settings_header = field("DATAVERSION_13") + bytes(18)
    env = settings_header + bytes(3 + 4)  # Two stamp lists, gossips, storage count.
    header = bytes(2) + field("宿") + bytes(4) + field("アン\r\n") + field("隊")
    (src / "隊.wpl").write_bytes(header + number(1000) + b"\0")
    item = card(src, 3, 1, "薬", 1, life_motion(0, 2), uses=3)
    member = bytearray(cast("アン", 0, False, [item]))
    member[2] = 0
    member[-1] = 2
    member += (field("称号") + number(1)) * 2
    stock = bytes(2) + field("薬") + field("説明") + b"\2" + field("薬") + number(1)
    (src / "薬.wid").write_bytes(item)
    settings = src / "Environment.wyd"
    settings.write_bytes(env + b"\1" + stock + number(3000) + next_text("隊"))
    party = src / "隊.wpt"
    body = (number(71) + member + b"\0" + next_text("隊") + number(1)
            + field("薬") + number(2) + b"\1" + number(1000) + bytes(9))
    party.write_bytes(body)
    inspect = dict(command="inspect_inn_import", source_path=str(src))
    preview, = engine_requests(inspect)
    assert "result" in preview, preview
    view = preview["result"]
    assert view["format"] == "NEXT" and view["version"] == 13
    assert view["cards"] == 2 and not view["warnings"], view
    dest = root / "new.json"
    create = dict(inspect, command="import_inn", inn_path=str(dest), revision=view["revision"])
    result, inventory = engine_requests(create, dict(command="inn_inventory", inn_path=str(dest)))
    assert "result" in result, result
    data = json.loads(dest.read_bytes())
    assert data["shared_money"] == 3000 and data["party"]["money"] == 1000
    profile = data["party"]["members"][0]["source_profile"]
    assert profile["original_coupons"] == [["称号", 1]] * 2
    assert inventory["result"]["backpack"][0]["remaining_uses"] == 2, inventory
    original = settings.read_bytes()
    stamps = next_text("交易都市リューン\r\n洞窟\r\n")
    settings.write_bytes(env[:-6] + stamps + original[len(env)-5:])
    preview, = engine_requests(inspect)
    stamped = root / "stamped.json"
    request = dict(create, inn_path=str(stamped), revision=preview["result"]["revision"])
    assert "result" in engine_requests(request)[0]
    assert set(json.loads(stamped.read_bytes())["completion_stamps"]) == {"交易都市リューン", "洞窟"}
    for invalid in (stamps[:-1], stamps + b"\1" + original[len(env)-4:]):
        settings.write_bytes(env[:-6] + invalid)
        assert "error" in engine_requests(inspect)[0]
    # Confirmed against NEXT 1.60-15: a CP932 string of CRLF-terminated
    # gossips follows the completion stamps, before the card storage references.
    gossips = next_text("街道の噂\r\n港の噂\r\n")
    converted = next_text("冒険済み\r\n")
    settings.write_bytes(settings_header + converted + b"\0" + gossips + original[len(env)-4:])
    preview, = engine_requests(inspect)
    transfer = root / "transferred.json"
    request = dict(create, inn_path=str(transfer), revision=preview["result"]["revision"])
    assert "result" in engine_requests(request)[0]
    transferred = json.loads(transfer.read_bytes())
    assert transferred["completion_stamps"] == ["冒険済み"]
    assert set(transferred["gossips"]) == {"街道の噂", "港の噂"}
    settings.write_bytes(settings_header + converted[:-1])
    assert "error" in engine_requests(inspect)[0]
    prefix = settings_header + next_text("冒険済み\r\n洞窟\r\n") + stamps + gossips
    headers = original[len(env):]
    # Two storage references to the same WID with independent use counts;
    # the WID also remains equipped and in the party backpack.
    storage = number(2) + field("薬") + number(3) + b"\1" + field("薬") + number(1) + b"\1"
    settings.write_bytes(prefix + storage + headers)
    snapshot = settings.read_bytes()
    preview, = engine_requests(inspect)
    assert "result" in preview, preview
    with_gossips = root / "gossips.json"
    request = dict(create, inn_path=str(with_gossips), revision=preview["result"]["revision"])
    created, = engine_requests(request)
    assert "result" in created, (preview, created)
    stored = json.loads(with_gossips.read_bytes())
    assert len(stored["storage"]) == 2
    assert stored["storage"][0].get("remaining_uses") is None  # full uses in the WID
    assert stored["storage"][1]["remaining_uses"] == 1
    assert stored["party"]["backpack"][0]["remaining_uses"] == 2
    assert set(stored["gossips"]) == {"街道の噂", "港の噂"}
    assert sorted(stored["completion_stamps"]) == sorted(["冒険済み", "交易都市リューン", "洞窟"])
    assert settings.read_bytes() == snapshot
    # After NEXT converts the active party, records it has not rewritten
    # can still be Classic. The storage and both parties share one WID.
    from classic_inn_import import fixture
    legacy = root / "Classic"
    fixture(legacy, 10)
    for name in ("西.wpl", "西.wpt", "待機.wch", "待機.wcp", "薬.wid"):
        (src / name).write_bytes((legacy / name).read_bytes())
    preview, = engine_requests(inspect)
    view = preview["result"]
    assert not view["warnings"] and view["cards"] == 7, view
    mixed = root / "mixed.json"
    created, inv = engine_requests(
        dict(create, inn_path=str(mixed), revision=view["revision"]),
        dict(command="inn_inventory", inn_path=str(mixed)))
    assert "result" in created, created
    state = json.loads(mixed.read_bytes())
    assert state["adventurers"][0]["name"] == "待機"
    assert state["waiting_parties"][0]["members"][0]["name"] == "ノア"
    assert state["party"]["members"][0]["name"] == "アン"
    assert [c["remaining_uses"] for c in inv["result"]["storage"]] == [3, 1]
    assert inv["result"]["backpack"][0]["remaining_uses"] == 2
    for name in ("西.wpt", "待機.wcp"):
        path = src / name
        path.write_bytes(path.read_bytes()[:-1])
        assert "error" in engine_requests(inspect)[0]
        path.write_bytes((legacy / name).read_bytes())
    for name in ("西.wpl", "西.wpt", "待機.wch", "待機.wcp"):
        (src / name).unlink()
    (src / "薬.wid").write_bytes(item)
    settings.write_bytes(original)
    # One shared copy, two personal copies and the equipped item must stay distinct.
    marker = b"\0\2" + field("称号")
    assert body.count(marker) == 1
    personal = b"\2\3" + item + b"\3" + item + marker[1:]
    party.write_bytes(body.replace(marker, personal))
    preview, = engine_requests(inspect)
    assert "result" in preview, preview
    merged = preview["result"]
    assert merged["cards"] == 4 and merged["skipped_cards"] == 0, merged
    warning, = merged["warnings"]
    assert warning["kind"] == "merge_personal_backpack" and warning["target"] == "隊"
    target = root / "merged.json"
    request = dict(create, inn_path=str(target), revision=merged["revision"])
    assert "error" in engine_requests(request)[0] and not target.exists()
    created, inv = engine_requests(dict(request, allow_partial=True),
                                   dict(command="inn_inventory", inn_path=str(target)))
    assert "result" in created, created
    assert [c["remaining_uses"] for c in inv["result"]["backpack"]] == [2, 3, 3], inv
    assert len(inv["result"]["pockets"][0]) == 1
    skill = bytearray(item[:-7] + bytes([0, 2, 7, 1]))
    skill[2] = 5
    party.write_bytes(body.replace(marker, b"\1\5" + skill + marker[1:]))
    preview, = engine_requests(inspect)
    assert "result" in preview, preview
    dest = root / "skill.json"
    result, = engine_requests(dict(request, inn_path=str(dest), allow_partial=True,
                                   revision=preview["result"]["revision"]))
    assert "result" in result, result
    bag = json.loads(dest.read_bytes())["party"]["backpack"]
    assert len(bag) == 2 and bytes(bag[1]["next_wid"]) == skill
    # Native member-pocket records may contain either value of the NEXT
    # backpack-compatibility byte. Preserve both, but do not put the unknown
    # non-compatible definition into shared stock.
    locked = bytes(skill[:-1]) + b"\0"
    assert body.count(item + b"\0") == 1
    party.write_bytes(body.replace(item + b"\0", item + b"\2" + skill + locked))
    preview, = engine_requests(inspect)
    bound = root / "member-skills.json"
    created, inv = engine_requests(dict(create, inn_path=str(bound), revision=preview["result"]["revision"]),
                                   dict(command="inn_inventory", inn_path=str(bound)))
    assert "result" in created, created
    assert [r["movable"] for r in inv["result"]["pockets"][0] if r["kind"]=="skill"]==[True,False], inv
    assert json.loads(bound.read_bytes())["party"]["members"][0]["skills"][1]["learned"]
    beast = card(src, 6, 2, "炎", 3, life_motion(1, 4), uses=2, keycodes=["炎", "火&水"])
    summon = bytes([8, 8, 7, 0, 0, 0, 0]) + number(1) + beast
    charm = card(src, 3, 3, "護符", 1, summon)
    import io
    import wave
    buf = io.BytesIO()
    with wave.open(buf, "wb") as wav:
        wav.setparams((1, 1, 8000, 0, "NONE", ""))
        wav.writeframes(b"\x80" * 16)
    audio = buf.getvalue()
    offset = charm.index(summon) + len(summon) + 3
    charm = charm[:offset] + b"\2" + bytes([len(audio)]) + audio + charm[offset+1:]
    party.write_bytes(body.replace(marker, b"\3\5" + skill + b"\6" + beast + b"\3" + charm + marker[1:]))
    preview, = engine_requests(inspect)
    full = root / "full.json"
    created, = engine_requests(dict(request, inn_path=str(full), allow_partial=True,
                                    revision=preview["result"]["revision"]))
    folder = root / "Py"
    exported, = engine_requests(dict(command="export_py_inn", inn_path=str(full),
                                      revision=created["result"]["revision"], destination_path=str(folder)))
    assert exported["result"]["cards"] == 5, exported
    checked, = engine_requests(dict(inspect, source_path=str(folder)))
    assert checked["result"]["cards"] == 5 and not checked["result"]["warnings"], checked
    path = folder/"Party/P000000"
    skill_xml = ET.parse(next((path/"SkillCard").glob("*.xml")))
    assert skill_xml.findtext("Property/Level") == "1" and skill_xml.findtext("Property/UseLimit") == "7"
    assert skill_xml.find("Motions/Motion").attrib == dict(type="Heal", element="All", damagetype="Normal", value="2")
    beast_xml = ET.parse(next((path/"BeastCard").glob("*.xml")))
    assert beast_xml.findtext("Property/KeyCodes") == r"炎\n火&水"
    assert beast_xml.findtext("Property/Attachment") == "False"
    items = {x.findtext("Property/Name"): x for x in map(ET.parse, (path/"ItemCard").glob("*.xml"))}
    assert (folder/items["護符"].findtext("Property/SoundPath")).read_bytes() == audio
    assert items["薬"].findtext("Property/UseLimit") == "2"
    assert items["護符"].findtext("Motions/Motion/Beasts/BeastCard/Property/Name") == "炎"
    assert ET.parse(folder/"Adventurer/A000001.xml").findtext("ItemCards/ItemCard/Property/UseLimit") == "3"
    # Never emit an incomplete card when its event cannot be translated.
    special = card(src, 3, 1, "薬", 1, life_motion(0, 2), events=[next_message("発動")])
    party.write_bytes(body.replace(item, special))
    preview, = engine_requests(inspect)
    special_path = root / "event.json"
    created, = engine_requests(dict(create, inn_path=str(special_path), revision=preview["result"]["revision"]))
    blocked = root / "blocked"
    refused, = engine_requests(dict(command="export_py_inn", inn_path=str(special_path),
                                     revision=created["result"]["revision"], destination_path=str(blocked)))
    assert refused["error_code"] == "inn.export_card" and not blocked.exists(), refused
    assert refused["error_args"]["name"] == "薬"
    party.write_bytes(body.replace(marker, b"\1\5" + item + marker[1:]))
    assert "error" in engine_requests(inspect)[0]
    for bad in (body[:-1], body[:-13] + number(123) + bytes(9), body + b"\1"):
        party.write_bytes(bad)
        assert "error" in engine_requests(inspect)[0]
    party.write_bytes(body)
    # A waiting member has a separate portrait and a personal backpack.
    waiting = member.replace(next_text("アン"), next_text("メイ"), 1)
    wcp = src / "メイ.wcp"
    wch = src / "メイ.wch"
    wcp.write_bytes(waiting.replace(marker, b"\1\5" + skill + marker[1:]))
    assert "error" in engine_requests(inspect)[0]
    wch.write_bytes(bytes(2) + field("別人") + bytes(4))
    assert "error" in engine_requests(inspect)[0]
    wch.write_bytes(bytes(2) + field("メイ") + number(3) + b"abc")
    preview, = engine_requests(inspect)
    view = preview["result"]
    assert view["adventurers"] == 2 and view["cards"] == 4, view
    warning, = view["warnings"]
    assert warning["target"] == "メイ（待機中）" and "宿のカード置場" in warning["reason"]
    dest = root / "waiting.json"
    request = dict(create, inn_path=str(dest), revision=view["revision"])
    assert "error" in engine_requests(request)[0] and not dest.exists()
    result, = engine_requests(dict(request, allow_partial=True))
    assert "result" in result, result
    saved = json.loads(dest.read_bytes())
    assert len(saved["party"]["backpack"]) == 1
    stored, = saved["storage"]
    assert bytes(stored["next_wid"]) == skill
    standby, = saved["adventurers"]
    assert bytes(standby["source_profile"]["portraits"][0]) == b"abc"
    assert len(standby["items"]) == 1
    wcp.write_bytes(waiting)
    assert engine_requests(inspect)[0]["result"]["warnings"] == []
    wcp.write_bytes(waiting + b"\1")
    assert "error" in engine_requests(inspect)[0]
    wcp.write_bytes(waiting)
    (src / "隊.wpl").write_bytes(header + number(1000) + b"\1")
    assert engine_requests(inspect)[0]["error_code"] == "inn.import_in_progress"
    (src / "隊.wpl").write_bytes(header + number(1000) + b"\0")
    # NEXT 1.60-15 uses the Classic layout inside the normal NEXT container.
    from next_combat_cards import classic_image
    picture = classic_image()
    album = src / "引退者.wrm"
    record = (bytes(2) + field("引退者") + picture + struct.pack("<h", 4) + bytes(6)
              + struct.pack("<14h", 9, 8, 7, 6, 5, 4, -3, -2, -1, 0, 1, -3, 0, 7)
              + bytes(4) + field("TEXT\r\n紹介") + number(1) + field("称号") + number(2))
    for damaged in (record[:-1], record + b"\1"):
        album.write_bytes(damaged)
        rejected, = engine_requests(inspect)
        assert "error" in rejected and "引退者.wrm" in rejected["error"], rejected
    album.write_bytes(record)
    preview, = engine_requests(inspect)
    assert preview["result"]["album"] == 1 and not preview["result"]["warnings"], preview
    dest = root / "album.json"
    imported, = engine_requests(dict(create, inn_path=str(dest), revision=preview["result"]["revision"]))
    assert "result" in imported, imported
    data, = engine_requests(dict(command="inn_album", inn_path=str(dest)))
    entry, = data["result"]["entries"]
    assert (entry["name"], entry["level"], entry["coupons"]) == ("引退者", 4, {"称号": 2})
    assert entry["aptitudes"] == dict(physical=[9,8,7,6,5,4], mental=[-3,-2,-1,0,1], enhance=[-3,0,7])
    assert bytes(entry["source_profile"]["portraits"][0]) == picture[4:]
    assert entry["source_profile"]["description"] == "紹介" and album.read_bytes() == record


if __name__ == "__main__":
    with TemporaryDirectory() as folder:
        run(Path(folder))
    print("NEXT inn migration passed")
