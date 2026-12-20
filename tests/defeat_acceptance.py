"""Acceptance is explicit, connection scoped, and revision protected."""
import json
from pathlib import Path
import subprocess
import tempfile
from zipfile import ZipFile

from engine_test_client import ENGINE, encode_request, engine_requests

ACCEPT = dict(command="accept_defeat")
CHOOSE = dict(command="choose", id=0)


def fixture(path):
    summary = """<Summary dataVersion="4"><Property><Name>全滅検証</Name><Author>テスト</Author>
<StartAreaId>1</StartAreaId></Property><Flags>
<Flag default="False" initialize="Complete"><Name>失敗時フラグ</Name></Flag>
</Flags></Summary>"""
    def card(name, content):
        return f"""<MenuCard><Property><Name>{name}</Name></Property>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents>
<ContentsLine>{content}<End type="BadEnd"/></ContentsLine></Contents></Event></Events></MenuCard>"""
    death = """<Set type="Flag" flag="失敗時フラグ" value="True"/>
<Effect targetm="Party" level="0" effecttype="Physic" resisttype="Unfail" successrate="5">
<Motions><Motion type="Damage" element="All" damagetype="Fixed" value="9999"/></Motions></Effect>"""
    area = f"""<Area><Property><Id>1</Id><Name>テストの部屋</Name></Property>
<MenuCards>{card("全滅する", death)}{card("演出だけの敗北", "<Start/>")}</MenuCards></Area>"""
    with ZipFile(path,"w") as archive:
        archive.writestr("Summary.xml", summary)
        archive.writestr("Area/01.xml", area)


def saved_inn(path):
    old = dict(format="reiwa-cardwirth-inn",version=7,name="全滅検証の宿",shared_money=327,
               gossips=["以前の噂"],completion_stamps=["以前の達成"],
               party=dict(money=111,backpack=[],members=[
                   dict(name="入口の冒険者",level=2,coupons={"普通の称号":2},
                        aptitudes=dict(physical=[8,7,6,5,4,3],mental=[-1,2,0,-3,1],
                                       innate=dict(flags=0,weaknesses=0,avoidance=1,resistance=-2,defense=3))),
                   dict(name="除外の冒険者",level=1,coupons={"＿消滅予約":0}),
               ]))
    path.write_text(json.dumps(old),encoding="utf-8")
    return path.read_bytes()


def result(r):
    assert "error" not in r, r
    return r["result"]


def check(folder):
    scenario, inn = folder/"全滅検証.wsn", folder/"inn.json"
    fixture(scenario)
    start = dict(command="start", path=str(scenario),inn_path=str(inn))
    get = dict(command="inn_get", inn_path=str(inn))
    click = dict(command="click",id=0)
    before = saved_inn(inn)
    _, scripted, refused = engine_requests(start,dict(click,id=1),ACCEPT)
    assert result(scripted)["finished"] and "can_accept_defeat" not in result(scripted), scripted
    assert "error" in refused and inn.read_bytes() == before
    _, wiped = engine_requests(start,click)
    assert result(wiped)["can_accept_defeat"] and inn.read_bytes() == before, wiped
    revision = result(engine_requests(get)[0])["revision"]
    slot_req = dict(get, command="inn_snapshot_status", slot=100)
    result(engine_requests(dict(get, command="inn_save_snapshot", slot=100, revision=revision, snapshot_revision=None))[0])
    recorded_slot = result(engine_requests(slot_req)[0])
    _, _, saved, repeated = engine_requests(start,click,ACCEPT,ACCEPT)
    assert result(engine_requests(slot_req)[0]) == recorded_slot
    assert result(saved)["inn_saved"] and "error" in repeated
    disk = json.loads(inn.read_bytes())
    assert disk["party"] == {"money":0,"backpack":[]},disk
    assert disk["wsn_scenario_variables"]["全滅検証"]["テスト"]["flags"]["失敗時フラグ"] is True, disk
    assert disk["shared_money"] == 327 and disk["completion_stamps"] == ["以前の達成"],disk
    assert [x["name"] for x in disk["album"]] == ["入口の冒険者"],disk
    assert disk["album"][0]["aptitudes"] == dict(
        physical=[8,7,6,5,4,3],mental=[-1,2,0,-3,1],enhance=[1,-2,3])

    before = saved_inn(inn)
    with subprocess.Popen([ENGINE], stdin=subprocess.PIPE,stdout=subprocess.PIPE,
                          encoding="utf-8") as process:
        def send(req):
            process.stdin.write(encode_request(req))
            process.stdin.flush()
            return json.loads(process.stdout.readline())
        result(send(start))
        assert result(send(click))["can_accept_defeat"]
        revision = result(engine_requests(get)[0])["revision"]
        result(engine_requests(dict(get,command="inn_set_party_money",revision=revision,money=121))[0])
        changed = inn.read_bytes()
        assert changed != before and "changed by another session" in send(ACCEPT)["error"]
        assert inn.read_bytes() == changed
        process.stdin.close()

    before = saved_inn(inn)
    _, suspended = engine_requests(start,dict(command="suspend"))
    assert result(suspended)["adventure_saved"]
    _, wiped, accepted = engine_requests(dict(get,command="resume"),click,ACCEPT)
    assert result(wiped)["can_accept_defeat"] and result(accepted)["inn_saved"]
    assert not result(engine_requests(get)[0])["has_checkpoint"]

    before = saved_inn(inn)
    revision = result(engine_requests(get)[0])["revision"]
    meta = result(engine_requests(dict(get,command="inn_edit_begin",revision=revision, edit_id="ab" * 16))[0])
    edit = dict(edit_id="ab" * 16)
    _, wiped, accepted = engine_requests(dict(start,**edit),click,ACCEPT)
    assert result(wiped)["can_accept_defeat"] and result(accepted)["inn_saved"]
    assert inn.read_bytes() == before
    status = result(engine_requests(dict(get,command="inn_edit_status",**edit))[0])
    assert status["members"] == [] and status["dirty"]
    album = result(engine_requests(dict(get,command="inn_album",**edit))[0])
    assert len(album["entries"]) == 1 and result(engine_requests(dict(get,command="inn_album"))[0])["entries"] == []


def check_classic_and_next(folder):
    from dialogue import node, classic_effect, number, message
    from coupon_roundtrip import write_classic_area, write_summary
    from next_opening import write_attachment_and_vanish_fixture

    inn = folder / "inn.json"
    classic = folder / "classic"
    write_summary(classic, 40000, "wipe")
    max_damage = b"\0" + bytes(6) + b"\1\2" + number(0)
    write_classic_area(classic, message("", "wipe", [
        classic_effect(6, [max_damage], node(45, "", []), check=0, success=5),
    ]))
    next_summary = write_attachment_and_vanish_fixture(folder / "next", party_vanish=True)
    for scenario, steps in (
        (classic / "Summary.wsm", [CHOOSE]),
        (next_summary, [CHOOSE, dict(command="click", id=6)]),
    ):
        saved_inn(inn)
        data = json.loads(inn.read_bytes())
        data["party"]["members"].pop()
        inn.write_text(json.dumps(data), encoding="utf-8")
        start = dict(command="start", path=str(scenario), inn_path=str(inn))
        *_, wipe, accepted = engine_requests(start, *steps, ACCEPT)
        assert result(wipe).get("can_accept_defeat"), wipe
        assert result(accepted)["inn_saved"], accepted
        assert len(json.loads(inn.read_bytes())["album"]) == 1



if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as d:
        check(Path(d))
        check_classic_and_next(Path(d))
    print("defeat acceptance OK")

