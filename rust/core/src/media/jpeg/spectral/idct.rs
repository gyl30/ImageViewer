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

pub(super) fn dc_sample(value: i32) -> i16 {
    (((value + 4) >> 3) + 128).clamp(0, 255) as i16
}

pub(super) fn idct(size: usize, block: &[i32; 64], dest: &mut [i16], stride: usize) {
    match size {
        1 => dest[0] = dc_sample(block[0]),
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
        8 if block[1..] == [0; 63] => {
            let dc = dc_sample(block[0]);
            for row in dest.chunks_mut(stride).take(8) {
                row[..8].fill(dc);
            }
        }
        8 => full(block, dest, stride),
        _ => unreachable!(),
    }
}

// 原尺寸使用与整图解码相同的整数逆变换，列变换留下两位小数，行变换时一起舍入。
fn pass(values: [i32; 8], shift: u32) -> [i32; 8] {
    use std::num::Wrapping as W;
    let [a, b, c, d, e, f, g, h] = values.map(W);
    let base = a * W(8192) + W(1 << (shift - 1));
    let even = e * W(8192);
    let sum = (c + g) * W(4433);
    let lo = sum + c * W(6270);
    let hi = sum - g * W(15137);
    let x = [
        base + even + lo,
        base - even + hi,
        base - even - hi,
        base + even - lo,
    ];
    let sum = (b + d + f + h) * W(9633);
    let outer = sum - (b + h) * W(7373);
    let inner = sum - (d + f) * W(20995);
    let left = (b + f) * W(3196);
    let right = (d + h) * W(16069);
    let y = [
        outer - left + b * W(12299),
        inner - right + d * W(25172),
        inner - left + f * W(16819),
        outer - right + h * W(2446),
    ];
    let mut result = [0; 8];
    for i in 0..4 {
        result[i] = (x[i] + y[i]).0 >> shift;
        result[7 - i] = (x[i] - y[i]).0 >> shift;
    }
    result
}

fn full(input: &[i32; 64], dest: &mut [i16], stride: usize) {
    let mut tmp = [[0; 8]; 8];
    for x in 0..8 {
        let column = pass(std::array::from_fn(|y| input[y * 8 + x]), 11);
        for y in 0..8 {
            tmp[y][x] = column[y];
        }
    }
    for (row, out) in tmp.into_iter().zip(dest.chunks_mut(stride)) {
        let values = pass(row, 18);
        for (pixel, v) in out.iter_mut().zip(values) {
            *pixel = (v + 128).clamp(0, 255) as i16;
        }
    }
}
