//! Background cells, composition, and state updates for scenario views.

use super::*;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct BackgroundLayer {
    x: i32,
    y: i32,
    width: u32,
    height: i32,
    mask: bool,
    foreground: bool,
    // WSN cells use numeric layers shared with menu and character cards.
    // Older checkpoints and Classic/NEXT keep their original two-plane flag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    layer: Option<i32>,
    content: BackgroundContent,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) enum BackgroundContent {
    Image(String),
    EmbeddedImage {
        data: Rc<[u8]>,
        path: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        variants: Vec<crate::wsn_art::Variant>,
    },
    PartyPortrait(u8),
    WsnPartyPortrait {
        number: u8,
        expand: bool,
        smoothing: Option<bool>,
    },
    Text {
        text: String,
        font: String,
        size: u32,
        rgba: [u8; 4],
        style: u8,
        border: Option<(u8, [u8; 4], u32)>,
        #[serde(default)]
        antialias: bool,
    },
    Color {
        blend: u8,
        gradient: u8,
        rgba: [u8; 4],
        end_rgba: Option<[u8; 4]>,
    },
}

impl BackgroundLayer {
    fn covers_area(&self) -> bool {
        !self.foreground && self.layer.unwrap_or(0) == 0 && !self.mask && self.has_full_area_size()
    }

    fn has_full_area_size(&self) -> bool {
        (self.x, self.y, self.width, self.height) == (0, 0, 632, 420)
    }

    fn bounds_view(&self) -> Value {
        json!({
            "x": self.x, "y": self.y,
            "width": self.width, "height": self.height,
        })
    }

    fn view(&self, expanded_text: Option<&str>) -> Value {
        let mut view = self.bounds_view();
        view["mask"] = json!(self.mask);
        view["foreground"] = json!(self.foreground);
        if let Some(layer) = self.layer { view["layer"] = json!(layer); }
        match &self.content {
            BackgroundContent::Image(path) => view["image_path"] = json!(path),
            BackgroundContent::EmbeddedImage { data, path, variants } => {
                view["kind"] = json!("embedded_image");
                view["image_bytes"] = json!(data);
                if !variants.is_empty() { view["image_variants"] = json!(variants); }
                if let Some(path) = path {
                    view["image_path"] = json!(path);
                }
            }
            BackgroundContent::PartyPortrait(number)
            | BackgroundContent::WsnPartyPortrait { number, .. } => {
                view["kind"] = json!("party_portrait");
                view["member_slot"] = json!(number.checked_sub(1));
                if let BackgroundContent::WsnPartyPortrait {
                    expand, smoothing, ..
                } = &self.content
                {
                    view["expand"] = json!(expand);
                    if let Some(smoothing) = smoothing {
                        view["smoothing"] = json!(smoothing);
                    }
                }
            }
            BackgroundContent::Text {
                text,
                font,
                size,
                rgba,
                style,
                border,
                antialias,
            } => {
                view["kind"] = json!("text");
                view["text"] = json!(expanded_text.unwrap_or(text));
                view["font"] = json!(font);
                view["font_size"] = json!(size);
                view["rgba"] = json!(rgba);
                view["style"] = json!(style);
                if let Some((kind, rgba, width)) = border {
                    view["border"] = json!({"kind":kind,"rgba":rgba,"width":width});
                }
                if *antialias {
                    view["antialias"] = json!(true);
                }
            }
            BackgroundContent::Color {
                blend,
                gradient,
                rgba,
                end_rgba,
            } => {
                view["kind"] = json!("color");
                view["blend"] = json!(blend);
                view["gradient"] = json!(gradient);
                view["rgba"] = json!(rgba);
                if let Some(end_rgba) = end_rgba {
                    view["end_rgba"] = json!(end_rgba);
                }
            }
        }
        view
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct BackgroundCell {
    flag: String,
    name: String,
    layer: Option<BackgroundLayer>,
    classic_visible: Option<bool>,
    classic_text_fixed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wsn_text: Option<WsnText>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    jpdc_result: Option<String>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct WsnText {
    refresh_names: bool,
    #[serde(default)]
    names: BTreeMap<String, String>,
}

impl WsnText {
    pub(crate) fn new(refresh_names: bool) -> Self {
        Self {
            refresh_names,
            names: BTreeMap::new(),
        }
    }
}

pub(crate) struct BackgroundVariables<'a> {
    pub(crate) flags: Option<&'a HashMap<String, Flag>>,
    pub(crate) steps: Option<&'a HashMap<String, ClassicStep>>,
    pub(crate) common: Option<&'a crate::wsn_expression::Variables>,
}

impl BackgroundVariables<'_> {
    fn expand<'a>(&'a self, text: &str, names: impl Fn(&str) -> Option<&'a str>) -> Option<String> {
        let markers: &[_] = if self.common.is_some() {
            &['%', '$', '@', '#']
        } else {
            &['%', '$', '#']
        };
        text.contains(markers).then(|| {
            scenario::expand_variables(text, markers, |marker, name| match marker {
                '%' => Some(Cow::Borrowed(self.flags?.get(name)?.label())),
                '$' => Some(Cow::Borrowed(self.steps?.get(name)?.label())),
                '@' => Some(Cow::Owned(self.common?.get(name)?.display())),
                '#' => names(name).map(Cow::Borrowed),
                _ => None,
            })
        })
    }
}

impl BackgroundCell {
    pub(crate) fn wsn(
        flag: String,
        name: String,
        content: BackgroundContent,
        bounds: (i32, i32, u32, i32),
        mask: bool,
        layer: i32,
        wsn_text: Option<WsnText>,
    ) -> Self {
        let (x, y, width, height) = bounds;
        Self {
            flag,
            name,
            layer: Some(BackgroundLayer {
                x,
                y,
                width,
                height,
                mask,
                foreground: layer > 200,
                layer: Some(layer),
                content,
            }),
            classic_visible: None,
            classic_text_fixed: false,
            wsn_text,
            jpdc_result: None,
        }
    }

    pub(crate) fn capture_recipe_path(
        &self,
        flag_enabled: impl FnOnce(&str) -> bool,
    ) -> Option<&str> {
        if !self.is_visible(flag_enabled) {
            return None;
        }
        self.effect_recipe_path()
    }

    pub(crate) fn capture_recipe_on_reveal(
        &self,
        flag_enabled: impl FnOnce(&str) -> bool,
    ) -> Option<&str> {
        if self.classic_visible != Some(false) || self.flag.is_empty() || !flag_enabled(&self.flag)
        {
            return None;
        }
        self.effect_recipe_path()
    }

    pub(crate) fn effect_recipe_path(&self) -> Option<&str> {
        let path = match &self.layer.as_ref()?.content {
            BackgroundContent::Image(path) => path,
            _ => return None,
        };
        Path::new(path)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("jpdc") || ext.eq_ignore_ascii_case("jpy1"))
            .then_some(path)
    }

    fn is_effect_booster(&self) -> bool {
        let path = match self.layer.as_ref().map(|layer| &layer.content) {
            Some(BackgroundContent::Image(path))
            | Some(BackgroundContent::EmbeddedImage {
                path: Some(path), ..
            }) => path,
            _ => return false,
        };
        is_effect_booster_path(path)
    }

    fn is_visible(&self, flag_enabled: impl FnOnce(&str) -> bool) -> bool {
        self.layer.is_some()
            && (self.flag.is_empty()
                || self
                    .classic_visible
                    .unwrap_or_else(|| flag_enabled(&self.flag)))
    }
}

impl BackgroundContent {
    fn embedded_image(image: &[u8]) -> Option<Self> {
        let (data, path) = embedded_image_parts(image);
        (!data.is_empty()).then(|| Self::EmbeddedImage {
            data: Rc::from(data),
            path,
            variants: Vec::new(),
        })
    }
}

pub(super) fn embedded_image_parts(image: &[u8]) -> (&[u8], Option<String>) {
    image
        .strip_suffix(b":INNER_BINARY_IMAGE")
        .and_then(|image| {
            let split = image.iter().rposition(|&byte| byte == 0)?;
            let path = std::str::from_utf8(&image[split + 1..]).ok()?;
            Some((&image[..split], Some(path.to_owned())))
        })
        .unwrap_or((image, None))
}

fn is_reset_image(layer: &BackgroundLayer) -> bool {
    match &layer.content {
        BackgroundContent::Image(path) => !path.is_empty(),
        BackgroundContent::EmbeddedImage { .. } => true,
        _ => false,
    }
}

pub(crate) fn compose_background(
    backgrounds: &mut Vec<Rc<BackgroundCell>>,
    cells: &[Rc<BackgroundCell>],
    next: bool,
) {
    let mut cells = cells.iter().cloned();
    if let Some(mut first) = cells.next() {
        if first.name.is_empty()
            && first.layer.as_ref().is_some_and(|layer| {
                // NEXT treats the first full backdrop as opaque even if it has a mask.
                layer.has_full_area_size()
                    && layer.layer.unwrap_or(0) == 0
                    && is_reset_image(layer)
                    && if next { !layer.foreground } else { !layer.mask }
            })
        {
            backgrounds.clear();
            if !first.flag.is_empty() || first.layer.as_ref().is_some_and(|layer| layer.mask) {
                let cell = Rc::make_mut(&mut first);
                cell.flag.clear();
                if let Some(layer) = &mut cell.layer {
                    layer.mask = false;
                }
            }
        }
        backgrounds.push(first);
        backgrounds.extend(cells);
    }
}

/// Bind the result of every repeated direct JPDC root to its actual cell.
/// Preserve the authored source path for later redisplay and re-capture.
pub(crate) fn captured_backgrounds(
    previous: &[Rc<BackgroundCell>], cells: &[Rc<BackgroundCell>],
    recipe_indices: &[usize], plan: &crate::jpdc::Plan,
    replacement_target: Option<Vec<Rc<BackgroundCell>>>, reveal_only: bool, next: bool,
) -> Vec<Rc<BackgroundCell>> {
    let mut mapped = cells.to_vec();
    // A newly captured direct cell must not accidentally keep its old key.
    for (ordinal, &index) in recipe_indices.iter().enumerate() {
        let key = plan.direct_cell_key(ordinal);
        if cells[index].jpdc_result.is_some() || key.is_some() {
            Rc::make_mut(&mut mapped[index]).jpdc_result = key.map(str::to_owned);
        }
    }
    if reveal_only || replacement_target.is_some() {
        let mut backgrounds = replacement_target.unwrap_or_else(|| previous.to_vec());
        for (old, new) in cells.iter().zip(mapped) {
            if !Rc::ptr_eq(old, &new) {
                if let Some(cell) = backgrounds.iter_mut().find(|cell| Rc::ptr_eq(cell, old)) {
                    *cell = new;
                }
            }
        }
        backgrounds
    } else {
        let mut backgrounds = previous.to_vec();
        compose_background(&mut backgrounds, &mapped, next);
        backgrounds
    }
}

pub(crate) fn is_effect_booster_path(path: &str) -> bool {
    Path::new(path).extension().is_some_and(|extension| {
        ["jpy1", "jptx", "jpdc"]
            .iter()
            .any(|kind| extension.eq_ignore_ascii_case(kind))
    })
}

pub(crate) fn move_wsn_background(
    backgrounds: &mut [Rc<BackgroundCell>],
    movement: &crate::wsn::BackgroundMove,
) -> bool {
    if movement.name.is_empty() {
        return false;
    }
    let mut changed = false;
    for cell in backgrounds {
        if cell.name != movement.name
            || (movement.ignore_effect_booster && cell.is_effect_booster())
        {
            continue;
        }
        let Some(layer) = Rc::make_mut(cell).layer.as_mut() else {
            continue;
        };
        let signed = |v: i64| v.clamp(i32::MIN.into(), i32::MAX.into()) as i32;
        let x = signed(movement.position[0].apply(layer.x.into()));
        let y = signed(movement.position[1].apply(layer.y.into()));
        let width = movement.size[0]
            .apply(layer.width.into())
            .clamp(0, u32::MAX.into()) as u32;
        let height = signed(movement.size[1].apply(layer.height.into())).max(0);
        changed |= (layer.x, layer.y, layer.width, layer.height) != (x, y, width, height);
        (layer.x, layer.y, layer.width, layer.height) = (x, y, width, height);
    }
    changed
}

pub(crate) fn replace_wsn_background(
    backgrounds: &mut Vec<Rc<BackgroundCell>>,
    files: &crate::wsn::Files,
    name: &str,
    cells: &[crate::wsn::Background],
    ignore_effect_booster: bool,
) -> Result<Option<Vec<Rc<BackgroundCell>>>, String> {
    if name.is_empty() {
        return Ok(None);
    }
    let matches = |cell: &Rc<BackgroundCell>| {
        cell.name == name && !(ignore_effect_booster && cell.is_effect_booster())
    };
    let Some(index) = backgrounds.iter().position(matches) else {
        return Ok(None);
    };
    let replacements = if cells.is_empty() {
        Vec::new()
    } else {
        crate::wsn::read_backgrounds(files, cells, ignore_effect_booster)?
    };
    backgrounds.retain(|cell| !matches(cell));
    backgrounds.splice(index..index, replacements.iter().cloned());
    Ok(Some(replacements))
}

/// Only decorative, opaque, full-stage backdrops can be safely cropped. Include
/// hidden authored cells so a display flag does not change the viewport framing.
pub(crate) fn background_requires_stage_frame(cells: &[Rc<BackgroundCell>]) -> bool {
    cells.iter().any(|cell| {
        cell.layer.as_ref().is_some_and(|layer| {
            !layer.covers_area()
                || cell.is_effect_booster()
                || matches!(
                    layer.content,
                    BackgroundContent::Text { .. }
                        | BackgroundContent::PartyPortrait(..)
                        | BackgroundContent::WsnPartyPortrait { .. }
                )
        })
    })
}

pub(crate) fn write_background_view(
    view: &mut Value,
    cells: &[Rc<BackgroundCell>],
    flag_enabled: impl Fn(&str) -> bool,
    variables: &BackgroundVariables<'_>,
    next: Option<&NextVariables>,
) {
    view["scene_frame_required"] =
        json!(view["scene_frame_required"] == true || background_requires_stage_frame(cells));
    let layers: Vec<_> = cells
        .iter()
        .filter(|cell| cell.is_visible(&flag_enabled))
        .filter_map(|cell| cell.layer.as_ref().map(|layer| (cell, layer)))
        .collect();
    if let [(cell, layer)] = layers.as_slice() {
        if let BackgroundContent::Image(path) = &layer.content {
            if layer.covers_area() {
                view["background"] = json!({
                    "image_path": cell.jpdc_result.as_deref().unwrap_or(path), "x": layer.x, "y": layer.y,
                    "width": layer.width, "height": layer.height,
                });
            }
        }
    }
    if !layers.is_empty() {
        view["background_layers"] = Value::Array(
            layers
                .into_iter()
                .map(|(cell, layer)| {
                    let expanded = match (&cell.wsn_text, &layer.content) {
                        (Some(wsn), BackgroundContent::Text { text, .. }) => {
                            variables.expand(text, |name| {
                                wsn.names
                                    .get(&name.to_ascii_lowercase())
                                    .map(String::as_str)
                            })
                        }
                        (None, BackgroundContent::Text { text, .. }) => {
                            next.map(|vars| vars.expand_text(text, true))
                        }
                        _ => None,
                    };
                    let mut view = layer.view(expanded.as_deref());
                    if let Some(path) = &cell.jpdc_result { view["image_path"] = json!(path); }
                    view
                })
                .collect(),
        );
    }
}

pub(crate) fn redisplay_backgrounds<'a>(
    cells: &mut [Rc<BackgroundCell>],
    variables: &BackgroundVariables<'_>,
    mut names: impl FnMut(&str) -> ClassicBackgroundNames<'a>,
) {
    for cell in cells {
        let visible = cell.flag.is_empty()
            || variables
                .flags
                .and_then(|flags| flags.get(&cell.flag))
                .is_none_or(|flag| flag.value);
        let update_text = visible
            && (!cell.classic_text_fixed
                || cell.wsn_text.as_ref().is_some_and(|wsn| wsn.refresh_names));
        if cell.classic_visible == Some(visible) && !update_text {
            continue;
        }
        let cell = Rc::make_mut(cell);
        cell.classic_visible = Some(visible);
        if update_text {
            if let Some(BackgroundLayer {
                content: BackgroundContent::Text { text, .. },
                ..
            }) = &mut cell.layer
            {
                if let Some(wsn) = &mut cell.wsn_text {
                    if text.contains('#') {
                        let names = names(text);
                        wsn.names = ["m", "r", "u", "y", "t", "c"]
                            .into_iter()
                            .filter_map(|key| {
                                names
                                    .lookup(key)
                                    .map(|value| (key.to_owned(), value.to_owned()))
                            })
                            .collect();
                    }
                } else {
                    let names = names(text);
                    if let Some(expanded) = variables.expand(text, |name| names.lookup(name)) {
                        *text = expanded;
                    }
                }
            }
            cell.classic_text_fixed = true;
        }
    }
}

pub(crate) struct ClassicBackgroundNames<'a> {
    selected: Option<&'a str>,
    random: Option<&'a str>,
    unselected: Option<&'a str>,
    inn: Option<&'a str>,
    party: Option<Cow<'a, str>>,
    card: Option<&'a str>,
}

impl<'a> ClassicBackgroundNames<'a> {
    pub(super) fn lookup(&self, key: &str) -> Option<&str> {
        let value = match key.as_bytes()[0].to_ascii_lowercase() {
            b'm' => self.selected,
            b'r' => self.random,
            b'u' => self.unselected,
            b'y' => self.inn,
            b't' => self.party.as_deref(),
            b'c' => self.card,
            _ => return None,
        };
        Some(value.unwrap_or_default())
    }
}

pub(crate) fn classic_background_names<'a>(
    text: &str,
    inn: &'a InnState,
    status: &[MemberStatus],
    selected_slot: Option<u8>,
    selected: Option<&'a str>,
    card: Option<&'a str>,
) -> ClassicBackgroundNames<'a> {
    let members = inn.party.members.as_deref();
    let random = |exclude| {
        [false, true]
            .into_iter()
            .find_map(|all| {
                let mut slots = event::classic_member_candidates(status, members, all);
                slots.retain(|&slot| Some(slot) != exclude);
                random_slot(&slots)
            })
            .and_then(|slot| inn.party.member_name(slot))
    };
    let has_marker = |letter: u8| {
        text.as_bytes()
            .windows(2)
            .any(|pair| pair[0] == b'#' && pair[1].eq_ignore_ascii_case(&letter))
    };
    ClassicBackgroundNames {
        selected,
        random: has_marker(b'r').then(|| random(None)).flatten(),
        unselected: has_marker(b'u').then(|| random(selected_slot)).flatten(),
        inn: inn.name.as_deref(),
        party: inn.party.display_name(inn.party.member_name(0)),
        card,
    }
}

// CWXEditor readBgImage and convInheritCellsR. Support the whole-area image
// replacement, while reading the other cells so unrelated events can still run.
pub(crate) fn read_classic_backgrounds(
    input: &mut &[u8],
) -> Result<Vec<Rc<BackgroundCell>>, String> {
    let count = read_i32(input, "classic background count")?;
    if count < 0 {
        return Err("invalid classic background count".into());
    }
    let classic_text = |input: &mut &[u8], label| decode(read_field(input, label)?);
    let classic_number = |input: &mut &[u8], label| {
        u32::try_from(read_i32(input, label)?).map_err(|_| format!("invalid {label}"))
    };
    let mut cells = Vec::new();
    for _ in 0..count {
        let x = read_i32(input, "classic background x")?;
        let y = read_i32(input, "classic background y")?;
        let raw_width = read_i32(input, "classic background width")?;
        let height = read_i32(input, "classic background height")?;
        let mut foreground = false;
        let mut named_image = false;
        let (width, mask, content) = match raw_width {
            0..=59_999 => {
                let path = classic_text(input, "classic image cell path")?;
                let mask = byte(input, "classic image cell mask")? != 0;
                let content = (!path.is_empty()).then_some(BackgroundContent::Image(path));
                let width = if raw_width >= 40_000 {
                    raw_width % 10_000
                } else {
                    raw_width
                };
                (width, mask, content)
            }
            60_000..=69_999 => {
                let (mask, content) = match byte(input, "classic background cell kind")? {
                    0 => {
                        named_image = true;
                        let mask = byte(input, "classic image cell mask")? != 0;
                        foreground = byte(input, "classic image cell layer")? != 0;
                        let embedded = byte(input, "classic image cell source")? != 0;
                        let content = if embedded {
                            let length = number(input, "classic embedded image length")? as usize;
                            let image = take(input, length, "classic embedded image")?;
                            BackgroundContent::embedded_image(image)
                        } else {
                            let path = classic_text(input, "classic image cell path")?;
                            (!path.is_empty()).then_some(BackgroundContent::Image(path))
                        };
                        (mask, content)
                    }
                    2 => {
                        let mask = byte(input, "classic text cell mask")? != 0;
                        let text =
                            classic_text(input, "classic text cell text")?.replace("\r\n", "\n");
                        let font = classic_text(input, "classic text cell font")?;
                        let size = classic_number(input, "classic text cell font size")?;
                        let rgba = take(input, 4, "classic text cell color")?
                            .try_into()
                            .unwrap();
                        let style = byte(input, "classic text cell style")?;
                        let border = if style & 0x10 != 0 {
                            let kind = byte(input, "classic text cell border kind")?;
                            let rgba = take(input, 4, "classic text cell border color")?
                                .try_into()
                                .unwrap();
                            let width = classic_number(input, "classic text cell border width")?;
                            Some((kind, rgba, width))
                        } else {
                            None
                        };
                        take(input, 10, "classic text cell additional options")?;
                        (
                            mask,
                            Some(BackgroundContent::Text {
                                text,
                                font,
                                size,
                                rgba,
                                style,
                                border,
                                antialias: false,
                            }),
                        )
                    }
                    3 => {
                        let blend = byte(input, "classic color cell blend")?;
                        let gradient = byte(input, "classic color cell gradient")?;
                        let rgba = read_color_cell_rgba(input)?;
                        let end_rgba = (gradient != 0)
                            .then(|| read_color_cell_rgba(input))
                            .transpose()?;
                        (
                            blend == 1,
                            Some(BackgroundContent::Color {
                                blend,
                                gradient,
                                rgba,
                                end_rgba,
                            }),
                        )
                    }
                    4 => {
                        let mask = byte(input, "classic party portrait cell mask")? != 0;
                        let number = byte(input, "classic party portrait number")?;
                        let content = (1..=6)
                            .contains(&number)
                            .then_some(BackgroundContent::PartyPortrait(number));
                        (mask, content)
                    }
                    kind => return Err(format!("unsupported classic background cell kind {kind}")),
                };
                (raw_width - 60_000, mask, content)
            }
            _ => {
                return Err(format!(
                    "unsupported classic background width/version {raw_width}"
                ))
            }
        };
        let flag = if raw_width >= 40_000 {
            let flag = classic_text(input, "classic background flag")?;
            byte(input, "classic background options")?;
            flag
        } else {
            String::new()
        };
        let name = if named_image {
            let length = number(input, "classic image cell name length")? as usize;
            decode(take(input, length, "classic image cell name")?)?
        } else {
            String::new()
        };
        let layer = content.map(|content| BackgroundLayer {
            x,
            y,
            width: width as u32,
            height,
            mask,
            foreground,
            layer: None,
            content,
        });
        cells.push(Rc::new(BackgroundCell {
            flag,
            name,
            layer,
            classic_visible: None,
            classic_text_fixed: false,
            wsn_text: None,
            jpdc_result: None,
        }));
    }
    Ok(cells)
}

pub(super) fn read_backgrounds(input: &mut &[u8]) -> Result<Vec<Rc<BackgroundCell>>, String> {
    let count = number(input, "NEXT background count")?;
    let mut cells = Vec::new();
    for _ in 0..count {
        let x = read_i32(input, "NEXT background x")?;
        let y = read_i32(input, "NEXT background y")?;
        let width =
            u32::from_le_bytes(take(input, 4, "NEXT background width")?.try_into().unwrap());
        let width = width
            .checked_sub(70_000)
            .ok_or("unsupported NEXT background cell version")?;
        let height = read_i32(input, "NEXT background height")?;
        let (mask, foreground, content) = match byte(input, "NEXT background cell kind")? {
            0 => {
                let mask = byte(input, "NEXT image cell mask")? != 0;
                let foreground = byte(input, "NEXT image cell foreground")? != 0;
                let content = if byte(input, "NEXT embedded image flag")? != 0 {
                    let length = number(input, "NEXT embedded image size")? as usize;
                    BackgroundContent::embedded_image(take(input, length, "NEXT embedded image")?)
                } else {
                    let path = text(input, "NEXT image cell path")?;
                    (!path.is_empty()).then_some(BackgroundContent::Image(path))
                };
                (mask, foreground, content)
            }
            2 => {
                let mask = byte(input, "NEXT text cell mask")? != 0;
                let foreground = byte(input, "NEXT text cell foreground")? != 0;
                let body = text(input, "NEXT text cell text")?.replace('\r', "");
                let font = text(input, "NEXT text cell font")?;
                let size = number(input, "NEXT text cell font size")?;
                let rgba = take(input, 4, "NEXT text cell color")?.try_into().unwrap();
                let style = byte(input, "NEXT text cell style")?;
                let border = if style & 0x10 != 0 {
                    let kind = byte(input, "NEXT text cell border kind")?;
                    let rgba = take(input, 4, "NEXT text cell border color")?
                        .try_into()
                        .unwrap();
                    Some((kind, rgba, number(input, "NEXT text cell border width")?))
                } else {
                    None
                };
                take(input, 5, "NEXT text cell additional options")?;
                (
                    mask,
                    foreground,
                    Some(BackgroundContent::Text {
                        text: body,
                        font,
                        size,
                        rgba,
                        style,
                        border,
                        antialias: false,
                    }),
                )
            }
            3 => {
                let blend = byte(input, "NEXT color cell blend")?;
                let foreground = byte(input, "NEXT color cell foreground")? != 0;
                let gradient = byte(input, "NEXT color cell gradient")?;
                let rgba = read_color_cell_rgba(input)?;
                let end_rgba = if gradient != 0 {
                    Some(read_color_cell_rgba(input)?)
                } else {
                    None
                };
                (
                    blend == 1,
                    foreground,
                    Some(BackgroundContent::Color {
                        blend,
                        gradient,
                        rgba,
                        end_rgba,
                    }),
                )
            }
            4 => {
                let mask = byte(input, "NEXT party portrait cell mask")? != 0;
                let foreground = byte(input, "NEXT party portrait cell foreground")? != 0;
                let number = byte(input, "NEXT party portrait cell member number")?;
                (
                    mask,
                    foreground,
                    Some(BackgroundContent::PartyPortrait(number)),
                )
            }
            kind => return Err(format!("unsupported NEXT background cell kind {kind}")),
        };
        let flag = text(input, "NEXT background flag")?;
        let options = byte(input, "NEXT background options")?;
        let name = text(input, "NEXT background cell name")?;
        let layer = content
            .filter(|_| options == 0)
            .map(|content| BackgroundLayer {
                x,
                y,
                width,
                height,
                mask,
                foreground,
                layer: None,
                content,
            });
        cells.push(Rc::new(BackgroundCell {
            flag,
            name,
            layer,
            classic_visible: None,
            classic_text_fixed: false,
            wsn_text: None,
            jpdc_result: None,
        }));
    }
    Ok(cells)
}

fn read_color_cell_rgba(input: &mut &[u8]) -> Result<[u8; 4], String> {
    let [blue, green, red, alpha] = take(input, 4, "NEXT color cell color")? else {
        unreachable!()
    };
    Ok([*red, *green, *blue, *alpha])
}

impl EventState {
    pub(super) fn move_background(
        &mut self,
        area: &Area,
        name: &str,
        position: Option<&CoordinateTransform>,
        size: Option<&CoordinateTransform>,
    ) -> Result<(), String> {
        if name.is_empty() || (position.is_none() && size.is_none()) {
            return Ok(());
        }
        if self.backgrounds.iter().any(|cell| !cell.flag.is_empty()) {
            let _ = self.variables();
        }
        let mut visible_index = 0;
        let mut layers = Vec::new();
        for cell in &mut self.backgrounds {
            let visible = cell.is_visible(|name| {
                self.variables
                    .as_ref()
                    .and_then(|variables| variables.flags.get(name))
                    .is_some_and(|flag| flag.value)
            });
            let index = visible_index;
            visible_index += usize::from(visible);
            if cell.name != name {
                continue;
            }
            let Some(layer) = Rc::make_mut(cell).layer.as_mut() else {
                continue;
            };
            let from = visible.then(|| layer.bounds_view());
            let clamp_position =
                |value: i64| value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
            if let Some(position) = position {
                let (x, y) = position.apply(i64::from(layer.x), i64::from(layer.y));
                layer.x = clamp_position(x);
                layer.y = clamp_position(y);
            }
            if let Some(size) = size {
                let (width, height) = size.apply(i64::from(layer.width), i64::from(layer.height));
                layer.width = width.clamp(0, i64::from(u32::MAX)) as u32;
                layer.height = height.clamp(0, i64::from(i32::MAX)) as i32;
            }
            if let Some(from) = from {
                let to = layer.bounds_view();
                if from != to {
                    layers.push(json!({ "index": index, "from": from, "to": to }));
                }
            }
        }
        if !layers.is_empty() {
            self.record_movement(area, json!({ "kind": "background", "layers": layers }))?;
        }
        Ok(())
    }

    pub(super) fn replace_background(&mut self, name: &str, cells: &[Rc<BackgroundCell>]) {
        if !name.is_empty() {
            if let Some(index) = self.backgrounds.iter().position(|cell| cell.name == name) {
                self.backgrounds.retain(|cell| cell.name != name);
                self.backgrounds.splice(index..index, cells.iter().cloned());
            }
        }
    }

    pub(super) fn write_background_view(&mut self, view: &mut Value) {
        // A NEXT area may display variables before the first event reads them.
        let next = !self.classic && self.wsn_files.is_none();
        if self.variables.is_none()
            && self.backgrounds.iter().any(|cell| {
                !cell.flag.is_empty()
                    || next
                        && matches!(
                            cell.layer.as_ref().map(|layer| &layer.content),
                            Some(BackgroundContent::Text { text, .. }) if text.contains(['%', '$'])
                        )
            })
        {
            let _ = self.variables();
        }
        let variables = BackgroundVariables {
            flags: self.variables.as_ref().map(|variables| &variables.flags),
            steps: self.classic_steps.as_ref().ok(),
            common: self.wsn_files.as_ref().map(|_| &self.wsn_variables),
        };
        write_background_view(
            view,
            &self.backgrounds,
            |name| {
                variables
                    .flags
                    .and_then(|flags| flags.get(name))
                    .is_some_and(|flag| flag.value)
            },
            &variables,
            self.variables.as_ref().filter(|_| next),
        );
    }

    pub(super) fn redisplay_classic(&mut self) -> Result<(), String> {
        self.variables()?;
        let flags = &self.variables.as_ref().unwrap().flags;
        let slot = match self.selected {
            Some(Selected::Party(slot)) => Some(slot),
            _ => None,
        };
        let selected = match self.selected {
            Some(Selected::Party(slot)) => self.inn_state.party.member_name(slot),
            Some(Selected::Enemy(index)) => self
                .battle
                .as_ref()
                .and_then(|battle| battle.enemies.get(index))
                .map(|enemy| enemy.name.as_str()),
            Some(Selected::Companion(id)) => self
                .classic_companions
                .get(id)
                .map(|companion| companion.name.as_str()),
            None => None,
        };
        let card = self.card_activation.as_ref().and_then(CardActivation::name);
        let inn = &self.inn_state;
        let status = &self.status;
        redisplay_backgrounds(
            &mut self.backgrounds,
            &BackgroundVariables {
                flags: Some(flags),
                steps: self.classic_steps.as_ref().ok(),
                common: self.wsn_files.as_ref().map(|_| &self.wsn_variables),
            },
            |text| classic_background_names(text, inn, status, slot, selected, card),
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portrait_cell_checkpoints_keep_legacy_and_wsn_options() {
        let old = json!({"PartyPortrait": 2});
        let legacy: BackgroundContent = serde_json::from_value(old.clone()).unwrap();
        assert!(matches!(&legacy, BackgroundContent::PartyPortrait(2)));
        assert_eq!(serde_json::to_value(legacy).unwrap(), old);

        let authored = BackgroundContent::WsnPartyPortrait {
            number: 3,
            expand: true,
            smoothing: Some(false),
        };
        let loaded = serde_json::from_value(serde_json::to_value(authored).unwrap()).unwrap();
        assert!(matches!(
            loaded,
            BackgroundContent::WsnPartyPortrait {
                number: 3,
                expand: true,
                smoothing: Some(false)
            }
        ));
    }
    #[test]
    fn reads_background_layers_and_distinguishes_masked_images() {
        let mut cell = vec![1];
        cell.extend(0_i32.to_le_bytes()); // x
        cell.extend(0_i32.to_le_bytes()); // y
        cell.extend(70_632_u32.to_le_bytes());
        cell.extend(420_i32.to_le_bytes());
        cell.extend([0, 0, 0, 0]); // External unmasked background image.
        cell.extend([9]);
        cell.extend(b"Scene.bmp");
        cell.extend([0, 0, 0]);

        let mut input = cell.as_slice();
        let cells = read_backgrounds(&mut input).unwrap();
        let image = cells[0].layer.as_ref().unwrap();
        assert_eq!(image.view(None)["image_path"], "Scene.bmp");
        assert!(image.covers_area());
        assert!(input.is_empty());
        assert!(read_backgrounds(&mut &cell[..cell.len() - 1]).is_err());

        cell[18] = 1; // Masked images may retain prior layers.
        let cells = read_backgrounds(&mut cell.as_slice()).unwrap();
        assert!(!cells[0].layer.as_ref().unwrap().covers_area());
    }
}
