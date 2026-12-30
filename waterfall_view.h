#ifndef WATERFALL_VIEW_H
#define WATERFALL_VIEW_H

#include <QTimer>
#include <QDeadlineTimer>
#include <QGraphicsView>

class waterfall_view : public QGraphicsView
{
    Q_OBJECT

   public:
    explicit waterfall_view(QWidget* parent = nullptr);

    void check_visible_area();

   signals:
    void painted(qint64 elapsed_ns);
    void view_resized(int new_width);

   protected:
    bool event(QEvent* event) override;
    void paintEvent(QPaintEvent* event) override;
    void resizeEvent(QResizeEvent* event) override;
    void scrollContentsBy(int dx, int dy) override;

   private slots:
    void on_interaction_finished();

   private:
    void schedule_viewport_update();

    QTimer* debounce_timer_;
    QTimer* viewport_timer_;
    QDeadlineTimer next_viewport_update_;
};

#endif
