// 独立验证数学模型，不给桌面程序增加 Z3 依赖。运行方式见 docs/invariants.md。
#include <iostream>
#include <z3++.h>

int main()
{
    z3::context c;
    bool passed = true;
    const auto prove = [&](const char* name, const z3::expr& assumptions, const z3::expr& claim)
    {
        z3::solver solver(c);
        solver.add(assumptions && !claim);
        const auto result = solver.check();
        if (result == z3::unsat)
        {
            std::cout << "已证明 " << name << '\n';
            return;
        }
        passed = false;
        std::cerr << name << " " << result << '\n';
        if (result == z3::sat) { std::cerr << solver.get_model() << '\n'; }
    };
    const auto min = [](auto a, auto b) { return z3::ite(a < b, a, b); };
    const auto max = [](auto a, auto b) { return z3::ite(a > b, a, b); };

    // 量化任意一列。每次只更新最矮列，其他列高度不变。
    const auto top = c.int_const("top"), other = c.int_const("other"), height = c.int_const("h");
    const auto cap = c.int_val(2000000000);
    const auto next = min(top + height + 10, cap);
    prove("放置后下一张的顶边不会回退", top >= 10 && other >= top && top <= cap && height >= 1,
          min(other, next) >= top);
    const auto prefix = c.int_const("prefix"), bottom = c.int_const("bottom");
    prove("前缀最大底边覆盖此前每一张图片", bottom <= prefix, bottom <= max(prefix, top + height));
    const auto y = c.real_const("y"), radius = c.real_const("radius");
    const auto center = z3::to_real(top + bottom) / 2;
    prove("向前剪枝不会丢掉相邻列的等距或更近项",
          top < bottom && bottom <= prefix && radius >= 0 && prefix < y - radius, y - center > radius);
    prove("向后剪枝不会丢掉相邻列的等距或更近项",
          top < bottom && radius >= 0 && top > y + radius, center - y > radius);
    const auto n = c.int_const("n"), i = c.int_const("i"), j = c.int_const("j"), removed = c.int_const("removed");
    const auto valid = n > 1 && i >= 0 && i < n && removed >= 0 && removed < n;
    const auto shifted = z3::ite(i < removed, i, i - 1);
    const auto selected = z3::ite(i == removed, min(i, n - 2), shifted);
    prove("删除后补位索引仍有效", valid, selected >= 0 && selected < n - 1);
    prove("删除非当前项后仍指向原图", valid && i != removed,
          z3::ite(selected < removed, selected, selected + 1) == i);
    prove("删除不改变剩余图片的相对顺序", valid && i < j && j < n && i != removed && j != removed,
          shifted < z3::ite(j < removed, j, j - 1));
    const auto step = c.int_const("step");
    const auto moved = i + step;
    prove("翻页不会越界或绕回", n > 0 && i >= 0 && i < n && (step == -1 || step == 1),
          z3::ite(moved < 0 || moved >= n, i, moved) == min(n - 1, max(c.int_val(0), moved)));

    // 实数几何，浮点舍入另由实现层回归测试覆盖。
    const auto scale = c.real_const("scale"), target = c.real_const("target");
    const auto offset = c.real_const("offset"), anchor = c.real_const("anchor");
    const auto zoomed = anchor + (offset - anchor) * target / scale;
    prove("边界裁剪前缩放保持光标下的图像坐标", scale > 0 && target > 0,
          (anchor - zoomed) / target == (anchor - offset) / scale);
    const auto image = c.real_const("image"), area = c.real_const("area");
    const auto limit = max((image - area) / 2, c.real_val(0));
    const auto pos = min(limit, max(-limit, offset));
    prove("拖动后小图居中，大图不露出空白", image > 0 && area > 0,
          z3::ite(image <= area, pos == 0, pos - image / 2 <= -area / 2 && pos + image / 2 >= area / 2));
    return passed ? 0 : 1;
}
