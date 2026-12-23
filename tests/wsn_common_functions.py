"""Regression for real WSN event branch/assignment evaluation."""
from pathlib import Path
from tempfile import TemporaryDirectory
from xml.sax.saxutils import escape
from zipfile import ZipFile

from engine_test_client import engine_requests


def branch(expression):
    return (f'<Branch type="Variant"><Expression>{escape(expression)}</Expression><Contents>'
            '<Talk type="Message" name="○"><Text>yes</Text></Talk>'
            '<Talk type="Message" name="×"><Text>no</Text></Talk>'
            '</Contents></Branch>')


def fixture(path, event, definitions="", card=None):
    summary = ('<Summary dataVersion="4"><Property><Name>Common functions</Name>'
               '<Author>Tester</Author><StartAreaId>1</StartAreaId></Property>'
               f'{definitions}</Summary>')
    events = (f'<Events><Event><Ignitions><Number>1</Number></Ignitions>'
              f'<Contents>{event}</Contents></Event></Events>')
    with ZipFile(path, "w") as archive:
        archive.writestr("Summary.xml", summary)
        archive.writestr("Area/01.xml", '<Area><Property><Id>1</Id><Name>Start</Name></Property>'
                         + events + '</Area>')
        if card:
            archive.writestr("ItemCard/01.xml", card)


def result(*commands):
    replies = engine_requests(*commands)
    assert all("result" in reply for reply in replies), replies
    return [reply["result"] for reply in replies]


def verify(root):
    # Test functions through the event interpreter, including nested calls and
    # invalid assignments retaining the old value.
    valid = [
        'LEN("日本😀") = 3',
        'FIND("本", "日本本", 3) = 3',
        'LEFT("日本😀", 2) = "日本"',
        'RIGHT("日本😀", 2) = "本😀"',
        'MID("日本😀", 2, 1) = "本"',
        'VALUE(" -0.25 ") = -0.25',
        'DICE(3, 1) = 3',
        'LEN(RIGHT("冒険者", VALUE("2"))) = 2',
    ]
    for index, expression in enumerate(valid):
        path = root / f"common-{index}.wsn"
        fixture(path, branch(expression))
        first, = result(dict(command="start", path=str(path), party_size=1))
        assert first.get("message") == "yes", (expression, first)
    path = root / "assignment.wsn"
    definitions = ('<Variants><Variant defaulttype="String" defaultvalue="original">'
                   '<Name>text</Name></Variant></Variants>')
    fixture(path, '<ContentsLine><Set type="Variant" variant="text"><Expression>'
            'MID("日本😀", 2)</Expression></Set><Set type="Variant" variant="text">'
            '<Expression>VALUE("invalid")</Expression></Set>'
            + branch('VAR("text") = "本😀"') + '</ContentsLine>', definitions)
    first, = result(dict(command="start", path=str(path), party_size=1))
    assert first.get("message") == "yes", first


if __name__ == "__main__":
    with TemporaryDirectory() as tmp:
        verify(Path(tmp))
    print("WSN common text, numeric and dice functions passed.")
