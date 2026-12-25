"""Optional Windows UI check of #123 against the actual IWA executable."""
import json
import os
from pathlib import Path
import subprocess
import sys
import time
import uuid

from wsn_auto_spread import fixture, make_inn, SHOW

root = Path(__file__).resolve().parents[1]
iwa = root.parent / "IWA"
app, engine = (Path(arg).resolve() for arg in sys.argv[1:3])
run = root / "target" / ("iwa-auto-spread-" + uuid.uuid4().hex[:8])
inns, scenarios = run / "Inns", run / "Scenarios"
inns.mkdir(parents=True)
scenarios.mkdir()
make_inn(inns / "test.json")
fixture(scenarios / "spread.wsn", round1=SHOW)
settings = run / "settings.json"
settings.write_text(json.dumps(dict(PlayMusic=False, PlayEffects=False, InnAutoSave=False,
                                    OpenLastInn=False, ShareDiscordActivity=False)), encoding="utf8")
env = {**os.environ, "CARDWIRTHRE_ENGINE": str(engine)}
p = subprocess.Popen(["powershell.exe", "-NoProfile", "-File", str(iwa / "Inspect-IWA.ps1"),
                      "-Executable", str(app), "-InnDirectory", str(inns),
                      "-ScenarioDirectory", str(scenarios), "-FontSettings", str(settings)],
                     stdin=subprocess.PIPE, stdout=subprocess.PIPE, encoding="utf8", env=env, cwd=iwa)


def req(command, **kw):
    p.stdin.write(json.dumps(dict(command=command, **kw), ensure_ascii=False) + "\n")
    p.stdin.flush()
    reply = json.loads(p.stdout.readline())
    assert reply.get("ok"), (command, reply)
    return reply.get("result")


def act(name=None, id=None, kind="Button"):
    query = {k: v for k, v in dict(name=name, id=id, type=kind).items() if v is not None}
    req("wait", **query)
    req("activate", **query)
    time.sleep(.4)


def capture(label, ids):
    req("wait", id="BattleStartRound")
    time.sleep(.8)
    view = req("state", text=True, bounds=True)
    controls = [c for c in view["controls"] if c.get("id", "").startswith("BattleEnemy") and "bounds" in c]
    found = {c["id"]: c["bounds"] for c in controls}
    assert set(found) == {f"BattleEnemy{i}" for i in ids}, found
    result = {key: [round(b["x"]-view["window"]["x"]),round(b["y"]-view["window"]["y"]),
                    round(b["width"]),round(b["height"])] for key,b in found.items()}
    req("screenshot", path=str(run / (label + ".png")))
    (run / (label+".json")).write_text(json.dumps(result), encoding="utf8")
    print(label, result, flush=True)
    return result


def suspend_resume():
    act("冒険を中断")
    act("中断して宿へ戻る")
    act("冒険の再開")


try:
    assert json.loads(p.stdout.readline())["ready"]
    req("resize", width=1100, height=760)
    act("スタート")
    act("Spread test", kind="ListItem")
    act("入る")
    act("貼紙を見る")
    act("依頼を受ける")
    act("Fight")
    before = capture("moved", (0, 1))
    assert before["BattleEnemy0"] == before["BattleEnemy1"], before
    suspend_resume()
    restored = capture("moved-restored", (0, 1))
    assert all(abs(x-y)<=2 for key in before for x,y in zip(before[key], restored[key])), (before,restored)
    act(id="BattleStartRound")
    after = capture("spread", (0, 1, 2))
    assert after["BattleEnemy0"][0] < after["BattleEnemy1"][0] < after["BattleEnemy2"][0], after
    assert len({b[2] for b in after.values()}) == 1, after
    suspend_resume()
    restored = capture("spread-restored", (0, 1, 2))
    # The post-round report is not restored, so the responsive auto layout
    # can use more height. Verify row/order and normalized spacing instead.
    assert restored["BattleEnemy0"][0] < restored["BattleEnemy1"][0] < restored["BattleEnemy2"][0], restored
    assert len({(b[1], b[2], b[3]) for b in restored.values()}) == 1, restored
    def row_spacing(view):
        return (view["BattleEnemy2"][0] - view["BattleEnemy0"][0]) / view["BattleEnemy0"][2]
    assert abs(row_spacing(restored) - row_spacing(after)) < .1, (after,restored)
    print("IWA: movement, reinforcements and both resume states verified", run, flush=True)
except Exception:
    try:
        (run / "failure-state.json").write_text(json.dumps(req("state", text=True,bounds=True),ensure_ascii=False),encoding="utf8")
        req("screenshot", path=str(run / "failure.png"))
    except Exception:
        pass
    raise
finally:
    try:
        result=req("force-quit")
        print("force-quit", result, flush=True)
        assert result["exited"]
    finally:
        p.stdin.close()
        p.wait(timeout=15)
