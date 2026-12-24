"""Py skin material isolation and scenario/skin/base precedence."""
from pathlib import Path
from tempfile import TemporaryDirectory
import os,json
from zipfile import ZipFile
from engine_test_client import engine_requests
from wsn_common_functions import fixture

def run(root):
    skins=root/"Skin"
    for id in ("A","B"):
        skin=skins/id; (skin/"Table").mkdir(parents=True)
        (skin/"Skin.xml").write_text(f'<Skin dataVersion="11"><Property><Name>{id}</Name><Type>Modern</Type></Property></Skin>',encoding="utf8")
        (skin/"Table"/"same.bmp").write_bytes((id+"-bmp").encode())
        (skin/"Table"/"same.png").write_bytes((id+"-png").encode())
        (skin/"Table"/"local.bmp").write_bytes(b"not local")
    base=root/"SkinBase";(base/"Table").mkdir(parents=True)
    (base/"Skin.xml").write_text("<Skin/>",encoding="utf8")
    (base/"Table"/"base.png").write_bytes(b"skin base")
    os.environ["CARDWIRTH_SKIN_ROOT"]=str(skins)
    # Standard root is distinct, proving that active variants win and do not
    # leak into the old implicit Classic session.
    standard=root/"standard";(standard/"Table").mkdir(parents=True)
    (standard/"Table"/"same.bmp").write_bytes(b"standard")
    os.environ["CARDWIRTH_MATERIAL_ROOT"]=str(standard)
    scenario=root/"test.wsn"
    fixture(scenario,'<Talk type="Message"><Text>paused</Text></Talk>')
    with ZipFile(scenario,"a") as archive:archive.writestr("local.bmp",b"scenario local")
    def inn(name,skin=None):
        p=root/f"{name}.json"
        d=dict(format="reiwa-cardwirth-inn",version=13 if skin else 7,party=dict(money=0,backpack=[],members=[dict(name="Test",coupons={})]))
        if skin:d["skin"]=dict(id=skin,type="Modern")
        p.write_text(json.dumps(d),encoding="utf8")
        return p
    a,b,classic=inn("a","A"),inn("b","B"),inn("c")
    def start(p):return dict(command="start",path=str(scenario),inn_path=str(p))
    def image(path):return dict(command="scenario_material",path=path)
    def expect(reply,text):
        assert bytes(reply["result"]["image"])==text,reply
    replies=engine_requests(start(a),image("same.bmp"),image("local.bmp"),image("base.bmp"),image("../same.bmp"),
        start(b),image("same.bmp"),start(classic),image("same.bmp"),image("base.bmp"))
    expect(replies[1],b"A-png");expect(replies[2],b"scenario local");expect(replies[3],b"skin base")
    assert "error" in replies[4],replies[4]
    expect(replies[6],b"B-png");expect(replies[8],b"standard");expect(replies[9],b"")
    # Checkpoint restored in an independent engine process retains the same skin.
    started,suspended=engine_requests(start(a),dict(command="suspend"))
    assert suspended["result"]["phase"]=="suspended",suspended
    resumed,material=engine_requests(dict(command="resume",inn_path=str(a)),image("same.bmp"))
    expect(material,b"A-png")
    assert "error" in engine_requests(start(inn("missing","Missing")))[0]
    print("skin material isolation, precedence, resume and path limits passed")

if __name__=="__main__":
    with TemporaryDirectory() as tmp:run(Path(tmp))
