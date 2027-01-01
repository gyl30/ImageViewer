#include "image_decode.h"
#include "image_pipeline.h"

#include <QBuffer>
#include <tuple>
#include <memory>
#ifdef Q_OS_WIN
#include <qt_windows.h>
#include <io.h>
#else
#include <sys/stat.h>
#endif
#ifdef Q_OS_LINUX
#include "discard_pages.h"
#endif
#ifdef __GLIBC__
#include <malloc.h>
#endif
#include <QFile>
#include <QImageReader>
#include <QtEndian>
#include <zlib.h>
#include "capture_info.h"
#include "common_types.h"
#include "jpeg_region_reader.h"

namespace
{
#ifdef Q_OS_LINUX
constexpr qsizetype kMinDiscardBytes = 4 * 1024 * 1024;
#endif
constexpr int kDocumentLimit = 16 * 1024 * 1024;
// 更小的图片整幅解码足够快，且占用有限。
constexpr qint64 kMinTiledPixels = 16 * 1024 * 1024;
constexpr qint64 kMinPreviewPixels = 4 * 1024 * 1024;
constexpr qint64 kMaxPixels = kMaxImageAllocMB * 1024LL * 1024 / 4;
constexpr auto kTooLarge = "图片过大，无法安全解码";
constexpr auto kCorrupt = "文件格式不受支持或文件已损坏";

qint64 pixels(QSize size) { return qint64{size.width()} * size.height(); }

bool oversized_gif(const QByteArray& header)
{
    // Qt 的 size() 可能只返回首帧大小，播放时还需分配逻辑画布。
    if (header.size() < 10 || !(header.startsWith("GIF87a") || header.startsWith("GIF89a"))) { return false; }
    const int width = qFromLittleEndian<quint16>(header.constData() + 6);
    const int height = qFromLittleEndian<quint16>(header.constData() + 8);
    return pixels({width, height}) > kMaxPixels;
}

bool is_document(const QByteArray& format)
{
    return format == "svg" || format == "svgz" || format == "pdf" || format == "xbm" || format == "xpm";
}

QString inflate_svg(image_file& file, QByteArray& svg)
{
    auto compressed = file.read(kDocumentLimit + 1);
    if (compressed.size() > kDocumentLimit) { return kTooLarge; }
    z_stream stream{};
    if (inflateInit2(&stream, MAX_WBITS + 16) != Z_OK) { return kCorrupt; }
    stream.next_in = reinterpret_cast<Bytef*>(compressed.data());
    stream.avail_in = static_cast<uInt>(compressed.size());
    int result = Z_OK;
    while (result == Z_OK && svg.size() <= kDocumentLimit && !file.cancelled())
    {
        char chunk[16384];
        stream.next_out = reinterpret_cast<Bytef*>(chunk);
        stream.avail_out = sizeof(chunk);
        result = inflate(&stream, Z_NO_FLUSH);
        svg.append(chunk, sizeof(chunk) - stream.avail_out);
    }
    inflateEnd(&stream);
    if (svg.size() > kDocumentLimit) { return kTooLarge; }
    return result == Z_STREAM_END ? QString() : QString(kCorrupt);
}

std::pair<QImage, QString> read_pam(image_file& file)
{
    if (file.readLine(16).trimmed() != "P7") { return {{}, kCorrupt}; }
    int width = 0, height = 0, depth = 0, maximum = 0;
    QByteArray tuple;
    for (;;)
    {
        if (file.cancelled()) { return {}; }
        const auto line = file.readLine(4096);
        if (!line.endsWith('\n') || file.pos() > kDocumentLimit) { return {{}, kCorrupt}; }
        const auto fields = line.simplified().split(' ');
        const auto& key = fields.first();
        if (key.isEmpty() || key.startsWith('#')) { continue; }
        if (key == "ENDHDR" && fields.size() == 1) { break; }
        if (fields.size() != 2) { return {{}, kCorrupt}; }
        const auto& value = fields.last();
        if (key == "WIDTH") { width = value.toInt(); }
        else if (key == "HEIGHT") { height = value.toInt(); }
        else if (key == "DEPTH") { depth = value.toInt(); }
        else if (key == "MAXVAL") { maximum = value.toInt(); }
        else if (key == "TUPLTYPE") { tuple = value; }
        else { return {{}, kCorrupt}; }
    }
    if (width <= 0 || height <= 0 || depth < 1 || depth > 4 || maximum < 1 || maximum > 65535) { return {{}, kCorrupt}; }
    const QByteArray type = depth > 2 ? "RGB" : "GRAYSCALE";
    const QByteArray alpha = depth % 2 == 0 ? "_ALPHA" : "";
    if (!tuple.isEmpty() && tuple != type + alpha && !(depth <= 2 && maximum == 1 && tuple == "BLACKANDWHITE" + alpha))
    {
        return {{}, kCorrupt};
    }
    const int bytes = depth * (maximum > 255 ? 2 : 1);
    const qint64 count = qint64{width} * height;
    if (count > kMaxPixels || count * bytes > kMaxPixels * 4) { return {{}, kTooLarge}; }
    if (count * bytes > file.size() - file.pos()) { return {{}, kCorrupt}; }
    QImage image(width, height, QImage::Format_ARGB32);
    if (image.isNull()) { return {{}, kTooLarge}; }
    for (int y = 0; y < height; ++y)
    {
        if (file.cancelled()) { return {}; }
        const auto row = file.read(width * bytes);
        if (row.size() != width * bytes) { return {{}, kCorrupt}; }
        auto* output = reinterpret_cast<QRgb*>(image.scanLine(y));
        const auto* src = reinterpret_cast<const uchar*>(row.constData());
        for (int x = 0; x < width; ++x)
        {
            int channel[4];
            for (int i = 0; i < depth; ++i)
            {
                const int value = maximum > 255 ? qFromBigEndian<quint16>(src) : *src;
                src += maximum > 255 ? 2 : 1;
                if (value > maximum) { return {{}, kCorrupt}; }
                channel[i] = (value * 255 + maximum / 2) / maximum;
            }
            const int a = depth % 2 == 0 ? channel[depth - 1] : 255;
            output[x] = depth > 2 ? qRgba(channel[0], channel[1], channel[2], a) : qRgba(channel[0], channel[0], channel[0], a);
        }
    }
    return {image, {}};
}
}

qint64 image_file::readData(char* data, qint64 size)
{
    if (!cancelled_) { return QFile::readData(data, size); }
    // 部分 Qt 插件要求一次读满，不能用短读来限制每次检查之间的工作量。
    qint64 total = 0;
    while (total < size)
    {
        if (cancelled()) { return -1; }
        const auto chunk = qMin<qint64>(size - total, 64 * 1024);
        const auto count = QFile::readData(data + total, chunk);
        if (count < 0) { return total ? total : count; }
        total += count;
        if (count != chunk) { break; }
    }
    return total;
}

image_version image_version::read(const QString& path)
{
#ifdef Q_OS_WIN
    QFile source(path);
    FILETIME modified{};
    if (!source.open(QIODevice::ReadOnly) ||
        !GetFileTime(reinterpret_cast<HANDLE>(_get_osfhandle(source.handle())), nullptr, nullptr, &modified))
    {
        return {};
    }
    const qint64 bytes = source.size();
    const quint64 ticks = (quint64{modified.dwHighDateTime} << 32) | modified.dwLowDateTime;
    const qint64 seconds = static_cast<qint64>(ticks / 10000000) - 11644473600LL;
    const qint64 nanos = (ticks % 10000000) * 100;
#else
    struct stat info{};
    if (stat(QFile::encodeName(path).constData(), &info) != 0 || !S_ISREG(info.st_mode)) { return {}; }
    const auto bytes = info.st_size;
#ifdef Q_OS_MACOS
    const auto modified = info.st_mtimespec;
#else
    const auto modified = info.st_mtim;
#endif
    const auto seconds = modified.tv_sec;
    const auto nanos = modified.tv_nsec;
#endif
    return {bytes, seconds, nanos};
}

bool preview_result::is_current() const
{
    return image_version::read(source.filePath()) == version;
}

preview_frame::preview_frame(preview_result&& result)
    : path(result.source.filePath()),
      version(result.version),
      status(std::move(result.status)),
      original_size(result.original_size.isEmpty() ? result.image.size() : result.original_size),
      tile_source(result.tile_source),
      decoded_bytes(result.image.sizeInBytes()),
      pixmap(QPixmap::fromImage(std::move(result.image)))
{
}

#ifdef Q_OS_LINUX
void discard_decoded_pixels(QImage image)
{
    if (image.sizeInBytes() < kMinDiscardBytes || !image.isDetached()) { return; }
    discard_pages(image.bits(), image.sizeInBytes());
}

preview_cache::cached_frame::~cached_frame()
{
    if (decoded_bytes < kMinDiscardBytes || !pixmap.isDetached()) { return; }
    auto image = pixmap.toImage();
    pixmap = QPixmap();
    discard_decoded_pixels(std::move(image));
}
#endif

void release_free_memory()
{
#ifdef __GLIBC__
    malloc_trim(0);
#endif
}

const preview_frame* preview_cache::find(const QString& path)
{
    const auto* item = entries_.object(path);
    if (item && !(image_version::read(path) == item->version))
    {
        entries_.remove(path);
        return nullptr;
    }
    return item;
}

void preview_cache::insert_decoded(const preview_frame& frame)
{
    const auto& pixmap = frame.pixmap;
    if (pixmap.isNull()) { return; }
    const qint64 stride = (qint64{pixmap.width()} * pixmap.depth() + 31) / 32 * 4;
    const qint64 bytes = stride * pixmap.height() + sizeof(cached_frame) +
                         (qint64{frame.path.size()} + frame.status.size()) * sizeof(QChar);
    if (bytes <= entries_.maxCost()) { entries_.insert(frame.path, new cached_frame{frame}, bytes); }
}

void preview_cache::make_room(qsizetype bytes)
{
    const auto capacity = entries_.maxCost();
    entries_.setMaxCost(qMax<qsizetype>(0, capacity - bytes));
    entries_.setMaxCost(capacity);
}

bool preview_cache::keep_only(const QString& path, qsizetype budget)
{
    const auto before = entries_.totalCost();
    std::unique_ptr<cached_frame> frame(entries_.take(path));
    const auto cost = before - entries_.totalCost();
    entries_.clear();
    return frame && cost <= budget && entries_.insert(path, frame.release(), cost);
}

QSize reduced_jpeg_size(QSize original, QSizeF required)
{
    for (int divisor : {8, 4, 2})
    {
        const QSize scaled(original.width() / divisor, original.height() / divisor);
        if (!scaled.isEmpty() && scaled.width() >= required.width() && scaled.height() >= required.height()) { return scaled; }
    }
    return original;
}

bool fits_decode_budget(QImageReader& reader, QSize size)
{
    const auto format = reader.format();
    const bool gif = format == "gif";
    if (format == "pdf" && (size.width() > 65535 || size.height() > 65535)) { return false; }
    if (pixels(size) > kMaxPixels)
    {
        if (format != "jpeg" && format != "jpg" && format != "jfif") { return false; }
        if (!reader.supportsOption(QImageIOHandler::ScaledSize)) { return false; }
        if (pixels(size) <= kQtImageReaderAllocMB * 1024LL * 1024 / 4) { return true; }
    }
    else if (!gif)
    {
        return true;
    }

    auto* device = reader.device();
    if (!device) { return false; }
    const auto position = device->pos();
    if (!device->seek(0)) { return false; }
    const bool allowed = gif ? !oversized_gif(device->peek(10)) : is_streaming_jpeg(*device);
    return device->seek(position) && allowed;
}

namespace
{
// 与 QImageReader 自动校正一致：先镜像，再顺时针旋转。
QTransform tile_transform(QImageIOHandler::Transformations native)
{
    const auto mirrored = QTransform::fromScale(native.testFlag(QImageIOHandler::TransformationMirror) ? -1 : 1,
                                                native.testFlag(QImageIOHandler::TransformationFlip) ? -1 : 1);
    return native.testFlag(QImageIOHandler::TransformationRotate90) ? mirrored * QTransform().rotate(90) : mirrored;
}

bool supports_tiles(QFile& file, const QByteArray& format, QSize size)
{
    if (format != "jpeg" || pixels(size) <= kMinTiledPixels) { return false; }
    const auto position = file.pos();
    const bool supported = file.seek(0) && jpeg_region_reader::supports(file, size);
    return file.seek(position) && supported;
}
}

namespace
{
std::pair<QImage, QString> decode_image(image_file& file, qsizetype prefetch_budget, QSize viewport, QSize overview,
                                        preview_result& result, image_pipeline* pipeline)
{
    const auto version = result.version;
    if (!file.open(QIODevice::ReadOnly)) { return {{}, file.exists() ? file.errorString() : "文件不存在，可能已被移动或删除"}; }
    if (prefetch_budget && file.size() > prefetch_budget) { return {}; }
    const auto header = file.peek(10);
    if (prefetch_budget && (header.startsWith("P7") || header.startsWith("\x1f\x8b"))) { return {}; }
    if (header.startsWith("P7\n") || header.startsWith("P7\r\n")) { return read_pam(file); }

    QBuffer svg;
    QImageReader reader(&file);
    if (header.startsWith("\x1f\x8b"))
    {
        if (file.size() > kDocumentLimit) { return {{}, kTooLarge}; }
        const auto error = inflate_svg(file, svg.buffer());
        if (!error.isEmpty()) { return {{}, error}; }
        svg.open(QIODevice::ReadOnly);
        reader.setDevice(&svg);
        reader.setFormat("svg");
        reader.setAutoDetectImageFormat(false);
    }
    const auto format = reader.format();
    if (prefetch_budget && format != "jpeg" && format != "png" && format != "webp" && format != "bmp") { return {}; }
    if (is_document(format) && file.size() > kDocumentLimit) { return {{}, kTooLarge}; }
    reader.setAutoTransform(true);
    const QSize size = reader.size();
    if (!size.isValid() && reader.error() != QImageReader::UnknownError) { return {{}, reader.errorString()}; }
    if (!fits_decode_budget(reader, size)) { return {{}, kTooLarge}; }
    if (file.cancelled()) { return {}; }
    const bool animated = (prefetch_budget || result.mode == preview_result::playback::detect) &&
                          !is_document(format) && reader.supportsAnimation() && reader.imageCount() != 1;
    if (animated && prefetch_budget) { return {}; }
    const auto orientation = pipeline ? pipeline->inspect(reader, file.fileName(), version).orientation : read_orientation(reader, file.fileName());
    if (pipeline)
    {
        result.format = format;
        result.source_size = orientation.swaps_axes ? size.transposed() : size;
        result.metadata = read_capture_info(file.fileName());
        result.metadata.fill_missing(reader);
    }
    if (animated)
    {
        result.mode = preview_result::playback::animated;
        result.original_size = orientation.swaps_axes ? size.transposed() : size;
        return {};
    }
    QSize decoded_size = size;
    if (!overview.isEmpty() && supports_tiles(file, format, size))
    {
        viewport = overview;
        result.tile_source = jpeg_tile_source{tile_transform(reader.transformation())};
    }
    if (!viewport.isEmpty() && format == "jpeg" && pixels(size) >= kMinPreviewPixels &&
        (result.tile_source || pixels(size) <= kMaxPixels))
    {
        if (orientation.swaps_axes) { viewport.transpose(); }
        decoded_size = reduced_jpeg_size(size, QSizeF(size).scaled(viewport, Qt::KeepAspectRatio));
        if (decoded_size != size)
        {
            result.original_size = orientation.swaps_axes ? size.transposed() : size;
            reader.setScaledSize(decoded_size);
        }
    }
    if (prefetch_budget && (size.isEmpty() || pixels(decoded_size) > prefetch_budget / 4 ||
                            (pixels(decoded_size) > prefetch_budget / 8 && QImage::toPixelFormat(reader.imageFormat()).bitsPerPixel() >= 64)))
    {
        return {};
    }
    auto purpose = image_pipeline::purpose::preview;
    if (prefetch_budget && format == "jpeg")
    {
        const auto position = file.pos();
        if (!file.seek(0)) { return {}; }
        const auto layout = read_jpeg_layout(file);
        if (!file.seek(position)) { return {}; }
        // 缩小输出不会减少渐进扫描需要保留的整幅系数。
        if (!layout.sequential && layout.coefficient_bytes(size) > prefetch_budget - pixels(decoded_size) * 4)
        {
            // 分段读取只保留当前行的系数。超出整图预算时只接受可继续放大的 1/8 底图。
            if (!pipeline || overview.isEmpty() || !layout.spectral_scan ||
                !image_pipeline::can_prepare(size, version.bytes) ||
                decoded_size != QSize(size.width() / 8, size.height() / 8)) { return {}; }
            purpose = image_pipeline::purpose::overview_only;
        }
    }
    if (pixels(decoded_size) > kMaxPixels)
    {
        for (int numerator = 7; numerator >= 1; --numerator)
        {
            const QSize scaled((size.width() * numerator + 7) / 8, (size.height() * numerator + 7) / 8);
            if (pixels(scaled) <= kMaxPixels)
            {
                reader.setScaledSize(scaled);
                break;
            }
        }
    }
    if (file.cancelled()) { return {}; }
    int spectral_scan = 0;
    QImage image = pipeline ? pipeline->read_pixels(reader, file, version, purpose, &spectral_scan) : reader.read();
    if (file.cancelled()) { return {}; }
    if (image.isNull())
    {
        const auto error = reader.errorString();
        return {{}, QString("无法读取图片数据：%1").arg(error.isEmpty() ? kCorrupt : error)};
    }
    if (pixels(image.size()) > kMaxPixels || image.sizeInBytes() > kMaxPixels * 4) { return {{}, kTooLarge}; }
    if (prefetch_budget && image.sizeInBytes() > prefetch_budget) { return {}; }
#ifdef IMAGEVIEWER_JPEG_BANDS
    if (pipeline && spectral_scan && !overview.isEmpty() && decoded_size != size)
    {
        result.tile_source = jpeg_tile_source{{}, spectral_scan, pipeline->spectral.scan_ends(file.fileName(), version)};
    }
#endif
    return {image.transformed(orientation.correction), {}};
}
}

void preview_result::decode(QSize viewport, qsizetype budget, const std::function<bool()>& cancelled, QSize overview, image_pipeline* pipeline)
{
    image_file file(source.filePath(), cancelled);
    if (file.cancelled()) { return; }
    std::tie(image, error) = decode_image(file, budget, viewport, overview, *this, pipeline);
    if (file.cancelled())
    {
        image = {};
        error.clear();
    }
    if (original_size.isEmpty()) { original_size = image.size(); }
}

std::pair<QImage, QString> load_image_file(const QString& path, qsizetype prefetch_budget, const std::function<bool()>& cancelled)
{
    preview_result result(path);
    result.decode({}, prefetch_budget, cancelled);
    return {std::move(result.image), std::move(result.error)};
}
