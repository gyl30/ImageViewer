#ifndef WATERFALL_SCENE_H
#define WATERFALL_SCENE_H

#include <optional>
#include <vector>
#include <QHash>
#include <QStack>
#include <QObject>
#include <QStringList>
#include <QGraphicsScene>
#include <QGraphicsSceneContextMenuEvent>

#include <QtConcurrent>
#include <QFutureWatcher>
#include "common_types.h"
#include "image_loader.h"

class QMenu;
class waterfall_item;

class waterfall_scene : public QGraphicsScene
{
    Q_OBJECT
    friend class performance_probe;
    friend class correctness_test;
    friend class gallery_test;

   public:
    explicit waterfall_scene(QObject* parent = nullptr);
    ~waterfall_scene() override;

    void clear_items();
    void reserve_images(qsizetype count);
    void add_images(const QList<image_meta>& batch);
    void layout_models(int view_width);
    void update_viewport(const QRectF& visible_rect);
    enum class direction { left, right, up, down, first, last };
    [[nodiscard]] qsizetype index_of_path(const QString& path, qsizetype hint = -1);
    [[nodiscard]] gallery_thumbnail thumbnail_for(const QString& path, qsizetype hint, image_version version);
    bool focus_path(const QString& path, qsizetype index = -1);
    void select_neighbor(direction towards);
    bool select_nearby(int index);
    [[nodiscard]] int selected_index() const;
    [[nodiscard]] QString selected_path() const;
    void copy_path(const QString& path);
    std::optional<int> remove_image(const QString& path);
    QMenu* create_sort_menu(QWidget* parent);
    void set_sort_state(int mode, bool descending);
    [[nodiscard]] QStringList get_all_paths() const;

   signals:
    void request_cancel_all();
    void request_load_batch(const QList<load_task>& tasks);
    void request_cancel_batch(const QList<QString>& paths);
    void request_prioritize_batch(const QList<quint64>& ids);
    void image_double_clicked(QString path);
    void gallery_menu_requested(QPoint screen_pos);
    void request_reveal_path(QString path);
    void request_move_to_trash(QString path);
    void path_copied();
    void request_clear_thumbnail_cache();
    void request_sort(int mode, bool descending);

   public slots:
    void on_preview(const load_task& task, const QImage& image);
    void on_image_loaded(quint64 id, const QString& path, const QImage& image, int session_id,
                         image_loader::thumbnail_source source = image_loader::thumbnail_source::decoded,
                         image_version version = {}, QRect clip = {});

   private slots:
    void on_layout_finished();

   protected:
    void mouseDoubleClickEvent(QGraphicsSceneMouseEvent* event) override;
    void contextMenuEvent(QGraphicsSceneContextMenuEvent* event) override;

   private:
    enum class request_mode { replenish, viewport_changed };
    void select_only(int index);
    [[nodiscard]] int neighbor_index(int from, direction towards) const;
    waterfall_item* obtain_item();
    void recycle_item(waterfall_item* item);
    void prefetch_next_page(qreal dpr);
    void request_visible_images(const QRectF& visible_rect, request_mode mode);

   private:
    std::vector<layout_model> all_models_;
    QStringList image_paths_;
    // 行号从 1 开始，0 表示未命中。重复路径不改变首次匹配的位置。
    QHash<QString, qsizetype> path_rows_;
    qsizetype indexed_count_ = 0;
    std::vector<int> item_bottom_index_;
    QStack<waterfall_item*> pool_;
    QHash<int, waterfall_item*> active_items_;

    int current_col_width_ = kMinColWidth;
    std::vector<int> col_heights_;
    size_t last_layout_index_ = 0;
    bool compact_layout_ = false;
    int current_session_id_ = 0;
    int sort_mode_ = 0;
    bool sort_descending_ = false;
    int layout_generation_ = 0;
    quint64 request_counter_ = 0;
    QRectF previous_viewport_;
    QElapsedTimer motion_clock_;
    qreal screens_per_ms_ = 0;
    int page_direction_ = 0;
    QStringList prefetch_paths_;

    QFutureWatcher<layout_result> layout_watcher_;
    bool is_laying_out_ = false;
    int pending_view_width_ = 0;
    int layout_view_width_ = 0;
};

#endif
