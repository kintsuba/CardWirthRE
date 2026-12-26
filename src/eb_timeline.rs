//! Bounded, acknowledged JPY1 temporary drawing. The scenario only resumes after the last frame.
use std::io::{Read, Write};
use std::rc::Rc;
use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{json, Value};
use serde::{Deserialize, Serialize};

use crate::effect_booster::Image;
use crate::jpdc::{HEIGHT, WIDTH};

type Result<T> = std::result::Result<T, String>;
// Some authored background changes batch several fade recipes. A frame
// count measures acknowledgements, not image size: the compressed raster, drawing
// work, audio and delay budgets independently cap the expensive resources.
const FRAME_LIMIT: usize = 512;
// Keep keyframes and lossless XOR differences, not a PNG/base64 copy of
// every fade step. The currently visible frame is encoded on demand; the
// total retained compressed raster data remains independently bounded.
const FRAME_BYTES_LIMIT: usize = 24 * 1024 * 1024;
const MAX_MOTION_STEPS: usize = 2048;
const DRAW_PIXEL_LIMIT: u32 = 64 * 1024 * 1024;
const MAX_WAV_TOTAL: usize = 4 * 1024 * 1024;
// Optional live-display frames are limited independently. On overflow, use the exact original presentation.
const LIVE_FRAME_LIMIT: usize = 4 * 1024 * 1024;
const LIVE_BOTTOM: i32 = 270;

struct Frame {
    id: u64,
    wait_ms: u32,
    click: bool,
    overlay: Option<Overlay>,
    wav: Option<Vec<u8>>,
}

enum Overlay {
    Clear,
    Image { x: i32, y: i32, width: u32, height: u32, packed: Vec<u8>, delta: bool },
}

struct Raster {
    x: i32,
    y: i32,
    image: Image,
}

impl Raster {
    fn matches(&self, x: i32, y: i32, w: u32, h: u32) -> bool {
        (self.x, self.y, self.image.w, self.image.h) == (x, y, w, h)
    }
}

fn pack(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(bytes).map_err(|error| error.to_string())?;
    encoder.finish().map_err(|error| error.to_string())
}

#[derive(Clone)]
pub(crate) struct Plan {
    frames: Rc<Vec<Frame>>,
    index: usize,
    use_backdrop: bool,
    current: Option<Rc<Raster>>,
    rendered: Option<Rc<Value>>,
    backdrop: Option<Rc<Image>>,
    resumed_backdrop: Option<Rc<String>>,
    live: Option<Box<Plan>>,
    screen: Option<Box<Plan>>,
}

impl Plan {
    fn load_frame(&mut self, index: usize) -> Result<()> {
        // Sound-only frames keep the previous canvas but do not send it.
        match &self.frames[index].overlay {
            None => { self.rendered = None; }
            Some(Overlay::Clear) => {
                self.current = None;
                self.rendered = None;
            }
            Some(Overlay::Image { x, y, width, height, packed, delta }) => {
                let size = (*width as usize) * (*height as usize) * 4;
                let mut pixels = Vec::with_capacity(size);
                ZlibDecoder::new(packed.as_slice()).take(size as u64 + 1)
                    .read_to_end(&mut pixels).map_err(|error| error.to_string())?;
                if pixels.len() != size {
                    return Err("invalid EffectBooster frame data".into());
                }
                if *delta {
                    let previous = self.current.as_ref()
                        .filter(|r| r.matches(*x, *y, *width, *height))
                        .ok_or("missing previous EffectBooster raster")?;
                    for (pixel, prior) in pixels.iter_mut().zip(&previous.image.rgba) {
                        *pixel ^= prior;
                    }
                }
                let image = Image { w: *width, h: *height, rgba: pixels };
                let png = image.timeline_png()?;
                self.rendered = Some(Rc::new(json!({
                    "x":x,"y":y,"width":width,"height":height,"png_b64":base64(&png)
                })));
                self.current = Some(Rc::new(Raster { x: *x, y: *y, image }));
            }
        }
        if let Some(live) = &mut self.live { live.load_frame(index)?; }
        if let Some(screen) = &mut self.screen { screen.load_frame(index)?; }
        self.index = index;
        if index != 0 { self.resumed_backdrop = None; }
        Ok(())
    }

    pub(crate) fn view(&self) -> Value {
        let frame = &self.frames[self.index];
        let mut view = json!({
            "phase":"effect_booster_playback", "finished":false, "can_save":false,
            "effect_booster_frame_id":frame.id,
            "effect_booster_wait_ms":frame.wait_ms,
            "effect_booster_wait_requires_click":frame.click,
        });
        match &frame.overlay {
            Some(Overlay::Clear) => view["effect_booster_clear_overlay"] = true.into(),
            Some(Overlay::Image { .. }) => {
                view["effect_booster_overlay"] = self.rendered.as_deref()
                    .expect("loaded current EffectBooster frame").clone();
            }
            None => {}
        }
        if let Some(wav) = &frame.wav {
            view["effect_booster_sound"] = json!({"wav_b64":base64(wav)});
        }
        if let Some(live) = &self.live {
            let mut display = json!({});
            match &live.frames[live.index].overlay {
                Some(Overlay::Clear) => display["clear"] = true.into(),
                Some(Overlay::Image { .. }) => display["image"] = live.rendered.as_deref()
                    .expect("loaded live EffectBooster frame").clone(),
                None => {}
            }
            view["effect_booster_live_display"] = display;
        }
        if let Some(screen) = &self.screen {
            let mut display = json!({});
            match &screen.frames[screen.index].overlay {
                Some(Overlay::Clear) => display["clear"] = true.into(),
                Some(Overlay::Image { .. }) => display["rgba"] = json!(screen.current.as_ref()
                    .expect("loaded uniform EffectBooster frame").image.rgba),
                None => {}
            }
            view["effect_booster_screen_display"] = display;
        }
        if self.use_backdrop {
            view["effect_booster_backdrop"] = true.into();
            if let Some(png) = &self.resumed_backdrop {
                view["effect_booster_resume_backdrop_png_b64"] = json!(png.as_str());
            }
        }
        view
    }

    pub(crate) fn acknowledge(&mut self, id: u64, clicked: bool) -> Result<bool> {
        let frame = &self.frames[self.index];
        if frame.id != id {
            return Err("stale or unknown EffectBooster frame ID".into());
        }
        if frame.click && !clicked {
            return Err("EffectBooster frame requires explicit click acknowledgement".into());
        }
        if self.index + 1 == self.frames.len() {
            return Ok(true);
        }
        self.load_frame(self.index + 1)?;
        Ok(false)
    }
}

fn next_frame_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

#[derive(Serialize, Deserialize)]
pub(crate) struct SavedPlayback {
    backdrop: Option<String>,
    frames: Vec<SavedFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    live: Option<Box<SavedPlayback>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    screen: Option<Box<SavedPlayback>>,
}

#[derive(Serialize, Deserialize)]
struct SavedFrame {
    wait_ms: u32,
    click: bool,
    overlay: Option<SavedOverlay>,
    wav: Option<String>,
}

#[derive(Serialize, Deserialize)]
enum SavedOverlay {
    Clear,
    Image { x: i32, y: i32, width: u32, height: u32, packed: String, delta: bool },
}

const SAVED_FRAME_BYTES_LIMIT: usize = FRAME_BYTES_LIMIT + (WIDTH * HEIGHT * 4) as usize + 1024;

fn unpack_persisted(data: &[u8], size: usize) -> Result<Vec<u8>> {
    use flate2::{Decompress, FlushDecompress, Status};
    let mut decoder = Decompress::new(true);
    let mut out = vec![0; size + 1];
    let result = decoder.decompress(data, &mut out, FlushDecompress::Finish)
        .map_err(|_| "invalid EffectBooster checkpoint frame compression")?;
    if result != Status::StreamEnd || decoder.total_in() != data.len() as u64
        || decoder.total_out() != size as u64
    {
        return Err("invalid EffectBooster checkpoint frame size".into());
    }
    out.truncate(size);
    Ok(out)
}

impl Plan {
    pub(crate) fn checkpoint(&self) -> Result<SavedPlayback> {
        let current = &self.frames[self.index];
        // The currently displayed raster becomes a full keyframe. Already
        // started audio is intentionally not replayed after a cold resume.
        let first = if let Some(r) = &self.current {
            SavedOverlay::Image {
                x: r.x, y: r.y, width: r.image.w, height: r.image.h,
                packed: crate::jpdc::encode_base64(&pack(&r.image.rgba)?), delta: false,
            }
        } else {
            SavedOverlay::Clear
        };
        let mut frames = vec![SavedFrame {
            wait_ms: current.wait_ms, click: current.click, overlay: Some(first), wav: None,
        }];
        for frame in &self.frames[self.index + 1..] {
            let overlay = frame.overlay.as_ref().map(|overlay| match overlay {
                Overlay::Clear => SavedOverlay::Clear,
                Overlay::Image { x, y, width, height, packed, delta } => SavedOverlay::Image {
                    x: *x, y: *y, width: *width, height: *height,
                    packed: crate::jpdc::encode_base64(packed), delta: *delta,
                },
            });
            frames.push(SavedFrame {
                wait_ms: frame.wait_ms, click: frame.click, overlay,
                wav: frame.wav.as_ref().map(|wav| crate::jpdc::encode_base64(wav)),
            });
        }
        let backdrop = self.backdrop.as_ref()
            .map(|image| pack(&image.rgba).map(|packed| crate::jpdc::encode_base64(&packed)))
            .transpose()?;
        let live = self.live.as_ref().map(|plan| plan.checkpoint().map(Box::new)).transpose()?;
        let screen = self.screen.as_ref().map(|plan| plan.checkpoint().map(Box::new)).transpose()?;
        Ok(SavedPlayback { backdrop, frames, live, screen })
    }
}

impl SavedPlayback {
    pub(crate) fn restore(self) -> Result<Plan> {
        self.restore_inner(0)
    }

    fn restore_inner(self, alternative: u8) -> Result<Plan> {
        if alternative != 0 && (self.backdrop.is_some() || self.live.is_some() || self.screen.is_some()) {
            return Err("invalid nested EffectBooster live presentation".into());
        }
        if self.frames.is_empty() || self.frames.len() > FRAME_LIMIT {
            return Err("invalid EffectBooster checkpoint frame count".into());
        }
        let backdrop = self.backdrop.map(|encoded| {
            let size = (WIDTH * HEIGHT * 4) as usize;
            let packed = crate::jpdc::decode_base64(&encoded, size + size / 32 + 1024)?;
            let rgba = unpack_persisted(&packed, size)?;
            if rgba.chunks_exact(4).any(|pixel| pixel[3] != 255) {
                return Err("invalid EffectBooster checkpoint backdrop opacity".into());
            }
            Ok::<_, String>(Rc::new(Image { w: WIDTH, h: HEIGHT, rgba }))
        }).transpose()?;
        let mut frames = Vec::with_capacity(self.frames.len());
        let mut current = None;
        let mut remaining = if alternative != 0 { LIVE_FRAME_LIMIT + (WIDTH * HEIGHT * 4) as usize + 1024 } else { SAVED_FRAME_BYTES_LIMIT };
        let mut audio_remaining = MAX_WAV_TOTAL;
        for (index, frame) in self.frames.into_iter().enumerate() {
            if frame.wait_ms > 60_000 || (frame.click && frame.wait_ms != 0)
                || (index == 0 && (frame.wav.is_some() || frame.overlay.is_none()))
            {
                return Err("invalid EffectBooster checkpoint frame timing".into());
            }
            let overlay = match frame.overlay {
                None => None,
                Some(SavedOverlay::Clear) => { current = None; Some(Overlay::Clear) }
                Some(SavedOverlay::Image { x, y, width, height, packed, delta }) => {
                    if x < 0 || y < 0 || width == 0 || height == 0
                        || u64::from(width) + x as u64 > u64::from(WIDTH)
                        || u64::from(height) + y as u64 > u64::from(HEIGHT)
                        || (alternative == 1 && u64::from(height) + y as u64 > LIVE_BOTTOM as u64)
                        || (alternative == 2 && (x,y,width,height) != (0,0,1,1))
                        || (delta && current != Some((x, y, width, height)))
                    {
                        return Err("invalid EffectBooster checkpoint frame geometry".into());
                    }
                    let size = (width * height * 4) as usize;
                    let packed = crate::jpdc::decode_base64(&packed, remaining.min(size + size / 32 + 1024))?;
                    remaining = remaining.checked_sub(packed.len()).ok_or("EffectBooster checkpoint frame data exceeds limit")?;
                    // Validate every queued raster before admitting the save.
                    unpack_persisted(&packed, size)?;
                    current = Some((x, y, width, height));
                    Some(Overlay::Image { x, y, width, height, packed, delta })
                }
            };
            if alternative != 0 && frame.wav.is_some() { return Err("invalid live presentation audio".into()); }
            let wav = frame.wav.map(|encoded| {
                let wav = crate::jpdc::decode_base64(&encoded, audio_remaining.min(crate::eb_wav::MAX_WAV))?;
                crate::eb_wav::validate(&wav)?;
                audio_remaining -= wav.len();
                Ok::<_, String>(wav)
            }).transpose()?;
            frames.push(Frame { id: next_frame_id(), wait_ms: frame.wait_ms, click: frame.click, overlay, wav });
        }
        let live = self.live.map(|saved| {
            let plan = saved.restore_inner(1)?;
            if backdrop.is_none() || plan.frames.len() != frames.len() ||
                plan.frames.iter().zip(&frames).any(|(a,b)| a.wait_ms != b.wait_ms || a.click != b.click) {
                return Err("invalid EffectBooster live presentation timing".into());
            }
            Ok::<_, String>(Box::new(plan))
        }).transpose()?;
        let screen = self.screen.map(|saved| {
            let plan = saved.restore_inner(2)?;
            if plan.frames.len() != frames.len() ||
                plan.frames.iter().zip(&frames).any(|(a,b)| a.wait_ms != b.wait_ms || a.click != b.click) {
                return Err("invalid EffectBooster uniform presentation timing".into());
            }
            Ok::<_, String>(Box::new(plan))
        }).transpose()?;
        let resumed_backdrop = backdrop.as_ref().map(|image| image.timeline_png()
            .map(|png| Rc::new(base64(&png)))).transpose()?;
        let mut plan = Plan { frames: Rc::new(frames), index: 0, use_backdrop: backdrop.is_some(),
            current: None, rendered: None, backdrop, resumed_backdrop, live, screen };
        plan.load_frame(0)?;
        Ok(plan)
    }
}

pub(crate) struct Builder {
    backdrop: Option<Image>,
    permanent: Image,
    transient: Option<Image>,
    frames: Vec<Frame>,
    last_position: [i32; 2],
    encoded: usize,
    audio_bytes: usize,
    remaining_draw_pixels: u32,
    previous: Option<Raster>,
    live: Option<Box<Builder>>,
    screen: Option<Box<Builder>>,
}

impl Builder {
    pub(crate) fn new(backdrop: Option<Image>) -> Self {
        Self {
            permanent: backdrop.clone().unwrap_or_else(|| Image {
                w: WIDTH,
                h: HEIGHT,
                rgba: vec![0; (WIDTH * HEIGHT * 4) as usize],
            }),
            backdrop,
            transient: None,
            frames: Vec::new(),
            last_position: [0, 0],
            encoded: 0,
            audio_bytes: 0,
            remaining_draw_pixels: DRAW_PIXEL_LIMIT,
            previous: None,
            live: None,
            screen: None,
        }
    }

    pub(crate) fn with_live(backdrop: Option<Image>, allow: bool, screen: bool) -> Self {
        let mut builder = Self::new(backdrop);
        if allow && builder.backdrop.is_some() { builder.live = Some(Box::new(Self::new(None))); }
        if screen { builder.screen = Some(Box::new(Self::new(None))); }
        builder
    }

    pub(crate) fn has_backdrop(&self) -> bool {
        self.backdrop.is_some()
    }

    pub(crate) fn capture_pixels(&self) -> Result<(&[u8], &[u8])> {
        let backdrop = self
            .backdrop
            .as_ref()
            .ok_or("missing JPDC logical backdrop")?;
        Ok((
            &backdrop.rgba,
            &self.transient.as_ref().unwrap_or(&self.permanent).rgba,
        ))
    }

    pub(crate) fn finish(self) -> Result<Option<Plan>> {
        if self.frames.is_empty() {
            return Ok(None);
        }
        let live = self.live.map(|builder| builder.finish().map(|plan| plan.map(Box::new)))
            .transpose()?.flatten();
        let screen = self.screen.map(|builder| builder.finish().map(|plan| plan.map(Box::new)))
            .transpose()?.flatten();
        let mut plan = Plan {
            frames: Rc::new(self.frames), index: 0,
            use_backdrop: self.backdrop.is_some(), current: None, rendered: None,
            backdrop: self.backdrop.map(Rc::new), resumed_backdrop: None, live, screen,
        };
        plan.load_frame(0)?;
        Ok(Some(plan))
    }

    pub(crate) fn new_recipe(&mut self, carry_temporal: bool) {
        // Positions are recipe-local; the temporal canvas itself belongs to the background change.
        self.last_position = [0, 0];
        if let Some(screen) = &mut self.screen {
            screen.last_position = [0, 0];
            if let Some(transient) = screen.transient.take() {
                if self.backdrop.is_none() || carry_temporal { screen.permanent = transient; }
            }
        }
        if let Some(live) = &mut self.live {
            live.last_position = [0, 0];
            if let Some(transient) = live.transient.take() {
                if carry_temporal { live.permanent = transient; }
            }
        }
        if let Some(transient) = self.transient.take() {
            if self.backdrop.is_none() || carry_temporal {
                self.permanent = transient;
            }
        }
    }

    pub(crate) fn sound(&mut self, wav: &[u8]) -> Result<()> {
        self.audio_bytes = self
            .audio_bytes
            .checked_add(wav.len())
            .filter(|bytes| *bytes <= MAX_WAV_TOTAL)
            .ok_or("EffectBooster timeline WAV byte limit exceeded")?;
        // A sound-only frame retains the last shown overlay without recoding its PNG.
        if let Some(live) = &mut self.live {
            if live.push(0, None, None).is_err() { self.live = None; }
        }
        if let Some(screen) = &mut self.screen {
            if screen.push(0, None, None).is_err() { self.screen = None; }
        }
        self.push(0, None, Some(wav.to_vec()))
    }

    pub(crate) fn add(&mut self, command: Draw<'_>) -> Result<()> {
        let Draw {
            animation,
            wait,
            image,
            position,
            movement,
            default,
            clip,
            speed,
            paint,
        } = command;
        if animation == 4 {
            return if wait != 0 { self.record(wait) } else { Ok(()) };
        }
        let mut goal = position.unwrap_or(if movement.is_some() {
            self.last_position
        } else {
            default
        });
        if let Some([dx, dy]) = movement {
            goal = [goal[0].saturating_add(dx), goal[1].saturating_add(dy)];
        }
        let clip = clip.unwrap_or([0, 0, WIDTH as i32, HEIGHT as i32]);
        if speed == 0 {
            self.draw(animation, image, goal, clip, paint)?;
            return self.record(wait);
        }
        let mut current = self.last_position;
        let mut subframes = 0;
        for _ in 0..MAX_MOTION_STEPS {
            if current == goal {
                self.last_position = current;
                return Ok(());
            }
            current = motion_step(current, goal, speed);
            if !(1..8).contains(&wait) {
                self.draw(animation, image, current, clip, paint)?;
                self.record(wait)?;
            } else if subframes >= 8 {
                self.draw(animation, image, current, clip, paint)?;
                self.record(wait * 8)?;
                subframes %= 8;
            } else {
                // Reboot accumulates intermediate positions for animation=1, but
                // modes 2/3 only replace their transient layer on published frames.
                if animation == 1 {
                    self.draw(animation, image, current, clip, paint)?;
                }
                subframes += 1;
            }
        }
        if current == goal {
            self.last_position = current;
            Ok(())
        } else {
            Err("EffectBooster speed movement step limit exceeded".into())
        }
    }

    fn draw(
        &mut self,
        animation: i32,
        image: Option<&Image>,
        [x, y]: [i32; 2],
        clip: [i32; 4],
        paint: i32,
    ) -> Result<()> {
        self.transient = None;
        // Mirror only bounded, source-over drawing above the logical party row.
        // A later incompatible draw discards the entire optional presentation.
        if let Some(live) = &mut self.live { live.transient = None; }
        if let Some(screen) = &mut self.screen { screen.transient = None; }
        let Some((clipped, cx, cy)) = image.and_then(|image| clip_image(image, x, y, clip)) else {
            return Ok(());
        };
        if let Some(live) = &mut self.live {
            if !matches!(paint, 0 | 3) || cy < 0 || cy + clipped.h as i32 > LIVE_BOTTOM ||
                live.draw(animation, Some(&clipped), [cx, cy], clip, paint).is_err() {
                self.live = None;
            }
        }
        if let Some(screen) = &mut self.screen {
            // An arbitrary full-size raster is not a fade. Accept only a constant
            // RGBA over the entire logical area, with source-over-equivalent paint.
            let rgba = &clipped.rgba[..4];
            let equivalent = matches!(paint, 0 | 3) || (paint == 1 && rgba[..3] == [0,0,0]) ||
                (paint == 2 && rgba[..3] == [255,255,255]);
            let uniform = cx == 0 && cy == 0 && clipped.w == WIDTH && clipped.h == HEIGHT &&
                equivalent && clipped.rgba.chunks_exact(4).all(|p| p == rgba);
            if !uniform || screen.draw(animation, Some(&Image { w: 1, h: 1, rgba: rgba.to_vec() }),
                [0,0], [0,0,1,1], 0).is_err() { self.screen = None; }
        }
        self.remaining_draw_pixels = self
            .remaining_draw_pixels
            .checked_sub(clipped.w * clipped.h)
            .ok_or("EffectBooster temporary drawing pixel budget exceeded")?;
        if animation == 1 {
            self.permanent.blit(&clipped, cx, cy, paint);
        } else {
            let mut transient = self.permanent.clone();
            transient.blit(&clipped, cx, cy, paint);
            self.transient = Some(transient);
        }
        Ok(())
    }

    fn record(&mut self, wait: i32) -> Result<()> {
        if let Some(live) = &mut self.live {
            if live.record(wait).is_err() || live.encoded > LIVE_FRAME_LIMIT { self.live = None; }
        }
        if let Some(screen) = &mut self.screen {
            if screen.record(wait).is_err() || screen.encoded > LIVE_FRAME_LIMIT { self.screen = None; }
        }
        let canvas = self.transient.as_ref().unwrap_or(&self.permanent);
        // Publish only the resulting changed pixels on top of the unchanged client scene.
        // Sending the entire captured stage in every frame would duplicate unrelated pixels.
        let delta;
        let canvas = if let Some(backdrop) = &self.backdrop {
            delta = Image {
                w: WIDTH,
                h: HEIGHT,
                rgba: canvas
                    .rgba
                    .chunks_exact(4)
                    .zip(backdrop.rgba.chunks_exact(4))
                    .flat_map(|(pixel, prior)| {
                        if pixel == prior {
                            [0; 4]
                        } else {
                            [pixel[0], pixel[1], pixel[2], pixel[3]]
                        }
                    })
                    .collect(),
            };
            &delta
        } else {
            canvas
        };
        let mut bounds = [WIDTH as i32, HEIGHT as i32, -1, -1];
        for (i, _) in canvas
            .rgba
            .chunks_exact(4)
            .enumerate()
            .filter(|(_, p)| p[3] > 0)
        {
            let (x, y) = (i as i32 % WIDTH as i32, i as i32 / WIDTH as i32);
            bounds = [
                bounds[0].min(x),
                bounds[1].min(y),
                bounds[2].max(x),
                bounds[3].max(y),
            ];
        }
        let overlay = if bounds[2] < bounds[0] {
            self.previous = None;
            Overlay::Clear
        } else {
            let [x, y, r, b] = bounds;
            let (image, _, _) = clip_image(canvas, 0, 0, [x, y, r - x + 1, b - y + 1]).unwrap();
            let (width, height) = (image.w, image.h);
            let previous = self.previous.as_ref().filter(|r| r.matches(x, y, width, height));
            let (packed, delta) = if let Some(previous) = previous {
                let differences = image.rgba.iter().zip(&previous.image.rgba)
                    .map(|(pixel, prior)| pixel ^ prior).collect::<Vec<_>>();
                (pack(&differences)?, true)
            } else {
                (pack(&image.rgba)?, false)
            };
            self.encoded = self.encoded.checked_add(packed.len())
                .filter(|n| *n <= FRAME_BYTES_LIMIT)
                .ok_or("EffectBooster timeline exceeds total encoded image limit")?;
            self.previous = Some(Raster { x, y, image });
            Overlay::Image { x, y, width, height, packed, delta }
        };
        self.push(wait, Some(overlay), None)
    }

    fn push(&mut self, wait: i32, overlay: Option<Overlay>, wav: Option<Vec<u8>>) -> Result<()> {
        if self.frames.len() >= FRAME_LIMIT {
            return Err("EffectBooster timeline frame count limit exceeded".into());
        }
        if wait > 60_000 {
            return Err("EffectBooster timeline delay limit exceeded".into());
        }
        self.frames.push(Frame {
            id: next_frame_id(),
            wait_ms: wait.max(0) as u32,
            click: wait < 0,
            overlay,
            wav,
        });
        Ok(())
    }
}

pub(crate) struct Draw<'a> {
    pub(crate) animation: i32,
    pub(crate) wait: i32,
    pub(crate) image: Option<&'a Image>,
    pub(crate) position: Option<[i32; 2]>,
    pub(crate) movement: Option<[i32; 2]>,
    pub(crate) default: [i32; 2],
    pub(crate) clip: Option<[i32; 4]>,
    pub(crate) speed: u8,
    pub(crate) paint: i32,
}

fn motion_step(start: [i32; 2], goal: [i32; 2], speed: u8) -> [i32; 2] {
    let difference = [
        f64::from(goal[0]) - f64::from(start[0]),
        f64::from(goal[1]) - f64::from(start[1]),
    ];
    let distance = difference[0].hypot(difference[1]);
    if distance <= f64::from(speed) {
        return goal;
    }
    let scale = f64::from(speed) / distance;
    std::array::from_fn(|axis| {
        let target = i64::from(start[axis]) + (difference[axis] * scale).round_ties_even() as i64;
        target.clamp(
            i64::from(start[axis].min(goal[axis])),
            i64::from(start[axis].max(goal[axis])),
        ) as i32
    })
}

fn clip_image(
    image: &Image,
    x: i32,
    y: i32,
    [cx, cy, cw, ch]: [i32; 4],
) -> Option<(Image, i32, i32)> {
    let (left, top) = (x.max(cx).max(0), y.max(cy).max(0));
    let (right, bottom) = (
        x.saturating_add(image.w as i32)
            .min(cx.saturating_add(cw))
            .min(WIDTH as i32),
        y.saturating_add(image.h as i32)
            .min(cy.saturating_add(ch))
            .min(HEIGHT as i32),
    );
    if left >= right || top >= bottom {
        return None;
    }
    let (w, h) = ((right - left) as u32, (bottom - top) as u32);
    Some((
        image.map(w, h, |xx, yy| {
            ((left - x) as u32 + xx, (top - y) as u32 + yy)
        }),
        left,
        top,
    ))
}

fn base64(bytes: &[u8]) -> String {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for b in bytes.chunks(3) {
        let (x, y, z) = (b[0], *b.get(1).unwrap_or(&0), *b.get(2).unwrap_or(&0));
        for a in [x >> 2, (x & 3) << 4 | y >> 4] {
            out.push(CHARS[a as usize] as char);
        }
        out.push(if b.len() >= 2 {
            CHARS[((y & 15) << 2 | z >> 6) as usize] as char
        } else {
            '='
        });
        out.push(if b.len() >= 3 {
            CHARS[(z & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod motion_tests {
    use super::*;
    #[test]
    fn speed_is_distance_and_snaps_to_the_goal() {
        assert_eq!(motion_step([0, 0], [6, 8], 5), [3, 4]);
        assert_eq!(motion_step([3, 4], [6, 8], 5), [6, 8]);
        assert_eq!(motion_step([6, 8], [3, -2], 5), [5, 3]);
        assert_eq!(
            motion_step([i32::MIN, 0], [i32::MAX, 0], 255),
            [i32::MIN + 255, 0]
        );
    }
}
