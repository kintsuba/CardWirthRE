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
    def import_into(src, target):
        preview = result("inspect_inn_import", source_path=str(src))
        assert not preview["warnings"], preview
        return result("import_inn", source_path=str(src), inn_path=str(target), revision=preview["revision"])

    imported = import_into(py, original)
    original_data = original.read_bytes()
    dest = root / "風の宿"
    def export(source=original, revision=imported["revision"], target=dest):
        return request("export_next_transfer_inn", inn_path=str(source), revision=revision,
                       destination_path=str(target))

    assert "error" in export(revision="stale") and not dest.exists()
    assert "error" in export(target=root / "違う名前")
    reply = export()
    assert reply.get("result") == dict(format="ClassicTransfer", target="CardWirthNext", version=10, files=8), reply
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
    write("ItemCard/medicine.xml", """<ItemCard><Property><Id>2</Id><Name>試験薬</Name>
<UseLimit max="3">2</UseLimit></Property></ItemCard>""")
    with_card = root / "with-card.json"
    card_save = import_into(py, with_card)
    rejected = export(with_card, card_save["revision"], refused)
    assert rejected["error_code"] == "inn.next_transfer_blocked", rejected
    assert "カード置き場" in rejected["error_args"]["name"] and not refused.exists(), rejected
    for change in (
        lambda s: s.update(shared_money=1_000_000),
        lambda s: s.update(gossips=["😀"]),
        lambda s: s["adventurers"][0]["coupons"].update(新規=3),
        lambda s: s["adventurers"][0]["source_profile"].update(portraits=[[1, 2, 3]]),
        lambda s: s["album"][0].pop("aptitudes"),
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
