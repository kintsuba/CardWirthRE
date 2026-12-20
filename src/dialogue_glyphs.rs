use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_GLYPH_BYTES: usize = 1536 * 1024;
const MAX_GLYPH_SIDE: u32 = 1024;
const MAX_GLYPH_PIXELS: u32 = 512 * 1024;
const MAX_ENTRIES: usize = 16_384;
const MAX_DEPTH: usize = 16;

#[derive(Default)]
pub(crate) struct DialogueGlyphs {
    root: Option<PathBuf>,
    names: BTreeMap<char, String>,
    doubled: BTreeMap<char, BTreeMap<String, String>>,
}

thread_local! {
    // The index contains paths, not image payloads. Cache only the current
    // scenario: normal #M/#Y dialogue must not rescan every asset directory.
    static SCENARIO_INDEX: std::cell::RefCell<Option<(PathBuf, DialogueGlyphs)>> = const {
        std::cell::RefCell::new(None)
    };
}

pub(crate) fn reset_scenario_index() {
    SCENARIO_INDEX.with_borrow_mut(|slot| *slot = None);
}

pub(crate) struct GlyphImage {
    pub bytes: Vec<u8>,
    pub scale: u8,
}

pub(crate) fn resolve(
    directory: &Path,
    files: Option<&crate::wsn::Files>,
    key: char,
) -> Option<GlyphImage> {
    let path = files.map_or(directory, crate::wsn::Files::path);
    SCENARIO_INDEX
        .with_borrow_mut(|slot| {
            if slot.as_ref().is_none_or(|(previous, _)| previous != path) {
                let index = match files {
                    Some(files) => DialogueGlyphs::from_wsn(files),
                    None => DialogueGlyphs::from_loose_scenario(directory),
                };
                *slot = Some((path.to_path_buf(), index));
            }
            let (_, index) = slot.as_ref()?;
            index.load(key, |name| {
                if let Some(root) = &index.root {
                    read_disk(root, name)
                } else {
                    files?.read(name, MAX_GLYPH_BYTES).ok()?
                }
            })
        })
        .or_else(|| local_stock_image(key).map(|bytes| GlyphImage { bytes, scale: 1 }))
}

fn key_char(key: char) -> char {
    key.to_ascii_lowercase()
}

fn name_key(name: &str) -> Option<(char, bool)> {
    let file = name.rsplit('/').next()?;
    let (prefix, ext) = file.rsplit_once('.')?;
    if !ext.eq_ignore_ascii_case("bmp") {
        return None;
    }
    let (prefix, key) = prefix.split_once('_')?;
    if !prefix.eq_ignore_ascii_case("font") {
        return None;
    }
    let scaled_suffix = key
        .get(key.len().saturating_sub(3)..)
        .filter(|suffix| suffix.eq_ignore_ascii_case(".x2") || suffix.eq_ignore_ascii_case("@2x"));
    let key = if scaled_suffix.is_some() {
        &key[..key.len() - 3]
    } else {
        key
    };
    let mut chars = key.chars();
    let glyph = chars.next()?;
    (chars.next().is_none()
        && !glyph.is_control()
        && glyph != '\\'
        && !matches!(glyph, '/' | ':' | '<' | '>' | '"' | '|' | '?' | '*'))
    .then_some((key_char(glyph), scaled_suffix.is_some()))
}

fn shallow_first(a: &str, b: &str) -> std::cmp::Ordering {
    a.bytes()
        .filter(|c| *c == b'/')
        .count()
        .cmp(&b.bytes().filter(|c| *c == b'/').count())
        .then_with(|| a.cmp(b))
}

impl DialogueGlyphs {
    pub(crate) fn from_loose_scenario(root: &Path) -> Self {
        let Ok(root) = root.canonicalize() else {
            return Self::default();
        };
        let mut found = Self {
            root: Some(root.clone()),
            ..Self::default()
        };
        let mut pending = vec![(root.clone(), String::new(), 0)];
        let mut visited = 0;
        let mut visited_dirs = BTreeSet::from([root.clone()]);
        while let Some((dir, prefix, depth)) = pending.pop() {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries {
                if visited >= MAX_ENTRIES {
                    return found;
                }
                visited += 1;
                let Ok(entry) = entry else { continue };
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                let Some(file) = entry.file_name().into_string().ok() else {
                    continue;
                };
                let relative = format!("{prefix}{file}");
                // Resolve again before reading; Windows reparse-point directories
                // are not assumed to behave like symlinks for file_type().
                if kind.is_dir() && depth < MAX_DEPTH {
                    let Ok(path) = entry.path().canonicalize() else {
                        continue;
                    };
                    if path.starts_with(&root) && visited_dirs.insert(path.clone()) {
                        pending.push((path, format!("{relative}/"), depth + 1));
                    }
                } else if kind.is_file() {
                    found.consider(&relative);
                }
            }
        }
        found
    }

    pub(crate) fn from_wsn(files: &crate::wsn::Files) -> Self {
        if let Some(root) = files.glyph_directory() {
            return Self::from_loose_scenario(root);
        }
        let mut index = Self::default();
        files.visit_archive_glyph_names(|name| index.consider(name));
        index
    }

    fn consider(&mut self, name: &str) {
        let Some((key, doubled)) = name_key(name) else {
            return;
        };
        if doubled {
            let directory = relative_directory(name).to_owned();
            let names = self.doubled.entry(key).or_default();
            if names.get(&directory).is_none_or(|old| name < old.as_str()) {
                names.insert(directory, name.to_owned());
            }
            return;
        }
        let names = &mut self.names;
        if names
            .get(&key)
            .is_none_or(|old| shallow_first(name, old).is_lt())
        {
            names.insert(key, name.to_owned());
        }
    }

    fn load(&self, key: char, mut read: impl FnMut(&str) -> Option<Vec<u8>>) -> Option<GlyphImage> {
        let key = key_char(key);
        let base = self.names.get(&key);
        let sidecar = self.doubled.get(&key).and_then(|sides| {
            if let Some(base) = base {
                sides.get(relative_directory(base))
            } else {
                sides.values().min_by(|a, b| shallow_first(a, b))
            }
        });
        if let Some(sidecar) = sidecar {
            if let Some(bytes) = read(sidecar).and_then(bmp) {
                return Some(GlyphImage { bytes, scale: 2 });
            }
        }
        Some(GlyphImage {
            bytes: bmp(read(base?)?)?,
            scale: 1,
        })
    }

    #[cfg(test)]
    fn image_from_wsn(&self, files: &crate::wsn::Files, key: char) -> Option<Vec<u8>> {
        self.load(key, |name| files.read(name, MAX_GLYPH_BYTES).ok()?)
            .map(|image| image.bytes)
    }

    #[cfg(test)]
    fn image(&self, key: char) -> Option<Vec<u8>> {
        self.load(key, |name| read_disk(self.root.as_ref()?, name))
            .map(|image| image.bytes)
    }
}

fn relative_directory(name: &str) -> &str {
    name.rsplit_once('/').map_or("", |(directory, _)| directory)
}

fn valid_dimensions(width: u32, height: u32) -> bool {
    (1..=MAX_GLYPH_SIDE).contains(&width)
        && (1..=MAX_GLYPH_SIDE).contains(&height)
        && width * height <= MAX_GLYPH_PIXELS
}

fn read_disk(root: &Path, name: &str) -> Option<Vec<u8>> {
    let path = root.join(name).canonicalize().ok()?;
    if !path.starts_with(root) || !path.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_GLYPH_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= MAX_GLYPH_BYTES).then_some(bytes)
}

pub(crate) fn local_stock_image(key: char) -> Option<Vec<u8>> {
    let directory = std::env::var_os("CARDWIRTH_CLASSIC_FONT")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| Some(std::env::current_exe().ok()?.parent()?.join("ClassicFont")))?;
    read_stock_image(&directory, key)
}

fn read_stock_image(directory: &Path, key: char) -> Option<Vec<u8>> {
    let (stem, _) = stock_entry(key)?;
    let root = directory.canonicalize().ok()?;
    read_disk(&root, &format!("{stem}.png"))
        .and_then(png)
        .or_else(|| read_disk(&root, &format!("{stem}.bmp")).and_then(bmp))
}

fn png(bytes: Vec<u8>) -> Option<Vec<u8>> {
    if bytes.get(..16)? != b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR" || bytes.len() < 33 {
        return None;
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    valid_dimensions(width, height).then_some(bytes)
}

fn bmp(bytes: Vec<u8>) -> Option<Vec<u8>> {
    if bytes.len() > MAX_GLYPH_BYTES || !bytes.starts_with(b"BM") {
        return None;
    }
    let u16_at = |at| {
        bytes
            .get(at..at + 2)
            .and_then(|b| b.try_into().ok())
            .map(u16::from_le_bytes)
    };
    let u32_at = |at| {
        bytes
            .get(at..at + 4)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes)
    };
    let (width, height, planes, bits) = match u32_at(14)? {
        12 => (
            u32::from(u16_at(18)?),
            u32::from(u16_at(20)?),
            u16_at(22)?,
            u16_at(24)?,
        ),
        dib @ (40 | 52 | 56 | 108 | 124) if bytes.len() >= 14 + dib as usize => (
            u32_at(18)?,
            (u32_at(22)? as i32).unsigned_abs(),
            u16_at(26)?,
            u16_at(28)?,
        ),
        _ => return None,
    };
    let offset = u32_at(10)? as usize;
    if !valid_dimensions(width, height)
        || planes != 1
        || !matches!(bits, 1 | 4 | 8 | 16 | 24 | 32)
        || offset >= bytes.len()
        || offset < 14 + u32_at(14)? as usize
    {
        return None;
    }
    Some(bytes)
}

// Established skin filenames, with independent Unicode fallback characters.
pub(crate) fn stock(key: char) -> Option<&'static str> {
    stock_entry(key).map(|(_, fallback)| fallback)
}

fn stock_entry(key: char) -> Option<(&'static str, &'static str)> {
    Some(match key_char(key) {
        'a' => ("ANGRY", "💢"),
        'b' => ("CLUB", "♣"),
        'd' => ("DIAMOND", "♦"),
        'e' => ("EASY", "♪"),
        'f' => ("FLY", "🪽"),
        'g' => ("GRIEVE", "💧"),
        'h' => ("HEART", "♥"),
        'j' => ("JACK", "🃏"),
        'k' => ("KISS", "♡"),
        'l' => ("LAUGH", "😄"),
        'n' => ("NIKO", "☺"),
        'o' => ("ONSEN", "♨"),
        'p' => ("PUZZLE", "？"),
        'q' => ("QUICK", "❗"),
        's' => ("SPADE", "♠"),
        'w' => ("WORRY", "💦"),
        'x' => ("X", "×"),
        'z' => ("ZAP", "⚡"),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyph_keys_and_priority() {
        let mut index = DialogueGlyphs::default();
        for file in [
            "Child/font_a.bmp",
            "FONT_A.BMP",
            "font_ｱ.bmp",
            "font_1.x2.bmp",
            "font_ab.bmp",
        ] {
            index.consider(file);
        }
        assert_eq!(index.names[&'a'], "FONT_A.BMP");
        assert_eq!(index.names[&'ｱ'], "font_ｱ.bmp");
        assert_eq!(index.names.len(), 2);
        assert_eq!(stock('F'), stock('f'));
        assert_eq!(stock('m'), None);
    }

    #[test]
    fn loose_and_packed_wsn_glyphs_use_scenario_scope() {
        use std::io::Write;
        use zip::{ZipWriter, write::SimpleFileOptions};

        let root = std::env::temp_dir().join(format!("cardwirth-glyph-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        struct Fixture(PathBuf);
        impl Drop for Fixture {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Fixture(root.clone());
        let mut sample = vec![0; 58];
        sample[..2].copy_from_slice(b"BM");
        sample[10] = 54;
        sample[14] = 40;
        sample[18] = 1;
        sample[22] = 1;
        sample[26] = 1;
        sample[28] = 24;
        fs::create_dir(root.join("Material")).unwrap();
        fs::write(root.join("Material/FoNt_ｱ.BMP"), &sample).unwrap();
        let loose = DialogueGlyphs::from_loose_scenario(&root);
        assert_eq!(loose.image('ｱ'), Some(sample.clone()));
        assert_eq!(loose.image('a'), None);

        let archive = root.join("fixture.wsn");
        let mut writer = ZipWriter::new(File::create(&archive).unwrap());
        for (path, data) in [
            ("scenario/Summary.xml", b"<Summary />".as_slice()),
            ("outside/FONT_1.BMP", sample.as_slice()),
            ("scenario/Material/FONT_F.BMP", sample.as_slice()),
            ("scenario/Material/font_ｱ.bmp", sample.as_slice()),
        ] {
            writer
                .start_file(path, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap();
        let files = crate::wsn::Files::open(&archive).unwrap();
        let packed = DialogueGlyphs::from_wsn(&files);
        assert_eq!(packed.image_from_wsn(&files, '1'), None);
        assert_eq!(packed.image_from_wsn(&files, 'f'), Some(sample.clone()));
        assert_eq!(packed.image_from_wsn(&files, 'ｱ'), Some(sample));
    }

    #[test]
    fn bmp_validates_pixel_bounds() {
        let mut sample = vec![0; 58];
        sample[..2].copy_from_slice(b"BM");
        sample[10] = 54;
        sample[14] = 40;
        sample[18] = 1;
        sample[22] = 1;
        sample[26] = 1;
        sample[28] = 24;
        assert!(bmp(sample.clone()).is_some());
        sample[19] = 4;
        assert!(bmp(sample).is_none());
        assert!(bmp(vec![0; MAX_GLYPH_BYTES + 1]).is_none());
    }
}
