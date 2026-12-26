//! Cooperative logical-stage captures using virtual scenario materials.
use crate::effect_booster::{self, Image};
use serde_json::{json, Value};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) const WIDTH: u32 = 632;
pub(crate) const HEIGHT: u32 = 420;
const FRAME_BYTES: usize = (WIDTH * HEIGHT * 4) as usize;
const ALIAS_LIMIT: usize = 128;
const BYTE_LIMIT: usize = 8 * 1024 * 1024;
const BATCH_LIMIT: usize = 24;
pub(crate) const OCCURRENCE_ROOT: &str = "_reiwa-jpdc-order/";
pub(crate) const CELL_OCCURRENCE_ROOT: &str = "_reiwa-jpdc-order/cell/";

type Result<T> = std::result::Result<T, String>;

#[path = "jpdc_checkpoint.rs"]
mod checkpoint;
pub(crate) use checkpoint::{SavedCaptures, encode_base64, decode_base64};

#[derive(Clone, Default)]
pub(crate) struct Captures {
    images: HashMap<String, Rc<Image>>,
    epoch: u32,
    pub(crate) playback: bool,
    pub(crate) blend_capture: bool,
    pub(crate) checkpoint_playback: bool,
    pub(crate) live_overlay: bool,
    pub(crate) screen_overlay: bool,
}

impl Captures {
    pub(crate) fn clear_occurrences(&mut self, prefix: &str) {
        self.images.retain(|path, _| !path.starts_with(prefix));
    }

    pub(crate) fn remember_occurrence(&mut self, key: &str, path: &str) -> Result<()> {
        let image = self
            .images
            .get(&path.to_lowercase())
            .cloned()
            .ok_or("missing ordered JPDC occurrence")?;
        self.images.insert(key.to_owned(), image);
        if !Self::within_limit(&self.images) {
            return Err("ordered JPDC occurrence storage exceeds limit".into());
        }
        Ok(())
    }

    fn within_limit(images: &HashMap<String, Rc<Image>>) -> bool {
        images.len() <= ALIAS_LIMIT
            && images.values().map(|image| image.rgba.len()).sum::<usize>() <= BYTE_LIMIT
    }
    pub(crate) fn get(&self, path: &str) -> Option<&Image> {
        self.images.get(&path.to_lowercase()).map(Rc::as_ref)
    }

    pub(crate) fn epoch(&self) -> u32 { self.epoch }

    pub(crate) fn used(&self) -> bool {
        self.epoch != 0
    }

    pub(crate) fn write_epoch(&self, view: &mut Value) {
        if self.used() {
            view["effect_booster_epoch"] = json!(self.epoch);
            let mut aliases: Vec<_> = self
                .images
                .keys()
                .filter(|name| effect_booster::extension(name) != "jpdc")
                .collect();
            aliases.sort_unstable();
            view["effect_booster_aliases"] = json!(aliases);
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Copy {
    path: String,
    alias: Option<String>,
    mode: u8,
    origin: (u32, u32),
    size: (u32, u32),
    initial_timeline: bool,
    ordered: bool,
    #[serde(default)]
    root_index: Option<usize>,
    #[serde(default)]
    cell_key: Option<String>,
}

#[derive(Clone)]
pub(crate) struct Plan {
    id: u64,
    copies: Vec<Copy>,
    playback: Option<crate::eb_timeline::Plan>,
    backdrop_paths: Option<Rc<Vec<String>>>,
    best_effort: bool,
    ordered_images: Option<Captures>,
}

fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl Plan {
    pub(crate) fn read<'a>(
        root: &Path,
        wsn: Option<&crate::wsn::Files>,
        paths: impl IntoIterator<Item = &'a str>,
        old_mode: bool,
        allow_initial: bool,
        current_epoch: u32,
    ) -> Result<Option<Self>> {
        let mut bytes = 0usize;
        let mut copies = Vec::new();
        let sources = effect_booster::capture_sources(root, wsn, paths, allow_initial)?;
        let mut counts = HashMap::<String, usize>::new();
        for (path, ..) in &sources {
            *counts.entry(path.to_lowercase()).or_default() += 1;
        }
        for (path, default_mode, initial_timeline, ordered, root_index) in sources
        {
            let cell_key = if let Some(index) = root_index.filter(|_| counts[&path.to_lowercase()] > 1) {
                let epoch = current_epoch.checked_add(1).ok_or("JPDC capture epoch exceeded")?;
                Some(format!("{CELL_OCCURRENCE_ROOT}{epoch}/{index}.jpdc"))
            } else { None };
            if path.to_lowercase().starts_with(OCCURRENCE_ROOT) {
                return Err("reserved internal JPDC path".into());
            }
            if copies.len() >= BATCH_LIMIT {
                return Err("too many JPDC recipes in one background change".into());
            }
            if let Some(copy) = copies
                .iter()
                .find(|copy: &&Copy| copy.path.eq_ignore_ascii_case(&path))
            {
                if initial_timeline != copy.initial_timeline {
                    return Err("repeated JPDC capture in an ordered background change".into());
                }
                if !initial_timeline {
                    continue;
                }
            }
            let recipe = effect_booster::read_capture_recipe(root, wsn, &path)?;
            let origin = (recipe.clip[0].max(0) as u32, recipe.clip[1].max(0) as u32);
            let size = (
                if recipe.clip[2] <= 0 {
                    WIDTH
                } else {
                    recipe.clip[2] as u32
                },
                if recipe.clip[3] <= 0 {
                    HEIGHT
                } else {
                    recipe.clip[3] as u32
                },
            );
            if size.0 > WIDTH * 2 || size.1 > HEIGHT * 2 || size.0 * size.1 > WIDTH * HEIGHT {
                return Err("JPDC crop dimensions exceed the pixel limit".into());
            }
            let alias = recipe
                .alias
                .map(|name| effect_booster::relative(&path, &name, 0))
                .transpose()?;
            if alias.as_ref().is_some_and(|name| {
                name.to_lowercase().starts_with(OCCURRENCE_ROOT)
                    || !matches!(
                        effect_booster::extension(name).as_str(),
                        "bmp" | "png" | "gif" | "jpg" | "jpeg"
                    )
            }) {
                return Err("JPDC capture alias must use a raster image extension".into());
            }
            bytes += (size.0 * size.1 * 4) as usize * (1 + usize::from(alias.is_some()) + usize::from(cell_key.is_some()));
            if bytes > BYTE_LIMIT {
                return Err("JPDC capture batch exceeds its memory limit".into());
            }
            let mode = effective_mode(recipe.mode, default_mode, old_mode)?;
            copies.push(Copy {
                path,
                alias,
                mode,
                origin,
                size,
                initial_timeline,
                ordered,
                root_index: root_index.filter(|_| cell_key.is_some()),
                cell_key,
            });
        }
        if copies.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self {
            id: next_id(),
            copies,
            playback: None,
            backdrop_paths: None,
            best_effort: false,
            ordered_images: None,
        }))
    }

    pub(crate) fn read_playback(
        root: &Path,
        wsn: Option<&crate::wsn::Files>,
        paths: &[&str],
        captures: &Captures,
        initial_capture: Option<Self>,
    ) -> Result<Option<Self>> {
        if let Some(plan) = initial_capture {
            if !captures.blend_capture || !plan.copies.iter().all(|copy| copy.initial_timeline) {
                return Err("unsupported mixed JPDC and animated JPY1 capture".into());
            }
            return Ok(Some(Self {
                backdrop_paths: Some(Rc::new(
                    paths.iter().map(|path| (*path).to_owned()).collect(),
                )),
                best_effort: false,
                ..plan
            }));
        }
        if captures.blend_capture && effect_booster::needs_backdrop(root, wsn, paths, captures)? {
            return Ok(Some(Self {
                id: next_id(),
                copies: Vec::new(),
                playback: None,
                best_effort: false,
                ordered_images: None,
                backdrop_paths: Some(Rc::new(
                    paths.iter().map(|path| (*path).to_owned()).collect(),
                )),
            }));
        }
        Ok(
            effect_booster::playback(root, wsn, paths.iter().copied(), captures, None)?
                .map(Self::playback),
        )
    }

    pub(crate) fn playback(plan: crate::eb_timeline::Plan) -> Self {
        Self {
            id: 0,
            copies: Vec::new(),
            playback: Some(plan),
            backdrop_paths: None,
            best_effort: false,
            ordered_images: None,
        }
    }

    pub(crate) fn awaits_backdrop(&self) -> bool {
        self.backdrop_paths.is_some()
    }

    pub(crate) fn is_initial_timeline_capture(&self) -> bool {
        self.copies.iter().any(|copy| copy.initial_timeline)
    }

    pub(crate) fn allow_legacy_redisplay_fallback(&mut self) {
        self.best_effort = true;
    }

    pub(crate) fn ordered_len(&self) -> usize {
        self.copies.len()
    }

    pub(crate) fn install_ordered(
        &self,
        index: usize,
        path: &str,
        stage: &[u8],
        temporal: &[u8],
        assets: &mut Captures,
    ) -> Result<()> {
        let copy = self
            .copies
            .get(index)
            .filter(|copy| copy.path.eq_ignore_ascii_case(path))
            .ok_or("unexpected JPDC recipe in ordered playback")?;
        let buffer = match copy.mode {
            1 => Some(stage),
            2 => Some(temporal),
            _ => None,
        };
        Self::install_copies(std::slice::from_ref(copy), buffer, assets, index == 0)?;
        if let Some(key) = &copy.cell_key {
            assets.remember_occurrence(key, &copy.path)?;
        }
        Ok(())
    }

    pub(crate) fn direct_cell_key(&self, root: usize) -> Option<&str> {
        self.copies.iter().find(|copy| copy.root_index == Some(root))
            .and_then(|copy| copy.cell_key.as_deref())
    }

    pub(crate) fn commit_ordered_images(&mut self, captures: &mut Captures) {
        if let Some(mut staged) = self.ordered_images.take() {
            // The resuming client negotiates presentation capabilities anew.
            staged.playback = captures.playback;
            staged.blend_capture = captures.blend_capture;
            staged.checkpoint_playback = captures.checkpoint_playback;
            staged.live_overlay = captures.live_overlay;
            staged.screen_overlay = captures.screen_overlay;
            *captures = staged;
        }
    }

    pub(crate) fn acknowledge_backdrop(
        &mut self,
        (id, w, h, encoded, live_overlay): (u64, u64, u64, &str, bool),
        root: &Path,
        wsn: Option<&crate::wsn::Files>,
        captures: &mut Captures,
    ) -> Result<bool> {
        let paths = self
            .backdrop_paths
            .as_ref()
            .ok_or("no pending EffectBooster backdrop")?;
        if id != self.id {
            return Err("stale or unknown EffectBooster backdrop ID".into());
        }
        if w != u64::from(WIDTH) || h != u64::from(HEIGHT) {
            return Err("invalid logical stage dimensions for EffectBooster backdrop".into());
        }
        let rgba = decode_frame(encoded)?;
        if rgba.chunks_exact(4).any(|pixel| pixel[3] != 255) {
            return Err("EffectBooster backdrop must be opaque logical stage RGBA".into());
        }
        let image = Image {
            w: WIDTH,
            h: HEIGHT,
            rgba,
        };
        let mut staged = captures.clone();
        staged.live_overlay = live_overlay;
        let mut ordered_images = None;
        let try_playback = || {
            if !self.copies.is_empty()
                && (self.copies.len() != 1 || self.copies[0].ordered || self.copies[0].mode != 1)
            {
                let (playback, captured) = effect_booster::ordered_capture_playback(
                    root,
                    wsn,
                    paths.iter().map(String::as_str),
                    &staged,
                    image,
                    self,
                )?;
                ordered_images = Some(captured);
                return playback.ok_or_else(|| "ordered JPDC needs a playback frame".into());
            }
            if !self.copies.is_empty() {
                self.install(Some(&image.rgba), &mut staged)?;
            }
            effect_booster::playback(
                root,
                wsn,
                paths.iter().map(String::as_str),
                &staged,
                Some(image),
            )?
            .ok_or_else(|| "EffectBooster backdrop no longer has a playback plan".into())
        };
        let playback = match try_playback() {
            Ok(playback) => playback,
            Err(_) if self.best_effort => return Ok(false),
            Err(error) => return Err(error),
        };
        self.playback = Some(playback);
        self.ordered_images = ordered_images;
        self.backdrop_paths = None;
        *captures = staged;
        Ok(true)
    }

    pub(crate) fn is_playback(&self) -> bool {
        self.playback.is_some()
    }

    pub(crate) fn acknowledge_playback(&mut self, id: u64, clicked: bool) -> Result<bool> {
        self.playback
            .as_mut()
            .ok_or("no pending EffectBooster frame")?
            .acknowledge(id, clicked)
    }

    pub(crate) fn needs_client(&self) -> bool {
        self.playback.is_some()
            || self.awaits_backdrop()
            || self.copies.iter().any(|copy| copy.mode != 3)
    }

    pub(crate) fn view(&self) -> Value {
        if let Some(playback) = &self.playback {
            return playback.view();
        }
        if self.awaits_backdrop() {
            return json!({
                "phase": "capture_stage", "finished": false, "can_save": false,
                "capture_kind": "effect_booster_backdrop", "capture_id": self.id,
                "capture_mode": 1, "capture_paths": [],
                "effect_booster_clear_overlay": true,
            });
        }
        json!({
            "phase": "capture_stage", "finished": false, "can_save": false, "capture_id": self.id,
            "capture_mode": self.copies.iter().filter(|copy| copy.mode != 3).map(|copy| copy.mode).max(),
            "capture_path": self.copies[0].path,
            "capture_paths": self.copies.iter().map(|copy| &copy.path).collect::<Vec<_>>(),
        })
    }

    pub(crate) fn acknowledge(
        &self,
        id: u64,
        w: u64,
        h: u64,
        encoded: &str,
        assets: &mut Captures,
    ) -> Result<()> {
        if self.playback.is_some() || id != self.id {
            return Err("stale or unknown JPDC capture ID".into());
        }
        if !self.needs_client() || w != u64::from(WIDTH) || h != u64::from(HEIGHT) {
            return Err("invalid logical stage dimensions for JPDC capture".into());
        }
        let pixels = decode_frame(encoded)?;
        self.install(Some(&pixels), assets)
    }

    pub(crate) fn install_white(&self, assets: &mut Captures) -> Result<()> {
        if self.needs_client() {
            return Err("logical stage pixels required for JPDC capture".into());
        }
        self.install(None, assets)
    }

    pub(crate) fn install(&self, buffer: Option<&[u8]>, assets: &mut Captures) -> Result<()> {
        Self::install_copies(&self.copies, buffer, assets, true)
    }

    fn install_copies(
        copies: &[Copy],
        buffer: Option<&[u8]>,
        assets: &mut Captures,
        bump_epoch: bool,
    ) -> Result<()> {
        let mut images = assets.images.clone();
        for copy in copies {
            let (w, h) = copy.size;
            let mut rgba = vec![255; (w * h * 4) as usize];
            if copy.mode != 3 {
                let frame = buffer.ok_or("missing logical stage pixels")?;
                let (x, y) = copy.origin;
                let rows = HEIGHT.saturating_sub(y).min(h);
                let columns = WIDTH.saturating_sub(x).min(w);
                if columns > 0 && rows > 0 {
                    let stride = (columns * 4) as usize;
                    for dy in 0..rows {
                        let start = ((y + dy) * WIDTH + x) as usize * 4;
                        let dest = (dy * w) as usize * 4;
                        rgba[dest..dest + stride].copy_from_slice(&frame[start..start + stride]);
                    }
                }
            }
            let image = Rc::new(Image { w, h, rgba });
            images.insert(copy.path.to_lowercase(), image.clone());
            if let Some(alias) = &copy.alias {
                images.insert(alias.to_lowercase(), image);
            }
        }
        if !Captures::within_limit(&images) {
            return Err("adventure JPDC virtual material limit exceeded".into());
        }
        assets.images = images;
        if bump_epoch {
            assets.epoch = assets
                .epoch
                .checked_add(1)
                .ok_or("JPDC capture epoch exceeded")?;
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
pub(crate) struct SavedPlan {
    source_revision: String,
    copies: Vec<Copy>,
    playback: Option<crate::eb_timeline::SavedPlayback>,
    backdrop_paths: Option<Rc<Vec<String>>>,
    best_effort: bool,
    ordered_images: Option<SavedCaptures>,
}

impl Plan {
    pub(crate) fn checkpoint(&self, scenario: &Path) -> Result<SavedPlan> {
        Ok(SavedPlan {
            source_revision: checkpoint::source_revision(scenario)?,
            copies: self.copies.clone(),
            playback: self.playback.as_ref().map(crate::eb_timeline::Plan::checkpoint).transpose()?,
            backdrop_paths: self.backdrop_paths.as_ref().map(|paths| {
                paths.iter().map(|path| effect_booster::relative("", path, 0)).collect::<Result<Vec<_>>>()
                    .map(Rc::new)
            }).transpose()?,
            best_effort: self.best_effort,
            ordered_images: self.ordered_images.as_ref().map(|images| images.checkpoint(scenario))
                .transpose()?.flatten(),
        })
    }
}

impl SavedPlan {
    pub(crate) fn restore(self, scenario: &Path) -> Result<Plan> {
        if self.source_revision != checkpoint::source_revision(scenario)? {
            return Err("EffectBooster scenario sources changed since suspension".into());
        }
        if self.copies.len() > BATCH_LIMIT
            || (self.playback.is_some() && self.backdrop_paths.is_some())
            || (self.ordered_images.is_some() && self.playback.is_none())
            || self.playback.is_none() && self.backdrop_paths.is_none()
                && !self.copies.iter().any(|copy| copy.mode != 3)
        {
            return Err("invalid EffectBooster checkpoint capture plan".into());
        }
        let valid_path = |path: &str| {
            !path.to_lowercase().starts_with(OCCURRENCE_ROOT)
                && effect_booster::relative("", path, 0).ok().as_deref() == Some(path)
        };
        let mut bytes = BYTE_LIMIT;
        for copy in &self.copies {
            let (w, h) = copy.size;
            if !valid_path(&copy.path) || effect_booster::extension(&copy.path) != "jpdc"
                || !matches!(copy.mode, 1..=3)
                || w == 0 || h == 0 || w > WIDTH * 2 || h > HEIGHT * 2
                || u64::from(w) * u64::from(h) > u64::from(WIDTH * HEIGHT)
                || copy.root_index.is_some() != copy.cell_key.is_some()
                || copy.cell_key.as_ref().is_some_and(|name| !name.starts_with(CELL_OCCURRENCE_ROOT)
                    || effect_booster::relative("", name, 0).ok().as_deref() != Some(name)
                    || effect_booster::extension(name) != "jpdc")
                || copy.alias.as_ref().is_some_and(|name| !valid_path(name)
                    || !matches!(effect_booster::extension(name).as_str(), "bmp"|"png"|"gif"|"jpg"|"jpeg"))
            {
                return Err("invalid EffectBooster checkpoint capture recipe".into());
            }
            bytes = bytes.checked_sub((w * h * 4) as usize * (1 + usize::from(copy.alias.is_some()) + usize::from(copy.cell_key.is_some())))
                .ok_or("EffectBooster checkpoint capture batch exceeds limit")?;
        }
        if self.backdrop_paths.as_ref().is_some_and(|paths| paths.is_empty() || paths.len() > 4096
            || paths.iter().any(|path| !valid_path(path) || !matches!(effect_booster::extension(path).as_str(), "jpy1"|"jpdc")))
        {
            return Err("invalid EffectBooster checkpoint backdrop recipe".into());
        }
        Ok(Plan {
            id: next_id(), copies: self.copies,
            playback: self.playback.map(crate::eb_timeline::SavedPlayback::restore).transpose()?,
            backdrop_paths: self.backdrop_paths, best_effort: self.best_effort,
            ordered_images: self.ordered_images.map(|images| images.restore(scenario)).transpose()?,
        })
    }
}

fn effective_mode(authored: i32, default: u8, old_mode: bool) -> Result<u8> {
    match authored {
        0 => Ok(default),
        1 => Ok(if old_mode { 1 } else { 2 }),
        2 | 3 => Ok(authored as u8),
        _ => Err("unsupported JPDC copy mode".into()),
    }
}

fn decode_frame(text: &str) -> Result<Vec<u8>> {
    // 632x420 RGBA has a byte count divisible by 3. The exact base64
    // size is fixed; MIME prefixes, whitespace, padding and URL forms are refused.
    if text.len() != FRAME_BYTES / 3 * 4 {
        return Err("invalid logical stage payload length".into());
    }
    fn digit(byte: u8) -> Result<u8> {
        match byte {
            b'A'..=b'Z' => Ok(byte - b'A'),
            b'a'..=b'z' => Ok(byte - b'a' + 26),
            b'0'..=b'9' => Ok(byte - b'0' + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err("invalid logical stage base64".into()),
        }
    }
    let mut pixels = Vec::with_capacity(FRAME_BYTES);
    for group in text.as_bytes().chunks_exact(4) {
        let (a, b, c, d) = (
            digit(group[0])?,
            digit(group[1])?,
            digit(group[2])?,
            digit(group[3])?,
        );
        pixels.extend_from_slice(&[(a << 2) | (b >> 4), (b << 4) | (c >> 2), (c << 6) | d]);
    }
    Ok(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn copy_mode_defaults_and_version_override() {
        assert_eq!(effective_mode(0, 2, false).unwrap(), 2);
        assert_eq!(effective_mode(0, 1, false).unwrap(), 1);
        assert_eq!(effective_mode(1, 1, false).unwrap(), 2);
        assert_eq!(effective_mode(1, 1, true).unwrap(), 1);
        assert_eq!(effective_mode(2, 1, true).unwrap(), 2);
        assert_eq!(effective_mode(3, 2, true).unwrap(), 3);
        assert!(effective_mode(4, 2, true).is_err());
    }
}
