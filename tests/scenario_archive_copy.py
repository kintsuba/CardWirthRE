"""Copy inspected archives without expansion; retain exact bytes and reject stale input."""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from tempfile import TemporaryDirectory
import hashlib
import zipfile

from scenario_import import request, result, inspect, install, zip_fixture, cab_fixture, lzh_fixture
from coupon_roundtrip import write_classic_area, write_summary
from dialogue import message
from scenario_import_7z import fixture as sevenz_fixture


def copy(path, destination, preview):
    return request("import_scenario_archive", path=str(path), destination_directory=str(destination),
        source_revision=preview["source_revision"], archive_source_revision=preview["archive_source_revision"])


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def run(root):
    directory = root / "input"
    directory.mkdir()
    library = root / "library"
    library.mkdir()
    classic = directory / "classic"
    write_summary(classic, 40000, "Classic import")
    write_classic_area(classic, message("", "Classic imported"))
    contents = {file.name: file.read_bytes() for file in classic.iterdir()}
    zip_path = directory / "collection.zip"
    zip_fixture(zip_path, {**{f"A/{name}": data for name, data in contents.items()},
                          **{f"B/{name}": data for name, data in contents.items()}})
    native = directory / "work.wsn"
    zip_fixture(native, {"Summary.xml": '<Summary dataVersion="4"><Property><Name>Native</Name><StartAreaId>1</StartAreaId></Property></Summary>',
        "Area/01.xml": '<Area><Property><Id>1</Id><Name>街道</Name></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><Talk type="Message"><Text>OK</Text></Talk></Contents></Event></Events></Area>'})
    cab = directory / "collection.cab"
    lzh = directory / "collection.lzh"
    lha = directory / "collection.lha"
    cab_fixture(cab, contents)
    lzh_fixture(lzh, contents)
    lzh_fixture(lha, contents, compressed=True)
    sevenz = directory / "collection.7z"
    sevenz_fixture(sevenz, list(contents.items()))
    for path in [zip_path, native, cab, lzh, lha, sevenz]:
        before = {file.name for file in library.iterdir()}
        original = sha(path)
        preview = result(inspect(path))
        assert preview["archive_source_revision"] == original
        assert {file.name for file in library.iterdir()} == before
        copied = result(copy(path, library, preview))
        target = Path(copied["installed_path"])
        assert target.name == path.name and target.is_file() and sha(target) == original == sha(path)
        assert {file.name for file in library.iterdir()} == before | {target.name}
        assert all(Path(item["path"]) == target for item in copied["scenarios"])
        if path == zip_path:
            assert {x["archive_member"] for x in copied["scenarios"]} == {"A/Summary.wsm", "B/Summary.wsm"}
            assert {x["archive_revision"] for x in copied["scenarios"]} == {original}
        if path == native:
            assert "archive_member" not in copied["scenarios"][0]
    preview = result(inspect(zip_path))
    with ThreadPoolExecutor(max_workers=2) as pool:
        copies = list(pool.map(lambda _: result(copy(zip_path, library, preview)), range(2)))
    assert len({item["installed_path"] for item in copies}) == 2
    assert all(sha(Path(item["installed_path"])) == sha(zip_path) for item in copies)
    baseline = set(library.iterdir())
    # Same expanded tree, different raw bytes (container comment only).
    with zipfile.ZipFile(zip_path, "a") as z:
        z.comment = b"changed archive metadata"
    fresh = result(inspect(zip_path))
    assert preview["source_revision"] == fresh["source_revision"]
    assert preview["archive_source_revision"] != fresh["archive_source_revision"]
    assert "error" in copy(zip_path, library, preview)
    assert "error" in copy(zip_path, library, dict(fresh, source_revision="0" * 64))
    assert "error" in copy(classic, library, fresh)
    assert set(library.iterdir()) == baseline
    unsafe = directory / "unsafe.zip"
    zip_fixture(unsafe, {**contents, "../outside.txt": b"no"})
    assert "error" in inspect(unsafe)
    assert "error" in copy(unsafe, library, dict(fresh, archive_source_revision=sha(unsafe)))
    assert set(library.iterdir()) == baseline
    expanded = result(install(zip_path, library, fresh["source_revision"]))
    assert Path(expanded["installed_path"]).is_dir()
    assert all(Path(item["path"]).is_file() for item in expanded["scenarios"])
    assert not any(path.name.endswith(".partial") for path in library.iterdir())


if __name__ == "__main__":
    with TemporaryDirectory() as temp:
        run(Path(temp).resolve())
    print("Archive copy: byte equality, multi-member identity, collision, stale bytes, malformed input and old import passed")
