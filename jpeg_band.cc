#include "jpeg_band.h"
#include "image_decode.h"
#include <QColorSpace>
#include <QScopeGuard>
#include <algorithm>
#include <array>
#include <csetjmp>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <jpeglib.h>
#include <jerror.h>
#ifdef __SSE2__
#include <emmintrin.h>
#endif

namespace
{
quint64 nonzero_mask(const JBLOCK& block)
{
    quint64 mask = 0;
#ifdef __SSE2__
    static_assert(sizeof(JCOEF) == 2);
    for (int i = 0; i < DCTSIZE2; i += 16)
    {
        const auto a = _mm_loadu_si128(reinterpret_cast<const __m128i*>(block + i));
        const auto b = _mm_loadu_si128(reinterpret_cast<const __m128i*>(block + i + 8));
        const auto zero = _mm_cmpeq_epi8(_mm_packs_epi16(a, b), _mm_setzero_si128());
        mask |= quint64(0xffff ^ _mm_movemask_epi8(zero)) << i;
    }
#else
    for (int i = 0; i < DCTSIZE2; ++i) { mask |= quint64(block[i] != 0) << i; }
#endif
    return mask;
}

// Huffman 渐进扫描细化 AC 时只依赖系数是否非零。跳过的块不参与输出，
// 为它们保存 64 位非零掩码。可见行和上采样相邻行始终保留完整系数。
struct coefficient_window
{
    JDIMENSION columns = 0, rows = 0, retained = 0, capacity = 0;
    JBLOCKARRAY pixels = nullptr;
    JBLOCKARRAY scratch = nullptr;
    quint64* flags = nullptr;
    JDIMENSION pending = 0, count = 0;

    void init(j_common_ptr c, int pool, JDIMENSION width, JDIMENSION height, JDIMENSION access, JDIMENSION start)
    {
        columns = width;
        rows = height;
        capacity = access;
        retained = std::min(start, rows);
        auto* mem = c->mem;
        if (retained < rows)
        {
            pixels = mem->alloc_barray(c, pool, width, rows - retained);
            for (JDIMENSION y = 0; y < rows - retained; ++y) { std::memset(pixels[y], 0, width * sizeof(JBLOCK)); }
        }
        if (retained)
        {
            scratch = mem->alloc_barray(c, pool, width, access);
            const size_t bytes = size_t(retained) * width * sizeof(quint64);
            flags = static_cast<quint64*>(mem->alloc_large(c, pool, bytes));
            std::memset(flags, 0, bytes);
        }
    }

    JBLOCKARRAY access(JDIMENSION start, JDIMENSION n, bool ac, bool refine)
    {
        if (start > rows || n > rows - start || !n || n > capacity) { return nullptr; }
        for (JDIMENSION y = 0; y < count; ++y)
        {
            for (JDIMENSION x = 0; x < columns; ++x)
            {
                flags[(pending + y) * columns + x] |= nonzero_mask(scratch[y][x]);
            }
        }
        count = 0;
        if (start >= retained) { return pixels + start - retained; }
        if (start + n > retained) { return nullptr; }
        for (JDIMENSION y = 0; y < n; ++y)
        {
            std::memset(scratch[y], 0, columns * sizeof(JBLOCK));
            if (!refine) { continue; }
            for (JDIMENSION x = 0; x < columns; ++x)
            {
                for (auto bits = flags[(start + y) * columns + x]; bits; bits &= bits - 1)
                {
                    scratch[y][x][qCountTrailingZeroBits(bits)] = 1;
                }
            }
        }
        pending = start;
        count = ac ? n : 0;
        return scratch;
    }
};
}

struct jpeg_band_cache::decoder
{
    jpeg_decompress_struct info{};
    jpeg_error_mgr errors{};
    jpeg_source_mgr source{};
    jmp_buf failure{};
    std::array<JOCTET, 32768> buffer;
    image_file* input = nullptr;
    qint64 offset = 0;
    qint64 height_offset = -1;
    int height = 0;
    int divisor = 1;
    image_version version;
    QColorSpace color;
    int first = 0;
    QImage rows;
    unsigned char* profile = nullptr;

    std::array<coefficient_window, 3> windows;
    int components = 0;
    int top = 0;

    static jvirt_barray_ptr request_blocks(j_common_ptr c, int pool, boolean, JDIMENSION width,
                                           JDIMENSION height, JDIMENSION access)
    {
        auto& d = *static_cast<decoder*>(c->client_data);
        if (d.components >= int(d.windows.size()) || d.components >= d.info.num_components || !access || !width || !height) { longjmp(d.failure, 1); }
        auto& window = d.windows[d.components];
        const int factor = d.info.comp_info[d.components++].v_samp_factor;
        const int skip = std::max(0, d.top / (8 * d.info.max_v_samp_factor) - 2) * factor;
        window.init(c, pool, width, height, access, skip);
        return reinterpret_cast<jvirt_barray_ptr>(&window);
    }

    static JBLOCKARRAY access_blocks(j_common_ptr c, jvirt_barray_ptr ptr, JDIMENSION row, JDIMENSION n, boolean writable)
    {
        auto& d = *static_cast<decoder*>(c->client_data);
        const bool ac = writable && d.info.Ss > 0;
        const auto blocks = reinterpret_cast<coefficient_window*>(ptr)->access(row, n, ac, ac && d.info.Ah > 0);
        if (!blocks) { longjmp(d.failure, 1); }
        return blocks;
    }

    ~decoder()
    {
        std::free(profile);
        jpeg_destroy_decompress(&info);
    }

    static boolean fill(j_decompress_ptr jpeg)
    {
        auto& d = *static_cast<decoder*>(jpeg->client_data);
        const auto count = d.input->read(reinterpret_cast<char*>(d.buffer.data()), d.buffer.size());
        if (count <= 0 || d.input->cancelled()) { longjmp(d.failure, 1); }
        // 渐进图只为前缀分配系数。只改解码器私有输入缓冲中的 SOF2 高度，
        // 各扫描剩余的熵编码数据由 libjpeg 在查找下一标记时跳过。
        if (d.height_offset >= 0)
        {
            for (int i = 0; i < 2; ++i)
            {
                const auto pos = d.height_offset + i - d.offset;
                if (pos >= 0 && pos < count) { d.buffer[pos] = JOCTET(d.height >> (8 * (1 - i))); }
            }
        }
        d.offset += count;
        jpeg->src->next_input_byte = d.buffer.data();
        jpeg->src->bytes_in_buffer = count;
        return TRUE;
    }

    static void skip(j_decompress_ptr jpeg, long bytes)
    {
        if (bytes <= 0) { return; }
        auto& src = *jpeg->src;
        while (size_t(bytes) > src.bytes_in_buffer)
        {
            bytes -= long(src.bytes_in_buffer);
            fill(jpeg);
        }
        src.next_input_byte += bytes;
        src.bytes_in_buffer -= bytes;
    }

    // longjmp 只穿过没有局部析构对象的 libjpeg 调用边界。
    bool open(QSize original, const jpeg_layout& layout)
    {
        info.err = jpeg_std_error(&errors);
        info.client_data = this;
        errors.error_exit = [](j_common_ptr c) { longjmp(static_cast<decoder*>(c->client_data)->failure, 1); };
        errors.emit_message = [](j_common_ptr c, int level)
        {
            auto* d = static_cast<decoder*>(c->client_data);
            if (level < 0 && !(d->height_offset >= 0 && c->err->msg_code == JWRN_EXTRANEOUS_DATA)) { longjmp(d->failure, 1); }
        };
        if (setjmp(failure)) { return false; }
        jpeg_create_decompress(&info);
        source.init_source = source.term_source = [](j_decompress_ptr) {};
        source.fill_input_buffer = fill;
        source.skip_input_data = skip;
        source.resync_to_restart = jpeg_resync_to_restart;
        info.src = &source;
        jpeg_save_markers(&info, JPEG_APP0 + 2, 0xffff);
        if (jpeg_read_header(&info, TRUE) != JPEG_HEADER_OK || int(info.image_width) != original.width() ||
            int(info.image_height) != height || (info.num_components != 1 && info.num_components != 3) ||
            bool(jpeg_has_multiple_scans(&info)) == layout.sequential || info.arith_code) { return false; }
        unsigned int length = 0;
        if (jpeg_read_icc_profile(&info, &profile, &length))
        {
            color = QColorSpace::fromIccProfile(QByteArray(reinterpret_cast<char*>(profile), length));
        }
        std::free(profile);
        profile = nullptr;
        if (info.progressive_mode && top >= 64)
        {
            info.mem->request_virt_barray = request_blocks;
            info.mem->access_virt_barray = access_blocks;
        }
        info.out_color_space = Q_BYTE_ORDER == Q_LITTLE_ENDIAN ? JCS_EXT_BGRX : JCS_EXT_XRGB;
        info.scale_num = 1;
        info.scale_denom = divisor;
        return jpeg_start_decompress(&info) == TRUE;
    }

    bool consume(QImage& output, int start)
    {
        if (setjmp(failure)) { return false; }
        while (int(info.output_scanline) < start)
        {
            if (input->cancelled()) { return false; }
            const auto n = std::min<JDIMENSION>(256, start - info.output_scanline);
            if (jpeg_skip_scanlines(&info, n) != n) { return false; }
        }
        while (int(info.output_scanline) < start + output.height())
        {
            if (input->cancelled()) { return false; }
            JSAMPROW line = output.scanLine(int(info.output_scanline) - start);
            if (jpeg_read_scanlines(&info, &line, 1) != 1) { return false; }
        }
        return true;
    }
};

jpeg_band_cache::jpeg_band_cache() : entries_(7 * 1024 * 1024) {}
jpeg_band_cache::~jpeg_band_cache() = default;

void jpeg_band_cache::clear()
{
    QMutexLocker lock(&mutex_);
    ++generation_;
    entries_.clear();
}

QImage jpeg_band_cache::read(image_file& file, const load_task& task, image_version version, const jpeg_layout& layout)
{
    const auto size = task.original_size;
    const auto clip = task.clip;
    if (!layout.blocks || (!layout.sequential && layout.progressive_height_offset < 0) ||
        clip.isEmpty() || !QRect(QPoint(), size).contains(clip) || clip.width() != size.width() ||
        task.target_size.isEmpty() || version.bytes < 0 || file.cancelled()) { return {}; }
    int divisor = 1;
    while (divisor < 8 && size.width() / (divisor * 2) >= task.target_size.width()) { divisor *= 2; }
    const int top = clip.top() / divisor;
    const int end = clip.bottom() / divisor + 1;
    QMutexLocker lock(&mutex_);
    const auto generation = generation_;
    std::unique_ptr<decoder> d(entries_.take(task.path));
    lock.unlock();
    const auto position = file.pos();
    const auto restore = qScopeGuard([&]() { file.seek(position); });
    if (!d || !(d->version == version) || d->divisor != divisor || top < d->first || !layout.sequential)
    {
        d = std::make_unique<decoder>();
        d->top = clip.top();
        d->version = version;
        d->divisor = divisor;
        d->input = &file;
        // 多留一行 MCU，避免截断处的色度上采样影响可见像素。
        d->height = layout.sequential ? size.height() : std::min(size.height(), clip.bottom() + 1 + 16);
        if (d->height < size.height()) { d->height_offset = layout.progressive_height_offset; }
        if (!file.seek(0) || !d->open(size, layout)) { return {}; }
    }
    else
    {
        d->input = &file;
        if (!file.seek(d->offset)) { return {}; }
    }
    QImage output(d->info.output_width, end - top, QImage::Format_RGB32);
    if (output.isNull() || end > int(d->info.output_height)) { return {}; }
    const int overlap = std::min(end, int(d->info.output_scanline)) - top;
    if (overlap > 0)
    {
        if (top - d->first + overlap > d->rows.height() || output.width() != d->rows.width()) { return {}; }
        std::memcpy(output.bits(), d->rows.constScanLine(top - d->first), overlap * output.bytesPerLine());
    }
    if (!d->consume(output, top)) { return {}; }
    output.setColorSpace(d->color);
    d->input = nullptr;
    if (layout.sequential && end == int(d->info.output_scanline) && end < int(d->info.output_height))
    {
        d->rows = output;
        d->first = top;
        const auto cost = output.sizeInBytes() + sizeof(decoder);
        lock.relock();
        if (generation == generation_) { entries_.insert(task.path, d.release(), cost); }
        lock.unlock();
    }
    return output;
}
