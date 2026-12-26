"""WSN named background replacement participates in the same staged EB boundary."""
from pathlib import Path
import tempfile
from eb_blend import capture_request, stage
from eb_timeline import ack, overlay_pixels
from effect_booster import png_pixels
from jpdc import snapshot
from jpdc_checkpoint import make_inn
from script_wait import Client


def message(text):
    return f"<Talk type='Message'><Text>{text}</Text></Talk>"


def event(body,number):
    return f"<Events><Event><Ignitions><Number>{number}</Number></Ignitions><Contents><ContentsLine>{body}</ContentsLine></Contents></Event></Events>"


def color(name, x):
    return f"<ColorCell cellname='{name}'><BlendMode>Normal</BlendMode><Color r='40' g='50' b='60' a='255'/><Location left='{x}' top='3'/><Size width='2' height='2'/></ColorCell>"


def image(name,path,x):
    return f"<BgImage cellname='{name}' mask='False'><ImagePath>{path}</ImagePath><Location left='{x}' top='3'/><Size width='1' height='1'/></BgImage>"


def replace(name,cells,ignore=False):
    return f"<Replace type='BgImage' cellname='{name}' ignoreeffectbooster='{str(ignore)}'><BgImages>{cells}</BgImages></Replace>"


def fixture(folder,battle):
    (folder/"Area").mkdir(parents=True)
    (folder/"Summary.xml").write_text("<Summary dataVersion='4'><Property><Name>EB replacement</Name><Author>Verifier</Author><StartAreaId>1</StartAreaId></Property></Summary>",encoding="utf8")
    backgrounds=f"<BgImages>{color('left',10)}{color('target',20)}{color('right',30)}</BgImages>"
    sequence=(message("Before") + "<Get type='Money' value='5'/>" +
              replace("absent",image("not-there","absent.jpdc",70)) +
              replace("target",image("target","effect.jpy1",20)+image("second","after.jpdc",21)) +
              "<Get type='Money' value='7'/>"+message("After")+
              replace("left",image("ignored","absent.jpdc",50)+color("new-left",11),True)+
              message("Ignored") + "<End complete='True'/>")
    if not battle:
        area=f"<Area><Property><Id>1</Id><Name>Stage</Name></Property>{backgrounds}{event(sequence,1)}</Area>"
    else:
        battle_entry=event('<Start type="Battle" id="1"/>',1)
        area=f"<Area><Property><Id>1</Id><Name>Stage</Name></Property>{backgrounds}{battle_entry}</Area>"
        (folder/"Battle").mkdir()
        (folder/"CastCard").mkdir()
        (folder/"Battle/01.xml").write_text(f"<Battle><Property><Id>1</Id><Name>Fight</Name></Property><EnemyCards><EnemyCard><Property><Id>1</Id><Location left='150' top='100'/></Property></EnemyCard></EnemyCards>{event(sequence,5)}</Battle>",encoding="utf8")
        (folder/"CastCard/01.xml").write_text("<CastCard><Property><Id>1</Id><Name>Dummy</Name><Level>1</Level><Life max='15'>15</Life></Property></CastCard>",encoding="utf8")
    (folder/"Area/01.xml").write_text(area,encoding="utf8")
    (folder/"after.jpdc").write_text("[jpdc:init]\nclip=5,8,1,1\ncopymode=2\nsavefilename=captured.bmp\n",encoding="ascii")
    (folder/"effect.jpy1").write_text("""[init]
backwidth=1
backheight=1
[red]
width=1
height=1
color=#ff0000
transparent=0
animation=1
animeposition=5,8
wait=-1
""",encoding="ascii")
    return folder/"Summary.xml"


def order(view):
    return [(layer["x"],layer.get("image_path")) for layer in view["background_layers"]]


def verify(root,battle):
    root.mkdir()
    folder=root/"scenario"
    summary=fixture(folder,battle)
    inn=root/"inn.json"
    make_inn(inn)
    unchanged=snapshot(folder)
    cfg=dict(inn_path=str(inn),capture_stage=True,effect_booster_playback=True,effect_booster_blend_capture=True)
    initial=[(10,None),(20,None),(30,None)]
    final=[(10,None),(20,"effect.jpy1"),(21,"after.jpdc"),(30,None)]
    with Client() as c:
        opened=c.result("start",path=str(summary),member_levels=[2],**cfg)
        assert opened["message"]=="Before" and order(opened)==initial,opened
        capture=c.result("choose",id=0)
        assert capture["capture_kind"]=="effect_booster_backdrop" and order(capture)==initial
        frame=c.result("ack_capture",**capture_request(capture,stage((22,33,44,255))))
        assert frame["effect_booster_wait_requires_click"] and order(frame)==initial
        assert overlay_pixels(frame)==[[(255,0,0,255)]]
        assert frame["money"]==5
        done=ack(c,frame,True)
        assert done["message"]=="After" and order(done)==final and done["money"]==12,done
        assert png_pixels(c.send("effect_booster_image",path="captured.bmp"))==[[(255,0,0,255)]]
        assert c.result("suspend")["phase"]=="suspended"
    with Client() as c:
        resumed=c.result("resume",**cfg)
        assert resumed["message"]=="After" and order(resumed)==final
        ignored=c.result("choose",id=0)
        assert ignored["message"]=="Ignored" and order(ignored)==[(11,None)]+final[1:]
        assert "effect_booster_frame_id" not in ignored
    assert snapshot(folder)==unchanged


if __name__=="__main__":
    with tempfile.TemporaryDirectory() as temp:
        verify(Path(temp)/"area",False)
        verify(Path(temp)/"battle",True)
    print("WSN named replacement: area and battle retain old stage until capture/animation completes, ignore flags and resume passed.")
