#include "jpeg_tiles_item.h"

#include <algorithm>
#include <cstring>
#include <utility>
#include <QPainter>
#include <QStyleOptionGraphicsItem>
#include <QtConcurrent>
#include "image_workers.h"
#include "jpeg_region_reader.h"
#include "image_decode.h"
#ifdef IMAGEVIEWER_JPEG_BANDS
#include "jpeg_spectral.h"
#endif
#ifdef Q_OS_LINUX
#include "discard_pages.h"
#endif

namespace
{
constexpr int kTileSize = 512;
constexpr int kSkipRows = 1024;
// 向上拖动每次都要从头跳行，一趟多解码一段，减少重来的次数。
constexpr qsizetype kBacktrackBytes = 16 * 1024 * 1024;
constexpr qsizetype kTileCacheBytes = 48 * 1024 * 1024;
constexpr qsizetype kMaxJoinedBytes = 64 * 1024 * 1024;

int distance(const QRect& area, QPoint tile)
{
    const int x = std::max({area.left() - tile.x(), tile.x() - area.right(), 0});
    const int y = std::max({area.top() - tile.y(), tile.y() - area.bottom(), 0});
    return x + y;
}
}

#ifdef IMAGEVIEWER_JPEG_BANDS
struct jpeg_tiles_item::spectral_tiles
{
    QSize original;
    int first_scan;
    jpeg_spectral_cache cache;

    spectral_tiles(QSize size, const QString& path, image_version version, const jpeg_tile_source& source)
        : original(size), first_scan(source.spectral_scan), cache(path, version, source.scan_ends) {}

    decode_result decode(const decode_request& request)
    {
        decode_result result;
        result.divisor = request.divisor;
        image_file file(request.path, [&]() { return request.stopped->load(); });
        if (!file.open(QIODevice::ReadOnly)) { return result; }
        const int divisor = request.divisor;
        const QSize target(original.width() / divisor, original.height() / divisor);
        const layer source{divisor, request.raw_size, {}};
        // 逐排推进同一次扫描，整宽的中间像素最多只保留一排。
        for (int y = request.tiles.top(); y <= request.tiles.bottom(); ++y)
        {
            const int top = y * kTileSize * divisor;
            const QRect clip(0, top, original.width(), std::min(original.height() - top, kTileSize * divisor));
            const load_task task{0, request.path, target, 0, original, clip};
            const auto rows = cache.read(file, task, request.version, first_scan);
            if (*request.stopped)
            {
                result.status = decode_status::done;
                return result;
            }
            for (int x = request.tiles.left(); x <= request.tiles.right(); ++x)
            {
                const QPoint key(x, y);
                if (request.present.contains(key)) { continue; }
                const auto area = tile_rect(source, key).translated(0, -y * kTileSize);
                if (!rows.rect().contains(area)) { return result; }
                auto tile = rows.copy(area);
                if (tile.isNull()) { return result; }
                result.tiles.insert(key, std::move(tile));
            }
        }
        result.status = decode_status::done;
        return result;
    }
};
#endif

jpeg_tiles_item::jpeg_tiles_item(QString path, image_version version, QSize original_size, const jpeg_tile_source& source)
    : path_(std::move(path)), version_(version), original_size_(original_size), correction_(source.correction)
{
#ifdef IMAGEVIEWER_JPEG_BANDS
    if (source.spectral_scan) { spectral_ = std::make_shared<spectral_tiles>(original_size, path_, version_, source); }
#endif
    setFlag(ItemUsesExtendedStyleOption);
    connect(&watcher_, &QFutureWatcherBase::finished, this, &jpeg_tiles_item::finish_decode);
}

jpeg_tiles_item::~jpeg_tiles_item()
{
    stop_decoding();
    discard(current_);
    discard(previous_);
}

// 工作线程的堆会留住已释放的图块，独占时直接归还其中的整页。
void jpeg_tiles_item::discard(QImage tile)
{
#ifdef Q_OS_LINUX
    if (tile.isDetached()) { discard_pages(tile.bits(), tile.sizeInBytes()); }
#else
    Q_UNUSED(tile)
#endif
}

void jpeg_tiles_item::discard(layer& source)
{
    for (const auto& key : source.tiles.keys()) { discard(source.tiles.take(key)); }
}

QRect jpeg_tiles_item::tile_rect(const layer& source, QPoint tile)
{
    return QRect(tile * kTileSize, QSize(kTileSize, kTileSize)) & QRect(QPoint(), source.raw_size);
}

QSize jpeg_tiles_item::layer_size(const layer& source) const
{
    return correction_.m11() == 0 ? source.raw_size.transposed() : source.raw_size;
}

QTransform jpeg_tiles_item::to_oriented(const layer& source) const
{
    return QImage::trueMatrix(correction_, source.raw_size.width(), source.raw_size.height());
}

QRect jpeg_tiles_item::covering_tiles(const layer& source, const QRectF& area) const
{
    const QSizeF size = layer_size(source);
    const auto scale = QTransform::fromScale(size.width() / original_size_.width(), size.height() / original_size_.height());
    // 多取一个像素，缩放绘制的边缘才有完整的采样来源。
    const auto oriented = scale.mapRect(area & boundingRect()).toAlignedRect().adjusted(-1, -1, 1, 1);
    const auto raw = to_oriented(source).inverted().mapRect(oriented) & QRect(QPoint(), source.raw_size);
    if (raw.isEmpty()) { return {}; }
    return {QPoint(raw.left() / kTileSize, raw.top() / kTileSize),
            QPoint(raw.right() / kTileSize, raw.bottom() / kTileSize)};
}

qsizetype jpeg_tiles_item::area_bytes(const layer& source, const QRect& tiles)
{
    const auto area = tile_rect(source, tiles.topLeft()) | tile_rect(source, tiles.bottomRight());
    return tiles.isEmpty() ? 0 : qsizetype{area.width()} * area.height() * 4;
}

qsizetype jpeg_tiles_item::layer_bytes(const layer& source)
{
    qsizetype bytes = 0;
    for (const auto& tile : source.tiles) { bytes += tile.sizeInBytes(); }
    return bytes;
}

void jpeg_tiles_item::stop_decoding()
{
    if (stopped_) { *stopped_ = true; }
}

void jpeg_tiles_item::pause()
{
    paused_ = true;
    stop_decoding();
}

void jpeg_tiles_item::switch_layer(int divisor)
{
    stop_decoding();
    const bool complete = is_complete();
    discard(complete ? previous_ : current_);
    if (complete)
    {
        previous_ = std::move(current_);
        for (const auto& key : previous_.tiles.keys())
        {
            if (!visible_tiles_.contains(key)) { discard(previous_.tiles.take(key)); }
        }
    }
    const auto raw = correction_.m11() == 0 ? original_size_.transposed() : original_size_;
    current_ = {divisor, jpeg_region_reader::scaled_size(raw, divisor), {}};
    reader_.reset();
    update();
}

// 前后各预备一屏，拖动时直接使用；窗口很大时少预备，避免超出缓存后反复解码。
QRect jpeg_tiles_item::prefetch_tiles(const QRectF& visible) const
{
    for (const qreal screens : {1.0, 0.5})
    {
        const qreal x = visible.width() * screens / 2;
        const qreal y = visible.height() * screens;
        const auto tiles = covering_tiles(current_, visible.adjusted(-x, -y, x, y));
        if (area_bytes(current_, tiles) <= kTileCacheBytes) { return tiles; }
    }
    return visible_tiles_;
}

bool jpeg_tiles_item::show_region(const QRectF& visible, int divisor)
{
    if (current_.divisor != divisor) { switch_layer(divisor); }
    visible_tiles_ = covering_tiles(current_, visible);
    if (area_bytes(current_, visible_tiles_) > kMaxTileBytes)
    {
        pause();
        return false;
    }
    paused_ = false;
    wanted_tiles_ = prefetch_tiles(visible);
    if (layer_bytes(previous_) + std::max(kTileCacheBytes, area_bytes(current_, wanted_tiles_)) > kMaxTileBytes) { discard(previous_); }
    const bool useful = decoding_tiles_.intersects(visible_tiles_) || (decoding_tiles_.intersects(wanted_tiles_) && is_complete());
    if (!useful) { stop_decoding(); }
    evict_distant(0);
    load_missing();
    return true;
}

bool jpeg_tiles_item::is_complete() const
{
    return !visible_tiles_.isEmpty() && next_tiles(visible_tiles_).isEmpty();
}

qsizetype jpeg_tiles_item::tile_bytes() const { return layer_bytes(current_) + layer_bytes(previous_); }

QRect jpeg_tiles_item::next_tiles(const QRect& area) const
{
    const auto missing = [this, &area](int y)
    {
        for (int x = area.left(); x <= area.right(); ++x)
        {
            if (!current_.tiles.contains({x, y})) { return true; }
        }
        return false;
    };
    const auto find = [&area, &missing](int from)
    {
        for (int y = std::max(from, area.top()); y <= area.bottom(); ++y)
        {
            if (missing(y)) { return y; }
        }
        return -1;
    };
    // 解码只能前进，先取当前位置之后的行，没有再从头开始。
    int first = reader_ ? find((reader_->row() + kTileSize - 1) / kTileSize) : -1;
    if (first < 0) { first = find(area.top()); }
    if (first < 0) { return {}; }
    int last = first;
    while (last < area.bottom() && missing(last + 1)) { ++last; }
    return {QPoint(area.left(), first), QPoint(area.right(), last)};
}

int jpeg_tiles_item::rows_above(int row) const
{
    if (!reader_ || reader_->row() <= row * kTileSize || wanted_tiles_.isEmpty()) { return 0; }
    const auto spare = std::min(kBacktrackBytes, kTileCacheBytes - area_bytes(current_, wanted_tiles_));
    const auto row_bytes = area_bytes(current_, {wanted_tiles_.left(), 0, wanted_tiles_.width(), 1});
    return spare > 0 ? static_cast<int>(std::min<qsizetype>(row, spare / row_bytes)) : 0;
}

void jpeg_tiles_item::load_missing()
{
    if (watcher_.isRunning() || stopped_ || paused_) { return; }
    decoding_tiles_ = next_tiles(visible_tiles_);
    if (decoding_tiles_.isEmpty())
    {
        if (!previous_.tiles.isEmpty())
        {
            discard(previous_);
            update();
        }
        decoding_tiles_ = next_tiles(wanted_tiles_);
    }
    else
    {
        // 渐进扫描不能回退，第一次读取时一并保留视口上方的行。
        if (spectral_) { decoding_tiles_ = wanted_tiles_; }
        // 图块按整排解码，顺路带上左右预备列。
        decoding_tiles_.setLeft(wanted_tiles_.left());
        decoding_tiles_.setRight(wanted_tiles_.right());
    }
    if (decoding_tiles_.isEmpty()) { return; }
    // 向上预取和回拖都要从头跳行，一次多解几行，下一帧可以复用。
    if (decoding_tiles_.top() <= visible_tiles_.bottom())
    {
        decoding_tiles_.setTop(decoding_tiles_.top() - rows_above(decoding_tiles_.top()));
    }
    evict_distant(area_bytes(current_, decoding_tiles_));
    stopped_ = std::make_shared<std::atomic<bool>>(false);
    const decode_request request{path_, version_, correction_, current_.divisor, current_.raw_size, decoding_tiles_,
                                 current_.tiles.keys(), stopped_, spectral_};
    watcher_.setFuture(QtConcurrent::run(image_workers(), &jpeg_tiles_item::decode, request, std::exchange(reader_, nullptr)));
}

jpeg_tiles_item::decode_result jpeg_tiles_item::decode(const decode_request& request, std::shared_ptr<jpeg_region_reader> reader)
{
    decode_result result;
    result.divisor = request.divisor;
    if (!(image_version::read(request.path) == request.version))
    {
        result.status = decode_status::source_changed;
        return result;
    }
#ifdef IMAGEVIEWER_JPEG_BANDS
    if (request.spectral) { return request.spectral->decode(request); }
#endif
    const int start = request.tiles.top() * kTileSize;
    if (!reader || reader->row() > start)
    {
        auto data = reader ? reader->compressed_data()
                           : jpeg_region_reader::load(request.path, request.version.bytes, *request.stopped);
        reader.reset();
        if (*request.stopped)
        {
            result.status = decode_status::done;
            return result;
        }
        if (data.isEmpty()) { return result; }
        reader = std::make_shared<jpeg_region_reader>(std::move(data), request.divisor);
        if (!reader->is_valid() || reader->size() != request.raw_size) { return result; }
    }
    while (reader->row() < start && !*request.stopped)
    {
        if (!reader->skip(std::min(kSkipRows, start - reader->row()))) { return result; }
    }
    const layer target{request.divisor, request.raw_size, {}};
    for (int y = request.tiles.top(); y <= request.tiles.bottom() && !*request.stopped; ++y)
    {
        QList<QPoint> keys;
        QList<QImage> tiles;
        QList<int> lefts;
        for (int x = request.tiles.left(); x <= request.tiles.right(); ++x)
        {
            if (request.present.contains(QPoint(x, y))) { continue; }
            const auto rect = tile_rect(target, {x, y});
            keys.append({x, y});
            tiles.append(QImage(rect.size(), QImage::Format_RGB32));
            lefts.append(rect.left());
            if (tiles.last().isNull()) { return result; }
        }
        if (tiles.isEmpty())
        {
            if (!reader->skip(tile_rect(target, {0, y}).height())) { return result; }
            continue;
        }
        if (!reader->read(tiles, lefts)) { return result; }
        for (qsizetype i = 0; i < keys.size(); ++i) { result.tiles.insert(keys[i], tiles[i].transformed(request.correction)); }
    }
    result.status = decode_status::done;
    result.reader = std::move(reader);
    return result;
}

void jpeg_tiles_item::finish_decode()
{
    stopped_.reset();
    decoding_tiles_ = {};
    auto result = watcher_.future().takeResult();
    if (!(image_version::read(path_) == version_)) { result.status = decode_status::source_changed; }
    if (result.status != decode_status::done)
    {
        paused_ = true;
        if (result.status == decode_status::source_changed) { emit source_changed(); }
        else { emit decode_failed(); }
        return;
    }
    // 换档前启动的解码结果不再适用。
    if ((result.reader || !result.tiles.isEmpty()) && result.divisor == current_.divisor)
    {
        reader_ = std::move(result.reader);
        current_.tiles.insert(result.tiles);
        evict_distant(0);
        update();
    }
    load_missing();
}

void jpeg_tiles_item::evict_distant(qsizetype reserved)
{
    qsizetype bytes = layer_bytes(current_) + reserved;
    if (bytes <= kTileCacheBytes) { return; }
    auto keys = current_.tiles.keys();
    std::sort(keys.begin(), keys.end(), [this](QPoint a, QPoint b) { return distance(visible_tiles_, a) > distance(visible_tiles_, b); });
    for (const auto& key : std::as_const(keys))
    {
        if (bytes <= kTileCacheBytes) { break; }
        if (wanted_tiles_.contains(key)) { continue; }
        auto tile = current_.tiles.take(key);
        bytes -= tile.sizeInBytes();
        discard(std::move(tile));
    }
}

void jpeg_tiles_item::paint(QPainter* painter, const QStyleOptionGraphicsItem* option, QWidget*)
{
    paint_layer(painter, previous_, option->exposedRect);
    paint_layer(painter, current_, option->exposedRect);
}

void jpeg_tiles_item::paint_layer(QPainter* painter, const layer& source, const QRectF& exposed) const
{
    if (source.tiles.isEmpty()) { return; }
    const auto area = covering_tiles(source, exposed & boundingRect());
    const QSizeF size = layer_size(source);
    const auto matrix = to_oriented(source);
    painter->save();
    painter->scale(original_size_.width() / size.width(), original_size_.height() / size.height());
    // 与整图显示一致：原图用最近邻，缩小档位平滑缩放。
    painter->setRenderHint(QPainter::SmoothPixmapTransform, source.divisor != 1);
    QList<std::pair<QPoint, QImage>> parts;
    for (int y = area.top(); y <= area.bottom(); ++y)
    {
        for (int x = area.left(); x <= area.right(); ++x)
        {
            const auto tile = source.tiles.constFind({x, y});
            if (tile != source.tiles.cend()) { parts.append({matrix.mapRect(tile_rect(source, {x, y})).topLeft(), *tile}); }
        }
    }
    const bool complete = !area.isEmpty() && parts.size() == qsizetype{area.width()} * area.height();
    const auto needed = QTransform::fromScale(size.width() / original_size_.width(), size.height() / original_size_.height())
                            .mapRect(exposed & boundingRect()).toAlignedRect().adjusted(-1, -1, 1, 1) & QRect(QPoint(), layer_size(source));
    // 设备变换含屏幕缩放；没有缩放时逐块绘制即可。
    QImage joined;
    if (complete && painter->deviceTransform().type() > QTransform::TxTranslate &&
        qint64{needed.width()} * needed.height() * 4 <= kMaxJoinedBytes)
    {
        // 缩放绘制先拼合所需像素，避免图块边缘各自插值产生接缝。
        joined = QImage(needed.size(), QImage::Format_RGB32);
    }
    if (joined.isNull())
    {
        for (const auto& [position, image] : std::as_const(parts)) { painter->drawImage(position, image); }
        painter->restore();
        return;
    }
    for (const auto& [position, image] : std::as_const(parts))
    {
        const auto overlap = QRect(position, image.size()) & needed;
        for (int y = overlap.top(); y <= overlap.bottom(); ++y)
        {
            std::memcpy(joined.scanLine(y - needed.top()) + size_t(overlap.left() - needed.left()) * 4,
                        image.constScanLine(y - position.y()) + size_t(overlap.left() - position.x()) * 4, size_t(overlap.width()) * 4);
        }
    }
    painter->drawImage(needed.topLeft(), joined);
    painter->restore();
}
