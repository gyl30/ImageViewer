#ifndef OPEN_DIALOG_H
#define OPEN_DIALOG_H

#include <QDialog>

class QFileSystemModel;
class QLineEdit;
class QListView;
class QPushButton;

class open_dialog final : public QDialog
{
    Q_OBJECT

   public:
    explicit open_dialog(const QString& directory, QWidget* parent = nullptr);
    [[nodiscard]] QString selected_path() const { return selected_path_; }
    void accept() override;

   protected:
    bool eventFilter(QObject* watched, QEvent* event) override;

   private:
    void browse(const QString& path);
    void enter_selected();
    void go_up();
    void update_selection();

    QFileSystemModel* model_;
    QListView* entries_;
    QLineEdit* location_;
    QPushButton* up_;
    QPushButton* open_;
    QString selected_path_;
};

#endif
