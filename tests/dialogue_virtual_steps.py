"""Virtual display steps across NEXT and Py; do not change event-step rules."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from xml.sax.saxutils import escape
from coupon_roundtrip import next_message, next_node, next_text, write_next_area, write_summary
from engine_test_client import engine_requests

TEXT = "$??SelectedPlayer$|$??Player1$|$??pLaYeR2$|$??Player6$|$??Player7$"
CHOICE = "number:$??SelectedPlayer$ / $??Player2$"


def run(summary, **kwargs):
    requests = [
        dict(command="start", path=str(summary), party_size=2,
             member_names=["A&R", "Second#F"], member_coupons=[[], ["mark"]], **kwargs),
        dict(command="choose", id=0),
    ]
    output = engine_requests(*requests)
    assert all("error" not in x for x in output), output
    views = [x["result"] for x in output]
    assert all(len(v["spans"]) == 1 and v["spans"][0]["color"] == "white"
               for v in views), views
    return views


def check_next(folder):
    synthetic = next_text("??Player1") + b"\x02\x09\x05"
    write_summary(folder, 70000, "Display virtual steps", next_steps=(synthetic,))
    second = next_node(25, CHOICE, [next_message(TEXT, name="\u25cb")],
                       next_text("mark") + b"\0\1\0")
    write_next_area(folder, next_message(TEXT, second, next_message("unused", name="other")))
    opened, selected = run(folder / "Summary.wsm")
    assert opened["spans"][0]["text"] == "0|5|Second#F||$??Player7$", opened
    assert opened["choices"][0]["label"] == "number:0 / Second#F", opened
    assert selected["spans"][0]["text"] == "2|5|Second#F||$??Player7$", selected


def check_wsn(folder):
    (folder / "Area").mkdir(parents=True)
    summary = folder / "Summary.xml"
    summary.write_text("""<Summary dataVersion="4" wsnVersion="2"><Property><Name>Virtual</Name>
    <Author>Tester</Author><StartAreaId>1</StartAreaId></Property>
    <Steps><Step default="0"><Name>??Player1</Name><Value>real label</Value></Step></Steps>
    </Summary>""", encoding="utf8")
    (folder / "Area/Area1.xml").write_text(f"""<Area><Property><Id>1</Id><Name>Opening</Name></Property>
    <Events><Event><Ignitions><Number>1</Number></Ignitions><Contents>
    <Talk type="Message"><Text>{escape(TEXT)}</Text><Contents>
    <Start name="{CHOICE}"><Contents><Branch type="Select" method="Valued"><Coupons>
    <Coupon value="1">mark</Coupon></Coupons><Contents><ContentsLine><Start name="\u25cb"/>
    <Talk type="Message"><Text>{escape(TEXT)}</Text></Talk>
    </ContentsLine></Contents></Branch></Contents></Start>
    <Talk type="Message" name="other"><Text>unused</Text></Talk>
    </Contents></Talk></Contents></Event></Events></Area>""", encoding="utf8")
    inn = folder.parent / "fixture-inn.json"
    inn.write_text(json.dumps(dict(
        format="reiwa-cardwirth-inn", version=7, party=dict(money=0, backpack=[], members=[
            dict(name="A&R", level=3, coupons={}),
            dict(name="Second#F", level=3, coupons={"mark": 1}),
        ]),
    )), encoding="utf-8")
    opened, selected = run(summary, inn_path=str(inn))
    assert opened["spans"][0]["text"] == "0|real label|Second#F||$??Player7$", opened
    assert opened["choices"][0]["label"] == "number:0 / Second#F", opened
    assert selected["spans"][0]["text"] == "2|real label|Second#F||$??Player7$", selected


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        root = Path(directory)
        check_next(root / "NEXT")
        check_wsn(root / "Py")
    print("dialogue virtual steps: ok")
