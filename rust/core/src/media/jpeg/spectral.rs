// 无逐次逼近的渐进式 JPEG 可以同步推进各次扫描，只保留一行 MCU 的系数。
use super::Decoder;
use crate::media::{CORRUPT, Thumbnail, rows};
use entropy::{Band, Bits, Table};
use std::sync::Arc;
use zune_jpeg::zune_core::colorspace::ColorSpace;

mod entropy;
mod idct;
mod index;
pub(in crate::media) use index::ScanIndex;
mod planes;

#[derive(Clone)]
struct Scans<'a> {
    sequential: Option<[usize; 3]>,
    restarts: Arc<[usize]>,
    dc: Bits<'a>,
    selectors: [usize; 3],
    tables: Arc<[Option<Table>; 8]>,
    ac: [Vec<Band<'a>>; 3],
    sampling: usize,
}

impl<'a> Scans<'a> {
    fn parse(mut data: &'a [u8], dimensions: (usize, usize)) -> Option<Self> {
        data = data.strip_prefix(&[255, 216])?;
        let mut tables = [const { None }; 8];
        let mut ac = [const { Vec::new() }; 3];
        let mut next = [1; 3];
        let mut dc = None;
        let mut baseline = false;
        let mut sequential = None;
        let mut sampling = None;
        let mut restart_rows = 0;
        let mut selectors = [0; 3];
        while !data.starts_with(&[255, 217]) {
            let &[255, marker, hi, lo] = data.split_off(..4)?.as_array()? else {
                return None;
            };
            let mut payload =
                data.split_off(..usize::from(u16::from_be_bytes([hi, lo])).checked_sub(2)?)?;
            match marker {
                0xe0..=0xef | 0xfe | 0xdb if dc.is_none() => (),
                0xc0 | 0xc2 if sampling.is_none() && dc.is_none() => {
                    baseline = marker == 0xc0;
                    let &[8, h1, h2, w1, w2, 3, 1, y, _, 2, 0x11, _, 3, 0x11, _] = payload else {
                        return None;
                    };
                    let width = u16::from_be_bytes([w1, w2]);
                    let height = u16::from_be_bytes([h1, h2]);
                    if (usize::from(width), usize::from(height)) != dimensions {
                        return None;
                    }
                    sampling = Some(match y {
                        0x11 => 1,
                        0x22 => 2,
                        _ => return None,
                    });
                }
                0xdd if baseline && restart_rows == 0 && dc.is_none() => {
                    // 每行恰好一个重启间隔，其他间隔沿用普通解码器。
                    let interval = u16::from_be_bytes(payload.try_into().ok()?);
                    if usize::from(interval) != dimensions.0.div_ceil(8 * sampling?) {
                        return None;
                    }
                    restart_rows = dimensions.1.div_ceil(8 * sampling?);
                }
                0xc4 => {
                    while let Some(&id) = payload.split_off_first() {
                        let i = match id {
                            0..=3 => id,
                            16..=19 => id - 12,
                            _ => return None,
                        } as usize;
                        if tables[i].is_some() {
                            return None;
                        }
                        tables[i] = Some(Table::read(&mut payload)?);
                    }
                }
                0xda if dc.is_none() => {
                    let &[3, 1, a, 2, b, 3, c, 0, last, 0] = payload else {
                        return None;
                    };
                    if baseline {
                        if last != 63 || [a, b, c].iter().any(|n| n & 15 > 3) {
                            return None;
                        }
                        sequential = Some([a, b, c].map(|n| 4 + usize::from(n & 15)));
                    } else if last != 0 {
                        return None;
                    }
                    selectors = [a, b, c].map(|n| usize::from(n >> 4));
                    if selectors.iter().any(|&i| i > 3) {
                        return None;
                    }
                    dc = Some(Bits::scan(&mut data, restart_rows)?);
                    if baseline && !data.starts_with(&[255, 217]) {
                        return None;
                    }
                }
                0xda => {
                    let &[1, id, sel, first, last, 0] = payload else {
                        return None;
                    };
                    let i = usize::from(id.checked_sub(1)?);
                    if i >= 3
                        || next[i] != first
                        || last < first
                        || last > 63
                        || sel & 15 > 3
                        || ac[i].len() >= 2
                    {
                        return None;
                    }
                    next[i] = last + 1;
                    ac[i].push(Band::new(
                        Bits::scan(&mut data, 0)?.0,
                        4 + usize::from(sel & 15),
                        first,
                        last,
                    ));
                }
                _ => return None,
            }
        }
        if !baseline && next != [64; 3] {
            return None;
        }
        let (dc, restarts) = dc?;
        Some(Self {
            sequential,
            restarts: restarts.into(),
            dc,
            tables: Arc::new(tables),
            selectors,
            ac,
            sampling: sampling?,
        })
    }
}

fn rgba([luma, blue, red]: [i16; 3]) -> [u8; 4] {
    let cb = i32::from(blue) - 128;
    let cr = i32::from(red) - 128;
    let channel = |n: i32| (i32::from(luma) + ((n + 32768) >> 16)).clamp(0, 255) as u8;
    [
        channel(91881 * cr),
        channel(-22554 * cb - 46802 * cr),
        channel(116130 * cb),
        255,
    ]
}

pub(super) fn decode(
    decoder: &mut Decoder,
    data: &[u8],
    side: usize,
    (w, h): (u32, u32),
    output: (u32, u32),
    range: std::ops::Range<u32>,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<Thumbnail> {
    if decoder.input_colorspace()? != ColorSpace::YCbCr {
        return None;
    }
    let scans = Scans::parse(data, decoder.dimensions()?)?;
    if !matches!(side, 1..=4 | 8) {
        return None;
    }
    let quant = decoder.raw_output().quantization_tables()?;
    let [a, b, c] = quant.as_slice() else {
        return None;
    };
    let tables = [&a.values, &b.values, &c.values];
    let frame = Frame {
        data,
        side,
        size: (w, h),
        tables,
        cancelled,
    };
    if !scans.restarts.is_empty() && side == 1 && output == (w, h) && range == (0..h) {
        ScanIndex::clear();
        if w * h >= 32 * 1024 {
            return frame.parallel(&scans);
        }
    }
    render(&frame, scans, output, range)
}

struct Frame<'a> {
    data: &'a [u8],
    side: usize,
    size: (u32, u32),
    tables: [&'a [u16; 64]; 3],
    cancelled: &'a (dyn Fn() -> bool + Sync),
}

impl Frame<'_> {
    fn parallel(&self, scans: &Scans) -> Option<Thumbnail> {
        let (w, h) = self.size;
        let step = scans.sampling;
        let rows = scans.restarts.len().div_ceil(4) * step;
        let mut image = image::RgbaImage::new(w, h);
        std::thread::scope(|scope| {
            let mut jobs = Vec::new();
            let decode = |(i, dest): (usize, &mut [u8])| {
                let range = (i * rows) as u32..h.min(((i + 1) * rows) as u32);
                let part = render(self, scans.clone(), self.size, range)?;
                dest.copy_from_slice(&part.pixels);
                Some(())
            };
            let mut parts = image.chunks_mut(rows * w as usize * 4).enumerate();
            let first = parts.next()?;
            for part in parts {
                jobs.push(
                    std::thread::Builder::new()
                        .spawn_scoped(scope, move || decode(part))
                        .ok()?,
                );
            }
            decode(first)?;
            for job in jobs {
                job.join().ok()??;
            }
            Some(())
        })?;
        Some(Thumbnail::complete(image))
    }
}

// 在重启行上分段时，首块的预测值归零，末块仍要验证与下一标记的衔接。
fn render(
    frame: &Frame<'_>,
    mut scans: Scans,
    output: (u32, u32),
    range: std::ops::Range<u32>,
) -> Option<Thumbnail> {
    let Frame {
        data,
        side,
        size: (w, h),
        tables,
        cancelled,
    } = *frame;
    let restart_rows = !scans.restarts.is_empty();
    let width = w as usize;
    let height = h as usize;
    let factor = scans.sampling;
    let overview = !restart_rows && side == 1 && output == (w, h) && range == (0..h);
    // 4:4:4 的 1/8 底图每像素只需三个 DC 值，AC 校验和定位索引可同时计算。
    if overview && factor == 1 && (scans.sequential.is_some() || width * height >= 128 * 1024) {
        let dc = tables.map(|table| i32::from(table[0]));
        let (index, pixels) = index::Index::fit_444(scans, output, dc, cancelled)?;
        if cancelled() {
            return None;
        }
        index.publish(data);
        return Some(Thumbnail::complete(pixels));
    }
    let step = side * factor;
    let columns = width.div_ceil(step);
    let stride = columns * step;
    let mut planes = planes::Stripes::new(stride, step, height);
    let mut index = overview.then(|| index::Index::new(&scans));
    let (mut next, mut dc) = if restart_rows && output == (w, h) {
        let first = *planes.needed(range.start as usize).start();
        scans.dc.seek_restart(*scans.restarts.get(first)?)?;
        (first, [0; 3])
    } else if !restart_rows && side == 8 {
        let first = *planes.needed(range.start as usize).start();
        index::Index::seek(data, &mut scans, first)?
    } else {
        (0, [0; 3])
    };
    let mut row = vec![[0i32; 64]; columns * (factor * factor + 2)];
    let mut stripe = |y: usize, emit: bool, planes: &mut [Vec<i16>; 3]| -> Option<()> {
        if cancelled() {
            return None;
        }
        if let Some(index) = &mut index {
            index.record(y, &scans, dc);
        }
        if restart_rows && y > 0 {
            scans.dc.restart(y)?;
            dc = [0; 3];
        }
        // DC 交错扫描按 MCU 排列并包含边缘填充，AC 扫描按各分量的实际块宽排列。
        if emit {
            row.fill([0; 64]);
        }
        for mcu in row.chunks_exact_mut(factor * factor + 2) {
            for (c, value) in dc.iter_mut().enumerate() {
                let table = scans.tables[scans.selectors[c]].as_ref()?;
                let range = if c == 0 {
                    0..factor * factor
                } else {
                    factor * factor + c - 1..factor * factor + c
                };
                for block in &mut mcu[range] {
                    *value += scans.dc.difference(table)?;
                    if !(-2048..=2047).contains(value) {
                        return None;
                    }
                    block[0] = *value * i32::from(tables[c][0]);
                    if let Some(ac) = scans.sequential {
                        scans.dc.sequential(
                            scans.tables[ac[c]].as_ref()?,
                            emit.then_some((block, tables[c])),
                        )?;
                    }
                }
            }
        }
        if !emit && scans.sequential.is_some() {
            return Some(());
        }
        for (c, plane) in planes.iter_mut().enumerate() {
            let blocks = if c == 0 { factor } else { 1 };
            let span = step / blocks;
            let size = span.min(8);
            let plane_stride = columns * blocks * size;

            for by in 0..blocks {
                if y * step + by * size >= height {
                    break;
                }
                for bx in 0..width.div_ceil(span) {
                    let index = (bx / blocks) * (factor * factor + 2)
                        + if c == 0 {
                            by * factor + bx % factor
                        } else {
                            factor * factor + c - 1
                        };
                    let block = &mut row[index];
                    for band in &mut scans.ac[c] {
                        band.read(scans.tables[band.table].as_ref()?, |k, value| {
                            block[k] = value * i32::from(tables[c][k]);
                        })?;
                    }
                    if emit {
                        idct::idct(
                            size,
                            block,
                            &mut plane[(by * plane_stride + bx) * size..],
                            plane_stride,
                        );
                    }
                }
            }
        }
        Some(())
    };
    let image = rows::band((w, h), output, range.clone(), |y, line| {
        let needed = planes.needed(y);
        while next <= *needed.end() {
            stripe(next, needed.contains(&next), planes.slot(next)).ok_or(CORRUPT)?;
            next += 1;
        }
        let [luma, blue, red] = planes.line(y);
        for (x, pixel) in line.as_chunks_mut::<4>().0[..width].iter_mut().enumerate() {
            *pixel = rgba([luma[x], blue[x], red[x]]);
        }
        Ok(())
    })
    .ok()?;
    if range.end == output.1 {
        while next < height.div_ceil(step) {
            stripe(next, false, planes.slot(next))?;
            next += 1;
        }
        if !scans.dc.finished() || !scans.ac.iter().flatten().all(Band::finished) {
            return None;
        }
    }
    if side == 1 && output == (w, h) && next < scans.restarts.len() {
        scans.dc.restart(next)?;
    }
    if let Some(index) = index
        && !cancelled()
    {
        index.publish(data);
    }
    Some(Thumbnail::from_rows(image, range.start, output.1))
}
