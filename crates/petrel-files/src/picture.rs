// SPDX-License-Identifier: GPL-3.0-or-later
//! PNG pictures: read for the screen, and drawn from the lines of a drawing.

use std::io::{Cursor, Read};

use petrel_shell::{Drawing, Photo};
use png::{BitDepth, ColorType, Compression, Decoder, Encoder, Limits, Transformations};

pub const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1A\n";

/// The largest file, and the most pixels. A picture takes four bytes for each of them while it is
/// read.
const MOST_BYTES: u64 = 128 << 20;
const MOST_PIXELS: u64 = 64_000_000;

/// How many pixels a drawing gets for each point.
const FINE: f32 = 3.0;

type Result<T> = std::result::Result<T, String>;

/// Reads a picture that begins with `start`, small enough for the screen. Also returns its real size.
pub fn read(mut start: Vec<u8>, rest: impl Read, size: u64) -> Result<(Photo, (u32, u32))> {
    if size > MOST_BYTES {
        return Err("the picture is too large to show".to_owned());
    }
    let broken = |error: png::DecodingError| match error {
        png::DecodingError::LimitsExceeded => "the picture is too large to show".to_owned(),
        _ => "the picture is damaged".to_owned(),
    };
    let more = size.saturating_sub(start.len() as u64);
    rest.take(more)
        .read_to_end(&mut start)
        .map_err(|error| error.to_string())?;
    let limits = Limits {
        bytes: MOST_PIXELS as usize * 4,
    };
    let mut decoder = Decoder::new_with_limits(Cursor::new(start), limits);
    // Words in the file are not shown, and may be long.
    decoder.set_ignore_text_chunk(true);
    decoder.set_transformations(Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(broken)?;
    let (width, height) = reader.info().size();
    if u64::from(width) * u64::from(height) > MOST_PIXELS {
        return Err("the picture is too large to show".to_owned());
    }
    let room = reader.output_buffer_size();
    let mut pixels = vec![0; room.ok_or("the picture is too large to show")?];
    let info = reader.next_frame(&mut pixels).map_err(broken)?;
    let channels = info.color_type.samples();
    let row = info.line_size;
    let at = |x: usize, y: usize| {
        let p = &pixels[y * row + x * channels..][..channels];
        let (color, alpha) = match info.color_type {
            ColorType::Grayscale => ([p[0]; 3], 255),
            ColorType::GrayscaleAlpha => ([p[0]; 3], p[1]),
            ColorType::Rgba => ([p[0], p[1], p[2]], p[3]),
            _ => ([p[0], p[1], p[2]], 255),
        };
        // What can be seen through lies on white paper.
        let alpha = u32::from(alpha);
        color.map(|c| (u32::from(c) * alpha + 255 * (255 - alpha)) / 255)
    };
    let (small, photo) = shrink((width, height), at);
    let photo = Photo::new(small, photo).ok_or("the picture has no pixels")?;
    Ok((photo, (width, height)))
}

/// Makes a picture small enough for the renderer. Each new pixel is the average of those it covers.
fn shrink(
    (width, height): (u32, u32),
    at: impl Fn(usize, usize) -> [u32; 3],
) -> ((u32, u32), Vec<u8>) {
    let most = Photo::MOST;
    let long = width.max(height).max(1);
    let small = |side: u32| {
        if long <= most {
            side
        } else {
            let side = u64::from(side) * u64::from(most) / u64::from(long);
            (side as u32).max(1)
        }
    };
    let (w, h) = (small(width), small(height));
    let span = |i: u32, new: u32, old: u32| {
        let edge = |i: u32| (u64::from(i) * u64::from(old) / u64::from(new)) as usize;
        edge(i)..edge(i + 1).max(edge(i) + 1)
    };
    let mut out = Vec::with_capacity(w as usize * h as usize * 4);
    for y in 0..h {
        let rows = span(y, h, height);
        for x in 0..w {
            let columns = span(x, w, width);
            let mut sum = [0_u32; 3];
            for y in rows.clone() {
                for x in columns.clone() {
                    let color = at(x, y);
                    for (sum, color) in sum.iter_mut().zip(color) {
                        *sum += color;
                    }
                }
            }
            let count = (rows.len() * columns.len()) as u32;
            out.extend(sum.map(|sum| ((sum + count / 2) / count) as u8));
            out.push(255);
        }
    }
    ((w, h), out)
}

/// Draws lines as the shell does, and packs them as PNG.
pub fn draw(drawing: &Drawing) -> Result<Vec<u8>> {
    let side = |points: f32| (points * FINE).round().clamp(1.0, 8192.0) as usize;
    let (width, height) = (side(drawing.width), side(drawing.height));
    let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
    let paper = [0, 1, 2].map(|i| byte(drawing.paper[i]));
    let mut pixels = paper.repeat(width * height);
    for line in &drawing.lines {
        let half = (line.width * FINE / 2.0).max(0.4);
        let (ax, ay) = (line.from.0 * FINE, line.from.1 * FINE);
        let (bx, by) = (line.to.0 * FINE, line.to.1 * FINE);
        if ![half, ax, ay, bx, by].iter().all(|v| v.is_finite()) {
            continue;
        }
        let span = |a: f32, b: f32, most: usize| {
            let low = (a.min(b) - half - 1.0).floor().clamp(0.0, most as f32);
            let high = (a.max(b) + half + 1.0).ceil().clamp(0.0, most as f32);
            low as usize..high as usize
        };
        let (dx, dy) = (bx - ax, by - ay);
        let long = (dx * dx + dy * dy).max(1e-4);
        for y in span(ay, by, height) {
            for x in span(ax, bx, width) {
                let (px, py) = (x as f32 + 0.5 - ax, y as f32 + 0.5 - ay);
                let t = ((px * dx + py * dy) / long).clamp(0.0, 1.0);
                let away = (px - dx * t).hypot(py - dy * t);
                let cover = (0.5 + half - away).clamp(0.0, 1.0) * line.color[3];
                if cover > 0.0 {
                    let at = (y * width + x) * 3;
                    for (c, pixel) in pixels[at..at + 3].iter_mut().enumerate() {
                        let old = f32::from(*pixel) / 255.0;
                        *pixel = byte(old + (line.color[c] - old) * cover);
                    }
                }
            }
        }
    }
    pack((width as u32, height as u32), &pixels)
}

/// A PNG file of pixels in red, green and blue.
pub fn pack((width, height): (u32, u32), pixels: &[u8]) -> Result<Vec<u8>> {
    let mut file = Vec::new();
    let mut encoder = Encoder::new(&mut file, width, height);
    encoder.set_color(ColorType::Rgb);
    encoder.set_depth(BitDepth::Eight);
    encoder.set_compression(Compression::Fast);
    let mut writer = encoder.write_header().map_err(|error| error.to_string())?;
    writer
        .write_image_data(pixels)
        .and_then(|()| writer.finish())
        .map_err(|error| error.to_string())?;
    Ok(file)
}
