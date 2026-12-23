"""Long finite WSN event batches must finish, but runaway jumps must stop."""
from pathlib import Path
import tempfile
from zipfile import ZipFile
from engine_test_client import engine_requests

SUMMARY = ('<Summary dataVersion="4"><Property><Name>Event budget</Name>'
           '<Author>Test</Author><StartAreaId>1</StartAreaId></Property></Summary>')

def event(contents, ignition=1):
    return (f'<Events><Event><Ignitions><Number>{ignition}</Number></Ignitions>'
            f'<Contents>{contents}</Contents></Event></Events>')

def finite_event():
    # 1000 returns from a small local routine, each with 100 distinct actions.
    return ('<ContentsLine><Start name="entry"/>'
            + '<Call type="Start" call="work"/>' * 1000
            + '<Talk type="Message"><Text>done</Text></Talk></ContentsLine>'
            + '<ContentsLine><Start name="work"/>'
            + '<Get type="Money" value="1"/>' * 100 + '</ContentsLine>')

def runaway_event():
    return ('<ContentsLine><Start name="entry"/>'
            '<Link type="Start" link="entry"/></ContentsLine>')

def write_fixture(path, contents, battle):
    with ZipFile(path,"w") as archive:
        archive.writestr("Summary.xml", SUMMARY)
        area_body = '<Start type="Battle" id="1"/>' if battle else contents
        archive.writestr("Area/01.xml", '<Area><Property><Id>1</Id><Name>Room</Name>'
                         '</Property>' + event(area_body) + '</Area>')
        if battle:
            archive.writestr("Battle/01.xml",
                '<Battle><Property><Id>1</Id><Name>Fight</Name></Property>'
                '<EnemyCards><EnemyCard><Property><Id>1</Id></Property></EnemyCard></EnemyCards>'
                + event(contents, 5) + '</Battle>')
            archive.writestr("CastCard/01.xml", '<CastCard><Property><Id>1</Id>'
                '<Name>Foe</Name><Level>1</Level><Life max="30">30</Life></Property></CastCard>')

def main():
    with tempfile.TemporaryDirectory() as tmp:
        p=Path(tmp)/"budget.wsn"
        for battle in (False, True):
            write_fixture(p, finite_event(), battle)
            start=dict(command="start",path=str(p),party_size=1)
            result, = engine_requests(start)
            assert "result" in result, (battle,result)
            s=result["result"]
            assert s.get("message")=="done" and s.get("money")==100000,(battle,s)
            write_fixture(p, runaway_event(), battle)
            result, = engine_requests(start)
            assert "WSN event exceeds supported action count" in result.get("error",""),(battle,result)
    print("WSN exploration and battle: 100,000 finite actions complete; runaway jumps remain bounded.")

if __name__=="__main__":
    main()

