use std::{
    env,
    os::unix::process::CommandExt,
    panic,
    sync::atomic::{AtomicBool, Ordering},
};

static STARTED: AtomicBool = AtomicBool::new(false);

pub fn ready() {
    STARTED.store(true, Ordering::Relaxed);
}

// iced_wgpu 0.14 在创建窗口渲染器时没有暴露设备丢失回调。
// wgpu 27 在下一步创建图集视图时才报告失效的纹理。
fn startup_failure(message: &str) -> bool {
    let message = message.trim_end();
    message == "wgpu error: Out of Memory"
        || (message.starts_with("wgpu error: Validation Error")
            && message.ends_with("In Texture::create_view\n    Texture with 'iced_wgpu::image texture atlas' label is invalid"))
}

pub fn run<T>(start: impl FnOnce() -> T + panic::UnwindSafe) -> T {
    if env::var_os("ICED_BACKEND").is_some() {
        return start();
    }

    match panic::catch_unwind(start) {
        Ok(result) => result,
        Err(error) => {
            if !STARTED.load(Ordering::Relaxed)
                && error
                    .downcast_ref::<String>()
                    .is_some_and(|s| startup_failure(s))
            {
                eprintln!("Iced 初始化图形设备失败，改用软件渲染重试");
                let err = imageviewer_core::platform::restart_command()
                    .env("ICED_BACKEND", "tiny-skia")
                    .exec();
                eprintln!("无法切换到软件渲染，{err}");
            }
            panic::resume_unwind(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_only_known_wgpu_failures() {
        let lost = "wgpu error: Validation Error\n\nCaused by:\n  In Texture::create_view\n    Texture with 'iced_wgpu::image texture atlas' label is invalid\n\n";
        assert!(startup_failure(lost));
        assert!(startup_failure("wgpu error: Out of Memory\n"));
        assert!(!startup_failure(
            &lost.replace("image texture atlas", "other")
        ));
        assert!(!startup_failure(&lost.replace("create_view", "destroy")));
        assert!(!startup_failure("Out of Memory"));
    }
}
