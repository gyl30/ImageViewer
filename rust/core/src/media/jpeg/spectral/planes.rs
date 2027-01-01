// 仅原尺寸 4:2:0 使用 16×16 MCU。缩小解码已在逆变换时将色度扩展到亮度尺寸。
pub(super) struct Stripes {
    step: usize,
    stride: usize,
    padded_height: usize,
    slots: Vec<[Vec<i16>; 3]>,
    expanded: [Vec<i16>; 2],
}

impl Stripes {
    pub(super) fn new(stride: usize, step: usize, height: usize) -> Self {
        let subsampled = step == 16;
        let luma = stride * step;
        let chroma = if subsampled { luma / 4 } else { luma };
        let count = if subsampled { 2 } else { 1 };
        let slots = (0..count)
            .map(|_| [vec![0; luma], vec![0; chroma], vec![0; chroma]])
            .collect();
        Self {
            step,
            stride,
            padded_height: height.next_multiple_of(step),
            slots,
            expanded: [(); 2].map(|_| vec![0; if subsampled { stride } else { 0 }]),
        }
    }

    pub(super) fn slot(&mut self, index: usize) -> &mut [Vec<i16>; 3] {
        let slot = index % self.slots.len();
        &mut self.slots[slot]
    }

    // 从任意行开始都需要保留边界另一侧的色度，不能把分段边界当作图片边界。
    pub(super) fn needed(&self, y: usize) -> std::ops::RangeInclusive<usize> {
        let pad = self.slots.len() - 1;
        y.saturating_sub(pad) / self.step..=(y + pad).min(self.padded_height - 1) / self.step
    }

    pub(super) fn line(&mut self, y: usize) -> [&[i16]; 3] {
        let stride = self.stride;
        let offset = y % self.step * stride;
        let current = &self.slots[y / self.step % self.slots.len()];
        if self.slots.len() == 1 {
            return current.each_ref().map(|p| &p[offset..offset + stride]);
        }
        let neighbor = if y.is_multiple_of(2) {
            y.saturating_sub(1)
        } else {
            (y + 1).min(self.padded_height - 1)
        };
        let adjacent = &self.slots[neighbor / self.step % 2];
        let chroma_row = |y: usize| {
            let start = (y % self.step / 2) * (stride / 2);
            start..start + stride / 2
        };
        for (i, out) in self.expanded.iter_mut().enumerate() {
            expand(
                &current[i + 1][chroma_row(y)],
                &adjacent[i + 1][chroma_row(neighbor)],
                out,
            );
        }
        [
            &current[0][offset..offset + stride],
            &self.expanded[0],
            &self.expanded[1],
        ]
    }
}

// 双线性插值只在最后一步取整。奇偶列的舍入偏置与 zune-jpeg 一致。
fn expand(row: &[i16], neighbor: &[i16], out: &mut [i16]) {
    let blend = |i: usize| 3 * row[i] + neighbor[i];
    let mut left = blend(0);
    let mut center = left;
    for (i, pair) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        let right = blend((i + 1).min(row.len() - 1));
        *pair = [(3 * center + left + 8) >> 4, (3 * center + right + 7) >> 4];
        left = center;
        center = right;
    }
}
