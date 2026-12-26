"""General archive playback: original revisions, member identity, independent saves and material ownership."""
import hashlib
import io
import json
import os
import sys
import tempfile
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile

from coupon_roundtrip import next_message, write_summary, write_next_area, write_classic_area
from dialogue import message
from owned_materials import CARD, BEAST, IMAGE, MATERIAL, BEAST_AUDIO, create
from scenario_import import zip_fixture, cab_fixture, lzh_fixture
from script_wait import Client


def inn(path):
    path.write_text(json.dumps(dict(format='reiwa-cardwirth-inn', version=7, name='Verifier',
        party=dict(name='Party', money=0, backpack=[], members=[dict(name='Hero', coupons={}, level=3,
            aptitudes=dict(physical=[8]*6,mental=[0]*5),source_profile=dict(portraits=[]))]),
        adventurers=[], gossips=[], completion_stamps=[], last_adventurer_id=0)), encoding='utf8')


def ref(path, member):
    return dict(path=str(path), archive_member=member, archive_revision=hashlib.sha256(path.read_bytes()).hexdigest())


def workout(path, member, expected, save, format):
    reference=ref(path,member); before=path.read_bytes(); inn(save)
    with Client() as c:
        opened=c.result('start',**reference,inn_path=str(save))
        assert opened['message']==expected,opened
        assert opened['archive_member']==member and opened['scenario_path']==str(path),opened
        assert opened['archive_revision']==reference['archive_revision']
        c.result('suspend')
    saved=save.read_bytes(); checkpoint=json.loads(saved)['next_checkpoint']
    assert checkpoint['archive_member']==member and checkpoint['archive_revision']==reference['archive_revision'],checkpoint
    assert checkpoint.get('path',checkpoint.get('summary'))==str(path),checkpoint
    assert b'.reiwa-import-' not in saved
    # A changed archive must fail closed; even changing an unrelated entry is
    # a new version, and the checkpoint remains intact.
    path.write_bytes(before+b'new version')
    with Client() as c:
        denied=c.send('resume',inn_path=str(save));assert 'error' in denied,denied
    assert save.read_bytes()==saved
    path.write_bytes(before)
    with Client() as c:
        resumed=c.result('resume',inn_path=str(save))
        assert resumed['message']==expected and resumed['scenario_path']==str(path),resumed
        assert resumed['archive_member']==member and resumed['archive_revision']==reference['archive_revision']
        assert resumed['scenario_format']==format
    assert path.read_bytes()==before


def main(root):
    classic=root/'Classic'; next_dir=root/'NEXT'
    write_summary(classic,40000,'Classic poster'); write_classic_area(classic,message('', 'Classic opened'))
    write_summary(next_dir,70000,'NEXT poster'); write_next_area(next_dir,next_message('NEXT opened'))
    nested=io.BytesIO()
    with ZipFile(nested,'w') as z:
        z.writestr('Native/Summary.xml','<Summary dataVersion="4"><Property><Name>Nested</Name><StartAreaId>1</StartAreaId></Property></Summary>')
        z.writestr('Native/Area/1.xml','<Area><Property><Id>1</Id></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><Talk type="Message"><Text>Nested opened</Text></Talk></Contents></Event></Events></Area>')
        z.writestr('Native/README.txt','nested document')
    bundle=root/'collection.zip'
    members={f'Classic/{file.name}':file.read_bytes() for file in classic.iterdir()}
    members.update({f'NEXT/{file.name}':file.read_bytes() for file in next_dir.iterdir()})
    members.update({'Classic/readme.txt':'説明'.encode('cp932'),'README.txt':'outside document',
        'Native.wsn':nested.getvalue(),
        'Wsn/Summary.xml':'<Summary dataVersion="4"><Property><Name>WSN owner</Name><Author>Verifier</Author><ImagePath>Image.bmp</ImagePath><StartAreaId>1</StartAreaId></Property></Summary>',
        'Wsn/Area/1.xml':'<Area><Property><Id>1</Id></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine><Get type="Item" id="1" targets="Selected"/><Talk type="Message"><Text>WSN opened</Text></Talk><End complete="True"/></ContentsLine></Contents></Event></Events></Area>',
        'Wsn/ItemCard/1.xml':CARD,'Wsn/BeastCard/7.xml':BEAST,'Wsn/Image.bmp':IMAGE,'Wsn/Unique.wav':MATERIAL,'Wsn/Beast.wav':BEAST_AUDIO,
        'Wsn/readme.txt':'WSN readme','Image.bmp':b'wrong image'})
    zip_fixture(bundle,members)
    with Client() as c:
        for member, expected in [('Classic/Summary.wsm','説明'),('Wsn/Summary.xml','WSN readme'),('Native.wsn','nested document')]:
            reference=ref(bundle,member); docs=c.result('scenario_documents',**reference)['documents']
            assert len(docs)==1,docs
            assert c.result('scenario_document',**reference,document=docs[0])['text']==expected
            assert 'error' in c.send('scenario_document',**reference,document='../README.txt')
        assert bytes(c.result('scenario_image',**ref(bundle,'Wsn/Summary.xml'))['image'])==IMAGE
        save=root/'owned.json';inn(save)
        v=c.result('start',**ref(bundle,'Wsn/Summary.xml'),inn_path=str(save));assert v['message']=='WSN opened',v
        assert bytes(c.result('scenario_material',path='Image.bmp')['image'])==IMAGE
        c.result('suspend')
    assert b'.reiwa-import-' not in save.read_bytes(),save.read_text('utf8')
    with Client() as c:
        v=c.result('resume',inn_path=str(save));assert v['message']=='WSN opened',v
        v=c.result('choose',id=0);assert v['finished'] and v['inn_saved'],v
    assert b'.reiwa-import-' not in save.read_bytes()
    owned=json.loads(save.read_text('utf8'))['party']['members'][0]['items'][0]['wsn']
    assert bytes(owned['image'])==IMAGE and bytes(owned['materials']['files']['Beast.wav'])==BEAST_AUDIO
    for idx,(member,expected,fmt) in enumerate([('Classic/Summary.wsm','Classic opened','Classic'),('NEXT/Summary.wsm','NEXT opened','NEXT'),('Native.wsn','Nested opened','WSN')]):
        workout(bundle,member,expected,root/f'save{idx}.json',fmt)
    # The ZIP detail path does not decode unrelated assets. A corrupt unused
    # entry cannot expose bytes or start an adventure: full validation happens
    # on mount rather than every browse operation.
    partial=root/'partial.zip'
    with ZipFile(partial,'w') as z:
        z.writestr('Classic/Summary.wsm',members['Classic/Summary.wsm'])
        z.writestr('Classic/Area1.wid',members['Classic/Area1.wid'])
        z.writestr('Classic/readme.txt','safe document')
        z.writestr('Classic/unrelated.bin',b'UNIQUE-CRC-PAYLOAD')
    partial.write_bytes(partial.read_bytes().replace(b'UNIQUE-CRC-PAYLOAD',b'UNIQUE-CRC-PAYLOAZ'))
    with Client() as c:
        reference=ref(partial,'Classic/Summary.wsm')
        assert c.result('scenario_document',**reference,document='readme.txt')['text']=='safe document'
        assert c.result('scenario_image',**reference)['image']==[]
        assert 'error' in c.send('start',**reference,member_levels=[3])
    # A malformed sibling poster or nested WSN must not prevent valid work
    # from the same safe outer archive starting. Selecting the corrupt member
    # still fails closed.
    mixed=root/'mixed-invalid.zip'
    zip_fixture(mixed,{'Classic/Summary.wsm':members['Classic/Summary.wsm'],
        'Classic/Area1.wid':members['Classic/Area1.wid'],'bad/Summary.xml':'invalid','bad.wsn':b'not zip'})
    with Client() as c:
        v=c.result('start',**ref(mixed,'Classic/Summary.wsm'),member_levels=[3])
        assert v['message']=='Classic opened',v
        assert 'error' in c.send('start',**ref(mixed,'bad/Summary.xml'),member_levels=[3])
        assert 'error' in c.send('start',**ref(mixed,'bad.wsn'),member_levels=[3])
    # Abrupt process exit releases the stage lease. The next mount reclaims
    # only the crashed process's dedicated stage, never an actively used one.
    suffix=f'-{os.getuid()}' if sys.platform in ('linux','darwin') else ''
    runtime=Path(tempfile.gettempdir())/('CardWirthRE-archive-runtime-v1'+suffix)
    with Client() as c:
        c.result('start',**ref(bundle,'Classic/Summary.wsm'),member_levels=[3])
        orphans=list(runtime.glob(f'.reiwa-import-{c.proc.pid}-*.partial'))
        assert orphans, runtime
        c.proc.kill();c.proc.wait(timeout=8)
    with Client() as c:
        c.result('start',**ref(bundle,'Classic/Summary.wsm'),member_levels=[3])
        assert all(not p.exists() for p in orphans),orphans
    # Loose WSN documents are inside their own wrapping folder.
    native=root/'own.wsn';native.write_bytes(nested.getvalue());(root/'README.txt').write_text('wrong')
    with Client() as c:
        assert c.result('scenario_documents',path=str(native))['documents']==['README.txt']
        assert c.result('scenario_document',path=str(native),document='README.txt')['text']=='nested document'
    # Acquired linked BeastCard and material work without either the stage or
    # the source archive itself, in a different scenario.
    bundle.unlink(); foreign=root/'foreign.wsn';create(foreign,'Other')
    with Client() as c:
        c.result('start',path=str(foreign),inn_path=str(save))
        v=c.result('use_item',member_slot=0,item_index=0);assert v['message']=='Source prompt' and bytes(v['portrait_image'])==IMAGE,v
    # Existing streaming decoders also mount general CAB and LZH/LHA directly.
    files={f'Package\\{file.name}':file.read_bytes() for file in classic.iterdir()}
    for ext, factory in [('cab',cab_fixture),('lzh',lzh_fixture),('lha',lzh_fixture)]:
        path=root/f'collection.{ext}';factory(path,files)
        workout(path,'Package/Summary.wsm','Classic opened',root/f'{ext}.json','Classic')
    print('archive runtime, documents, source validation, resume, owned materials: OK')


if __name__=='__main__':
    with TemporaryDirectory(prefix='reiwa-archive-runtime-') as directory:
        main(Path(directory).resolve())
