#include "jpeg_rows.h"
#include <QColorSpace>
#include <algorithm>
#include <cstring>
#include <utility>

namespace
{
constexpr qsizetype kRowBudget = 4 * 1024 * 1024;

bool copy_rows(QImage& dest, int to, const QImage& source, int from, int count)
{
    if (count <= 0 || to < 0 || from < 0 || count > dest.height() - to || count > source.height() - from ||
        source.width() != dest.width() || source.format() != dest.format()) { return false; }
    if (!to) { dest.setColorSpace(source.colorSpace()); }
    std::memcpy(dest.scanLine(to), source.constScanLine(from), count * dest.bytesPerLine());
    return true;
}
}

void jpeg_rows::clear()
{
    QMutexLocker lock(&mutex_);
    ++generation_;
    bands_.clear();
    ranges_.clear();
    bytes_ = 0;
}

qsizetype jpeg_rows::bytes() const
{
    QMutexLocker lock(&mutex_);
    return bytes_;
}

QImage jpeg_rows::read(const load_task& task, image_version version, const std::function<QImage(const load_task&)>& decode)
{
    const auto clip = task.clip;
    const auto size = task.original_size;
    if (version.bytes < 0 || size.height() > 65535 || size.width() > 65535) { return decode(task); }
    const int end = clip.bottom() + 1;
    if (clip.isEmpty() || task.target_size.isEmpty() || clip.width() != size.width() ||
        !QRect(QPoint(), size).contains(clip) || clip.top() % 16 || (end != size.height() && end % 16))
    {
        return decode(task);
    }
    const int divisor = jpeg_divisor(size.width(), task.target_size.width());
    const auto reduced = [divisor](int n) { return (n - 1) / divisor + 1; };
    const int width = reduced(size.width());
    const int height = reduced(clip.height());
    if (qint64(width) * height > kRowBudget / 4) { return decode(task); }

    QList<band> hits;
    QMutexLocker lock(&mutex_);
    const auto generation = generation_;
    for (const auto& b : std::as_const(bands_))
    {
        if (b.divisor == divisor && b.size == size && b.version == version &&
            b.path == task.path && b.clip.intersects(clip)) { hits.append(b); }
    }
    lock.unlock();

    const auto missing = [&](int top, int bottom)
    {
        auto part = task;
        part.clip = {0, top, size.width(), bottom - top};
        auto pixels = decode(part);
        if (pixels.size() != QSize(width, reduced(bottom - top)) || pixels.format() != QImage::Format_RGB32)
        {
            return QImage{};
        }
        QMutexLocker guard(&mutex_);
        if (generation == generation_)
        {
            bytes_ += pixels.sizeInBytes();
            bands_.append({task.path, version, size, divisor, part.clip, pixels});
            while (bytes_ > kRowBudget || bands_.size() > 32) { bytes_ -= bands_.takeFirst().pixels.sizeInBytes(); }
        }
        return pixels;
    };
    if (hits.isEmpty()) { return missing(clip.top(), end); }
    std::sort(hits.begin(), hits.end(), [](const band& a, const band& b) { return a.clip.top() < b.clip.top(); });
    QImage result(width, height, QImage::Format_RGB32);
    if (result.isNull()) { return {}; }
    int cursor = clip.top();
    const auto append = [&](const QImage& pixels, int origin, int until)
    {
        if (!copy_rows(result, (cursor - clip.top()) / divisor, pixels, (cursor - origin) / divisor,
                       reduced(until - cursor))) { return false; }
        cursor = until;
        return true;
    };
    for (const auto& b : std::as_const(hits))
    {
        if (b.clip.bottom() < cursor) { continue; }
        const int top = b.clip.top();
        if (cursor < top && !append(missing(cursor, top), cursor, top)) { return {}; }
        if (!append(b.pixels, top, std::min(end, b.clip.bottom() + 1))) { return {}; }
        if (cursor == end) { break; }
    }
    if (cursor < end && !append(missing(cursor, end), cursor, end)) { return {}; }
    return result;
}

void jpeg_rows::remember_thumbnail(const load_task& task, image_version version, const QString& key)
{
    QMutexLocker lock(&mutex_);
    auto* ranges = ranges_.object(task.path);
    if (!ranges)
    {
        ranges = new QList<thumbnail>;
        ranges_.insert(task.path, ranges);
    }
    ranges->removeIf([&](const auto& b) { return b.key == key || !(b.version == version); });
    ranges->append({version, key, task.original_size, task.target_size, task.clip});
    if (ranges->size() > 24) { ranges->removeFirst(); }
}

QImage jpeg_rows::compose(const load_task& task, image_version version, QImage (*read_thumbnail)(const QString&, const QSize&))
{
    if (task.original_size.isEmpty() || task.clip.isEmpty() || task.target_size.isEmpty() ||
        !QRect(QPoint(), task.original_size).contains(task.clip)) { return {}; }
    QMutexLocker lock(&mutex_);
    const auto* known = ranges_.object(task.path);
    if (!known) { return {}; }
    const auto ranges = *known;
    lock.unlock();

    const int width = task.target_size.width();
    const int divisor = jpeg_divisor(task.original_size.width(), width);
    const int height = task.clip.height() / divisor;
    if (height <= 0 || qint64(width) * height > kRowBudget / 4) { return {}; }
    QList<thumbnail> parts;
    int cursor = task.clip.top();
    while (cursor <= task.clip.bottom())
    {
        const thumbnail* best = nullptr;
        for (const auto& b : ranges)
        {
            if (b.version == version && b.original == task.original_size && b.target == task.target_size &&
                b.clip.top() <= cursor && b.clip.bottom() >= cursor &&
                (!best || best->clip.bottom() < b.clip.bottom())) { best = &b; }
        }
        if (!best || best->clip == task.clip) { return {}; }
        parts.append(*best);
        cursor = best->clip.bottom() + 1;
    }

    QImage image(width, height, QImage::Format_RGB32);
    if (image.isNull()) { return {}; }
    cursor = task.clip.top();
    for (const auto& part : std::as_const(parts))
    {
        const QSize expected(width, part.clip.height() / divisor);
        const auto pixels = read_thumbnail(part.key, expected);
        const auto next = std::min(task.clip.bottom(), part.clip.bottom()) + 1;
        if (pixels.size() != expected || !copy_rows(image, (cursor - task.clip.top()) / divisor, pixels,
                                                   (cursor - part.clip.top()) / divisor, (next - cursor) / divisor))
        {
            return {};
        }
        cursor = next;
    }
    return image;
}
