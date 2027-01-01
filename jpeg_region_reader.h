#ifndef IMAGE_VIEWER_JPEG_REGION_READER_H
#define IMAGE_VIEWER_JPEG_REGION_READER_H

#include <atomic>
#include <memory>
#include <QByteArray>
#include <QImage>
#include <QList>
#include <QRect>
#include <QSize>
#include <QString>

class QIODevice;

// 按行向前读取顺序编码 JPEG 的一个解码档位，跳过的行只做熵解码；回退时复用压缩数据。
class jpeg_region_reader
{
   public:
    jpeg_region_reader(QByteArray data, int divisor);
    ~jpeg_region_reader();

    // 压缩数据整体留在内存中，上限与预取文件一致。
    static constexpr qint64 kMaxFileBytes = 64 * 1024 * 1024;

    // 只检查大小和文件头。渐进或分量分开扫描的文件需要缓存整图系数，不支持。
    static bool supports(QIODevice& device, QSize size);
    // 读取恰好 bytes 字节的文件，大小不符、超限、出错或中止时返回空。
    static QByteArray load(const QString& path, qint64 bytes, const std::atomic<bool>& stopped);
    static QSize scaled_size(QSize original, int divisor);

    [[nodiscard]] bool is_valid() const;
    [[nodiscard]] QSize size() const;
    [[nodiscard]] int row() const;
    [[nodiscard]] QByteArray compressed_data() const;
    bool skip(int rows);
    // 行列越界时不读取并返回 false。
    // 从当前行起同时填满一排等高图块，lefts 是各图块在图中的起始列。
    bool read(QList<QImage>& tiles, const QList<int>& lefts);

   private:
    struct decoder;
    std::unique_ptr<decoder> decoder_;
};

#endif
