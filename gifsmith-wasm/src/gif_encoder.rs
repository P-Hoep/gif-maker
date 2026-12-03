use crate::models::{DecodedGifFrame, DitherMode, PlaybackMode};
use color_quant::NeuQuant;
use gif::{ColorOutput, DecodeOptions, DisposalMethod, Encoder, Frame, Repeat};
use std::borrow::Cow;

/// Decoded animated GIF with fully composited RGBA frames and timing metadata.
#[derive(Debug, Clone)]
pub struct DecodedGif {
    pub width: u32,
    pub height: u32,
    pub duration: f64,
    pub fps: f64,
    pub frames: Vec<DecodedGifFrame>,
}

/// Decodes a GIF byte slice into fully composited RGBA frames, honoring GIF disposal methods.
pub fn decode_gif_bytes(bytes: &[u8]) -> Result<DecodedGif, String> {
    let mut opts = DecodeOptions::new();
    opts.set_color_output(ColorOutput::RGBA);
    let mut decoder = opts
        .read_info(bytes)
        .map_err(|e| format!("Couldn't decode GIF header: {e}"))?;

    let width = decoder.width() as usize;
    let height = decoder.height() as usize;
    if width == 0 || height == 0 {
        return Err("This GIF has invalid dimensions.".to_string());
    }

    let canvas_len = width * height * 4;
    let mut canvas = vec![0u8; canvas_len];
    let mut prev_canvas = vec![0u8; canvas_len];
    let mut frames = Vec::new();
    let mut cursor_time = 0.0_f64;

    while let Some(frame) = decoder
        .read_next_frame()
        .map_err(|e| format!("Couldn't read GIF frame: {e}"))?
    {
        if frame.dispose == DisposalMethod::Previous {
            prev_canvas.copy_from_slice(&canvas);
        }

        let fx = frame.left as usize;
        let fy = frame.top as usize;
        let fw = frame.width as usize;
        let fh = frame.height as usize;

        // Composite frame over canvas (alpha-aware).
        for row in 0..fh {
            let cy = fy + row;
            if cy >= height {
                break;
            }
            for col in 0..fw {
                let cx = fx + col;
                if cx >= width {
                    break;
                }
                let src_idx = (row * fw + col) * 4;
                if src_idx + 3 >= frame.buffer.len() {
                    continue;
                }
                let a = frame.buffer[src_idx + 3];
                if a == 0 {
                    continue;
                }
                let dst_idx = (cy * width + cx) * 4;
                canvas[dst_idx] = frame.buffer[src_idx];
                canvas[dst_idx + 1] = frame.buffer[src_idx + 1];
                canvas[dst_idx + 2] = frame.buffer[src_idx + 2];
                canvas[dst_idx + 3] = 255;
            }
        }

        // GIF delay is in hundredths of a second; browsers treat 0 or 1 as ~10cs (100ms) or 2cs.
        let delay_cs = if frame.delay < 2 { 10 } else { frame.delay };
        let delay_sec = delay_cs as f64 / 100.0;
        let start_time = cursor_time;
        cursor_time += delay_sec;

        frames.push(DecodedGifFrame {
            rgba: canvas.clone(),
            delay_cs,
            start_time,
            end_time: cursor_time,
        });

        match frame.dispose {
            DisposalMethod::Background => {
                for row in 0..fh {
                    let cy = fy + row;
                    if cy >= height {
                        break;
                    }
                    for col in 0..fw {
                        let cx = fx + col;
                        if cx >= width {
                            break;
                        }
                        let dst_idx = (cy * width + cx) * 4;
                        canvas[dst_idx] = 0;
                        canvas[dst_idx + 1] = 0;
                        canvas[dst_idx + 2] = 0;
                        canvas[dst_idx + 3] = 0;
                    }
                }
            }
            DisposalMethod::Previous => {
                canvas.copy_from_slice(&prev_canvas);
            }
            _ => {}
        }
    }

    if frames.is_empty() {
        return Err("This GIF contains no frames.".to_string());
    }

    let duration = cursor_time.max(0.1);
    let fps = (frames.len() as f64 / duration).clamp(1.0, 60.0);

    Ok(DecodedGif {
        width: width as u32,
        height: height as u32,
        duration,
        fps,
        frames,
    })
}

/// Generates a warm, looping synthetic demo clip (480×270, 3.0s @ 15 fps) right in Rust/Wasm
/// so anyone can test trim, crop, text overlays, boomerang, and export in one click.
pub fn generate_demo_clip() -> DecodedGif {
    let width = 480usize;
    let height = 270usize;
    let fps = 15u32;
    let frame_count = 45usize; // 3.0 seconds
    let delay_cs = (100.0 / fps as f64).round() as u16;
    let frame_dur = delay_cs as f64 / 100.0;

    let mut frames = Vec::with_capacity(frame_count);
    let mut cursor = 0.0_f64;

    for f in 0..frame_count {
        let t = f as f64 / frame_count as f64;
        let phase = t * std::f64::consts::TAU;
        let mut rgba = vec![0u8; width * height * 4];

        // Orbiting warm sun coordinates
        let sun_x = width as f64 * (0.5 + 0.24 * phase.cos());
        let sun_y = height as f64 * (0.44 + 0.16 * (phase * 2.0).sin());
        let sun_r = 46.0_f64;

        // Second smaller orb
        let orb_x = width as f64 * (0.5 - 0.30 * (phase + 0.8).cos());
        let orb_y = height as f64 * (0.56 + 0.18 * (phase + 0.8).sin());
        let orb_r = 22.0_f64;

        for y in 0..height {
            let yn = y as f64 / height as f64;
            // Warm studio dusk gradient background
            let bg_r = 22.0 + 38.0 * (1.0 - yn) + 18.0 * (yn * 3.0 + phase).sin().abs();
            let bg_g = 16.0 + 20.0 * (1.0 - yn);
            let bg_b = 18.0 + 26.0 * yn;

            // Rolling ember horizon wave
            let wave1_y = height as f64 * 0.68
                + 18.0 * (phase + (y as f64 * 0.01)).sin();
            let _ = wave1_y;

            for x in 0..width {
                let xn = x as f64 / width as f64;
                let mut r = bg_r;
                let mut g = bg_g;
                let mut b = bg_b;

                // Soft atmospheric glow around the sun
                let dx = x as f64 - sun_x;
                let dy = y as f64 - sun_y;
                let dist = (dx * dx + dy * dy).sqrt();
                if dist < sun_r * 3.2 {
                    let glow = (1.0 - dist / (sun_r * 3.2)).powi(2);
                    r += glow * 165.0;
                    g += glow * 72.0;
                    b += glow * 32.0;
                }
                if dist < sun_r {
                    let core = 1.0 - (dist / sun_r).powi(2) * 0.35;
                    r = 255.0 * core;
                    g = 142.0 * core + 70.0 * (1.0 - dist / sun_r);
                    b = 88.0 * core + 85.0 * (1.0 - dist / sun_r);
                }

                // Secondary cream orb
                let odx = x as f64 - orb_x;
                let ody = y as f64 - orb_y;
                let odist = (odx * odx + ody * ody).sqrt();
                if odist < orb_r * 2.4 {
                    let glow = (1.0 - odist / (orb_r * 2.4)).powi(2);
                    r += glow * 80.0;
                    g += glow * 95.0;
                    b += glow * 75.0;
                }
                if odist < orb_r {
                    r = 244.0;
                    g = 232.0;
                    b = 212.0;
                }

                // Layered foreground waves
                let w1 = height as f64 * 0.72
                    + 16.0 * (xn * std::f64::consts::TAU * 1.5 + phase).sin()
                    + 7.0 * (xn * std::f64::consts::TAU * 3.0 - phase).cos();
                let w2 = height as f64 * 0.82
                    + 12.0 * (xn * std::f64::consts::TAU * 2.0 - phase * 1.0).cos();

                if (y as f64) > w2 {
                    r = r * 0.25 + 24.0;
                    g = g * 0.25 + 16.0;
                    b = b * 0.25 + 14.0;
                } else if (y as f64) > w1 {
                    let depth = ((y as f64 - w1) / 36.0).clamp(0.0, 1.0);
                    r = r * (0.45 - 0.15 * depth) + 76.0 * (1.0 - depth * 0.5);
                    g = g * (0.45 - 0.15 * depth) + 36.0 * (1.0 - depth * 0.5);
                    b = b * (0.45 - 0.15 * depth) + 26.0 * (1.0 - depth * 0.5);
                }

                let idx = (y * width + x) * 4;
                rgba[idx] = r.clamp(0.0, 255.0) as u8;
                rgba[idx + 1] = g.clamp(0.0, 255.0) as u8;
                rgba[idx + 2] = b.clamp(0.0, 255.0) as u8;
                rgba[idx + 3] = 255;
            }
        }

        let start = cursor;
        cursor += frame_dur;
        frames.push(DecodedGifFrame {
            rgba,
            delay_cs,
            start_time: start,
            end_time: cursor,
        });
    }

    DecodedGif {
        width: width as u32,
        height: height as u32,
        duration: cursor,
        fps: fps as f64,
        frames,
    }
}

/// Applies Forward / Reverse / Boomerang ordering to frame indices.
pub fn playback_sequence(frame_count: usize, playback: PlaybackMode) -> Vec<usize> {
    if frame_count == 0 {
        return Vec::new();
    }
    match playback {
        PlaybackMode::Forward => (0..frame_count).collect(),
        PlaybackMode::Reverse => (0..frame_count).rev().collect(),
        PlaybackMode::Boomerang => {
            let mut seq: Vec<usize> = (0..frame_count).collect();
            seq.extend((0..frame_count).rev());
            seq
        }
    }
}

/// Collects an evenly strided subset (~160k pixels) of all frames for palette training,
/// one frame at a time so frames never need to be resident in Wasm memory together.
pub struct PaletteSampler {
    stride: usize,
    counter: usize,
    samples: Vec<u8>,
}

impl PaletteSampler {
    pub fn new(total_pixels: usize) -> Self {
        let stride = (total_pixels / 160_000).max(1);
        Self {
            stride,
            counter: 0,
            samples: Vec::with_capacity((total_pixels / stride + 16) * 4),
        }
    }

    pub fn push_frame(&mut self, rgba: &[u8]) {
        for chunk in rgba.chunks_exact(4) {
            if self.counter % self.stride == 0 {
                self.samples.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            self.counter += 1;
        }
    }

    pub fn finish(mut self) -> Vec<u8> {
        if self.samples.is_empty() {
            self.samples.extend_from_slice(&[0, 0, 0, 255]);
        }
        self.samples
    }
}

/// Fast 5-bit-per-channel RGB lookup table (32×32×32 = 32,768 entries) for O(1) nearest-palette lookup.
pub struct PaletteLut {
    pub palette: Vec<u8>,
    pub color_count: usize,
    pub transparent_index: Option<u8>,
    lut: Vec<u8>,
}

impl PaletteLut {
    /// Builds a global optimal palette across all frames using NeuQuant, then precomputes the RGB555 LUT.
    pub fn build(frames: &[Vec<u8>], max_colors: u32, reserve_transparent: bool) -> Self {
        let total_pixels: usize = frames.iter().map(|f| f.len() / 4).sum();
        let mut sampler = PaletteSampler::new(total_pixels);
        for frame in frames {
            sampler.push_frame(frame);
        }
        Self::from_samples(sampler.finish(), max_colors, reserve_transparent)
    }

    /// Builds the palette + LUT from pre-collected RGBA samples (see [`PaletteSampler`]).
    pub fn from_samples(samples: Vec<u8>, max_colors: u32, reserve_transparent: bool) -> Self {
        let usable_colors = if reserve_transparent {
            max_colors.clamp(8, 255) as usize
        } else {
            max_colors.clamp(8, 256) as usize
        };

        // NeuQuant produces 256 colors; for smaller palettes we build a clean subset / quantizer.
        let nq = NeuQuant::new(10, usable_colors, &samples);
        let mut palette = nq.color_map_rgb();
        let actual_colors = (palette.len() / 3).min(usable_colors);
        palette.truncate(actual_colors * 3);

        let transparent_index = if reserve_transparent {
            let idx = actual_colors as u8;
            palette.extend_from_slice(&[0, 0, 0]);
            Some(idx)
        } else {
            None
        };

        // Precompute 32×32×32 LUT mapping (r>>3, g>>3, b>>3) -> nearest index in 0..actual_colors.
        let mut lut = vec![0u8; 32 * 32 * 32];
        for r5 in 0..32usize {
            let r = ((r5 << 3) | (r5 >> 2)) as i32;
            for g5 in 0..32usize {
                let g = ((g5 << 3) | (g5 >> 2)) as i32;
                for b5 in 0..32usize {
                    let b = ((b5 << 3) | (b5 >> 2)) as i32;
                    let mut best_idx = 0u8;
                    let mut best_dist = i32::MAX;
                    for ci in 0..actual_colors {
                        let pr = palette[ci * 3] as i32;
                        let pg = palette[ci * 3 + 1] as i32;
                        let pb = palette[ci * 3 + 2] as i32;
                        let dr = r - pr;
                        let dg = g - pg;
                        let db = b - pb;
                        // Perceptually weighted Euclidean distance (redmean-inspired)
                        let dist = dr * dr * 2 + dg * dg * 4 + db * db * 3;
                        if dist < best_dist {
                            best_dist = dist;
                            best_idx = ci as u8;
                        }
                    }
                    lut[(r5 << 10) | (g5 << 5) | b5] = best_idx;
                }
            }
        }

        Self {
            palette,
            color_count: actual_colors,
            transparent_index,
            lut,
        }
    }

    /// Rebuilds a LUT from parts produced by [`PaletteLut::lut_bytes`] (used by Web Workers).
    pub fn from_parts(palette: Vec<u8>, color_count: usize, lut: Vec<u8>) -> Result<Self, String> {
        if lut.len() != 32 * 32 * 32 {
            return Err(format!("Invalid palette LUT length {}", lut.len()));
        }
        if palette.len() < color_count * 3 || color_count == 0 {
            return Err("Invalid palette".to_string());
        }
        Ok(Self {
            palette,
            color_count,
            transparent_index: None,
            lut,
        })
    }

    pub fn lut_bytes(&self) -> &[u8] {
        &self.lut
    }

    #[inline]
    pub fn nearest(&self, r: u8, g: u8, b: u8) -> u8 {
        let key = (((r as usize) >> 3) << 10) | (((g as usize) >> 3) << 5) | ((b as usize) >> 3);
        self.lut[key]
    }
}

/// 4×4 Bayer ordered dithering matrix (normalized to -0.5..0.5).
const BAYER_4X4: [[f32; 4]; 4] = [
    [0.0 / 16.0 - 0.5, 8.0 / 16.0 - 0.5, 2.0 / 16.0 - 0.5, 10.0 / 16.0 - 0.5],
    [12.0 / 16.0 - 0.5, 4.0 / 16.0 - 0.5, 14.0 / 16.0 - 0.5, 6.0 / 16.0 - 0.5],
    [3.0 / 16.0 - 0.5, 11.0 / 16.0 - 0.5, 1.0 / 16.0 - 0.5, 9.0 / 16.0 - 0.5],
    [15.0 / 16.0 - 0.5, 7.0 / 16.0 - 0.5, 13.0 / 16.0 - 0.5, 5.0 / 16.0 - 0.5],
];

/// Bayer offset amplitude: tighter for large palettes, wider for small ones.
/// Shared with the WebGPU shader so both paths produce identical indices.
pub fn bayer_spread(color_count: usize) -> f32 {
    if color_count <= 32 {
        44.0
    } else if color_count <= 96 {
        32.0
    } else {
        22.0
    }
}

/// Quantizes an RGBA frame into palette indices using Sierra Lite, Bayer 4×4, or None dithering.
pub fn quantize_frame(
    rgba: &[u8],
    width: usize,
    height: usize,
    lut: &PaletteLut,
    dither: DitherMode,
) -> Vec<u8> {
    let pixel_count = width * height;
    let mut indices = vec![0u8; pixel_count];

    match dither {
        DitherMode::None => {
            for i in 0..pixel_count {
                let p = i * 4;
                indices[i] = lut.nearest(rgba[p], rgba[p + 1], rgba[p + 2]);
            }
        }
        DitherMode::Bayer => {
            let spread = bayer_spread(lut.color_count);
            for y in 0..height {
                let row_bayer = &BAYER_4X4[y & 3];
                for x in 0..width {
                    let i = y * width + x;
                    let p = i * 4;
                    let offset = row_bayer[x & 3] * spread;
                    let r = (rgba[p] as f32 + offset).clamp(0.0, 255.0) as u8;
                    let g = (rgba[p + 1] as f32 + offset).clamp(0.0, 255.0) as u8;
                    let b = (rgba[p + 2] as f32 + offset).clamp(0.0, 255.0) as u8;
                    indices[i] = lut.nearest(r, g, b);
                }
            }
        }
        DitherMode::Sierra => {
            // Sierra Lite (sierra2_4a): diffuses error 2/4 right, 1/4 down-left, 1/4 down.
            let mut curr_err = vec![[0i16; 3]; width + 2];
            let mut next_err = vec![[0i16; 3]; width + 2];

            for y in 0..height {
                for slot in next_err.iter_mut() {
                    *slot = [0, 0, 0];
                }
                for x in 0..width {
                    let i = y * width + x;
                    let p = i * 4;
                    let e = curr_err[x + 1];
                    let r = (rgba[p] as i16 + e[0]).clamp(0, 255) as u8;
                    let g = (rgba[p + 1] as i16 + e[1]).clamp(0, 255) as u8;
                    let b = (rgba[p + 2] as i16 + e[2]).clamp(0, 255) as u8;

                    let idx = lut.nearest(r, g, b);
                    indices[i] = idx;

                    let ci = idx as usize * 3;
                    let er = r as i16 - lut.palette[ci] as i16;
                    let eg = g as i16 - lut.palette[ci + 1] as i16;
                    let eb = b as i16 - lut.palette[ci + 2] as i16;

                    // Right: 2/4 (1/2)
                    curr_err[x + 2][0] += er >> 1;
                    curr_err[x + 2][1] += eg >> 1;
                    curr_err[x + 2][2] += eb >> 1;

                    // Down-left: 1/4
                    next_err[x][0] += er >> 2;
                    next_err[x][1] += eg >> 2;
                    next_err[x][2] += eb >> 2;

                    // Down: 1/4
                    next_err[x + 1][0] += er >> 2;
                    next_err[x + 1][1] += eg >> 2;
                    next_err[x + 1][2] += eb >> 2;
                }
                std::mem::swap(&mut curr_err, &mut next_err);
            }
        }
    }

    indices
}

/// Computes the tightest changed rectangle between `prev` and `curr` indexed frames.
/// Unchanged pixels inside the rectangle are replaced with `transparent_idx`.
pub fn diff_frame_rect(
    prev: &[u8],
    curr: &[u8],
    width: usize,
    height: usize,
    transparent_idx: u8,
) -> (u16, u16, u16, u16, Vec<u8>) {
    let mut min_x = width;
    let mut min_y = height;
    let mut max_x = 0usize;
    let mut max_y = 0usize;
    let mut any_diff = false;

    for y in 0..height {
        let row_offset = y * width;
        for x in 0..width {
            let idx = row_offset + x;
            if prev[idx] != curr[idx] {
                any_diff = true;
                if x < min_x {
                    min_x = x;
                }
                if x > max_x {
                    max_x = x;
                }
                if y < min_y {
                    min_y = y;
                }
                if y > max_y {
                    max_y = y;
                }
            }
        }
    }

    if !any_diff {
        // Emit a 1×1 transparent no-op pixel to preserve frame timing.
        return (0, 0, 1, 1, vec![transparent_idx]);
    }

    let sub_w = max_x - min_x + 1;
    let sub_h = max_y - min_y + 1;
    let mut buffer = Vec::with_capacity(sub_w * sub_h);
    for y in min_y..=max_y {
        let row_offset = y * width;
        for x in min_x..=max_x {
            let idx = row_offset + x;
            if prev[idx] == curr[idx] {
                buffer.push(transparent_idx);
            } else {
                buffer.push(curr[idx]);
            }
        }
    }

    (
        min_x as u16,
        min_y as u16,
        sub_w as u16,
        sub_h as u16,
        buffer,
    )
}

/// GIF frame delay in centiseconds for a given output frame rate.
pub fn frame_delay_cs(fps: u32) -> u16 {
    ((100.0 / fps.clamp(5, 30) as f64).round() as u16).max(2)
}

/// One LZW-compressed GIF image block plus its placement, independent of the encoder,
/// so frames can be compressed in parallel (Web Workers) and written in order afterwards.
#[derive(Debug, Clone, PartialEq)]
pub struct EncodedFrame {
    pub left: u16,
    pub top: u16,
    pub width: u16,
    pub height: u16,
    pub transparent: Option<u8>,
    /// Min-code-size byte followed by LZW data (gif's "pre-encoded" layout).
    pub data: Vec<u8>,
}

const ENCODED_HEADER_LEN: usize = 10;

impl EncodedFrame {
    /// Serializes to `[left, top, width, height: u16 LE][has_transparent, idx][data...]`.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(ENCODED_HEADER_LEN + self.data.len());
        for v in [self.left, self.top, self.width, self.height] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.push(self.transparent.is_some() as u8);
        out.push(self.transparent.unwrap_or(0));
        out.extend_from_slice(&self.data);
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < ENCODED_HEADER_LEN + 1 {
            return Err("Encoded frame is truncated.".to_string());
        }
        let u16_at = |i: usize| u16::from_le_bytes([bytes[i], bytes[i + 1]]);
        Ok(Self {
            left: u16_at(0),
            top: u16_at(2),
            width: u16_at(4),
            height: u16_at(6),
            transparent: (bytes[8] != 0).then_some(bytes[9]),
            data: bytes[ENCODED_HEADER_LEN..].to_vec(),
        })
    }
}

/// Frame-diffs (when `prev` and `transparent` are given) and LZW-compresses one indexed frame.
pub fn encode_indexed_frame(
    cur: &[u8],
    prev: Option<&[u8]>,
    width: usize,
    height: usize,
    transparent: Option<u8>,
) -> EncodedFrame {
    let (left, top, w, h, buffer, trans) = match (prev, transparent) {
        (Some(prev), Some(t)) => {
            let (l, tp, w, h, buf) = diff_frame_rect(prev, cur, width, height, t);
            (l, tp, w, h, Cow::Owned(buf), Some(t))
        }
        _ => (0, 0, width as u16, height as u16, Cow::Borrowed(cur), None),
    };
    let mut frame = Frame {
        width: w,
        height: h,
        buffer,
        ..Frame::default()
    };
    frame.make_lzw_pre_encoded();
    EncodedFrame {
        left,
        top,
        width: w,
        height: h,
        transparent: trans,
        data: frame.buffer.into_owned(),
    }
}

/// Writes pre-compressed frames into a GIF stream in output order.
pub struct GifAssembler {
    encoder: Encoder<Vec<u8>>,
    delay_cs: u16,
}

impl GifAssembler {
    pub fn new(width: u16, height: u16, palette: &[u8], fps: u32, loop_forever: bool) -> Result<Self, String> {
        let mut encoder = Encoder::new(Vec::new(), width, height, palette)
            .map_err(|e| format!("Couldn't initialize GIF encoder: {e}"))?;
        let repeat = if loop_forever {
            Repeat::Infinite
        } else {
            Repeat::Finite(0)
        };
        encoder
            .set_repeat(repeat)
            .map_err(|e| format!("Couldn't set GIF loop mode: {e}"))?;
        Ok(Self {
            encoder,
            delay_cs: frame_delay_cs(fps),
        })
    }

    pub fn push(&mut self, f: &EncodedFrame) -> Result<(), String> {
        let frame = Frame {
            delay: self.delay_cs,
            dispose: DisposalMethod::Keep,
            transparent: f.transparent,
            needs_user_input: false,
            top: f.top,
            left: f.left,
            width: f.width,
            height: f.height,
            interlaced: false,
            palette: None,
            buffer: Cow::Borrowed(&f.data),
        };
        self.encoder
            .write_lzw_pre_encoded_frame(&frame)
            .map_err(|e| format!("Failed writing GIF frame: {e}"))
    }

    pub fn finish(self) -> Result<Vec<u8>, String> {
        self.encoder
            .into_inner()
            .map_err(|e| format!("Failed finalizing GIF: {e}"))
    }
}

/// Incremental single-threaded encoder session (legacy pipeline and tests).
pub struct GifEncodeSession {
    assembler: GifAssembler,
    lut: PaletteLut,
    width: usize,
    height: usize,
    dither: DitherMode,
    optimize: bool,
    prev_indices: Option<Vec<u8>>,
}

impl GifEncodeSession {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        sample_frames: &[Vec<u8>],
        width: u16,
        height: u16,
        fps: u32,
        colors: u32,
        dither: DitherMode,
        optimize: bool,
        loop_forever: bool,
    ) -> Result<Self, String> {
        let lut = PaletteLut::build(sample_frames, colors, optimize);
        let assembler = GifAssembler::new(width, height, &lut.palette, fps, loop_forever)?;
        Ok(Self {
            assembler,
            lut,
            width: width as usize,
            height: height as usize,
            dither,
            optimize,
            prev_indices: None,
        })
    }

    pub fn push_rgba_frame(&mut self, rgba: &[u8]) -> Result<(), String> {
        let indices = quantize_frame(rgba, self.width, self.height, &self.lut, self.dither);
        let transparent = if self.optimize { self.lut.transparent_index } else { None };
        let encoded = encode_indexed_frame(
            &indices,
            self.prev_indices.as_deref(),
            self.width,
            self.height,
            transparent,
        );
        self.assembler.push(&encoded)?;
        self.prev_indices = Some(indices);
        Ok(())
    }

    pub fn finish(self) -> Result<Vec<u8>, String> {
        self.assembler.finish()
    }
}

/// Synchronous convenience wrapper for encoding a full sequence of RGBA frames into a GIF.
pub fn encode_gif_bytes(
    frames: &[Vec<u8>],
    width: u16,
    height: u16,
    fps: u32,
    colors: u32,
    dither: DitherMode,
    optimize: bool,
    loop_forever: bool,
    playback: PlaybackMode,
) -> Result<Vec<u8>, String> {
    if frames.is_empty() {
        return Err("No frames to encode.".to_string());
    }
    let sequence = playback_sequence(frames.len(), playback);
    let mut session = GifEncodeSession::new(
        frames,
        width,
        height,
        fps,
        colors,
        dither,
        optimize,
        loop_forever,
    )?;
    for idx in sequence {
        session.push_rgba_frame(&frames[idx])?;
    }
    session.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_test_frames(width: usize, height: usize, count: usize) -> Vec<Vec<u8>> {
        (0..count)
            .map(|f| {
                let mut rgba = vec![0u8; width * height * 4];
                for y in 0..height {
                    for x in 0..width {
                        let i = (y * width + x) * 4;
                        rgba[i] = ((x * 4 + f * 30) % 256) as u8;
                        rgba[i + 1] = ((y * 4) % 256) as u8;
                        rgba[i + 2] = 128;
                        rgba[i + 3] = 255;
                    }
                }
                rgba
            })
            .collect()
    }

    #[test]
    fn encodes_and_decodes_boomerang_gif_roundtrip() {
        let frames = make_test_frames(64, 48, 4);
        let gif_bytes = encode_gif_bytes(
            &frames,
            64,
            48,
            12,
            64,
            DitherMode::Sierra,
            true,
            true,
            PlaybackMode::Boomerang,
        )
        .expect("encode boomerang gif");

        assert!(gif_bytes.starts_with(b"GIF89a"));
        assert!(gif_bytes.len() > 200);

        let decoded = decode_gif_bytes(&gif_bytes).expect("decode gif");
        assert_eq!(decoded.width, 64);
        assert_eq!(decoded.height, 48);
        assert_eq!(decoded.frames.len(), 8); // 4 forward + 4 reverse
    }

    #[test]
    fn supports_bayer_and_none_dithering() {
        let frames = make_test_frames(48, 32, 3);
        for dither in [DitherMode::Sierra, DitherMode::Bayer, DitherMode::None] {
            let bytes = encode_gif_bytes(
                &frames,
                48,
                32,
                10,
                32,
                dither,
                false,
                false,
                PlaybackMode::Reverse,
            )
            .expect("encode gif");
            let decoded = decode_gif_bytes(&bytes).expect("decode gif");
            assert_eq!(decoded.frames.len(), 3);
        }
    }

    #[test]
    fn frame_diff_reduces_static_frames() {
        let mut frame = vec![0u8; 64 * 64 * 4];
        for px in frame.chunks_exact_mut(4) {
            px.copy_from_slice(&[200, 100, 50, 255]);
        }
        let frames = vec![frame.clone(), frame.clone(), frame.clone()];
        let optimized = encode_gif_bytes(
            &frames,
            64,
            64,
            15,
            32,
            DitherMode::None,
            true,
            true,
            PlaybackMode::Forward,
        )
        .expect("optimized");
        let unoptimized = encode_gif_bytes(
            &frames,
            64,
            64,
            15,
            32,
            DitherMode::None,
            false,
            true,
            PlaybackMode::Forward,
        )
        .expect("unoptimized");
        assert!(optimized.len() <= unoptimized.len());
    }

    /// The parallel pipeline (quantize each source frame once, encode frames independently,
    /// assemble in order) must be byte-identical to the sequential session.
    #[test]
    fn parallel_pipeline_matches_sequential_session() {
        let frames = make_test_frames(40, 30, 5);
        for dither in [DitherMode::Sierra, DitherMode::Bayer, DitherMode::None] {
            for optimize in [true, false] {
                let sequential = encode_gif_bytes(
                    &frames, 40, 30, 12, 64, dither, optimize, true, PlaybackMode::Boomerang,
                )
                .unwrap();

                let lut = PaletteLut::build(&frames, 64, optimize);
                // Round-trip the LUT the way workers receive it.
                let worker_lut =
                    PaletteLut::from_parts(lut.palette.clone(), lut.color_count, lut.lut_bytes().to_vec())
                        .unwrap();
                let indices: Vec<Vec<u8>> = frames
                    .iter()
                    .map(|f| quantize_frame(f, 40, 30, &worker_lut, dither))
                    .collect();
                let seq = playback_sequence(frames.len(), PlaybackMode::Boomerang);
                let transparent = if optimize { lut.transparent_index } else { None };
                let mut asm = GifAssembler::new(40, 30, &lut.palette, 12, true).unwrap();
                for (k, &i) in seq.iter().enumerate() {
                    let prev = (k > 0).then(|| indices[seq[k - 1]].as_slice());
                    let enc = encode_indexed_frame(&indices[i], prev, 40, 30, transparent);
                    let wire = EncodedFrame::from_bytes(&enc.to_bytes()).unwrap();
                    assert_eq!(wire, enc);
                    asm.push(&wire).unwrap();
                }
                assert_eq!(asm.finish().unwrap(), sequential, "{dither:?} optimize={optimize}");
            }
        }
    }

    #[test]
    fn demo_clip_generates_valid_frames() {
        let demo = generate_demo_clip();
        assert_eq!(demo.width, 480);
        assert_eq!(demo.height, 270);
        assert_eq!(demo.frames.len(), 45);
        assert!(demo.duration > 2.5);
    }
}
