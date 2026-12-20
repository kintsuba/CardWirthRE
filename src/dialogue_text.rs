use serde_json::{Value, json};
use std::borrow::Cow;

#[derive(Clone)]
pub(crate) struct Substitution<'a> {
    pub value: Cow<'a, str>,
    pub expand: bool,
}

pub(crate) struct Options {
    pub choice: bool,
    pub old_palette: bool,
    pub wsn: bool,
}

pub(crate) fn render<'a>(
    text: &str,
    options: Options,
    mut named: impl FnMut(char) -> Option<&'a str>,
    mut variable: impl FnMut(char, &str) -> Option<Substitution<'a>>,
    mut glyph: impl FnMut(char) -> Option<crate::dialogue_glyphs::GlyphImage>,
) -> Vec<Value> {
    if options.choice && options.old_palette {
        return vec![json!({"color": "white", "text": text})];
    }
    let mut spans = Vec::new();
    let mut glyph_count = 0;
    let mut glyph_budget: usize = 2 * 1024 * 1024;
    let mut bounded_glyph = |key| {
        if glyph_count >= 32 || glyph_budget == 0 {
            return None;
        }
        let image = glyph(key)?;
        glyph_budget = glyph_budget.checked_sub(image.bytes.len())?;
        glyph_count += 1;
        Some(image)
    };
    let mut color = "white";
    let mut buffer = String::new();
    parse(
        text,
        &options,
        0,
        &mut named,
        &mut variable,
        &mut bounded_glyph,
        &mut color,
        &mut buffer,
        &mut spans,
    );
    flush(&mut spans, &mut buffer, color);
    spans
}

pub(crate) fn plain(spans: &[Value]) -> String {
    spans
        .iter()
        .filter_map(|span| span["text"].as_str())
        .collect()
}

fn flush(spans: &mut Vec<Value>, buffer: &mut String, color: &str) {
    if !buffer.is_empty() {
        spans.push(json!({"color": color, "text": std::mem::take(buffer)}));
    }
}

#[allow(clippy::too_many_arguments)]
fn parse<'a>(
    mut text: &str,
    options: &Options,
    depth: usize,
    named: &mut impl FnMut(char) -> Option<&'a str>,
    variable: &mut impl FnMut(char, &str) -> Option<Substitution<'a>>,
    glyph: &mut impl FnMut(char) -> Option<crate::dialogue_glyphs::GlyphImage>,
    color: &mut &'static str,
    buffer: &mut String,
    spans: &mut Vec<Value>,
) {
    while let Some(first) = text.chars().next() {
        text = &text[first.len_utf8()..];
        if matches!(first, '$' | '%') || (options.wsn && first == '@') {
            // Avoid scanning the rest of arbitrarily long malformed strings for each delimiter.
            if let Some(end) = text
                .as_bytes()
                .iter()
                .take(4096)
                .position(|&b| b == first as u8)
            {
                if let Some(value) = variable(first, &text[..end]) {
                    if depth == 0 && value.expand {
                        parse(
                            &value.value,
                            options,
                            depth + 1,
                            named,
                            variable,
                            glyph,
                            color,
                            buffer,
                            spans,
                        );
                    } else {
                        buffer.push_str(&value.value);
                    }
                    text = &text[end + 1..];
                    continue;
                }
            }
        } else if let Some(key) = text.chars().next() {
            let lower = key.to_ascii_lowercase();
            let styled = !options.choice && (depth == 0 || options.wsn);
            if first == '&' && styled {
                let next = match lower {
                    'g' => Some("green"),
                    'w' => Some("white"),
                    'b' => Some("cyan"),
                    'y' => Some("yellow"),
                    'r' => Some("red"),
                    'p' => Some(if options.old_palette {
                        "white"
                    } else {
                        "purple"
                    }),
                    'o' => Some(if options.old_palette {
                        "white"
                    } else {
                        "orange"
                    }),
                    'l' => Some(if options.old_palette {
                        "white"
                    } else {
                        "light_gray"
                    }),
                    'd' => Some(if options.old_palette {
                        "white"
                    } else {
                        "dark_gray"
                    }),
                    _ => None,
                };
                if let Some(next) = next {
                    if next != *color {
                        flush(spans, buffer, color);
                        *color = next;
                    }
                    text = &text[key.len_utf8()..];
                    continue;
                }
                // Two literal ampersands must not cause the second one to eat a letter.
                if key == '&' {
                    buffer.push_str("&&");
                    text = &text[1..];
                    continue;
                }
            } else if first == '#' {
                let can_replace = matches!(lower, 'm' | 'r' | 't' | 'u' | 'y')
                    || (styled && matches!(lower, 'c' | 'i'));
                if styled && !matches!(key, '\n' | '\r' | '#') {
                    if let Some(image) = glyph(key) {
                        flush(spans, buffer, color);
                        let fallback = crate::dialogue_glyphs::stock(key)
                            .map(str::to_owned)
                            .unwrap_or_else(|| format!("#{key}"));
                        let mut span =
                            json!({"color": color, "text": fallback, "glyph_image": image.bytes});
                        if image.scale > 1 {
                            span["glyph_scale"] = json!(image.scale);
                        }
                        spans.push(span);
                        text = &text[key.len_utf8()..];
                        continue;
                    }
                    if let Some(stock) = crate::dialogue_glyphs::stock(key) {
                        buffer.push_str(stock);
                        text = &text[key.len_utf8()..];
                        continue;
                    }
                }
                if can_replace {
                    if let Some(value) = named(lower) {
                        buffer.push_str(value);
                        text = &text[key.len_utf8()..];
                        continue;
                    }
                }
            }
        }
        buffer.push(first);
    }
}
