// 矩阵系数与 zune-jpeg 0.5.19 的缩放逆变换对齐。2 点和 4 点变换采用分组平均，3 点和 6 点变换截去高频。
fn transform<const N: usize, const F: usize, const SHIFT: u32>(
    input: &[i32; 64],
    output: &mut [i16],
    stride: usize,
    matrix: [[i32; F]; N],
) {
    let mut tmp = [[0i32; F]; N];
    for (r, weights) in matrix.iter().enumerate() {
        for i in 0..F {
            let mut v = 1i32 << (SHIFT - 1);
            for k in 0..F {
                v = v.wrapping_add(weights[k].wrapping_mul(input[k * 8 + i]));
            }
            tmp[r][i] = v >> SHIFT;
        }
    }
    for r in 0..N {
        for (x, weights) in matrix.iter().enumerate() {
            let mut v = 1i32 << (SHIFT + 6);
            for k in 0..F {
                v = v.wrapping_add(weights[k].wrapping_mul(tmp[r][k]));
            }
            output[r * stride + x] = ((v >> (SHIFT + 7)) + 128).clamp(0, 255) as i16;
        }
    }
}

pub(super) fn idct(size: usize, block: &[i32; 64], dest: &mut [i16], stride: usize) {
    match size {
        1 => dest[0] = (((block[0] + 4) >> 3) + 128).clamp(0, 255) as i16,
        2 => transform::<2, 8, 13>(
            block,
            dest,
            stride,
            [
                [32768, 29692, 0, -10426, 0, 6967, 0, -5906],
                [32768, -29692, 0, 10426, 0, -6967, 0, 5906],
            ],
        ),
        3 => transform::<3, 3, 11>(
            block,
            dest,
            stride,
            [[8192, 10033, 5793], [8192, 0, -11586], [8192, -10033, 5793]],
        ),
        4 => transform::<4, 8, 12>(
            block,
            dest,
            stride,
            [
                [16384, 20995, 15137, 7373, 0, -4926, -6270, -4176],
                [16384, 8697, -15137, -17799, 0, 11893, 6270, -1730],
                [16384, -8697, -15137, 17799, 0, -11893, 6270, 1730],
                [16384, -20995, 15137, -7373, 0, 4926, -6270, 4176],
            ],
        ),
        6 => transform::<6, 6, 11>(
            block,
            dest,
            stride,
            [
                [8192, 11190, 10033, 8192, 5793, 2998],
                [8192, 8192, 0, -8192, -11586, -8192],
                [8192, 2998, -10033, -8192, 5793, 11190],
                [8192, -2998, -10033, 8192, 5793, -11190],
                [8192, -8192, 0, 8192, -11586, 8192],
                [8192, -11190, 10033, -8192, 5793, -2998],
            ],
        ),
        _ => unreachable!(),
    }
}
