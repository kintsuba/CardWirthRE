"""Compare background changes and area entry in Classic, NEXT and WSN."""

import argparse
from pathlib import Path
import struct
import tempfile
from zipfile import ZIP_DEFLATED, ZipFile

from coupon_roundtrip import CHOOSE, compact, field, message, next_message, next_node, next_text, node, number
from engine_test_client import engine_requests


TITLE = "背景継承の比較"
FLAG = "画像を表示"
BASE = ("Base", 0, 632, False, "")
PART = ("Part", 24, 96, False, "")
MASK = ("Mask", 0, 632, True, "")
COLOR = ("Color", 0, 632, False, "")
RESET = ("Reset", 0, 632, False, FLAG)
REVEAL = ("Show", 0, 0, False, "")
NAMED = ("Named", 0, 632, False, "")
EMPTY = ("Empty", 0, 632, False, "")
CASES = (PART, COLOR, PART, MASK, RESET, REVEAL, NAMED, EMPTY)
LABELS = ("部分画像", "全面カラー", "部分画像を追加", "全面マスク画像", "フラグ付き全面画像",
          "フラグをオン", "名前付き全面画像", "空のセル一覧")
PALETTE = {"Base": (30, 65, 185), "Part": (250, 120, 30), "Mask": (240, 230, 25),
           "Reset": (155, 40, 150), "Named": (25, 180, 100)}


def bitmap(rgb, *, mask=False):
    size = 8
    pixels = bytearray()
    for y in range(size):
        for x in range(size):
            color = (255, 0, 255) if mask and not (2 <= x < 6 and 2 <= y < 6) else rgb
            pixels.extend(reversed(color))
    return (struct.pack("<2sIHHI", b"BM", 54 + len(pixels), 0, 0, 54)
            + struct.pack("<IiiHHIIiiII", 40, size, size, 1, 24, 0, len(pixels), 0, 0, 0, 0)
            + pixels)


def binary_cells(cells, *, is_next):
    count, text = (compact, next_text) if is_next else (number, field)
    data = count(len(cells))
    for name, x, width, mask, flag in cells:
        height = 120 if x else 420
        version = 70000 if is_next else 60000 if name in ("Color", "Named") else 40000
        data += number(x) + number(0) + number(version + width) + number(height)
        if name == "Color":
            data += bytes((3,)) + bytes(3 if is_next else 2) + bytes((50, 200, 15, 125))
        elif is_next or name == "Named":
            data += bytes((0, mask, 0, 0)) + text(name + ".bmp")
        else:
            data += text(name + ".bmp") + bytes([mask])
        data += text(FLAG if is_next and name == "Mask" else flag) + bytes(1)
        if is_next:
            data += next_text("named" if name == "Named" else "")
        elif name == "Named":
            data += compact(5) + b"named"
    return data


def write_binary(root, kind):
    folder = root / (kind + " " + TITLE)
    folder.mkdir(parents=True, exist_ok=True)
    is_next = kind == "NEXT"
    content = next_node if is_next else node
    text = next_text if is_next else field

    def say(label, children):
        return next_message(label, *children) if is_next else message("", label, children)

    def event(opcode, children=(), payload=b""):
        return content(opcode, "", children, payload)

    def move(id):
        return event(5, payload=compact(id) if is_next else number(id))

    def save_area(id, entry, cells):
        if is_next:
            area = (b"\xff\x07" + next_text(str(id)) + compact(id) + b"\1"
                    + number(0x07000001) + content(0, "Start", [entry])
                    + b"\1\1\0\0\0\0")
        else:
            area = (bytes(5) + field(str(id)) + number(40000 + id) + number(1) * 2
                    + content(0, "Start", [entry]) + number(1) * 2 + bytes(9))
        (folder / f"Area{id}.wid").write_bytes(area + binary_cells(cells, is_next=is_next))

    version = 70000 if is_next else 40000
    summary = (number(0) + field(folder.name) + field("OKで次の背景へ進みます。") + field("検証係")
               + field("") + number(0) + number(version + 1))
    if is_next:
        summary += bytes(21) + b"\1" + next_text(FLAG) + b"\0" + next_text("オン") + next_text("オフ") + bytes(2)
        show = lambda children: event(16, children, next_text(FLAG) + b"\1")
    else:
        summary += number(0) + number(1) + field(FLAG) + b"\0" + field("オン") + field("オフ") + bytes(12)
        show = lambda children: event(16, children, field(FLAG) + b"\1")
    path = folder / "Summary.wsm"
    path.write_bytes(summary)

    def set_flag(value, children):
        return event(16, children, text(FLAG) + bytes([value]))

    continuation = [move(2)]
    for label, case in reversed(list(zip(LABELS, CASES))):
        checkpoint = say("直前の背景を表示" if is_next and case == EMPTY else label, continuation)
        if case == REVEAL:
            step = set_flag(True, [event(64, [checkpoint])])
        elif is_next and case == EMPTY:
            step = checkpoint
        else:
            step = event(8, [checkpoint], binary_cells(() if case == EMPTY else (case,), is_next=is_next))
        continuation = [step]
    save_area(1, say("背景変更を開始", continuation), (BASE,))
    save_area(2, say("エリア移動を開始", [move(3)]), (BASE,))
    for id, (label, case) in enumerate(zip(LABELS[:5], CASES[:5]), 3):
        next_area = move(id + 1)
        if id == 6:
            next_area = set_flag(False, [event(64, [next_area])])
        save_area(id, say("移動 " + label, [next_area]), (case,))
    save_area(8, say("移動後の追加画像" if is_next else "移動 空のセル一覧", []),
              (PART,) if is_next else ())
    for name, rgb in PALETTE.items():
        (folder / (name + ".bmp")).write_bytes(bitmap(rgb, mask=name == "Mask"))
    return path


def xml_cell(case):
    name, x, width, mask, flag = case
    bounds = f'<Location left="{x}" top="0"/><Size width="{width}" height="{120 if x else 420}"/>'
    if case == COLOR:
        return f'<ColorCell><Color r="15" g="200" b="50" a="125"/>{bounds}</ColorCell>'
    cellname = ' cellname="named"' if case == NAMED else ""
    checked = f"<Flag>{flag}</Flag>" if flag else ""
    return f'<BgImage mask="{mask}"{cellname}><ImagePath>{name}.bmp</ImagePath>{bounds}{checked}</BgImage>'


def write_wsn(root):
    path = root / ("WSN " + TITLE + ".wsn")
    path.parent.mkdir(parents=True, exist_ok=True)

    def move(id):
        return f'<Change type="Area" id="{id}"/>'

    def talk(label):
        return f'<Talk type="Message"><Text>{label}</Text></Talk>'

    def area(id, cells, contents):
        return f"""<Area><Property><Id>{id}</Id><Name>{id}</Name></Property><BgImages>{cells}</BgImages>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>{contents}</ContentsLine>
</Contents></Event></Events></Area>"""

    entries = [talk("背景変更を開始")]
    for label, case in zip(LABELS, CASES):
        if case == REVEAL:
            entries.append(f'<Set type="Flag" flag="{FLAG}" value="True"/><Redisplay/>')
        else:
            cells = "" if case == EMPTY else xml_cell(case)
            entries.append(f'<Change type="BgImage"><BgImages>{cells}</BgImages></Change>')
        entries.append(talk(label))
    entries.append(move(2))
    summary = f"""<Summary dataVersion="2"><Property><Name>WSN {TITLE}</Name><Author>検証係</Author>
<Description>OKで次の背景へ進みます。</Description><StartAreaId>1</StartAreaId></Property>
<Flags><Flag default="False"><Name>{FLAG}</Name><True>オン</True><False>オフ</False></Flag></Flags></Summary>"""
    with ZipFile(path, "w", ZIP_DEFLATED) as archive:
        archive.writestr("Summary.xml", summary)
        archive.writestr("Area/01.xml", area(1, xml_cell(BASE), "".join(entries)))
        archive.writestr("Area/02.xml", area(2, xml_cell(BASE), talk("エリア移動を開始") + move(3)))
        for id, (label, case) in enumerate(zip(LABELS[:5], CASES[:5]), 3):
            # Hide the flag again before entering the flagged full-image area.
            hide = f'<Set type="Flag" flag="{FLAG}" value="False"/><Redisplay/>' if id == 6 else ""
            archive.writestr(f"Area/{id:02}.xml", area(id, xml_cell(case), talk("移動 " + label) + hide + move(id + 1)))
        archive.writestr("Area/08.xml", area(8, "", talk("移動 空のセル一覧")))
        for name, rgb in PALETTE.items():
            archive.writestr(name + ".bmp", bitmap(rgb, mask=name == "Mask"))
    return path


def check(path, kind):
    responses = engine_requests(
        dict(command="start", path=str(path), party_size=1, member_levels=[2]), *([CHOOSE] * 15),
    )
    base = ["Base"]
    overlays = ["Base", "Part", "Color", "Part", "Mask"]
    reset = ["Reset"]
    masked = ["Mask"] if kind == "NEXT" else overlays
    expected = [base, base + ["Part"], base + ["Part", "Color"], overlays[:-1], masked,
                reset, reset, reset + ["Named"], reset + ["Named"],
                base, base + ["Part"], base + ["Part", "Color"], overlays[:-1], masked, reset,
                reset + ["Part"] if kind == "NEXT" else reset]
    for reply, layers in zip(responses, expected, strict=True):
        assert reply.get("ok", "result" in reply), reply
        result = reply["result"]
        actual = [Path(cell["image_path"]).stem if "image_path" in cell else cell["kind"].title()
                  for cell in result.get("background_layers", [])]
        assert actual == layers, (kind, result.get("message"), actual, layers, reply.get("error"))
        for name, cell in zip(actual, result.get("background_layers", []), strict=True):
            assert cell["mask"] == (name == "Mask" and kind != "NEXT"), (kind, cell)


def check_next_text(root):
    folder = root / "背景の桁表示"
    folder.mkdir()
    path = folder / "Summary.wsm"
    digit = next_text(r"通貨\一桁")
    label = next_text("表示")
    path.write_bytes(
        number(0) + field(folder.name) + field("背景の変数") + field("検証係")
        + field("") + number(0) + number(70001) + bytes(20)
        + compact(2) + digit + bytes([2, 10, 3])
        + label + bytes([0x81, 1, 3]) + next_text("") + next_text(r"$通貨\一桁$円") + next_text("完") + b"\1"
        + b"\1" + next_text(FLAG) + b"\0" + next_text("有") + next_text("無") + bytes(2)
    )

    def cell(value, name="", flag=""):
        return (number(521) + number(264) + number(70125) + number(22)
                + bytes([2, 0, 0]) + next_text(value) + next_text("ＭＳ 明朝") + compact(18)
                + bytes([0, 0, 0, 255, 1, 200, 1, 0, 0, 0])
                + next_text(flag) + b"\0" + next_text(name))

    replace = next_node(76, children=[next_message("置換")],
                        payload=next_text("桁") + b"\1" + cell("$表示$"))
    reveal = next_node(16, children=[next_message("更新", replace)], payload=next_text(FLAG) + b"\1")
    increment = next_node(41, children=[reveal], payload=digit)
    change = next_node(8, children=[next_message("追加", increment)],
                       payload=b"\1" + cell("$表示$", flag=FLAG))
    opening = next_message("開始", change)
    (folder / "Area1.wid").write_bytes(
        b"\xff\x07" + next_text("入口") + b"\1\1" + number(0x07000001)
        + next_node(0, "Start", [opening]) + b"\1\1\0\0\0\0"
        + b"\2" + cell(r"$通貨\一桁$", "桁") + cell(f"%{FLAG}% $未定義$ 100%")
    )
    replies = engine_requests(dict(command="start", path=str(path), party_size=1), *([CHOOSE] * 3))
    expected = [["3", "無 $未定義$ 100%"], ["3", "無 $未定義$ 100%"],
                ["4", "有 $未定義$ 100%", "4円"], ["4円", "有 $未定義$ 100%", "4円"]]
    for reply, texts in zip(replies, expected, strict=True):
        layers = reply.get("result", {}).get("background_layers", [])
        assert [layer["text"] for layer in layers] == texts, (texts, reply)
        assert all((layer["x"], layer["y"], layer["style"]) == (521, 264, 1) for layer in layers)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fixtures", type=Path)
    args = parser.parse_args()
    if args.fixtures:
        for path in (write_binary(args.fixtures, "Classic"), write_binary(args.fixtures, "NEXT"), write_wsn(args.fixtures)):
            print(path.resolve())
    else:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            check_next_text(root)
            for kind in ("Classic", "NEXT", "WSN"):
                check(write_wsn(root) if kind == "WSN" else write_binary(root, kind), kind)
        print("Classic, NEXT and WSN background stacks passed")


if __name__ == "__main__":
    main()
