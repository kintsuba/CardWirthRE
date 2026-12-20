//! Read-only inspection and consent-bound creation of a new inn.
use super::*;
use crate::wsn::{child, elements, text};
use roxmltree::Node;
use sha2::{Digest, Sha256};
use std::io::Read;
pub(crate) mod classic;
pub(crate) mod export;
mod py;

const LIMIT: u64 = 128 * 1024 * 1024;
type Files = BTreeMap<String, Vec<u8>>;

fn collect(
    root: &Path,
    dir: &Path,
    files: &mut Files,
    remaining: &mut u64,
    depth: usize,
) -> Result<(), String> {
    if depth > 16 {
        return Err("宿のフォルダー階層が深すぎます。".into());
    }
    for entry in fs::read_dir(dir).map_err(|e| at(dir, e))? {
        let path = entry.map_err(|e| at(dir, e))?.path();
        let info = fs::symlink_metadata(&path).map_err(|e| at(&path, e))?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if info.file_attributes() & 0x400 != 0 {
                return Err(at(&path, "リンクは読み込めません"));
            }
        }
        if info.is_dir() {
            collect(root, &path, files, remaining, depth + 1)?;
            continue;
        }
        if !info.is_file() {
            return Err(at(&path, "通常ファイルではありません"));
        }
        let key = path
            .strip_prefix(root)
            .unwrap()
            .to_str()
            .ok_or("invalid file name")?
            .replace('\\', "/");
        let lower = key.to_lowercase();
        if lower.ends_with(".wsl") {
            return Err(
                "冒険途中のパーティがあります。元のエンジンで冒険を終えて保存してください。".into(),
            );
        }
        if !(lower.ends_with(".xml")
            || lower.starts_with("material/")
            || (!lower.contains('/')
                && matches!(
                    lower.rsplit('.').next(),
                    Some("wyd" | "wpl" | "wpt" | "wch" | "wcp" | "wrm" | "wid" | "whs")
                )))
        {
            continue;
        }
        if info.len() > *remaining || files.len() >= 50000 {
            return Err("宿の読み込み上限を超えました。".into());
        }
        let mut bytes = Vec::new();
        File::open(&path)
            .and_then(|f| f.take(*remaining + 1).read_to_end(&mut bytes))
            .map_err(|e| at(&path, e))?;
        *remaining = remaining
            .checked_sub(bytes.len() as u64)
            .ok_or("宿の読み込み上限を超えました。")?;
        if files.insert(key, bytes).is_some() {
            return Err("宿内に同名のファイルがあります。".into());
        }
    }
    Ok(())
}

fn at(path: &Path, e: impl std::fmt::Display) -> String {
    format!("{}: {e}", path.display())
}

#[derive(Default)]
struct Report {
    warnings: Vec<Value>,
    archive: BTreeMap<String, String>,
    cards: usize,
    skipped: usize,
}

impl Report {
    fn warn(&mut self, path: &str, reason: &str, xml: &str) {
        self.warnings.push(json!({"target":path,"reason":reason}));
        self.archive
            .entry(path.to_owned())
            .or_insert_with(|| xml.to_owned());
    }
}

pub(crate) fn handle(command: &str, req: &Value) -> Result<Value, String> {
    let path = |key: &str| {
        req[key]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| format!("missing {key}"))
    };
    let root = path("source_path")?
        .canonicalize()
        .map_err(|e| e.to_string())?;
    if !root.join("Environment.xml").is_file() && !root.join("Environment.wyd").is_file() {
        return Err("Py-Reboot、ClassicまたはNEXTの宿フォルダーを選択してください。".into());
    }
    let mut files = Files::new();
    let mut remaining = LIMIT;
    collect(&root, &root, &mut files, &mut remaining, 0)?;
    let mut report = Report::default();
    let is_py = files.contains_key("Environment.xml");
    let is_binary = files
        .keys()
        .any(|k| k.eq_ignore_ascii_case("Environment.wyd"));
    if is_py == is_binary {
        return Err("宿の形式を特定できません。".into());
    }
    let (format, version, mut state) = if is_py {
        ("CardWirthPy", 1, py::read(&files, &mut report, &root)?)
    } else {
        let (version, state) = classic::read(&files, &mut report, &root)?;
        (
            if version == 13 { "NEXT" } else { "Classic" },
            version,
            state,
        )
    };
    state.import_archive = report.archive;
    let mut hash = Sha256::new();
    hash.update(root.as_os_str().as_encoded_bytes());
    for (key, data) in &files {
        hash.update((key.len() as u64).to_le_bytes());
        hash.update(key.as_bytes());
        hash.update((data.len() as u64).to_le_bytes());
        hash.update(data);
    }
    hash.update(serde_json::to_vec(&report.warnings).map_err(|e| e.to_string())?);
    let token = format!("{:x}", hash.finalize());
    let bytes = Inn::encode(&state, None)?;
    Inn::decode_save(Path::new("import"), &bytes)?;
    if command == "inspect_inn_import" {
        let members = state.adventurers.len()
            + std::iter::once(&state.party)
                .chain(&state.waiting_parties)
                .map(|p| p.members.as_ref().map_or(0, Vec::len))
                .sum::<usize>();
        return Ok(
            json!({"format":format,"version":version,"name":state.name,"revision":token,
            "adventurers":members,"parties":state.waiting_parties.len()+usize::from(state.has_party()),
            "album":state.album.len(),"cards":report.cards,"skipped_cards":report.skipped,
            "warnings":report.warnings}),
        );
    }
    if req["revision"].as_str() != Some(&token) {
        return Err("確認後に宿が変更されました。もう一度確認してください。".into());
    }
    if !report.warnings.is_empty() && req["allow_partial"] != true {
        return Err("移行時の注意事項を確認し、取り込みに同意してください。".into());
    }
    let dest = path("inn_path")?;
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let inside = parent.ancestors().any(|p| {
        p == root
            || (cfg!(windows)
                && p.to_string_lossy().to_lowercase() == root.to_string_lossy().to_lowercase())
    });
    if inside || dest.extension().and_then(|e| e.to_str()) != Some("json") {
        return Err("移行元の外に新しい宿を指定してください。".into());
    }
    let dest = parent.join(dest.file_name().ok_or("invalid destination")?);
    let (inn, _) = Inn::open(&dest, None)?;
    if inn.exists() {
        return Err("同じ保存先に宿が存在します。".into());
    }
    let _lock = inn.lock_current()?;
    let (stage, mut file) = inn.create_stage().map_err(|e| at(&dest, e))?;
    let result = (|| -> io::Result<()> {
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        fs::hard_link(&stage, &dest)
    })();
    let _ = fs::remove_file(stage);
    result.map_err(|e| at(&dest, e))?;
    Ok(management_view(&state, &bytes, false))
}
