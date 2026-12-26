//! Checkpoint persistence for completed JPDC captures only. The saved
//! data is bounded pixels and normalized virtual keys, not pending work.
use super::{effect_booster, Captures, Image, ALIAS_LIMIT, BYTE_LIMIT, HEIGHT, WIDTH};
use flate2::{write::ZlibEncoder, Compression, Decompress, FlushDecompress, Status};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::rc::Rc;

type Result<T> = std::result::Result<T, String>;
const ENCODED_LIMIT: usize = 12 * 1024 * 1024;
const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

#[derive(Serialize, Deserialize)]
pub(crate) struct SavedCaptures {
    epoch: u32,
    source_revision: String,
    playback: bool,
    images: Vec<SavedImage>,
}

#[derive(Serialize, Deserialize)]
struct SavedImage {
    width: u32,
    height: u32,
    paths: Vec<String>,
    pixels: String,
}

impl Captures {
    pub(crate) fn checkpoint(&self, scenario: &Path) -> Result<Option<SavedCaptures>> {
        if self.images.is_empty() {
            return Ok(None);
        }
        let mut images: Vec<SavedImage> = Vec::new();
        // Aliases which refer to identical Rc data are encoded only once.
        // Sorting keys also gives deterministic checkpoint bytes.
        let mut indices = HashMap::new();
        let mut entries: Vec<_> = self.images.iter().collect();
        entries.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
        let mut left = ENCODED_LIMIT;
        for (name, image) in entries {
            validate_path(name)?;
            let key = Rc::as_ptr(image);
            if let Some(&index) = indices.get(&key) {
                let entry: &mut SavedImage = &mut images[index];
                entry.paths.push(name.clone());
                continue;
            }
            let mut writer = ZlibEncoder::new(Vec::new(), Compression::fast());
            writer.write_all(&image.rgba).map_err(|e| e.to_string())?;
            let encoded = encode_base64(&writer.finish().map_err(|e| e.to_string())?);
            left = left
                .checked_sub(encoded.len())
                .ok_or("JPDC checkpoint encoding exceeds limit")?;
            indices.insert(key, images.len());
            images.push(SavedImage {
                width: image.w,
                height: image.h,
                paths: vec![name.clone()],
                pixels: encoded,
            });
        }
        Ok(Some(SavedCaptures {
            epoch: self.epoch,
            source_revision: source_revision(scenario)?,
            playback: self.playback,
            images,
        }))
    }
}

impl SavedCaptures {
    pub(crate) fn has_cell_occurrences(&self) -> bool {
        self.images.iter().flat_map(|entry| &entry.paths).any(|path| path.starts_with(super::CELL_OCCURRENCE_ROOT))
    }

    pub(crate) fn has_occurrences(&self) -> bool {
        self.images
            .iter()
            .flat_map(|entry| &entry.paths)
            .any(|path| path.starts_with(super::OCCURRENCE_ROOT))
    }
    pub(crate) fn restore(self, scenario: &Path) -> Result<Captures> {
        self.restore_with(|| source_revision(scenario))
    }

    fn restore_with(self, revision: impl FnOnce() -> Result<String>) -> Result<Captures> {
        if self.epoch == 0
            || self.images.is_empty()
            || self.images.len() > ALIAS_LIMIT
            || self.source_revision.len() != 64
        {
            return Err("invalid JPDC checkpoint metadata".into());
        }
        if self.source_revision != revision()? {
            return Err("EffectBooster scenario sources changed since suspension".into());
        }
        let mut images = HashMap::new();
        let mut encoded = ENCODED_LIMIT;
        let mut bytes = BYTE_LIMIT;
        for record in self.images {
            let w = record.width;
            let h = record.height;
            if w == 0 || h == 0 || w > WIDTH * 2 || h > HEIGHT * 2 || w * h > WIDTH * HEIGHT {
                return Err("invalid JPDC checkpoint image dimensions".into());
            }
            let size = (w * h * 4) as usize;
            if record.paths.is_empty() || images.len() + record.paths.len() > ALIAS_LIMIT {
                return Err("too many JPDC checkpoint aliases".into());
            }
            bytes = bytes
                .checked_sub(size * record.paths.len())
                .ok_or("JPDC checkpoint pixels exceed limit")?;
            encoded = encoded
                .checked_sub(record.pixels.len())
                .ok_or("JPDC checkpoint encoding exceeds limit")?;
            for path in &record.paths {
                validate_path(path)?;
            }
            let rgba = decode_pixels(&record.pixels, size)?;
            let image = Rc::new(Image { w, h, rgba });
            for path in record.paths {
                if images.insert(path, image.clone()).is_some() {
                    return Err("duplicate JPDC checkpoint alias".into());
                }
            }
        }
        Ok(Captures {
            images,
            epoch: self.epoch,
            // Capability remains negotiated by the resuming client.
            playback: false,
            blend_capture: false,
            checkpoint_playback: false,
            live_overlay: false,
            screen_overlay: false,
        })
    }
}

fn validate_path(path: &str) -> Result<()> {
    if path.chars().any(char::is_control)
        || path != path.to_lowercase()
        || effect_booster::relative("", path, 0).ok().as_deref() != Some(path)
        || !matches!(
            effect_booster::extension(path).as_str(),
            "jpdc" | "bmp" | "png" | "gif" | "jpg" | "jpeg"
        )
    {
        return Err("invalid JPDC checkpoint virtual path".into());
    }
    Ok(())
}

pub(crate) fn encode_base64(bytes: &[u8]) -> String {
    let mut encoded = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let a = group[0] as usize;
        let b = group.get(1).copied().unwrap_or(0) as usize;
        let c = group.get(2).copied().unwrap_or(0) as usize;
        let sextets = [
            a >> 2,
            (a & 3) << 4 | b >> 4,
            (b & 15) << 2 | c >> 6,
            c & 63,
        ];
        for value in &sextets[..group.len() + 1] {
            encoded.push(BASE64[*value] as char);
        }
        for _ in group.len()..3 {
            encoded.push('=');
        }
    }
    encoded
}

pub(crate) fn decode_base64(text: &str, limit: usize) -> Result<Vec<u8>> {
    if text.is_empty() || text.len() % 4 != 0 || text.len() > limit.div_ceil(3) * 4 {
        return Err("invalid checkpoint encoded byte length".into());
    }
    let mut input = Vec::with_capacity(text.len() / 4 * 3);
    let digit = |b: u8| match b {
        b'A'..=b'Z' => Ok(b - b'A'),
        b'a'..=b'z' => Ok(b - b'a' + 26),
        b'0'..=b'9' => Ok(b - b'0' + 52),
        b'+' => Ok(62),
        b'/' => Ok(63),
        _ => Err("invalid JPDC checkpoint base64"),
    };
    for (i, chunk) in text.as_bytes().chunks_exact(4).enumerate() {
        let a = digit(chunk[0])?;
        let b = digit(chunk[1])?;
        input.push((a << 2) | (b >> 4));
        let final_chunk = (i + 1) * 4 == text.len();
        if chunk[2] == b'=' && chunk[3] == b'=' && final_chunk && b & 15 == 0 {
            break;
        }
        let c = digit(chunk[2])?;
        input.push((b << 4) | (c >> 2));
        if chunk[3] == b'=' && final_chunk && c & 3 == 0 {
            break;
        }
        let d = digit(chunk[3])?;
        input.push((c << 6) | d);
    }
    if input.len() > limit {
        return Err("checkpoint byte limit exceeded".into());
    }
    Ok(input)
}

fn decode_pixels(text: &str, size: usize) -> Result<Vec<u8>> {
    // Zlib at level 1 can expand slightly for incompressible material.
    let max_compressed = size + size / 32 + 1024;
    let input = decode_base64(text, max_compressed)?;
    let mut output = vec![0; size + 1];
    let mut decoder = Decompress::new(true);
    let status = decoder
        .decompress(&input, &mut output, FlushDecompress::Finish)
        .map_err(|_| "invalid JPDC checkpoint pixel compression")?;
    if status != Status::StreamEnd
        || decoder.total_out() != size as u64
        || decoder.total_in() != input.len() as u64
    {
        return Err("invalid JPDC checkpoint pixel data length".into());
    }
    output.truncate(size);
    Ok(output)
}

pub(super) fn source_revision(scenario: &Path) -> Result<String> {
    let source = scenario.canonicalize().map_err(|e| e.to_string())?;
    let root = source
        .parent()
        .ok_or("missing EffectBooster checkpoint scenario")?;
    let mut records = vec![source.clone()];
    if effect_booster::extension(scenario.to_str().ok_or("invalid scenario path")?) != "wsn" {
        let mut pending = vec![root.to_owned()];
        let mut visited = HashSet::new();
        let mut remaining = 16_384u32;
        while let Some(dir) = pending.pop() {
            if !visited.insert(dir.clone()) {
                continue;
            }
            for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
                remaining = remaining
                    .checked_sub(1)
                    .ok_or("too many EffectBooster checkpoint sources")?;
                let entry = entry.map_err(|e| e.to_string())?;
                let kind = entry.file_type().map_err(|e| e.to_string())?;
                // Never follow links to game assets outside the adventure folder.
                if kind.is_symlink() {
                    continue;
                }
                let path = entry.path();
                if kind.is_dir() {
                    let inside = path.canonicalize().map_err(|e| e.to_string())?;
                    if inside.starts_with(root) {
                        pending.push(inside);
                    }
                    continue;
                }
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if kind.is_file()
                    && (matches!(
                        ext.as_str(),
                        "wid" | "wsm" | "xml" | "jpy1" | "jptx" | "jpdc"
                    ) || path
                        .file_name()
                        .is_some_and(|name| name.eq_ignore_ascii_case("mode.ini")))
                {
                    let inside = path.canonicalize().map_err(|e| e.to_string())?;
                    if inside.starts_with(root) {
                        records.push(inside);
                    }
                }
            }
        }
    }
    records.sort_unstable();
    records.dedup();
    let mut hash = Sha256::new();
    let mut budget = 256_u64 * 1024 * 1024;
    let mut buffer = [0; 16384];
    for path in records {
        let name = path
            .strip_prefix(root)
            .ok()
            .and_then(Path::to_str)
            .ok_or("invalid EffectBooster checkpoint source path")?
            .replace('\\', "/");
        hash.update((name.len() as u64).to_le_bytes());
        hash.update(name);
        let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
        let size = file.metadata().map_err(|e| e.to_string())?.len();
        budget = budget
            .checked_sub(size)
            .ok_or("EffectBooster checkpoint source exceeds limit")?;
        hash.update(size.to_le_bytes());
        let mut remaining = size;
        loop {
            let read = file.read(&mut buffer).map_err(|e| e.to_string())?;
            if read == 0 {
                break;
            }
            remaining = remaining
                .checked_sub(read as u64)
                .ok_or("EffectBooster checkpoint source changed")?;
            hash.update(&buffer[..read]);
        }
        if remaining != 0 {
            return Err("EffectBooster checkpoint source changed".into());
        }
    }
    Ok(format!("{:x}", hash.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compressed(bytes: &[u8]) -> Vec<u8> {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(bytes).unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn checkpoint_pixels_are_compact_and_strictly_bounded() {
        let pixels = [12, 34, 56, 244].repeat(8192);
        let zipped = compressed(&pixels);
        assert!(zipped.len() * 4 < pixels.len());
        assert_eq!(
            decode_pixels(&encode_base64(&zipped), pixels.len()).unwrap(),
            pixels
        );
        assert!(decode_pixels(&encode_base64(&zipped), 4).is_err());
        assert!(decode_pixels(&encode_base64(&zipped[..zipped.len() - 1]), pixels.len()).is_err());
        let mut extra = zipped;
        extra.push(0);
        assert!(decode_pixels(&encode_base64(&extra), pixels.len()).is_err());
    }

    #[test]
    fn restore_keeps_aliases_shared_and_rejects_duplicates() {
        let revision = "f".repeat(64);
        let record = |duplicate| SavedCaptures {
            epoch: 2,
            source_revision: revision.clone(),
            playback: true,
            images: vec![SavedImage {
                width: 1,
                height: 1,
                paths: vec![
                    "a/copy.jpdc".into(),
                    if duplicate {
                        "a/copy.jpdc"
                    } else {
                        "a/copy.bmp"
                    }
                    .into(),
                ],
                pixels: encode_base64(&compressed(&[12, 34, 56, 255])),
            }],
        };
        let restored = record(false).restore_with(|| Ok(revision.clone())).unwrap();
        assert_eq!(restored.epoch, 2);
        assert!(Rc::ptr_eq(
            &restored.images["a/copy.jpdc"],
            &restored.images["a/copy.bmp"]
        ));
        assert!(record(true).restore_with(|| Ok(revision.clone())).is_err());
        assert!(record(false).restore_with(|| Ok("e".repeat(64))).is_err());
        assert!(validate_path("a/../private.jpg").is_err());
        assert!(validate_path("C:/private.jpg").is_err());
    }
}
