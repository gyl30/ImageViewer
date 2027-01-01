#include "jpeg_spectral.h"
#include "jpeg_scan.h"
#include "image_decode.h"
#include <QColorSpace>
#include <QScopeGuard>
#include <QtEndian>
#include <algorithm>
#include <array>
#include <atomic>
#include <cerrno>
#include <chrono>
#include <csetjmp>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <future>
#include <memory>
#ifdef Q_OS_UNIX
#include <unistd.h>
#endif
#include <jpeglib.h>
#include <jerror.h>

namespace
{
constexpr int kHeaderLimit = 64 * 1024;
constexpr int kMaxScans = 7;

struct block_rows
{
    JDIMENSION width = 0, count = 0;
    JBLOCKARRAY data = nullptr;
};

struct scan_input
{
    int fd;
    std::atomic_bool stop{false};
};

struct scan
{
    jpeg_decompress_struct info{};
    jpeg_error_mgr errors{};
    jpeg_source_mgr source{};
    std::array<JOCTET, 16384> buffer;
    qint64 position = 0, end = 0;
    image_file* file = nullptr;
    jmp_buf failure{};
    std::array<block_rows, 3>* rows = nullptr;
    int component = 0;
    const scan_input* parallel = nullptr;
    JBLOCKARRAY scratch = nullptr;

    ~scan() { jpeg_destroy_decompress(&info); }

    [[noreturn]] static void fail(j_common_ptr c) { longjmp(static_cast<scan*>(c->client_data)->failure, 1); }

    static boolean fill(j_decompress_ptr c)
    {
        auto& s = *static_cast<scan*>(c->client_data);
        if (s.position >= s.end) { fail(reinterpret_cast<j_common_ptr>(c)); }
        const auto size = std::min<qint64>(s.buffer.size(), s.end - s.position);
        qint64 n;
#ifdef Q_OS_UNIX
        if (s.parallel)
        {
            // 共享文件描述符，不移动 QFile 的游标。
            do { n = ::pread(s.parallel->fd, s.buffer.data(), size, s.position); } while (n < 0 && errno == EINTR);
        }
        else
#endif
        {
            if (!s.file || s.file->cancelled() || !s.file->seek(s.position)) { fail(reinterpret_cast<j_common_ptr>(c)); }
            n = s.file->read(reinterpret_cast<char*>(s.buffer.data()), size);
        }
        if (n <= 0) { fail(reinterpret_cast<j_common_ptr>(c)); }
        s.position += n;
        s.source.next_input_byte = s.buffer.data();
        s.source.bytes_in_buffer = n;
        return TRUE;
    }

    // 每次扫描都只推进到输出位置前两行 MCU。DC 先清零，AC 按频段补入同一组块。
    static jvirt_barray_ptr allocate(j_common_ptr c, int pool, boolean, JDIMENSION width, JDIMENSION, JDIMENSION access)
    {
        auto& s = *static_cast<scan*>(c->client_data);
        if (s.component >= 3 || !access || !width || width > 256) { fail(c); }
        const auto factor = JDIMENSION(s.info.comp_info[s.component].v_samp_factor);
        if (factor < 1 || factor > 2 || access > 6 * factor) { fail(c); }
        auto& r = (*s.rows)[s.component++];
        if (!r.data)
        {
            r.width = width;
            r.count = 6 * factor;
            r.data = c->mem->alloc_barray(c, pool, width, r.count);
        }
        if (r.width != width || r.count != 6 * factor) { fail(c); }
        return reinterpret_cast<jvirt_barray_ptr>(&r);
    }

    static JBLOCKARRAY access(j_common_ptr c, jvirt_barray_ptr ptr, JDIMENSION start, JDIMENSION count, boolean write)
    {
        auto& r = *reinterpret_cast<block_rows*>(ptr);
        auto& s = *static_cast<scan*>(c->client_data);
        if (s.parallel)
        {
            // 跳过的 AC 系数不会参与输出。每次扫描只能写自己的临时块。
            if (!write || count > 2) { fail(c); }
            return s.scratch;
        }
        const auto offset = start % r.count;
        if (count > r.count - offset) { fail(c); }
        if (write && s.info.Ss == 0)
        {
            for (JDIMENSION i = 0; i < count; ++i) { std::memset(r.data[offset + i], 0, r.width * sizeof(JBLOCK)); }
        }
        return r.data + offset;
    }

    bool open(const QByteArray& header, QSize size, int divisor, bool dc, std::array<int, 3>& next)
    {
        info.err = jpeg_std_error(&errors);
        info.client_data = this;
        errors.error_exit = fail;
        errors.emit_message = [](j_common_ptr c, int level)
        {
            // 单独交给 libjpeg 的 AC 扫描看不到 DC。跨扫描的完整性由 next 校验。
            if (level < 0 && !(c->err->msg_code == JWRN_BOGUS_PROGRESSION && static_cast<scan*>(c->client_data)->info.Ss > 0))
            {
                fail(c);
            }
        };
        if (setjmp(failure)) { return false; }
        jpeg_create_decompress(&info);
        if (dc) { jpeg_save_markers(&info, JPEG_APP0 + 2, 0xffff); }
        jpeg_mem_src(&info, reinterpret_cast<const uchar*>(header.constData()), header.size());
        if (jpeg_read_header(&info, TRUE) != JPEG_HEADER_OK || info.src->bytes_in_buffer || !info.progressive_mode ||
            info.arith_code || info.data_precision != 8 || info.num_components != 3 ||
            info.image_width != JDIMENSION(size.width()) || info.image_height != JDIMENSION(size.height()) ||
            info.Ah || info.Al || info.Ss > info.Se || info.Se >= 64) { return false; }
        if (dc)
        {
            if (info.comps_in_scan != 3 || info.Ss || info.Se) { return false; }
        }
        else
        {
            if (info.comps_in_scan != 1 || !info.Ss) { return false; }
            auto& first = next[info.cur_comp_info[0]->component_index];
            if (info.Ss != first) { return false; }
            first = info.Se + 1;
        }
        source.fill_input_buffer = fill;
        source.resync_to_restart = jpeg_resync_to_restart;
        source.init_source = source.term_source = [](j_decompress_ptr) {};
        source.skip_input_data = [](j_decompress_ptr c, long) { fail(reinterpret_cast<j_common_ptr>(c)); };
        info.src = &source;
        info.mem->request_virt_barray = allocate;
        info.mem->access_virt_barray = access;
        info.scale_num = 1;
        info.scale_denom = divisor;
        info.buffered_image = TRUE;
        info.do_block_smoothing = FALSE;
        info.out_color_space = Q_BYTE_ORDER == Q_LITTLE_ENDIAN ? JCS_EXT_BGRX : JCS_EXT_XRGB;
        return jpeg_start_decompress(&info) && (!dc || jpeg_start_output(&info, 1));
    }

    bool skip_ac(const scan_input& input, JDIMENSION target)
    {
        JBLOCK blocks[2][256]{};
        JBLOCKROW temporary[]{blocks[0], blocks[1]};
        scratch = temporary;
        parallel = &input;
        const bool ok = advance(target);
        parallel = nullptr;
        scratch = nullptr;
        return ok;
    }

    bool advance(JDIMENSION target)
    {
        if (info.input_iMCU_row >= target) { return true; }
        if (setjmp(failure)) { return false; }
        while (info.input_iMCU_row < target)
        {
            if (parallel ? parallel->stop.load() : file->cancelled()) { return false; }
            const int result = jpeg_consume_input(&info);
            if (result != JPEG_ROW_COMPLETED && result != JPEG_SCAN_COMPLETED) { return false; }
        }
        return true;
    }
};

struct ac_workers
{
    scan_input input{-1};
    std::array<std::future<bool>, kMaxScans - 1> jobs;
    int pending = 0;

    ~ac_workers() { input.stop = true; }

    void start(image_file& file, scan* scans, int count, JDIMENSION skip)
    {
#ifdef Q_OS_UNIX
        input.fd = file.handle();
        if (input.fd < 0) { return; }
        for (int i = 1; i < count; ++i)
        {
            jobs[pending++] = std::async(&scan::skip_ac, &scans[i], std::cref(input), skip);
        }
#else
        Q_UNUSED(file)
        Q_UNUSED(scans)
        Q_UNUSED(count)
        Q_UNUSED(skip)
#endif
    }

    bool finish(image_file& file)
    {
        while (pending)
        {
            auto& job = jobs[--pending];
            while (job.wait_for(std::chrono::milliseconds(2)) == std::future_status::timeout)
            {
                if (file.cancelled()) { return false; }
            }
            if (!job.get()) { return false; }
        }
        return !file.cancelled();
    }
};
}

struct jpeg_spectral_cache::session
{
    image_version version;
    int divisor = 1;
    std::array<block_rows, 3> rows{};
    std::array<scan, kMaxScans> scans{};
    int count = 0;
    QColorSpace color;
    qsizetype cost = sizeof(session);

    bool open(image_file& file, QSize size, int first_scan, QList<int>& ends)
    {
        if (first_scan < 2 || first_scan > kHeaderLimit || !file.seek(0)) { return false; }
        auto header = file.read(first_scan);
        if (header.size() != first_scan) { return false; }
        std::array<int, 3> next{1, 1, 1};
        while (true)
        {
            const auto marker = file.read(4);
            if (marker.size() < 2 || marker[0] != '\xff') { return false; }
            const auto code = uchar(marker[1]);
            if (code == 0xd9) { break; }
            if (marker.size() != 4 || (code != 0xda && code != 0xc4) || count == kMaxScans) { return false; }
            const int length = qFromBigEndian<quint16>(marker.constData() + 2) - 2;
            const auto prefix = header.size();
            if (length < 1 || prefix + 4 + length > kHeaderLimit) { return false; }
            header += marker;
            header += file.read(length);
            if (header.size() != prefix + 4 + length) { return false; }
            if (code == 0xc4) { continue; }

            auto& s = scans[count];
            s.rows = &rows;
            s.position = file.pos();
            if (!s.open(header, size, divisor, count == 0, next)) { return false; }
            header.truncate(prefix);
            const auto end = count < ends.size() ? ends[count] : jpeg_scan_end(file, version.bytes);
            if (end <= s.position || end > version.bytes - 2 || !file.seek(end)) { return false; }
            if (count == ends.size()) { ends.append(int(end)); }
            s.end = end + 2;
            ++count;
        }
        if (next != std::array<int, 3>{64, 64, 64}) { return false; }
        auto& dc = scans[0];
        unsigned char* profile = nullptr;
        unsigned length = 0;
        if (setjmp(dc.failure)) { return false; }
        if (jpeg_read_icc_profile(&dc.info, &profile, &length))
        {
            color = QColorSpace::fromIccProfile(QByteArray(reinterpret_cast<char*>(profile), length));
            std::free(profile);
        }
        cost += 2 * first_scan + count * (64 * 1024 + 32 * dc.info.output_width);
        for (const auto& r : rows) { cost += r.count * r.width * sizeof(JBLOCK); }
        return true;
    }

    QImage overview(image_file& file, QSize size, QRect clip) const
    {
        // 独立的 DC 读取器不改变最终画质的扫描进度。只生成跳转目标覆盖的行。
        if (!file.seek(0)) { return {}; }
        auto draft = std::make_unique<session>();
        draft->divisor = 8;
        draft->count = 1;
        auto& dc = draft->scans[0];
        dc.rows = &draft->rows;
        dc.position = scans[0].position;
        dc.end = scans[0].end;
        std::array<int, 3> next{};
        if (!dc.open(file.read(dc.position), size, draft->divisor, true, next)) { return {}; }
        const auto top = clip.top() / 8;
        QImage result(dc.info.output_width, clip.bottom() / 8 + 1 - top, QImage::Format_RGB32);
        if (result.isNull() || !draft->read(file, result, top)) { return {}; }
        result.setColorSpace(color);
        return result;
    }

    bool read(image_file& file, QImage& output, int top)
    {
        for (int i = 0; i < count; ++i) { scans[i].file = &file; }
        const auto reset = qScopeGuard([&]()
        {
            for (int i = 0; i < count; ++i) { scans[i].file = nullptr; }
        });
        auto& dc = scans[0];
        auto& info = dc.info;
        const int step = 8 * info.max_v_samp_factor / divisor;
        // 4:4:4 的 1/8 底图只用 DC。原图跳转则为色度插值保留上一排 MCU。
        const bool dc_only = divisor == 8 && info.max_h_samp_factor == 1 && info.max_v_samp_factor == 1 &&
                             output.height() == int(info.output_height);
        const auto skip = dc_only ? info.total_iMCU_rows : JDIMENSION(std::max(0, top / step - 1));
        ac_workers workers;
        if (count > 1 && !info.output_scanline && skip >= 512 && version.bytes >= 1024 * 1024)
        {
            workers.start(file, scans.data(), count, skip);
        }
        while (int(info.output_scanline) < top + output.height())
        {
            const auto target = std::min(info.total_iMCU_rows, info.output_scanline / step + 3);
            if (workers.pending && target > skip && !workers.finish(file)) { return false; }
            for (int i = 0; i < (workers.pending ? 1 : count); ++i)
            {
                if (!scans[i].advance(target)) { return false; }
            }
            if (setjmp(dc.failure)) { return false; }
            if (int(info.output_scanline) < top)
            {
                const auto n = std::min<JDIMENSION>(step, top - info.output_scanline);
                if (jpeg_skip_scanlines(&info, n) != n) { return false; }
            }
            else
            {
                JSAMPROW line = output.scanLine(int(info.output_scanline) - top);
                if (jpeg_read_scanlines(&info, &line, 1) != 1) { return false; }
            }
        }
        return workers.finish(file);
    }
};

jpeg_spectral_cache::jpeg_spectral_cache() : entries_(6 * 1024 * 1024) {}
jpeg_spectral_cache::~jpeg_spectral_cache() = default;

jpeg_spectral_cache::jpeg_spectral_cache(const QString& path, image_version version, const QList<int>& ends)
    : jpeg_spectral_cache()
{
    if (!ends.isEmpty()) { indexes_.insert(path, new scan_map{version, ends}); }
}

QList<int> jpeg_spectral_cache::scan_ends(const QString& path, image_version version) const
{
    QMutexLocker lock(&mutex_);
    const auto* index = indexes_.object(path);
    return index && index->version == version ? index->ends : QList<int>{};
}

void jpeg_spectral_cache::clear()
{
    QMutexLocker lock(&mutex_);
    ++generation_;
    entries_.clear();
    indexes_.clear();
    previews_.clear();
}

qsizetype jpeg_spectral_cache::bytes() const
{
    QMutexLocker lock(&mutex_);
    return entries_.totalCost() + previews_.totalCost();
}

QImage jpeg_spectral_cache::read(image_file& file, const load_task& task, image_version version, int first_scan,
                                 const std::function<void(const QImage&)>& preview)
{
    const auto size = task.original_size;
    const auto clip = task.clip;
    if (size.isEmpty() || size.width() > 2048 || task.target_size.isEmpty() || clip.isEmpty() ||
        !QRect(QPoint(), size).contains(clip) || clip.width() != size.width() || version.bytes <= 0 ||
        version.bytes > 16 * 1024 * 1024 || file.size() != version.bytes || file.cancelled()) { return {}; }
    const int divisor = jpeg_divisor(size.width(), task.target_size.width());
    const int top = clip.top() / divisor;
    const int end = clip.bottom() / divisor + 1;
    QMutexLocker lock(&mutex_);
    const auto generation = generation_;
    std::unique_ptr<session> d(entries_.take(task.path));
    const auto* index = indexes_.object(task.path);
    auto ends = index && index->version == version ? index->ends : QList<int>{};
    lock.unlock();
    const auto position = file.pos();
    const auto restore = qScopeGuard([&]() { file.seek(position); });
    if (!d || !(d->version == version) || d->divisor != divisor || top < int(d->scans[0].info.output_scanline))
    {
        d = std::make_unique<session>();
        d->version = version;
        d->divisor = divisor;
        const bool build = ends.isEmpty();
        if (!d->open(file, size, first_scan, ends)) { return {}; }
        if (build)
        {
            lock.relock();
            if (generation == generation_) { indexes_.insert(task.path, new scan_map{version, ends}); }
            lock.unlock();
        }
        if (preview && clip.top() >= 8 * size.width())
        {
            // 完整解码被跳屏打断时，下次仍可直接交付同一文件的低频预览。
            lock.relock();
            const auto* cached = previews_.object(task.path);
            const bool hit = cached && cached->version == version && cached->clip.contains(clip);
            QImage draft = hit ? cached->image : QImage{};
            const int origin = hit ? cached->clip.top() / 8 : 0;
            lock.unlock();
            if (hit)
            {
                const int y = clip.top() / 8;
                draft = draft.copy(0, y - origin, draft.width(), clip.bottom() / 8 + 1 - y);
            }
            else
            {
                draft = d->overview(file, size, clip);
                if (!draft.isNull())
                {
                    lock.relock();
                    if (generation == generation_)
                    {
                        previews_.insert(task.path, new overview{version, clip, draft}, draft.sizeInBytes());
                    }
                    lock.unlock();
                }
            }
            if (!draft.isNull() && !file.cancelled()) { preview(draft); }
        }
    }
    const auto& info = d->scans[0].info;
    if (end > int(info.output_height)) { return {}; }
    QImage output(info.output_width, end - top, QImage::Format_RGB32);
    if (output.isNull() || !d->read(file, output, top)) { return {}; }
    output.setColorSpace(d->color);
    if (end < int(info.output_height))
    {
        const auto cost = d->cost;
        lock.relock();
        if (generation == generation_) { entries_.insert(task.path, d.release(), cost); }
        lock.unlock();
    }
    return output;
}
