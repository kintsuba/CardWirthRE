"""Initial and destination area backgrounds run before entry events in all formats."""
import tempfile
from pathlib import Path
from eb_blend import capture_request,stage
from eb_timeline import ack,overlay_pixels
from eb_active_checkpoint import CAPS,suspend,resume
from effect_booster import png_pixels
from jpdc_checkpoint import make_inn
from script_wait import Client
from coupon_roundtrip import write_summary,write_classic_area,write_next_area,compact,next_text,next_message,next_node,number,field,message,node


def fixture(folder,format):
    if format=="WSN": folder.mkdir()
    else: write_summary(folder,70000 if format=="NEXT" else 40000,"Initial EB")
    for i in (1,2):
        (folder/f"entry{i}.jpdc").write_text(f"[jpdc:init]\nclip=0,0,1,1\ncopymode=1\nsavefilename=entry{i}.bmp\n",encoding="ascii")
        (folder/f"entry{i}.jpy1").write_text(f"[init]\nbackwidth=1\nbackheight=1\n[draw]\nwidth=1\nheight=1\ncolor={'#ff0000' if i==1 else '#00ff00'}\ntransparent=0\nanimation=3\nanimeposition=5,8\nwait=-1\n",encoding="ascii")
    if format=="WSN":
        (folder/"Area").mkdir()
        (folder/"Summary.xml").write_text("<Summary dataVersion='4'><Property><Name>Initial EB</Name><Author>Verifier</Author><StartAreaId>1</StartAreaId></Property></Summary>",encoding="utf8")
        for i in (1,2):
            cells="".join(f"<BgImage mask='False'><ImagePath>entry{i}.{ext}</ImagePath><Location left='{x}' top='0'/><Size width='1' height='1'/></BgImage>" for x,ext in ((5,"jpdc"),(7,"jpy1")))
            event=f"<Talk type='Message'><Text>Entered {i}</Text></Talk>"+("<Change type='Area' id='2'/>" if i==1 else "")
            (folder/f"Area/{i}.xml").write_text(f"<Area><Property><Id>{i}</Id><Name>Stage</Name></Property><BgImages>{cells}</BgImages><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>{event}</ContentsLine></Contents></Event></Events></Area>",encoding="utf8")
        return folder/"Summary.xml"
    nxt=format=="NEXT"
    for i in (1,2):
        if nxt:
            entry=next_message(f"Entered {i}",next_node(5,payload=compact(2))) if i==1 else next_message(f"Entered {i}")
            write_next_area(folder,entry,area_id=i)
            old=b"\1"+number(0)*2+number(70632)+number(420)+bytes(4)+next_text("Black.bmp")+bytes(3)
            new=b"\2"+b"".join(number(x)+number(0)+number(70001)+number(1)+bytes(4)+next_text(f"entry{i}.{ext}")+bytes(3) for x,ext in ((5,"jpdc"),(7,"jpy1")))
        else:
            entry=message("",f"Entered {i}",[node(5,"",[],number(2))] if i==1 else [])
            write_classic_area(folder,entry,area_id=i)
            old=number(1)+number(0)*2+number(40632)+number(420)+field("Black.bmp")+bytes(1)+field("")+bytes(1)
            new=number(2)+b"".join(number(x)+number(0)+number(40001)+number(1)+field(f"entry{i}.{ext}")+bytes(1)+field("")+bytes(1) for x,ext in ((5,"jpdc"),(7,"jpy1")))
        p=folder/f"Area{i}.wid"
        data=p.read_bytes(); assert data.endswith(old)
        p.write_bytes(data[:-len(old)]+new)
    return folder/"Summary.wsm"


def verify(root,format):
    root.mkdir()
    summary=fixture(root/"scenario",format)
    inn=root/"inn.json";make_inn(inn)
    cfg=dict(inn_path=str(inn),member_levels=[2],**CAPS)
    with Client() as c:
        v=c.result("start",path=str(summary),**cfg)
        assert v["phase"]=="capture_stage" and v["can_save"],(format,v)
        assert v.get("scene_cards")==[] and v["party_visible"] is False
        assert not v.get("background_layers"),v.get("background_layers")
        v=c.result("ack_capture",**capture_request(v,stage((40,50,60,255))))
        assert v["effect_booster_wait_requires_click"] and overlay_pixels(v)==[[(255,0,0,255)]]
        suspend(c,inn)
    with Client() as c:
        v=resume(c,inn)
        assert v["party_visible"] is False and v["scene_cards"]==[]
        v=ack(c,v,True)
        assert v["message"]=="Entered 1" and v["party_visible"] is True,v
        assert png_pixels(c.send("effect_booster_image",path="entry1.bmp"))==[[(40,50,60,255)]]
        v=c.result("choose",id=0)
        assert v["phase"]=="capture_stage" and v["party_visible"] is False,v
        assert all(layer.get("image_path","").startswith("entry1") for layer in v["background_layers"])
        v=c.result("ack_capture",**capture_request(v,stage((61,62,63,255))))
        assert v["effect_booster_wait_requires_click"] and overlay_pixels(v)==[[(0,255,0,255)]]
        v=ack(c,v,True)
        assert v["message"]=="Entered 2" and v["party_visible"] is True,v
        assert png_pixels(c.send("effect_booster_image",path="entry2.bmp"))==[[(61,62,63,255)]]
    print(format,"initial and destination area playback + cold resume passed",flush=True)


if __name__=="__main__":
    with tempfile.TemporaryDirectory() as temp:
        for format in ("WSN","Classic","NEXT"):
            verify(Path(temp)/format,format)
