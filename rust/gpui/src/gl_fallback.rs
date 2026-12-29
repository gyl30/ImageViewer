use std::{env, ffi::OsStr, os::unix::process::CommandExt, process::Command};

use gpui::{GpuSpecs, Window};
use imageviewer_core::platform::x11;

const DISABLED: &str = "/dev/null";

// Mesa 23.2.1 的 Vulkan llvmpipe 在 32 位 X11 窗口上可能始终呈现黑帧。
// GL 同样可能报告 llvmpipe 设备名，但不会报告这个 Vulkan 驱动名。
fn needs_gl(gpu: &GpuSpecs, drivers: Option<&OsStr>, depth: impl FnOnce() -> Option<u8>) -> bool {
    gpu.is_software_emulated
        && gpu.driver_name == "llvmpipe"
        && gpu
            .driver_info
            .strip_prefix("Mesa 23.2.1")
            .is_some_and(|suffix| suffix.is_empty() || suffix.starts_with([' ', '-']))
        && drivers != Some(OsStr::new(DISABLED))
        && depth() == Some(32)
}

pub fn retry_if_needed(window: &Window) {
    let Some(gpu) = window.gpu_specs() else {
        return;
    };
    let drivers = env::var_os("VK_DRIVER_FILES").or_else(|| env::var_os("VK_ICD_FILENAMES"));
    if !needs_gl(&gpu, drivers.as_deref(), || {
        x11::window_id(window).and_then(x11::depth)
    }) {
        return;
    }

    // GPUI 0.3 固定启用 Vulkan 和 GL。只在替换进程中屏蔽 Vulkan，
    // 同时用屏蔽值阻止驱动忽略设置时反复重启。
    let mut command = Command::new("/proc/self/exe");
    let mut args = env::args_os();
    if let Some(name) = args.next() {
        command.arg0(name);
    }
    let error = command
        .args(args)
        .env_remove("VK_DRIVER_FILES")
        .env("VK_ICD_FILENAMES", DISABLED)
        .exec();
    eprintln!("无法切换到 OpenGL，{error}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_retry_known_vulkan_llvmpipe_on_32_bit_x11_once() {
        let mut gpu = GpuSpecs {
            is_software_emulated: true,
            device_name: "llvmpipe (LLVM 15.0.7, 256 bits)".into(),
            driver_name: "llvmpipe".into(),
            driver_info: "Mesa 23.2.1-1ubuntu3.1~22.04.4 (LLVM 15.0.7)".into(),
        };
        assert!(needs_gl(&gpu, None, || Some(32)));
        assert!(!needs_gl(&gpu, None, || Some(24)));
        assert!(!needs_gl(&gpu, None, || None));
        assert!(!needs_gl(&gpu, Some(OsStr::new(DISABLED)), || Some(32)));
        gpu.driver_info = "Mesa 23.2.10 (LLVM 15.0.7)".into();
        assert!(!needs_gl(&gpu, None, || Some(32)));
        gpu.driver_info = "Mesa 23.2.1 (LLVM 15.0.7)".into();
        assert!(needs_gl(&gpu, None, || Some(32)));
        gpu.is_software_emulated = false;
        assert!(!needs_gl(&gpu, None, || Some(32)));
        gpu.is_software_emulated = true;
        gpu.driver_name.clear();
        gpu.driver_info = "4.5 (Core Profile) Mesa 23.2.1-1ubuntu3.1~22.04.4".into();
        assert!(!needs_gl(&gpu, None, || Some(32)));
    }
}
