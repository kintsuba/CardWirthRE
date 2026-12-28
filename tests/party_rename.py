"""Rename an active party without advancing events or committing the inn early."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile
from script_wait import Client
from coupon_roundtrip import write_summary, write_classic_area, write_next_area, next_message, next_node
from dialogue import message, node
from skill_roundtrip import classic_menu, next_menu


def fixture(path,kind):
    if kind=='WSN':
        summary='<Summary dataVersion="5"><Property><Name>Party name test</Name><Author>Test</Author><StartAreaId>1</StartAreaId></Property><Variants><Variant defaulttype="String" defaultvalue=""><Name>相棒</Name></Variant></Variants></Summary>'
        def cell(update,y):return f'<TextCell><Text>#T</Text><Font size="20">Arial</Font><UpdateType>{update}</UpdateType><Location left="10" top="{y}"/><Size width="600" height="25"/></TextCell>'
        def menu(name,body,x):return f'<MenuCard><Property><Name>{name}</Name><Location left="{x}" top="150"/></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>{body}</ContentsLine></Contents></Event></Events></MenuCard>'
        body='<Set type="Variant" variant="相棒"><Expression>PARTYNAME()</Expression></Set><Talk type="Message"><Text>名前：#T／@相棒@</Text></Talk>'
        ending='<End complete="True"/>'
        area=f'<Area><Property><Id>1</Id><Name>Start</Name></Property><BgImages>{cell("All",10)}{cell("Variables",40)}{cell("Fixed",70)}</BgImages><MenuCards spreadtype="Custom">{menu("確認",body,100)}{menu("終了",ending,230)}</MenuCards></Area>'
        with ZipFile(path,'w') as z:z.writestr('Summary.xml',summary);z.writestr('Area/1.xml',area)
        return path
    write_summary(path,70000 if kind=='NEXT' else 40000,'Party name test')
    if kind=='NEXT':
        write_next_area(path,next_message('Opening'),[next_menu('確認',next_message('名前：#T'),100),next_menu('終了',next_node(3,payload=b'\x01'),230)])
    else:
        write_classic_area(path,message('','Opening'),[classic_menu('確認',message('','名前：#T'),100),classic_menu('終了',node(3,'Finish',[],b'\x01'),230)])
    return path/'Summary.wsm'


def make_inn(path):
    path.write_text(json.dumps(dict(format='reiwa-cardwirth-inn',version=7,name='Test inn',party=dict(money=12,backpack=[],members=[dict(name='勇者',level=3,coupons={})]),adventurers=[]),ensure_ascii=False),encoding='utf8')


def joined(view):return ''.join(s['text'] for s in view.get('spans',[]))


def verify(root,kind):
    path=fixture(root/(f'{kind}.wsn' if kind=='WSN' else kind),kind);inn=root/f'{kind}.json';make_inn(inn);original=inn.read_bytes()
    with Client() as c:
        assert c.send('adventure_rename_party',name='ベル')['error_code']=='adventure.inactive'
        v=c.result('start',path=str(path),inn_path=str(inn));assert v['party_name']=='勇者一行',v
        if v['phase']=='message':
            assert c.send('adventure_rename_party',name='ベル')['error_code']=='adventure.not_in_area'
            v=c.result('choose',id=0)
        if kind=='NEXT':
            assert c.send('adventure_rename_party',name='ベル')['error_code']=='adventure.not_in_area';c.result('open_camp')
        for name in ('x'*19,'😀'*10,'bad\nname',None,4):
            assert c.send('adventure_rename_party',name=name)['error_code']=='party.name'
        changed=c.result('adventure_rename_party',name='ベル');assert changed['party_name']=='ベル' and changed['camp_open'] is True,changed
        assert inn.read_bytes()==original
        if kind=='WSN':
            texts=[x['text'] for x in changed['background_layers'] if x.get('kind')=='text'];assert texts[0]=='ベル' and texts[1]=='勇者一行',texts
        if kind=='NEXT':c.result('close_camp')
        msg=c.result('click',id=0);assert '名前：ベル' in joined(msg),msg
        if kind=='WSN':assert joined(msg)=='名前：ベル／ベル',msg
        assert c.send('adventure_rename_party',name='不可')['error_code']=='adventure.not_in_area'
        c.result('choose',id=0)
        if kind=='NEXT':c.result('open_camp')
        assert c.result('adventure_rename_party',name='')['party_name']==''
        assert c.result('adventure_rename_party',name='相棒😀')['party_name']=='相棒😀'
        assert c.result('suspend')['phase']=='suspended'
    with Client() as c:
        v=c.result('resume',inn_path=str(inn));assert v['party_name']=='相棒😀',v
        if kind=='NEXT' and v.get('camp_open'):c.result('close_camp')
        msg=c.result('click',id=0);assert '名前：相棒😀' in joined(msg),msg
        if kind=='WSN':assert joined(msg)=='名前：相棒😀／相棒😀',msg
        c.result('choose',id=0);v=c.result('click',id=1);assert v['finished'] and v.get('inn_saved'),v
    assert json.loads(inn.read_text('utf8'))['party']['name']=='相棒😀'

if __name__=='__main__':
    with TemporaryDirectory() as tmp:
        for kind in ('WSN','Classic','NEXT'):verify(Path(tmp),kind);print(kind,'name, validation, dialogue, save and resume passed')
