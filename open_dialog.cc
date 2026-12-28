#include "open_dialog.h"
#include "app_theme.h"
#include "window_title_bar.h"

#include <QCheckBox>
#include <QDialogButtonBox>
#include <QDir>
#include <QFileSystemModel>
#include <QImageReader>
#include <QKeyEvent>
#include <QLineEdit>
#include <QListView>
#include <QPushButton>
#include <QScreen>
#include <QShortcut>
#include <QStyledItemDelegate>
#include <QToolTip>
#include <QVBoxLayout>

namespace
{
// 只在绘制时添加类型，保留模型中的原始文件名用于排序和键盘查找。
class entry_delegate final : public QStyledItemDelegate
{
   public:
    using QStyledItemDelegate::QStyledItemDelegate;

   protected:
    void initStyleOption(QStyleOptionViewItem* option, const QModelIndex& index) const override
    {
        QStyledItemDelegate::initStyleOption(option, index);
        const auto* files = static_cast<const QFileSystemModel*>(index.model());
        option->text.prepend(files->isDir(index) ? "目录    " : "图片    ");
        option->features.setFlag(QStyleOptionViewItem::HasDecoration, false);
        option->icon = {};
    }
};

QStringList image_filters()
{
    QStringList patterns;
    const auto formats = QImageReader::supportedImageFormats();
    for (const auto& format : formats) { patterns.append("*." + QString::fromLatin1(format)); }
    if (formats.contains("ppm") && !formats.contains("pnm")) { patterns.append("*.pnm"); }
    if (!formats.contains("pam")) { patterns.append("*.pam"); }
    return patterns;
}
}

open_dialog::open_dialog(const QString& directory, QWidget* parent)
    : QDialog(parent), model_(new QFileSystemModel(this)), entries_(new QListView(this)),
      location_(new QLineEdit(this)), up_(new QPushButton("上一级", this))
{
    setObjectName("open_dialog");
    setWindowTitle("打开图片或文件夹");
    auto* layout = setup_dialog_layout(this);
    location_->setAccessibleName("图片或文件夹路径");
    location_->setToolTip("输入图片或文件夹路径（Ctrl+L）");
    new QShortcut(QKeySequence("Ctrl+L"), this, [this]()
    {
        location_->setFocus();
        location_->selectAll();
    });
    layout->addWidget(location_);

    auto* navigation = new QHBoxLayout();
    auto* home = new QPushButton("主目录", this);
    auto* hidden = new QCheckBox("显示隐藏项", this);
    up_->setAutoDefault(false);
    home->setAutoDefault(false);
    navigation->addWidget(up_);
    navigation->addWidget(home);
    navigation->addWidget(hidden);
    navigation->addStretch();
    layout->addLayout(navigation);
    connect(up_, &QPushButton::clicked, this, &open_dialog::go_up);
    connect(home, &QPushButton::clicked, this, [this]() { browse(QDir::homePath()); });

    // AllDirs 保留所有可浏览的子目录，扩展名过滤只针对图片。
    model_->setOption(QFileSystemModel::DontUseCustomDirectoryIcons);
    model_->setFilter(QDir::AllDirs | QDir::Files | QDir::NoDotAndDotDot);
    model_->setNameFilterDisables(false);
    model_->setNameFilters(image_filters());
    model_->sort(0);
    entries_->setObjectName("open_entries");
    entries_->setAccessibleName("文件夹和图片");
    entries_->setModel(model_);
    entries_->setItemDelegate(new entry_delegate(entries_));
    entries_->setSelectionMode(QAbstractItemView::SingleSelection);
    entries_->setEditTriggers(QAbstractItemView::NoEditTriggers);
    entries_->setUniformItemSizes(true);
    entries_->setTextElideMode(Qt::ElideMiddle);
    entries_->setHorizontalScrollBarPolicy(Qt::ScrollBarAlwaysOff);
    entries_->setAlternatingRowColors(current_theme() == app_theme::mac);
    entries_->installEventFilter(this);
    layout->addWidget(entries_, 1);

    auto* buttons = new QDialogButtonBox(QDialogButtonBox::Open | QDialogButtonBox::Cancel, this);
    open_ = buttons->button(QDialogButtonBox::Open);
    open_->setDefault(true);
    for (auto* button : buttons->buttons()) { button->setIcon(QIcon()); }
    buttons->button(QDialogButtonBox::Cancel)->setText("取消");
    buttons->button(QDialogButtonBox::Cancel)->setAutoDefault(false);
    layout->addWidget(buttons);
    connect(location_, &QLineEdit::textEdited, this, [this]() { open_->setText("打开"); });
    connect(buttons, &QDialogButtonBox::accepted, this, &open_dialog::accept);
    connect(buttons, &QDialogButtonBox::rejected, this, &QDialog::reject);
    connect(entries_->selectionModel(), &QItemSelectionModel::selectionChanged, this, &open_dialog::update_selection);
    connect(entries_, &QListView::doubleClicked, this, &open_dialog::enter_selected);
    connect(hidden, &QCheckBox::toggled, this, [this](bool show)
    {
        entries_->clearSelection();
        model_->setFilter(model_->filter().setFlag(QDir::Hidden, show));
        entries_->setFocus();
    });

    const QDir initial(directory);
    browse(initial.exists() && initial.isReadable() ? directory : QDir::homePath());
    ensurePolished();
    resize(QSize(600, 460).boundedTo(screen()->availableGeometry().size() * 0.9));
}

void open_dialog::browse(const QString& path)
{
    const QDir dir(path);
    if (!dir.exists() || !dir.isReadable())
    {
        QToolTip::showText(location_->mapToGlobal(location_->rect().bottomLeft()), "无法读取此文件夹", location_);
        return;
    }

    entries_->setRootIndex(model_->setRootPath(dir.absolutePath()));
    entries_->selectionModel()->clear();
    entries_->scrollToTop();
    up_->setEnabled(!dir.isRoot());
    update_selection();
    entries_->setFocus();
}

void open_dialog::go_up()
{
    QDir dir(model_->rootPath());
    if (dir.cdUp()) { browse(dir.absolutePath()); }
}

void open_dialog::update_selection()
{
    location_->setText(QDir::toNativeSeparators(model_->rootPath()));
    const auto selection = entries_->selectionModel()->selectedIndexes();
    selected_path_ = selection.isEmpty() ? model_->rootPath() : model_->filePath(selection.first());
    open_->setText(selection.isEmpty() ? "打开当前文件夹" : "打开");
}

void open_dialog::accept()
{
    const bool typed = location_->isModified();
    const QString path = typed ? QDir(model_->rootPath()).absoluteFilePath(QDir::fromNativeSeparators(location_->text())) : selected_path_;
    const QFileInfo target(path);
    if (path.isEmpty() || (typed && location_->text().isEmpty()) || !target.isReadable() ||
        !(target.isDir() || (target.isFile() && QDir::match(model_->nameFilters(), target.fileName()))))
    {
        QToolTip::showText(location_->mapToGlobal(location_->rect().bottomLeft()), "请选择可读取的图片或文件夹", location_);
        return;
    }
    selected_path_ = target.absoluteFilePath();
    QDialog::accept();
}

void open_dialog::enter_selected()
{
    if (!entries_->selectionModel()->hasSelection()) { return; }
    update_selection();
    if (QFileInfo(selected_path_).isDir()) { browse(selected_path_); }
    else { accept(); }
}

bool open_dialog::eventFilter(QObject* watched, QEvent* event)
{
    if (watched == entries_ && event->type() == QEvent::KeyPress)
    {
        const auto* key = static_cast<QKeyEvent*>(event);
        if (key->modifiers() == Qt::NoModifier || key->modifiers() == Qt::KeypadModifier)
        {
            // Qt 可能已将第一行设为当前行，但未选中。此时 Home 也要明确选中它。
            const bool selected = entries_->selectionModel()->hasSelection();
            const bool first = key->key() == Qt::Key_Home || (!selected && key->key() == Qt::Key_Down);
            const bool last = key->key() == Qt::Key_End || (!selected && key->key() == Qt::Key_Up);
            if (first || last)
            {
                const auto root = entries_->rootIndex();
                const int row = first ? 0 : model_->rowCount(root) - 1;
                const auto target = model_->index(row, 0, root);
                if (target.isValid())
                {
                    entries_->selectionModel()->setCurrentIndex(target, QItemSelectionModel::ClearAndSelect);
                    entries_->scrollTo(target);
                }
                return true;
            }
            if (key->key() == Qt::Key_Up && entries_->currentIndex().row() == 0)
            {
                entries_->selectionModel()->clear();
                return true;
            }
            switch (key->key())
            {
                case Qt::Key_Return:
                case Qt::Key_Enter: accept(); return true;
                case Qt::Key_Right: enter_selected(); return true;
                case Qt::Key_Left:
                case Qt::Key_Backspace: go_up(); return true;
                default: break;
            }
        }
    }
    return QDialog::eventFilter(watched, event);
}
