#include <X11/Xlib.h>
#include <X11/extensions/Xfixes.h>

#include <algorithm>
#include <cstdio>

int main()
{
    Display* display = XOpenDisplay(nullptr);
    if (!display)
    {
        return 1;
    }
    XFixesCursorImage* cursor = XFixesGetCursorImage(display);
    XCloseDisplay(display);
    if (!cursor)
    {
        return 1;
    }

    // 隐藏指针时，窗口系统仍可返回一张完全透明的光标图像。
    const auto* pixels = cursor->pixels;
    const bool visible =
        std::any_of(pixels, pixels + cursor->width * cursor->height, [](unsigned long pixel) { return (pixel & 0xff000000UL) != 0; });
    XFree(cursor);
    std::puts(visible ? "visible" : "hidden");
}
