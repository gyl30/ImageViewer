#ifndef WATERFALL_SCENE_H
#define WATERFALL_SCENE_H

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
    bool focus_path(const QString& path, qsizetype index = -1);
    void select_neighbor(direction towards);
    bool select_nearby(int index);
    [[nodiscard]] QString selected_path() const;
    void copy_path(const QString& path);
    bool remove_image(const QString& path);
    void set_recent_paths(const QStringList& recent_folder_paths, const QStringList& recent_image_paths);
    void add_sort_menu(QMenu& menu);
    void set_sort_state(int mode, bool descending);
    [[nodiscard]] QStringList get_all_paths() const;

   signals:
    void request_cancel_all();
    void request_load_batch(const QList<load_task>& tasks);
    void request_cancel_batch(const QList<QString>& paths);
    void request_prioritize_batch(const QList<quint64>& ids);
    void image_double_clicked(QString path);
    void request_open_folder();
    void request_open_recent(QString path);
    void request_reveal_path(QString path);
    void request_move_to_trash(QString path);
    void path_copied();
    void request_clear_thumbnail_cache();
    void request_sort(int mode, bool descending);

   public slots:
    void on_image_loaded(quint64 id, const QString& path, const QImage& image, int session_id);

   private slots:
    void on_layout_finished();

   protected:
    void mouseDoubleClickEvent(QGraphicsSceneMouseEvent* event) override;
    void contextMenuEvent(QGraphicsSceneContextMenuEvent* event) override;

   private:
    enum class request_mode { replenish, viewport_changed };
    void select_only(int index);
    [[nodiscard]] int selected_index() const;
    [[nodiscard]] int neighbor_index(int from, direction towards) const;
    waterfall_item* obtain_item();
    void recycle_item(waterfall_item* item);
    void request_visible_images(const QRectF& visible_rect, request_mode mode);

   private:
    std::vector<layout_model> all_models_;
    QStringList image_paths_;
    std::vector<int> item_bottom_index_;
    QStack<waterfall_item*> pool_;
    QHash<int, waterfall_item*> active_items_;

    int current_col_width_ = kMinColWidth;
    std::vector<int> col_heights_;
    size_t last_layout_index_ = 0;
    int current_session_id_ = 0;
    int sort_mode_ = 0;
    bool sort_descending_ = false;
    int layout_generation_ = 0;
    quint64 request_counter_ = 0;

    QFutureWatcher<layout_result> layout_watcher_;
    bool is_laying_out_ = false;
    int pending_view_width_ = 0;
    int layout_view_width_ = 0;
    QStringList recent_folder_paths_;
    QStringList recent_image_paths_;
};

#endif
