use crate::{Action, catalog::name};
use eframe::egui::{self, Context, Ui};
use std::{
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{Arc, mpsc},
    task::{Poll, Wake, Waker},
};

struct Repaint(Context);

impl Wake for Repaint {
    fn wake(self: Arc<Self>) {
        self.0.request_repaint_of(egui::ViewportId::ROOT);
    }
}

pub enum Dialog {
    Picker(Pin<Box<dyn Future<Output = Option<rfd::FileHandle>>>>),
    Help,
    Confirm(PathBuf),
    Moving(mpsc::Receiver<(PathBuf, std::io::Result<()>)>),
    Error(String),
}

impl Dialog {
    pub fn picker(last_dir: &Path, folder: bool) -> Self {
        let mut dialog = rfd::AsyncFileDialog::new();
        if !last_dir.as_os_str().is_empty() {
            dialog = dialog.set_directory(last_dir);
        }
        if folder {
            Self::Picker(Box::pin(dialog.set_title("打开文件夹").pick_folder()))
        } else {
            Self::Picker(Box::pin(
                dialog
                    .set_title("打开图片")
                    .add_filter("图片", crate::catalog::FORMATS)
                    .pick_file(),
            ))
        }
    }

    pub fn move_to_trash(ctx: &Context, path: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        match std::thread::Builder::new()
            .name("trash".into())
            .spawn(move || {
                let result = crate::platform::trash(&path);
                if tx.send((path, result)).is_ok() {
                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                }
            }) {
            Ok(_) => Self::Moving(rx),
            Err(error) => Self::Error(error.to_string()),
        }
    }

    pub fn show(&mut self, ctx: &Context, preview: bool) -> Option<Action> {
        let modal = egui::Modal::new(egui::Id::new("dialog")).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 10.;
            ui.add_space(6.);
            match self {
                Self::Picker(dialog) => {
                    let waker = Waker::from(Arc::new(Repaint(ctx.clone())));
                    return match dialog
                        .as_mut()
                        .poll(&mut std::task::Context::from_waker(&waker))
                    {
                        Poll::Ready(Some(file)) => Some(Action::Open(file.path().to_owned())),
                        Poll::Ready(None) => Some(Action::Dismiss),
                        Poll::Pending => {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label("正在选择路径…");
                            });
                            None
                        }
                    };
                }
                Self::Moving(rx) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("正在移到回收站…");
                    });
                    return match rx.try_recv() {
                        Ok((path, result)) => Some(Action::TrashResult(path, result)),
                        Err(mpsc::TryRecvError::Empty) => None,
                        Err(mpsc::TryRecvError::Disconnected) => {
                            Some(Action::Notice("移到回收站时发生错误"))
                        }
                    };
                }
                Self::Help => shortcuts(ui, preview),
                Self::Confirm(path) => {
                    ui.set_max_width(460.);
                    ui.heading("移到回收站");
                    ui.label(format!("确认将 “{}” 移到回收站吗？", name(path)));
                }
                Self::Error(message) => {
                    ui.heading("操作失败");
                    ui.label(message.as_str());
                }
            }
            let result = ui
                .horizontal(|ui| {
                    if let Self::Confirm(path) = self {
                        if ui.button("取消").clicked() {
                            return Some(Action::Dismiss);
                        }
                        if ui.button("移到回收站").clicked() {
                            return Some(Action::ConfirmTrash(path.clone()));
                        }
                    } else if ui.button("关闭").clicked() {
                        return Some(Action::Dismiss);
                    }
                    None
                })
                .inner;
            ui.add_space(6.);
            result
        });
        if !matches!(self, Self::Picker(_) | Self::Moving(_)) && modal.should_close() {
            Some(Action::Dismiss)
        } else {
            modal.inner
        }
    }
}

fn shortcuts(ui: &mut Ui, preview: bool) {
    const GALLERY: &[(&str, &str)] = &[
        ("打开文件夹 / 图片", "Ctrl+O / Ctrl+Shift+O"),
        ("最近打开", "Ctrl+Alt+O、Alt+1…9"),
        ("选择图片", "方向键、Home / End"),
        ("打开选择", "Enter / Space"),
        ("滚动", "J / K、G / Shift+G"),
    ];
    const PREVIEW: &[(&str, &str)] = &[
        (
            "上一张 / 下一张",
            "H / L、← / →、Backspace / Space、鼠标侧键",
        ),
        ("首张 / 末张", "Home / End"),
        ("返回图库", "Q / Esc"),
        ("放大 / 缩小", "+ / -、Ctrl+滚轮"),
        ("翻图 / 滚动画面", "滚轮，图片完整显示时翻图"),
        ("原始大小 / 适应窗口", "双击"),
        ("适应窗口 / 1:1 / 适应宽度", "Ctrl+0 / Ctrl+1 / Ctrl+2"),
        ("左转 / 右转", "Ctrl+L / Ctrl+R"),
        ("水平 / 垂直翻转", "Ctrl+H / Ctrl+Shift+H"),
        ("幻灯片", "F5"),
        ("全屏", "F11 / F，鼠标移到顶部显示工具栏"),
    ];
    ui.heading("快捷键");
    egui::ScrollArea::both()
        .max_height(ui.ctx().content_rect().height() * 0.72)
        .show(ui, |ui| {
            egui::Grid::new("keys").spacing([18., 8.]).show(ui, |ui| {
                for (scope, rows) in [
                    ("图库", GALLERY),
                    ("预览", PREVIEW),
                    (
                        "通用",
                        &[("移到回收站", "Delete"), ("显示快捷键", "F1")][..],
                    ),
                ] {
                    if preview && scope == "图库" {
                        continue;
                    }
                    for (i, (action, keys)) in rows.iter().enumerate() {
                        ui.strong(if i == 0 { scope } else { "" });
                        ui.label(*action);
                        ui.label(*keys);
                        ui.end_row();
                    }
                }
            });
        });
}
