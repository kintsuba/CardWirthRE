"""Spoiler scope: warm/cold, normal/debug, two inns and successful returns."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from scenario_cache_pages import Engine, loose, inn, packed
from return_growth import scenario_paths, finish, write_inn
from wsn_common_functions import fixture
from engine_test_client import engine_requests


def test(root):
    scenarios = root / "Scenario"; scenarios.mkdir()
    a = loose(scenarios/"a"/"Summary.xml", "Public A", "SECRET A")
    b = loose(scenarios/"b"/"Summary.xml", "Public B", "SECRET B")
    c = loose(scenarios/"c"/"Summary.xml", "Public A", "SECRET C")
    c.write_text(c.read_text(encoding="utf8").replace("検証","別作者"),encoding="utf8")
    bundle = packed(scenarios/"bundle.zip", [("A/","Public A","SECRET PACK A"),("B/","Public B","SECRET PACK B")])
    left = inn(root/"left.json", {})
    right = inn(root/"right.json", {})
    state = json.loads(left.read_text(encoding="utf8"))
    state.update(version=15, adventure_history=[["Public A","検証"]])
    left.write_text(json.dumps(state),encoding="utf8")
    cache = root/"catalog.sqlite3"
    def scan(engine, house, mode, kinds):
        args=dict(directory=str(scenarios),inn_path=str(house),content_access=mode,cache_kinds=kinds)
        page=engine.req("scenario_scan_begin",**args)
        rows,end,_=engine.collect(page)
        assert len(rows)==5,(rows,end)
        return rows,end
    with Engine(cache) as e:
        assert "scenario_content_access" in e.req("hello",client_capabilities=["scenario_content_access"])["selected_capabilities"]
        rows,_=scan(e,left,"debug",["poster","list_rows","definitions","terms"])
        assert all("definitions" in r for r in rows.values()), rows
        assert sum(r["content_unlocked"] for r in rows.values())==2
    with Engine(cache) as e:
        rows,end=scan(e,right,"normal",["poster","list_rows","definitions","terms"])
        assert end["list_cards"]==end["list_people"]==end["list_works"]==end["indexed"]==0,end
        assert all(not r["content_unlocked"] and not any(k in r for k in ("definitions","terms","list_rows")) for r in rows.values())
        rows,end=scan(e,left,"normal",["poster","list_rows","definitions","terms"])
        assert end["list_works"]==2,end
        for row in rows.values():
            assert ("definitions" in row)==row["content_unlocked"],row
            assert ("terms" in row)==row["content_unlocked"],row
        for cmd in ("scenario_search_terms","scenario_card_definitions"):
            assert "error" in e.raw(cmd,path=str(b),inn_path=str(left),content_access="normal")
            assert "error" in e.raw(cmd,path=str(a),inn_path=str(right),content_access="normal")
            assert e.req(cmd,path=str(a),inn_path=str(left),content_access="normal")["content_unlocked"] is True
            assert e.req(cmd,path=str(b),inn_path=str(left),content_access="debug")["content_unlocked"] is False
        rows,_=scan(e,left,"normal",["poster"])
        assert sum(r["content_unlocked"] for r in rows.values())==2
        listed=e.req("list",directory=str(scenarios),inn_path=str(left),content_access="normal")["scenarios"]
        assert len(listed)==3 and sum(r["content_unlocked"] for r in listed)==1
    # Legacy stamps retain name matching, including different authors.
    state=json.loads(right.read_text(encoding="utf8"));state["completion_stamps"]=["Public A"]
    right.write_text(json.dumps(state),encoding="utf8")
    with Engine(cache) as e:
        rows,_=scan(e,right,"normal",["poster","list_rows"])
        assert sum(r["content_unlocked"] for r in rows.values())==3
    flow=root/"flow";flow.mkdir()
    for path in scenario_paths(flow)[False]:
        fresh=root/"fresh.json";write_inn(fresh,0)
        finish(fresh,path)
        data=json.loads(fresh.read_bytes())
        assert data["version"]==15 and len(data["adventure_history"])==1 and not data.get("completion_stamps"),data
        before=fresh.read_bytes()
        finish(fresh,path)
        assert json.loads(fresh.read_bytes())["adventure_history"]==data["adventure_history"]
    path=root/"pause.wsn"
    fixture(path,'<Talk type="Message"><Text>Wait</Text><Contents><End complete="False"/></Contents></Talk>')
    fresh=root/"suspended.json";write_inn(fresh,0)
    start=dict(command="start",path=str(path),inn_path=str(fresh))
    before=fresh.read_bytes()
    engine_requests(start)
    assert fresh.read_bytes()==before
    results=engine_requests(start,dict(command="suspend"))
    assert all("result" in r for r in results),results
    assert not json.loads(fresh.read_bytes()).get("adventure_history")
    result=engine_requests(dict(command="resume",inn_path=str(fresh)),dict(command="choose",id=0))
    assert all("result" in r for r in result),result
    assert json.loads(fresh.read_bytes())["adventure_history"]==[["Common functions","Tester"]]
    # The editor's working copy unlocks independently of the original.
    fresh=root/"editing.json";write_inn(fresh,0)
    def get(command,**args):
        reply=engine_requests(dict(command=command,inn_path=str(fresh),**args))[0]
        assert "result" in reply,reply
        return reply["result"]
    edit_id="a"*32
    get("inn_edit_begin",edit_id=edit_id,revision=get("inn_get")["revision"])
    before=fresh.read_bytes()
    immediate=root/"immediate.wsn";fixture(immediate,'<End complete="False"/>')
    get("start",path=str(immediate),edit_id=edit_id)
    assert fresh.read_bytes()==before
    with Engine(cache) as e:
        e.req("scenario_card_definitions",path=str(immediate),inn_path=str(fresh),edit_id=edit_id,content_access="normal")
        assert "error" in e.raw("scenario_card_definitions",path=str(immediate),inn_path=str(fresh),content_access="normal")
    get("inn_edit_discard",edit_id=edit_id,revision=get("inn_get",edit_id=edit_id)["revision"])
    assert fresh.read_bytes()==before
    # An unfinished, explicitly discarded adventure never unlocks its work.
    get("start",path=str(path))
    replies=engine_requests(dict(command="start",path=str(path),inn_path=str(fresh)),dict(command="suspend"))
    assert all("result" in r for r in replies),replies
    get("discard_adventure")
    assert not json.loads(fresh.read_bytes()).get("adventure_history")
    print("scenario content scope and return history: PASS")


if __name__=="__main__":
    with TemporaryDirectory() as temp:test(Path(temp))
