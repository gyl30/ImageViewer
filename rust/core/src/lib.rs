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
    let mut options = true;
    let mut help = false;
    let mut version = false;
    let mut path = None;
    let mut multiple = false;
    for arg in args {
        if options {
            match arg.to_str() {
                Some("--") => {
                    options = false;
                    continue;
                }
                Some("-h" | "--help" | "--help-all") => {
                    help = true;
                    continue;
                }
                Some("-V" | "-v" | "--version") => {
                    version = true;
                    continue;
                }
                _ if arg != "-" && arg.as_encoded_bytes().starts_with(b"-") => {
                    eprintln!("未知选项“{}”，请查看 --help", arg.to_string_lossy());
                    std::process::exit(1);
                }
                _ => {}
            }
        }
        multiple |= path.replace(arg).is_some();
    }
    if version {
        println!("ImageViewer {}", env!("CARGO_PKG_VERSION"));
        std::process::exit(0);
    }
    if help || multiple {
        println!(
            "ImageViewer 轻量瀑布流图片浏览器\n用法  {} [选项] [--] [图片或文件夹]\n  -h, --help, --help-all  显示帮助\n  -v, --version           显示版本",
            binary.file_name().unwrap_or_default().to_string_lossy()
        );
        std::process::exit(if help { 0 } else { 2 });
    }
    path.map(|arg| std::path::absolute(&arg).unwrap_or_else(|_| arg.into()))
}
