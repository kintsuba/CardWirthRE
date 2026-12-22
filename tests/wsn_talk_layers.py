"""Ordinary and dynamic WSN portrait layers, including a resumed message."""
import json
from pathlib import Path
import tempfile
from zipfile import ZipFile

from engine_test_client import engine_requests
from wsn_scenario import ART, SUMMARY


def check(root):
    overlay = ART[:-4] + bytes([10, 20, 30, 0])
    mark = ART[:-4] + bytes([40, 50, 60, 0])
    layered = '<Talk type="Message" path="Material/??Random"><ImagePaths>' \
              '<ImagePath>Material/??Card</ImagePath><ImagePath>Material/overlay.bmp</ImagePath>' \
              '<ImagePath positiontype="Center">Material/mark.bmp</ImagePath></ImagePaths>' \
              '<Text>#i の表情</Text></Talk>'
    card_msg = '<Talk type="Message"><ImagePaths><ImagePath>Material/??Card</ImagePath>' \
               '<ImagePath>Material/overlay.bmp</ImagePath><ImagePath>Material/??Selected</ImagePath>' \
               '</ImagePaths><Text>#i / #c 使用</Text></Talk>'
    content = '<Get type="Item" id="1" targets="Selected"/>' + layered
    area = '<Area><Property><Id>7</Id><Name>検証</Name></Property><Events><Event><Ignitions><Number>1</Number>' \
           '</Ignitions><Contents><ContentsLine>' + content + '</ContentsLine></Contents></Event></Events>' \
           '<MenuCards><MenuCard><Property><Name>終了</Name></Property><Events><Event><Ignitions><Number>1</Number>' \
           '</Ignitions><Contents><End complete="True"/></Contents></Event></Events></MenuCard></MenuCards></Area>'
    card = '<ItemCard><Property><Id>1</Id><Name>持ち物</Name><ImagePath>Material/card.bmp</ImagePath>' \
           '<Target>None</Target><UseLimit max="10">10</UseLimit></Property><Motions><Motion type="NoEffect"/>' \
           '</Motions><Events><Event><Contents>' + card_msg + '</Contents></Event></Events></ItemCard>'
    path = root / 'layers.wsn'
    with ZipFile(path, 'w') as archive:
        for name, data in {'Summary.xml': SUMMARY, 'Area/01.xml': area, 'ItemCard/01.xml': card,
                           'Material/card.bmp': ART, 'Material/overlay.bmp': overlay,
                           'Material/mark.bmp': mark}.items():
            archive.writestr(name, data)
    inn = root / 'inn.json'
    names = ['甲', '乙']
    inn.write_text(json.dumps(dict(format='reiwa-cardwirth-inn', version=7,
        party=dict(money=0, members=[dict(name=name, level=8, coupons={}) for name in names], backpack=[]))),
        encoding='utf-8')
    start = dict(command='start', path=str(path), inn_path=str(inn))
    first, suspended = engine_requests(start, dict(command='suspend'))
    assert 'result' in suspended, suspended
    first = first['result']; layers = first['portrait_layers']
    assert len(layers) == 3, first  # missing ??Card doesn't suppress other valid talkers
    assert layers[0]['pc_number'] == first['speaker_slot'] + 1
    assert layers[0]['base_card_type'] == 'large'
    assert ''.join(span['text'] for span in first['spans']) == names[first['speaker_slot']] + ' の表情'
    assert [bytes(layer['image']) for layer in layers[1:]] == [overlay, mark]
    assert layers[2]['position'] == 'center'
    slot = next(i for i, member in enumerate(first['members']) if member.get('items'))
    # Resume and use an equipped card; runtime events use a separate interpreter.
    resumed, area, used = engine_requests(dict(command='resume', inn_path=str(inn)),
        dict(command='choose', id=0), dict(command='use_item', member_slot=slot, item_index=0))
    assert resumed['result']['portrait_layers'] == layers, resumed
    used = used['result']; layers = used['portrait_layers']
    assert [layer['path'] for layer in layers] == ['Material/??Card', 'Material/overlay.bmp', 'Material/??Selected']
    assert bytes(layers[0]['image']) == ART and bytes(layers[1]['image']) == overlay
    assert layers[2]['pc_number'] == slot + 1
    assert used['speaker_card_name'] == '持ち物'
    assert ''.join(span['text'] for span in used['spans']) == '持ち物 / 持ち物 使用'


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as directory:
        check(Path(directory))
    print('WSN ordered message portraits passed')
