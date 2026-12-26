"""7z importer tests. Fixture builder uses Python stdlib, not 7-Zip."""
import io
import lzma
import os
from pathlib import Path
import struct
from tempfile import TemporaryDirectory
import zipfile
import zlib
from scenario_import import (
    inspect, install, result, check_loaded, write_summary, write_classic_area,
    write_next_area, message, next_message,
)


def uint(value):
    """7z unsigned variable-length integer."""
    for n in range(8):
        if value < 1 << (7 * (n + 1)):
            prefix = (0xff << (8 - n)) & 0xff
            return bytes([prefix | (value >> (8 * n))]) + (
                value & ((1 << (8 * n)) - 1)
            ).to_bytes(n, 'little')
    return b'\xff' + value.to_bytes(8, 'little')


def bits(flags):
    output = bytearray((len(flags) + 7) // 8)
    for i, flag in enumerate(flags):
        if flag:
            output[i // 8] |= 0x80 >> (i % 8)
    return bytes(output)


def crc(data):
    return struct.pack('<I', zlib.crc32(data))


def streams(blocks, method, offset=0, *, dict_size=1 << 20, oversized=False):
    packed = []
    if method == 'copy':
        coder = b'\x01\x00'
        compress = lambda data: data
    elif method == 'lzma':
        coder = b'\x23\x03\x01\x01\x05\x5d' + struct.pack('<I', dict_size)
        compress = lambda data: lzma.compress(data, format=lzma.FORMAT_RAW,
                     filters=[dict(id=lzma.FILTER_LZMA1, dict_size=1 << 20)])
    elif method == 'lzma2':
        # 1MiB dictionary = 16; 40 encodes 0xffffffff and must be rejected.
        prop = 40 if dict_size > 128 << 20 else 16
        coder = bytes([0x21, 0x21, 0x01, prop])
        compress = lambda data: lzma.compress(data, format=lzma.FORMAT_RAW,
                     filters=[dict(id=lzma.FILTER_LZMA2, dict_size=1 << 20)])
    else:
        raise ValueError(method)
    whole = [b''.join(b) for b in blocks]
    packed = [compress(d) for d in whole]
    header = b'\x06' + uint(offset) + uint(len(blocks)) + b'\x09'
    header += b''.join(uint(len(p)) for p in packed)
    header += b'\x0a\x01' + b''.join(crc(p) for p in packed) + b'\x00'
    header += b'\x07\x0b' + uint(len(blocks)) + b'\x00'
    header += (b'\x01' + coder) * len(blocks) + b'\x0c'
    header += b''.join(uint((129 << 20) if oversized else len(d)) for d in whole)
    header += b'\x0a\x01' + b''.join(crc(d) for d in whole) + b'\x00'
    header += b'\x08\x0d' + b''.join(uint(len(b)) for b in blocks) + b'\x09'
    header += b''.join(uint(len(d)) for block in blocks for d in block[:-1])
    header += b'\x0a\x01' + b''.join(crc(d) for block in blocks if len(block) > 1 for d in block)
    header += b'\x00\x00'
    return b''.join(packed), header


def fixture(path, entries, method='lzma2', solid=True, encoded=True, *,
            extra_attributes=None, anti=False, dict_size=1 << 20, oversized=False):
    data = [b for _, b in entries if b]
    blocks = [data] if solid else [[item] for item in data]
    payload, header = streams(blocks, method, dict_size=dict_size, oversized=oversized)
    header = b'\x01\x04' + header + b'\x05' + uint(len(entries))
    empty = [not b for _, b in entries]
    emit_property = lambda tag, data: bytes([tag]) + uint(len(data)) + data
    if any(empty):
        header += emit_property(14, bits(empty))
        header += emit_property(15, bits([b is not None for _, b in entries if not b]))
        if anti:
            header += emit_property(16, b'\x80')
    names = b'\x00' + b''.join((name + '\0').encode('utf-16-le') for name, _ in entries)
    header += emit_property(17, names)
    if extra_attributes is not None:
        header += emit_property(21, b'\x01\x00' + b''.join(
            struct.pack('<I', extra_attributes.get(name, 0)) for name, _ in entries
        ))
    header += b'\x00\x00'
    if encoded:
        compressed, encoded_info = streams([[header]], 'lzma2', len(payload))
        payload += compressed
        header = b'\x17' + encoded_info
    start = struct.pack('<QQ', len(payload), len(header)) + crc(header)
    path.write_bytes(b'7z\xbc\xaf\x27\x1c\x00\x04' + crc(start) + start + payload + header)


def run(root):
    classic = root / 'classic'
    other = root / 'next'
    write_summary(classic, 40000, 'Classic import')
    write_classic_area(classic, message('', 'Classic imported'))
    write_summary(other, 70000, 'NEXT import')
    write_next_area(other, next_message('NEXT imported'))
    native = io.BytesIO()
    with zipfile.ZipFile(native, 'w', compression=zipfile.ZIP_DEFLATED) as z:
        z.writestr('Summary.xml', '<Summary dataVersion="4"><Property><Name>Native WSN</Name><StartAreaId>1</StartAreaId></Property></Summary>')
        z.writestr('Area/Area1.xml', '<Area><Property><Id>1</Id></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><Talk type="Message"><Text>Native played</Text></Talk></Contents></Event></Events></Area>')
    entries = [('包/古典/' + f.name, f.read_bytes()) for f in classic.iterdir()]
    entries += [('包/NEXT/' + f.name, f.read_bytes()) for f in other.iterdir()]
    entries += [('包/古典/音.txt', b'Japanese material'), ('包/古典/empty.txt', b''),
                ('包/古典/empty', None), ('包/Native.wsn', native.getvalue())]
    library = root / 'library'
    library.mkdir()
    expected = {'Classic': 'Classic imported', 'NEXT': 'NEXT imported', 'WSN': 'Native played'}
    for method in ('copy', 'lzma', 'lzma2'):
        for solid in (True, False):
            for encoded in (True, False):
                path = root / f'{method}-{solid}-{encoded}.7z'
                fixture(path, entries, method, solid, encoded)
                before = path.read_bytes()
                preview = result(inspect(path))
                assert preview['source_kind'] == '7z', preview
                assert sorted(e['format'] for e in preview['scenarios']) == sorted(expected), preview
                response = result(install(path, library, preview['source_revision']))
                for e in response['scenarios']:
                    check_loaded(e, expected[e['format']])
                    if e['format'] == 'Classic':
                        parent = Path(e['path']).parent
                        assert (parent / '音.txt').read_bytes() == b'Japanese material'
                        assert (parent / 'empty.txt').read_bytes() == b''
                        assert (parent / 'empty').is_dir()
                    elif e['format'] == 'WSN':
                        assert Path(e['path']).read_bytes() == native.getvalue()
                assert path.read_bytes() == before
    baseline = set(library.iterdir())
    valid = root / 'valid.7z'
    fixture(valid, entries)
    prior = result(inspect(valid))['source_revision']
    fixture(valid, entries + [('extra.txt', b'new')])
    assert 'source_changed' in install(valid, library, prior)['error_code']

    bad = []
    def invalid(name, contents=entries, **kwargs):
        path = root / (name + '.7z')
        fixture(path, contents, **kwargs)
        bad.append(path)
        return path
    invalid('escape', entries + [('../evil.txt', b'x')])
    invalid('absolute', entries + [('C:/evil.txt', b'x')])
    invalid('collision', entries + [('包/古典/summary.WSM', b'x')])
    invalid('reserved', entries + [('NUL.txt', b'x')])
    invalid('symlink', entries, extra_attributes={'包/古典/音.txt': 0o120777 << 16})
    invalid('reparse', entries, extra_attributes={'包/古典/音.txt': 0x400})
    invalid('anti', entries, anti=True)
    invalid('oversized-dictionary', entries, dict_size=0xffffffff)
    invalid('oversized-lzma-dictionary', entries, method='lzma', dict_size=0xffffffff)
    invalid('overstated-size', entries, oversized=True)
    corrupt = invalid('corrupt')
    data = bytearray(corrupt.read_bytes())
    data[32] ^= 1
    corrupt.write_bytes(data)
    truncated = invalid('truncated')
    truncated.write_bytes(truncated.read_bytes()[:-3])
    corrupt_header = invalid('corrupt-header')
    data = bytearray(corrupt_header.read_bytes())
    data[-1] ^= 1
    corrupt_header.write_bytes(data)
    def hostile_header(name, header):
        path = root / (name + '.7z')
        start = struct.pack('<QQ', 0, len(header)) + crc(header)
        path.write_bytes(b'7z\xbc\xaf\x27\x1c\x00\x04' + crc(start) + start + header)
        bad.append(path)
    hostile_header('huge-file-count', b'\x01\x05' + uint(1 << 63) + b'\x00\x00')
    hostile_header('huge-pack-count', b'\x01\x04\x06\x00' + uint(1 << 63) + b'\x00')
    for path in bad:
        assert 'error' in inspect(path), path
        assert 'error' in install(path, library, '0' * 64), path
        assert set(library.iterdir()) == baseline, path
        assert not (root / 'evil.txt').exists(), path
        assert not any(p.name.endswith('.partial') for p in library.iterdir()), path


if __name__ == '__main__':
    # The RE process does not need 7-Zip installed or on PATH.
    os.environ['PATH'] = os.defpath
    with TemporaryDirectory() as folder:
        run(Path(folder).resolve())
    print('7z Copy/LZMA/LZMA2, solid/non-solid, encoded/plain header, Japanese paths,'
          ' Classic/NEXT/WSN, integrity and unsafe archive rejection passed')
