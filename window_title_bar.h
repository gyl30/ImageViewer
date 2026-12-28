#ifndef WINDOW_TITLE_BAR_H
#define WINDOW_TITLE_BAR_H

#include <QFrame>
#include <QIcon>

class QDialog;
class QLabel;
class QMainWindow;
class QMenu;
class QHBoxLayout;
class QToolBar;
class QToolButton;
class QVBoxLayout;

QVBoxLayout* setup_dialog_layout(QDialog* dialog);
QIcon toolbar_icon(const QString& path);

class window_title_bar : public QFrame
{
   public:
    explicit window_title_bar(QDialog* owner);
    window_title_bar(QMainWindow* owner, QToolBar* toolbar, QMenu* context_menu);

   protected:
    bool eventFilter(QObject* watched, QEvent* event) override;
    void keyPressEvent(QKeyEvent* event) override;

   private:
    void setup_frame(QWidget* owner);
    void toggle_maximized();
    void update_window_controls();
    void update_palette();
    void update_frame();

    QToolBar* toolbar_ = nullptr;
    QLabel* dialog_title_ = nullptr;
    QWidget* resize_border_;
    QHBoxLayout* bar_layout_;
    QHBoxLayout* controls_layout_;
    QToolButton* close_button_;
    QToolButton* maximize_button_ = nullptr;
};

#endif
