// 底图和原图按相同顺序读取 MCU。只保留最近一张底图的扫描位置，不持有压缩数据。
use super::{Band, Scans, Table, entropy::Position};
use sha2::{Digest, Sha256};
use std::cell::RefCell;

const INTERVAL: usize = 32;

struct Checkpoint {
    predictors: [i32; 3],
    dc: Position,
}

type BandIndex = Vec<(Position, usize)>;

fn checkpoint(row: usize) -> bool {
    row != 0 && row.is_multiple_of(INTERVAL)
}

fn index_band(
    mut band: Band<'_>,
    table: &Table,
    width: usize,
    height: usize,
    cancelled: &dyn Fn() -> bool,
) -> Option<BandIndex> {
    let mut points = Vec::with_capacity(height / INTERVAL);
    for y in 0..height {
        if cancelled() {
            return None;
        }
        if checkpoint(y) {
            points.push(band.position());
        }
        for _ in 0..width {
            band.read(table, |_, _| {})?;
        }
    }
    band.finished().then_some(points)
}

pub(super) struct Index {
    dc: Vec<Checkpoint>,
    ac: Vec<BandIndex>,
}

thread_local! {
    static LAST: RefCell<Option<([u8; 32], Index)>> = const { RefCell::new(None) };
}

impl Index {
    pub(super) fn begin(
        scans: &mut Scans,
        width: usize,
        height: usize,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<Self> {
        // 4:4:4 的 1/8 底图只使用 DC。独立校验各 AC 频段并保留原图放大所需的位置。
        let ac = if scans.sampling == 1 && width * height >= 128 * 1024 {
            let tables = &scans.tables;
            std::thread::scope(|scope| {
                let mut jobs = Vec::new();
                for band in std::mem::take(&mut scans.ac).into_iter().flatten() {
                    let table = tables[band.table].as_ref()?;
                    jobs.push(
                        std::thread::Builder::new()
                            .spawn_scoped(scope, move || {
                                index_band(band, table, width, height, cancelled)
                            })
                            .ok()?,
                    );
                }
                jobs.into_iter()
                    .map(|job| job.join().ok()?)
                    .collect::<Option<Vec<_>>>()
            })?
        } else {
            scans.ac.iter().flatten().map(|_| Vec::new()).collect()
        };
        Some(Self { dc: Vec::new(), ac })
    }

    pub(super) fn record(&mut self, row: usize, scans: &Scans, predictors: [i32; 3]) {
        if checkpoint(row) {
            self.dc.push(Checkpoint {
                predictors,
                dc: scans.dc.position(),
            });
            for (points, band) in self.ac.iter_mut().zip(scans.ac.iter().flatten()) {
                points.push(band.position());
            }
        }
    }

    pub(super) fn publish(self, data: &[u8]) {
        LAST.set(Some((Sha256::digest(data).into(), self)));
    }

    pub(super) fn seek(data: &[u8], scans: &mut Scans, row: usize) -> Option<(usize, [i32; 3])> {
        let from_start = Some((0, [0; 3]));
        let n = row / INTERVAL;
        if n == 0 {
            return from_start;
        }
        LAST.with_borrow(|last| {
            let Some((digest, index)) = last else {
                return from_start;
            };
            // 不能仅凭文件名、时间戳或尺寸将旧的位偏移应用到新扫描上。
            if Sha256::digest(data).as_slice() != digest {
                return from_start;
            }
            let point = index.dc.get(n - 1)?;
            scans.dc.resume(point.dc)?;
            for (band, points) in scans.ac.iter_mut().flatten().zip(&index.ac) {
                band.resume(*points.get(n - 1)?)?;
            }
            Some((n * INTERVAL, point.predictors))
        })
    }
}
