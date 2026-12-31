//! Reading PNG and JPEG pictures, for the wallpaper. The window manager gets plain pixels, so that it
//! needs no picture code of its own.

/// Rows of red, green, blue
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<u8>,
}

/// More than any screen needs, and small enough not to fill the memory (150 MB)
const MOST_PIXELS: usize = 50_000_000;

pub fn read(data: &[u8]) -> Result<Picture, String> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        png(data).ok_or_else(|| "this PNG is damaged".into())
    } else if data.starts_with(&[0xff, 0xd8]) {
        jpeg::read(data)
    } else {
        Err("this is not a PNG or JPEG picture".into())
    }
}

fn be32(b: &[u8]) -> usize {
    b.iter().take(4).fold(0, |v, x| v << 8 | *x as usize)
}

fn png(data: &[u8]) -> Option<Picture> {
    let (mut width, mut height, mut depth, mut kind, mut interlaced) = (0, 0, 0usize, 0u8, false);
    let (mut packed, mut palette, mut clear) = (Vec::new(), Vec::new(), Vec::new());
    let mut at = 8;
    while at + 12 <= data.len() {
        let len = be32(&data[at..]);
        let body = data.get(at + 8..at.checked_add(8)?.checked_add(len)?)?;
        match &data[at + 4..at + 8] {
            b"IHDR" => {
                let h = body.get(..13)?;
                (width, height, depth, kind, interlaced) = (be32(h), be32(&h[4..]), h[8] as usize, h[9], h[12] == 1);
            }
            b"PLTE" => palette = body.to_vec(),
            b"tRNS" => clear = body.to_vec(),
            b"IDAT" => packed.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        at += 12 + len;
    }
    let channels = match kind {
        0 | 3 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        _ => return None,
    };
    if width == 0 || height == 0 || width.checked_mul(height)? > MOST_PIXELS || !matches!(depth, 1 | 2 | 4 | 8 | 16) {
        return None;
    }
    let bits = channels * depth;
    // Interlaced pictures are seven small ones: first column and row, and the steps between.
    let passes: &[(usize, usize, usize, usize)] = if interlaced { &[(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)] } else { &[(0, 0, 1, 1)] };
    let size = |p: &(usize, usize, usize, usize)| (width.saturating_sub(p.0).div_ceil(p.2), height.saturating_sub(p.1).div_ceil(p.3));
    let total: usize = passes.iter().map(|p| size(p)).map(|(w, h)| if w == 0 { 0 } else { h * (1 + (w * bits).div_ceil(8)) }).sum();
    // zlib: two bytes in front, a checksum behind
    let mut raw = Vec::new();
    flint_gzip::inflate_into(packed.get(2..)?, &mut raw, total).ok()?;
    if raw.len() < total {
        return None;
    }
    let mut rgb = vec![0u8; width * height * 3];
    let mut from = 0;
    let step = bits.div_ceil(8);
    for p in passes {
        let (w, h) = size(p);
        if w == 0 {
            continue;
        }
        let line = (w * bits).div_ceil(8);
        let mut above = vec![0u8; line];
        for y in 0..h {
            let filter = raw[from];
            let row = &mut raw[from + 1..from + 1 + line];
            for i in 0..line {
                let a = if i >= step { row[i - step] } else { 0 };
                let b = above[i];
                let c = if i >= step { above[i - step] } else { 0 };
                let add = match filter {
                    0 => 0,
                    1 => a,
                    2 => b,
                    3 => ((a as u16 + b as u16) / 2) as u8,
                    4 => {
                        let (a, b, c) = (a as i32, b as i32, c as i32);
                        let (pa, pb, pc) = ((b - c).abs(), (a - c).abs(), (a + b - 2 * c).abs());
                        (if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c }) as u8
                    }
                    _ => return None,
                };
                row[i] = row[i].wrapping_add(add);
            }
            for x in 0..w {
                // A channel as 8 bits (a palette's number stays what it is)
                let get = |n: usize| -> u8 {
                    let bit = (x * channels + n) * depth;
                    match depth {
                        8 => row[bit / 8],
                        16 => row[bit / 8],
                        _ => {
                            let v = row[bit / 8] >> (8 - depth - bit % 8) & ((1 << depth) - 1) as u8;
                            if kind == 3 { v } else { (v as usize * 255 / ((1 << depth) - 1)) as u8 }
                        }
                    }
                };
                let (color, alpha) = match kind {
                    0 => ([get(0); 3], 255),
                    2 => ([get(0), get(1), get(2)], 255),
                    3 => {
                        let i = get(0) as usize;
                        let c = palette.get(i * 3..i * 3 + 3).unwrap_or(&[0, 0, 0]);
                        ([c[0], c[1], c[2]], clear.get(i).copied().unwrap_or(255))
                    }
                    4 => ([get(0); 3], get(1)),
                    _ => ([get(0), get(1), get(2)], get(3)),
                };
                let to = ((p.1 + y * p.3) * width + p.0 + x * p.2) * 3;
                for k in 0..3 {
                    // What is transparent shows black.
                    rgb[to + k] = (color[k] as u16 * alpha as u16 / 255) as u8;
                }
            }
            above.copy_from_slice(row);
            from += 1 + line;
        }
    }
    Some(Picture { width, height, rgb })
}

mod jpeg {
    use super::{Picture, MOST_PIXELS};

    const ZIGZAG: [usize; 64] = [
        0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36,
        29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
    ];

    #[derive(Clone, Default)]
    struct Codes {
        /// For each length: the first code after it, and where its symbols start
        most: [i32; 17],
        delta: [i32; 17],
        symbols: Vec<u8>,
    }

    #[derive(Default)]
    struct Part {
        id: u8,
        h: usize,
        v: usize,
        table: usize,
        /// Blocks in a row and in a column, whole MCUs
        across: usize,
        down: usize,
        blocks: Vec<[i16; 64]>,
        dc: usize,
        ac: usize,
        before: i32,
    }

    struct Bits<'a> {
        data: &'a [u8],
        at: usize,
        hold: u32,
        n: u32,
    }
    impl Bits<'_> {
        fn bit(&mut self) -> i32 {
            if self.n == 0 {
                // Behind the end, and in front of a marker, there are zeros.
                let mut v = 0;
                if let Some(&b) = self.data.get(self.at) {
                    if b != 0xff {
                        v = b;
                        self.at += 1;
                    } else if self.data.get(self.at + 1) == Some(&0) {
                        v = 0xff;
                        self.at += 2;
                    }
                }
                self.hold = v as u32;
                self.n = 8;
            }
            self.n -= 1;
            (self.hold >> self.n & 1) as i32
        }
        fn bits(&mut self, n: u32) -> i32 {
            (0..n).fold(0, |v, _| v << 1 | self.bit())
        }
        /// A number of n bits, where the lower half stands for the negative ones
        fn signed(&mut self, n: u32) -> i32 {
            let v = self.bits(n);
            if n > 0 && v < 1 << (n - 1) { v - (1 << n) + 1 } else { v }
        }
        fn symbol(&mut self, h: &Codes) -> u8 {
            let mut code = 0;
            for l in 1..17 {
                code = code << 1 | self.bit();
                if code < h.most[l] {
                    return h.symbols.get((code + h.delta[l]) as usize).copied().unwrap_or(0);
                }
            }
            0
        }
    }

    pub fn read(data: &[u8]) -> Result<Picture, String> {
        decode(data).map_err(|e| format!("cannot read this JPEG: {e}"))
    }

    fn decode(data: &[u8]) -> Result<Picture, &'static str> {
        let mut quant = [[1i32; 64]; 4];
        let (mut dc, mut ac) = (vec![Codes::default(); 4], vec![Codes::default(); 4]);
        let mut parts: Vec<Part> = Vec::new();
        let (mut width, mut height, mut restart, mut progressive) = (0usize, 0usize, 0usize, false);
        let mut adobe = None;
        let mut at = 2;
        let two = |i: usize| -> Option<usize> { Some((*data.get(i)? as usize) << 8 | *data.get(i + 1)? as usize) };
        while at + 4 <= data.len() {
            if data[at] != 0xff {
                at += 1;
                continue;
            }
            let mark = data[at + 1];
            if matches!(mark, 0 | 1 | 0xff | 0xd0..=0xd8) {
                at += if mark == 0xff { 1 } else { 2 };
                continue;
            }
            if mark == 0xd9 {
                break;
            }
            let len = two(at + 2).ok_or("it ends too early")?;
            let Some(b) = data.get(at + 4..at + 2 + len.max(2)) else { break };
            at += 2 + len;
            match mark {
                0xdb => {
                    let mut i = 0;
                    while i < b.len() {
                        let (wide, t) = (b[i] >> 4 != 0, (b[i] & 3) as usize);
                        i += 1;
                        for z in ZIGZAG {
                            quant[t][z] = if wide { (*b.get(i).ok_or("bad table")? as i32) << 8 | *b.get(i + 1).ok_or("bad table")? as i32 } else { *b.get(i).ok_or("bad table")? as i32 };
                            i += 1 + usize::from(wide);
                        }
                    }
                }
                0xc4 => {
                    let mut i = 0;
                    while i + 17 <= b.len() {
                        let counts = &b[i + 1..i + 17];
                        let n: usize = counts.iter().map(|c| *c as usize).sum();
                        let mut h = Codes { symbols: b.get(i + 17..i + 17 + n).ok_or("bad table")?.to_vec(), ..Codes::default() };
                        let (mut code, mut k) = (0i32, 0i32);
                        for l in 1..17 {
                            h.delta[l] = k - code;
                            code += counts[l - 1] as i32;
                            k += counts[l - 1] as i32;
                            h.most[l] = code;
                            code <<= 1;
                        }
                        (if b[i] >> 4 == 0 { &mut dc } else { &mut ac })[(b[i] & 3) as usize] = h;
                        i += 17 + n;
                    }
                }
                0xc0..=0xc2 => {
                    if b.len() < 6 || b[0] != 8 || !parts.is_empty() {
                        return Err("it has an unusual format");
                    }
                    progressive = mark == 0xc2;
                    (height, width) = ((b[1] as usize) << 8 | b[2] as usize, (b[3] as usize) << 8 | b[4] as usize);
                    if width == 0 || height == 0 || width * height > MOST_PIXELS {
                        return Err("it is too big");
                    }
                    for c in b[6..].chunks_exact(3).take(b[5] as usize) {
                        parts.push(Part { id: c[0], h: (c[1] >> 4) as usize, v: (c[1] & 15) as usize, table: (c[2] & 3) as usize, ..Part::default() });
                    }
                    if !matches!(parts.len(), 1 | 3 | 4) || parts.iter().any(|p| !(1..=4).contains(&p.h) || !(1..=4).contains(&p.v)) {
                        return Err("it has an unusual format");
                    }
                    let (hm, vm) = most(&parts);
                    for p in &mut parts {
                        p.across = width.div_ceil(8 * hm) * p.h;
                        p.down = height.div_ceil(8 * vm) * p.v;
                        p.blocks = vec![[0; 64]; p.across * p.down];
                    }
                }
                0xc3 | 0xc5..=0xc7 | 0xc9..=0xcf => return Err("it has an unusual format"),
                0xdd => restart = (*b.first().unwrap_or(&0) as usize) << 8 | *b.get(1).unwrap_or(&0) as usize,
                0xee if b.starts_with(b"Adobe") => adobe = b.get(11).copied(),
                0xda => {
                    let n = *b.first().ok_or("bad scan")? as usize;
                    let spec = b.get(1..1 + 2 * n + 3).ok_or("bad scan")?;
                    let mut which = Vec::new();
                    for c in spec[..2 * n].chunks_exact(2) {
                        let i = parts.iter().position(|p| p.id == c[0]).ok_or("bad scan")?;
                        (parts[i].dc, parts[i].ac) = ((c[1] >> 4 & 3) as usize, (c[1] & 3) as usize);
                        which.push(i);
                    }
                    let (from, to, approx) = (spec[2 * n] as usize, (spec[2 * n + 1] as usize).min(63), spec[2 * n + 2]);
                    let scan = if progressive { (from, to, (approx >> 4) as u32, (approx & 15) as u32) } else { (0, 63, 0, 0) };
                    if which.is_empty() || scan.0 > scan.1 || scan.3 > 13 {
                        return Err("bad scan");
                    }
                    let mut bits = Bits { data, at, hold: 0, n: 0 };
                    let dims = (width, height);
                    run_scan(&mut parts, &which, &mut bits, &dc, &ac, scan, progressive, restart, dims);
                    at = bits.at;
                }
                _ => {}
            }
        }
        if parts.is_empty() {
            return Err("there is no picture in it");
        }
        Ok(paint(parts, &quant, width, height, adobe))
    }

    fn most(parts: &[Part]) -> (usize, usize) {
        (parts.iter().map(|p| p.h).max().unwrap_or(1), parts.iter().map(|p| p.v).max().unwrap_or(1))
    }

    #[allow(clippy::too_many_arguments)]
    fn run_scan(parts: &mut [Part], which: &[usize], bits: &mut Bits, dc: &[Codes], ac: &[Codes], scan: (usize, usize, u32, u32), progressive: bool, restart: usize, dims: (usize, usize)) {
        let (hm, vm) = most(parts);
        let single = which.len() == 1;
        let (across, down) = if single {
            // A part on its own comes without the blocks that only fill up whole MCUs.
            let p = &parts[which[0]];
            ((dims.0 * p.h).div_ceil(8 * hm), (dims.1 * p.v).div_ceil(8 * vm))
        } else {
            (dims.0.div_ceil(8 * hm), dims.1.div_ceil(8 * vm))
        };
        let mut skip = 0i32;
        for p in parts.iter_mut() {
            p.before = 0;
        }
        for n in 0..across * down {
            if restart > 0 && n > 0 && n % restart == 0 {
                bits.n = 0;
                // To the restart marker, if it is there
                let ahead = bits.data[bits.at.min(bits.data.len())..].windows(2).position(|w| w[0] == 0xff && w[1] != 0 && w[1] != 0xff);
                if let Some(i) = ahead {
                    if (0xd0..=0xd7).contains(&bits.data[bits.at + i + 1]) {
                        bits.at += i + 2;
                    }
                }
                skip = 0;
                for p in parts.iter_mut() {
                    p.before = 0;
                }
            }
            for &i in which {
                let p = &mut parts[i];
                let (h, v) = if single { (1, 1) } else { (p.h, p.v) };
                for y in 0..v {
                    for x in 0..h {
                        let at = (n / across * v + y) * p.across + n % across * h + x;
                        let (dcs, acs) = (&dc[p.dc], &ac[p.ac]);
                        let Some(block) = p.blocks.get_mut(at) else { continue };
                        if progressive {
                            refine(block, bits, dcs, acs, scan, &mut p.before, &mut skip);
                        } else {
                            let size = bits.symbol(dcs) as u32 & 15;
                            p.before += bits.signed(size);
                            block[0] = p.before as i16;
                            let mut k = 1;
                            while k < 64 {
                                let s = bits.symbol(acs);
                                let (zeros, size) = ((s >> 4) as usize, s as u32 & 15);
                                if size == 0 {
                                    if zeros < 15 {
                                        break;
                                    }
                                    k += 16;
                                    continue;
                                }
                                k += zeros;
                                if k > 63 {
                                    break;
                                }
                                block[ZIGZAG[k]] = bits.signed(size) as i16;
                                k += 1;
                            }
                        }
                    }
                }
            }
        }
    }

    /// One block's share of a progressive scan
    fn refine(block: &mut [i16; 64], bits: &mut Bits, dc: &Codes, ac: &Codes, (from, to, high, low): (usize, usize, u32, u32), before: &mut i32, skip: &mut i32) {
        if from == 0 {
            if high == 0 {
                let size = bits.symbol(dc) as u32 & 15;
                *before += bits.signed(size);
                block[0] = (*before << low) as i16;
            } else if bits.bit() == 1 {
                block[0] |= 1 << low;
            }
            return;
        }
        if high == 0 {
            if *skip > 0 {
                *skip -= 1;
                return;
            }
            let mut k = from;
            while k <= to {
                let s = bits.symbol(ac);
                let (zeros, size) = ((s >> 4) as usize, s as u32 & 15);
                if size == 0 {
                    if zeros < 15 {
                        *skip = (1 << zeros) - 1 + bits.bits(zeros as u32);
                        return;
                    }
                    k += 16;
                    continue;
                }
                k += zeros;
                if k > 63 {
                    return;
                }
                block[ZIGZAG[k]] = (bits.signed(size) << low) as i16;
                k += 1;
            }
            return;
        }
        // One more bit for numbers that are there already, and new ones in between
        let one = 1i16 << low;
        let more = |v: &mut i16, bits: &mut Bits| {
            if bits.bit() == 1 && *v & one == 0 {
                *v += if *v > 0 { one } else { -one };
            }
        };
        let mut k = from;
        if *skip == 0 {
            while k <= to {
                let s = bits.symbol(ac);
                let (mut zeros, size) = ((s >> 4) as i32, s & 15);
                let mut new = 0;
                if size == 0 {
                    if zeros < 15 {
                        *skip = (1 << zeros) + bits.bits(zeros as u32);
                        break;
                    }
                } else {
                    new = if bits.bit() == 1 { one } else { -one };
                }
                while k <= to {
                    let v = &mut block[ZIGZAG[k]];
                    k += 1;
                    if *v != 0 {
                        more(v, bits);
                    } else {
                        if zeros == 0 {
                            *v = new;
                            break;
                        }
                        zeros -= 1;
                    }
                }
            }
        }
        if *skip > 0 {
            while k <= to {
                let v = &mut block[ZIGZAG[k]];
                if *v != 0 {
                    more(v, bits);
                }
                k += 1;
            }
            *skip -= 1;
        }
    }

    /// From frequencies to an 8 by 8 block of brightness
    fn transform(block: &[i16; 64], quant: &[i32; 64], cosines: &[[f32; 8]; 8]) -> [u8; 64] {
        let mut half = [0f32; 64];
        for y in 0..8 {
            let row: [f32; 8] = std::array::from_fn(|u| (block[y * 8 + u] as i32 * quant[y * 8 + u]) as f32);
            if row.iter().all(|v| *v == 0.0) {
                continue;
            }
            for x in 0..8 {
                half[y * 8 + x] = (0..8).map(|u| row[u] * cosines[x][u]).sum();
            }
        }
        std::array::from_fn(|i| ((0..8).map(|v| half[v * 8 + i % 8] * cosines[i / 8][v]).sum::<f32>() + 128.5).clamp(0.0, 255.0) as u8)
    }

    fn paint(parts: Vec<Part>, quant: &[[i32; 64]; 4], width: usize, height: usize, adobe: Option<u8>) -> Picture {
        let cosines: [[f32; 8]; 8] = std::array::from_fn(|x| {
            std::array::from_fn(|u| ((2 * x + 1) as f64 * u as f64 * std::f64::consts::PI / 16.0).cos() as f32 * if u == 0 { 0.5f32.sqrt() / 2.0 } else { 0.5 })
        });
        let (hm, vm) = most(&parts);
        let planes: Vec<(Vec<u8>, usize, usize, f32, f32)> = parts
            .iter()
            .map(|p| {
                let line = p.across * 8;
                let mut plane = vec![0u8; line * p.down * 8];
                for (n, b) in p.blocks.iter().enumerate() {
                    let (x, y) = (n % p.across * 8, n / p.across * 8);
                    for (r, row) in transform(b, &quant[p.table], &cosines).chunks_exact(8).enumerate() {
                        plane[(y + r) * line + x..][..8].copy_from_slice(row);
                    }
                }
                (plane, line, p.down * 8, p.h as f32 / hm as f32, p.v as f32 / vm as f32)
            })
            .collect();
        // The color parts are often smaller than the picture: blend between their points.
        let get = |(plane, line, rows, sx, sy): &(Vec<u8>, usize, usize, f32, f32), x: usize, y: usize| -> f32 {
            if *sx == 1.0 && *sy == 1.0 {
                return plane[y * line + x] as f32;
            }
            let fx = ((x as f32 + 0.5) * sx - 0.5).max(0.0);
            let fy = ((y as f32 + 0.5) * sy - 0.5).max(0.0);
            let (x0, y0) = (fx as usize, fy as usize);
            let (x1, y1) = ((x0 + 1).min(line - 1), (y0 + 1).min(rows - 1));
            let (kx, ky) = (fx.fract(), fy.fract());
            let at = |x: usize, y: usize| plane[y * line + x] as f32;
            (at(x0, y0) * (1.0 - kx) + at(x1, y0) * kx) * (1.0 - ky) + (at(x0, y1) * (1.0 - kx) + at(x1, y1) * kx) * ky
        };
        let mut rgb = Vec::with_capacity(width * height * 3);
        for y in 0..height {
            for x in 0..width {
                let v: Vec<f32> = planes.iter().map(|p| get(p, x, y)).collect();
                let mut c = if v.len() == 1 {
                    [v[0]; 3]
                } else if adobe == Some(0) {
                    [v[0], v[1], v[2]]
                } else {
                    let (l, b, r) = (v[0], v[1] - 128.0, v[2] - 128.0);
                    [l + 1.402 * r, l - 0.344_136 * b - 0.714_136 * r, l + 1.772 * b]
                };
                if v.len() == 4 {
                    // Inks (CMYK), stored the other way round
                    for k in &mut c {
                        *k = k.clamp(0.0, 255.0) * v[3] / 255.0;
                    }
                }
                rgb.extend(c.map(|k| (k + 0.5).clamp(0.0, 255.0) as u8));
            }
        }
        Picture { width, height, rgb }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damaged_pictures_are_refused() {
        assert!(read(b"GIF89a").is_err());
        assert!(read(b"\x89PNG\r\n\x1a\n").is_err());
        assert!(read(&[0xff, 0xd8, 0xff, 0xd9]).is_err());
        // width and height that would need all the memory
        let mut p = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        p.extend_from_slice(&[0x7f, 0xff, 0xff, 0xff, 0x7f, 0xff, 0xff, 0xff, 8, 2, 0, 0, 0, 0, 0, 0, 0]);
        assert!(read(&p).is_err());
    }

    #[test]
    fn a_small_png() {
        // 2 by 1, red and blue, stored without packing
        let mut p = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x02\0\0\0\x01\x08\x02\0\0\0\0\0\0\0".to_vec();
        p.extend_from_slice(b"\0\0\0\x12IDAT\x78\x01\x01\x07\0\xf8\xff\0\xff\0\0\0\0\xff\0\0\0\0\0\0\0\0");
        p.extend_from_slice(b"\0\0\0\0IEND\0\0\0\0");
        let r = read(&p).unwrap();
        assert_eq!((r.width, r.height, &r.rgb[..]), (2, 1, &[255, 0, 0, 0, 0, 255][..]));
    }
}
