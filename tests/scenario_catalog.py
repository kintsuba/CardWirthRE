"""Exercise the notice board protocol with minimal Classic and NEXT summaries."""

import json
from pathlib import Path
from coupon_roundtrip import write_next_area, write_classic_area, next_message
from dialogue import message, node, field, number
import struct
import tempfile

from engine_test_client import engine_requests


def summary(folder, title, area_version, tail, image=b"", required="", required_count=0):
    folder.mkdir(parents=True)
    fields = [image, *(text.encode("cp932") + b"\0" for text in
                       (title, "依頼です。\\n来たれ冒険者。", "作者①", required))]
    data = b"".join(struct.pack("<i", len(value)) + value for value in fields)
    path = folder / "Summary.wsm"
    path.write_bytes(data + struct.pack("<ii", required_count, area_version) + tail)
    return path


def check(root):
    classic = summary(root / "Ask" / "classic", "洞窟", 40001,
                      struct.pack("<iiiii", 0, 0, 0, 1, 3), b"BM\xff")
    next_scenario = summary(root / "Next", "旅", 70002, bytes(22) + b"\x05\x09")
    older = summary(root / "Older", "古い依頼", 1, b"")
    corrupt = root / "Summary.wsm"
    corrupt.write_bytes(struct.pack("<i", 2**31 - 1))

    listing, image, empty, error = engine_requests(
        dict(command="list", directory=str(root)),
        dict(command="scenario_image", path=str(classic)),
        dict(command="scenario_image", path=str(next_scenario)),
        dict(command="scenario_image", path=str(corrupt)),
    )
    works = {Path(work["path"]): work for work in listing["result"]["scenarios"]}
    assert works[classic] == dict(path=str(classic), title="洞窟", start_area=1,
                                 format="Classic", description="依頼です。\n来たれ冒険者。",
                                 author="作者①", level_min=1, level_max=3, has_image=True)
    assert works[next_scenario]["format"] == "NEXT"
    assert (works[next_scenario]["level_min"], works[next_scenario]["level_max"]) == (5, 9)
    assert works[older]["level_min"] is None and works[older]["level_max"] is None
    assert "error" in works[corrupt]
    assert image["result"]["image"] == list(b"BM\xff")
    assert empty["result"]["image"] == []
    assert "error" in error


def check_requirements(root):
    a, b = "＿必要一", "＿必要二"
    required = a + "\r\r\n" + b
    classic = summary(root / "classic", "条件Classic", 40001, bytes(20), required=required, required_count=2)
    write_classic_area(classic.parent, message("", "開始"))
    nxt = summary(root / "next", "条件NEXT", 70001, bytes(24), required=required, required_count=2)
    write_next_area(nxt.parent, next_message("開始"))
    duplicate = summary(root / "duplicate", "重複した条件行", 40001, bytes(20), required=a + "\r\n" + a, required_count=2)
    write_classic_area(duplicate.parent, message("", "開始"))
    wsn = root / "wsn" / "Summary.xml"
    (wsn.parent / "Area").mkdir(parents=True)
    wsn.write_text(f'<Summary dataVersion="4"><Property><Name>条件WSN</Name><RequiredCoupons number="2">{a}\\n{b}</RequiredCoupons><StartAreaId>1</StartAreaId></Property></Summary>', encoding="utf8")
    (wsn.parent / "Area" / "Area1.xml").write_text(f"""<Area><Property><Id>1</Id><Name>入り口</Name></Property>
        <Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>
        <Talk type="Message"><Text>開始</Text></Talk>
        <Lose type="Coupon" coupon="{a}" targets="Party"/>
        <Talk type="Message"><Text>条件を失った</Text></Talk>
        <End complete="True"/>
        </ContentsLine></Contents></Event></Events></Area>""", encoding="utf8")
    def inn(name, coupons):
        path = root / (name + ".json")
        path.write_text(json.dumps(dict(format="reiwa-cardwirth-inn",version=7,name=name,
            party=dict(money=0,backpack=[],members=[dict(name=f"Member{i}",level=1,coupons=c) for i,c in enumerate(coupons)]),
            gossips=[], completion_stamps=[], adventurers=[], last_adventurer_id=len(coupons))),encoding="utf8")
        return path
    none, same, both = inn("none",[{}, {}]), inn("same",[{a:5}, {a:0}]), inn("both",[{a:0},{b:-1}])
    for path in (none, same, both):
        result, = engine_requests(dict(command="list",inn_path=str(path),additional_paths=list(map(str,[classic,nxt,wsn,duplicate]))))
        rows={Path(x["path"]): x for x in result["result"]["scenarios"]}
        assert set(rows)=={classic,nxt,wsn,duplicate},rows
        for work in (classic,nxt,wsn):
            assert rows[work]["requires_coupons"] and rows[work]["requirements_met"]==(path==both), rows[work]
            reply,=engine_requests(dict(command="start", path=str(work),inn_path=str(path)))
            if path==both: assert reply.get("result",{}).get("message")=="開始",reply
            else: assert reply.get("error_code")=="scenario.requirements_unmet",reply
        assert rows[duplicate]["requirements_met"]==(path!=none),rows[duplicate]
    # Verify that supplying fictional coupons cannot bypass a saved party's requirement.
    reply,=engine_requests(dict(command="start",path=str(nxt),inn_path=str(none),member_coupons=[[a],[b]]))
    assert reply.get("error_code")=="scenario.requirements_unmet",reply
    # A new isolated NEXT fixture, without a saved party, may explicitly provide test coupons.
    reply,=engine_requests(dict(command="start",path=str(nxt),party_size=2,member_coupons=[[a],[b]]))
    assert reply.get("result",{}).get("message")=="開始",reply
    # Listing uses the exact deferred-edit save path, not the committed inn.
    initial, = engine_requests(dict(command="inn_get", inn_path=str(both)))
    edit_id = "a" * 32
    begin, listing, discard = engine_requests(
        dict(command="inn_edit_begin", inn_path=str(both), revision=initial["result"]["revision"], edit_id=edit_id),
        dict(command="list", inn_path=str(both), edit_id=edit_id, additional_paths=[str(nxt)]),
        dict(command="inn_edit_discard", inn_path=str(both), edit_id=edit_id, revision=initial["result"]["revision"]),
    )
    assert "result" in begin and "result" in discard,(begin, discard)
    assert listing["result"]["scenarios"][0]["requirements_met"], listing
    # Start initially eligible WSN, lose the required title, and resume the adventure.
    replies=engine_requests(dict(command="start",path=str(wsn),inn_path=str(both)),dict(command="choose",id=0),dict(command="suspend"))
    assert replies[1].get("result",{}).get("message")=="条件を失った",replies
    assert replies[2].get("result",{}).get("phase")=="suspended",replies
    resumed,=engine_requests(dict(command="resume",inn_path=str(both)))
    assert resumed.get("result",{}).get("message")=="条件を失った",resumed
    assert all(a not in member["coupons"] for member in resumed["result"]["members"]), resumed


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        check(Path(directory))
        check_requirements(Path(directory) / "requirements")
