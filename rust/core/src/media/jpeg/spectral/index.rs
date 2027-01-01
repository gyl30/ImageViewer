// 底图和原图按相同顺序读取 MCU。只保留最近一张底图的扫描位置，不持有压缩数据。
use super::{Scans, entropy::Position};
use sha2::{Digest, Sha256};
use std::cell::RefCell;

const INTERVAL: usize = 32;

struct Checkpoint {
    predictors: [i32; 3],
    dc: Position,
    ac: Vec<(Position, usize)>,
}

#[derive(Default)]
pub(super) struct Index(Vec<Checkpoint>);

thread_local! {
    static LAST: RefCell<Option<([u8; 32], Index)>> = const { RefCell::new(None) };
}

impl Index {
    pub(super) fn record(&mut self, row: usize, scans: &Scans, predictors: [i32; 3]) {
        if row != 0 && row.is_multiple_of(INTERVAL) {
            self.0.push(Checkpoint {
                predictors,
                dc: scans.dc.position(),
                ac: scans
                    .ac
                    .iter()
                    .flatten()
                    .map(|band| band.position())
                    .collect(),
            });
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
            let point = index.0.get(n - 1)?;
            scans.dc.resume(point.dc)?;
            for (band, &position) in scans.ac.iter_mut().flatten().zip(&point.ac) {
                band.resume(position)?;
            }
            Some((n * INTERVAL, point.predictors))
        })
    }
}
