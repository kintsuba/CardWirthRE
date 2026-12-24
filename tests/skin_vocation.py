"""A skin's CW120VocationLevel changes actual card duration, not raw aptitude."""
import json,os,tempfile
from pathlib import Path
from engine_test_client import engine_requests
from wsn_flag_value import fixture

def run(root):
    skins=root/'Skin'
    for name,legacy in [('Modern',False),('Early',True)]:
        directory=skins/name;directory.mkdir(parents=True)
        (directory/'Skin.xml').write_text(f'<Skin dataVersion="11"><Property><Name>{name}</Name><Type>Modern</Type><CW120VocationLevel>{legacy}</CW120VocationLevel></Property></Skin>',encoding='utf8')
    os.environ['CARDWIRTH_SKIN_ROOT']=str(skins)
    card='<ItemCard><Property><Id>1</Id><Name>Bind</Name><Target>User</Target><Ability physical="Str" mental="Brave"/><EffectType>Normal</EffectType><ResistType>Unfail</ResistType><UseLimit max="10">10</UseLimit></Property><Motions><Motion element="All" type="Bind" duration="10"/></Motions></ItemCard>'
    scenario=root/'bind.wsn';fixture(scenario,{},card=card)
    def commands(name,skin=True):
        inn=root/(name+'.json');party=dict(money=0,backpack=[],members=[dict(name='Test',coupons={},level=1,aptitudes=dict(physical=[8]*6,mental=[0]*5))]);save=dict(format='reiwa-cardwirth-inn',version=13 if skin else 7,party=party)
        if skin:save['skin']=dict(id=name,type='Modern')
        inn.write_text(json.dumps(save),encoding='utf8')
        return [dict(command='start',path=str(scenario),inn_path=str(inn)),dict(command='click',id=0),dict(command='use_item',member_slot=0,item_index=0)]
    replies=engine_requests(*commands('Modern'),*commands('Early'),*commands('Classic',False))
    assert all('result' in x for x in replies),replies
    actual=[replies[i]['result']['skill_members'][0]['bind_turns'] for i in (2,5,8)]
    assert actual==[8,10,8],actual
    print('CW120VocationLevel changes card duration, preserves modern and implicit Classic')
if __name__=='__main__':
    with tempfile.TemporaryDirectory() as tmp:run(Path(tmp))
