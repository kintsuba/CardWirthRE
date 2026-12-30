"""Dynamic WSN speakers use the selected header's own layered art and variants."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile
from engine_test_client import engine_requests
from wsn_selected_card_portrait import event, select
from wsn_scaled_images import BASE, HIGH, HIGH4, bmp, SUMMARY

SECOND = bmp(2, b'\x12\x34\x56')
LAYERS = '<ImagePaths><ImagePath>Material/one.bmp</ImagePath><ImagePath positiontype="Center">Material/two.bmp</ImagePath></ImagePaths>'


def talk(path, text):
    return f'<Talk type="Message" path="{path}"><Text>{text}</Text></Talk>'


def menu(name, contents, image=''):
    return f'<MenuCard><Property><Name>{name}</Name>{image}</Property><Events>{event(contents)}</Events></MenuCard>'


def assert_art(view, token):
    layers = view['portrait_layers']
    assert len(layers) == 2, view
    assert len(set(x['path'] for x in layers)) == 1 and layers[0]['path'].endswith(('??Selected','??Random','??Card')), layers
    assert [x['position'] for x in layers] == ['default', 'center']
    assert [bytes(x['image']) for x in layers] == [BASE, SECOND]
    assert [(x['density'], bytes(x['image'])) for x in layers[0]['variants']] == [(2, HIGH), (4, HIGH4)]


def check(root):
    path = root / 'dynamic.wsn'
    pc = '<ImagePaths><PCNumber>1</PCNumber></ImagePaths>'
    area = '<Area><Property><Id>1</Id><Name>Area</Name></Property><Events>' + event(
        '<Get type="Item" id="1" targets="Backpack"/>' + talk('Material/??Random', '#i')) + '</Events><MenuCards>' + menu(
        'card', select('Layered', 'Backpack', talk('Material/??Card', '#c').replace('<Talk ', '<Talk name="○" '))) + menu('PC', talk('', 'pc'), pc) + '</MenuCards></Area>'
    card = '<ItemCard scaledimage="True"><Property><Id>1</Id><Name>Layered</Name>' + LAYERS + '<Target>None</Target><UseLimit max="10">10</UseLimit><KeyCodes>Layered</KeyCodes></Property><Motions><Motion type="NoEffect"/></Motions></ItemCard>'
    with ZipFile(path, 'w') as z:
        for name, data in {'Summary.xml': SUMMARY.format(scaled='True'), 'Area/01.xml': area,
                           'ItemCard/01.xml': card, 'Material/one.bmp': BASE, 'Material/two.bmp': SECOND,
                           'Material/one.x2.bmp': HIGH, 'Material/one.x4.bmp': HIGH4}.items(): z.writestr(name, data)
    profile = {'portraits': [list(BASE), list(SECOND)], 'portrait_layers': [
        dict(path='one.bmp', position='default', density=1, image=list(BASE), variants=[dict(density=2,image=list(HIGH)),dict(density=4,image=list(HIGH4))]),
        dict(path='two.bmp', position='center', density=1, image=list(SECOND))]}
    inn = root / 'inn.json'
    inn.write_text(json.dumps(dict(format='reiwa-cardwirth-inn', version=7,
        party=dict(money=0, members=[dict(name='Hero', level=8, coupons={}, source_profile=profile)], backpack=[]))), encoding='utf8')
    start, suspended = engine_requests(dict(command='start',path=str(path),inn_path=str(inn)),dict(command='suspend'))
    assert_art(start['result'], 'Material/??Random')
    assert start['result']['speaker_slot'] == 0
    assert all(x.get('party_portrait') is True for x in start['result']['portrait_layers'])
    resumed, board, selected = engine_requests(dict(command='resume',inn_path=str(inn)),dict(command='choose',id=0),dict(command='click',id=0))
    assert 'result' in resumed, (suspended,resumed)
    assert resumed['result']['portrait_layers'] == start['result']['portrait_layers']
    assert [bytes(x['image']) for x in board['result']['cards'][1]['image_layers']] == [BASE, SECOND]
    assert all(x.get('party_portrait') is True for x in board['result']['cards'][1]['image_layers'])
    assert 'portrait_layers' in selected['result'], {k:v for k,v in selected['result'].items() if k in ('phase','portrait','text','speaker_card_name','spans','choices')}
    assert_art(selected['result'], 'Material/??Card')
    assert selected['result']['speaker_card_name'] == 'Layered'
    assert not any(x.get('party_portrait') for x in selected['result']['portrait_layers'])


def check_enemy(root):
    path = root / 'enemy.wsn'
    area = '<Area><Property><Id>1</Id><Name>Area</Name></Property><Events>' + event('<Start type="Battle" id="1"/>') + '</Events></Area>'
    battle = '<Battle><Property><Id>1</Id><Name>Battle</Name></Property><EnemyCards><EnemyCard><Property><Id>1</Id><ImagePaths override="True"><ImagePath>Material/override.bmp</ImagePath><PCNumber>1</PCNumber></ImagePaths></Property></EnemyCard></EnemyCards><Events>' + event('<Branch type="RandomSelect"><CastRanges><CastRange>Enemy</CastRange></CastRanges><Contents>' + talk('Material/??Selected', '#i').replace('<Talk ', '<Talk name="○" ') + '</Contents></Branch>', number='5') + '</Events></Battle>'
    cast = '<CastCard scaledimage="True"><Property><Id>1</Id><Name>Enemy</Name><Level>1</Level><Life max="50">50</Life>' + LAYERS + '</Property></CastCard>'
    with ZipFile(path, 'w') as z:
        for name, data in {'Summary.xml': SUMMARY.format(scaled='True'), 'Area/01.xml': area,
                           'Battle/01.xml': battle, 'CastCard/01.xml': cast,
                           'Material/one.bmp': BASE, 'Material/two.bmp': SECOND,
                           'Material/one.x2.bmp': HIGH, 'Material/one.x4.bmp': HIGH4,
                           'Material/override.bmp': bmp(2,b'\x11\x22\x33')}.items(): z.writestr(name, data)
    ready, = engine_requests(dict(command='start',path=str(path),member_levels=[8]))
    message = ready
    assert 'result' in ready and 'result' in message, (ready, message)
    layers = ready['result']['battle']['enemies'][0]['image_layers']
    assert len(layers) == 2 and layers[0]['path'] == 'Material/override.bmp' and layers[1]['pc_number'] == 1, layers
    assert_art(message['result'], 'Material/??Selected')
    assert message['result']['speaker_enemy_id'] == 0


if __name__ == '__main__':
    with TemporaryDirectory() as d:
        check(Path(d))
        check_enemy(Path(d))
    print('WSN dynamic layered art and PCNumber passed')
