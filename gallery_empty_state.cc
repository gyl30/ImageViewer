#include <QEvent>
#include <QLabel>
#include <QPushButton>
#include <QVBoxLayout>
#include "gallery_empty_state.h"
#include "window_title_bar.h"

static constexpr int kIconSize = 48;

gallery_empty_state::gallery_empty_state(QWidget* parent)
    : QWidget(parent), icon_label_(new QLabel(this)), title_label_(new QLabel(this)), hint_label_(new QLabel(this)), open_button_(new QPushButton(this))
{
    setObjectName("gallery_empty_state");
    setCursor(Qt::ArrowCursor);
    title_label_->setObjectName("empty_title");
    hint_label_->setObjectName("empty_hint");
    open_button_->setObjectName("primary_action");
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
    layout->addSpacing(8);
    layout->addWidget(open_button_, 0, Qt::AlignHCenter);
    connect(open_button_, &QPushButton::clicked, this, &gallery_empty_state::open_requested);

    update_icon();
    show_welcome();
}

void gallery_empty_state::show_welcome()
{
    show_state("把文件夹拖到这里", "支持 JPEG、PNG、WebP、GIF、BMP", "打开文件夹");
}

void gallery_empty_state::show_scanning()
{
    show_state("正在查找图片…", QString(), QString());
}

void gallery_empty_state::show_no_images()
{
    show_state("此文件夹没有可读取的图片", "支持 JPEG、PNG、WebP、GIF、BMP", "打开其他文件夹");
}

void gallery_empty_state::show_failure(const QString& message)
{
    show_state(message, QString(), "打开其他文件夹");
}

void gallery_empty_state::changeEvent(QEvent* event)
{
    if (event->type() == QEvent::PaletteChange)
    {
        update_icon();
    }
    QWidget::changeEvent(event);
}

void gallery_empty_state::show_state(const QString& title, const QString& hint, const QString& action)
{
    title_label_->setText(title);
    hint_label_->setText(hint);
    hint_label_->setVisible(!hint.isEmpty());
    open_button_->setText(action);
    open_button_->setVisible(!action.isEmpty());
    show();
}

void gallery_empty_state::update_icon()
{
    icon_label_->setPixmap(toolbar_icon(":/icons/image.svg").pixmap(QSize(kIconSize, kIconSize), devicePixelRatioF(), QIcon::Disabled));
}
