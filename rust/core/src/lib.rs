pub mod catalog;
pub mod icons;
pub mod layout;
pub mod media;
pub mod platform;
pub mod source;
pub mod theme;
pub mod thumbnails;
pub mod view;
pub mod viewer;
pub mod worker;

pub fn file_size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1048576 => format!("{:.1} KB", bytes as f64 / 1024.0),
        _ => format!("{:.2} MB", bytes as f64 / 1048576.0),
    }
}

pub fn startup_path() -> Option<std::path::PathBuf> {
    let mut args = std::env::args_os();
    let binary = std::path::PathBuf::from(args.next()?);
    let arg = args.next()?;
    match arg.to_str() {
        Some("-h" | "--help") => println!(
            "ImageViewer 轻量瀑布流图片浏览器\n用法  {} [图片或文件夹] [--help | --version]",
            binary.file_name().unwrap_or_default().to_string_lossy()
        ),
        Some("-V" | "-v" | "--version") => println!("ImageViewer {}", env!("CARGO_PKG_VERSION")),
        _ if args.next().is_none() && !arg.as_encoded_bytes().starts_with(b"-") => {
            return Some(std::path::absolute(&arg).unwrap_or_else(|_| arg.into()));
        }
        _ => {
            eprintln!("参数无效，请查看 --help");
            std::process::exit(2);
        }
    }
    std::process::exit(0)
}
