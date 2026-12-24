"""Single-skin staged import with no overwrite or source mutation."""
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile,ZipInfo
import os,json,stat
from engine_test_client import engine_requests

SKIN='<Skin dataVersion="11"><Property><Name>Imported</Name><Type>Modern</Type></Property></Skin>'
def run(root):
    installed=root/'Skin';os.environ['CARDWIRTH_SKIN_ROOT']=str(installed)
    def request(name,path,**kw):return engine_requests(dict(command=name,path=str(path),**kw))[0]
    def inspect(path):return request('inspect_skin_import',path)
    def install(path,revision):return request('import_skin',path,source_revision=revision)
    folder=root/'Folder';folder.mkdir();(folder/'Skin.xml').write_text(SKIN,encoding='utf8');(folder/'readme.txt').write_text('credit',encoding='utf8')
    preview=inspect(folder)['result'];assert not installed.exists(),preview
    (folder/'readme.txt').write_text('changed',encoding='utf8')
    assert 'error' in install(folder,preview['source_revision']);assert not (installed/'Folder').exists()
    before={p.name:p.read_bytes() for p in folder.iterdir()}
    preview=inspect(folder/'Skin.xml')['result'];assert preview['skin_id']=='Folder',preview
    success=install(folder,preview['source_revision'])['result'];assert os.path.samefile(success['installed_path'],installed/'Folder')
    assert {p.name:p.read_bytes() for p in (installed/'Folder').iterdir()}==before=={p.name:p.read_bytes() for p in folder.iterdir()}
    assert 'error' in install(folder,preview['source_revision'])
    def pack(name,entries):
        path=root/(name+'.zip')
        with ZipFile(path,'w') as z:
            for key,value in entries:z.writestr(key,value)
        return path
    direct=pack('Direct',[('Skin.xml',SKIN),('Resource/Image/Card/test.png',b'example')]);info=inspect(direct)['result'];assert info['skin_id']=='Direct';assert 'result' in install(direct,info['source_revision'])
    nested=pack('Package',[('Nested/Skin.xml',SKIN),('Nested/README.txt','credit')]);info=inspect(nested)['result'];assert info['skin_id']=='Nested';assert 'result' in install(nested,info['source_revision'])
    bad_cases=[('traversal',[('Skin.xml',SKIN),('../escaped.txt','bad')]),('reserved',[('Skin.xml',SKIN),('CON.txt','bad')]),('ads',[('Skin.xml',SKIN),('file:stream.txt','bad')]),('casecollision',[('Skin.xml',SKIN),('skin.XML',SKIN)]),('multi',[('A/Skin.xml',SKIN),('B/Skin.xml',SKIN)]),('outside',[('A/Skin.xml',SKIN),('README.txt','credit')]),('exe',[('Skin.xml',SKIN),('bad.exe','bad')]),('unsupported',[('Skin.xml',SKIN.replace('11','99'))]),('base',[('SkinBase/Skin.xml',SKIN)])]
    symlink=ZipInfo('link');symlink.create_system=3;symlink.external_attr=(stat.S_IFLNK|0o777)<<16
    bad_cases.append(('symlink',[('Skin.xml',SKIN),(symlink,'../elsewhere')]))
    for name,entries in bad_cases:
        item=pack(name,entries);assert 'error' in inspect(item),(name,inspect(item));assert not (root/'escaped.txt').exists()
    duplicate=pack('duplicate',[('folder/Skin.xml',SKIN)]);info=inspect(duplicate)['result'];assert 'error' in install(duplicate,info['source_revision'])
    broken=pack('broken',[('Skin.xml',SKIN),('Resource/Xml/ActionCard/01.xml','<ActionCard/>')]);assert 'error' in inspect(broken)
    listed=engine_requests(dict(command='skin_list'))[0]['result'];assert {x['id'] for x in listed['skins']}=={'Classic','Folder','Direct','Nested'},listed
    assert not any(x.name.startswith('.reiwa-import-') for x in installed.iterdir())
    print('skin import folder/ZIP, source revision, no overwrite, path safety, ambiguity, validation passed')
if __name__=='__main__':
    with TemporaryDirectory() as tmp:run(Path(tmp))
