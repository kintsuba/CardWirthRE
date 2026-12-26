//! A bounded reader for the initial 7z scenario-import subset (Copy, LZMA,
//! LZMA2, one coder per block). The container grammar is documented in
//! https://github.com/ip7z/7zip/blob/main/DOC/7zFormat.txt.
//! We deliberately do not use an unrestricted archive parser: even compressed
//! headers, coder properties, and all counts are attacker-controlled.
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};

type Result<T> = std::result::Result<T, String>;
const SIGNATURE: &[u8] = b"7z\xbc\xaf\x27\x1c";
const START: u64 = 32;
const HEADER_LIMIT: usize = 16 * 1024 * 1024;
const DICTIONARY_LIMIT: u32 = 128 * 1024 * 1024;
use crate::scenario_import::{ARCHIVE_LIMIT, ENTRY_LIMIT, EXPANDED_LIMIT, FILE_LIMIT};

const END: u8 = 0;
const HEADER: u8 = 1;
const ARCHIVE_PROPERTIES: u8 = 2;
const MAIN_STREAMS: u8 = 4;
const FILES: u8 = 5;
const PACK_INFO: u8 = 6;
const UNPACK_INFO: u8 = 7;
const SUBSTREAM_INFO: u8 = 8;
const SIZE: u8 = 9;
const CRC: u8 = 10;
const FOLDER: u8 = 11;
const CODER_SIZE: u8 = 12;
const STREAM_COUNT: u8 = 13;
const EMPTY_STREAM: u8 = 14;
const EMPTY_FILE: u8 = 15;
const ANTI: u8 = 16;
const NAME: u8 = 17;
const CTIME: u8 = 18;
const ATIME: u8 = 19;
const MTIME: u8 = 20;
const ATTRIBUTES: u8 = 21;
const ENCODED_HEADER: u8 = 23;
const DUMMY: u8 = 25;

fn invalid(detail: &str) -> String {
    format!("invalid 7z archive: {detail}")
}
fn io_error(e: io::Error) -> String {
    format!("invalid 7z archive: {e}")
}
fn unsupported(detail: &str) -> String {
    format!("7z archive uses an unsupported compression or container feature: {detail}")
}

struct Header<'a>(&'a [u8]);

impl<'a> Header<'a> {
    fn take(&mut self, size: usize) -> Result<&'a [u8]> {
        if size > self.0.len() {
            return Err(invalid("truncated header"));
        }
        let (part, rest) = self.0.split_at(size);
        self.0 = rest;
        Ok(part)
    }
    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn le32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn number(&mut self) -> Result<u64> {
        let first = self.byte()? as u64;
        let mut result = 0;
        let mut mask = 0x80;
        for i in 0..8 {
            if first & mask == 0 {
                return Ok(result | ((first & (mask - 1)) << (i * 8)));
            }
            result |= (self.byte()? as u64) << (i * 8);
            mask >>= 1;
        }
        Ok(result)
    }
    fn bounded(&mut self, limit: usize, detail: &str) -> Result<usize> {
        let value = self.number()?;
        if value > limit as u64 {
            return Err(invalid(detail));
        }
        Ok(value as usize)
    }
    fn expect(&mut self, tag: u8) -> Result<()> {
        if self.byte()? != tag {
            return Err(invalid("unexpected header property"));
        }
        Ok(())
    }
    fn complete(&self) -> Result<()> {
        if !self.0.is_empty() {
            return Err(invalid("unexpected trailing header bytes"));
        }
        Ok(())
    }
    fn flags(&mut self, count: usize) -> Result<Vec<bool>> {
        let bytes = self.take(count.div_ceil(8))?;
        Ok((0..count)
            .map(|n| bytes[n / 8] & (0x80 >> (n % 8)) != 0)
            .collect())
    }
    fn defined(&mut self, count: usize) -> Result<Vec<bool>> {
        match self.byte()? {
            0 => self.flags(count),
            1 => Ok(vec![true; count]),
            _ => Err(invalid("invalid definition flags")),
        }
    }
    fn crcs(&mut self, count: usize) -> Result<Vec<Option<u32>>> {
        self.defined(count)?
            .into_iter()
            .map(|defined| {
                if defined {
                    self.le32().map(Some)
                } else {
                    Ok(None)
                }
            })
            .collect()
    }
}

#[derive(Clone, Copy)]
enum Method {
    Copy,
    Lzma { properties: u8, dictionary: u32 },
    Lzma2 { dictionary: u32 },
}

impl Method {
    fn read(h: &mut Header<'_>) -> Result<Self> {
        // One input, one output, no filters or alternative methods in this subset.
        if h.number()? != 1 {
            return Err(unsupported("multiple coders"));
        }
        let flags = h.byte()?;
        if flags & 0xd0 != 0 || flags & 0x0f == 0 {
            return Err(unsupported("complex coder"));
        }
        let id = h.take(usize::from(flags & 0x0f))?;
        let props = if flags & 0x20 != 0 {
            let len = h.bounded(64, "coder properties exceed limit")?;
            h.take(len)?
        } else {
            &[]
        };
        let method = match (id, props) {
            ([0], []) => Self::Copy,
            ([3, 1, 1], [properties, a, b, c, d]) => {
                // lc/lp/pb encoded below 225. lc+lp <= 4 bounds model allocations
                // and is the normal 7-Zip restriction.
                let lc = properties % 9;
                let lp = (properties / 9) % 5;
                if *properties >= 225 || lc + lp > 4 {
                    return Err(invalid("invalid LZMA properties"));
                }
                Self::Lzma {
                    properties: *properties,
                    dictionary: u32::from_le_bytes([*a, *b, *c, *d]).max(4096),
                }
            }
            ([0x21], [property]) if *property <= 40 => {
                let dictionary = if *property == 40 {
                    u32::MAX
                } else {
                    (2u32 | u32::from(property & 1)) << (property / 2 + 11)
                };
                Self::Lzma2 { dictionary }
            }
            _ => return Err(unsupported("only Copy, LZMA and LZMA2 are supported")),
        };
        if let Self::Lzma { dictionary, .. } | Self::Lzma2 { dictionary } = method {
            if dictionary > DICTIONARY_LIMIT {
                return Err(invalid("decoder dictionary memory exceeds limit"));
            }
        }
        Ok(method)
    }

    fn decoder<'a>(self, input: impl Read + 'a, size: u64) -> Result<Box<dyn Read + 'a>> {
        Ok(match self {
            Self::Copy => Box::new(input),
            Self::Lzma {
                properties,
                dictionary,
            } => Box::new(
                lzma_rust2::LzmaReader::new_with_props(input, size, properties, dictionary, None)
                    .map_err(io_error)?,
            ),
            Self::Lzma2 { dictionary } => {
                Box::new(lzma_rust2::Lzma2Reader::new(input, dictionary, None))
            }
        })
    }
}

#[derive(Clone)]
struct Payload {
    size: u64,
    crc: Option<u32>,
}

struct Block {
    offset: u64,
    packed: Payload,
    method: Method,
    whole: Payload,
    files: Vec<Payload>,
}

fn streams(h: &mut Header<'_>, before: u64, unpack_limit: u64) -> Result<Vec<Block>> {
    let mut tag = h.byte()?;
    if tag == END {
        return Ok(Vec::new());
    }
    if tag != PACK_INFO {
        return Err(invalid("missing packed streams"));
    }
    let mut offset = START
        .checked_add(h.number()?)
        .ok_or_else(|| invalid("packed offset overflow"))?;
    let count = h.bounded(ENTRY_LIMIT, "too many packed streams")?;
    if count == 0 {
        return Err(invalid("empty packed streams"));
    }
    h.expect(SIZE)?;
    let mut packed = Vec::with_capacity(count);
    for _ in 0..count {
        let size = h.number()?;
        let end = offset
            .checked_add(size)
            .ok_or_else(|| invalid("packed range overflow"))?;
        if end > before {
            return Err(invalid("packed data overlaps the header or exceeds file"));
        }
        packed.push((offset, Payload { size, crc: None }));
        offset = end;
    }
    tag = h.byte()?;
    if tag == CRC {
        for ((_, stream), crc) in packed.iter_mut().zip(h.crcs(count)?) {
            stream.crc = crc;
        }
        tag = h.byte()?;
    }
    if tag != END {
        return Err(invalid("invalid PackInfo"));
    }
    h.expect(UNPACK_INFO)?;
    h.expect(FOLDER)?;
    let blocks = h.bounded(ENTRY_LIMIT, "too many compression blocks")?;
    if blocks != count || h.byte()? != 0 {
        return Err(unsupported("external or multiple packed streams"));
    }
    let methods: Vec<_> = (0..blocks)
        .map(|_| Method::read(h))
        .collect::<Result<_>>()?;
    h.expect(CODER_SIZE)?;
    let mut total = 0u64;
    let mut output = Vec::with_capacity(blocks);
    for ((offset, packed), method) in packed.into_iter().zip(methods) {
        let size = h.number()?;
        total = total
            .checked_add(size)
            .ok_or_else(|| invalid("expanded size overflow"))?;
        if total > unpack_limit {
            return Err(invalid("expanded size exceeds limit"));
        }
        if matches!(method, Method::Copy) && packed.size != size {
            return Err(invalid("uncompressed block size mismatch"));
        }
        output.push(Block {
            offset,
            packed,
            method,
            whole: Payload { size, crc: None },
            files: Vec::new(),
        });
    }
    tag = h.byte()?;
    if tag == CRC {
        for (block, crc) in output.iter_mut().zip(h.crcs(blocks)?) {
            block.whole.crc = crc;
        }
        tag = h.byte()?;
    }
    if tag != END {
        return Err(invalid("invalid UnpackInfo"));
    }

    tag = h.byte()?;
    if tag == SUBSTREAM_INFO {
        let mut counts = vec![1; blocks];
        tag = h.byte()?;
        if tag == STREAM_COUNT {
            let mut total = 0;
            for count in &mut counts {
                *count = h.bounded(ENTRY_LIMIT, "too many substreams")?;
                total += *count;
                if *count == 0 || total > ENTRY_LIMIT {
                    return Err(invalid("invalid substream count"));
                }
            }
            tag = h.byte()?;
        }
        for (block, &count) in output.iter_mut().zip(&counts) {
            let mut remaining = block.whole.size;
            if count > 1 && tag != SIZE {
                return Err(invalid("missing solid stream sizes"));
            }
            for _ in 1..count {
                let size = h.number()?;
                remaining = remaining
                    .checked_sub(size)
                    .ok_or_else(|| invalid("solid stream size mismatch"))?;
                block.files.push(Payload { size, crc: None });
            }
            block.files.push(Payload {
                size: remaining,
                crc: None,
            });
        }
        if tag == SIZE {
            tag = h.byte()?;
        }
        if tag == CRC {
            let num = output
                .iter()
                .map(|block| {
                    if block.files.len() == 1 && block.whole.crc.is_some() {
                        0
                    } else {
                        block.files.len()
                    }
                })
                .sum();
            let mut crcs = h.crcs(num)?.into_iter();
            for block in &mut output {
                if block.files.len() == 1 && block.whole.crc.is_some() {
                    block.files[0].crc = block.whole.crc;
                } else {
                    for file in &mut block.files {
                        file.crc = crcs
                            .next()
                            .ok_or_else(|| invalid("missing substream CRC"))?;
                    }
                }
            }
            tag = h.byte()?;
        }
        if tag != END {
            return Err(invalid("invalid SubStreamsInfo"));
        }
        tag = h.byte()?;
    } else {
        for block in &mut output {
            block.files.push(block.whole.clone());
        }
    }
    if tag != END {
        return Err(invalid("invalid StreamsInfo"));
    }
    Ok(output)
}

struct Entry {
    name: String,
    directory: bool,
    stream: bool,
}

fn files(h: &mut Header<'_>, expected_streams: usize) -> Result<Vec<Entry>> {
    let count = h.bounded(ENTRY_LIMIT, "too many files")?;
    if count == 0 {
        return Err(invalid("empty 7z archive"));
    }
    let mut names = None;
    let mut empty = vec![false; count];
    let mut empty_file = None;
    let mut attributes = vec![0u32; count];
    let mut seen = [false; 256];
    loop {
        let tag = h.byte()?;
        if tag == END {
            break;
        }
        if seen[tag as usize] && tag != DUMMY {
            return Err(invalid("duplicate file property"));
        }
        seen[tag as usize] = true;
        let len = h.bounded(HEADER_LIMIT, "file property exceeds limit")?;
        let mut prop = Header(h.take(len)?);
        match tag {
            EMPTY_STREAM => empty = prop.flags(count)?,
            EMPTY_FILE => {
                if !seen[EMPTY_STREAM as usize] {
                    return Err(invalid("empty stream flags missing"));
                }
                empty_file = Some(prop.flags(empty.iter().filter(|&&x| x).count())?);
            }
            ANTI => {
                // Anti entries express deletion of a previous file and are not imports.
                return Err(unsupported("anti-item"));
            }
            NAME => {
                prop.expect(0)?;
                if prop.0.len() % 2 != 0 {
                    return Err(invalid("invalid UTF-16 file name length"));
                }
                let mut list = Vec::with_capacity(count);
                let mut units = Vec::new();
                while !prop.0.is_empty() {
                    let unit = u16::from_le_bytes(prop.take(2)?.try_into().unwrap());
                    if unit == 0 {
                        if list.len() >= count || units.is_empty() {
                            return Err(invalid("name count or empty name"));
                        }
                        list.push(
                            String::from_utf16(&units)
                                .map_err(|_| invalid("invalid UTF-16 name"))?,
                        );
                        units.clear();
                    } else {
                        if units.len() >= 2048 {
                            return Err(invalid("file name is too long"));
                        }
                        units.push(unit);
                    }
                }
                if list.len() != count || !units.is_empty() {
                    return Err(invalid("file name count mismatch"));
                }
                names = Some(list);
            }
            CTIME | ATIME | MTIME => {
                let defined = prop.defined(count)?;
                prop.expect(0)?;
                prop.take(defined.into_iter().filter(|&x| x).count() * 8)?;
            }
            ATTRIBUTES => {
                let defined = prop.defined(count)?;
                prop.expect(0)?;
                for (attr, present) in attributes.iter_mut().zip(defined) {
                    if present {
                        *attr = prop.le32()?;
                    }
                }
            }
            DUMMY => {
                if prop.0.iter().any(|&byte| byte != 0) {
                    return Err(invalid("invalid dummy property"));
                }
                prop.0 = &[];
            }
            _ => return Err(unsupported("unknown file property")),
        }
        prop.complete()?;
    }
    let names = names.ok_or_else(|| invalid("missing file names"))?;
    if count - empty.iter().filter(|&&x| x).count() != expected_streams {
        return Err(invalid("file and stream count mismatch"));
    }
    let mut empties = empty_file
        .unwrap_or_else(|| vec![false; empty.iter().filter(|&&x| x).count()])
        .into_iter();
    let mut entries = Vec::with_capacity(count);
    for ((name, no_stream), attr) in names.into_iter().zip(empty).zip(attributes) {
        let directory = no_stream
            && !empties
                .next()
                .ok_or_else(|| invalid("empty stream count mismatch"))?;
        // 7z stores Unix mode in the upper 16 bits of Windows attributes.
        // Reject all special types, reparse and device flags, and directory/file
        // contradictions; never use these attributes to create output objects.
        let mode = (attr >> 16) & 0o170000;
        let wanted = if directory { 0o040000 } else { 0o100000 };
        if attr & (0x400 | 0x40) != 0
            || (mode != 0 && mode != wanted)
            || (!directory && attr & 0x10 != 0)
        {
            return Err("7z contains a symbolic link, reparse point, or special entry".into());
        }
        entries.push(Entry {
            name,
            directory,
            stream: !no_stream,
        });
    }
    Ok(entries)
}

struct HashRead<R> {
    reader: R,
    hash: crc32fast::Hasher,
}
impl<R: Read> HashRead<R> {
    fn new(reader: R) -> Self {
        Self {
            reader,
            hash: crc32fast::Hasher::new(),
        }
    }
    fn check(self, expected: Option<u32>) -> Result<R> {
        if expected.is_some_and(|crc| self.hash.finalize() != crc) {
            return Err(invalid("CRC mismatch"));
        }
        Ok(self.reader)
    }
}
impl<R: Read> Read for HashRead<R> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let n = self.reader.read(bytes)?;
        self.hash.update(&bytes[..n]);
        Ok(n)
    }
}

fn load_header(file: &mut File) -> Result<(Vec<u8>, u64)> {
    let mut signature = [0u8; 32];
    file.read_exact(&mut signature).map_err(io_error)?;
    if &signature[..6] != SIGNATURE || signature[6] != 0 {
        return Err(invalid("signature or version"));
    }
    let start_crc = u32::from_le_bytes(signature[8..12].try_into().unwrap());
    if crc32fast::hash(&signature[12..]) != start_crc {
        return Err(invalid("start header CRC"));
    }
    let offset = START
        .checked_add(u64::from_le_bytes(signature[12..20].try_into().unwrap()))
        .ok_or_else(|| invalid("header offset overflow"))?;
    let size = u64::from_le_bytes(signature[20..28].try_into().unwrap());
    let file_size = file.metadata().map_err(io_error)?.len();
    if file_size > ARCHIVE_LIMIT {
        return Err("scenario archive exceeds the input size limit".into());
    }
    if size == 0 || size > HEADER_LIMIT as u64 || offset.checked_add(size) != Some(file_size) {
        return Err(invalid("header exceeds limit or file is incomplete"));
    }
    file.seek(SeekFrom::Start(offset)).map_err(io_error)?;
    let mut header = vec![0; size as usize];
    file.read_exact(&mut header).map_err(io_error)?;
    if crc32fast::hash(&header) != u32::from_le_bytes(signature[28..32].try_into().unwrap()) {
        return Err(invalid("next header CRC"));
    }
    if header[0] == ENCODED_HEADER {
        let mut h = Header(&header[1..]);
        let blocks = streams(&mut h, offset, HEADER_LIMIT as u64)?;
        h.complete()?;
        if blocks.len() != 1 || blocks[0].files.len() != 1 {
            return Err(unsupported("multiple encoded header streams"));
        }
        let block = &blocks[0];
        verify_packed(file, block)?;
        file.seek(SeekFrom::Start(block.offset)).map_err(io_error)?;
        let mut decoder = block
            .method
            .decoder(file.take(block.packed.size), block.whole.size)?;
        let mut decoded = Vec::new();
        decoder
            .by_ref()
            .take(block.whole.size + 1)
            .read_to_end(&mut decoded)
            .map_err(io_error)?;
        if decoded.len() as u64 != block.whole.size
            || block
                .whole
                .crc
                .or(block.files[0].crc)
                .is_some_and(|crc| crc32fast::hash(&decoded) != crc)
        {
            return Err(invalid("encoded header size or CRC"));
        }
        // Packed file data cannot extend into encoded header data.
        return Ok((decoded, block.offset));
    }
    Ok((header, offset))
}

fn verify_packed(file: &mut File, block: &Block) -> Result<()> {
    if let Some(crc) = block.packed.crc {
        file.seek(SeekFrom::Start(block.offset)).map_err(io_error)?;
        let mut hash = HashRead::new(file.take(block.packed.size));
        if io::copy(&mut hash, &mut io::sink()).map_err(io_error)? != block.packed.size {
            return Err(invalid("truncated packed block"));
        }
        hash.check(Some(crc))?;
    }
    Ok(())
}

/// Streams all entries from each solid block exactly once. Callers must consume
/// each provided reader completely. All writes use the caller's existing staging
/// and filename validation rather than an archive library's extract routine.
pub(crate) fn for_each_entry(
    file: File,
    entry: impl FnMut(&str, bool, u64, &mut dyn Read) -> Result<()>,
) -> Result<()> {
    // A decoder bug must not take down the RE process or strand a stage.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| iterate(file, entry)))
        .unwrap_or_else(|_| Err(invalid("decoder failed on corrupt data")))
}

fn iterate(
    mut file: File,
    mut entry: impl FnMut(&str, bool, u64, &mut dyn Read) -> Result<()>,
) -> Result<()> {
    let (header, before) = load_header(&mut file)?;
    let mut h = Header(&header);
    h.expect(HEADER)?;
    let mut tag = h.byte()?;
    if tag == ARCHIVE_PROPERTIES {
        loop {
            if h.byte()? == END {
                break;
            }
            let len = h.bounded(HEADER_LIMIT, "archive property exceeds limit")?;
            h.take(len)?;
        }
        tag = h.byte()?;
    }
    let blocks = if tag == MAIN_STREAMS {
        let blocks = streams(&mut h, before, EXPANDED_LIMIT)?;
        tag = h.byte()?;
        blocks
    } else {
        Vec::new()
    };
    if tag != FILES {
        return Err(unsupported("additional streams or absent file list"));
    }
    let count = blocks.iter().map(|block| block.files.len()).sum();
    let entries = files(&mut h, count)?;
    h.expect(END)?;
    h.complete()?;
    // Validate all per-entry sizes before constructing any decoder or staging data.
    if blocks
        .iter()
        .flat_map(|b| &b.files)
        .any(|file| file.size > FILE_LIMIT)
    {
        return Err(invalid("entry exceeds expanded size limit"));
    }
    let mut entries = entries.iter().peekable();
    for block in blocks {
        verify_packed(&mut file, &block)?;
        file.seek(SeekFrom::Start(block.offset)).map_err(io_error)?;
        let decoder = block
            .method
            .decoder((&mut file).take(block.packed.size), block.whole.size)?;
        let mut whole = HashRead::new(decoder);
        for part in &block.files {
            while entries.peek().is_some_and(|e| !e.stream) {
                let empty = entries.next().unwrap();
                entry(&empty.name, empty.directory, 0, &mut io::empty())?;
            }
            let next = entries
                .next()
                .ok_or_else(|| invalid("missing file stream"))?;
            let mut chunk = HashRead::new((&mut whole).take(part.size));
            entry(&next.name, false, part.size, &mut chunk)?;
            if chunk.check(part.crc)?.limit() != 0 {
                return Err(invalid("unconsumed or truncated solid stream"));
            }
        }
        if whole.read(&mut [0]).map_err(io_error)? != 0 {
            return Err(invalid("unexpected extra decoded data"));
        }
        whole.check(block.whole.crc)?;
    }
    for empty in entries {
        if empty.stream {
            return Err(invalid("missing file data"));
        }
        entry(&empty.name, empty.directory, 0, &mut io::empty())?;
    }
    Ok(())
}
