use std::{
    fs::File,
    io::{self, BufReader, Read, Seek, SeekFrom},
    path::Path,
};

pub(super) type Input = BufReader<MediaFile>;

pub(super) struct MediaFile {
    pub(super) file: File,
    cancelled: Box<dyn Fn() -> bool + Send + Sync>,
}

pub(super) fn open(
    path: &Path,
    cancelled: impl Fn() -> bool + Send + Sync + 'static,
) -> io::Result<Input> {
    Ok(BufReader::new(MediaFile {
        file: File::open(path)?,
        cancelled: Box::new(cancelled),
    }))
}

impl Read for MediaFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        // 在缓冲区下层检查，避免逐像素检查。Interrupted 会被 read_exact 自动重试。
        if (self.cancelled)() {
            return Err(io::Error::other("预览已取消"));
        }
        self.file.read(buf)
    }
}

impl Seek for MediaFile {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.file.seek(pos)
    }
}
