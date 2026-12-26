//! Bounded static EffectBooster compositions. This renderer never writes files or runs scripts.
use flate2::{write::ZlibEncoder, Compression};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const MAX_SCRIPT: usize = 128 * 1024;
const MAX_FILE: usize = 4 * 1024 * 1024;
const MAX_PNG: usize = 2 * 1024 * 1024;
const MAX_SIDE: u32 = 2048;
const MAX_PIXELS: u32 = 1024 * 1024;
// A resized temporary layer is clipped to the stage before it is published.
// Keep a separate cap for in-memory zooms, not for decoded or saved images.
const MAX_ZOOM_PIXELS: u32 = 2 * MAX_PIXELS;
// Timed authored frames need to load/clone and compose a logical-stage image.
// Grant only bounded per-frame work, independently of the ordinary static budget.
const TIMED_FRAME_PIXELS: u32 = 2 * crate::jpdc::WIDTH * crate::jpdc::HEIGHT;
const TIMED_TOTAL_PIXELS: u32 = 32 * 1024 * 1024;
// Several independent timed background cells may form a single opening.
// Keep the static-image allowance at 32 Mi pixels; give the acknowledged
// playback batch its own finite bound, in addition to clipping/draw limits.
const TIMED_PLAYBACK_PIXELS: u32 = 96 * 1024 * 1024;
// A frame can traverse multiple named parts and nested recipes before it
// produces one acknowledged image. Budget that finite work separately from
// the published-frame limit, including nested and static parts; retain
// depth, file, and pixel limits.
const STATIC_SECTION_WORK: u32 = 128;
const PLAYBACK_SECTION_WORK: u32 = 2048;
type Result<T> = std::result::Result<T, String>;
type Section = HashMap<String, String>;
type LoadResult<T> = std::result::Result<T, LoadError>;

#[derive(Debug, PartialEq, Eq)]
enum LoadError {
    MissingResource,
    MissingDirectory,
    MissingSections,
    Invalid(String),
}

impl From<String> for LoadError {
    fn from(message: String) -> Self {
        Self::Invalid(message)
    }
}

impl From<&str> for LoadError {
    fn from(message: &str) -> Self {
        Self::Invalid(message.into())
    }
}

impl From<LoadError> for String {
    fn from(error: LoadError) -> Self {
        match error {
            LoadError::MissingResource => "missing EffectBooster resource".into(),
            LoadError::MissingDirectory => "missing EffectBooster resource directory".into(),
            LoadError::MissingSections => "missing EffectBooster sections".into(),
            LoadError::Invalid(message) => message,
        }
    }
}

pub(crate) fn playback<'a>(
    root: &Path,
    wsn: Option<&crate::wsn::Files>,
    paths: impl IntoIterator<Item = &'a str>,
    captures: &crate::jpdc::Captures,
    backdrop: Option<Image>,
) -> Result<Option<crate::eb_timeline::Plan>> {
    Ok(playback_impl(root, wsn, paths, captures, backdrop, None)?.0)
}

pub(crate) fn ordered_capture_playback<'a>(
    root: &Path,
    wsn: Option<&crate::wsn::Files>,
    paths: impl IntoIterator<Item = &'a str>,
    captures: &crate::jpdc::Captures,
    backdrop: Image,
    capture: &crate::jpdc::Plan,
) -> Result<(Option<crate::eb_timeline::Plan>, crate::jpdc::Captures)> {
    let (timeline, captured) =
        playback_impl(root, wsn, paths, captures, Some(backdrop), Some(capture))?;
    Ok((timeline, captured.ok_or("ordered JPDC was not reached")?))
}

fn playback_impl<'a>(
    root: &Path,
    wsn: Option<&crate::wsn::Files>,
    paths: impl IntoIterator<Item = &'a str>,
    captures: &crate::jpdc::Captures,
    backdrop: Option<Image>,
    ordered: Option<&crate::jpdc::Plan>,
) -> Result<(
    Option<crate::eb_timeline::Plan>,
    Option<crate::jpdc::Captures>,
)> {
    let mut renderer = Renderer::new(root, wsn, captures)?;
    renderer.ordered = ordered;
    renderer.timed_pixel_budget = TIMED_PLAYBACK_PIXELS;
    if backdrop.is_some() {
        // A complete logical-stage recipe can legitimately combine several
        // full-size retouches with a second timed layer (still bounded).
        renderer.pixel_budget = 16 * 1024 * 1024;
    }
    renderer.timeline = Some(crate::eb_timeline::Builder::new(backdrop));
    for path in paths {
        let path = relative("", path, 0)?;
        let kind = extension(&path);
        if kind == "jpdc" && ordered.is_some() {
            // A direct cell captures from the same logical canvas as nested
            // recipes, without resetting the transient sprite or recipe cache.
            renderer.recipe_capture_prefix = None;
            renderer.recipe_capture_index = 0;
            renderer.image(&path, MaterialDirectory::Scenario, false, 0)?;
            continue;
        }
        if kind != "jpy1" {
            continue;
        }
        let animated = renderer.has_animation(&path, MaterialDirectory::Scenario, 0)?;
        if animated || ordered.is_some() {
            renderer
                .timeline
                .as_mut()
                .unwrap()
                .new_recipe(ordered.is_some());
            renderer.cache = std::array::from_fn(|_| None);
            renderer.begin_recipe(&path);
            renderer.image(&path, MaterialDirectory::Scenario, false, 0)
                .map_err(|error| format!("{} ({path})", String::from(error)))?;
        }
    }
    if let Some(plan) = renderer.ordered {
        if renderer.ordered_index != plan.ordered_len() {
            return Err("ordered JPDC sequence was not fully reached".into());
        }
    }
    Ok((
        renderer
            .timeline
            .take()
            .map(crate::eb_timeline::Builder::finish)
            .transpose()?
            .flatten(),
        renderer.ordered_images,
    ))
}

pub(crate) fn needs_backdrop(
    root: &Path,
    wsn: Option<&crate::wsn::Files>,
    paths: &[&str],
    captures: &crate::jpdc::Captures,
) -> Result<bool> {
    let mut renderer = Renderer::new(root, wsn, captures)?;
    for path in paths.iter().filter(|name| extension(name) == "jpy1") {
        if renderer.has_timing(&relative("", path, 0)?, MaterialDirectory::Scenario, 0, true)? {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn render(
    summary: &Path,
    wsn: Option<&crate::wsn::Files>,
    path: &str,
    mask: bool,
    captures: &crate::jpdc::Captures,
) -> Result<(u32, u32, Vec<u8>)> {
    let path = relative("", path, 0)?;
    if path
        .to_lowercase()
        .starts_with(crate::jpdc::OCCURRENCE_ROOT)
    {
        return Err("reserved internal JPDC path".into());
    }
    if !matches!(extension(&path).as_str(), "jpy1" | "jptx" | "jpdc")
        && captures.get(&path).is_none()
    {
        return Err("unsupported EffectBooster image format".into());
    }
    let mut renderer = Renderer::new(
        summary.parent().ok_or("missing scenario directory")?,
        wsn,
        captures,
    )?;
    if extension(&path) == "jpy1" {
        renderer.begin_recipe(&path);
    }
    let image = renderer.image(&path, MaterialDirectory::Scenario, mask, 0)?;
    let png = image.png()?;
    Ok((image.w, image.h, png))
}

struct Renderer<'a> {
    root: PathBuf,
    wsn: Option<&'a crate::wsn::Files>,
    captures: &'a crate::jpdc::Captures,
    file_budget: usize,
    pixel_budget: u32,
    timed_pixel_budget: u32,
    timed_frame_credit: u32,
    steps: u32,
    legacy_section_duplicates: bool,
    active: HashSet<(MaterialDirectory, String)>,
    cache: [Option<Image>; 8],
    timeline: Option<crate::eb_timeline::Builder>,
    ordered: Option<&'a crate::jpdc::Plan>,
    ordered_index: usize,
    ordered_images: Option<crate::jpdc::Captures>,
    recipe_capture_prefix: Option<String>,
    recipe_capture_index: usize,
}

#[derive(Clone)]
pub(crate) struct Image {
    pub(crate) w: u32,
    pub(crate) h: u32,
    pub(crate) rgba: Vec<u8>,
}

fn dimensions(w: u32, h: u32) -> Result<u32> {
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE || w * h > MAX_PIXELS {
        return Err("EffectBooster image dimensions exceed limit".into());
    }
    Ok(w * h)
}

pub(crate) struct JpdcRecipe {
    pub(crate) clip: [i32; 4],
    pub(crate) alias: Option<String>,
    pub(crate) mode: i32,
}

pub(crate) fn read_capture_recipe(
    root: &Path,
    wsn: Option<&crate::wsn::Files>,
    path: &str,
) -> Result<JpdcRecipe> {
    let empty = crate::jpdc::Captures::default();
    let mut loader = Renderer::new(root, wsn, &empty)?;
    let bytes = loader.read(path, MaterialDirectory::Scenario, MAX_SCRIPT)?;
    // Authored default.jpdc files also use the legacy bare "init" sentinel.
    let bare_init = bytes
        .split(|byte| byte.is_ascii_whitespace())
        .filter(|part| !part.is_empty())
        .eq([b"init".as_slice()]);
    let config = if bytes.iter().all(|byte| byte.is_ascii_whitespace()) || bare_init {
        Vec::new()
    } else {
        parse(&bytes, None)?
    };
    let empty = Section::new();
    let init = config
        .iter()
        .find(|(name, _)| name == "jpdc:init")
        .map_or(&empty, |(_, sec)| sec);
    Ok(JpdcRecipe {
        clip: list(init, "clip", [0, 0, 632, 420])?,
        alias: init
            .get("savefilename")
            .filter(|name| !name.is_empty())
            .cloned(),
        mode: int(init, "copymode", 0),
    })
}

/// Discover nested capture sources in a static composition before executing its cell.
/// Dynamic recipes need the separate, ordered EffectBooster timeline.
pub(crate) fn capture_sources<'a>(
    root: &Path,
    wsn: Option<&crate::wsn::Files>,
    paths: impl IntoIterator<Item = &'a str>,
    allow_initial: bool,
) -> Result<Vec<(String, u8, bool, bool)>> {
    let empty = crate::jpdc::Captures::default();
    let mut loader = Renderer::new(root, wsn, &empty)?;
    if allow_initial {
        loader.steps = PLAYBACK_SECTION_WORK;
    }
    let mut out = Vec::new();
    let paths = paths.into_iter().map(|path| relative("", path, 0))
        .collect::<Result<Vec<_>>>()?;
    // All captures in a timed background change must execute in cell order,
    // including direct JPDC cells and static JPY1 before the first animation.
    let mut timed_batch = false;
    if allow_initial {
        for path in &paths {
            if extension(path) == "jpy1"
                && loader.has_animation(path, MaterialDirectory::Scenario, 0)?
            {
                timed_batch = true;
            }
        }
    }
    let mut direct = HashSet::new();
    for (index, path) in paths.iter().enumerate() {
        if timed_batch && extension(path) == "jpdc" && !direct.insert(path.to_lowercase()) {
            // A direct background cell has only its path as image identity.
            // Do not pretend two different captures of that path are identical.
            return Err("repeated direct JPDC cell in a timed background change".into());
        }
        loader.find_captures(
            path,
            2,
            timed_batch,
            0,
            &mut out,
            allow_initial && index == 0,
            timed_batch,
        )?;
    }
    for name in direct {
        if out.iter().filter(|(path, _, _, _)| path.eq_ignore_ascii_case(&name)).count() != 1 {
            return Err("direct JPDC also captured elsewhere in a timed background change".into());
        }
    }
    Ok(out)
}

impl<'a> Renderer<'a> {
    fn find_captures(
        &mut self,
        path: &str,
        mode: u8,
        temporal: bool,
        depth: u8,
        out: &mut Vec<(String, u8, bool, bool)>,
        initial: bool,
        ordered: bool,
    ) -> Result<()> {
        if depth > 6 {
            return Err("excessive nested JPDC capture search".into());
        }
        self.step()?;
        match extension(path).as_str() {
            "jpdc" => {
                if temporal && !initial && !ordered {
                    return Err(
                        "JPDC in an animated JPY1 needs ordered EffectBooster playback".into(),
                    );
                }
                out.push((path.to_owned(), mode, temporal, ordered));
            }
            "jpy1" => {
                if !self.active.insert((MaterialDirectory::Scenario, path.to_lowercase())) {
                    // The regular raster request already reports cyclic recipes.
                    return Ok(());
                }
                let sections = match self
                    .read(path, MaterialDirectory::Scenario, MAX_SCRIPT)
                    .and_then(|bytes| parse(&bytes, Some(self.legacy_section_duplicates)))
                {
                    Ok(sections) => sections,
                    Err(LoadError::MissingResource | LoadError::MissingSections) => Vec::new(),
                    Err(reason) => return Err(reason.into()),
                };
                let init = sections
                    .iter()
                    .find(|(name, _)| name == "init")
                    .map(|(_, sec)| sec);
                let dirdepth = init.map_or(0, |sec| int(sec, "dirdepth", 0).clamp(0, 32) as usize);
                let dynamic = temporal
                    || sections
                        .iter()
                        .any(|(_, sec)| int(sec, "animation", 0) != 0 || int(sec, "wait", 0) != 0);
                // [init] loads before JPY1 initializes the named-part default.
                let mut pristine = initial && depth == 0;
                let mut safe_prefix = initial || ordered;
                let mut animated_canvas = false;
                // The init image loads first even when authored out of order.
                // Its temporary draw happens after all named parts.
                for (section, sec) in init.into_iter().map(|sec| ("init", sec)).chain(
                    sections
                        .iter()
                        .filter(|(name, _)| name != "init")
                        .map(|(name, sec)| (name.as_str(), sec)),
                ) {
                    let can_use_initial = pristine && section != "init";
                    let can_use_ordered = safe_prefix && !can_use_initial;
                    let default_mode = if section == "init" || animated_canvas {
                        2
                    } else {
                        1
                    };
                    let animation = int(sec, "animation", 0);
                    if section != "init" {
                        animated_canvas |= matches!(animation, 1..=3);
                        safe_prefix &= matches!(animation, 0..=4);
                    }
                    pristine &= section == "init"
                        && int(sec, "animation", 0) == 0
                        && int(sec, "wait", 0) == 0
                        && !sec.contains_key("filename");
                    let Some(file) = sec.get("filename") else {
                        continue;
                    };
                    if !matches!(extension(file).as_str(), "jpdc" | "jpy1") {
                        continue;
                    }
                    let up = match int(sec, "dirtype", 1) {
                        1 => 0,
                        4 => dirdepth,
                        6 => 1,
                        _ => continue,
                    };
                    let part = relative(path, file, up)?;
                    self.find_captures(
                        &part,
                        default_mode,
                        dynamic,
                        depth + 1,
                        out,
                        can_use_initial && extension(file) == "jpdc",
                        if extension(file) == "jpy1" {
                            can_use_initial || can_use_ordered
                        } else {
                            can_use_ordered
                        },
                    )?;
                }
                self.active.remove(&(MaterialDirectory::Scenario, path.to_lowercase()));
            }
            _ => {}
        }
        Ok(())
    }

    fn new(
        root: &Path,
        wsn: Option<&'a crate::wsn::Files>,
        captures: &'a crate::jpdc::Captures,
    ) -> Result<Self> {
        Ok(Self {
            root: root.canonicalize().map_err(|e| e.to_string())?,
            wsn,
            captures,
            file_budget: 12 * 1024 * 1024,
            pixel_budget: 8 * 1024 * 1024,
            timed_pixel_budget: TIMED_TOTAL_PIXELS,
            timed_frame_credit: 0,
            steps: if captures.playback { PLAYBACK_SECTION_WORK } else { STATIC_SECTION_WORK },
            legacy_section_duplicates: crate::event::ClassicCompatibility::load(root)
                .jpdc_before_1_30,
            active: HashSet::new(),
            cache: std::array::from_fn(|_| None),
            timeline: None,
            ordered: None,
            ordered_index: 0,
            ordered_images: None,
            recipe_capture_prefix: None,
            recipe_capture_index: 0,
        })
    }

    fn begin_recipe(&mut self, path: &str) {
        use sha2::{Digest, Sha256};
        self.recipe_capture_prefix = Some(format!(
            "{}{:x}/",
            crate::jpdc::OCCURRENCE_ROOT,
            Sha256::digest(path.to_lowercase())
        ));
        self.recipe_capture_index = 0;
    }

    fn has_animation(&mut self, name: &str, skin: MaterialDirectory, depth: u8) -> Result<bool> {
        self.has_timing(name, skin, depth, false)
    }

    fn has_timing(&mut self, name: &str, skin: MaterialDirectory, depth: u8, blend_only: bool) -> Result<bool> {
        if depth > 6 {
            return Ok(false);
        }
        self.step()?;
        let sections = match self
            .read(name, skin, MAX_SCRIPT)
            .and_then(|bytes| parse(&bytes, Some(self.legacy_section_duplicates)))
        {
            Ok(sections) => sections,
            Err(
                LoadError::MissingResource
                | LoadError::MissingSections
                | LoadError::MissingDirectory,
            ) => return Ok(false),
            Err(reason) => return Err(reason.into()),
        };
        if sections.iter().any(|(_, sec)| {
            let animation = int(sec, "animation", 0);
            if blend_only {
                matches!(animation, 1..=3) && matches!(int(sec, "paintmode", 0), 1 | 2)
            } else {
                animation != 0 || sec.get("filename").is_some_and(|name| is_wave(name))
            }
        }) {
            return Ok(true);
        }
        let dirdepth = sections
            .iter()
            .find(|(label, _)| label == "init")
            .map_or(0, |(_, sec)| int(sec, "dirdepth", 0).clamp(0, 32) as usize);
        for (_, sec) in &sections {
            if let Some(path) = sec.get("filename").filter(|p| extension(p) == "jpy1") {
                let (path, skin) = part_path(name, path, int(sec, "dirtype", 1), dirdepth, skin)?;
                if self.has_timing(&path, skin, depth + 1, blend_only)? {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn record_animation(&mut self, sec: &Section, image: Option<&Image>, init: bool) -> Result<()> {
        let animation = int(sec, "animation", 0);
        if animation == 0 || self.timeline.is_none() {
            return Ok(());
        }
        let paint = int(sec, "paintmode", 0);
        if !matches!(animation, 1..=4)
            || (animation != 4
                && matches!(paint, 1 | 2)
                && !self.timeline.as_ref().unwrap().has_backdrop())
        {
            return Err("unsupported EffectBooster timeline operation (mode or blend)".into());
        }
        let position = sec
            .contains_key("animeposition")
            .then(|| list(sec, "animeposition", [0, 0]))
            .transpose()?;
        let movement = sec
            .contains_key("animemove")
            .then(|| list(sec, "animemove", [0, 0]))
            .transpose()?;
        let clip = sec
            .contains_key("animeclip")
            .then(|| list(sec, "animeclip", [0; 4]))
            .transpose()?;
        let default = if init {
            [0, 0]
        } else {
            list(sec, "position", [0, 0])?
        };
        let image = image.filter(|_| int(sec, "paintmode", 0) != 4);
        self.timeline
            .as_mut()
            .unwrap()
            .add(crate::eb_timeline::Draw {
                animation,
                wait: int(sec, "wait", 0),
                image,
                position,
                movement,
                default,
                clip,
                speed: int(sec, "animespeed", 0).clamp(0, 255) as u8,
                paint,
            })
    }

    fn charge(&mut self, w: u32, h: u32) -> Result<()> {
        self.charge_pixels(dimensions(w, h)?)
    }

    fn charge_pixels(&mut self, pixels: u32) -> Result<()> {
        let timed = pixels
            .min(self.timed_frame_credit)
            .min(self.timed_pixel_budget);
        self.pixel_budget = self
            .pixel_budget
            .checked_sub(pixels - timed)
            .ok_or("EffectBooster pixel work limit exceeded")?;
        self.timed_frame_credit -= timed;
        self.timed_pixel_budget -= timed;
        Ok(())
    }

    fn read(&mut self, name: &str, skin: MaterialDirectory, limit: usize) -> LoadResult<Vec<u8>> {
        let limit = limit.min(self.file_budget);
        let bytes = if skin != MaterialDirectory::Scenario {
            let kind = if matches!(extension(name).as_str(), "jpy1" | "jptx" | "jpdc") {
                crate::material::MaterialKind::EffectScript
            } else if is_wave(name) {
                // The authored dirtype=2 is Table, not the ordinary Sound/Wave root.
                crate::material::MaterialKind::TableWave
            } else {
                crate::material::MaterialKind::Image
            };
            if skin == MaterialDirectory::EffectBooster {
                crate::material::read_skin_effect_relative(name, kind, limit)?
            } else {
                crate::material::read_shared_relative(name, kind, limit)?
            }
                .ok_or(LoadError::MissingResource)?
        } else if let Some(wsn) = self.wsn {
            wsn.read(name, limit)?.ok_or(LoadError::MissingResource)?
        } else {
            read_directory_asset(&self.root, name, limit)?
        };
        if bytes.len() > limit {
            return Err("EffectBooster input byte limit exceeded".into());
        }
        self.file_budget -= bytes.len();
        Ok(bytes)
    }

    fn wave(
        &mut self,
        parent: &str,
        name: &str,
        dirtype: i32,
        dirdepth: usize,
        in_skin: MaterialDirectory,
    ) -> Result<()> {
        if self.timeline.is_none() {
            return Ok(());
        }
        let asset = if dirtype == 5 {
            let name = relative("", name, 0)?;
            let limit = crate::eb_wav::MAX_WAV.min(self.file_budget);
            let asset =
                crate::material::read_shared(&name, crate::material::MaterialKind::Wave, limit)
                    .map_err(LoadError::from)
                    .and_then(|asset| asset.ok_or(LoadError::MissingResource));
            if let Ok(bytes) = &asset {
                self.file_budget -= bytes.len();
            }
            asset
        } else {
            let (path, skin) = part_path(parent, name, dirtype, dirdepth, in_skin)?;
            self.read(&path, skin, crate::eb_wav::MAX_WAV)
        };
        match asset {
            Ok(bytes) => {
                crate::eb_wav::validate(&bytes)?;
                self.timeline.as_mut().unwrap().sound(&bytes)
            }
            // Reboot treats a missing asset as empty. Invalid files and path traversal
            // are separate errors, and any visible pixels still come from authored images.
            Err(LoadError::MissingResource | LoadError::MissingDirectory) => Ok(()),
            Err(reason) => Err(reason.into()),
        }
    }

    fn step(&mut self) -> Result<()> {
        self.steps = self
            .steps
            .checked_sub(1)
            .ok_or("EffectBooster section limit exceeded")?;
        Ok(())
    }

    fn image(&mut self, name: &str, skin: MaterialDirectory, mask: bool, depth: u8) -> LoadResult<Image> {
        self.step()?;
        let key = (skin, name.to_lowercase());
        if depth > 6 || !self.active.insert(key.clone()) {
            return Err("cyclic or excessive nested EffectBooster image".into());
        }
        let result = self.image_inner(name, skin, mask, depth);
        self.active.remove(&key);
        result
    }

    fn image_inner(&mut self, name: &str, skin: MaterialDirectory, mask: bool, depth: u8) -> LoadResult<Image> {
        let ext = extension(name);
        if skin == MaterialDirectory::Scenario {
            let capture_key = if ext == "jpdc" {
                self.recipe_capture_prefix.as_ref().map(|prefix| {
                    let index = self.recipe_capture_index;
                    self.recipe_capture_index += 1;
                    format!("{prefix}{index}.jpdc")
                })
            } else {
                None
            };
            if let Some(plan) = self.ordered.filter(|_| ext == "jpdc") {
                let images = self
                    .ordered_images
                    .get_or_insert_with(|| self.captures.clone());
                let timeline = self
                    .timeline
                    .as_ref()
                    .ok_or("missing ordered JPDC timeline")?;
                let (stage, temporal) = timeline.capture_pixels()?;
                if self.recipe_capture_index == 1 {
                    images.clear_occurrences(
                        self.recipe_capture_prefix
                            .as_deref()
                            .ok_or("missing ordered JPDC recipe context")?,
                    );
                }
                plan.install_ordered(self.ordered_index, name, stage, temporal, images)?;
                if let Some(key) = capture_key.as_deref() {
                    images.remember_occurrence(key, name)?;
                }
                self.ordered_index += 1;
            }
            let images = self.ordered_images.as_ref().unwrap_or(self.captures);
            if let Some(mut image) = capture_key
                .as_deref()
                .and_then(|key| images.get(key))
                .or_else(|| images.get(name))
                .cloned()
            {
                self.charge(image.w, image.h)?;
                if mask {
                    image.key();
                }
                return Ok(image);
            }
        }
        if ext == "jpdc" {
            return Err("JPDC image has not captured the logical stage".into());
        }
        if ext == "jpy1" {
            let legacy = self.legacy_section_duplicates;
            let sections = parse(&self.read(name, skin, MAX_SCRIPT)?, Some(legacy))?;
            let init = sections
                .iter()
                .find(|(name, _)| name == "init")
                .map(|(_, sec)| sec);
            let empty = Section::new();
            let init = init.unwrap_or(&empty);
            if ["flip", "mirror", "turn", "paintmode"]
                .iter()
                .any(|key| int(init, key, 0) != 0)
                || init.contains_key("clip")
            {
                return Err("unsupported EffectBooster transform on completed background".into());
            }
            let dirdepth = int(init, "dirdepth", 0).clamp(0, 32) as usize;
            let mut base = self
                .part(name, skin, init, true, dirdepth, depth)?
                .ok_or("empty EffectBooster background")?;
            for (label, sec) in &sections {
                if label == "init" {
                    continue;
                }
                self.step()?;
                if self.timeline.is_none()
                    && self.captures.playback
                    && int(sec, "visible", 1) == 0
                    && cache_index(int(sec, "savecache", 0)).is_none()
                    && self.hidden_part_has_no_replay_effect(name, skin, sec, dirdepth)
                {
                    continue;
                }
                // The ordinary final raster also replays visible sections after
                // playback. Scope the same allowance to this authored section,
                // never to an un-timed section or an arbitrary nested recipe.
                let previous_credit = std::mem::replace(
                    &mut self.timed_frame_credit,
                    if self.captures.playback
                        && matches!(int(sec, "animation", 0), 1..=3)
                        && (1..=60_000).contains(&int(sec, "wait", 0))
                    {
                        TIMED_FRAME_PIXELS
                    } else {
                        0
                    },
                );
                let result = (|| {
                    let part = self.part(name, skin, sec, false, dirdepth, depth)?;
                    self.record_animation(sec, part.as_ref(), false)?;
                    if let Some(part) = part {
                        if int(sec, "visible", 1) != 0 && int(sec, "paintmode", 0) != 4 {
                            let [x, y] = list(sec, "position", [0, 0])?;
                            // Many animated JPY1 parts are logical-stage size
                            // but their completed background is only 1–3 px.
                            // Charge and iterate the actual intersection.
                            if let Some((left, top, right, bottom)) = base.blit_bounds(&part, x, y) {
                                self.charge_pixels((right - left) * (bottom - top))?;
                                base.blit(&part, x, y, int(sec, "paintmode", 0));
                            }
                            if mask && !matches!(int(sec, "paintmode", 0), 1 | 2) {
                                crate::eb_retouch::mask_pattern(
                                    &mut base.rgba,
                                    base.w,
                                    base.h,
                                    int(sec, "mask", 0),
                                    [x, y, part.w as i32, part.h as i32],
                                )?;
                            }
                        }
                    }
                    Ok::<(), String>(())
                })();
                self.timed_frame_credit = previous_credit;
                result?;
            }
            let (colormap, filter) = (int(init, "colormap", 0), int(init, "filter", 0));
            apply_retouch(&mut base, colormap, filter)?;
            let (noise, point) = (int(init, "noise", 0), int(init, "noisepoint", 0));
            crate::eb_retouch::apply_noise(&mut base.rgba, base.w, base.h, noise, point)?;
            if int(init, "transparent", 0) != 0
                && permits_key(colormap, filter, noise, point, int(init, "paintmode", 0))
            {
                base.key();
            }
            self.record_animation(init, Some(&base), true)?;
            if mask {
                base.key();
            }
            return Ok(base);
        }
        if ext == "jptx" {
            let data = self.read(name, skin, MAX_SCRIPT)?;
            let (w, h, rgba) = crate::jptx::render(&data, mask)?;
            self.charge(w, h)?;
            if rgba.len() != (w * h * 4) as usize {
                return Err("invalid EffectBooster text pixels".into());
            }
            return Ok(Image { w, h, rgba });
        }
        if !matches!(ext.as_str(), "bmp" | "gif" | "png" | "jpg" | "jpeg") {
            return Err("unsupported EffectBooster image resource".into());
        }
        let data = self.read(name, skin, MAX_FILE)?;
        let mut image = native::decode(&data, |w, h| self.charge(w, h))?;
        if mask {
            image.key();
        }
        Ok(image)
    }

    fn hidden_part_has_no_replay_effect(
        &mut self,
        parent: &str,
        skin: MaterialDirectory,
        section: &Section,
        dirdepth: usize,
    ) -> bool {
        let filename = section.get("filename").map_or("", String::as_str);
        let extension = extension(filename);
        if extension == "jpy1" {
            // A child drawn only as an animation may have spent its entire
            // budget preparing temporary frames. On the completed raster it
            // can be skipped only if it cannot publish JPDC or change cache.
            let Ok((path, skin)) =
                part_path(parent, filename, int(section, "dirtype", 1), dirdepth, skin)
            else {
                return false;
            };
            let legacy = self.legacy_section_duplicates;
            return self
                .read(&path, skin, MAX_SCRIPT)
                .and_then(|bytes| parse(&bytes, Some(legacy)))
                .is_ok_and(|parts| {
                    parts.iter().all(|(_, part)| {
                        cache_index(int(part, "savecache", 0)).is_none()
                            && part.get("filename").is_none_or(|source| {
                                !matches!(self::extension(source).as_str(), "jpy1" | "jpdc")
                            })
                    })
                });
        }
        matches!(int(section, "animation", 0), 1..=3)
            && (filename.is_empty()
                || matches!(extension.as_str(), "bmp" | "gif" | "png" | "jpg" | "jpeg"))
    }

    fn part(
        &mut self,
        parent: &str,
        in_skin: MaterialDirectory,
        sec: &Section,
        base: bool,
        dirdepth: usize,
        depth: u8,
    ) -> Result<Option<Image>> {
        for key in ["exchange", "colorexchange"] {
            if int(sec, key, 0) != 0 {
                return Err(format!("unsupported static EffectBooster option: {key}"));
            }
        }
        for key in ["animation", "wait", "colormap", "filter", "noise", "mask"] {
            if int(sec, key, 0) != 0 && !self.captures.playback {
                return Err(format!("unsupported static EffectBooster option: {key}"));
            }
        }
        let mode = int(sec, "paintmode", 0);
        if !matches!(mode, 0..=4) {
            return Err("unsupported EffectBooster paint mode".into());
        }
        let name = sec.get("filename").filter(|n| !n.is_empty());
        let w_key = if base { "backwidth" } else { "width" };
        let h_key = if base { "backheight" } else { "height" };
        let width = int(sec, w_key, -1);
        let height = int(sec, h_key, -1);
        if base && sec.contains_key(w_key) && width < 0 {
            return Err("unsupported zero-output EffectBooster background".into());
        }
        let colorkey = int(sec, "transparent", i32::from(!base)) != 0;
        let loaded = if let Some(name) = name {
            let dirtype = int(sec, "dirtype", 1);
            if is_wave(name) {
                if !self.captures.playback {
                    return Err("unsupported static EffectBooster WAV".into());
                }
                self.wave(parent, name, dirtype, dirdepth, in_skin)?;
                // A sound loads an empty surface. Reboot leaves parts empty;
                // an init surface is then allocated at the authored/default background size.
                if !base || width == 0 || height == 0 {
                    return Ok(None);
                }
                let (w, h) = (
                    if width < 0 { 632 } else { width as u32 },
                    if height < 0 { 420 } else { height as u32 },
                );
                self.charge(w, h)?;
                return Ok(Some(Image {
                    w,
                    h,
                    rgba: [0, 0, 0, 255].repeat((w * h) as usize),
                }));
            }
            let (path, skin) = part_path(parent, name, dirtype, dirdepth, in_skin)?;
            match self.image(&path, skin, false, depth + 1) {
                Ok(image) => Some(image),
                // Like Reboot, a genuinely absent local source can use the
                // author's cache or its explicitly sized color surface.
                // Do not treat corrupt/nested-invalid data or lookup errors as
                // absence, nor invent a fallback for a shared-skin resource.
                Err(LoadError::MissingResource)
                    if skin == MaterialDirectory::Scenario
                        && (width >= 0 && height >= 0
                            || cache_index(int(sec, "loadcache", 0))
                                .is_some_and(|index| self.cache[index].is_some())) =>
                {
                    // An absent ZIP entry is already validated by Files::read.
                    // For a directory, also validate each existing ancestor:
                    // canonicalize of an absent leaf alone cannot distinguish
                    // a missing file from a dangling or escaping link.
                    if let Some(root) = self
                        .wsn
                        .map_or(Some(self.root.as_path()), |files| files.glyph_directory())
                    {
                        validate_missing_local(root, &path)?;
                    }
                    None
                }
                Err(error) => return Err(error.into()),
            }
        } else {
            None
        };
        let mut image = if let Some(image) = loaded {
            image
        } else if let Some(index) = cache_index(int(sec, "loadcache", 0)) {
            let Some(image) = self.cache[index].as_ref() else {
                return Ok(None);
            };
            let (w, h) = (image.w, image.h);
            self.charge(w, h)?;
            self.cache[index].as_ref().unwrap().clone()
        } else if base || width >= 0 && height >= 0 {
            let w = if width > 0 { width as u32 } else { 632 };
            let h = if height > 0 { height as u32 } else { 420 };
            self.charge(w, h)?;
            let color = color(sec, if base { "backcolor" } else { "color" })?;
            Image {
                w,
                h,
                rgba: color.repeat((w * h) as usize),
            }
        } else {
            return Ok(None);
        };
        let (colormap, filter) = (int(sec, "colormap", 0), int(sec, "filter", 0));
        if !base {
            apply_retouch(&mut image, colormap, filter)?;
        }
        if int(sec, "mirror", 0) != 0 {
            for row in image.rgba.chunks_exact_mut(image.w as usize * 4) {
                for x in 0..image.w as usize / 2 {
                    for c in 0..4 {
                        row.swap(x * 4 + c, (image.w as usize - 1 - x) * 4 + c);
                    }
                }
            }
        }
        if int(sec, "flip", 0) != 0 {
            let row = image.w as usize * 4;
            for y in 0..image.h as usize / 2 {
                for x in 0..row {
                    image
                        .rgba
                        .swap(y * row + x, (image.h as usize - 1 - y) * row + x);
                }
            }
        }
        let savecache = cache_index(int(sec, "savecache", 0));
        let mut deferred_key = None;
        if !base {
            let (noise, point) = (int(sec, "noise", 0), int(sec, "noisepoint", 0));
            crate::eb_retouch::apply_noise(&mut image.rgba, image.w, image.h, noise, point)?;
            if colorkey && permits_key(colormap, filter, noise, point, mode) {
                let [x, y, _, _] = list(sec, "clip", [0; 4])?;
                if savecache.is_some() {
                    // Store real per-pixel alpha, not this part's optional
                    // color key, so a later transparent=0 can clear the key.
                    deferred_key = Some(image.key_color(x, y));
                } else {
                    image.key_at(x, y);
                }
            }
        }
        let turn = int(sec, "turn", 0);
        if matches!(turn, 1 | 2) {
            self.charge(image.h, image.w)?;
            image = image.map(image.h, image.w, |x, y| {
                if turn == 1 {
                    (y, image.h - 1 - x)
                } else {
                    (image.w - 1 - y, x)
                }
            });
        } else if turn != 0 {
            return Err("unsupported EffectBooster rotate option".into());
        }
        if sec.contains_key("clip") {
            let [x, y, w, h] = list(sec, "clip", [0; 4])?;
            let (left, top) = (x.max(0), y.max(0));
            let (right, bottom) = (
                x.saturating_add(w).min(image.w as i32),
                y.saturating_add(h).min(image.h as i32),
            );
            if right <= left || bottom <= top {
                return Ok(None);
            }
            let (w, h) = ((right - left) as u32, (bottom - top) as u32);
            self.charge(w, h)?;
            image = image.map(w, h, |xx, yy| (xx + left as u32, yy + top as u32));
        }
        if width == 0 || height == 0 {
            return Ok(None);
        }
        let w = if width < 0 { image.w } else { width as u32 };
        let h = if height < 0 { image.h } else { height as u32 };
        if (w, h) != (image.w, image.h) {
            if int(sec, "smooth", 0) != 0 {
                return Err("unsupported EffectBooster smooth scaling".into());
            }
            if !base
                && matches!(int(sec, "animation", 0), 1..=3)
                && int(sec, "visible", 1) == 0
                && savecache.is_none()
            {
                self.charge_pixels(temporary_dimensions(w, h)?)?;
            } else {
                self.charge(w, h)?;
            }
            image = image.map(w, h, |x, y| (x * image.w / w, y * image.h / h));
        }
        if !base {
            let (noise, point) = (int(sec, "noise", 0), int(sec, "noisepoint", 0));
            crate::eb_retouch::mask_part(
                &mut image.rgba,
                image.w,
                image.h,
                int(sec, "mask", 0),
                colorkey && !permits_key(colormap, filter, noise, point, mode),
            )?;
        }
        if mode == 3 {
            let alpha = int(sec, "alpha", 0).clamp(0, 255) as u16;
            for pix in image.rgba.chunks_exact_mut(4) {
                pix[3] = (u16::from(pix[3]) * alpha / 255) as u8;
            }
        }
        if let Some(index) = savecache {
            self.charge(image.w, image.h)?;
            self.cache[index] = Some(image.clone());
        }
        if let Some(rgb) = deferred_key {
            image.key_rgb(rgb);
        }
        Ok(Some(image))
    }
}

fn is_wave(name: &str) -> bool {
    matches!(extension(name).as_str(), "wav" | "wave")
}

fn validate_missing_local(root: &Path, name: &str) -> Result<()> {
    let mut cursor = root.to_owned();
    for component in Path::new(name).components() {
        cursor.push(component);
        match std::fs::symlink_metadata(&cursor) {
            Ok(_) => {
                cursor = cursor.canonicalize().map_err(|err| err.to_string())?;
                if !cursor.starts_with(root) {
                    return Err("EffectBooster asset lies outside its material directory".into());
                }
                if !cursor.is_dir() {
                    return Err("EffectBooster missing asset ancestor is not a directory".into());
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err.to_string()),
        }
    }
    // A file appeared between lookup and validation. Do not substitute it.
    Err("EffectBooster missing asset could not be verified".into())
}

fn read_directory_asset(root: &Path, name: &str, limit: usize) -> LoadResult<Vec<u8>> {
    let root = root.canonicalize().map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            LoadError::MissingDirectory
        } else {
            LoadError::Invalid(err.to_string())
        }
    })?;
    let candidate = root.join(name);
    let path = candidate.canonicalize().map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            LoadError::MissingResource
        } else {
            LoadError::Invalid(err.to_string())
        }
    })?;
    if !path.starts_with(&root) || !path.is_file() {
        return Err("EffectBooster asset lies outside its material directory".into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > limit {
        return Err("EffectBooster input byte limit exceeded".into());
    }
    Ok(bytes)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum MaterialDirectory {
    Scenario,
    Table,
    EffectBooster,
}

fn part_path(
    parent: &str,
    name: &str,
    dirtype: i32,
    dirdepth: usize,
    in_skin: MaterialDirectory,
) -> Result<(String, MaterialDirectory)> {
    Ok(match dirtype {
        1 => (relative(parent, name, 0)?, in_skin),
        2 => (relative("", name, 0)?, MaterialDirectory::Table),
        3 => (relative("", name, 0)?, MaterialDirectory::EffectBooster),
        4 => (relative(parent, name, dirdepth)?, in_skin),
        6 => (relative(parent, name, 1)?, in_skin),
        _ => return Err("unsupported EffectBooster material directory type".into()),
    })
}

fn apply_retouch(image: &mut Image, colormap: i32, filter: i32) -> Result<()> {
    crate::eb_retouch::apply(&mut image.rgba, image.w, image.h, colormap, filter)
}

fn permits_key(colormap: i32, filter: i32, noise: i32, point: i32, paintmode: i32) -> bool {
    crate::eb_retouch::permits_colorkey(colormap, filter, paintmode)
        && crate::eb_retouch::noise_permits_colorkey(noise, point, paintmode)
}

fn cache_index(n: i32) -> Option<usize> {
    (1..=8).contains(&n).then(|| (n - 1) as usize)
}

pub(crate) fn relative(parent: &str, name: &str, up: usize) -> Result<String> {
    let s = name.replace('\\', "/");
    if s.is_empty() || s.starts_with('/') || s.contains([':', '\0']) || s.len() > 1024 {
        return Err("invalid EffectBooster resource path".into());
    }
    let mut dirs = parent
        .rsplit_once('/')
        .map_or(Vec::new(), |(p, _)| p.split('/').collect());
    for _ in 0..up {
        dirs.pop()
            .ok_or("EffectBooster material directory escapes scenario")?;
    }
    for part in s.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                dirs.pop()
                    .ok_or("EffectBooster resource escapes scenario")?;
            }
            _ if part.ends_with(['.', ' ']) => {
                return Err("invalid EffectBooster resource name".into())
            }
            _ => dirs.push(part),
        }
    }
    if dirs.is_empty() {
        return Err("empty EffectBooster resource path".into());
    }
    Ok(dirs.join("/"))
}

pub(crate) fn extension(path: &str) -> String {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

// Reboot executes each named occurrence, reusing the first definition (1.50)
// or last definition (pre-1.30). This rule is needed for duplicated JPY1 parts.
fn parse(bytes: &[u8], legacy_duplicates: Option<bool>) -> LoadResult<Vec<(String, Section)>> {
    let (text, _) = encoding_rs::SHIFT_JIS.decode_without_bom_handling(bytes);
    let mut sections: Vec<(String, Section)> = Vec::new();
    let mut current = None;
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        if let Some((label, _)) = line.strip_prefix('[').and_then(|s| s.split_once(']')) {
            if sections.len() >= 96 {
                return Err("too many EffectBooster sections".into());
            }
            let label = label.trim().to_ascii_lowercase();
            if legacy_duplicates.is_none()
                && sections.iter().any(|(existing, _)| *existing == label)
            {
                return Err("unsupported duplicate EffectBooster sections".into());
            }
            current = Some(sections.len());
            sections.push((label, Section::new()));
        } else if let Some((key, val)) = line.split_once(['=', ':']) {
            if let Some(index) = current {
                let value = val.trim();
                let value = value
                    .strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .unwrap_or(value);
                sections[index]
                    .1
                    .entry(key.trim().to_ascii_lowercase())
                    .or_insert_with(|| value.to_owned());
            }
        }
    }
    if sections.is_empty() {
        return Err(LoadError::MissingSections);
    }
    if let Some(legacy) = legacy_duplicates {
        // Keep each occurrence in sequence. A duplicated body has the same
        // values at every position, even if a different section lies between.
        let mut definitions: HashMap<String, Section> = HashMap::new();
        for (label, options) in &sections {
            if legacy {
                definitions.insert(label.clone(), options.clone());
            } else {
                definitions
                    .entry(label.clone())
                    .or_insert_with(|| options.clone());
            }
        }
        for (label, options) in &mut sections {
            *options = definitions[label].clone();
        }
    }
    Ok(sections)
}

fn temporary_dimensions(w: u32, h: u32) -> Result<u32> {
    match w.checked_mul(h) {
        Some(pixels)
            if w > 0 && h > 0 && w <= MAX_SIDE && h <= MAX_SIDE && pixels <= MAX_ZOOM_PIXELS =>
        {
            Ok(pixels)
        }
        _ => Err("EffectBooster temporary resize dimensions exceed limit".into()),
    }
}

#[cfg(test)]
mod jpy_section_tests {
    use super::*;

    #[test]
    fn absence_is_classified_without_changing_public_messages() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let missing = "__missing_effect_booster_fixture__/absent.jpy1";
        assert_eq!(
            read_directory_asset(root, missing, MAX_SCRIPT),
            Err(LoadError::MissingResource)
        );
        assert_eq!(
            read_directory_asset(&root.join(missing), "absent.jpy1", MAX_SCRIPT),
            Err(LoadError::MissingDirectory)
        );
        assert_eq!(
            parse(b"; empty recipe", None),
            Err(LoadError::MissingSections)
        );
        assert_eq!(
            read_directory_asset(root, "Cargo.toml", 1),
            Err(LoadError::Invalid(
                "EffectBooster input byte limit exceeded".into()
            ))
        );
        assert_eq!(
            String::from(LoadError::MissingSections),
            "missing EffectBooster sections"
        );
    }

    #[test]
    fn capture_timing_and_wave_keep_distinct_missing_policies() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let missing = "__missing_effect_booster_fixture__/absent.jpy1";
        let captures = crate::jpdc::Captures::default();
        let mut renderer = Renderer::new(root, None, &captures).unwrap();
        assert!(renderer
            .find_captures(missing, 2, false, 0, &mut Vec::new(), false, false)
            .is_ok());
        renderer.root = root.join("__missing_effect_booster_fixture__");
        assert!(!renderer.has_timing(missing, MaterialDirectory::Scenario, 0, false).unwrap());
        assert_eq!(
            renderer.find_captures("another.jpy1", 2, false, 0, &mut Vec::new(), false, false),
            Err("missing EffectBooster resource directory".into())
        );
        renderer.timeline = Some(crate::eb_timeline::Builder::new(None));
        assert!(renderer
            .wave("entry.jpy1", "missing.wav", 1, 0, MaterialDirectory::Scenario)
            .is_ok());
        // An unset/empty material root should behave as an empty skin rather
        // than a fatal error. The owner can supply the resource independently.
        assert!(!renderer
            .has_timing("__missing_eb_shared_fixture__.jpy1", MaterialDirectory::Table, 0, false)
            .unwrap());
        assert!(renderer
            .wave(
                "entry.jpy1",
                "__missing_eb_shared_fixture__.wav",
                5,
                0,
                MaterialDirectory::Scenario
            )
            .is_ok());
        assert_eq!(
            renderer.wave("entry.jpy1", "../outside.wav", 1, 0, MaterialDirectory::Scenario),
            Err("EffectBooster resource escapes scenario".into())
        );
    }

    #[test]
    fn transient_zoom_has_a_separate_bounded_pixel_limit() {
        assert!(dimensions(1264, 840).is_err());
        assert_eq!(temporary_dimensions(1264, 840).unwrap(), 1264 * 840);
        assert!(temporary_dimensions(5106, 3360).is_err());
        assert!(temporary_dimensions(2048, 2048).is_err());
        assert!(temporary_dimensions(u32::MAX, 2).is_err());
    }

    #[test]
    fn repeated_jpy_parts_keep_occurrences_and_use_the_era_specific_body() {
        let data = b"[init]\n[a]\nwidth=11\nwidth=99\n[b]\nwidth=22\n[a]\nwidth=33\n";
        for (old, expected) in [(false, 11), (true, 33)] {
            let parts = parse(data, Some(old)).unwrap();
            assert_eq!(
                parts
                    .iter()
                    .map(|(name, _)| name.as_str())
                    .collect::<Vec<_>>(),
                ["init", "a", "b", "a"]
            );
            assert_eq!(int(&parts[1].1, "width", 0), expected);
            assert_eq!(int(&parts[2].1, "width", 0), 22);
            assert_eq!(int(&parts[3].1, "width", 0), expected);
        }
        assert!(parse(data, None).is_err());
    }
}

fn number(s: &str) -> Option<i32> {
    let s = s.trim();
    s.strip_suffix("px").unwrap_or(s).parse().ok()
}
fn int(sec: &Section, key: &str, default: i32) -> i32 {
    sec.get(key).and_then(|s| number(s)).unwrap_or(default)
}
fn list<const N: usize>(sec: &Section, key: &str, default: [i32; N]) -> Result<[i32; N]> {
    match sec.get(key) {
        None => Ok(default),
        Some(s) => s
            .split(',')
            .map(number)
            .collect::<Option<Vec<_>>>()
            .and_then(|x| x.try_into().ok())
            .ok_or_else(|| format!("invalid EffectBooster {key}")),
    }
}
fn color(sec: &Section, key: &str) -> Result<[u8; 4]> {
    let value = sec.get(key).map_or("black", String::as_str);
    let rgb = match value.to_ascii_lowercase().as_str() {
        "black" => 0,
        "white" => 0xff_ff_ff,
        "red" => 0xff_00_00,
        "green" => 0x00_80_00,
        "lime" => 0x00_ff_00,
        "blue" => 0x00_00_ff,
        "maroon" => 0x80_00_00,
        "olive" => 0x80_80_00,
        "navy" => 0x00_00_80,
        "purple" => 0x80_00_80,
        "teal" => 0x00_80_80,
        "gray" => 0x80_80_80,
        "silver" => 0xc0_c0_c0,
        "yellow" => 0xff_ff_00,
        "fuchsia" => 0xff_00_ff,
        "aqua" => 0x00_ff_ff,
        hex => u32::from_str_radix(hex.trim_start_matches(['$', '#']), 16)
            .map_err(|_| "invalid EffectBooster color")?,
    };
    Ok([(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255])
}
impl Image {
    fn key(&mut self) {
        self.key_at(0, 0)
    }
    fn key_at(&mut self, x: i32, y: i32) {
        self.key_rgb(self.key_color(x, y));
    }
    fn key_color(&self, x: i32, y: i32) -> [u8; 3] {
        let index = if (0..self.w as i32).contains(&x) && (0..self.h as i32).contains(&y) {
            ((y as u32 * self.w + x as u32) * 4) as usize
        } else {
            0
        };
        self.rgba[index..index + 3].try_into().unwrap()
    }
    fn key_rgb(&mut self, rgb: [u8; 3]) {
        for p in self.rgba.chunks_exact_mut(4) {
            if p[..3] == rgb {
                p[3] = 0;
            }
        }
    }
    pub(crate) fn map(&self, w: u32, h: u32, coords: impl Fn(u32, u32) -> (u32, u32)) -> Self {
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let (xx, yy) = coords(x, y);
                let i = ((yy * self.w + xx) * 4) as usize;
                rgba.extend_from_slice(&self.rgba[i..i + 4]);
            }
        }
        Self { w, h, rgba }
    }
    fn blit_bounds(&self, part: &Self, x: i32, y: i32) -> Option<(u32, u32, u32, u32)> {
        let (x, y) = (i64::from(x), i64::from(y));
        let left = (-x).max(0).min(i64::from(part.w)) as u32;
        let top = (-y).max(0).min(i64::from(part.h)) as u32;
        let right = (i64::from(self.w) - x).clamp(0, i64::from(part.w)) as u32;
        let bottom = (i64::from(self.h) - y).clamp(0, i64::from(part.h)) as u32;
        (left < right && top < bottom).then_some((left, top, right, bottom))
    }

    pub(crate) fn blit(&mut self, part: &Self, x: i32, y: i32, mode: i32) {
        let Some((left, top, right, bottom)) = self.blit_bounds(part, x, y) else {
            return;
        };
        for yy in top..bottom {
            let dest_y = y + yy as i32;
            for xx in left..right {
                let dest_x = x + xx as i32;
                let src = ((yy * part.w + xx) * 4) as usize;
                let dst = ((dest_y as u32 * self.w + dest_x as u32) * 4) as usize;
                let p = &part.rgba[src..src + 4];
                let d = &mut self.rgba[dst..dst + 4];
                let sa = p[3] as u32;
                if sa == 0 {
                    continue;
                }
                let da = (d[3] as u32 * (255 - sa) + 127) / 255;
                let alpha = sa + da;
                for c in 0..3 {
                    let color = match mode {
                        1 => d[c].min(p[c]),
                        2 => d[c].saturating_add(p[c]),
                        _ => p[c],
                    };
                    d[c] = ((color as u32 * sa + d[c] as u32 * da + alpha / 2) / alpha) as u8;
                }
                d[3] = alpha as u8;
            }
        }
    }
    pub(crate) fn png(&self) -> Result<Vec<u8>> {
        self.encode_png(false)
    }

    /// Full-stage animations often contain photographic gradients. Predict
    /// rows before compression rather than retaining megabytes of redundant
    /// RGB samples across a finite sequence. Static raster responses keep
    /// their existing encoding; the decoded pixels are identical either way.
    pub(crate) fn timeline_png(&self) -> Result<Vec<u8>> {
        self.encode_png(true)
    }

    fn encode_png(&self, filtered: bool) -> Result<Vec<u8>> {
        let mut zlib = ZlibEncoder::new(Vec::new(), if filtered {
            Compression::default()
        } else {
            Compression::fast()
        });
        let stride = self.w as usize * 4;
        let mut sub = vec![0; if filtered { stride } else { 0 }];
        let mut up = sub.clone();
        let mut previous: Option<&[u8]> = None;
        for row in self.rgba.chunks_exact(stride) {
            let (kind, data) = if filtered {
                // PNG filter 1 (left) and 2 (above), scored by signed
                // residual magnitude. Equal scores prefer the simpler form.
                let mut raw_cost = 0u32;
                let mut sub_cost = 0u32;
                let mut up_cost = 0u32;
                for (i, &value) in row.iter().enumerate() {
                    sub[i] = value.wrapping_sub(if i >= 4 { row[i - 4] } else { 0 });
                    up[i] = value.wrapping_sub(previous.map_or(0, |prior| prior[i]));
                    raw_cost += u32::from((value as i8).unsigned_abs());
                    sub_cost += u32::from((sub[i] as i8).unsigned_abs());
                    up_cost += u32::from((up[i] as i8).unsigned_abs());
                }
                if sub_cost < raw_cost && sub_cost <= up_cost {
                    (1, sub.as_slice())
                } else if up_cost < raw_cost {
                    (2, up.as_slice())
                } else {
                    (0, row)
                }
            } else {
                (0, row)
            };
            zlib.write_all(&[kind])
                .and_then(|_| zlib.write_all(data))
                .map_err(|e| e.to_string())?;
            previous = Some(row);
        }
        let compressed = zlib.finish().map_err(|e| e.to_string())?;
        if compressed.len() > MAX_PNG {
            return Err("EffectBooster PNG output exceeds limit".into());
        }
        fn chunk(png: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
            png.extend_from_slice(&(data.len() as u32).to_be_bytes());
            png.extend_from_slice(kind);
            png.extend_from_slice(data);
            let mut crc = u32::MAX;
            for &b in kind.iter().chain(data) {
                crc ^= b as u32;
                for _ in 0..8 {
                    crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
                }
            }
            png.extend_from_slice(&(!crc).to_be_bytes());
        }
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut header = [0u8; 13];
        header[..4].copy_from_slice(&self.w.to_be_bytes());
        header[4..8].copy_from_slice(&self.h.to_be_bytes());
        header[8] = 8;
        header[9] = 6;
        chunk(&mut png, b"IHDR", &header);
        chunk(&mut png, b"IDAT", &compressed);
        chunk(&mut png, b"IEND", &[]);
        Ok(png)
    }
}

#[cfg(not(windows))]
mod native {
    use super::*;
    pub(super) fn decode(
        _data: &[u8],
        _check: impl FnOnce(u32, u32) -> Result<()>,
    ) -> Result<Image> {
        Err("EffectBooster image decoding is not available on this platform".into())
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::ffi::c_void;
    use std::ptr::{null_mut, NonNull};

    #[repr(C)]
    struct Startup {
        version: u32,
        callback: *mut c_void,
        suppress_thread: i32,
        suppress_codecs: i32,
    }
    #[repr(C)]
    struct Rect {
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    }
    #[repr(C)]
    struct Bitmap {
        width: u32,
        height: u32,
        stride: i32,
        format: i32,
        scan: *mut u8,
        reserved: usize,
    }
    #[link(name = "gdiplus")]
    extern "system" {
        fn GdiplusStartup(token: *mut usize, input: *const Startup, output: *mut c_void) -> i32;
        fn GdiplusShutdown(token: usize);
        fn GdipCreateBitmapFromStream(stream: *mut c_void, image: *mut *mut c_void) -> i32;
        fn GdipGetImageWidth(image: *mut c_void, width: *mut u32) -> i32;
        fn GdipGetImageHeight(image: *mut c_void, height: *mut u32) -> i32;
        fn GdipBitmapLockBits(
            image: *mut c_void,
            rect: *const Rect,
            flags: u32,
            format: i32,
            bitmap: *mut Bitmap,
        ) -> i32;
        fn GdipBitmapUnlockBits(image: *mut c_void, bitmap: *mut Bitmap) -> i32;
        fn GdipDisposeImage(image: *mut c_void) -> i32;
    }
    #[link(name = "shlwapi")]
    extern "system" {
        fn SHCreateMemStream(data: *const u8, length: u32) -> *mut c_void;
    }
    struct Runtime(usize);
    impl Drop for Runtime {
        fn drop(&mut self) {
            unsafe {
                GdiplusShutdown(self.0);
            }
        }
    }
    struct Stream(NonNull<c_void>);
    impl Drop for Stream {
        fn drop(&mut self) {
            // IStream extends IUnknown; Release is the third vtable entry.
            unsafe {
                type Release = unsafe extern "system" fn(*mut c_void) -> u32;
                let raw = self.0.as_ptr();
                let vtable = *(raw as *const *const *const c_void);
                let release: Release = std::mem::transmute(*vtable.add(2));
                release(raw);
            }
        }
    }
    struct Picture(NonNull<c_void>);
    impl Drop for Picture {
        fn drop(&mut self) {
            unsafe {
                GdipDisposeImage(self.0.as_ptr());
            }
        }
    }

    // Read the declared dimensions before handing the image to a native decoder.
    fn raster_dimensions(data: &[u8]) -> Option<(u32, u32)> {
        let le16 = |i| Some(u16::from_le_bytes(data.get(i..i + 2)?.try_into().ok()?) as u32);
        let le32 = |i| Some(u32::from_le_bytes(data.get(i..i + 4)?.try_into().ok()?));
        let be16 = |i| Some(u16::from_be_bytes(data.get(i..i + 2)?.try_into().ok()?) as u32);
        let be32 = |i| Some(u32::from_be_bytes(data.get(i..i + 4)?.try_into().ok()?));
        if data.starts_with(b"BM") {
            return match le32(14)? {
                12 => Some((le16(18)?, le16(20)?)),
                40.. => Some((le32(18)?, (le32(22)? as i32).unsigned_abs())),
                _ => None,
            };
        }
        if data.starts_with(b"\x89PNG\r\n\x1a\n") && data.get(12..16)? == b"IHDR" {
            return Some((be32(16)?, be32(20)?));
        }
        if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
            return Some((le16(6)?, le16(8)?));
        }
        if data.starts_with(b"\xff\xd8\xff") {
            let mut i = 2usize;
            for _ in 0..512 {
                if *data.get(i)? != 0xff {
                    break;
                }
                while data.get(i) == Some(&0xff) {
                    i += 1;
                }
                let marker = *data.get(i)?;
                i += 1;
                let len = be16(i)? as usize;
                if len < 2 || i.checked_add(len)? > data.len() {
                    return None;
                }
                if matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
                    if len < 7 {
                        return None;
                    }
                    return Some((be16(i + 5)?, be16(i + 3)?));
                }
                if matches!(marker, 0xda | 0xd9) {
                    break;
                }
                i += len;
            }
        }
        None
    }

    pub(super) fn decode(data: &[u8], check: impl FnOnce(u32, u32) -> Result<()>) -> Result<Image> {
        let (declared_w, declared_h) =
            raster_dimensions(data).ok_or("invalid EffectBooster raster header")?;
        check(declared_w, declared_h)?;
        let input = Startup {
            version: 1,
            callback: null_mut(),
            suppress_thread: 0,
            suppress_codecs: 1,
        };
        let mut token = 0;
        // Native handles are released in reverse order, and the stream lives through the image.
        unsafe {
            if GdiplusStartup(&mut token, &input, null_mut()) != 0 {
                return Err("could not start image decoder".into());
            }
            let _runtime = Runtime(token);
            let stream = Stream(
                NonNull::new(SHCreateMemStream(data.as_ptr(), data.len() as u32))
                    .ok_or("could not open image stream")?,
            );
            let mut ptr = null_mut();
            if GdipCreateBitmapFromStream(stream.0.as_ptr(), &mut ptr) != 0 {
                return Err("invalid EffectBooster raster".into());
            }
            let picture = Picture(NonNull::new(ptr).ok_or("empty image decoder handle")?);
            let (mut w, mut h) = (0, 0);
            if GdipGetImageWidth(picture.0.as_ptr(), &mut w) != 0
                || GdipGetImageHeight(picture.0.as_ptr(), &mut h) != 0
            {
                return Err("could not read image dimensions".into());
            }
            if (w, h) != (declared_w, declared_h) {
                return Err("unexpected EffectBooster raster dimensions".into());
            }
            let rect = Rect {
                x: 0,
                y: 0,
                width: w as i32,
                height: h as i32,
            };
            let mut bitmap = Bitmap {
                width: 0,
                height: 0,
                stride: 0,
                format: 0,
                scan: null_mut(),
                reserved: 0,
            };
            const ARGB: i32 = 0x26200a;
            if GdipBitmapLockBits(picture.0.as_ptr(), &rect, 1, ARGB, &mut bitmap) != 0 {
                return Err("could not decode raster pixels".into());
            }
            let output = if !bitmap.scan.is_null()
                && bitmap.width == w
                && bitmap.height == h
                && bitmap.stride.unsigned_abs() >= w * 4
                && bitmap.stride.unsigned_abs() <= w * 4 + 64
            {
                let mut rgba = Vec::with_capacity((w * h * 4) as usize);
                for row in 0..h {
                    let start = bitmap.scan.offset(row as isize * bitmap.stride as isize);
                    let row = std::slice::from_raw_parts(start, w as usize * 4);
                    for px in row.chunks_exact(4) {
                        rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                    }
                }
                Ok(Image { w, h, rgba })
            } else {
                Err("invalid decoded raster layout".into())
            };
            GdipBitmapUnlockBits(picture.0.as_ptr(), &mut bitmap);
            output
        }
    }
}
