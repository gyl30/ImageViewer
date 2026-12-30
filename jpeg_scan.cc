#include "jpeg_scan.h"
#include "image_decode.h"
#include <algorithm>
#include <array>
#include <cstring>

qint64 jpeg_scan_end(image_file& file, qint64 limit, int rows, QList<int>* offsets)
{
    if (offsets) { offsets->reserve(rows / kRestartCycle); }
    std::array<char, 65536> buffer;
    bool ff = false;
    int count = 0;
    while (file.pos() < limit && !file.cancelled())
    {
        const auto pos = file.pos();
        const auto n = file.read(buffer.data(), std::min<qint64>(buffer.size(), limit - pos));
        if (n <= 0) { break; }
        for (int i = 0; i < n;)
        {
            if (!ff)
            {
                const auto* mark = static_cast<const char*>(std::memchr(buffer.data() + i, 255, n - i));
                if (!mark) { break; }
                i = int(mark - buffer.data()) + 1;
                ff = true;
                continue;
            }
            const auto code = uchar(buffer[i++]);
            ff = code == 255;
            if (ff || !code) { continue; }
            if (code < 0xd0 || code > 0xd7)
            {
                if (offsets && (code != 0xd9 || count != rows - 1)) { return -1; }
                return pos + i - 2;
            }
            if (!offsets) { continue; }
            if (code != 0xd0 + count % kRestartCycle) { return -1; }
            if (++count >= rows) { return -1; }
            if (count % kRestartCycle == 0) { offsets->append(int(pos + i)); }
        }
    }
    return -1;
}
