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
        solver.add(assumptions);
        if (solver.check() != z3::sat)
        {
            passed = false;
            std::cerr << name << " 前提不可满足或未判定\n";
            return;
        }
        solver.add(!claim);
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

    const auto in_range = n > 0 && i >= 0 && i < n;
    const auto mirror = n - 1 - i;
    prove("倒序索引有效且两次倒序复原", in_range, mirror >= 0 && mirror < n && n - 1 - mirror == i);
    prove("倒序严格反转任意两项的次序", in_range && i < j && j < n, mirror > n - 1 - j);

    // 任意旧索引 j。路径用整数标识，允许不同项持有相同路径。
    const auto path = c.function("path", c.int_sort(), c.int_sort());
    const auto key = c.int_const("key");
    const auto matches = [&](const z3::expr& k) { return k >= 0 && k < n && path(k) == key; };
    const auto guess = z3::ite(j >= 0 && j < n && !matches(j), n - 1 - j, j);
    const auto result = z3::ite(matches(guess), guess, i);
    prove("有效的路径回退不会因错误提示选中其他文件", matches(i), matches(result));
    prove("命中倒序位置时无需线性查找", in_range && !matches(i) && matches(mirror) && j == i,
          guess == mirror && matches(guess));

    // 旧前缀 [0, i) 的查找结果为 first。加入一项后，任意匹配位置 j 都不早于新结果。
    const auto first = c.int_const("first");
    const auto previous = (first == -1 || (first < i && matches(first))) &&
                          z3::implies(j < i && matches(j), first >= 0 && first <= j);
    const auto found = z3::ite(first < 0 && matches(i), i, first);
    prove("增量索引保留最早的匹配位置", in_range && previous,
          (found == -1 || (found <= i && matches(found))) &&
          z3::implies(j <= i && matches(j), found >= 0 && found <= j));

    const auto a = c.int_const("a"), b = c.int_const("b"), d = c.int_const("d");
    const auto less = [&](auto x, auto u, auto y, auto v) { return x < y || (x == y && u < v); };
    prove("路径排名不同时恰有一个排序方向", i != j,
          less(a, i, b, j) != less(b, j, a, i));
    prove("按主键和路径依次比较具有传递性", less(a, i, b, j) && less(b, j, d, n), less(a, i, d, n));

    // 一维正交集在两个轴上分别成立，才有正面积。
    const auto lo = c.real_const("lo"), hi = c.real_const("hi");
    const auto left = c.real_const("left"), right = c.real_const("right");
    prove("可见区筛选等价于正长度交集", lo < hi && left < right,
          (hi > left && lo < right) == (max(lo, left) < min(hi, right)));
    prove("只接触视口边缘时交集长度为零", lo < hi && left < right && hi == left,
          max(lo, left) == min(hi, right));

    // 回放两个可以在应用中触发的反例，使用实现的界限和 IEEE 754 单精度。
    const auto before = min(10 + i * 41910, cap);
    const auto after = min(before + 41910, cap);
    prove("反例：Qt 极高单列的相邻卡片重叠", i == 47722, before == after && before + 41900 > cap + 50);
    const auto origin = c.fpa_val(320.46f), extent = c.fpa_val(272.0f);
    prove("反例：视口底边减顶边不能还原高度", c.bool_val(true),
          !z3::fp_eq((origin + extent) - origin, extent));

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
