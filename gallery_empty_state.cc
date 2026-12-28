#include <QEvent>
#include <QLabel>
#include <QVBoxLayout>
#include "gallery_empty_state.h"
#include "window_title_bar.h"

static constexpr int kIconSize = 48;

gallery_empty_state::gallery_empty_state(QWidget* parent)
    : QWidget(parent), icon_label_(new QLabel(this)), title_label_(new QLabel(this)), hint_label_(new QLabel(this))
{
    setObjectName("gallery_empty_state");
    setAttribute(Qt::WA_TransparentForMouseEvents);
    title_label_->setObjectName("empty_title");
    hint_label_->setObjectName("empty_hint");
    for (auto* label : {icon_label_, title_label_, hint_label_})
    {
        label->setAlignment(Qt::AlignCenter);
        label->setTextFormat(Qt::PlainText);
    }

    auto* layout = new QVBoxLayout(this);
    layout->setSpacing(8);
    layout->addWidget(icon_label_);
    layout->addWidget(title_label_);
    layout->addWidget(hint_label_);

    update_icon();
    show_welcome();
}

void gallery_empty_state::show_welcome()
{
    show_state("把图片或文件夹拖到这里", "点击左上角的打开图标，或按 Ctrl+O");
}

void gallery_empty_state::show_scanning()
{
    show_state("正在查找图片…", QString());
}

void gallery_empty_state::show_no_images()
{
    show_state("此文件夹没有可读取的图片", "右键打开其他文件夹或图片");
}

void gallery_empty_state::show_failure(const QString& message)
{
    show_state(message, "右键打开其他文件夹或图片");
}

void gallery_empty_state::changeEvent(QEvent* event)
{
    if (event->type() == QEvent::PaletteChange)
    {
        update_icon();
    }
    QWidget::changeEvent(event);
}

void gallery_empty_state::show_state(const QString& title, const QString& hint)
{
    title_label_->setText(title);
    hint_label_->setText(hint);
    hint_label_->setVisible(!hint.isEmpty());
    show();
}

void gallery_empty_state::update_icon()
{
    icon_label_->setPixmap(toolbar_icon(":/icons/image.svg").pixmap(QSize(kIconSize, kIconSize), devicePixelRatioF(), QIcon::Disabled));
}
