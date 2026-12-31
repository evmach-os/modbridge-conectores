//! Textura de cor: abre o PNG, reduz e comprime em BC3, o formato que o jogo usa para cor com transparência.

use anyhow::{Result, ensure};

/// Lado máximo.
const LIMIT: usize = 1024;

pub struct Image {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[u8; 4]>,
}

pub fn open(png: &[u8]) -> Result<Image> {
    let mut d = png::Decoder::new(std::io::Cursor::new(png));
    d.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut r = d.read_info()?;
    let mut out = vec![0; r.output_buffer_size().unwrap_or(0)];
    let info = r.next_frame(&mut out)?;
    out.truncate(info.buffer_size());
    let pixels = match info.color_type.samples() {
        4 => out
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| [p[0], p[1], p[2], p[3]])
            .collect(),
        _ => out
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
    };
    let mut image = Image {
        width: info.width as usize,
        height: info.height as usize,
        pixels,
    };
    while image.width.max(image.height) > LIMIT && image.width.min(image.height) >= 8 {
        image = half(&image);
    }
    ensure!(
        image.width.is_multiple_of(4) && image.height.is_multiple_of(4),
        "o lado da textura não é múltiplo de 4"
    );
    Ok(image)
}

/// Os níveis para ver de longe, do maior ao menor lado de 4 pontos.
pub fn levels(first: Image) -> Vec<Image> {
    let mut all = vec![first];
    while let Some(small) = all
        .last()
        .filter(|i| i.width >= 8 && i.height >= 8)
        .map(half)
    {
        all.push(small);
    }
    all
}

fn half(i: &Image) -> Image {
    let (width, height) = (i.width / 2, i.height / 2);
    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let four = [(0, 0), (1, 0), (0, 1), (1, 1)]
                .map(|(a, b)| i.pixels[(y * 2 + b) * i.width + x * 2 + a]);
            pixels.push(std::array::from_fn(|c| {
                (four.iter().map(|p| u32::from(p[c])).sum::<u32>() / 4) as u8
            }));
        }
    }
    Image {
        width,
        height,
        pixels,
    }
}

fn pack565(c: [u8; 4]) -> u16 {
    let part = |v: u8, max: u32| ((u32::from(v) * max + 127) / 255) as u16;
    part(c[0], 31) << 11 | part(c[1], 63) << 5 | part(c[2], 31)
}

fn unpack565(v: u16) -> [i32; 3] {
    let part = |v: u16, max: i32| i32::from(v) * 255 / max;
    [part(v >> 11, 31), part(v >> 5 & 63, 63), part(v & 31, 31)]
}

/// Um quadro de 4×4: transparência (8 bytes) e cor (8 bytes), cada ponto na cor mais próxima da reta entre os extremos.
fn block(p: &[[u8; 4]; 16]) -> [u8; 16] {
    let mut out = [0; 16];
    let (high, low) = p
        .iter()
        .fold((0, 255), |(h, l), p| (p[3].max(h), p[3].min(l)));
    (out[0], out[1]) = (high, low);
    if high > low {
        let (h, l) = (u32::from(high), u32::from(low));
        let mut bits = 0u64;
        for (i, p) in p.iter().enumerate() {
            let step = ((h - u32::from(p[3])) * 7 + (h - l) / 2) / (h - l);
            let code = match step {
                0 => 0,
                7 => 1,
                n => u64::from(n) + 1,
            };
            bits |= code << (i * 3);
        }
        out[2..8].copy_from_slice(&bits.to_le_bytes()[..6]);
    }
    let light = |p: &[u8; 4]| u32::from(p[0]) * 2 + u32::from(p[1]) * 5 + u32::from(p[2]);
    let ends = p.iter().fold((p[0], p[0]), |(a, b), p| {
        (
            if light(p) > light(&a) { *p } else { a },
            if light(p) < light(&b) { *p } else { b },
        )
    });
    let (a, b) = (pack565(ends.0), pack565(ends.1));
    let (a, b) = (a.max(b), a.min(b));
    out[8..10].copy_from_slice(&a.to_le_bytes());
    out[10..12].copy_from_slice(&b.to_le_bytes());
    let (x, y) = (unpack565(a), unpack565(b));
    let mix = |k: i32| -> [i32; 3] { std::array::from_fn(|c| (x[c] * (3 - k) + y[c] * k) / 3) };
    let colors = [x, y, mix(1), mix(2)];
    let mut bits = 0u32;
    for (i, p) in p.iter().enumerate() {
        let far = |c: &[i32; 3]| (0..3).map(|k| (c[k] - i32::from(p[k])).pow(2)).sum::<i32>();
        let best = (0..4).min_by_key(|k| far(&colors[*k])).unwrap_or(0);
        bits |= (best as u32) << (i * 2);
    }
    out[12..].copy_from_slice(&bits.to_le_bytes());
    out
}

pub fn bc3(i: &Image) -> Vec<u8> {
    let mut out = Vec::with_capacity(i.width * i.height);
    for y in (0..i.height).step_by(4) {
        for x in (0..i.width).step_by(4) {
            out.extend(block(&std::array::from_fn(|k| {
                i.pixels[(y + k / 4) * i.width + x + k % 4]
            })));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quadro_liso_e_quadro_com_dois_tons() {
        let red = block(&[[255, 0, 0, 255]; 16]);
        assert_eq!(
            red,
            [255, 255, 0, 0, 0, 0, 0, 0, 0, 0xF8, 0, 0xF8, 0, 0, 0, 0]
        );
        let mut p = [[255; 4]; 16];
        p[1] = [0; 4];
        let two = block(&p);
        assert_eq!((two[0], two[1], two[2]), (255, 0, 1 << 3));
        assert_eq!(two[8..], [255, 255, 0, 0, 1 << 2, 0, 0, 0]);
        let i = Image {
            width: 8,
            height: 4,
            pixels: vec![[9; 4]; 32],
        };
        assert_eq!((bc3(&i).len(), half(&i).pixels.len()), (32, 8));
        let i = Image {
            width: 32,
            height: 16,
            pixels: vec![[9; 4]; 512],
        };
        let sides: Vec<_> = levels(i).iter().map(|i| (i.width, i.height)).collect();
        assert_eq!(sides, [(32, 16), (16, 8), (8, 4)]);
    }
}
