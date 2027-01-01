#include "jpeg_region_reader.h"

#include <QFile>
#include <QIODevice>
#include <algorithm>
#include "capture_info.h"
#include "common_types.h"

#if defined(IMAGEVIEWER_USE_LIBJPEG) || defined(IMAGEVIEWER_JPEG_BANDS)
#include <csetjmp>
#include <cstdio>
#include <cstring>
#include <vector>
#include <jpeglib.h>

struct jpeg_region_reader::decoder
{
    explicit decoder(QByteArray bytes) : data(std::move(bytes)) {}
    ~decoder() { jpeg_destroy_decompress(&info); }

    bool open(int divisor);
    bool skip(int rows);
    bool read_row();

    const QByteArray data;
    jpeg_decompress_struct info{};
    jpeg_error_mgr errors{};
    jmp_buf failure{};
    std::vector<JSAMPLE> line;
    bool valid = false;
};

// libjpeg 出错时经 longjmp 返回，以下函数内不能有需要析构的局部对象。
bool jpeg_region_reader::decoder::open(int divisor)
{
    info.err = jpeg_std_error(&errors);
    info.client_data = this;
    errors.error_exit = [](j_common_ptr common) { longjmp(static_cast<decoder*>(common->client_data)->failure, 1); };
    errors.emit_message = [](j_common_ptr, int) {};
    if (setjmp(failure)) { return false; }
    jpeg_create_decompress(&info);
    jpeg_mem_src(&info, reinterpret_cast<const unsigned char*>(data.constData()), static_cast<unsigned long>(data.size()));
    jpeg_read_header(&info, TRUE);
    if (jpeg_has_multiple_scans(&info) || info.num_components > 3) { return false; }
    info.out_color_space = Q_BYTE_ORDER == Q_LITTLE_ENDIAN ? JCS_EXT_BGRX : JCS_EXT_XRGB;
    info.scale_num = 1;
    info.scale_denom = static_cast<unsigned int>(divisor);
    return jpeg_start_decompress(&info) == TRUE;
}

bool jpeg_region_reader::decoder::skip(int rows)
{
    if (setjmp(failure)) { return false; }
    return jpeg_skip_scanlines(&info, static_cast<JDIMENSION>(rows)) == static_cast<JDIMENSION>(rows);
}

bool jpeg_region_reader::decoder::read_row()
{
    if (setjmp(failure)) { return false; }
    JSAMPROW output = line.data();
    return jpeg_read_scanlines(&info, &output, 1) == 1;
}

jpeg_region_reader::jpeg_region_reader(QByteArray data, int divisor) : decoder_(std::make_unique<decoder>(std::move(data)))
{
    decoder_->valid = decoder_->open(divisor);
    if (decoder_->valid) { decoder_->line.resize(size_t{decoder_->info.output_width} * 4); }
}

jpeg_region_reader::~jpeg_region_reader() = default;

bool jpeg_region_reader::supports(QIODevice& device, QSize size)
{
    // 窄长图只需一条扫描线和可见图块，原图像素数不等于实际分配量。
    const bool tall = size.width() <= 2048 && size.height() >= 8192;
#ifdef IMAGEVIEWER_USE_LIBJPEG
    if (!tall && qint64{size.width()} * size.height() * 4 > kMaxImageAllocMB * 1024LL * 1024) { return false; }
#else
    if (!tall) { return false; }
#endif
    return device.size() <= kMaxFileBytes && is_streaming_jpeg(device);
}

QByteArray jpeg_region_reader::compressed_data() const { return decoder_->data; }

bool jpeg_region_reader::is_valid() const { return decoder_->valid; }

QSize jpeg_region_reader::size() const
{
    return {static_cast<int>(decoder_->info.output_width), static_cast<int>(decoder_->info.output_height)};
}

int jpeg_region_reader::row() const { return static_cast<int>(decoder_->info.output_scanline); }

bool jpeg_region_reader::skip(int rows)
{
    if (!is_valid() || rows < 0 || rows > size().height() - row()) { return false; }
    if (rows > 0) { decoder_->valid = decoder_->skip(rows); }
    return is_valid();
}

bool jpeg_region_reader::read(QList<QImage>& tiles, const QList<int>& lefts)
{
    if (!is_valid() || tiles.isEmpty() || tiles.size() != lefts.size()) { return false; }
    const int height = tiles.first().height();
    const QSize bounds = size();
    if (height <= 0 || height > bounds.height() - row()) { return false; }
    for (qsizetype i = 0; i < tiles.size(); ++i)
    {
        const auto& tile = tiles[i];
        if (tile.format() != QImage::Format_RGB32 || tile.height() != height || lefts[i] < 0 || tile.width() > bounds.width() - lefts[i])
        {
            return false;
        }
    }
    for (int y = 0; is_valid() && y < height; ++y)
    {
        decoder_->valid = decoder_->read_row();
        for (qsizetype i = 0; is_valid() && i < tiles.size(); ++i)
        {
            std::memcpy(tiles[i].scanLine(y), decoder_->line.data() + size_t(lefts[i]) * 4, size_t(tiles[i].width()) * 4);
        }
    }
    return is_valid();
}
#else
struct jpeg_region_reader::decoder
{
};

jpeg_region_reader::jpeg_region_reader(QByteArray, int) {}
jpeg_region_reader::~jpeg_region_reader() = default;
bool jpeg_region_reader::supports(QIODevice&, QSize) { return false; }
QByteArray jpeg_region_reader::compressed_data() const { return {}; }
bool jpeg_region_reader::is_valid() const { return false; }
QSize jpeg_region_reader::size() const { return {}; }
int jpeg_region_reader::row() const { return 0; }
bool jpeg_region_reader::skip(int) { return false; }
bool jpeg_region_reader::read(QList<QImage>&, const QList<int>&) { return false; }
#endif

QSize jpeg_region_reader::scaled_size(QSize original, int divisor)
{
    return {(original.width() - 1) / divisor + 1, (original.height() - 1) / divisor + 1};
}

QByteArray jpeg_region_reader::load(const QString& path, qint64 bytes, const std::atomic<bool>& stopped)
{
    constexpr qint64 kChunkBytes = 1024 * 1024;
    QFile file(path);
    if (bytes <= 0 || bytes > kMaxFileBytes || !file.open(QIODevice::ReadOnly | QIODevice::Unbuffered) || file.size() != bytes) { return {}; }
    QByteArray data(bytes, Qt::Uninitialized);
    for (qint64 done = 0; done < bytes;)
    {
        if (stopped) { return {}; }
        const auto count = file.read(data.data() + done, std::min(kChunkBytes, bytes - done));
        if (count <= 0) { return {}; }
        done += count;
    }
    return data;
}
