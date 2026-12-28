pub mod catalog;
pub mod icons;
pub mod layout;
pub mod media;
pub mod picker;
pub mod platform;
pub mod source;
pub mod theme;
pub mod thumbnails;
pub mod view;
pub mod viewer;
pub mod worker;

pub fn file_size(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    if bytes < 1024 * 1024 {
        let tenths = (bytes * 10 + 512) / 1024;
        return format!("{}.{} KB", tenths / 10, tenths % 10);
    }
    let hundredths = (u128::from(bytes) * 100 + 524_288) / 1_048_576;
    format!("{}.{:02} MB", hundredths / 100, hundredths % 100)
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
