"""Import benign archives into an isolated scenario library and open the result."""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from tempfile import TemporaryDirectory
import os
import struct
import zipfile
import zlib

from coupon_roundtrip import next_message, write_classic_area, write_next_area, write_summary
from dialogue import message
from engine_test_client import engine_requests


def request(command, **fields):
    response, = engine_requests(dict(command=command, **fields))
    return response


def result(response):
    assert "result" in response, response
    return response["result"]


def inspect(path):
    return request("inspect_scenario_import", path=str(path))


def install(source, library, revision):
    return request("import_scenario", path=str(source),
                   destination_directory=str(library), source_revision=revision)


def check_loaded(entry, expected):
    assert Path(entry["path"]).is_file()
    play = result(request("start", path=entry["path"], party_size=1, member_levels=[1]))
    assert play["phase"] == "message" and play["message"] == expected, play


def zip_fixture(path, entries):
    with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED) as archive:
        for name, data in entries.items():
            archive.writestr(name, data)


def cab_fixture(path, entries):
    # One benign MSZIP block, with original Japanese byte names in CFFILE.
    body = b"".join(entries.values())
    deflater = zlib.compressobj(wbits=-15)
    compressed = b"CK" + deflater.compress(body) + deflater.flush()
    names, offset = [], 0
    for name, data in entries.items():
        names.append(struct.pack("<IIHHHH", len(data), offset, 0, 0, 0, 0x20)
                     + name.encode("cp932") + b"\0")
        offset += len(data)
    table = b"".join(names)
    data_offset = 44 + len(table)
    block = struct.pack("<IHH", 0, len(compressed), len(body)) + compressed
    header = struct.pack("<4sIIIIIBBHHHHH", b"MSCF", 0, data_offset + len(block),
                         0, 44, 0, 3, 1, 1, len(entries), 0, 0, 0)
    path.write_bytes(header + struct.pack("<IHH", data_offset, 1, 1) + table + block)


def lzh_fixture(path, entries, *, compressed=False):
    def crc16(data):
        crc = 0
        for byte in data:
            crc ^= byte
            for _ in range(8):
                crc = (crc >> 1) ^ (0xA001 if crc & 1 else 0)
        return crc

    def lh5(data):
        # Valid static-Huffman blocks that emit one literal run each,
        # without requiring an external LHA writer at test time.
        from itertools import groupby
        blocks = []
        for byte, group in groupby(data):
            size = len(list(group))
            blocks.append(f"{size:016b}" + "0" * 19 + f"{byte:09b}" + "0" * 8)
        bits = "".join(blocks)
        bits += "0" * (-len(bits) % 8)
        return bytes(int(bits[i:i+8], 2) for i in range(0, len(bits), 8))

    def entry(name, data):
        name = name.encode("cp932")
        payload = lh5(data) if compressed else data
        method = b"-lh5-" if compressed else b"-lh0-"
        rest = (method + struct.pack("<IIIBBB", len(payload), len(data), 0, 0x20, 0, len(name))
                + name + struct.pack("<H", crc16(data)))
        return bytes([len(rest), sum(rest) & 255]) + rest + payload

    path.write_bytes(b"".join(entry(name, data) for name, data in entries.items()) + b"\0")


def run(root):
    library = root / "library"
    library.mkdir()
    inputs = root / "inputs"
    inputs.mkdir()
    classic = inputs / "Classic folder"
    next_folder = inputs / "NEXT folder"
    write_summary(classic, 40000, "Classic import")
    write_classic_area(classic, message("", "Classic imported"))
    write_summary(next_folder, 70000, "NEXT import")
    write_next_area(next_folder, next_message("NEXT imported"))
    classic_files = {file.name: file.read_bytes() for file in classic.iterdir()}
    next_files = {file.name: file.read_bytes() for file in next_folder.iterdir()}
    japanese = "\u97f3.txt"
    original_asset = b"test asset"
    classic_files[japanese] = original_asset
    (classic / japanese).write_bytes(original_asset)

    zip_path = inputs / "collection.zip"
    zip_fixture(zip_path, {**{f"Package/Classic/{name}": data for name, data in classic_files.items()},
                           **{f"Package/NEXT/{name}": data for name, data in next_files.items()},
                           "Package/README.txt": b"Instructions"})
    raw_zip = inputs / "legacy.zip"
    zip_fixture(raw_zip, {**{name: data for name, data in classic_files.items() if name != japanese},
                         "zz.txt": original_asset})
    raw_zip.write_bytes(raw_zip.read_bytes().replace(b"zz.txt", japanese.encode("cp932")))
    cab_path = inputs / "bundle.cab"
    cab_fixture(cab_path, {f"Package\\{key}": data for key, data in classic_files.items()})
    lzh_path = inputs / "bundle.lzh"
    lzh_fixture(lzh_path, {f"Package\\{key}": data for key, data in classic_files.items()})
    lha_path = lzh_path.with_suffix(".lha")
    lzh_fixture(lha_path, classic_files, compressed=True)
    native = inputs / "native.wsn"
    zip_fixture(native, {
        "Library/Summary.xml": """<Summary dataVersion="4"><Property><Name>Native WSN</Name>
            <StartAreaId>1</StartAreaId></Property></Summary>""",
        "Library/Area/Area1.xml": """<Area><Property><Id>1</Id></Property>
            <Events><Event><Ignitions><Number>1</Number></Ignitions><Contents>
            <Talk type="Message"><Text>Native played</Text></Talk>
            </Contents></Event></Events></Area>""",
        f"Library/Material/{japanese}": original_asset,
    })
    matrix = [(classic, "directory", ["Classic"]), (classic / "Summary.wsm", "directory", ["Classic"]),
              (inputs, "directory", ["Classic", "NEXT", "WSN"]), (zip_path, "ZIP", ["Classic", "NEXT"]),
              (raw_zip, "ZIP", ["Classic"]), (cab_path, "CAB", ["Classic"]),
              (lzh_path, "LZH", ["Classic"]), (lha_path, "LZH", ["Classic"]), (native, "WSN", ["WSN"])]
    expected = {"Classic": "Classic imported", "NEXT": "NEXT imported", "WSN": "Native played"}
    installs = []
    for path, kind, formats in matrix:
        baseline = {i.name for i in library.iterdir()}
        original = path.read_bytes() if path.is_file() else None
        preview = result(inspect(path))
        assert set(i.name for i in library.iterdir()) == baseline
        assert preview["source_kind"] == kind
        assert sorted(i["format"] for i in preview["scenarios"]) == formats
        revision = preview["source_revision"]
        wrong = "0" * len(revision)
        refused = install(path, library, wrong)
        assert "changed" in refused["error"], refused
        assert set(i.name for i in library.iterdir()) == baseline
        imported = result(install(path, library, revision))
        assert imported["source_revision"] == revision
        for entry in imported["scenarios"]:
            check_loaded(entry, expected[entry["format"]])
            if entry["format"] == "Classic":
                assert (Path(entry["path"]).parent / japanese).read_bytes() == original_asset
            if entry["format"] == "WSN":
                assert Path(entry["path"]).read_bytes() == native.read_bytes()
        assert not any(x.name.endswith(".partial") for x in library.iterdir())
        if original is not None:
            assert path.read_bytes() == original
        installs.append(imported["installed_path"])
    assert len(installs) == len(set(installs))
    assert len(result(request("list", directory=str(library)))["scenarios"]) == sum(len(m[2]) for m in matrix)

    # Concurrent commits never replace each other or an existing empty folder.
    concurrent = root / "concurrent"
    concurrent.mkdir()
    reserved = concurrent / "Classic folder"
    reserved.mkdir()
    revision = result(inspect(classic))["source_revision"]
    with ThreadPoolExecutor(max_workers=2) as pool:
        committed = list(pool.map(lambda _: result(install(classic, concurrent, revision)), range(2)))
    assert not list(reserved.iterdir())
    assert len({i["installed_path"] for i in committed}) == 2
    assert sorted(i.name for i in concurrent.iterdir()) == ["Classic folder", "Classic folder (2)", "Classic folder (3)"]

    snapshot = set(library.iterdir())
    changed_revision = result(inspect(classic))["source_revision"]
    (classic / japanese).write_bytes(b"changed valid asset")
    changed = install(classic, library, changed_revision)
    assert "changed" in changed["error"] and set(library.iterdir()) == snapshot
    (classic / japanese).write_bytes(original_asset)

    bogus = inputs / "README.zip"
    zip_fixture(bogus, {"README.txt": b"No scenario"})
    conflict = inputs / "conflict.zip"
    zip_fixture(conflict, {**classic_files, "summary.wsm": classic_files["Summary.wsm"]})
    nested = inputs / "nested.zip"
    zip_fixture(nested, {"inner.zip": zip_path.read_bytes()})
    reserved_name = inputs / "reserved.zip"
    zip_fixture(reserved_name, {**classic_files, "NUL.txt": b"Invalid name"})
    bad_start = inputs / "incomplete.zip"
    zip_fixture(bad_start, {"Summary.wsm": classic_files["Summary.wsm"]})
    symlink = inputs / "symlink.zip"
    with zipfile.ZipFile(symlink, "w") as archive:
        for name, data in classic_files.items():
            archive.writestr(name, data)
        link = zipfile.ZipInfo("link.txt")
        link.create_system = 3
        link.external_attr = 0o120777 << 16
        archive.writestr(link, b"README.txt")
    encrypted = inputs / "encrypted.zip"
    zip_fixture(encrypted, classic_files)
    raw = bytearray(encrypted.read_bytes())
    for signature, flags_offset in ((bytes([80, 75, 3, 4]), 6), (bytes([80, 75, 1, 2]), 8)):
        for offset in range(len(raw) - flags_offset):
            if raw.startswith(signature, offset):
                raw[offset + flags_offset] |= 1
    encrypted.write_bytes(raw)
    unknown = inputs / "unsupported.7z"
    unknown.write_bytes(b"not expanded")
    for path in (bogus, conflict, nested, reserved_name, bad_start, symlink, encrypted, unknown):
        assert "error" in inspect(path), path
        assert "error" in install(path, library, "0" * 64), path
        assert set(library.iterdir()) == snapshot
    if os.name != "nt":
        link = classic / "not-followed"
        link.symlink_to(root)
        assert "symbolic" in inspect(classic)["error"]


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        run(Path(directory).resolve())
    print("Scenario preview, safe archive import, launch and rollback passed")
