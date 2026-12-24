"""Pin selected skin definition XML for all active and resumed formats."""
import json
import os
from pathlib import Path
from tempfile import TemporaryDirectory

from engine_test_client import engine_requests
from script_wait import Client, make_fixture
from skin_action_cards import card


def run(root):
    skins=root/"Skin"
    skin=skins/"Pinned"
    actions=skin/"Resource/Xml/ActionCard"
    actions.mkdir(parents=True)
    definition=skin/"Skin.xml"
    original=b'<Skin dataVersion="11"><Property><Name>Pinned</Name><Type>MedievalFantasy</Type></Property></Skin>'
    definition.write_bytes(original)
    base=root/"SkinBase"
    base.mkdir()
    base_xml=base/"Skin.xml"
    base_xml.write_text("<Skin/>",encoding="utf8")
    action=actions/"01.xml"
    action_bytes=card(1,"Attack",20,7).encode("utf8")
    action.write_bytes(action_bytes)
    os.environ["CARDWIRTH_SKIN_ROOT"]=str(skins)
    for fmt in ("WSN","Classic","NEXT"):
        scenario=make_fixture(root/fmt,fmt)
        inn=root/(fmt+".json")
        inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn",version=13,name=fmt,
            skin=dict(id="Pinned",type="MedievalFantasy"),
            party=dict(money=40,backpack=[],members=[dict(name="Verifier",level=3,coupons={})]))),encoding="utf8")
        before=inn.read_bytes()
        with Client() as client:
            opened=client.result("start",path=str(scenario),inn_path=str(inn))
            assert opened["message"]=="Opening",opened
            choice=opened["choices"][0]["id"]
            # Same connection must reject a changed definition BEFORE changing
            # the event, the party money or the persisted inn.
            action.write_bytes(card(1,"Different attack",20,99).encode("utf8"))
            assert client.send("choose",id=choice)["error_code"]=="scenario.skin_changed"
            assert client.send("suspend")["error_code"]=="scenario.skin_changed"
            assert inn.read_bytes()==before
            action.write_bytes(action_bytes)
            assert client.result("suspend")["phase"]=="suspended"
        saved=inn.read_bytes()
        body=json.loads(saved)
        cp=body["next_checkpoint"]
        pin=cp["inn_state"]["skin_revision"]
        assert len(pin)==64
        for changed,content in [(definition,original.replace(b"Pinned",b"Edited")),
                                (base_xml,b"<Skin><Messages/></Skin>"),
                                (action,action_bytes.replace(b'value="7"',b'value="8"'))]:
            unchanged=changed.read_bytes()
            changed.write_bytes(content)
            failed=engine_requests(dict(command="resume",inn_path=str(inn)))[0]
            assert failed.get("error_code")=="scenario.skin_changed",failed
            assert inn.read_bytes()==saved
            changed.write_bytes(unchanged)
        # Missing installed directory must not silently fall back to Classic.
        missing=skins/"MissingPinned"
        skin.rename(missing)
        try:
            failed=engine_requests(dict(command="resume",inn_path=str(inn)))[0]
            assert failed.get("error_code")=="scenario.skin_missing",failed
            assert inn.read_bytes()==saved
        finally:
            missing.rename(skin)
        restored=engine_requests(dict(command="resume",inn_path=str(inn)),dict(command="suspend"))
        assert restored[0]["result"]["message"]=="Opening",restored
        # Pre-pin checkpoints remain readable; their first suspension pins
        # the current installed definition for subsequent replay.
        body=json.loads(inn.read_bytes())
        body["next_checkpoint"]["inn_state"].pop("skin_revision")
        inn.write_text(json.dumps(body),encoding="utf8")
        resumed=engine_requests(dict(command="resume",inn_path=str(inn)),dict(command="suspend"))
        assert resumed[0]["result"]["message"]=="Opening",resumed
        assert json.loads(inn.read_bytes())["next_checkpoint"]["inn_state"]["skin_revision"]==pin
        print(fmt,"skin revision, active failure atomicity, restart checks and legacy checkpoint passed")

if __name__=="__main__":
    with TemporaryDirectory() as tmp: run(Path(tmp))
