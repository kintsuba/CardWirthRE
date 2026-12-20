//! Opt-in reading of portraits originally copied into IWA's managed custom store.
use super::*;

const ERROR: &str = "external portrait in Py export";

fn is_link(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Windows directory junctions and other reparse points are not always
        // reported as symbolic links by file_type().
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

fn issue(name: &str, why: &str) -> String {
    format!("「{name}」の顔画像{why}: {ERROR}")
}

pub(super) fn read(root: Option<&Path>, key: &str, name: &str) -> Result<Vec<u8>, String> {
    let (digest, extension) = key
        .split_once('.')
        .filter(|(digest, ext)| {
            digest.len() == 64
                && digest.bytes().all(|b| b.is_ascii_hexdigit())
                && matches!(*ext, "png" | "bmp" | "jpg" | "jpeg")
        })
        .ok_or_else(|| issue(name, "は管理対象外のファイルを参照しています。"))?;
    let root = root.ok_or_else(|| issue(name, "は外部ファイルを参照しています。"))?;
    let inaccessible = || issue(name, "を管理フォルダーから読み込めません。");
    let root_info = fs::symlink_metadata(root).map_err(|_| inaccessible())?;
    if !root_info.is_dir() || is_link(&root_info) {
        return Err(inaccessible());
    }
    let root = root.canonicalize().map_err(|_| inaccessible())?;
    let p = root.join(key);
    let file_info = fs::symlink_metadata(&p).map_err(|_| inaccessible())?;
    let limit = crate::scenario::MAX_IMAGE_BYTES as u64;
    if !file_info.is_file() || is_link(&file_info) || file_info.len() > limit {
        return Err(inaccessible());
    }
    let resolved = p.canonicalize().map_err(|_| inaccessible())?;
    if resolved.parent() != Some(root.as_path()) {
        return Err(inaccessible());
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(&resolved).map_err(|_| inaccessible())?;
    let opened_info = file.metadata().map_err(|_| inaccessible())?;
    if !opened_info.is_file() || is_link(&opened_info) || opened_info.len() > limit {
        return Err(inaccessible());
    }
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| inaccessible())?;
    if bytes.len() as u64 > limit {
        return Err(inaccessible());
    }
    let has_signature = match extension {
        "png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "bmp" => bytes.starts_with(b"BM"),
        "jpg" | "jpeg" => bytes.starts_with(&[255, 216, 255]),
        _ => unreachable!(),
    };
    if !has_signature || !format!("{:x}", Sha256::digest(&bytes)).eq_ignore_ascii_case(digest) {
        return Err(issue(name, "のファイル形式または内容が一致しません。"));
    }
    Ok(bytes)
}
