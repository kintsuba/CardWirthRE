use std::borrow::Cow;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use encoding_rs::SHIFT_JIS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Format {
    Classic,
    Next,
    Wsn,
}

impl Format {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Classic => "Classic",
            Self::Next => "NEXT",
            Self::Wsn => "WSN",
        }
    }
}

/// Classic/NEXT authors deliberately start a variable name (or its final
/// hierarchy component) with '=' to trigger legacy save/reload initialization.
/// A literal '=' elsewhere, for example Map_(x,y)=(0,0), is not a marker.
pub(crate) fn reset_marked_resume_values<T>(
    saved: &mut HashMap<String, T>,
    defaults: &HashMap<String, T>,
    reset: impl Fn(&mut T, &T),
) -> bool {
    let mut marked = false;
    for (name, value) in saved {
        if name
            .rsplit('\\')
            .next()
            .is_some_and(|leaf| leaf.starts_with('='))
        {
            if let Some(initial) = defaults.get(name) {
                reset(value, initial);
                marked = true;
            }
        }
    }
    marked
}

/// Menu information and initial scenario variables.
#[derive(Debug)]
pub struct Summary {
    pub title: String,
    pub description: String,
    pub author: String,
    pub level_range: Option<(u32, u32)>,
    pub has_image: bool,
    pub(crate) skin_type: Option<String>,
    pub(crate) skin_name: Option<String>,
    pub(crate) required_coupons: Vec<String>,
    pub(crate) required_coupon_count: i32,
    pub start_area: i32,
    pub(crate) format: Format,
    pub next_variables: Result<NextVariables, String>,
    pub flags: Result<HashMap<String, Flag>, String>,
    pub steps: Result<HashMap<String, ClassicStep>, String>,
}

impl Summary {
    // An authored WSN Type can disambiguate worlds. Untyped Classic/NEXT/WSN
    // remain selectable, and old implicit inns retain their original behavior.
    pub(crate) fn skin_matches(&self, selection: Option<&crate::skin::Selection>) -> bool {
        match (self.skin_type.as_deref(), selection) {
            (Some(required), Some(skin)) => required == skin.world,
            _ => true,
        }
    }

    /// Reboot counts each listed condition at most once across the whole party,
    /// irrespective of the value of the coupon or the number of members holding it.
    pub(crate) fn requirements_met<'a>(&self, coupons: impl IntoIterator<Item = &'a str>) -> bool {
        if self.required_coupons.is_empty() || self.required_coupon_count <= 0 {
            return true;
        }
        let held: std::collections::HashSet<_> = coupons.into_iter().collect();
        self.required_coupons.iter().filter(|name| held.contains(name.as_str())).count()
            >= self.required_coupon_count as usize
    }
}

pub(crate) fn coupon_lines(value: &str) -> Vec<String> {
    value.split(['\r', '\n']).filter(|line| !line.is_empty()).map(str::to_owned).collect()
}

pub fn inspect(path: &Path) -> Result<Summary, String> {
    if crate::wsn::is_path(path) {
        return crate::wsn::inspect(path);
    }
    let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    if crate::debug_trace::source_tracking() {crate::debug_trace::source_loaded(path,"summary",&bytes);}
    parse_summary(&bytes).map_err(|error| format!("{}: {error}", path.display()))
}

pub(crate) const MAX_IMAGE_BYTES: usize = 2 * 1024 * 1024;
// Shared binary parser work allowance; Classic also charges embedded event records.
pub(crate) const MAX_EVENT_PARSE_WORK: usize = 65_536;

pub fn read_image(path: &Path) -> Result<Vec<u8>, String> {
    if crate::wsn::is_path(path) {
        return crate::wsn::read_image(path);
    }
    let read = || -> std::io::Result<Vec<u8>> {
        let mut file = File::open(path)?;
        let mut size = [0; 4];
        file.read_exact(&mut size)?;
        let length = usize::try_from(i32::from_le_bytes(size))
            .ok()
            .filter(|&length| length <= MAX_IMAGE_BYTES)
            .ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "invalid summary image length",
                )
            })?;
        let mut image = vec![0; length];
        file.read_exact(&mut image)?;
        Ok(image)
    };
    read().map_err(|error| format!("{}: {error}", path.display()))
}

pub(crate) fn parse_summary(mut input: &[u8]) -> Result<Summary, String> {
    // The classic summary stores the image and four text fields before the
    // coupon count and the starting area ID combined with the data version.
    // https://github.com/shiwano/cwpy/blob/master/cw/binary/summary.py#L9-L21
    let image = read_field(&mut input, "image")?;
    let title = read_field(&mut input, "title")?;
    let description = read_field(&mut input, "description")?;
    let author = read_field(&mut input, "author")?;
    let required_coupons = coupon_lines(&summary_text(read_field(&mut input, "required coupons")?));
    let required_coupon_count = read_i32(&mut input, "required coupon count")?;
    let area_and_version = read_i32(&mut input, "starting area and version")?;
    if area_and_version < 0 {
        return Err("invalid starting area and version".into());
    }
    let start_area = match area_and_version {
        0..=19_999 => area_and_version,
        20_000..=39_999 => area_and_version - 20_000,
        40_000..=49_999 => area_and_version - 40_000,
        70_000..=79_999 => area_and_version - 70_000,
        _ => {
            return Err(format!(
                "unsupported starting area and version: {area_and_version}"
            ))
        }
    };
    let title = SHIFT_JIS
        .decode_without_bom_handling_and_without_replacement(title)
        .ok_or("title is not valid Windows-31J")?;
    let is_next = area_and_version >= 70_000;
    let (flags, steps, next_variables) = if is_next {
        (
            Ok(HashMap::new()),
            Ok(HashMap::new()),
            read_next_defaults(&mut input),
        )
    } else {
        let steps = read_steps(&mut input);
        let flags = steps
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|_| read_flags(&mut input));
        (flags, steps, Ok(NextVariables::default()))
    };
    // Incomplete variable definitions or older summaries without levels still have a poster.
    let level_range = if is_next && next_variables.is_ok() {
        let min = crate::scenario_runtime::number(&mut input, "minimum level").ok();
        let max = crate::scenario_runtime::number(&mut input, "maximum level").ok();
        min.zip(max)
    } else if (20_000..50_000).contains(&area_and_version) && flags.is_ok() {
        read_classic_level_range(&mut input)
    } else {
        None
    }
    .filter(|&(min, max)| max > 0 && min <= max);
    Ok(Summary {
        title: title.trim_end_matches('\0').to_owned(),
        description: summary_text(description).replace("\\n", "\n"),
        author: summary_text(author),
        level_range,
        skin_type: None,
        skin_name: None,
        required_coupons,
        required_coupon_count,
        has_image: !image.is_empty() && image.len() <= MAX_IMAGE_BYTES,
        start_area,
        format: if is_next {
            Format::Next
        } else {
            Format::Classic
        },
        flags,
        steps,
        next_variables,
    })
}

fn summary_text(bytes: &[u8]) -> String {
    SHIFT_JIS
        .decode_without_bom_handling(bytes)
        .0
        .trim_end_matches('\0')
        .to_owned()
}

fn read_classic_level_range(input: &mut &[u8]) -> Option<(u32, u32)> {
    read_i32(input, "reserved summary field").ok()?;
    let min = u32::try_from(read_i32(input, "minimum level").ok()?).ok()?;
    let max = u32::try_from(read_i32(input, "maximum level").ok()?).ok()?;
    Some((min, max))
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct NextVariables {
    pub flags: HashMap<String, Flag>,
    pub steps: HashMap<String, NextStep>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Flag {
    pub value: bool,
    pub on: String,
    pub off: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub(crate) expand_label: bool,
}

fn is_false(value: &bool) -> bool {
    !value
}

impl Flag {
    pub(crate) fn label(&self) -> &str {
        if self.value {
            &self.on
        } else {
            &self.off
        }
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct NextStep {
    pub value: u32,
    pub count: u32,
    pub labels: Option<Vec<String>>,
    pub expand_label: bool,
}

// NEXT v7 places variable-length step and flag definitions after 20 reserved bytes.
// CWXEditor core/cwx/cwl.d: loadSummary.
fn read_next_defaults(input: &mut &[u8]) -> Result<NextVariables, String> {
    use crate::event::take;
    use crate::scenario_runtime::{number, text};

    take(input, 20, "NEXT summary reserved bytes")?;
    let mut steps = HashMap::new();
    for _ in 0..number(input, "step count")? {
        let name = text(input, "step name")?;
        let kind = take(input, 1, "step type")?[0];
        let expand_label = kind & 0x80 != 0;
        if expand_label {
            take(input, 1, "step text expansion")?;
        }
        let count = number(input, "step values")?;
        let labels = match kind & 0x7f {
            1 => Some(
                (0..count)
                    .map(|_| text(input, "step value label"))
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            2 => None,
            other => return Err(format!("unsupported NEXT step type {other}")),
        };
        let value = number(input, "step default")?.min(count.saturating_sub(1));
        let step = NextStep {
            value,
            count,
            labels,
            expand_label,
        };
        if steps.insert(name, step).is_some() {
            return Err("duplicate NEXT step name".into());
        }
    }
    let mut flags = std::collections::HashMap::new();
    for _ in 0..number(input, "flag count")? {
        let name = text(input, "flag name")?;
        let value = take(input, 1, "flag default")?[0] != 0;
        let on = text(input, "on label")?;
        let off = text(input, "off label")?;
        if flags
            .insert(
                name,
                Flag {
                    value,
                    on,
                    off,
                    expand_label: false,
                },
            )
            .is_some()
        {
            return Err("duplicate NEXT flag name".into());
        }
    }
    Ok(NextVariables { flags, steps })
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct ClassicStep {
    pub value: i32,
    pub(crate) labels: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub(crate) expand_label: bool,
}

impl ClassicStep {
    pub(crate) fn maximum(&self) -> i32 {
        self.labels.len().saturating_sub(1) as i32
    }

    pub(crate) fn label(&self) -> &str {
        &self.labels[self.value.clamp(0, self.maximum()) as usize]
    }
}

pub(crate) fn expand_classic_steps<'a>(
    text: &'a str,
    steps: Option<&HashMap<String, ClassicStep>>,
) -> Cow<'a, str> {
    match steps {
        Some(steps) if !steps.is_empty() && text.contains('$') => {
            Cow::Owned(expand_variables(text, &['$'], |_, name| {
                let step = steps.get(name)?;
                Some(Cow::Borrowed(step.label()))
            }))
        }
        _ => Cow::Borrowed(text),
    }
}

pub(crate) fn expand_variables<'a>(
    mut text: &str,
    markers: &[char],
    mut lookup: impl FnMut(char, &str) -> Option<Cow<'a, str>>,
) -> String {
    let mut output = String::new();
    while let Some(start) = text.find(markers) {
        output.push_str(&text[..start]);
        let marker = text.as_bytes()[start] as char;
        let tail = &text[start + 1..];
        if marker == '#' {
            if let Some(letter) = tail.get(..1) {
                if let Some(value) = lookup(marker, letter) {
                    output.push_str(&value);
                    text = &tail[1..];
                    continue;
                }
            }
        } else if let Some(end) = tail.find(marker) {
            if let Some(value) = lookup(marker, &tail[..end]) {
                output.push_str(&value);
                text = &tail[end + 1..];
                continue;
            }
        }
        output.push(marker);
        text = tail;
    }
    output.push_str(text);
    output
}

fn read_steps(input: &mut &[u8]) -> Result<HashMap<String, ClassicStep>, String> {
    let mut steps = HashMap::new();
    let count = u32::try_from(read_i32(input, "step count")?).map_err(|_| "negative step count")?;
    for _ in 0..count {
        let name = crate::event::decode(read_field(input, "step name")?)?;
        let value = read_i32(input, "step default")?;
        let labels = (0..10)
            .map(|_| {
                let raw = read_field(input, "step value name")?;
                let label = SHIFT_JIS.decode_without_bom_handling(raw).0;
                Ok(label.trim_end_matches('\0').to_owned())
            })
            .collect::<Result<Vec<_>, String>>()?;
        steps.insert(
            name.trim_end_matches('\0').to_owned(),
            ClassicStep {
                value,
                labels,
                expand_label: false,
            },
        );
    }
    Ok(steps)
}

fn read_flags(input: &mut &[u8]) -> Result<HashMap<String, Flag>, String> {
    let mut flags = HashMap::new();
    let count = u32::try_from(read_i32(input, "flag count")?).map_err(|_| "negative flag count")?;
    for _ in 0..count {
        let name = read_field(input, "flag name")?;
        let name = SHIFT_JIS
            .decode_without_bom_handling_and_without_replacement(name)
            .ok_or("invalid flag name")?;
        let (value, rest) = input.split_first().ok_or("missing flag default")?;
        *input = rest;
        let mut label = |what| {
            let raw = read_field(input, what)?;
            let (text, _) = SHIFT_JIS.decode_without_bom_handling(raw);
            Ok::<_, String>(text.trim_end_matches('\0').to_owned())
        };
        let on = label("true label")?;
        let off = label("false label")?;
        flags.insert(
            name.trim_end_matches('\0').to_owned(),
            Flag {
                value: *value != 0,
                on,
                off,
                expand_label: false,
            },
        );
    }
    Ok(flags)
}

fn read_field<'a>(input: &mut &'a [u8], label: &str) -> Result<&'a [u8], String> {
    let size = read_i32(input, label)?;
    let size = usize::try_from(size).map_err(|_| format!("invalid length for {label}"))?;
    let (field, rest) = input
        .split_at_checked(size)
        .ok_or_else(|| format!("truncated {label}"))?;
    *input = rest;
    Ok(field)
}

fn read_i32(input: &mut &[u8], label: &str) -> Result<i32, String> {
    let (value, rest) = input
        .split_first_chunk::<4>()
        .ok_or_else(|| format!("truncated Summary.wsm at {label}"))?;
    *input = rest;
    Ok(i32::from_le_bytes(*value))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(title: &[u8], area_and_version: i32) -> Vec<u8> {
        let mut data = Vec::new();
        for field in [b"BM\0".as_slice(), title, b"\0", b"author\0", b""] {
            data.extend_from_slice(&(field.len() as i32).to_le_bytes());
            data.extend_from_slice(field);
        }
        data.extend_from_slice(&0_i32.to_le_bytes());
        data.extend_from_slice(&area_and_version.to_le_bytes());
        data
    }

    #[test]
    fn reads_japanese_title_with_cp932_extension() {
        let data = fixture(b"\x93\xfa\x96\x7b\x87\x40\0", 40_001);
        assert_eq!(parse_summary(&data).unwrap().title, "日本①");
    }

    #[test]
    fn identifies_next_data_version() {
        let data = fixture(b"next\0", 70_001);
        let summary = parse_summary(&data).unwrap();
        assert_eq!(summary.format, Format::Next);
        assert_eq!(summary.start_area, 1);
        assert_eq!(summary.title, "next");
    }

    #[test]
    fn rejects_invalid_lengths_and_truncated_summary() {
        assert!(parse_summary(&(-1_i32).to_le_bytes()).is_err());
        assert!(parse_summary(&i32::MAX.to_le_bytes()).is_err());

        let data = fixture(b"title\0", 40_001);
        for length in 0..data.len() {
            assert!(parse_summary(&data[..length]).is_err());
        }
    }
}
