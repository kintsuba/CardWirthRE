//! Bounded, acknowledged JPY1 temporary drawing. The scenario only resumes after the last frame.
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{json, Value};

use crate::effect_booster::Image;
use crate::jpdc::{HEIGHT, WIDTH};

type Result<T> = std::result::Result<T, String>;
const FRAME_LIMIT: usize = 128;
const PNG_LIMIT: usize = 8 * 1024 * 1024;

struct Frame {
    id: u64,
    wait_ms: u32,
    click: bool,
    overlay: Value,
}

#[derive(Clone)]
pub(crate) struct Plan {
    frames: Rc<Vec<Frame>>,
    index: usize,
}

impl Plan {
    pub(crate) fn view(&self) -> Value {
        let frame = &self.frames[self.index];
        let mut view = json!({
            "phase":"effect_booster_playback", "finished":false, "can_save":false,
            "effect_booster_frame_id":frame.id,
            "effect_booster_wait_ms":frame.wait_ms,
            "effect_booster_wait_requires_click":frame.click,
        });
        if frame.overlay.is_null() {
            view["effect_booster_clear_overlay"] = true.into();
        } else {
            view["effect_booster_overlay"] = frame.overlay.clone();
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
        self.index += 1;
        Ok(false)
    }
}

pub(crate) struct Builder {
    permanent: Image,
    transient: Option<Image>,
    frames: Vec<Frame>,
    last_position: [i32; 2],
    encoded: usize,
}

impl Builder {
    pub(crate) fn new() -> Self {
        Self {
            permanent: Image {
                w: WIDTH,
                h: HEIGHT,
                rgba: vec![0; (WIDTH * HEIGHT * 4) as usize],
            },
            transient: None,
            frames: Vec::new(),
            last_position: [0, 0],
            encoded: 0,
        }
    }

    pub(crate) fn finish(self) -> Option<Plan> {
        (!self.frames.is_empty()).then(|| Plan {
            frames: Rc::new(self.frames),
            index: 0,
        })
    }

    pub(crate) fn new_recipe(&mut self) {
        // Positions are recipe-local; the temporal canvas itself belongs to the background change.
        self.last_position = [0, 0];
        if let Some(transient) = self.transient.take() {
            self.permanent = transient;
        }
    }

    pub(crate) fn add(
        &mut self,
        animation: i32,
        wait: i32,
        image: Option<&Image>,
        position: Option<[i32; 2]>,
        movement: Option<[i32; 2]>,
        default: [i32; 2],
        clip: Option<[i32; 4]>,
    ) -> Result<()> {
        if animation == 4 && wait == 0 {
            return Ok(());
        }
        if self.frames.len() >= FRAME_LIMIT || wait > 60_000 {
            return Err("EffectBooster timeline frame or delay limit exceeded".into());
        }
        if animation != 4 {
            self.transient = None;
            let [mut x, mut y] = position.unwrap_or(if movement.is_some() {
                self.last_position
            } else {
                default
            });
            if let Some([dx, dy]) = movement {
                x = x.saturating_add(dx);
                y = y.saturating_add(dy);
            }
            if let Some(image) = image {
                let region = clip.unwrap_or([0, 0, WIDTH as i32, HEIGHT as i32]);
                let Some((clipped, cx, cy)) = clip_image(image, x, y, region) else {
                    return self.record(wait);
                };
                if animation == 1 {
                    self.permanent.blit(&clipped, cx, cy, 0);
                } else {
                    let mut transient = self.permanent.clone();
                    transient.blit(&clipped, cx, cy, 0);
                    self.transient = Some(transient);
                }
            }
            // In Reboot the cached position updates after a speed-driven move, not a single draw.
        }
        self.record(wait)
    }

    fn record(&mut self, wait: i32) -> Result<()> {
        let canvas = self.transient.as_ref().unwrap_or(&self.permanent);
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
            Value::Null
        } else {
            let [x, y, r, b] = bounds;
            let (image, _, _) = clip_image(canvas, 0, 0, [x, y, r - x + 1, b - y + 1]).unwrap();
            let png = image.png()?;
            self.encoded = self
                .encoded
                .checked_add(png.len())
                .filter(|n| *n <= PNG_LIMIT)
                .ok_or("EffectBooster timeline exceeds total encoded image limit")?;
            json!({ "x":x, "y":y, "width":image.w, "height":image.h, "png_b64": base64(&png) })
        };
        static NEXT: AtomicU64 = AtomicU64::new(1);
        self.frames.push(Frame {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            wait_ms: wait.max(0) as u32,
            click: wait < 0,
            overlay,
        });
        Ok(())
    }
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
