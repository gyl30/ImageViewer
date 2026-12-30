#ifndef IMAGE_VIEWER_WINDOW_H
#define IMAGE_VIEWER_WINDOW_H

#include <functional>
#include <optional>
#include <QElapsedTimer>
#include <QMainWindow>
#include <QFutureWatcher>
#include <QCloseEvent>
#include <QPoint>
#include <QPointer>
#include <QRect>
#include <QSettings>
#include <QString>
#include <QStringList>
#include <QTransform>
#include "app_theme.h"
#include "image_decode.h"
#include "jpeg_tiles_item.h"

class QMenu;
class QGraphicsView;
class QGraphicsScene;
class QGraphicsPixmapItem;
class QLabel;
class QAction;
class QActionGroup;
class QTimer;
class QThread;
class QMovie;

class image_viewer_window : public QMainWindow
{
    Q_OBJECT

   public:
    enum class view_mode
    {
        fit_window,
        actual_size,
        fit_width
    };

    using thumbnail_provider = std::function<gallery_thumbnail(const QString&, qsizetype, image_version)>;
    explicit image_viewer_window(QWidget* parent = nullptr, thumbnail_provider thumbnails = {}, QThread* settings_thread = nullptr);
    ~image_viewer_window() override;

    void open_from_list(const QStringList& paths, qsizetype index);
    void set_image_path(const QString& path);
    void set_image_list(const QStringList& paths);
    void append_images(const QStringList& paths);
    void remove_image_path(const QString& path);
    void clear_preview_cache();
    [[nodiscard]] qsizetype current_image_index() const { return current_index_; }
    [[nodiscard]] QString current_image_path() const { return current_path_; }

   signals:
    void current_image_changed(QString path);
    void request_theme(app_theme theme);
    void request_move_to_trash(QString path);
    void request_reveal_path(QString path);

   protected:
    void resizeEvent(QResizeEvent* event) override;
    bool event(QEvent* event) override;
    void changeEvent(QEvent* event) override;
    bool eventFilter(QObject* watched, QEvent* event) override;
    void keyPressEvent(QKeyEvent* event) override;
    void closeEvent(QCloseEvent* event) override;
   private slots:
    void set_fit_width_mode() { set_view_mode(view_mode::fit_width); }
    void toggle_full_screen();
    void rotate_left();
    void rotate_right();
    void flip_horizontal();
    void flip_vertical();
    void update_slideshow_timer();
    void advance_slideshow();
    void zoom_in();
    void zoom_out();
    void load_prev_image();
    void load_next_image();

   private:
    static constexpr int kMinSlideshowIntervalMs = 100;
    static constexpr int kMaxSlideshowIntervalMs = 60 * 1000;
    static constexpr qsizetype kPreviewCacheBytes = (256 - kThumbnailCacheMiB) * 1024 * 1024;
    static constexpr qsizetype kReducedCacheBytes = 32 * 1024 * 1024;
    // 长时间停在一张图片时，整图缓存只保留最近使用的部分。
    static constexpr qsizetype kIdleCacheBytes = 64 * 1024 * 1024;

    void setup_ui();
    void setup_toolbar();
    void set_slideshow_interval(int milliseconds);
    void load_image(const QString& path, bool movie_fallback = false);
    static void decode_preview(QPromise<preview_result>& task, preview_result result, qsizetype prefetch_budget, QSize viewport,
                               QSize overview);
    QSize preview_viewport() const;
    QSize overview_viewport() const;
    void ensure_resolution();
    void show_tiles(int divisor);
    void update_tiles();
    void abandon_tiles();
    void cancel_detail();
    bool detail_fills_budget() const;
    void resume_prefetch(qsizetype displayed_bytes);
    void drop_cached_previews();
    void schedule_memory_release();
    void release_idle_memory();
    void update_minimized_state();
    void update_item_transform();
    void prefetch(const QString& path);
    const preview_frame* cached_preview(const QString& path);
    void cache_preview(const preview_frame& frame);
    void display_preview(preview_frame frame);
    void display_error(const QString& error);
    void navigate_image(int delta);
    void apply_auto_view();
    void zoom_by(qreal factor);
    void toggle_actual_size();
    bool handle_wheel(const QWheelEvent& event);
    void track_preview_menu(QMenu* menu);
    void set_bars_visible(bool visible);
    void track_full_screen_pointer(const QMouseEvent& event);
    void load_settings();
    void save_settings();
    void clear_scene();
    void show_loading_thumbnail(image_version version);
    void display_image(const QPixmap& pixmap, const QString& status, QSize original_size);
    void change_orientation(const QTransform& screen_change);
    void apply_image_transform();
    void clear_movie();
    void start_movie(const QString& path);
    static QString image_status(const QString& path, const QSize& image_size);
    void update_zoom_status();
    void set_view_mode(view_mode mode);
    void update_view_mode_actions();
    void open_at(qsizetype index, int step = 0);
    void open_image(QString path, qsizetype index, int step = 0);
    void update_navigation_buttons();
    void update_title();
    void update_position();

   private:
    QSettings settings_{"gyl30", "ImageViewer"};
    QPointer<QThread> settings_thread_;
    QString current_path_;
    QString loading_path_;
    QStringList image_list_;
    qsizetype current_index_;
    bool has_manual_zoom_ = false;
    view_mode current_view_mode_ = view_mode::fit_window;
    bool maximized_before_full_screen_ = false;
    QRect geometry_before_full_screen_;
    QTransform orientation_;
    QSize original_size_;
    image_version displayed_version_;
    QFutureWatcher<preview_result>* detail_watcher_ = nullptr;
    QSize detail_size_;
    std::optional<QTransform> tile_correction_;
    QPointer<jpeg_tiles_item> tiles_item_;
    int tile_divisor_ = 1;
    QTimer* tiles_timer_ = nullptr;
    std::optional<preview_frame> prefetched_preview_;

    QGraphicsView* view_;
    QGraphicsScene* scene_;
    QGraphicsPixmapItem* image_item_;
    QGraphicsPixmapItem* thumbnail_item_ = nullptr;
    bool holding_frame_ = false;
    thumbnail_provider thumbnails_;

    QAction* prev_action_;
    QAction* next_action_;
    QLabel* position_label_ = nullptr;
    QActionGroup* view_mode_group_ = nullptr;
    QAction* full_screen_action_ = nullptr;
    QMenu* interval_menu_ = nullptr;
    QAction* slideshow_action_ = nullptr;
    QAction* slideshow_loop_action_ = nullptr;
    QLabel* image_info_label_ = nullptr;
    QLabel* zoom_label_ = nullptr;
    QTimer* loading_timer_ = nullptr;
    QTimer* slideshow_timer_ = nullptr;
    int open_menus_ = 0;
    bool blocked_by_dialog_ = false;
    QTimer* cursor_timer_ = nullptr;
    QTimer* cache_idle_timer_ = nullptr;
    bool minimized_ = false;
    QAction* copy_path_action_ = nullptr;
    QAction* reveal_action_ = nullptr;
    QMenu* context_menu_ = nullptr;
    QAction* trash_action_ = nullptr;
    int wheel_remainder_ = 0;
    QElapsedTimer wheel_motion_;
    QElapsedTimer wheel_navigation_;
    bool last_wheel_positive_ = false;
    QPoint pointer_position_;
    QMovie* movie_ = nullptr;

    // 两个缓存共用预览总额，小尺寸分级帧单独存放，避免被整图挤掉。
    preview_cache preview_cache_{kPreviewCacheBytes - kReducedCacheBytes};
    preview_cache reduced_cache_{kReducedCacheBytes};
    QString previous_path_;
    QString prefetch_target_;
    QString prefetch_path_;
    QFutureWatcher<preview_result>* prefetch_watcher_ = nullptr;
    QFutureWatcher<preview_result>* image_watcher_ = nullptr;
};

#endif
