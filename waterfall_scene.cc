#include <algorithm>
#include <cmath>
#include <limits>
#include <tuple>
#include <utility>
#include <QPixmap>
#include <QMenu>
#include <QClipboard>
#include <QApplication>
#include <QGraphicsSceneMouseEvent>
#include <QGraphicsView>
#include <QDebug>
#include <QPainter>
#include <QPalette>
#include <QActionGroup>
#include <QtConcurrent>
#include "image_workers.h"
#include "common_types.h"
#include "waterfall_scene.h"
#include "waterfall_item.h"
#ifdef __GLIBC__
#include <malloc.h>
#endif

// 须低于常见系统缩放档位间的最小比值（1.75 到 2 约为 1.14，2 到 2.25 为 1.125），
// 换屏才总能刷新；不足一成的放大肉眼难辨，不值得重载整屏缩略图。
static constexpr double kThumbnailRefreshRatio = 1.1;
static constexpr int kBottomPadding = 50;
// 视图坐标以 int 表示。单张图片的高度已受限，这里防止海量图片累加后溢出。
static constexpr int kMaxColumnHeight = 2'000'000'000;

struct column_grid
{
    int count = 1;
    int width = kMinColWidth;
};

static column_grid calculate_columns(int view_width)
{
    const int available_width = std::max(1, view_width - 2 * kItemMargin);
    column_grid grid;
    grid.count = std::max(1, available_width / (kMinColWidth + kColumnMargin));
    grid.width = (available_width - (grid.count - 1) * kColumnMargin) / grid.count;
    return grid;
}

// 把图片放进当前最矮的列，并更新该列高度。
static QRectF place_image(const QSize& original_size, int col_width, std::vector<int>& col_heights,
                          int max_step = kMaxColumnHeight)
{
    const auto min_itr = std::min_element(col_heights.begin(), col_heights.end());
    const int col = static_cast<int>(std::distance(col_heights.begin(), min_itr));
    const int x = kItemMargin + (col * (col_width + kColumnMargin));
    const int y = *min_itr;

    double ratio = 1.0;
    if (original_size.isValid() && original_size.width() > 0)
    {
        ratio = static_cast<double>(original_size.height()) / original_size.width();
    }
    const int natural = static_cast<int>(col_width * std::min(ratio, static_cast<double>(kMaxCardAspect)));
    const int h = std::clamp(natural, 1, std::max(1, max_step - kItemMargin));
    const int step = std::min(max_step, h + kItemMargin);
    if (y > kMaxColumnHeight - step) { return {}; }
    *min_itr += step;
    return QRectF(x, y, col_width, h);
}

static layout_result calculate_layout_job(const std::vector<QSize>& sizes, int view_width, int generation)
{
    layout_result result;
    result.view_width = view_width;
    result.generation = generation;
    result.input_count = sizes.size();

    if (sizes.empty() || view_width <= 0)
    {
        return result;
    }

    const column_grid grid = calculate_columns(view_width);
    result.rects.reserve(sizes.size());
    result.item_bottom_index.reserve(sizes.size());
    const auto layout = [&](int max_step)
    {
        result.col_heights.assign(grid.count, kItemMargin);
        result.rects.clear();
        result.item_bottom_index.clear();
        int bottom = 0;
        for (const auto& size : sizes)
        {
            const QRectF rect = place_image(size, grid.width, result.col_heights, max_step);
            if (!rect.isValid()) { return false; }
            bottom = std::max(bottom, static_cast<int>(rect.bottom()));
            result.rects.push_back(rect);
            result.item_bottom_index.push_back(bottom);
        }
        return true;
    };
    if (!layout(kMaxColumnHeight))
    {
        // 每组至多放置列数张，组内始终能选到不高于组前最高点的列。
        // 只在实际越界时重排，按组分配剩余坐标，优先保留至少一像素图高。
        const auto groups = 1 + (sizes.size() - 1) / grid.count;
        const int step = std::max<size_t>(1, (kMaxColumnHeight - kItemMargin) / groups);
        result.compact = true;
        // 连一像素都分不到的极端输入只展示可容纳的前缀，不反复调度同一批。
        layout(step);
    }

    result.max_height = *std::max_element(result.col_heights.begin(), result.col_heights.end());
    return result;
}

waterfall_scene::waterfall_scene(QObject* parent) : QGraphicsScene(parent)
{
    connect(&layout_watcher_, &QFutureWatcher<layout_result>::finished, this, &waterfall_scene::on_layout_finished);

    for (int i = 0; i < 20; ++i)
    {
        auto* item = new waterfall_item();
        addItem(item);
        item->setVisible(false);
        pool_.push(item);
    }
}

waterfall_scene::~waterfall_scene()
{
    if (layout_watcher_.isRunning())
    {
        layout_watcher_.cancel();
        layout_watcher_.waitForFinished();
    }
}

void waterfall_scene::clear_items()
{
    emit request_cancel_all();
    motion_clock_.invalidate();
    previous_viewport_ = {};
    page_direction_ = 0;
    prefetch_paths_.clear();
    screens_per_ms_ = 0;
    current_session_id_++;
    layout_generation_++;

    auto keys = active_items_.keys();
    for (int idx : keys)
    {
        recycle_item(active_items_.take(idx));
    }

    std::vector<layout_model>().swap(all_models_);
    image_paths_ = QStringList();
    path_rows_ = {};
    indexed_count_ = 0;
    std::vector<int>().swap(item_bottom_index_);
    col_heights_.clear();
    last_layout_index_ = 0;
    compact_layout_ = false;
    request_counter_ = 0;
    pending_view_width_ = 0;
    layout_view_width_ = 0;

    // 空矩形会恢复自动范围，把对象池的旧位置也算进去。
    setSceneRect(0, 0, 1, 1);
#ifdef __GLIBC__
    malloc_trim(0);
#endif
}

void waterfall_scene::reserve_images(qsizetype count)
{
    all_models_.reserve(count);
    image_paths_.reserve(count);
    item_bottom_index_.reserve(count);
}

void waterfall_scene::add_images(const QList<image_meta>& batch)
{
    for (const auto& image : batch)
    {
        image_paths_.append(image.path);
        all_models_.push_back({image.original_size, {}});
        item_bottom_index_.push_back(0);
    }
}

qsizetype waterfall_scene::index_of_path(const QString& path, qsizetype hint)
{
    const auto count = image_paths_.size();
    if (hint >= 0 && hint < count)
    {
        if (image_paths_.at(hint) == path) { return hint; }
        const auto mirror = count - 1 - hint;
        if (image_paths_.at(mirror) == path) { return mirror; }
    }
    // 预览顺序与图库不同才需要索引，扫描中只补齐追加的部分。
    if (indexed_count_ < count)
    {
        path_rows_.reserve(count);
        for (; indexed_count_ < count; ++indexed_count_)
        {
            auto& row = path_rows_[image_paths_.at(indexed_count_)];
            if (!row) { row = indexed_count_ + 1; }
        }
    }
    return path_rows_.value(path) - 1;
}

gallery_thumbnail waterfall_scene::thumbnail_for(const QString& path, qsizetype hint, image_version version)
{
    const auto* item = active_items_.value(index_of_path(path, hint));
    return item ? item->thumbnail(version) : gallery_thumbnail{};
}

bool waterfall_scene::focus_path(const QString& path, qsizetype hint)
{
    const auto index = index_of_path(path, hint);
    if (index < 0 || static_cast<size_t>(index) >= last_layout_index_ || views().isEmpty())
    {
        return false;
    }

    const QRectF target_rect = all_models_[index].layout_rect;

    QGraphicsView* view = views().first();
    const bool selected = selected_index() == index;
    if (selected)
    {
        // 长图中心在屏外时保留当前阅读位置，避免重新加载另一段缩略图。
        const auto viewport = view->mapToScene(view->viewport()->rect()).boundingRect();
        if (target_rect.height() > viewport.height() && viewport.intersects(target_rect) &&
            !viewport.contains(target_rect.center())) { return true; }
    }
    view->centerOn(target_rect.center());
    if (!selected) { select_only(index); }

    return true;
}

void waterfall_scene::select_only(int index)
{
    const QGraphicsView* view = views().first();
    update_viewport(view->mapToScene(view->viewport()->rect()).boundingRect());
    clearSelection();
    if (auto* item = active_items_.value(index, nullptr))
    {
        item->setSelected(true);
        item->setFocus(Qt::OtherFocusReason);
    }
}

int waterfall_scene::selected_index() const
{
    const auto items = selectedItems();
    const auto* item = items.isEmpty() ? nullptr : dynamic_cast<const waterfall_item*>(items.first());
    return item == nullptr ? -1 : item->get_index();
}

QString waterfall_scene::selected_path() const { return image_paths_.value(selected_index()); }

bool waterfall_scene::select_nearby(int index)
{
    if (views().isEmpty() || index < 0 || static_cast<size_t>(index) >= last_layout_index_)
    {
        return false;
    }
    QGraphicsView* view = views().first();
    constexpr int kEdgeMargin = kItemMargin;
    // 只滚动到刚好可见；比视口还高的图片对齐顶部。
    QRectF target = all_models_[index].layout_rect;
    target.setHeight(std::min<qreal>(target.height(), std::max(1, view->viewport()->height() - 2 * kEdgeMargin)));
    view->ensureVisible(target, 0, kEdgeMargin);
    select_only(index);
    return true;
}

int waterfall_scene::neighbor_index(int from, direction towards) const
{
    const QRectF origin = all_models_[from].layout_rect;
    const int count = static_cast<int>(last_layout_index_);
    const int sign = towards == direction::right || towards == direction::down ? 1 : -1;
    if (towards == direction::up || towards == direction::down)
    {
        // 放置顺序按顶边非递减，同列遇到的第一张就是目标。
        for (int i = from + sign; i >= 0 && i < count; i += sign)
        {
            const auto& rect = all_models_[i].layout_rect;
            if (rect.x() == origin.x() && rect.y() != origin.y()) { return i; }
        }
        return -1;
    }

    const int stride = current_col_width_ + kColumnMargin;
    const auto columns = std::min(count, static_cast<int>(col_heights_.size()));
    const auto target_x = origin.x() + sign * stride;
    if (target_x < kItemMargin || (columns && target_x >= kItemMargin + columns * stride)) { return -1; }

    // 删除后重排完成前可能缺列。只有找到紧邻列的候选，才可按纵向距离剪枝。
    const auto y = origin.center().y();
    qreal distance = std::numeric_limits<qreal>::infinity();
    std::tuple<qreal, qreal, int> best{distance, distance, -1};
    const auto consider = [&](int i)
    {
        const auto& rect = all_models_[i].layout_rect;
        const auto dx = sign * (rect.x() - origin.x());
        if (dx <= 0) { return; }
        best = std::min(best, std::make_tuple(dx, std::abs(rect.center().y() - y), i));
        if (dx == stride) { distance = std::get<1>(best); }
    };
    // 前缀最大底边包含跨行长图，不能仅看上一张卡片的底边。
    int left = from - 1, right = from + 1;
    while (true)
    {
        const bool before = left >= 0 && item_bottom_index_[left] >= y - distance;
        const bool after = right < count && all_models_[right].layout_rect.top() <= y + distance;
        if (!before && !after) { break; }
        if (before) { consider(left--); }
        if (after) { consider(right++); }
    }
    return std::get<2>(best);
}

void waterfall_scene::select_neighbor(direction towards)
{
    if (last_layout_index_ == 0 || views().isEmpty())
    {
        return;
    }
    const int current = selected_index();
    int target = -1;
    if (towards == direction::first || towards == direction::last)
    {
        target = towards == direction::first ? 0 : static_cast<int>(last_layout_index_) - 1;
    }
    else if (current >= 0)
    {
        target = neighbor_index(current, towards);
    }
    else
    {
        // 尚未选中时从当前画面里最靠前的图片开始，不跳离浏览位置。
        const QGraphicsView* view = views().first();
        const QRectF visible = view->mapToScene(view->viewport()->rect()).boundingRect();
        const auto end = all_models_.begin() + last_layout_index_;
        const auto it = std::lower_bound(all_models_.begin(), end, visible.top(),
                                         [](const layout_model& m, qreal y) { return m.layout_rect.top() < y; });
        if (it != end && it->layout_rect.top() < visible.bottom())
        {
            target = static_cast<int>(it - all_models_.begin());
        }
        if (target < 0)
        {
            const auto keys = active_items_.keys();
            target = keys.isEmpty() ? 0 : *std::min_element(keys.cbegin(), keys.cend());
        }
    }
    select_nearby(target);
}

std::optional<int> waterfall_scene::remove_image(const QString& path)
{
    // 删除会使后面的下标失效。没有索引时不为一次删除临时建表。
    const int index = static_cast<int>(indexed_count_ ? index_of_path(path) : image_paths_.indexOf(path));
    if (index < 0)
    {
        return std::nullopt;
    }

    // 进行中的布局仍按旧索引计算，使其失效；清空列高会让下次布局完整重排。
    layout_generation_++;
    col_heights_.clear();
    image_paths_.removeAt(index);
    path_rows_ = {};
    indexed_count_ = 0;
    all_models_.erase(all_models_.begin() + index);
    item_bottom_index_.erase(item_bottom_index_.begin() + index);
    if (static_cast<size_t>(index) < last_layout_index_)
    {
        --last_layout_index_;
    }

    waterfall_item* removed = active_items_.take(index);
    QHash<int, waterfall_item*> shifted;
    for (auto it = active_items_.cbegin(); it != active_items_.cend(); ++it)
    {
        const int new_index = it.key() > index ? it.key() - 1 : it.key();
        shifted.insert(new_index, it.value());
        if (new_index != it.key())
        {
            it.value()->bind_model(all_models_[new_index], new_index, image_paths_.at(new_index), current_col_width_,
                                   it.value()->get_request_id());
        }
    }
    active_items_.swap(shifted);
    if (removed != nullptr)
    {
        recycle_item(removed);
        emit request_cancel_batch({path});
    }

    if (all_models_.empty())
    {
        setSceneRect(0, 0, 1, 1);
        update();
        return index;
    }
    // 重排完成前保留其余卡片的旧位置，由 on_layout_finished 以此为锚点保持滚动位置。
    layout_models(layout_view_width_);
    return index;
}

void waterfall_scene::layout_models(int view_width)
{
    if (all_models_.empty() || view_width <= 0)
    {
        return;
    }

    layout_view_width_ = view_width;
    if (is_laying_out_)
    {
        pending_view_width_ = view_width;
        return;
    }

    const column_grid grid = calculate_columns(view_width);
    if (grid.width == current_col_width_ && col_heights_.size() == static_cast<size_t>(grid.count) &&
        (!compact_layout_ || last_layout_index_ == all_models_.size()))
    {
        size_t i = last_layout_index_;
        for (; i < all_models_.size(); ++i)
        {
            layout_model& model = all_models_[i];
            model.layout_rect = place_image(model.original_size, grid.width, col_heights_);
            if (!model.layout_rect.isValid()) { break; }
            const int previous_bottom = i == 0 ? 0 : item_bottom_index_[i - 1];
            item_bottom_index_[i] = std::max(previous_bottom, static_cast<int>(model.layout_rect.bottom()));
        }
        if (i == all_models_.size())
        {
            last_layout_index_ = i;
            // 列宽不变时视口宽度仍可能差几个像素，场景范围需要同步。
            const int max_height = *std::max_element(col_heights_.begin(), col_heights_.end());
            setSceneRect(0, 0, view_width, max_height + kBottomPadding);
            if (!views().isEmpty())
            {
                update_viewport(views().first()->mapToScene(views().first()->viewport()->rect()).boundingRect());
            }
            return;
        }
        col_heights_.clear();
    }

    std::vector<QSize> sizes;
    sizes.reserve(all_models_.size());
    for (const auto& m : all_models_)
    {
        sizes.push_back(m.original_size);
    }

    QFuture<layout_result> future =
        QtConcurrent::run(image_workers(), calculate_layout_job, std::move(sizes), view_width, layout_generation_);

    is_laying_out_ = true;
    layout_watcher_.setFuture(future);
}

void waterfall_scene::on_layout_finished()
{
    layout_result result = layout_watcher_.future().takeResult();
    is_laying_out_ = false;
    const int next_width = std::exchange(pending_view_width_, 0);

    if (result.generation != layout_generation_)
    {
        if (next_width > 0 && !all_models_.empty())
        {
            layout_models(next_width);
        }
        return;
    }

    if (next_width > 0 && next_width != result.view_width)
    {
        layout_models(next_width);
        return;
    }

    QGraphicsView* view = views().isEmpty() ? nullptr : views().first();
    int anchor = -1;
    qreal image_fraction = 0;
    qreal viewport_fraction = 0;
    if (view != nullptr)
    {
        const QRectF visible = view->mapToScene(view->viewport()->rect()).boundingRect();
        std::pair<qreal, qreal> distance{std::numeric_limits<qreal>::max(), std::numeric_limits<qreal>::max()};
        bool anchor_selected = false;
        for (auto it = active_items_.cbegin(); it != active_items_.cend(); ++it)
        {
            const QRectF rect = all_models_[it.key()].layout_rect;
            // 长图贯穿视口时，以正在阅读的行定位，避免换列后跳到另一张的中间。
            const bool spans_view = rect.top() <= visible.top() && rect.bottom() >= visible.bottom();
            const std::pair<qreal, qreal> candidate{spans_view ? 0 : std::abs(rect.center().y() - visible.center().y()),
                                                   std::abs(rect.center().x() - visible.center().x())};
            const bool selected = it.value()->isSelected();
            const bool visible_anchor = rect.intersects(visible) ||
                (selected && rect.bottom() > visible.top() && rect.top() < visible.bottom());
            if (visible_anchor &&
                ((selected && !anchor_selected) || (selected == anchor_selected &&
                 (candidate < distance || (candidate == distance && it.key() < anchor)))))
            {
                anchor = it.key();
                distance = candidate;
                anchor_selected = selected;
                image_fraction = std::clamp((visible.center().y() - rect.top()) / rect.height(), 0.0, 1.0);
                viewport_fraction = (rect.top() + image_fraction * rect.height() - visible.top()) / visible.height();
            }
        }
    }

    size_t count = std::min(result.rects.size(), all_models_.size());

    for (size_t i = 0; i < count; ++i)
    {
        all_models_[i].layout_rect = result.rects[i];
        item_bottom_index_[i] = result.item_bottom_index[i];
    }

    col_heights_ = std::move(result.col_heights);
    compact_layout_ = result.compact;

    current_col_width_ = static_cast<int>(result.rects.empty() ? kMinColWidth : (result.rects[0].width()));
    last_layout_index_ = count;

    for (auto it = active_items_.begin(); it != active_items_.end(); ++it)
    {
        waterfall_item* item = it.value();
        item->bind_model(all_models_[it.key()], it.key(), image_paths_.at(it.key()), current_col_width_, item->get_request_id());
    }

    if (result.input_count < all_models_.size())
    {
        layout_models(result.view_width);
    }
    else
    {
        setSceneRect(0, 0, result.view_width, result.max_height + kBottomPadding);
    }
    if (view != nullptr)
    {
        if (anchor >= 0 && static_cast<size_t>(anchor) < count)
        {
            // 同一代图库内索引身份稳定；完成前再取锚点，保留布局期间的新滚动位置。
            const QRectF rect = all_models_[anchor].layout_rect;
            const qreal height = view->mapToScene(view->viewport()->rect()).boundingRect().height();
            view->centerOn(sceneRect().center().x(), rect.top() + image_fraction * rect.height() +
                           (0.5 - viewport_fraction) * height);
        }
        update_viewport(view->mapToScene(view->viewport()->rect()).boundingRect());
    }
}

static QRect source_rows(const layout_model& model, const QRectF& viewport, qreal before, qreal after);

void waterfall_scene::update_viewport(const QRectF& visible_rect)
{
    if (all_models_.empty())
    {
        return;
    }

    const auto delta = visible_rect.top() - previous_viewport_.top();
    const auto elapsed = motion_clock_.isValid() ? motion_clock_.elapsed() : 0;
    const bool same_size = previous_viewport_.size() == visible_rect.size();
    const bool continuous = same_size && std::abs(delta) < visible_rect.height();
    const bool full_page = same_size && visible_rect.height() > 0 && std::abs(delta) == visible_rect.height();
    page_direction_ = full_page ? (delta < 0 ? -1 : 1) : 0;
    screens_per_ms_ = continuous && elapsed > 0 && elapsed < 200 ? delta / (elapsed * visible_rect.height()) : 0;
    motion_clock_.start();
    previous_viewport_ = visible_rect;

    int top_y = static_cast<int>(visible_rect.top());
    int bottom_y = static_cast<int>(visible_rect.bottom());

    // 前缀最大底边保证二分有序，也能找到跨越多行的长图。
    const auto laid_out_end = item_bottom_index_.begin() + last_layout_index_;
    auto it_start = std::upper_bound(item_bottom_index_.begin(), laid_out_end, top_y);
    int start_idx = static_cast<int>(std::distance(item_bottom_index_.begin(), it_start));

    int end_idx = start_idx;
    for (; end_idx < static_cast<int>(last_layout_index_); ++end_idx)
    {
        if (all_models_[end_idx].layout_rect.top() > bottom_y)
        {
            break;
        }
    }

    QSet<int> needed_indices;
    auto paths_to_cancel = std::exchange(prefetch_paths_, {});

    for (int i = start_idx; i < end_idx; ++i)
    {
        const auto& model = all_models_[i];
        auto* active = active_items_.value(i, nullptr);
        // 变窄时旧列可能暂时移出横向视口，保留选中卡片直到重排应用。
        const bool keep_anchor = sceneRect().width() != visible_rect.width() && active != nullptr &&
                                 active->isSelected() && model.layout_rect.bottom() > visible_rect.top() &&
                                 model.layout_rect.top() < visible_rect.bottom();
        if (!visible_rect.intersects(model.layout_rect) && !keep_anchor)
        {
            continue;
        }

        needed_indices.insert(i);

        if (active)
        {
            if (active->cancel_outside(source_rows(model, visible_rect, 0, 0))) { paths_to_cancel.append(active->get_path()); }
            continue;
        }

        waterfall_item* item = obtain_item();
        item->bind_model(model, i, image_paths_.at(i), current_col_width_, 0);
        active_items_.insert(i, item);
    }

    auto current_keys = active_items_.keys();
    for (int idx : current_keys)
    {
        if (!needed_indices.contains(idx))
        {
            waterfall_item* item = active_items_.take(idx);
            paths_to_cancel.append(item->get_path());
            recycle_item(item);
        }
    }

    if (!paths_to_cancel.isEmpty())
    {
        emit request_cancel_batch(paths_to_cancel);
    }
    request_visible_images(visible_rect, request_mode::viewport_changed);
}

// 按原图宽度映射，避免高度被卡片上限截断时选错行。上下预留滚动空间。
static QRect source_rows(const layout_model& model, const QRectF& viewport, qreal before, qreal after)
{
    const QRectF card = model.layout_rect;
    const auto size = model.original_size;
    if (size.isEmpty() || card.isEmpty()) { return {}; }
    const qreal ratio = size.width() / card.width();
    const auto rows = [&](qreal y) { return std::clamp((y - card.top()) * ratio, 0.0, qreal(size.height())); };
    const int top = qFloor(rows(viewport.top() - before * viewport.height()));
    const int bottom = qCeil(rows(viewport.bottom() + after * viewport.height()));
    return QRect(0, top, size.width(), bottom - top);
}

static QRect thumbnail_band(const layout_model& model, const QRectF& viewport, QSize target, const QRect& previous, qreal lead)
{
    const bool incremental = use_band_reader(model.original_size);
    if (target.height() < (incremental ? 2400 : 4096) || model.layout_rect.height() < 3 * viewport.height()) { return {}; }
    // 连续阅读越过首段时转为整图，避免每隔一屏就从头解码。跨段跳转仍按需读取。
    if (!incremental && !previous.isEmpty() && previous.intersects(source_rows(model, viewport, 0, 0))) { return {}; }
    // 首段优先填满各列，继续滚动时再加大前方的预读范围。
    const bool first = viewport.top() <= model.layout_rect.top();
    const auto ahead = std::max(std::abs(lead), first ? 0.28 : 0.68);
    auto area = incremental ? source_rows(model, viewport, lead < 0 ? ahead : 0.20, lead < 0 ? 0.20 : ahead)
                            : source_rows(model, viewport, 1, 3);
    if (area.isEmpty() || area.height() == model.original_size.height()) { return {}; }
    // 按原图宽度划分固定单元，连续缺块合并读取。每个边界都对齐 JPEG 宏块。
    const int block = incremental ? (std::min(model.original_size.width(), 4096) + 15) / 16 * 16 : 16;
    area.setTop(area.top() / block * block);
    area.setBottom(int(std::min<qint64>(model.original_size.height(), (area.bottom() / block + 1LL) * block)) - 1);
    return area;
}

static int thumbnail_width(const layout_model& model, qreal dpr)
{
    return std::max(1, qRound(model.layout_rect.width() * dpr));
}

static QSize thumbnail_size(const layout_model& model, int column)
{
    const int original_width = std::max(1, model.original_size.width());
    const int width = std::min(column, original_width);
    const qint64 height = (qint64{width} * model.original_size.height() + original_width - 1) / original_width;
    return QSize(width, std::clamp<qint64>(height, 1, qint64{column} * kMaxCardAspect));
}

void waterfall_scene::prefetch_next_page(qreal dpr)
{
    if (!page_direction_ || !prefetch_paths_.isEmpty()) { return; }
    const auto next = previous_viewport_.translated(0, page_direction_ * previous_viewport_.height());
    const auto end = item_bottom_index_.begin() + last_layout_index_;
    const auto first = std::upper_bound(item_bottom_index_.begin(), end, next.top());
    // 只预热缓存，不创建屏外卡片。改变方向或跳页时与移出视口的请求一起取消。
    QList<load_task> tasks;
    for (int i = int(first - item_bottom_index_.begin()); i < int(last_layout_index_) && tasks.size() < 2; ++i)
    {
        const auto& model = all_models_[i];
        if (model.layout_rect.top() >= next.bottom()) { break; }
        if (active_items_.contains(i) || !model.layout_rect.intersects(next)) { continue; }
        const auto size = thumbnail_size(model, thumbnail_width(model, dpr));
        const auto region = thumbnail_band(model, next, size, {}, page_direction_);
        tasks.append({++request_counter_, image_paths_.at(i), size, current_session_id_, model.original_size, region});
        prefetch_paths_.append(image_paths_.at(i));
    }
    if (!tasks.isEmpty()) { emit request_load_batch(tasks); }
}

void waterfall_scene::request_visible_images(const QRectF& visible_rect, request_mode mode)
{
    int available = kMaxThumbnailTasks;
    const qreal dpr = views().isEmpty() ? 1.0 : views().first()->devicePixelRatioF();
    std::vector<int> pending;
    std::vector<int> ahead;
    for (auto it = active_items_.begin(); it != active_items_.end(); ++it)
    {
        const auto* item = it.value();
        const auto state = item->state();
        if (state == waterfall_item::load_state::loading || state == waterfall_item::load_state::refreshing)
        {
            --available;
            if (mode == request_mode::viewport_changed) { pending.push_back(it.key()); }
            continue;
        }
        const auto& model = all_models_[it.key()];
        if (!model.layout_rect.intersects(visible_rect) || state == waterfall_item::load_state::failed) { continue; }
        // 比较请求宽度，避免解码器返回偏小的图片时重复加载。
        const bool enlarge = thumbnail_width(model, dpr) > item->requested_width() * kThumbnailRefreshRatio &&
                             item->pixmap().width() < model.original_size.width();
        const auto region = item->displayed_region();
        const bool incremental = use_band_reader(model.original_size);
        const auto margin = incremental ? 0.08 : 0.5;
        // 整页阅读时让下一屏也落在已解码的行内，跳转和连续滚动仍按原来的小范围预读。
        const auto lead = page_direction_ && incremental ? qreal(page_direction_) :
            std::clamp(screens_per_ms_ * item->decode_ms(), -0.20, 0.20);
        const bool near_edge = !region.isEmpty() && !region.contains(
            source_rows(model, visible_rect, std::max(margin, -lead), std::max(margin, lead)));
        if (state == waterfall_item::load_state::empty || enlarge || near_edge)
        {
            pending.push_back(it.key());
        }
        else if (incremental && !region.isEmpty() && visible_rect.top() == 0 &&
                 model.layout_rect.height() >= 4 * visible_rect.height() &&
                 !region.contains(source_rows(model, visible_rect, 0, 1)))
        {
            ahead.push_back(it.key());
        }
    }
    qreal lead = page_direction_ ? page_direction_ : screens_per_ms_;
    if (pending.empty() && available == kMaxThumbnailTasks && !ahead.empty() && visible_rect == previous_viewport_)
    {
        // 首屏各列到齐后，按第一次翻页的目标边界续读，保持首屏的采样不变。
        pending.swap(ahead);
        lead = 2;
    }
    if (pending.empty())
    {
        if (available == kMaxThumbnailTasks && visible_rect == previous_viewport_) { prefetch_next_page(dpr); }
        return;
    }
    if (available <= 0 && mode == request_mode::replenish) { return; }
    // 整屏都是长图时，先启动像素较多的列，避免最大的任务最后才开始。
    const bool all_long = std::all_of(pending.cbegin(), pending.cend(), [&](int index)
    {
        const auto& model = all_models_[index];
        return use_band_reader(model.original_size) && model.layout_rect.height() >= 3 * visible_rect.height();
    });
    std::sort(pending.begin(), pending.end(), [&](int left, int right)
    {
        const auto& a = all_models_[left].layout_rect;
        const auto& b = all_models_[right].layout_rect;
        const bool a_visible = a.intersects(visible_rect);
        const bool b_visible = b.intersects(visible_rect);
        if (a_visible != b_visible)
        {
            return a_visible;
        }
        if (all_long)
        {
            const auto pixels = [](QSize size) { return qint64{size.width()} * size.height(); };
            const auto lhs = pixels(all_models_[left].original_size);
            const auto rhs = pixels(all_models_[right].original_size);
            if (lhs != rhs) { return lhs > rhs; }
        }
        return std::abs(a.center().y() - visible_rect.center().y()) <
               std::abs(b.center().y() - visible_rect.center().y());
    });
    QList<load_task> tasks;
    QList<quint64> priority;
    for (int index : pending)
    {
        auto* item = active_items_[index];
        if (item->state() == waterfall_item::load_state::loading || item->state() == waterfall_item::load_state::refreshing)
        {
            priority.append(item->get_request_id());
            continue;
        }
        if (available <= 0)
        {
            continue;
        }
        --available;
        const auto& model = all_models_[index];
        const quint64 id = ++request_counter_;
        const int column = thumbnail_width(model, dpr);
        const auto size = thumbnail_size(model, column);
        const auto region = thumbnail_band(model, visible_rect, size, item->displayed_region(), lead);
        const auto missing = item->start_request(id, column, region);
        tasks.append({id, image_paths_.at(index), size, current_session_id_, model.original_size, missing});
        priority.append(id);
    }
    if (!tasks.isEmpty())
    {
        emit request_load_batch(tasks);
    }
    if (mode == request_mode::viewport_changed && !priority.isEmpty())
    {
        emit request_prioritize_batch(priority);
    }
}

waterfall_item* waterfall_scene::obtain_item()
{
    if (!pool_.isEmpty())
    {
        waterfall_item* item = pool_.pop();

        return item;
    }
    auto* item = new waterfall_item();
    addItem(item);
    return item;
}

void waterfall_scene::recycle_item(waterfall_item* item)
{
    if (item == nullptr)
    {
        return;
    }
    if (item == focusItem())
    {
        // 场景未激活时 clearFocus() 不生效，只有移出场景才会清除保留的焦点，避免换绑后聚焦到其他图片。
        removeItem(item);
        addItem(item);
    }
    item->reset();
    pool_.push(item);
}

void waterfall_scene::on_preview(const load_task& task, const QImage& image)
{
    if (task.session_id != current_session_id_) { return; }
    for (auto* item : std::as_const(active_items_))
    {
        if (item->get_request_id() == task.id && item->get_path() == task.path)
        {
            item->set_preview(task.clip, QPixmap::fromImage(image));
            return;
        }
    }
}

void waterfall_scene::on_image_loaded(quint64 id, const QString& path, const QImage& image, int session_id,
                                      image_loader::thumbnail_source source, image_version version, QRect clip)
{
    if (session_id != current_session_id_)
    {
        return;
    }

    for (auto it = active_items_.begin(); it != active_items_.end(); ++it)
    {
        waterfall_item* item = it.value();
        if (item->get_request_id() == id && item->get_path() == path)
        {
            if (source == image_loader::thumbnail_source::decoded && !clip.isEmpty()) { item->record_decode_time(); }
            item->set_pixmap_safe(source == image_loader::thumbnail_source::failed ? QPixmap() : QPixmap::fromImage(image), version, clip);
            if (!views().isEmpty())
            {
                auto* view = views().first();
                request_visible_images(view->mapToScene(view->viewport()->rect()).boundingRect(), request_mode::replenish);
            }
            return;
        }
    }
}

QStringList waterfall_scene::get_all_paths() const
{
    return image_paths_;
}

void waterfall_scene::set_sort_state(int mode, bool descending)
{
    sort_mode_ = mode;
    sort_descending_ = descending;
}

void waterfall_scene::mouseDoubleClickEvent(QGraphicsSceneMouseEvent* event)
{
    QGraphicsItem* item = itemAt(event->scenePos(), QTransform());
    auto* wf_item = dynamic_cast<waterfall_item*>(item);
    if (wf_item != nullptr)
    {
        emit image_double_clicked(wf_item->get_path());
    }
    QGraphicsScene::mouseDoubleClickEvent(event);
}

void waterfall_scene::copy_path(const QString& path)
{
    if (path.isEmpty()) { return; }
    QGuiApplication::clipboard()->setText(path);
    emit path_copied();
}

void waterfall_scene::contextMenuEvent(QGraphicsSceneContextMenuEvent* event)
{
    event->accept();
    auto* item = dynamic_cast<waterfall_item*>(itemAt(event->scenePos(), QTransform()));
    if (!item)
    {
        emit gallery_menu_requested(event->screenPos());
        return;
    }

    // 菜单打开期间，卡片可能被回收并绑定到其他图片。
    const QString path = item->get_path();
    clearSelection();
    item->setSelected(true);
    item->setFocus(Qt::MouseFocusReason);

    QMenu menu;
    menu.addAction("预览", this, [this, path]() { emit image_double_clicked(path); });
    menu.addAction("复制路径", this, [this, path]() { copy_path(path); });
    menu.addAction("定位文件", this, [this, path]() { emit request_reveal_path(path); });
    menu.addSeparator();
    menu.addAction("移到回收站", this, [this, path]() { emit request_move_to_trash(path); });
    menu.exec(event->screenPos());
}

QMenu* waterfall_scene::create_sort_menu(QWidget* parent)
{
    auto* sort_menu = new QMenu("排序", parent);
    sort_menu->setObjectName("sort_menu");
    auto* sort_group = new QActionGroup(sort_menu);
    sort_group->setExclusive(true);
    const QStringList sort_names{"文件名", "修改时间", "文件大小"};
    for (int mode = 0; mode < sort_names.size(); ++mode)
    {
        QAction* action = sort_menu->addAction(sort_names.at(mode));
        action->setCheckable(true);
        connect(sort_menu, &QMenu::aboutToShow, action, [this, action, mode]() { action->setChecked(sort_mode_ == mode); });
        sort_group->addAction(action);
        connect(action, &QAction::triggered, this, [this, mode]()
        {
            emit request_sort(mode, sort_descending_);
        });
    }
    sort_menu->addSeparator();
    QAction* descending = sort_menu->addAction("倒序");
    descending->setCheckable(true);
    connect(sort_menu, &QMenu::aboutToShow, descending, [this, descending]() { descending->setChecked(sort_descending_); });
    connect(descending, &QAction::triggered, this, [this](bool checked)
    {
        emit request_sort(sort_mode_, checked);
    });
    return sort_menu;
}
