"""Public v1 wire contract; synthetic fixtures, no external assets or saves."""
import hashlib
import json
import zipfile
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

from engine_test_client import ENGINE
from skill_roundtrip import create_classic_use_fixture, create_use_fixture, skill_wid, NAME


def envelope(reply):
    assert type(reply["version"]) is int and reply["version"] == 1, reply
    assert ("result" in reply) != ("error" in reply), reply
    if "error" in reply:
        assert isinstance(reply["error"], str)
        assert isinstance(reply["error_code"], str)
        assert isinstance(reply["error_args"], dict)
    else:
        assert isinstance(reply["result"], dict), reply
    return reply


def request(process, command, **args):
    process.stdin.write(json.dumps(dict(version=1, command=command, **args),
                                  ensure_ascii=False) + "\n")
    process.stdin.flush()
    line = process.stdout.readline()
    assert line, (command, process.poll())
    return envelope(json.loads(line))


def ok(process, command, **args):
    reply = request(process, command, **args)
    assert "result" in reply, (command, reply)
    return reply["result"]


def run(root):
    # A malformed line and unsupported versions each yield precisely one error;
    # the stream remains usable afterwards.
    valid = dict(version=1, command="list", directory=str(root))
    rows = ["{invalid", json.dumps({"command":"list"}), json.dumps(dict(valid, version=2)),
            json.dumps(dict(valid, version="1")), json.dumps(dict(valid, command="no_such_command")),
            json.dumps(valid, ensure_ascii=False)]
    proc = subprocess.run([ENGINE], input="\n".join(rows)+"\n", text=True, encoding="utf8",
                          capture_output=True, check=True, timeout=15)
    replies = [envelope(json.loads(line)) for line in proc.stdout.splitlines()]
    assert len(replies) == len(rows), replies
    assert [x["error_code"] for x in replies[1:5]] == ["engine.version"]*3+["engine.unknown_command"], replies
    assert "error" in replies[0] and replies[-1]["result"]["scenarios"] == []
    handshake = dict(version=1,command="hello",supported_versions=[1],
                     client_capabilities=["visual_playback","effect_booster_blend_capture","future-capability"])
    check = subprocess.run([ENGINE], input=json.dumps(handshake)+"\n", text=True,
                           encoding="utf8", capture_output=True, check=True, timeout=15)
    hello = envelope(json.loads(check.stdout))["result"]
    manifest = json.loads((Path(__file__).parents[1]/"docs"/"client-api-manifest.json").read_text(encoding="utf8"))
    assert hello["selected_version"] == 1 and hello["protocol_versions"] == [1]
    assert set(hello["scenario_formats"]) == {"Classic","NEXT","WSN"}
    assert set(hello["commands"]) == {r["command"] for r in manifest["commands"]}
    assert hello["selected_capabilities"] == ["visual_playback"], hello
    classic, nxt = create_classic_use_fixture(root), create_use_fixture(root)
    inn = root / "契約テスト.json"
    p = subprocess.Popen([ENGINE], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                         stderr=subprocess.PIPE, text=True, encoding="utf8")
    try:
        created = ok(p, "inn_create", inn_path=str(inn), name="契約テストの宿")
        assert created["name"] == "契約テストの宿" and created["members"] == [] and isinstance(created["revision"],str)
        added = ok(p, "inn_add_member", inn_path=str(inn), name="冒険者", revision=created["revision"])
        assert added["members"][0]["name"] == "冒険者"
        before = inn.read_bytes()
        denied = request(p, "inn_reorder", inn_path=str(inn), order=[0], revision=created["revision"])
        assert denied.get("error_code") == "inn.conflict", denied
        assert inn.read_bytes() == before
        assert ok(p, "inn_get", inn_path=str(inn))["revision"] == added["revision"]
        checked = ok(p, "inn_preflight", inn_path=str(inn), revision=added["revision"])
        assert checked["compatible"] and checked["checkpoint"] is None and inn.read_bytes() == before
        future = root / "future.json"
        future.write_text(json.dumps(dict(json.loads(before), version=999)), encoding="utf8")
        future_before = future.read_bytes()
        assert request(p, "inn_preflight", inn_path=str(future)).get("error_code") == "inn.unsupported"
        assert future.read_bytes() == future_before
        assert request(p, "inn_preflight", inn_path=str(root/"missing.json")).get("error_code") == "inn.missing"
        assert not (root/"missing.json").exists()
        assert request(p, "inn_preflight", inn_path=str(inn), revision=created["revision"]).get("error_code") == "inn.conflict"
        ok(p, "inn_save_snapshot", inn_path=str(inn), revision=added["revision"], slot=2, snapshot_revision=None)
        snap = root / ("." + inn.name + ".manual-save-02")
        slots_before = snap.read_bytes()
        assert ok(p,"inn_preflight",inn_path=str(inn), slot=2)["snapshot"]["slot"] == 2
        assert snap.read_bytes() == slots_before and inn.read_bytes() == before
        edit_id = "a"*32
        edited = ok(p,"inn_edit_begin",inn_path=str(inn),edit_id=edit_id,revision=added["revision"])
        files = {f:f.read_bytes() for f in root.glob(".*.edit-*") if f.is_file()}
        assert ok(p,"inn_preflight",inn_path=str(inn),edit_id=edit_id)["editing"]
        assert all(f.read_bytes()==b for f,b in files.items()) and inn.read_bytes()==before
        ok(p,"inn_edit_discard",inn_path=str(inn),edit_id=edit_id,revision=edited["revision"])

        catalog = ok(p, "list", directory=str(root), inn_path=str(inn))["scenarios"]
        assert {row["format"] for row in catalog} == {"Classic","NEXT"}
        for summary in (classic, nxt):
            terms = ok(p, "scenario_search_terms", path=str(summary))
            assert not terms["partial"] and "軽傷を負った" in terms["fields"]["dialogue"], terms
            image = ok(p, "scenario_image", path=str(summary))
            assert isinstance(image["image"], list)
            scene = ok(p, "start", inn_path=str(inn), path=str(summary))
            assert scene["phase"] == "message" and scene["choices"][0]["id"] == 0
            assert isinstance(scene["message"],str)
            mat = ok(p, "scenario_material", path="missing.bmp", kind="image")
            assert mat == {"image":[]}, mat
            scene = ok(p, "choose", id=scene["choices"][0]["id"])
            assert scene["phase"] == "area"
            suspended = ok(p, "suspend")
            assert suspended["phase"] == "suspended"
            saved = inn.read_bytes()
            checked = ok(p, "inn_preflight", inn_path=str(inn))
            assert checked["checkpoint"]["version"] in [1,2,3,4] and inn.read_bytes()==saved
            bad = root / "bad-checkpoint.json"
            bad_data = json.loads(saved)
            bad_data["next_checkpoint"]["version"]=999
            bad.write_text(json.dumps(bad_data),encoding="utf8")
            bad_before = bad.read_bytes()
            assert request(p, "inn_preflight", inn_path=str(bad)).get("error_code") == "adventure.save_version"
            assert bad.read_bytes()==bad_before
            assert ok(p, "resume", inn_path=str(inn))["phase"] == "area"
            done = ok(p, "click", id=1)
            assert done["finished"] is True, done
            assert ok(p, "inn_get", inn_path=str(inn))["members"][0]["name"] == "冒険者"
        nxt.with_name("Skill1.wid").write_bytes(skill_wid("検証", "治療"))
        terms = ok(p, "scenario_search_terms", path=str(nxt))
        assert terms["fields"]["skill"] == NAME and terms["fields"]["keycode"] == "治療", terms
        assert "error" in request(p, "scenario_search_terms", path=str(inn))
        archive = root / "検索.zip"
        with zipfile.ZipFile(archive, "w") as z:
            for member in ("A", "B"):
                z.writestr(member + "/Summary.xml", '<Summary dataVersion="4"><Property><Name>検索</Name>'
                           '<StartAreaId>1</StartAreaId></Property></Summary>')
                z.writestr(member + "/SkillCard/01.xml", f"<SkillCard><Property><Name>技能{member}</Name>"
                           "<KeyCodes>治療</KeyCodes></Property></SkillCard>")
                z.writestr(member + "/Area/01.xml", '<Area><Events><Event><Contents><Talk type="Message">'
                           '<Text>出発</Text><Contents><Get type="Coupon" coupon="仲間" name="はい"/>'
                           '</Contents></Talk></Contents></Event></Events></Area>')
            z.writestr("B/ItemCard/02.xml", "<broken>")
        ref = dict(path=str(archive), archive_revision=hashlib.sha256(archive.read_bytes()).hexdigest())
        for member in ("A", "B"):
            terms = ok(p, "scenario_search_terms", **ref, archive_member=member+"/Summary.xml")
            assert terms["partial"] == (member == "B"), terms
            assert set(terms["fields"].pop("dialogue").splitlines()) == {"出発", "はい"}, terms
            assert terms["fields"] == dict(skill="技能"+member, keycode="治療", coupon="仲間"), terms
        archive.write_bytes(b"changed")
        assert "error" in request(p, "scenario_search_terms", **ref, archive_member="A/Summary.xml")
        p.stdin.close()
        assert p.wait(timeout=5)==0 and p.stdout.read()==""
    finally:
        if p.poll() is None:
            p.kill()
            p.wait(timeout=5)


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        run(Path(directory))
    print("v1 contract: malformed/unsupported requests, UTF-8, inn conflict, Classic/NEXT, material, EOF passed")
