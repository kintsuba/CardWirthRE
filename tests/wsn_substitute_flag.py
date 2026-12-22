"""WSN Substitute/Flag in area, battle, local and foreign-card scope."""
import json
import tempfile
from pathlib import Path
from zipfile import ZipFile

from engine_test_client import engine_requests


def flag(name, value, label, *, local=False):
    init = ' initialize="EventExit"' if local else ''
    return (f'<Flag default="{str(value)}"{init}><Name>{name}</Name>'
            f'<True>{label}+</True><False>{label}-</False></Flag>')


def substitute(source, target):
    return f'<Substitute type="Flag" from="{source}" to="{target}"/>'


def message(text):
    return f'<Talk type="Message"><Text>{text}</Text></Talk>'


def event(content, number='1'):
    return (f'<Event><Ignitions><Number>{number}</Number></Ignitions>'
            f'<Contents><ContentsLine>{content}</ContentsLine></Contents></Event>')


def menu(name, content):
    return f'<MenuCard><Property><Name>{name}</Name></Property><Events>{event(content)}</Events></MenuCard>'


def scenario(path, title, menus, opening='', extra=None):
    flags = ''.join((flag('source', False, 'Gsource'), flag('target', True, 'Gtarget'),
                     flag('??Random', False, 'literal'), flag('other', True, 'other')))
    summary = (f'<Summary dataVersion="4" wsnversion="4"><Property><Name>{title}</Name>'
               f'<Author>test</Author><StartAreaId>1</StartAreaId></Property><Flags>{flags}</Flags></Summary>')
    area = (f'<Area><Property><Id>1</Id><Name>検証室</Name></Property>'
            f'<Events>{event(opening) if opening else ""}</Events><MenuCards>{menus}</MenuCards></Area>')
    with ZipFile(path, 'w') as archive:
        for name, xml in {'Summary.xml': summary, 'Area/01.xml': area, **(extra or {})}.items():
            archive.writestr(name, xml)


def make_inn(path):
    path.write_text(json.dumps(dict(format='reiwa-cardwirth-inn', version=7,
        party=dict(money=0, backpack=[], members=[dict(name='試験者', level=8, coupons={})]))), encoding='utf-8')


def requests(*args):
    replies = engine_requests(*args)
    assert all('result' in r for r in replies), replies
    return [r['result'] for r in replies]


def check(root):
    inn = root / 'inn.json'
    make_inn(inn)
    path = root / 'flags.wsn'
    # Literal source false and missing source/target; exact literal ??Random
    # wins over random pseudo-name, while a differently cased missing name rolls.
    opening = (substitute('source', 'target') + substitute('undefined', 'target')
               + substitute('other', 'undefined') + substitute('??Random', 'other')
               + message('%source%/%target%/%other%/%undefined%')
               + substitute('??rAnDoM', 'target') + message('%target%'))
    battle = ('<Battle><Property><Id>1</Id><Name>検証戦闘</Name></Property>'
              '<EnemyCards><EnemyCard><Property><Id>1</Id></Property></EnemyCard></EnemyCards><Events>'
              + event('<Set type="Flag" flag="source" value="True"/>' + substitute('source', 'target')
                      + substitute('undefined', 'target') + message('%target%'), '5') + '</Events></Battle>')
    enemy = ('<CastCard><Property><Id>1</Id><Name>敵</Name><Level>1</Level><Life max="100">100</Life>'
             '<Status><Bind duration="10"/></Status></Property></CastCard>')
    scenario(path, 'フラグ', menu('戦闘', '<Start type="Battle" id="1"/>'), opening,
             {'Battle/01.xml': battle, 'CastCard/01.xml': enemy})
    choose = dict(command='choose', id=0)
    result = requests(dict(command='start', path=str(path), inn_path=str(inn)), choose, choose, dict(command='click', id=0))
    assert result[0]['message'] == 'Gsource-/Gtarget-/other-/%undefined%', result[0]
    assert result[1]['message'] in ('Gtarget+', 'Gtarget-'), result[1]
    assert result[-1]['phase'] == 'message' and result[-1]['message'] == 'Gtarget+', result[-1]

    # Same-name card-local flags override global. Foreign card still sees its
    # locals, but reads/writes to the new scenario's same-name flags must be ignored.
    donor, host, inn = root / 'donor.wsn', root / 'host.wsn', root / 'owned.json'
    make_inn(inn)
    local = flag('source', True, 'Lsource', local=True) + flag('local', False, 'Ltarget', local=True)
    card = ('<ItemCard><Property><Id>1</Id><Name>観測札</Name><Target>None</Target><UseLimit max="10">10</UseLimit>'
            '</Property><Motions><Motion type="NoEffect"/></Motions><Flags>' + local + '</Flags><Events>'
            + event(substitute('source', 'local') + substitute('undefined', 'local')
                    + substitute('source', 'target') + message('%source%/%local%/%target%'), '') + '</Events></ItemCard>')
    scenario(donor, '提供元', menu('カード取得', '<Get type="Item" id="1" targets="Selected"/>')
             + menu('帰宿', '<End complete="True"/>'), extra={'ItemCard/01.xml': card})
    scenario(host, '別作品', menu('現在のフラグ', message('%source%/%target%')),
             opening='<Set type="Flag" flag="target" value="False"/>')
    use = dict(command='use_item', member_slot=0, item_index=0)
    start = dict(command='start', path=str(donor), inn_path=str(inn))
    own = requests(start, dict(command='click', id=0), use, choose, dict(command='click', id=1))
    assert own[2]['message'] == 'Lsource+/Ltarget+/Gtarget+', own[2]
    assert own[-1]['finished'] and own[-1]['inn_saved'], own[-1]
    foreign = requests(dict(start, path=str(host)), use, choose, dict(command='click', id=0))
    assert foreign[1]['message'] == 'Lsource+/Ltarget+/%target%', foreign[1]
    assert foreign[-1]['message'] == 'Gsource-/Gtarget-', foreign[-1]


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as directory:
        check(Path(directory))
    print('WSN flag substitution in area, battle, owned and foreign cards passed')
