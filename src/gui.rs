#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(not(windows))]
use eframe::egui;
use egui::{Align2, Color32, FontId, Rect, RichText, Stroke, StrokeKind, vec2};
use pptx_squash::Report;
use std::{path::PathBuf, sync::mpsc, time::Duration};

const INK: Color32 = Color32::from_rgb(27, 41, 56);
const MUTED: Color32 = Color32::from_rgb(83, 101, 117);
const TEAL: Color32 = Color32::from_rgb(0, 114, 105);
const PALE: Color32 = Color32::from_rgb(234, 247, 244);

fn system_cjk_font_data() -> Option<Vec<u8>> {
    #[cfg(target_os = "windows")]
    let candidates = {
        let windir = std::env::var_os("WINDIR").map(std::path::PathBuf::from);
        let mut paths = vec![
            std::path::PathBuf::from("C:/Windows/Fonts/msyh.ttc"),
            std::path::PathBuf::from("C:/Windows/Fonts/simhei.ttf"),
            std::path::PathBuf::from("C:/Windows/Fonts/Deng.ttf"),
        ];
        if let Some(windir) = windir {
            paths.insert(0, windir.join("Fonts/msyh.ttc"));
        }
        paths
    };
    #[cfg(target_os = "macos")]
    let candidates = vec![
        std::path::PathBuf::from("/System/Library/Fonts/PingFang.ttc"),
        std::path::PathBuf::from("/System/Library/Fonts/STHeiti Medium.ttc"),
        std::path::PathBuf::from("/System/Library/Fonts/Supplemental/Songti.ttc"),
    ];
    #[cfg(target_os = "linux")]
    let candidates = {
        let mut paths = Vec::new();
        if let Ok(output) = std::process::Command::new("fc-match")
            .args(["-f", "%{file}", ":lang=zh"])
            .output()
            && output.status.success()
        {
            let path = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            if !path.is_empty() {
                paths.push(std::path::PathBuf::from(path));
            }
        }
        paths.extend(
            [
                "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
                "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
                "/usr/share/fonts/opentype/noto/NotoSansCJKsc-Regular.otf",
                "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
                "/usr/share/fonts/truetype/arphic/uming.ttc",
            ]
            .into_iter()
            .map(std::path::PathBuf::from),
        );
        paths
    };

    candidates
        .into_iter()
        .find_map(|path| std::fs::read(path).ok())
}

fn install_system_cjk_font(ctx: &egui::Context) {
    let Some(data) = system_cjk_font_data() else {
        eprintln!("未找到系统中文字体，中文字符可能无法显示。请安装中文字体后重启。");
        return;
    };

    let mut fonts = egui::FontDefinitions::default();
    const NAME: &str = "System CJK";
    fonts
        .font_data
        .insert(NAME.into(), egui::FontData::from_owned(data).into());
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        if let Some(fallbacks) = fonts.families.get_mut(&family)
            && !fallbacks.iter().any(|name| name == NAME)
        {
            fallbacks.push(NAME.into());
        }
    }
    ctx.set_fonts(fonts);
}

const TITLE: &str = concat!("PPTX Squash ", env!("CARGO_PKG_VERSION"));

fn viewport() -> egui::ViewportBuilder {
    egui::ViewportBuilder::default()
        .with_title(TITLE)
        .with_inner_size([538., 458.])
        .with_min_inner_size([480., 458.])
        .with_drag_and_drop(true)
}

fn create_app(ctx: &egui::Context) -> App {
    install_system_cjk_font(ctx);
    ctx.set_visuals(egui::Visuals::light());
    let mut app = App::default();
    if let Some(path) = std::env::args_os().nth(1) {
        app.select(path.into());
    }
    app
}

#[cfg(not(windows))]
fn main() -> eframe::Result {
    eframe::run_native(
        TITLE,
        eframe::NativeOptions {
            viewport: viewport(),
            ..Default::default()
        },
        Box::new(|cc| Ok(Box::new(create_app(&cc.egui_ctx)))),
    )
}

// Windows cloud desktops may expose neither a graphics adapter nor modern OpenGL.
// Draw directly into a software surface with GDI presentation on every Windows host.
#[cfg(windows)]
fn main() {
    let config =
        egui_software_backend::SoftwareBackendAppConfiguration::new().viewport_builder(viewport());
    if let Err(error) =
        egui_software_backend::run_app_with_software_backend(config, |ctx| create_app(&ctx))
    {
        rfd::MessageDialog::new()
            .set_title(TITLE)
            .set_level(rfd::MessageLevel::Error)
            .set_description(format!(
                "无法启动窗口。请确认已登录交互式 Windows 桌面。\n{error:?}"
            ))
            .show();
    }
}

#[derive(Default)]
struct App {
    options: pptx_squash::Options,
    input: Option<PathBuf>,
    output: Option<PathBuf>,
    worker: Option<mpsc::Receiver<Result<Report, String>>>,
    result: Option<Result<Report, String>>,
}

fn size(bytes: u64) -> String {
    if bytes >= 1 << 20 {
        format!("{:.2} MB", bytes as f64 / 1048576.)
    } else {
        format!("{:.1} KB", bytes as f64 / 1024.)
    }
}

impl App {
    fn select(&mut self, path: PathBuf) {
        if !path.is_file()
            || !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("pptx"))
        {
            self.result = Some(Err("请选取一个 .pptx 文件".into()));
            return;
        }
        let mut name = path.file_stem().unwrap().to_owned();
        name.push(".squashed.pptx");
        self.output = Some(path.with_file_name(name));
        self.input = Some(path);
        self.result = None;
    }

    fn start(&mut self, ctx: egui::Context) {
        let (Some(input), Some(output)) = (self.input.clone(), self.output.clone()) else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        self.worker = Some(rx);
        self.result = None;
        let options = self.options;
        std::thread::spawn(move || {
            let result =
                pptx_squash::squash_with_options(input, output, options).map_err(|e| e.to_string());
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    fn picker(&mut self, ui: &mut egui::Ui) {
        let hovering = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 148.), egui::Sense::click());
        let hot = hovering || response.hovered();
        let painter = ui.painter();
        painter.rect(
            rect,
            14,
            if hot {
                Color32::from_rgb(216, 241, 236)
            } else {
                PALE
            },
            Stroke::new(
                1_f32,
                if hot {
                    TEAL
                } else {
                    Color32::from_rgb(175, 217, 209)
                },
            ),
            StrokeKind::Inside,
        );
        let c = rect.center_top() + vec2(0., 40.);
        let card = Rect::from_center_size(c, vec2(44., 34.));
        painter.rect_filled(
            card.translate(vec2(5., -5.)),
            5,
            Color32::from_rgb(132, 201, 187),
        );
        painter.rect_filled(card, 5, TEAL);
        painter.line_segment(
            [c + vec2(-13., -7.), c + vec2(13., -7.)],
            Stroke::new(2_f32, Color32::WHITE),
        );
        painter.rect_filled(
            Rect::from_min_size(c + vec2(-13., -1.), vec2(10., 10.)),
            2,
            Color32::WHITE,
        );
        for y in [0., 6.] {
            painter.line_segment(
                [c + vec2(2., y), c + vec2(13., y)],
                Stroke::new(2_f32, Color32::WHITE),
            );
        }
        let title = self
            .input
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|p| p.to_string_lossy())
            .unwrap_or("拖入 PPTX 文件，或点击选择".into());
        let galley = painter.layout(
            title.to_string(),
            FontId::proportional(18.),
            INK,
            f32::INFINITY,
        );
        let pos = rect.center_top() + vec2(-galley.size().x / 2., 73.);
        painter
            .with_clip_rect(rect.shrink(10.))
            .galley(pos, galley, INK);
        let sub = self
            .input
            .as_ref()
            .and_then(|p| p.metadata().ok())
            .map(|m| format!("{}   ·   点击重新选择", size(m.len())))
            .unwrap_or("支持 PowerPoint 演示文稿 (.pptx)".into());
        painter.text(
            rect.center_top() + vec2(0., 116.),
            Align2::CENTER_CENTER,
            sub,
            FontId::proportional(14.),
            MUTED,
        );
        if response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("PowerPoint", &["pptx"])
                .pick_file()
        {
            self.select(path);
        }
    }
}

#[cfg(not(windows))]
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.prepare(ctx);
        panel().show(ctx, |ui| self.content(ui));
    }
}

#[cfg(windows)]
impl egui_software_backend::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut egui_software_backend::SoftwareBackend) {
        self.prepare(ui.ctx());
        panel().show_inside(ui, |ui| self.content(ui));
    }
}

fn panel() -> egui::CentralPanel {
    egui::CentralPanel::default().frame(egui::Frame::new().fill(Color32::WHITE).inner_margin(26))
}

#[cfg(test)]
fn supports_text(ctx: &egui::Context, text: &str) -> bool {
    #[cfg(not(windows))]
    return ctx.fonts(|fonts| {
        fonts.has_glyphs(&FontId::proportional(14.), text)
            && fonts.has_glyphs(&FontId::monospace(14.), text)
    });
    #[cfg(windows)]
    return ctx.fonts_mut(|fonts| {
        fonts.has_glyphs(&FontId::proportional(14.), text)
            && fonts.has_glyphs(&FontId::monospace(14.), text)
    });
}

impl App {
    fn prepare(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.worker {
            match rx.try_recv() {
                Ok(value) => self.result = Some(value),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.result = Some(Err("处理线程意外退出".into()))
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(200))
                }
            }
            if self.result.is_some() {
                self.worker = None;
            }
        }
        let busy = self.worker.is_some();
        if !busy && let Some(path) = ctx.input(|i| i.raw.dropped_files.first()?.path.clone()) {
            self.select(path);
        }
    }

    fn content(&mut self, ui: &mut egui::Ui) {
        let busy = self.worker.is_some();
        ui.spacing_mut().item_spacing.y = 8.;
        ui.label(RichText::new("演示文稿瘦身").size(24.).color(INK));
        ui.label(
            RichText::new("移除内嵌音视频，保留封面。没有封面时自动提取视频首帧。")
                .size(14.)
                .color(MUTED),
        );
        ui.add_space(4.);
        ui.add_enabled_ui(!busy, |ui| {
            self.picker(ui);
            ui.add_space(4.);
            ui.horizontal(|ui| {
                ui.checkbox(
                    &mut self.options.compress_images,
                    RichText::new("压缩图片").size(15.).color(INK),
                )
                .on_hover_text("最长边 1600 像素，JPEG 质量 70。保留透明背景。");
                ui.add_space(16.);
                ui.checkbox(
                    &mut self.options.remove_fonts,
                    RichText::new("删除内嵌字体").size(15.).color(INK),
                );
            });
            ui.label(
                RichText::new(if self.options.remove_fonts {
                    "其他电脑缺少原字体时，文字排版可能改变。"
                } else {
                    "保留内嵌字体，减少跨设备的排版变化。"
                })
                .color(MUTED)
                .size(13.),
            );
            ui.add_space(2.);
            ui.horizontal(|ui| {
                ui.set_min_height(32.);
                ui.label(RichText::new("输出").size(14.).color(MUTED));
                let label = self
                    .output
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or("默认保存到原文件夹".into());
                let width = ui.available_width() - 80.;
                ui.allocate_ui_with_layout(
                    vec2(width, 32.),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.add(egui::Label::new(RichText::new(&label).color(INK)).truncate())
                            .on_hover_text(label);
                    },
                );
                if let Some(out) = &self.output
                    && ui
                        .add_sized([68., 32.], egui::Button::new("更改…").corner_radius(7))
                        .clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter("PowerPoint", &["pptx"])
                        .set_directory(out.parent().unwrap_or_else(|| std::path::Path::new(".")))
                        .set_file_name(out.file_name().unwrap().to_string_lossy())
                        .save_file()
                {
                    self.output = Some(path.with_extension("pptx"));
                    self.result = None;
                }
            });
        });
        let exists = self.output.as_ref().is_some_and(|p| p.exists());
        let (status, color) = match &self.result {
            Some(Ok(r)) => (
                format!(
                    "{} → {}   ·   移除媒体 {} 个，压缩图片 {} 张，删除字体 {} 个",
                    size(r.input_bytes),
                    size(r.output_bytes),
                    r.removed_parts,
                    r.compressed_images,
                    r.removed_fonts
                ),
                TEAL,
            ),
            Some(Err(e)) => (e.clone(), Color32::DARK_RED),
            None if busy => ("正在处理，请勿关闭窗口…".into(), MUTED),
            None if exists => ("输出文件已存在，请更改保存路径。".into(), Color32::DARK_RED),
            None => ("保留原文件。导出的副本无法恢复已移除的媒体。".into(), MUTED),
        };
        ui.add(egui::Label::new(RichText::new(&status).size(14.).color(color)).truncate())
            .on_hover_text(status);
        ui.add_space(5.);
        let done = matches!(self.result, Some(Ok(_)));
        let text = if busy {
            "处理中…"
        } else if done {
            "选择下一个文件"
        } else {
            "开始瘦身"
        };
        ui.add_enabled_ui(!busy && (done || (self.input.is_some() && !exists)), |ui| {
            if ui
                .add_sized(
                    [ui.available_width(), 46.],
                    egui::Button::new(RichText::new(text).color(Color32::WHITE).size(16.))
                        .fill(TEAL)
                        .corner_radius(10),
                )
                .clicked()
            {
                if done {
                    *self = Self {
                        options: self.options,
                        ..Default::default()
                    };
                } else {
                    self.start(ui.ctx().clone());
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chinese_labels_render_without_system_fonts() {
        let ctx = egui::Context::default();
        install_system_cjk_font(&ctx);
        let sample = "演示文稿瘦身 · 视频首帧 → 中文文件名.pptx";
        #[cfg(not(windows))]
        let _ = ctx.run(Default::default(), |ctx| {
            assert!(supports_text(ctx, sample))
        });
        #[cfg(windows)]
        let _ = ctx.run_ui(Default::default(), |ui| {
            assert!(supports_text(ui.ctx(), sample))
        });
    }

    #[cfg(windows)]
    #[test]
    fn paint_window_without_gpu() {
        use egui_software_backend::{BufferMutRef, ColorFieldOrder, EguiSoftwareRender};
        let ctx = egui::Context::default();
        install_system_cjk_font(&ctx);
        ctx.set_visuals(egui::Visuals::light());
        let mut app = App::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(538., 458.))),
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ui| {
            app.prepare(ui.ctx());
            panel().show_inside(ui, |ui| app.content(ui));
        });
        let meshes = ctx.tessellate(output.shapes, output.pixels_per_point);
        let mut pixels = vec![[0u8; 4]; 538 * 458];
        let mut buf = BufferMutRef::new(&mut pixels, 538, 458);
        EguiSoftwareRender::new(ColorFieldOrder::Bgra).render(
            &mut buf,
            &meshes,
            &output.textures_delta,
            output.pixels_per_point,
        );
        assert!(pixels.iter().any(|p| p[1] > 90 && p[2] < 50));
    }

    #[test]
    fn picking_a_file_updates_the_output_and_clears_old_errors() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::default();
        let path = dir.path().join("演示.1.PPTX");
        app.select(path.clone());
        assert!(matches!(app.result, Some(Err(_))));
        std::fs::write(&path, b"").unwrap();
        app.select(path);
        assert!(app.result.is_none());
        assert_eq!(app.output.unwrap(), dir.path().join("演示.1.squashed.pptx"));
    }
}
