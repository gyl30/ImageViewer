const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

#[derive(Clone, Copy)]
pub(super) struct Position {
    remaining: usize,
    buffer: u64,
    left: u8,
}

#[derive(Clone)]
pub(super) struct Bits<'a> {
    input: &'a [u8],
    buffer: u64,
    left: u8,
}

pub(super) struct Table(Vec<(u8, u8)>);

impl Table {
    pub(super) fn read(input: &mut &[u8]) -> Option<Self> {
        let counts = input.split_off(..16)?;
        if counts.iter().map(|&n| usize::from(n)).sum::<usize>() > 256 {
            return None;
        }
        let mut entries = vec![(0, 0); 65536];
        let mut offset = 0;
        for (i, &n) in counts.iter().enumerate() {
            let len = 1 << (15 - i);
            for &symbol in input.split_off(..n as usize)? {
                entries
                    .get_mut(offset..offset + len)?
                    .fill((i as u8 + 1, symbol));
                offset += len;
            }
        }
        Some(Self(entries))
    }
}

impl<'a> Bits<'a> {
    pub(super) fn position(&self) -> Position {
        Position {
            remaining: self.input.len(),
            buffer: self.buffer,
            left: self.left,
        }
    }

    pub(super) fn resume(&mut self, position: Position) -> Option<()> {
        let offset = self.input.len().checked_sub(position.remaining)?;
        self.input = &self.input[offset..];
        self.buffer = position.buffer;
        self.left = position.left;
        Some(())
    }

    pub(super) fn scan(input: &mut &'a [u8], rows: usize) -> Option<(Self, Vec<usize>)> {
        let mut offsets = Vec::with_capacity(rows);
        if rows > 0 {
            offsets.push(0);
        }
        let mut end = 0;
        loop {
            end += memchr::memchr(0xff, input.get(end..)?)?;
            let marker = *input.get(end + 1)?;
            if (0xd0..=0xd7).contains(&marker) {
                if offsets.len() >= rows || marker != 0xd0 + ((offsets.len() - 1) % 8) as u8 {
                    return None;
                }
                offsets.push(end);
            } else if marker != 0 {
                break;
            }
            end += 2;
        }
        if offsets.len() != rows {
            return None;
        }
        let bits = Self {
            input: input.split_off(..end)?,
            buffer: 0,
            left: 0,
        };
        Some((bits, offsets))
    }

    pub(super) fn seek_restart(&mut self, offset: usize) -> Option<()> {
        self.input = self.input.get(offset..)?;
        Some(())
    }

    pub(super) fn restart(&mut self, row: usize) -> Option<()> {
        if self.left >= 8 {
            return None;
        }
        let marker = 0xd0 + ((row - 1) % 8) as u8;
        self.input = self.input.strip_prefix(&[255, marker])?;
        self.buffer = 0;
        self.left = 0;
        Some(())
    }

    pub(super) fn finished(&self) -> bool {
        self.input.is_empty() && self.left < 8
    }

    fn fill(&mut self) {
        if self.left >= 16 {
            return;
        }
        if let Some(chunk) = self.input.first_chunk::<4>()
            && !chunk.contains(&255)
        {
            self.buffer |= u64::from(u32::from_be_bytes(*chunk)) << (32 - self.left);
            self.left += 32;
            self.input = &self.input[4..];
            return;
        }
        while self.left < 16 {
            let Some((&b, rest)) = self.input.split_first() else {
                break;
            };
            if b == 255 {
                let Some(rest) = rest.strip_prefix(&[0]) else {
                    break;
                };
                self.input = rest;
            } else {
                self.input = rest;
            }
            self.buffer |= u64::from(b) << (56 - self.left);
            self.left += 8;
        }
    }

    fn symbol(&mut self, table: &Table) -> Option<u8> {
        self.fill();
        let (len, value) = table.0[(self.buffer >> 48) as usize];
        if len == 0 {
            return None;
        }
        self.left = self.left.checked_sub(len)?;
        self.buffer <<= len;
        Some(value)
    }

    fn take(&mut self, n: u8) -> Option<i32> {
        if n == 0 {
            return Some(0);
        }
        self.fill();
        self.left = self.left.checked_sub(n)?;
        let value = self.buffer >> (64 - n);
        self.buffer <<= n;
        Some(value as i32)
    }

    pub(super) fn sequential(
        &mut self,
        table: &Table,
        mut output: Option<(&mut [i32; 64], &[u16; 64])>,
    ) -> Option<()> {
        let mut k = 1;
        while k < 64 {
            let code = self.symbol(table)?;
            if code == 0 {
                break;
            }
            if code == 0xf0 {
                k += 16;
                continue;
            }
            let size = code & 15;
            if !(1..=10).contains(&size) {
                return None;
            }
            k += usize::from(code >> 4);
            if let Some((block, quant)) = &mut output {
                let index = *ZIGZAG.get(k)?;
                block[index] = self.signed(size)? * i32::from(quant[index]);
            } else {
                if self.left < size {
                    self.fill();
                }
                self.left = self.left.checked_sub(size)?;
                self.buffer <<= size;
            }
            k += 1;
        }
        (k <= 64).then_some(())
    }

    pub(super) fn difference(&mut self, table: &Table) -> Option<i32> {
        let n = self.symbol(table)?;
        self.signed(n)
    }

    fn signed(&mut self, n: u8) -> Option<i32> {
        if n > 11 {
            return None;
        }
        let value = self.take(n)?;
        Some(if value * 2 < (1 << n) && n != 0 {
            value + 1 - (1 << n)
        } else {
            value
        })
    }
}

#[derive(Clone)]
pub(super) struct Band<'a> {
    bits: Bits<'a>,
    pub(super) table: usize,
    start: usize,
    end: usize,
    skip: usize,
}

impl<'a> Band<'a> {
    pub(super) fn position(&self) -> (Position, usize) {
        (self.bits.position(), self.skip)
    }

    pub(super) fn resume(&mut self, (position, skip): (Position, usize)) -> Option<()> {
        self.bits.resume(position)?;
        self.skip = skip;
        Some(())
    }

    pub(super) fn new(bits: Bits<'a>, table: usize, start: u8, end: u8) -> Self {
        Self {
            bits,
            table,
            start: start.into(),
            end: end.into(),
            skip: 0,
        }
    }

    pub(super) fn finished(&self) -> bool {
        self.skip == 0 && self.bits.finished()
    }

    pub(super) fn read(&mut self, table: &Table, mut emit: impl FnMut(usize, i32)) -> Option<()> {
        if self.skip > 0 {
            self.skip -= 1;
            return Some(());
        }
        let mut k = self.start;
        while k <= self.end {
            let code = self.bits.symbol(table)?;
            let (run, size) = (code >> 4, code & 15);
            if size == 0 {
                if run == 15 {
                    k += 16;
                    continue;
                }
                self.skip = (1 << run) + self.bits.take(run)? as usize - 1;
                break;
            }
            k += run as usize;
            if k > self.end || size > 10 {
                return None;
            }
            let index = ZIGZAG[k];
            emit(index, self.bits.signed(size)?);
            k += 1;
        }
        (k <= self.end + 1).then_some(())
    }
}
