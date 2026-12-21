"""Py export only reads verified IWA-managed custom portraits on explicit opt-in."""
from base64 import b64decode
from hashlib import sha256
import json
import os
from unittest.mock import patch
from pathlib import Path
import tempfile
import sys
import xml.etree.ElementTree as ET

from engine_test_client import engine_requests


PIXEL = b64decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=")


def run(root):
    inns = root / "Inns"
    portraits = root / "Portraits"
    inns.mkdir()
    portraits.mkdir()
    inn = inns / "host.json"
    dest = root / "new-py"
    key = sha256(PIXEL).hexdigest().upper() + ".png"

    def command(operation, **fields):
        return engine_requests(dict(command=operation, inn_path=str(inn), **fields))[0]

    (portraits/key).write_bytes(PIXEL)
    empty = command("inn_create", name="検証宿")["result"]
    live = command("inn_register_adventurer", name="管理画像の冒険者", revision=empty["revision"],
                   profile=dict(sex="男性", age="若者", aptitude="勇将型", traits=[], portrait=key))["result"]
    get_export = lambda **opts: command("export_py_inn", revision=command("inn_get")["result"]["revision"],
                                        destination_path=str(dest), **opts)

    def fail(**options):
        reply = get_export(**options)
        assert reply["error_code"] == "inn.export_portrait" and not dest.exists(), reply
        assert "「管理画像の冒険者」の顔画像" in reply["error"], reply
        assert str(root) not in reply["error"], reply

    fail()
    fail(include_managed_portraits=False)
    assert "include_managed_portraits must be a boolean" in get_export(include_managed_portraits=str(root))["error"]
    source = inn.read_bytes()
    save = json.loads(source)
    assert live["adventurers"] and save["adventurers"][0]["registration"]["profile"]["portrait"] == key

    def change(key, raw=source):
        doc = json.loads(raw)
        doc["adventurers"][0]["registration"]["profile"]["portrait"] = key
        inn.write_text(json.dumps(doc, ensure_ascii=False), encoding="utf-8")

    outside = root / key
    outside.write_bytes(PIXEL)
    for bad in (str(outside), "../"+key, r"..\\"+key, "classic/Common/default.bmp",
                "legacy-relative.png", key+":private", key+".exe"):
        change(bad)
        fail(include_managed_portraits=True)

    change(key)
    (portraits/key).rename(portraits/"hidden.demo")
    fail(include_managed_portraits=True)
    try:
        # Windows CI may lack developer mode; still exercise this on hosts that allow file symlinks.
        (portraits/key).symlink_to(outside)
    except OSError as error:
        print(f"File link check skipped: {error}")
    else:
        fail(include_managed_portraits=True)
        (portraits/key).unlink()
    (portraits/"hidden.demo").rename(portraits/key)

    try:
        moved = root / "actual-portraits"
        portraits.rename(moved)
        portraits.symlink_to(moved, target_is_directory=True)
    except OSError as error:
        print(f"Directory link check skipped: {error}")
        if moved.exists() and not portraits.exists():
            moved.rename(portraits)
    else:
        fail(include_managed_portraits=True)
        if portraits.is_symlink():
            # Windows distinguishes directory links in Path.unlink.
            portraits.rmdir() if sys.platform == "win32" else portraits.unlink()
        moved.rename(portraits)

    for payload in (PIXEL[:-1]+b"X", b"\x89PNG\r\n\x1a\n"+b"\0"*(2*1024*1024+1)):
        (portraits/key).write_bytes(payload)
        fail(include_managed_portraits=True)
    not_a_picture = b"not an image despite matching filename"
    bogus = sha256(not_a_picture).hexdigest()+".png"
    (portraits/bogus).write_bytes(not_a_picture)
    change(bogus)
    fail(include_managed_portraits=True)
    (portraits/key).write_bytes(PIXEL)

    # Do not replace an unrelated preserved picture silently.
    conflicting = json.loads(source)
    conflicting["adventurers"][0]["source_profile"] = {"portraits": [list(PIXEL[:-1]+b"X")]}
    inn.write_text(json.dumps(conflicting, ensure_ascii=False), encoding="utf-8")
    fail(include_managed_portraits=True)

    # Verify active-party and album writes from the actual stored portrait key.
    inn.write_bytes(source)
    en = command("inn_enlist_adventurer", adventurer_id=live["adventurers"][0]["id"], revision=live["revision"])["result"]
    saved = json.loads(inn.read_bytes())
    registered = saved["party"]["members"][0]["registration"]
    saved["album"] = [dict(name="管理画像の記録", level=2, coupons={}, profile=registered["profile"])]
    inn.write_text(json.dumps(saved, ensure_ascii=False), encoding="utf-8")
    custom = root / "別の顔画像"
    portraits.rename(custom)
    with patch.dict(os.environ, CARDWIRTH_MANAGED_PORTRAITS=str(custom)):
        assert get_export(include_managed_portraits=False)["error_code"] == "inn.export_portrait"
        custom_export = command("export_py_inn", revision=command("inn_get")["result"]["revision"],
                                destination_path=str(root / "custom-py"), include_managed_portraits=True)
        assert "result" in custom_export, custom_export
    custom.rename(portraits)
    before = inn.read_bytes()
    reply = get_export(include_managed_portraits=True)
    assert "result" in reply and reply["result"]["adventurers"] == 1, reply
    assert before == inn.read_bytes() and (portraits/key).read_bytes() == PIXEL
    for xml in (*dest.glob("Adventurer/*.xml"),*dest.glob("Album/*.xml")):
        element=ET.parse(xml).getroot()
        path=element.findtext("Property/ImagePaths/ImagePath")
        assert path.startswith("Material/") and (dest/path).read_bytes()==PIXEL
    exported = engine_requests(dict(command="inspect_inn_import", source_path=str(dest)))[0]["result"]
    assert not exported["warnings"] and exported["album"]==1
    dest_json=inns/"reimport.json"
    result=engine_requests(dict(command="import_inn", source_path=str(dest), inn_path=str(dest_json),
                                revision=exported["revision"]))[0]
    assert "result" in result,result
    restored=json.loads(dest_json.read_bytes())
    assert bytes(restored["party"]["members"][0]["source_profile"]["portraits"][0])==PIXEL
    assert bytes(restored["album"][0]["source_profile"]["portraits"][0])==PIXEL


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        run(Path(temp))
    print("Managed Py portraits: explicit opt-in, safe rejection, exact copy and round-trip passed")

