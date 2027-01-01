"""Isolated debug environments, replay, generation and source validation."""
from pathlib import Path
from tempfile import TemporaryDirectory
import json, os, subprocess
from engine_test_client import ENGINE, encode_request, engine_requests
from coupon_roundtrip import write_summary, write_classic_area, write_next_area, next_message
from dialogue import message
from suspend_area import classic_battle_fixture, wsn_battle_fixture
from next_opening import write_battle_round_fixture

class Client:
    def __init__(self,root):
        self.root=root;self.keys={}
    def __enter__(self):
        self.p=subprocess.Popen([ENGINE],stdin=subprocess.PIPE,stdout=subprocess.PIPE,encoding="utf8",
             env=dict(os.environ,CARDWIRTH_DEBUG_ROOT=str(self.root)))
        return self
    def __exit__(self,*_):
        self.p.stdin.close();self.p.wait(timeout=20)
    def request(self,command,error=None,**args):
        self.p.stdin.write(encode_request(dict(command=command,**(self.keys|args))));self.p.stdin.flush()
        r=json.loads(self.p.stdout.readline())
        if error:
            assert r.get("error_code")==error,(command,r);return r
        assert "result" in r,(command,r)
        v=r["result"];e=v.get("debug_environment",v)
        if "debug_generation" in e:self.keys={k:e[k] for k in ("environment_id","debug_generation")}
        return v
    def cp(self,action,**fields):return self.request("debug_checkpoint",debug_action=action,**fields)

def fixture(root,fmt):
    if fmt=="Classic":
        write_summary(root,40000,"Replay")
        write_classic_area(root,message("","Choose",[message("A","A #r"),message("B","B #r")]))
        return root/"Summary.wsm"
    if fmt=="NEXT":
        write_summary(root,70000,"Replay")
        write_next_area(root,next_message("Choose",next_message("A #r",name="A"),next_message("B #r",name="B")))
        return root/"Summary.wsm"
    (root/"Area").mkdir(parents=True)
    p=root/"Summary.xml";p.write_text('<Summary dataVersion="4"><Property><Name>Replay</Name><Author>Tester</Author><StartAreaId>1</StartAreaId></Property><Flags><Flag default="False"><Name>Safe</Name><True>Yes</True><False>No</False></Flag></Flags></Summary>',encoding="utf8")
    (root/"Area"/"1.xml").write_text('<Area><Property><Id>1</Id><Name>Opening</Name></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><Talk type="Message"><Text>Choose</Text><Contents><Talk type="Message" name="A"><Text>A #r</Text></Talk><Talk type="Message" name="B"><Text>B #r</Text></Talk></Contents></Talk></Contents></Event></Events></Area>',encoding="utf8")
    return p

def setup(root):
    path=root/"normal.json"
    def req(cmd,**fields):
        return engine_requests(dict(command=cmd,inn_path=str(path),**fields))[0]["result"]
    v=req("inn_create",name="Preparation")
    for name in ("Alice","Bob","Carol"):
        v=req("inn_add_member",name=name,revision=v["revision"])
    return path

def choose(client,v,label):
    return client.request("choose",id=next(c["id"] for c in v["choices"] if c["label"]==label))

def replay(root,fmt,inn,original):
    path=fixture(root/fmt,fmt)
    with Client(root/"debug") as c:
        e=c.request("debug_environment",debug_action="create",source_path=str(inn),name=fmt)
        env=e["environment_id"]
        r=c.request("start",path=str(path))
        assert r["can_save"] and r["phase"]=="message",r
        assert {"A","B"} <= {x["label"] for x in r["choices"]},r["choices"]
        point=c.cp("save",name="Before A/B")["checkpoint"]
        stale=c.keys["debug_generation"]
        a=choose(c,r,"A")
        a_point=c.cp("save",name="A visible")["checkpoint"]
        a_restored=c.cp("restore",checkpoint_id=a_point["id"])
        assert a_restored["spans"]==a["spans"],(a_restored["spans"],a["spans"])
        restored=c.cp("restore",checkpoint_id=point["id"])
        assert restored["choices"]==r["choices"],restored
        c.request("choose",debug_generation=stale,id=r["choices"][0]["id"],error="debug_checkpoint.stale_generation")
        b=choose(c,restored,"B")
        assert a["message"]!=b["message"],(a,b)
        restored=c.cp("restore",checkpoint_id=point["id"])
        c.request("debug_trace_read",details=True)
        again=choose(c,restored,"A")
        assert a["message"]==again["message"],(a,again)
        # The dedicated connection must never mutate the source.
        c.request("inn_delete",inn_path=str(inn),error="debug_checkpoint.rejected")
        with Client(root/"debug") as other:
            other.request("debug_environment",debug_action="open",environment_id=env,error="debug_checkpoint.busy")
        assert inn.read_bytes()==original
        old=path.read_bytes();path.write_bytes(bytes([old[0]^1])+old[1:])
        c.request("debug_checkpoint",debug_action="restore",checkpoint_id=point["id"],error="debug_checkpoint.source_changed")
        path.write_bytes(old)
        restarted=c.cp("restart")
        assert restarted["phase"]=="message"
        assert point["id"] in [p["id"] for p in c.cp("list")["checkpoints"]]
        restored=c.cp("restore",checkpoint_id=point["id"])
        file=root/"debug"/env/(point["id"]+".point")
        saved=file.read_bytes();file.write_bytes(saved.replace(b"Before A/B",b"Before X/Y"))
        c.request("debug_checkpoint",debug_action="restore",checkpoint_id=point["id"],error="debug_checkpoint.corrupt")
        assert next(x for x in c.cp("list")["checkpoints"] if x["id"]==point["id"])["restorable"] is False
        file.write_bytes(saved)
        # A failed restore must leave the choice executable.
        assert choose(c,restored,"A")["message"]==a["message"]
    with Client(root/"debug") as c:
        c.request("debug_environment",debug_action="open",environment_id=env)
        restored=c.cp("restore",checkpoint_id=point["id"])
        assert choose(c,restored,"A")["message"]==a["message"]
    with Client(root/"debug") as c:
        row=next(x for x in c.request("debug_environment",debug_action="list")["environments"] if x["environment_id"]==env)
        c.request("debug_environment",debug_action="delete",environment_id=env,name=fmt,point_count=row["point_count"]+1,error="debug_checkpoint.rejected")
        assert (root/"debug"/env).exists()
        c.request("debug_environment",debug_action="delete",environment_id=env,name=fmt,point_count=row["point_count"])
        assert not (root/"debug"/env).exists()
    assert inn.read_bytes()==original
    print(fmt,"A/B/A, stale input, corrupt/changed source, restart process, normal inn preserved")

def battle(root,inn,original,fixture,fmt):
    path=fixture(root/(fmt+"Battle"))
    with Client(root/"debug") as c:
        c.request("debug_environment",debug_action="create",source_path=str(inn),name=fmt+"Battle")
        r=c.request("start",path=str(path))
        while r["phase"] in ("message","skill_learning","member_selection"):r=c.request("choose",id=r["choices"][0]["id"])
        if r["phase"]=="area":
            r=c.request("click",id=r["cards"][0]["id"])
            while r["phase"] in ("message","skill_learning","member_selection"):r=c.request("choose",id=r["choices"][0]["id"])
        assert r["phase"]=="battle" and r["can_save"],r
        point=c.cp("save",name="Round")["checkpoint"]
        a=c.request("start_battle_round")
        restored=c.cp("restore",checkpoint_id=point["id"])
        for key in ("battle_hands","battle_orders","battle_round"):
            assert restored.get(key)==r.get(key),(key,restored.get(key),r.get(key))
        b=c.request("start_battle_round")
        for key in ("phase","battle_hands","battle_orders","battle_round","party","battle","message"):
            assert a.get(key)==b.get(key),(fmt,key,a.get(key),b.get(key))
    assert inn.read_bytes()==original
    print(fmt,"battle replay passed")

def intervention(root,inn,original):
    path=root/"intervene";(path/"Area").mkdir(parents=True)
    (path/"Summary.xml").write_text('<Summary dataVersion="4"><Property><Name>Edit</Name><Author>Verifier</Author><StartAreaId>1</StartAreaId></Property><Flags><Flag default="False"><Name>Safe</Name><True>Y</True><False>N</False></Flag></Flags></Summary>',encoding="utf8")
    (path/"Area"/"1.xml").write_text('<Area><Property><Id>1</Id><Name>Room</Name></Property><MenuCards><MenuCard><Property><Name>Check</Name></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><Branch type="Flag" flag="Safe"><Contents><Talk type="Message" name="&#9675;"><Text>yes</Text></Talk><Talk type="Message" name="&#215;"><Text>no</Text></Talk></Contents></Branch></Contents></Event></Events></MenuCard></MenuCards></Area>',encoding="utf8")
    with Client(root/"debug") as c:
        c.request("debug_environment",debug_action="create",source_path=str(inn),name="Intervention")
        r=c.request("start",path=str(path/"Summary.xml"))
        assert r["phase"]=="area" and r["can_save"],r
        v=c.cp("variables")["variables"]
        assert any(x["name"]=="Safe" and x["value"] is False for x in v),v
        n=len(c.cp("list")["checkpoints"])
        c.request("debug_checkpoint",debug_action="intervene",variable_kind="flags",name="Safe",value=12,error="debug_checkpoint.rejected")
        assert len(c.cp("list")["checkpoints"])==n
        r=c.cp("intervene",variable_kind="flags",name="Safe",value=True)
        assert r["debug_intervened"]
        assert any(x["name"]=="Safe" and x["value"] is True for x in c.cp("variables")["variables"])
        after=c.cp("save",name="Edited")["checkpoint"]
        assert after["intervened"]
        pre=next(x for x in c.cp("list")["checkpoints"] if x["name"]=="Before intervention")
        c.cp("restore",checkpoint_id=pre["id"])
        assert any(x["name"]=="Safe" and x["value"] is False for x in c.cp("variables")["variables"])
    assert inn.read_bytes()==original
    print("intervention, typed input and rollback point passed")

def retention(root,inn,original):
    path=root/"retention";(path/"Area").mkdir(parents=True)
    (path/"Summary.xml").write_text('<Summary dataVersion="4"><Property><Name>Auto</Name><Author>Verifier</Author><StartAreaId>1</StartAreaId></Property></Summary>',encoding="utf8")
    messages="".join(f'<Talk type="Message"><Text>Message {i}</Text></Talk>' for i in range(24))
    (path/"Area"/"1.xml").write_text('<Area><Property><Id>1</Id><Name>Room</Name></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>'+messages+'</ContentsLine></Contents></Event></Events></Area>',encoding="utf8")
    with Client(root/"debug") as c:
        c.request("debug_environment",debug_action="create",source_path=str(inn),name="Retention")
        r=c.request("start",path=str(path/"Summary.xml"))
        named=c.cp("save",name="Keep")["checkpoint"]
        for _ in range(23):r=c.request("choose",id=r["choices"][0]["id"])
        assert r["message"]=="Message 23",r
        points=c.cp("list")["checkpoints"]
        assert sum(p["automatic"] for p in points)==20 and named["id"] in [p["id"] for p in points]
    assert inn.read_bytes()==original
    print("auto retention: 20 recent points plus named point")

def source_taint(root,inn,original):
    p=fixture(root/"changed","WSN")
    a=p.parent/"Area"/"1.xml"
    a.write_text('<Area><Property><Id>1</Id><Name>Entry</Name></Property><MenuCards><MenuCard><Property><Name>Go</Name></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><Change type="Area" id="2"/></Contents></Event></Events></MenuCard></MenuCards></Area>',encoding="utf8")
    b=a.with_name("2.xml")
    base='<Area><Property><Id>2</Id><Name>Room</Name></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><Set type="Flag" flag="Safe" value="False"/></Contents></Event></Events><MenuCards><MenuCard><Property><Name>Stay</Name></Property></MenuCard></MenuCards></Area>'
    b.write_text(base,encoding="utf8")
    with Client(root/"debug") as c:
        c.request("debug_environment",debug_action="create",source_path=str(inn),name="Changed")
        c.request("start",path=str(p))
        clean=c.cp("save",name="Clean")["checkpoint"]
        b.write_text(base.replace("False","True"),encoding="utf8")
        r=c.request("click",id=0)
        assert r["phase"]=="area" and not r["can_save"] and not r["source_verified"],r
        assert "source changed" in r["debug_checkpoint_warning"],r
        assert any(x["name"]=="Safe" and x["value"] is True for x in c.cp("variables")["variables"])
        b.write_text(base,encoding="utf8")
        state=c.cp("list")
        assert state["source_tainted"] and not state["source_verified"] and not state["can_save"] and not state["can_edit_variables"],state
        assert next(x for x in state["checkpoints"] if x["id"]==clean["id"])["restorable"]
        n=len(state["checkpoints"])
        for command,kw in [("debug_checkpoint",dict(debug_action="save",name="Mixed")),("save_adventure",{}),("suspend",{}),("debug_checkpoint",dict(debug_action="intervene",variable_kind="flags",name="Safe",value=False))]:
            c.request(command,error="debug_checkpoint.source_changed",**kw)
        assert len(c.cp("list")["checkpoints"])==n
        # A successful restore of a previously validated point creates a
        # clean generation, not a continuation of the contaminated trial.
        r=c.cp("restore",checkpoint_id=clean["id"])
        assert r["can_save"] and r["source_verified"]
        r=c.request("click",id=0)
        assert any(x["name"]=="Safe" and x["value"] is False for x in c.cp("variables")["variables"])
        b.write_text(base.replace("False","True"),encoding="utf8")
        assert c.cp("list")["source_tainted"]
        b.write_text(base,encoding="utf8")
        assert not c.cp("list")["can_save"]
        r=c.cp("restart")
        assert r["can_save"] and c.cp("list")["source_verified"]
        r=c.request("click",id=0)
        assert any(x["name"]=="Safe" and x["value"] is False for x in c.cp("variables")["variables"])
    assert inn.read_bytes()==original
    print("changed definitions: sticky taint, no mixed save, clean restore/restart")

def presentation_boundary(root,inn,original):
    import eb_active_checkpoint as eb
    from eb_blend import capture_request, stage
    from jpdc_mixed_order import BASE
    p=eb.fixture(root/"presentation",False)
    with Client(root/"debug") as c:
        c.request("debug_environment",debug_action="create",source_path=str(inn),name="EB")
        r=c.request("start",path=str(p),**eb.CAPS)
        r=c.request("choose",id=0)
        def reject(v,phase):
            assert v["phase"]==phase and v["can_save"] is False,v
            state=c.cp("list")
            assert state["source_verified"] and not state["can_save"] and not state["can_edit_variables"],state
            for command,kw in [("debug_checkpoint",dict(debug_action="save",name="Unsafe")),("save_adventure",{}),("suspend",{})]:
                c.request(command,error="debug_checkpoint.unavailable",**kw)
        reject(r,"capture_stage")
        r=c.request("ack_capture",**capture_request(r,stage(BASE)))
        reject(r,"effect_booster_playback")
        while r["phase"]=="effect_booster_playback":
            # ack helper uses a different client implementation; send the fields directly.
            r=c.request("ack_effect_booster_frame",effect_booster_frame_id=r["effect_booster_frame_id"],effect_booster_clicked=r.get("effect_booster_wait_requires_click",False))
        assert r["phase"]=="message" and r["can_save"],r
        assert c.cp("list")["can_save"]
    assert inn.read_bytes()==original
    print("EffectBooster capture/frame save disabled; message save enabled")

def camp_saves(root,inn,original):
    p=fixture(root/"camp","WSN")
    with Client(root/"debug") as c:
        c.request("debug_environment",debug_action="create",source_path=str(inn),name="Camp")
        c.request("start",path=str(p))
        a=c.request("save_adventure")["checkpoint"]
        b=c.request("save_adventure")["checkpoint"]
        assert a["name"]==b["name"]=="\u30bb\u30fc\u30d6" and a["id"]!=b["id"],(a,b)
        cpt=c.request("suspend")["checkpoint"]
        assert cpt["name"]=="\u4e2d\u65ad"
        state=c.cp("list")
        assert not state["can_save"] and {a["id"],b["id"],cpt["id"]}<={x["id"] for x in state["checkpoints"]},state
    assert inn.read_bytes()==original
    print("camp save/suspend: named points append without overwriting")

if __name__=="__main__":
    with TemporaryDirectory() as tmp:
        root=Path(tmp);inn=setup(root)
        normal=fixture(root/"ordinary","Classic")
        rows=engine_requests(dict(command="start",path=str(normal),inn_path=str(inn)),dict(command="suspend"))
        assert rows[-1]["result"]["adventure_saved"]
        original=inn.read_bytes()
        for fmt in ("Classic","NEXT","WSN"):replay(root,fmt,inn,original)
        battle(root,inn,original,classic_battle_fixture,"Classic")
        battle(root,inn,original,wsn_battle_fixture,"WSN")
        battle(root,inn,original,write_battle_round_fixture,"NEXT")
        intervention(root,inn,original)
        retention(root,inn,original)
        source_taint(root,inn,original)
        presentation_boundary(root,inn,original)
        camp_saves(root,inn,original)
