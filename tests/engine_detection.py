"""Classic 1.50 engine probes. Pass a local エンジン識別サンプル directory for the real work."""

from pathlib import Path
import sys
import tempfile

from coupon_roundtrip import CHOOSE, write_classic_area, write_summary
from dialogue import classic_cast, classic_effect, field, message, node, number
from next_opening import engine_requests


def start(folder):
    return dict(command="start", path=str(folder / "Summary.wsm"),
                member_levels=[2, 3], member_names=["一人目", "二人目"])


def check_public(folder):
    for index, label in enumerate(("本体識別A", "本体識別B")):
        before, result, after = engine_requests(start(folder), dict(command="click", id=index), CHOOSE)
        assert before["cards"][index]["label"] == label
        assert "【1.50】" in result["message"], result
        assert after["phase"] == "area" and not after["companions"]
        assert before["skill_members"] == after["skill_members"], (label, after["skill_members"])
        assert before["members"] == after["members"]


def check_selected_effect(folder):
    write_summary(folder, 40000, "同行者だけを呪縛")
    (folder / "Mate1.wid").write_bytes(classic_cast("同行者", 1))
    bound = node(70, "", [message("○", "呪縛成功"), message("×", "失敗")], b"\4\2\x0a")
    bind = classic_effect(0, [b"\4" + bytes(7) + number(10)], bound)
    select = node(70, "", [node(0, "○", [bind]), message("×", "NPCなし")], b"\4\0")
    write_classic_area(folder, node(26, "", [select], number(1)))
    result, area = engine_requests(start(folder), CHOOSE)
    assert result["message"] == "呪縛成功", result
    assert all("bind_turns" not in member for member in area["skill_members"])


def check_classic(folder):
    write_summary(folder, 40000, "エンジン識別と対象消去")
    summary = folder / "Summary.wsm"
    step, flag = field("進行"), field("許可")
    summary.write_bytes(summary.read_bytes()[:-20] + number(1) + step + number(0)
                        + field("") * 10 + number(1) + flag + b"\0" + field("") * 2)
    marker = "識別用"
    (folder / "Mate1.wid").write_bytes(classic_cast("判定役", 1)[:-4]
                                      + number(1) + field(marker) + number(0))

    def select(found, missing):
        return node(70, "", [node(0, "○", [found]), message("×", missing)], b"\4\0")

    def coupon(name, scope, found, missing):
        return node(25, "", [message("○", found), node(0, "×", [missing])],
                    field(name) + number(0) + bytes([scope]))

    leave = node(33, "", [], number(1))
    again = select(message("", "1.50", [leave]), "NEXT")
    vanish = classic_effect(0, [b"\6" + bytes(7)], again)
    selected = node(25, "", [node(0, "○", [vanish]), message("×", "選択失敗")],
                    field(marker) + number(0) + b"\0")
    probe = select(selected, "NPCなし")
    for suffix in (" Only", ""):
        probe = coupon("＠CardWirthPy Version.0.12.2" + suffix, 1, "Py", probe)
    probe = coupon(marker, 3, "旧Py", probe)
    join = node(26, "", [probe], number(1))
    update = node(18, "", [node(72, "", [join], step + number(1) + b"\0")], step + number(1))
    enable = node(16, "", [node(65, "", [update], flag)], flag + b"\1")
    write_classic_area(folder, message("", "開始", [enable]))
    before, result, after = engine_requests(start(folder), CHOOSE, CHOOSE)
    assert result.get("message") == "1.50", result
    assert result["companions"] == [dict(id=1, name="判定役")]
    assert after["phase"] == "area" and not after["companions"]
    assert before["members"] == after["members"], after["members"]
    assert [m["level"] for m in after["skill_members"]] == [2, 3]
    assert all(m["active"] and m["hp"] == m["max_hp"] for m in after["skill_members"])


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        check_selected_effect(Path(directory) / "対象")
        check_classic(Path(directory) / "識別")
    if len(sys.argv) > 1:
        check_public(Path(sys.argv[1]))
