"""Selected-card portrait tokens in Py area and card-use events."""
import json
from pathlib import Path
import tempfile
from zipfile import ZipFile

from engine_test_client import engine_requests
from wsn_scenario import ART, SUMMARY, check_random_portrait


def talk(text, path="", name=""):
    return f'<Talk type="Message" path="{path}" name="{name}"><Text>{text}</Text></Talk>'


def event(contents, number="1"):
    return f'<Event><Ignitions><Number>{number}</Number></Ignitions><Contents><ContentsLine>{contents}</ContentsLine></Contents></Event>'


def card(id, name, image, events=""):
    return (f'<ItemCard><Property><Id>{id}</Id><Name>{name}</Name><ImagePath>{image}</ImagePath>'
            f'<Target>None</Target><UseLimit max="10">10</UseLimit><KeyCodes>{name}</KeyCodes></Property>'
            f'<Motions><Motion type="NoEffect"/></Motions>{events}</ItemCard>')


def select(key, scope, yes):
    return (f'<Branch type="KeyCode" targetkc="{scope}" keyCode="{key}" selectcard="True">'
            f'<Contents>{yes}{talk("選択失敗", name="×")}</Contents></Branch>')


def check(root):
    first_art = ART
    second_art = ART[:-4] + bytes([10, 20, 30, 0])
    content = (talk("表示してはいけない", "Material/??Card")
       + '<Get type="Item" id="1" targets="Backpack"/>'
       + '<Get type="Item" id="2" targets="Selected"/>'
       + talk("選択確認", "Material/??Selected"))
    def menu(name, contents):
        return f'<MenuCard><Property><Name>{name}</Name></Property><Events>{event(contents)}</Events></MenuCard>'
    area = ('<Area><Property><Id>7</Id><Name>検証</Name></Property>'
            '<Events>' + event(content) + '</Events><MenuCards>'
            + menu('荷物札', select("荷物札", "Backpack", talk("#c", "Material/??Card", "○")))
            + menu('装備札', select("装備札", "Selected", talk("#c", "??Card", "○")))
            + '</MenuCards></Area>')
    path = root / "selected-card.wsn"
    with ZipFile(path, "w") as archive:
        archive.writestr("Summary.xml", SUMMARY)
        archive.writestr("Area/01.xml", area)
        archive.writestr("Material/one.bmp", first_art)
        archive.writestr("Material/two.bmp", second_art)
        archive.writestr("ItemCard/01.xml", card(1, "荷物札", "Material/one.bmp"))
        archive.writestr("ItemCard/02.xml", card(2, "装備札", "Material/two.bmp", '<Events>' + event(
            talk("使用中 #c", "Material/??Card"), number="") + '</Events>'))
    save = root / "inn.json"
    save.write_text(json.dumps(dict(format="reiwa-cardwirth-inn", version=7,
        party=dict(money=0, members=[dict(name="冒険者", level=8, coupons={})], backpack=[]))),
        encoding="utf-8")
    choose = dict(command="choose", id=0)
    results = engine_requests(dict(command="start", path=str(path), inn_path=str(save)),
        choose, dict(command="click", id=0), choose, dict(command="click", id=1), choose,
        dict(command="use_item", member_slot=0, item_index=0))
    assert all("result" in reply for reply in results), results
    selected, _, first, _, second, area, used = (reply["result"] for reply in results)
    for reply, art, name in ((first, first_art, "荷物札"), (second, second_art, "装備札"),
                              (used, second_art, "使用中 装備札")):
        assert reply["phase"] == "message", reply
        assert reply["portrait"] == "" and bytes(reply["portrait_image"]) == art, reply
        assert "".join(span["text"] for span in reply["spans"]) == name, reply
        assert "speaker_slot" not in reply, reply
    assert selected["speaker_slot"] == 0, selected
    assert area["phase"] == "area", area


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        check_random_portrait(root)
        check(root)
    print("WSN selected-card and character portrait tests passed")
