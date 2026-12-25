#ifndef GALLERY_EMPTY_STATE_H
#define GALLERY_EMPTY_STATE_H

#include <QWidget>

class QLabel;
class QPushButton;

// 图库没有图片时的占位界面：说明当前状态，并给出下一步操作。
class gallery_empty_state : public QWidget
{
    Q_OBJECT

   public:
    explicit gallery_empty_state(QWidget* parent = nullptr);

    void show_welcome();
    void show_scanning();
    void show_no_images();
    void show_failure(const QString& message);

   signals:
    void open_requested();

   protected:
    void changeEvent(QEvent* event) override;

   private:
    void show_state(const QString& title, const QString& hint, const QString& action);
    void update_icon();

    QLabel* icon_label_;
    QLabel* title_label_;
    QLabel* hint_label_;
    QPushButton* open_button_;
};

#endif
