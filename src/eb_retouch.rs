//! Image retouches observed in existing EffectBooster scenarios. Independent
//! implementation of the option behavior exercised by CardWirthPy-Reboot.
const MAX_PIXELS: usize = 1024 * 1024;

fn bounds(buf: &[u8], width: u32, height: u32) -> Result<(usize, usize), String> {
    let (w, h) = (width as usize, height as usize);
    let area = w
        .checked_mul(h)
        .filter(|&pixels| (1..=MAX_PIXELS).contains(&pixels));
    if area.map(|pixels| pixels * 4) != Some(buf.len()) {
        return Err("invalid EffectBooster image for retouch".into());
    }
    Ok((w, h))
}

fn channel(value: i32) -> u8 {
    value.clamp(0, 255) as u8
}

fn luma(rgb: &[u8]) -> i32 {
    (306 * i32::from(rgb[0]) + 601 * i32::from(rgb[1]) + 117 * i32::from(rgb[2])) / 1024
}

fn offset_rgb(pixel: &mut [u8], amount: i32) {
    for value in &mut pixel[..3] {
        *value = channel(i32::from(*value) + amount);
    }
}

// Fixed, stateless sequence: render/resume does not consume the game PRNG,
// and retrieving the same static frame twice gives the same pixels.
fn jitter(pixel: u32, salt: u32) -> u32 {
    let mut state = pixel.wrapping_add(salt).wrapping_mul(0x9e37_79b9);
    state ^= state >> 16;
    state = state.wrapping_mul(0x85eb_ca6b);
    state ^ (state >> 13)
}

fn kernel(filter: i32) -> Option<([[i32; 3]; 3], i32)> {
    match filter {
        1 => Some(([[1; 3]; 3], 9)),
        2 => Some(([[-1; 3], [-1, 24, -1], [-1; 3]], 16)),
        4 => Some(([[-1; 3], [0, 1, 0], [1; 3]], 1)),
        _ => None,
    }
}

fn convolve(image: &mut [u8], w: usize, h: usize, weights: [[i32; 3]; 3], divisor: i32) {
    let input = image.to_vec();
    for (i, pixel) in image.chunks_exact_mut(4).enumerate() {
        let x = i % w;
        let y = i / w;
        let xs = [x.saturating_sub(1), x, (x + 1).min(w - 1)];
        let ys = [y.saturating_sub(1), y, (y + 1).min(h - 1)];
        let mut rgb = [0; 3];
        for (row, sy) in weights.iter().zip(ys) {
            for (&weight, sx) in row.iter().zip(xs) {
                let pos = (sy * w + sx) * 4;
                for (sum, &value) in rgb.iter_mut().zip(&input[pos..pos + 3]) {
                    *sum += i32::from(value) * weight;
                }
            }
        }
        for (d, sum) in pixel.iter_mut().zip(rgb) {
            *d = channel(sum / divisor);
        }
    }
}

fn spread(image: &mut [u8], w: usize) {
    let input = image.to_vec();
    for (i, dest) in image.chunks_exact_mut(4).enumerate() {
        let move_x = 2 + (jitter(i as u32, 601) % 5) as usize;
        let move_y = 2 + (jitter(i as u32, 117) % 5) as usize;
        let x = (i % w).saturating_sub(move_x);
        let y = (i / w).saturating_sub(move_y);
        let pos = (y * w + x) * 4;
        dest.copy_from_slice(&input[pos..pos + 4]);
    }
}

pub(crate) fn permits_colorkey(colormap: i32, filter: i32, paintmode: i32) -> bool {
    paintmode == 3 || (colormap == 0 && !matches!(filter, 1 | 2 | 4 | 9))
}

/// Apply filter then color tone to straight-alpha RGBA, before mirroring
/// or choosing the transparency color.
pub(crate) fn apply(
    image: &mut [u8],
    width: u32,
    height: u32,
    colormap: i32,
    filter: i32,
) -> Result<(), String> {
    let (w, h) = bounds(image, width, height)?;
    let tone = match colormap {
        0 => None,
        1 => Some([0, 0, 0]),
        2 => Some([30, 0, -30]),
        4 => Some([255, 0, 0]),
        6 => Some([0, 0, 255]),
        10 => Some([0, -255, -255]),
        value => return Err(format!("unsupported EffectBooster colormap={value}")),
    };
    if let Some((weights, divisor)) = kernel(filter) {
        convolve(image, w, h, weights, divisor);
    } else {
        match filter {
            0 => {}
            8 => spread(image, w),
            9 => {
                for pixel in image.chunks_exact_mut(4) {
                    for value in &mut pixel[..3] {
                        *value = 255 - *value;
                    }
                }
            }
            value => return Err(format!("unsupported EffectBooster filter={value}")),
        }
    }
    if let Some(tone) = tone {
        for pixel in image.chunks_exact_mut(4) {
            let gray = luma(pixel);
            for (dest, tint) in pixel.iter_mut().zip(tone) {
                *dest = channel(gray + tint);
            }
        }
    }
    Ok(())
}

pub(crate) fn noise_permits_colorkey(noise: i32, point: i32, paintmode: i32) -> bool {
    paintmode == 3 || !(noise == 3 || (noise == 1 && point != 0))
}

/// Apply a noise operation after mirroring, before selecting the color key.
pub(crate) fn apply_noise(
    image: &mut [u8],
    width: u32,
    height: u32,
    noise: i32,
    point: i32,
) -> Result<(), String> {
    let (w, _) = bounds(image, width, height)?;
    match noise {
        0 => {}
        1 => {
            for pixel in image.chunks_exact_mut(4) {
                offset_rgb(pixel, point.clamp(-255, 255));
            }
        }
        3 => {
            let point = point.clamp(-1, 255);
            if point < 0 {
                for (i, pixel) in image.chunks_exact_mut(4).enumerate() {
                    let sample = if jitter(i as u32, 306) & 1 == 0 {
                        0
                    } else {
                        255
                    };
                    pixel[..3].fill(sample);
                }
            } else if point > 0 {
                for (i, pixel) in image.chunks_exact_mut(4).enumerate() {
                    let delta = (jitter(i as u32, 306) % (point as u32 * 2 + 1)) as i32 - point;
                    offset_rgb(pixel, delta);
                }
            }
        }
        5 => {
            let side = point.clamp(0, 255) as usize;
            if side > 1 {
                let original = image.to_vec();
                for (i, pixel) in image.chunks_exact_mut(4).enumerate() {
                    let x = i % w;
                    let y = i / w;
                    let pos = ((y / side * side) * w + x / side * side) * 4;
                    pixel.copy_from_slice(&original[pos..pos + 4]);
                }
            }
        }
        value => return Err(format!("unsupported EffectBooster noise={value}")),
    }
    Ok(())
}

/// Pattern written into the already-composited canvas, only when the
/// caller requests mask transparency. In the legacy renderer, stripes
/// use the part's offset on their patterned axis but start at zero on
/// the other axis; the mesh is global.
pub(crate) fn mask_pattern(
    canvas: &mut [u8],
    width: u32,
    height: u32,
    mode: i32,
    rect: [i32; 4],
) -> Result<(), String> {
    paint_pattern(canvas, width, height, mode, rect, true)
}

/// Post-resize pattern for a single part, prior to paintmode alpha.
pub(crate) fn mask_part(
    image: &mut [u8],
    width: u32,
    height: u32,
    mode: i32,
    force_alpha: bool,
) -> Result<(), String> {
    paint_pattern(
        image,
        width,
        height,
        mode,
        [0, 0, width as i32, height as i32],
        force_alpha,
    )
}

fn paint_pattern(
    image: &mut [u8],
    width: u32,
    height: u32,
    mode: i32,
    rect: [i32; 4],
    force_alpha: bool,
) -> Result<(), String> {
    if mode == 0 {
        return Ok(());
    }
    if !matches!(mode, 1..=3) {
        return Err(format!("unsupported EffectBooster mask={mode}"));
    }
    let (width, _) = bounds(image, width, height)?;
    let mut mark = [image[0], image[1], image[2], image[3]];
    if force_alpha {
        mark[3] = 0;
    }
    let [x0, y0, span_x, span_y] = rect.map(i64::from);
    let stripe = |pos: i64, offset: i64, span: i64| {
        let d = pos - offset;
        d >= 0 && d % 2 == 0 && d / 2 < span / 2 - 1
    };
    for (i, pixel) in image.chunks_exact_mut(4).enumerate() {
        let x = (i % width) as i64;
        let y = (i / width) as i64;
        let matches = match mode {
            1 => y <= span_y && stripe(x, x0, span_x),
            2 => x <= span_x && stripe(y, y0, span_y),
            3 => (x + y) % 2 == 0,
            _ => unreachable!(),
        };
        if matches {
            pixel.copy_from_slice(&mark);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grays_and_tints_leave_alpha_untouched() {
        let original = [255, 0, 0, 80, 0, 255, 0, 0, 0, 0, 255, 255];
        let mut image = original;
        apply(&mut image, 3, 1, 1, 0).unwrap();
        assert_eq!(image, [76, 76, 76, 80, 149, 149, 149, 0, 29, 29, 29, 255]);
        let mut image = original;
        apply(&mut image, 3, 1, 2, 0).unwrap();
        assert_eq!(image, [106, 76, 46, 80, 179, 149, 119, 0, 59, 29, 0, 255]);
        let mut image = original;
        apply(&mut image, 3, 1, 10, 0).unwrap();
        assert_eq!(image, [76, 0, 0, 80, 149, 0, 0, 0, 29, 0, 0, 255]);
    }

    #[test]
    fn spread_and_grayscale_reproduce_the_opening_recipe() {
        let original: Vec<u8> = (0..64)
            .flat_map(|i| [i, (i * 3) % 192, 100, i * 4])
            .collect();
        let mut image = original.clone();
        apply(&mut image, 8, 8, 1, 8).unwrap();
        assert_eq!(&image[..4], &[11, 11, 11, 0]);
        for (i, pixel) in image.chunks_exact(4).enumerate() {
            let src = usize::from(pixel[3] / 4);
            let (x, y) = (i % 8, i / 8);
            assert!((x.saturating_sub(6)..=x.saturating_sub(2)).contains(&(src % 8)));
            assert!((y.saturating_sub(6)..=y.saturating_sub(2)).contains(&(src / 8)));
            assert_eq!(pixel[0], luma(&original[src * 4..]) as u8);
            assert_eq!((pixel[0], pixel[1]), (pixel[1], pixel[2]));
        }
        let mut second = original;
        apply(&mut second, 8, 8, 1, 8).unwrap();
        assert_eq!(image, second);
    }

    #[test]
    fn filters_replicate_edge_sample_and_do_not_change_alpha() {
        let mut blur = [0, 30, 60, 0, 90, 120, 150, 17];
        let mut sharp = blur;
        let mut emboss = blur;
        let mut negative = blur;
        apply(&mut blur, 2, 1, 0, 1).unwrap();
        apply(&mut sharp, 2, 1, 0, 2).unwrap();
        apply(&mut emboss, 2, 1, 0, 4).unwrap();
        apply(&mut negative, 2, 1, 0, 9).unwrap();
        assert_eq!(blur, [30, 60, 90, 0, 60, 90, 120, 17]);
        assert_eq!(sharp, [0, 13, 43, 0, 106, 136, 166, 17]);
        assert_eq!(emboss, [0, 30, 60, 0, 90, 120, 150, 17]);
        assert_eq!(negative, [255, 225, 195, 0, 165, 135, 105, 17]);
    }

    #[test]
    fn noise_validates_bounds_and_preserves_mosaic_alpha() {
        let mut pixels = [10, 20, 250, 9, 30, 40, 50, 234];
        apply_noise(&mut pixels, 2, 1, 1, 10).unwrap();
        assert_eq!(pixels, [20, 30, 255, 9, 40, 50, 60, 234]);
        apply_noise(&mut pixels, 2, 1, 5, 2).unwrap();
        assert_eq!(&pixels[..4], &pixels[4..]);
        assert_eq!(pixels[7], 9);
        assert!(apply_noise(&mut pixels, u32::MAX, u32::MAX, 3, -1).is_err());
        assert!(permits_colorkey(0, 8, 0));
        assert!(!permits_colorkey(1, 8, 0));
        assert!(permits_colorkey(1, 8, 3));
        assert!(!noise_permits_colorkey(1, 1, 0));
        assert!(noise_permits_colorkey(1, 0, 0));
    }

    #[test]
    fn part_masks_preserve_top_left_color_and_legacy_border_gap() {
        let mut vertical = [12, 34, 56, 255].repeat(8 * 8);
        vertical[..4].copy_from_slice(&[4, 42, 99, 112]);
        let mut horizontal = vertical.clone();
        let mut mesh = vertical.clone();
        mask_part(&mut vertical, 8, 8, 1, false).unwrap();
        mask_part(&mut horizontal, 8, 8, 2, true).unwrap();
        mask_part(&mut mesh, 8, 8, 3, true).unwrap();
        let pixel = |x: usize, y: usize| (y * 8 + x) * 4;
        assert_eq!(&vertical[pixel(4, 5)..pixel(4, 5) + 4], &[4, 42, 99, 112]);
        assert_eq!(&vertical[pixel(6, 5)..pixel(6, 5) + 4], &[12, 34, 56, 255]);
        assert_eq!(horizontal[pixel(5, 4) + 3], 0);
        assert_eq!(horizontal[pixel(5, 6) + 3], 255);
        assert_eq!(mesh[pixel(7, 7) + 3], 0);
        assert_eq!(mesh[pixel(7, 6) + 3], 255);
    }

    #[test]
    fn aggregate_masks_force_alpha_with_legacy_offsets() {
        let mut vertical = [12, 34, 56, 254].repeat(8 * 8);
        let mut horizontal = vertical.clone();
        let mut mesh = vertical.clone();
        mask_pattern(&mut vertical, 8, 8, 1, [-2, 6, 8, 3]).unwrap();
        mask_pattern(&mut horizontal, 8, 8, 2, [6, 1, 3, 8]).unwrap();
        mask_pattern(&mut mesh, 8, 8, 3, [4, 4, 1, 1]).unwrap();
        let alpha = |pixels: &[u8], x: usize, y: usize| pixels[(y * 8 + x) * 4 + 3];
        assert_eq!(alpha(&vertical, 0, 3), 0);
        assert_eq!(alpha(&vertical, 2, 2), 0);
        assert_eq!(alpha(&vertical, 2, 4), 254);
        assert_eq!(alpha(&vertical, 4, 1), 254);
        assert_eq!(alpha(&horizontal, 3, 1), 0);
        assert_eq!(alpha(&horizontal, 4, 1), 254);
        assert_eq!(alpha(&mesh, 0, 0), 0);
        assert_eq!(alpha(&mesh, 7, 7), 0);
    }
}
