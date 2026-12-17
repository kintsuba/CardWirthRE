//! Static text images authored for CardWirth EffectBooster (JPTX).
use std::collections::HashMap;

const MAX_FILE: usize = 256 * 1024;
const MAX_SIZE: i32 = 2048;
const MAX_RUNS: usize = 1024;
const DEFAULT_FACE: &str = "ＭＳ Ｐゴシック";

#[derive(Clone, Debug, PartialEq, Eq)]
struct Font {
    face: String,
    height: i32,
    color: [u8; 3],
    bold: bool,
    italic: bool,
    underline: bool,
}

#[derive(Debug)]
struct Document {
    width: i32,
    height: i32,
    bg: [u8; 3],
    font: Font,
    antialias: bool,
    font_transparent: bool,
    line_height: i32,
    body: String,
}

fn integer(s: &str) -> Option<i32> {
    let s = s.trim();
    s.strip_suffix("px").unwrap_or(s).parse().ok()
}

fn color(s: &str) -> Option<[u8; 3]> {
    let s = s.trim().to_ascii_lowercase();
    let n: u32 = match s.as_str() {
        "black" => 0x000000,
        "white" => 0xffffff,
        "red" => 0xff0000,
        "lime" => 0x00ff00,
        "blue" => 0x0000ff,
        "green" => 0x008000,
        "yellow" => 0xffff00,
        "aqua" => 0x00ffff,
        "fuchsia" => 0xff00ff,
        "maroon" => 0x800000,
        "olive" => 0x808000,
        "teal" => 0x008080,
        "navy" => 0x000080,
        "purple" => 0x800080,
        "gray" => 0x808080,
        "silver" => 0xc0c0c0,
        _ => u32::from_str_radix(s.trim_start_matches(['$', '#']), 16).ok()?,
    };
    if n > 0xffffff {
        return None;
    }
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

fn parse(bytes: &[u8]) -> Result<Document, String> {
    if bytes.len() > MAX_FILE {
        return Err("JPTX exceeds the text size limit".into());
    }
    let text = if let Ok(text) = std::str::from_utf8(bytes) {
        std::borrow::Cow::Borrowed(text.trim_start_matches('\u{feff}'))
    } else {
        encoding_rs::SHIFT_JIS.decode_without_bom_handling(bytes).0
    };
    let mut options = HashMap::<String, &str>::new();
    let mut section = false;
    let mut body = String::new();
    let mut in_body = false;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed.eq_ignore_ascii_case("[jptx:end]") {
            break;
        }
        if trimmed.eq_ignore_ascii_case("[jptx:begin]") {
            in_body = true;
            continue;
        }
        if in_body {
            body.push_str(&line.replace(['\r', '\t'], ""));
            continue;
        }
        if trimmed.starts_with(['#', ';']) {
            continue;
        }
        if trimmed.starts_with('[') {
            section = trimmed.eq_ignore_ascii_case("[jptx:init]");
        } else if section {
            if let Some((key, value)) = trimmed.split_once(['=', ':']) {
                options.insert(
                    key.trim().to_ascii_lowercase(),
                    value.trim().trim_matches('"'),
                );
            }
        }
    }
    let get_i = |key, default| options.get(key).and_then(|v| integer(v)).unwrap_or(default);
    let get_c = |key, default| options.get(key).and_then(|v| color(v)).unwrap_or(default);
    let width = get_i("backwidth", -1);
    let height = get_i("backheight", -1);
    if width > MAX_SIZE || height > MAX_SIZE {
        return Err("JPTX exceeds the image size limit".into());
    }
    if get_i("autoline", 1) == 0 {
        body.retain(|c| c != '\n');
    }
    Ok(Document {
        width,
        height,
        bg: get_c("backcolor", [0; 3]),
        font: Font {
            face: options
                .get("fontface")
                .copied()
                .filter(|v| !v.is_empty())
                .unwrap_or(DEFAULT_FACE)
                .into(),
            height: get_i("fontpixels", 12).clamp(1, 256),
            color: get_c("fontcolor", [255; 3]),
            bold: false,
            italic: false,
            underline: false,
        },
        line_height: get_i("lineheight", 100).clamp(1, 1000),
        antialias: get_i("antialias", 0) != 0,
        font_transparent: get_i("fonttransparent", 0) != 0,
        body,
    })
}

#[derive(Debug, PartialEq, Eq)]
enum Token<'a> {
    Text(&'a str),
    Newline,
    Break,
    Tag(&'a str),
}

fn tokens(mut text: &str) -> impl Iterator<Item = Token<'_>> {
    std::iter::from_fn(move || {
        if text.is_empty() {
            return None;
        }
        if let Some(tail) = text.strip_prefix('\n') {
            text = tail;
            return Some(Token::Newline);
        }
        if let Some(tail) = text.strip_prefix('<') {
            if let Some(index) = tail.find(['>', '\n']) {
                if tail.as_bytes()[index] == b'>' && !tail[..index].contains('<') {
                    let tag = tail[..index].trim();
                    text = &tail[index + 1..];
                    if tag.trim_end_matches('/').trim().eq_ignore_ascii_case("br") {
                        text = text.strip_prefix('\n').unwrap_or(text);
                        return Some(Token::Break);
                    }
                    return Some(Token::Tag(tag));
                }
            }
        }
        let pos = text
            .char_indices()
            .skip(1)
            .find(|&(_, c)| matches!(c, '<' | '\n'))
            .map(|(i, _)| i)
            .unwrap_or(text.len());
        let (run, remaining) = text.split_at(pos);
        text = remaining;
        Some(Token::Text(run))
    })
}

struct Layout<'a> {
    document: &'a Document,
    font: Font,
    fonts: Vec<(String, i32, [u8; 3])>,
    x: i32,
    y100: i32,
    max_x: i32,
    line_has_text: bool,
    line_has_tag: bool,
}

impl<'a> Layout<'a> {
    fn new(document: &'a Document) -> Self {
        Self {
            document,
            font: document.font.clone(),
            fonts: Vec::new(),
            x: 0,
            y100: 0,
            max_x: 0,
            line_has_text: false,
            line_has_tag: false,
        }
    }
    fn line(&mut self, explicit: bool) {
        if explicit || self.line_has_text || !self.line_has_tag {
            self.y100 += self.font.height * self.document.line_height;
        }
        self.x = 0;
        self.line_has_text = false;
        self.line_has_tag = false;
    }
    fn tag(&mut self, tag: &str) {
        self.line_has_tag = true;
        let (tag, open) = match tag.strip_prefix('/') {
            Some(t) => (t.trim_start(), false),
            None => (tag, true),
        };
        let boundary = tag
            .find(|c: char| c.is_whitespace() || c == '=')
            .unwrap_or(tag.len());
        let (name, remainder) = tag.split_at(boundary);
        let name = name.to_ascii_lowercase();
        if name.starts_with("font") {
            if open {
                if self.fonts.len() >= 64 {
                    return;
                }
                self.fonts
                    .push((self.font.face.clone(), self.font.height, self.font.color));
                let attrs = attributes(if name == "font" { remainder } else { &tag[4..] });
                self.font.face = attrs
                    .get("face")
                    .or_else(|| attrs.get("fontface"))
                    .copied()
                    .unwrap_or(self.document.font.face.as_str())
                    .into();
                if let Some(value) = attrs
                    .get("pixels")
                    .or_else(|| attrs.get("fontpixels"))
                    .and_then(|s| integer(s))
                {
                    self.font.height = value.clamp(1, 256);
                }
                if let Some(value) = attrs.get("color").or_else(|| attrs.get("fontcolor")) {
                    self.font.color = color(value).unwrap_or(self.document.font.color);
                }
            } else if let Some((face, height, color)) = self.fonts.pop() {
                self.font.face = face;
                self.font.height = height;
                self.font.color = color;
            }
            return;
        }
        match name.as_str() {
            "b" => self.font.bold = open,
            "i" => self.font.italic = open,
            "u" => self.font.underline = open,
            "shiftx" if open => {
                if let Some(offset) = attributes(tag).get("shiftx").and_then(|v| integer(v)) {
                    self.x = self
                        .x
                        .saturating_add(offset.clamp(-MAX_SIZE, MAX_SIZE))
                        .clamp(-MAX_SIZE, MAX_SIZE * 2);
                }
            }
            _ => {}
        }
    }
}

fn attributes(mut s: &str) -> HashMap<String, &str> {
    let mut attrs = HashMap::new();
    while !s.trim_start().is_empty() {
        s = s.trim_start();
        let key_len = s
            .find(|c: char| c.is_whitespace() || c == '=')
            .unwrap_or(s.len());
        if key_len == 0 {
            break;
        }
        let key = &s[..key_len];
        s = s[key_len..].trim_start();
        let Some(tail) = s.strip_prefix('=') else {
            continue;
        };
        s = tail.trim_start();
        let value;
        if let Some(quote @ ('"' | '\'')) = s.chars().next() {
            s = &s[1..];
            let Some(end) = s.find(quote) else {
                break;
            };
            value = &s[..end];
            s = &s[end + 1..];
        } else {
            let end = s.find(char::is_whitespace).unwrap_or(s.len());
            value = &s[..end];
            s = &s[end..];
        }
        attrs.insert(key.to_ascii_lowercase(), value);
    }
    attrs
}

/// Render to tightly packed, top-to-bottom, straight-alpha RGBA.
pub(crate) fn render(bytes: &[u8], transparent: bool) -> Result<(u32, u32, Vec<u8>), String> {
    let doc = parse(bytes)?;
    #[cfg(windows)]
    {
        win::render(&doc, transparent)
    }
    #[cfg(not(windows))]
    {
        let _ = (doc, transparent);
        Err("JPTX font rasterization is not available on this platform".into())
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::c_void;
    use std::ptr::null_mut;

    type Handle = *mut c_void;
    #[repr(C)]
    struct BitmapInfo {
        size: u32,
        width: i32,
        height: i32,
        planes: u16,
        bits: u16,
        compression: u32,
        bytes: u32,
        xppm: i32,
        yppm: i32,
        used: u32,
        important: u32,
        color: u32,
    }
    #[repr(C)]
    struct Size {
        width: i32,
        height: i32,
    }
    #[repr(C)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateCompatibleDC(source: Handle) -> Handle;
        fn DeleteDC(context: Handle) -> i32;
        fn CreateDIBSection(
            context: Handle,
            info: *const BitmapInfo,
            usage: u32,
            bits: *mut *mut u8,
            section: Handle,
            offset: u32,
        ) -> Handle;
        fn SelectObject(context: Handle, object: Handle) -> Handle;
        fn DeleteObject(object: Handle) -> i32;
        fn CreateFontW(
            height: i32,
            width: i32,
            escapement: i32,
            orientation: i32,
            weight: i32,
            italic: u32,
            underline: u32,
            strikeout: u32,
            charset: u32,
            out: u32,
            clip: u32,
            quality: u32,
            pitch: u32,
            face: *const u16,
        ) -> Handle;
        fn GetTextExtentPoint32W(
            context: Handle,
            text: *const u16,
            len: i32,
            size: *mut Size,
        ) -> i32;
        fn ExtTextOutW(
            context: Handle,
            x: i32,
            y: i32,
            options: u32,
            clip: *const Rect,
            text: *const u16,
            len: u32,
            dx: *const i32,
        ) -> i32;
        fn SetBkMode(context: Handle, mode: i32) -> i32;
        fn SetTextColor(context: Handle, color: u32) -> u32;
        fn GdiFlush() -> i32;
    }

    struct Surface {
        dc: Handle,
        bitmap: Handle,
        old: Handle,
        bits: *mut u8,
        w: i32,
        h: i32,
        pixels_left: usize,
    }

    impl Surface {
        fn new(w: i32, h: i32) -> Result<Self, String> {
            let info = BitmapInfo {
                size: 40,
                width: w,
                height: -h,
                planes: 1,
                bits: 32,
                compression: 0,
                bytes: 0,
                xppm: 0,
                yppm: 0,
                used: 0,
                important: 0,
                color: 0,
            };
            // The DIB's memory is valid while its bitmap handle lives; the context is private.
            unsafe {
                let dc = CreateCompatibleDC(null_mut());
                if dc.is_null() {
                    return Err("Could not create JPTX graphics context".into());
                }
                let mut bits = null_mut();
                let bitmap = CreateDIBSection(dc, &info, 0, &mut bits, null_mut(), 0);
                if bitmap.is_null() || bits.is_null() {
                    if !bitmap.is_null() {
                        DeleteObject(bitmap);
                    }
                    DeleteDC(dc);
                    return Err("Could not create JPTX text surface".into());
                }
                let old = SelectObject(dc, bitmap);
                if old.is_null() || old as isize == -1 {
                    DeleteObject(bitmap);
                    DeleteDC(dc);
                    return Err("Could not select JPTX text surface".into());
                }
                std::ptr::write_bytes(bits, 0, (w * h * 4) as usize);
                SetBkMode(dc, 1); // transparent: draw a white coverage mask on black
                SetTextColor(dc, 0x00ff_ffff);
                Ok(Self {
                    dc,
                    bitmap,
                    old,
                    bits,
                    w,
                    h,
                    pixels_left: 32_000_000,
                })
            }
        }

        fn draw(
            &mut self,
            out: &mut [u8],
            pen: (i32, i32),
            text: &str,
            font: &Font,
            aa: bool,
        ) -> Result<i32, String> {
            let chars: Vec<u16> = text.encode_utf16().collect();
            let face: Vec<u16> = font
                .face
                .encode_utf16()
                .take(31)
                .take_while(|&c| c != 0)
                .chain([0])
                .collect();
            unsafe {
                let shape = CreateFontW(
                    -font.height,
                    0,
                    0,
                    0,
                    if font.bold { 700 } else { 400 },
                    font.italic as u32,
                    font.underline as u32,
                    0,
                    128,
                    0,
                    0,
                    if aa { 4 } else { 3 },
                    0,
                    face.as_ptr(),
                );
                if shape.is_null() {
                    return Err("Could not create JPTX font".into());
                }
                let prev = SelectObject(self.dc, shape);
                if prev.is_null() || prev as isize == -1 {
                    DeleteObject(shape);
                    return Err("Could not select JPTX font".into());
                }
                let mut size = Size {
                    width: 0,
                    height: 0,
                };
                let measured =
                    GetTextExtentPoint32W(self.dc, chars.as_ptr(), chars.len() as i32, &mut size)
                        != 0;
                let (x, y) = pen;
                // Include glyph overhang, but cap the dirty region to the DIB.
                let clip = Rect {
                    left: x.saturating_sub(font.height).clamp(0, self.w),
                    top: y.clamp(0, self.h),
                    right: x
                        .saturating_add(size.width)
                        .saturating_add(font.height)
                        .clamp(0, self.w),
                    bottom: y
                        .saturating_add(size.height)
                        .saturating_add(2)
                        .clamp(0, self.h),
                };
                let visible = measured && clip.left < clip.right && clip.top < clip.bottom;
                let area = if visible {
                    ((clip.right - clip.left) * (clip.bottom - clip.top)) as usize
                } else {
                    0
                };
                let within_budget = area <= self.pixels_left;
                self.pixels_left = self.pixels_left.saturating_sub(area);
                let drawn = !visible
                    || (within_budget
                        && ExtTextOutW(
                            self.dc,
                            x,
                            y,
                            4,
                            &clip,
                            chars.as_ptr(),
                            chars.len() as u32,
                            std::ptr::null(),
                        ) != 0
                        && GdiFlush() != 0);
                SelectObject(self.dc, prev);
                DeleteObject(shape);
                if !within_budget {
                    return Err("JPTX draw budget exceeded".into());
                }
                if !measured || !drawn {
                    return Err("Could not draw JPTX text".into());
                }
                if visible {
                    for row in clip.top..clip.bottom {
                        for col in clip.left..clip.right {
                            let pos = ((row * self.w + col) * 4) as usize;
                            let pixel = self.bits.add(pos);
                            let coverage = (*pixel).max(*pixel.add(1)).max(*pixel.add(2));
                            if coverage != 0 {
                                over(&mut out[pos..pos + 4], font.color, coverage);
                                std::ptr::write_bytes(pixel, 0, 4);
                            }
                        }
                    }
                }
                Ok(size.width)
            }
        }
    }

    impl Drop for Surface {
        fn drop(&mut self) {
            unsafe {
                SelectObject(self.dc, self.old);
                DeleteObject(self.bitmap);
                DeleteDC(self.dc);
            }
        }
    }

    fn over(dest: &mut [u8], color: [u8; 3], coverage: u8) {
        let fg = coverage as u32;
        let bg = (dest[3] as u32 * (255 - fg) + 127) / 255;
        let total = fg + bg;
        for (target, color) in dest.iter_mut().zip(color) {
            *target = ((color as u32 * fg + *target as u32 * bg + total / 2) / total) as u8;
        }
        dest[3] = total as u8;
    }

    pub(super) fn render(doc: &Document, transparent: bool) -> Result<(u32, u32, Vec<u8>), String> {
        // Classic JPTX auto-sizing starts on the 632 px-wide adventure surface:
        // both provisional dimensions use its width, then omitted sizes crop to content.
        let w = if doc.width > 0 { doc.width } else { 632 };
        let h = if doc.height > 0 { doc.height } else { 632 };
        let (r, g, b) = (doc.bg[0], doc.bg[1], doc.bg[2]);
        let mut rgba = vec![0; (w * h * 4) as usize];
        for pixel in rgba.chunks_exact_mut(4) {
            pixel.copy_from_slice(&[r, g, b, if transparent { 0 } else { 255 }]);
        }
        if doc.font_transparent {
            for pixel in rgba[..(w * 4) as usize].chunks_exact_mut(4) {
                pixel[..3].copy_from_slice(&doc.font.color);
                pixel[3] = if transparent && doc.font.color == doc.bg {
                    0
                } else {
                    255
                };
            }
        }
        let mut surface = Surface::new(w, h)?;
        let mut layout = Layout::new(doc);
        let mut runs = 0;
        for token in tokens(&doc.body) {
            if layout.y100 / 100 >= h {
                break;
            }
            match token {
                Token::Newline => layout.line(false),
                Token::Break => layout.line(true),
                Token::Tag(value) => layout.tag(value),
                Token::Text(value) => {
                    runs += 1;
                    if runs > MAX_RUNS {
                        return Err("Too many JPTX text runs".into());
                    }
                    // ExtTextOutW has an 8192 UTF-16 code-unit limit on Windows.
                    let end = value
                        .char_indices()
                        .nth(4096)
                        .map(|(n, _)| n)
                        .unwrap_or(value.len());
                    let y = layout.y100 / 100 + i32::from(!doc.antialias);
                    layout.x += surface.draw(
                        &mut rgba,
                        (layout.x, y),
                        &value[..end],
                        &layout.font,
                        doc.antialias,
                    )?;
                    layout.max_x = layout.max_x.max(layout.x);
                    layout.line_has_text = true;
                }
            }
        }
        if layout.line_has_text {
            layout.line(false);
        }
        let final_w = if doc.width < 0 {
            layout.max_x.clamp(1, w)
        } else {
            w
        };
        let final_h = if doc.height < 0 {
            (layout.y100 / 100).clamp(1, h)
        } else {
            h
        };
        if final_w == w && final_h == h {
            return Ok((w as u32, h as u32, rgba));
        }
        let mut cropped = Vec::with_capacity((final_w * final_h * 4) as usize);
        for row in rgba.chunks_exact(w as usize * 4).take(final_h as usize) {
            cropped.extend_from_slice(&row[..final_w as usize * 4]);
        }
        Ok((final_w as u32, final_h as u32, cropped))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn options_and_classic_markup() {
        let source = "[jptx:init]\r\nfontpixels=12px\nfontcolor=white\nbackwidth=80\nfontface=\"ＭＳ Ｐゴシック\"\nautoline=0\n[jptx:begin]\n<a>古\t城\n<br>\n<font pixels=21 color=\"$123456\" face=\"MS Gothic\">橋</font><shiftx=8>\n[jptx:end]\n";
        let cp932 = encoding_rs::SHIFT_JIS.encode(source).0;
        let doc = parse(&cp932).unwrap();
        assert_eq!(
            doc.body,
            "<a>古城<br><font pixels=21 color=\"$123456\" face=\"MS Gothic\">橋</font><shiftx=8>"
        );
        assert_eq!(doc.width, 80);
        let mut layout = Layout::new(&doc);
        layout.tag("b");
        layout.tag("font pixels=21 color=\"$123456\" face=\"MS Gothic\" size=60");
        assert_eq!(
            (
                layout.font.height,
                layout.font.color,
                layout.font.face.as_str()
            ),
            (21, [18, 52, 86], "MS Gothic")
        );
        layout.tag("/font");
        assert_eq!(layout.font.height, 12);
        assert!(layout.font.bold);
        layout.tag("shiftx=8");
        assert_eq!(layout.x, 8);
    }

    #[test]
    fn legacy_br_eats_one_physical_line() {
        assert_eq!(
            tokens("甲<br>\n乙\n丙").collect::<Vec<_>>(),
            vec![
                Token::Text("甲"),
                Token::Break,
                Token::Text("乙"),
                Token::Newline,
                Token::Text("丙")
            ]
        );
        assert!(parse(b"[jptx:init]\nbackwidth=65536").is_err());
    }

    #[cfg(windows)]
    #[test]
    fn japanese_pixels_styles_and_mask() {
        let src = "[jptx:init]\nbackwidth=96\nbackheight=56\nbackcolor=$012345\nfontpixels=18\nantialias=1\n[jptx:begin]\n<b><font color=red>古城</font></b><br>\n<shiftx=12><i><u>山道</u></i>\n[jptx:end]";
        let (w, h, image) = render(src.as_bytes(), true).unwrap();
        assert_eq!((w, h), (96, 56));
        assert_eq!(&image[image.len() - 4..], &[1, 35, 69, 0]);
        assert!(image
            .chunks_exact(4)
            .take((w * 18) as usize)
            .any(|p| p[0] == 255 && p[1] == 0 && p[3] != 0));
        assert!(image
            .chunks_exact(4)
            .skip((w * 18) as usize)
            .any(|p| p[0] == 255 && p[1] == 255 && p[3] != 0));
        let (_, _, opaque) = render(src.as_bytes(), false).unwrap();
        assert!(opaque.chunks_exact(4).all(|p| p[3] == 255));
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires the user's local scenario archive; no scenario data is bundled"]
    fn scenario_map_labels() {
        let path =
            std::env::var_os("CARDWIRTH_JPTX_MAP_LABEL").expect("set CARDWIRTH_JPTX_MAP_LABEL");
        let source = std::fs::read(path).unwrap();
        let (w, h, pixels) = render(&source, true).unwrap();
        assert_eq!((w, h), (80, 16));
        let cells: Vec<String> = (0..5)
            .map(|cell| {
                (0..16)
                    .flat_map(|y| (cell * 16..cell * 16 + 16).map(move |x| (y, x)))
                    .map(|(y, x)| {
                        if pixels[(y * 80 + x) * 4 + 3] == 0 {
                            ' '
                        } else {
                            '#'
                        }
                    })
                    .collect()
            })
            .collect();
        assert!(cells.iter().all(|c| c.contains('#')));
        assert_eq!(
            cells.iter().collect::<std::collections::HashSet<_>>().len(),
            5,
            "Japanese characters should have distinct rasterized glyphs"
        );
        for y in 0..16 {
            let row: String = cells.iter().map(|c| &c[y * 16..y * 16 + 16]).collect();
            println!("{row}");
        }
    }
}
