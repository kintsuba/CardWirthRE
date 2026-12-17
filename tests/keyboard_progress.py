"""Keyboard confirmation does not guess whether an OK choice is authored."""
from pathlib import Path
from tempfile import TemporaryDirectory

from coupon_roundtrip import next_message, write_classic_area, write_next_area, write_summary
from dialogue import message
from engine_test_client import engine_requests


def write_wsn(folder):
    (folder / "Area").mkdir(parents=True)
    summary = folder / "Summary.xml"
    summary.write_text("""<Summary dataVersion="4"><Property><Name>Keyboard</Name>
        <Author>Verifier</Author><StartAreaId>1</StartAreaId></Property></Summary>""",
        encoding="utf8")
    (folder / "Area" / "Area1.xml").write_text("""<Area><Property><Id>1</Id></Property>
        <Events><Event><Ignitions><Number>1</Number></Ignitions><Contents>
        <Talk type="Message"><Text>Offer</Text><Contents>
        <Talk type="Message" name="OK"><Text>Accepted</Text></Talk>
        </Contents></Talk></Contents></Event></Events></Area>""", encoding="utf8")
    return summary


def check(summary):
    first, second = engine_requests(
        dict(command="start", path=str(summary), party_size=1, member_levels=[1]), dict(command="choose", id=0),
    )
    assert "result" in first and "result" in second, (first, second)
    assert first["result"]["phase"] == second["result"]["phase"] == "message"
    assert first["result"]["message"] == "Offer"
    assert second["result"]["message"] == "Accepted"
    assert first["result"]["choices"] == second["result"]["choices"] == [dict(id=0, label="OK")]
    assert "auto_advance_choice" not in first["result"]
    assert second["result"]["auto_advance_choice"] == 0


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        root = Path(directory)
        classic = root / "Classic"
        write_summary(classic, 40000, "Classic explicit option")
        write_classic_area(classic, message("", "Offer", [message("OK", "Accepted")]))
        check(classic / "Summary.wsm")
        next_folder = root / "NEXT"
        write_summary(next_folder, 70000, "NEXT explicit option")
        write_next_area(next_folder, next_message("Offer", next_message("Accepted", name="OK")))
        check(next_folder / "Summary.wsm")
        check(write_wsn(root / "WSN"))
    print("Keyboard advance provenance verified for Classic, NEXT and WSN")
