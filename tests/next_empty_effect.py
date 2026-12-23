"""Motionless NEXT effects are valid authored presentation, not unknown content."""
from pathlib import Path
import tempfile
import json
from coupon_roundtrip import next_node, next_message, write_summary, write_next_area
from engine_test_client import engine_requests

def result(reply):
    assert "result" in reply,reply
    return reply["result"]

def effect(*children, motions=b"", count=0, visual=3, sound=b"\0"):
    # level=0, all party members, no damage attribute, no avoidance/resistance.
    return next_node(11, children=children,
        payload=bytes([0,2,4,2,0])+sound+bytes([visual,count])+motions)

def check(root):
    write_summary(root,70000,"Zero-motion NEXT effect")
    write_next_area(root,next_message("Before",effect(next_message("After"))))
    start=dict(command="start",path=str(root/"Summary.wsm"),party_size=2,member_levels=[3,4],visual_playback=True)
    inn=root/"inn.json"
    inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn",version=7,name="Verifier",
        party=dict(money=0,backpack=[],members=[dict(name="One",level=3,coupons={}),dict(name="Two",level=4,coupons={})]),
        adventurers=[],gossips=[],completion_stamps=[],last_adventurer_id=0)),"utf8")
    first,saved=map(result,engine_requests(dict(start,inn_path=str(inn)),dict(command="suspend")))
    before_status=json.loads(inn.read_text("utf8"))["next_checkpoint"]["status"]
    restored,after,saved=map(result,engine_requests(dict(command="resume",inn_path=str(inn),visual_playback=True),dict(command="choose",id=0),dict(command="suspend")))
    assert after["message"]=="After",after
    assert json.loads(inn.read_text("utf8"))["next_checkpoint"]["status"]==before_status,after
    events=[e for e in after.get("visual_events",[]) if e["kind"]=="card_effect"]
    assert events==[dict(kind="card_effect",style="vertical",outcome="no_effect",target=dict(side="party",id=i)) for i in range(2)],events
    # A valid empty effect with playback disabled still advances.
    plain,plain_after=map(result,engine_requests(dict(start,visual_playback=False),dict(command="choose",id=0)))
    assert plain_after["message"]=="After" and not plain_after.get("visual_events"),plain_after
    # Unknown non-empty motion is still a hard failure, not a silent no-op.
    invalid=bytes([0,8,4,0,0,0,0,255,1])+bytes(4)
    write_next_area(root,next_message("Before",effect(next_message("After"),motions=invalid,count=1)))
    first,bad=engine_requests(start,dict(command="choose",id=0))
    assert "unsupported NEXT content: character effect" in bad.get("error",""),bad
    print("NEXT empty motion list: unchanged party, authored animation, continuation; unknown motion rejected.")

if __name__=="__main__":
    with tempfile.TemporaryDirectory() as d:
        check(Path(d)/"effect")

