"""A Py inn can become a plain legacy folder for NEXT's built-in conversion."""
import json
from pathlib import Path
import struct
from tempfile import TemporaryDirectory

from engine_test_client import engine_requests


def request(command, **args):
    return engine_requests(dict(command=command, **args))[0]


def result(command, **args):
    r = request(command, **args)
    assert "result" in r, r
    return r["result"]


def run(root):
    py = root / "Py"
    def write(path, value):
        p = py / path
        p.parent.mkdir(parents=True, exist_ok=True)
        if isinstance(value, bytes):
            p.write_bytes(value)
        else:
            p.write_text(value, encoding="utf-8")

    write("Environment.xml", """<Environment dataVersion="1"><Property><Name>風の宿</Name>
<Cashbox>1234</Cashbox><NowSelectingParty>Party/one/Party.xml</NowSelectingParty>
</Property><Gossips><Gossip>噂</Gossip></Gossips><CompleteStamps><CompleteStamp>冒険</CompleteStamp></CompleteStamps>
</Environment>""")
    person = """<Adventurer><Property><Name>{}</Name><Level>2</Level>
<ImagePath>Material/face.bmp</ImagePath><Description>紹介&#10;続き</Description>
<Ability><Physical dex="8" agl="7" int="5" str="6" vit="6" min="6"/>
<Mental aggressive="-1" cheerful="2" brave="-3" cautious="4" trickish="-5"/>
<Enhance avoid="-2" resist="3" defense="4"/></Ability>
<Feature><Resist ice="True"/></Feature><Coupons><Coupon value="2">勇者</Coupon></Coupons></Property>
</Adventurer>"""
    pix = bytes((27, 95, 136, 0)) * 94
    bmp = struct.pack("<2sIHHI", b"BM", 54 + len(pix), 0, 0, 54)
    bmp += struct.pack("<IiiHHIIiiII", 40, 1, 94, 1, 24, 0, len(pix), 0, 0, 0, 0) + pix
    write("Material/face.bmp", bmp)
    for stem, name in [("one", "リサ"), ("two", "カイ"), ("three", "エーン"), ("four", "ヨウ")]:
        write(f"Adventurer/{stem}.xml", person.format(name))
    party = '<Party><Property><Name>{}</Name><Money>{}</Money><Members>{}</Members></Property></Party>'
    write("Party/one/Party.xml", party.format("検証隊", 310, "<Member>one</Member><Member>four</Member>"))
    write("Party/two/Party.xml", party.format("東の隊", 90, "<Member>two</Member>"))
    write("Album/senior.xml", person.format("先輩").replace("Adventurer>", "Album>"))
    original = root / "original.json"
    def import_into(src, target, allow_partial=False):
        preview = result("inspect_inn_import", source_path=str(src))
        assert not preview["warnings"] or allow_partial, preview
        return result("import_inn", source_path=str(src), inn_path=str(target),
                      revision=preview["revision"], allow_partial=allow_partial)

    imported = import_into(py, original)
    original_data = original.read_bytes()
    dest = root / "風の宿"
    def export(source=original, revision=imported["revision"], target=dest, **options):
        return request("export_next_transfer_inn", inn_path=str(source), revision=revision,
                       destination_path=str(target), **options)

    def inspect(source=original, revision=imported["revision"], target=dest, **options):
        return request("inspect_next_transfer_inn", inn_path=str(source), revision=revision,
                       destination_path=str(target), **options)

    inspection = inspect(preview_only=False, allow_py_omissions=True)
    assert inspection["result"]["omissions"] == [] and not dest.exists(), inspection
    assert "error" in inspect(revision="stale") and not dest.exists()
    assert "error" in export(revision="stale") and not dest.exists()
    assert "error" in export(target=root / "違う名前")
    assert export(preview_only=True)["result"]["omissions"] == [] and not dest.exists()
    assert "error" in export(preview_only="true") and not dest.exists()
    reply = export()
    assert reply.get("result") == dict(format="ClassicTransfer", target="CardWirthNext",
                                      version=10, files=8, omissions=[]), reply
    listed = {p.name: p.read_bytes() for p in dest.iterdir()}
    assert listed["Environment.wyd"].startswith(b"\x0f\0\0\0DATAVERSION_10\0")
    assert "error" in export() and listed == {p.name: p.read_bytes() for p in dest.iterdir()}
    assert original.read_bytes() == original_data
    roundtrip = root / "restored.json"
    import_into(dest, roundtrip)
    def normalize(data):
        data.pop("last_adventurer_id")
        people = data["adventurers"] + data["party"]["members"]
        people += [m for p in data["waiting_parties"] for m in p["members"]]
        for m in people:
            m["registration"].pop("id")
        return data
    assert normalize(json.loads(roundtrip.read_bytes())) == normalize(json.loads(original_data))
    parallel = root / "another"
    parallel.mkdir()
    same_name = parallel / dest.name
    assert "result" in export(target=same_name)
    assert {p.name: p.read_bytes() for p in same_name.iterdir()} == listed
    trial = root / "mutated.json"
    negative_parent = root / "errors"
    negative_parent.mkdir()
    refused = negative_parent / dest.name
    environment = py / "Environment.xml"
    environment.write_text(environment.read_text(encoding="utf-8").replace(
        "</Environment>", """<SavedVariables>
<Variables scenario="塔" author="作者"><Flags><Flag name="到達" value="True"/></Flags></Variables>
<Variables scenario="城" author="別"><Variants><Variant name="特殊" type="Unknown" value="x"/></Variants></Variables>
</SavedVariables></Environment>"""), encoding="utf-8")
    write("PartyRecord/old.xml", """<PartyRecord><Property><Name>保存した編成</Name><Money>10</Money>
<SuspendLevelUp>False</SuspendLevelUp><Members><Member name="リサ">one</Member></Members></Property>
<BackpackRecord><CardRecord name="薬" desc="" author="" scenario="" uselimit="3"/></BackpackRecord>
</PartyRecord>""")
    compatible = root / "with-py-extensions.json"
    saved = import_into(py, compatible, allow_partial=True)
    compatible_data = compatible.read_bytes()
    found = inspect(compatible, saved["revision"], refused)
    assert "result" in found and not refused.exists(), found
    expected = {"py_saved_variables": 1, "py_archived_variables": 1, "py_party_records": 1}
    assert {o["kind"]: o["count"] for o in found["result"]["omissions"]} == expected
    assert all(o["detail"] for o in found["result"]["omissions"])
    empty_map = root / "empty-variables.json"
    empty_data = json.loads(compatible_data)
    empty_data["wsn_scenario_variables"]["空シナリオ"] = {}
    empty_map.write_text(json.dumps(empty_data), encoding="utf-8")
    empty_revision = result("inn_get", inn_path=str(empty_map))["revision"]
    empty_preview = inspect(empty_map, empty_revision, refused)
    assert {o["kind"]: o["count"] for o in empty_preview["result"]["omissions"]} == {
        **expected, "py_saved_variables": 2
    } and not refused.exists()

    assert "error" in export(compatible, saved["revision"], refused) and not refused.exists()
    assert "error" in export(compatible, "stale", refused, allow_py_omissions=True) and not refused.exists()
    written = export(compatible, saved["revision"], refused, allow_py_omissions=True)
    assert written == found and compatible.read_bytes() == compatible_data
    assert {p.name: p.read_bytes() for p in refused.iterdir()} == listed
    blocked_parent = root / "blocked"
    blocked_parent.mkdir()
    refused = blocked_parent / dest.name
    unknown = py / "unknown.xml"
    write("unknown.xml", "<Unsupported><Money>20</Money></Unsupported>")
    unclassified = root / "unclassified.json"
    unknown_save = import_into(py, unclassified, allow_partial=True)
    for option in (dict(preview_only=True), dict(allow_py_omissions=True)):
        denied = export(unclassified, unknown_save["revision"], refused, **option)
        assert "unknown.xml" in denied["error"] and not refused.exists(), denied
    unknown.unlink()
    write("PartyRecord/extra.xml", "<PartyRecord><Unexpected/></PartyRecord>")
    ambiguous = root / "ambiguous.json"
    rejected_save = import_into(py, ambiguous, allow_partial=True)
    assert "PartyRecord/extra.xml" in export(ambiguous, rejected_save["revision"], refused,
                                            allow_py_omissions=True)["error"]
    (py / "PartyRecord/extra.xml").unlink()
    write("ItemCard/medicine.xml", """<ItemCard><Property><Id>2</Id><Name>試験薬</Name>
<UseLimit max="3">2</UseLimit></Property></ItemCard>""")
    with_card = root / "with-card.json"
    card_save = import_into(py, with_card, allow_partial=True)
    rejected = export(with_card, card_save["revision"], refused, allow_py_omissions=True)
    assert rejected["error_code"] == "inn.next_transfer_blocked", rejected
    assert "カード置き場" in rejected["error_args"]["name"] and not refused.exists(), rejected
    for change in (
        lambda s: s.update(shared_money=1_000_000),
        lambda s: s.update(gossips=["😀"]),
        lambda s: s["adventurers"][0]["coupons"].update(新規=3),
        lambda s: s["adventurers"][0]["source_profile"].update(portraits=[[1, 2, 3]]),
        lambda s: s["album"][0].pop("aptitudes"),
        lambda s: s["album"][0]["aptitudes"]["mental"].__setitem__(0, 1.5),
    ):
        save = json.loads(original_data)
        change(save)
        trial.write_text(json.dumps(save), encoding="utf-8")
        revision = result("inn_get", inn_path=str(trial))["revision"]
        assert "error" in export(trial, revision, refused) and not refused.exists()

if __name__ == "__main__":
    with TemporaryDirectory() as folder:
        run(Path(folder))
    print("Py to plain NEXT transfer and strict preflight passed")
