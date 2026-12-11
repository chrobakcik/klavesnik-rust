//! Klávesník — types text for you, at the pace and with the typos you choose.
// no console window next to the GUI in release builds (like `pythonw`)
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod ocr;
mod psani;

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily, FontId, Frame,
    Margin, Pos2, Rect, RichText, Sense, Stroke, TextureHandle, TextureOptions, UserAttentionType, Vec2,
    ViewportCommand, WindowLevel,
};
use image::RgbaImage;

use psani::{Job, Mode, STOP};

// ---------------------------------------------------------------------------
// Look
// ---------------------------------------------------------------------------

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

const BG: Color32 = hex(0xFAFBFC);
const SURFACE: Color32 = hex(0xFFFFFF);
const TEXT: Color32 = hex(0x0F172A);
const TEXT2: Color32 = hex(0x64748B);
const MUTED: Color32 = hex(0x94A3B8);
const ERROR: Color32 = hex(0xDC2626);
const ACCENT: Color32 = hex(0x4CA1F4);
const ACCENT_HOVER: Color32 = hex(0x3B8DE0);
const ACCENT_SOFT: Color32 = hex(0xE8F3FE);
const ACCENT_SUBTLE: Color32 = hex(0xF0F7FF);
const BORDER: Color32 = hex(0xE2E8F0);
const BORDER_STRONG: Color32 = hex(0xCBD5E1);

const OCR_LABEL: &str = "Načíst z obrazovky (OCR)";

fn bold_family() -> FontFamily {
    FontFamily::Name("bold".into())
}

fn font(size: f32, bold: bool) -> FontId {
    FontId::new(size, if bold { bold_family() } else { FontFamily::Proportional })
}

fn text(s: impl Into<String>, size: f32, bold: bool, color: Color32) -> RichText {
    RichText::new(s).font(font(size, bold)).color(color)
}

/// Segoe UI on Windows (as in the Python version); egui's built-in font elsewhere.
fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let load = |path: &str| std::fs::read(path).ok().map(|b| Arc::new(FontData::from_owned(b)));
    let regular = load(r"C:\Windows\Fonts\segoeui.ttf");
    let bold = load(r"C:\Windows\Fonts\segoeuib.ttf");
    let mut bold_chain = fonts.families[&FontFamily::Proportional].clone();
    if let Some(regular) = regular {
        fonts.font_data.insert("segoe".into(), regular);
        fonts.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "segoe".into());
        bold_chain.insert(0, "segoe".into());
    }
    if let Some(bold) = bold {
        fonts.font_data.insert("segoe-bold".into(), bold);
        bold_chain.insert(0, "segoe-bold".into());
    }
    fonts.families.insert(bold_family(), bold_chain);
    ctx.set_fonts(fonts);
}

fn setup_style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Light);
    ctx.style_mut_of(egui::Theme::Light, |style| {
        let v = &mut style.visuals;
        v.panel_fill = BG;
        v.window_fill = SURFACE;
        v.extreme_bg_color = BG;
        v.override_text_color = None;
        v.selection.bg_fill = ACCENT_SOFT;
        v.selection.stroke = Stroke::new(1.0, ACCENT); // focus ring of text fields
        v.text_cursor.stroke = Stroke::new(2.0, TEXT);
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = CornerRadius::same(8);
            w.fg_stroke.color = TEXT;
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
        v.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
        style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    });
}

// ---------------------------------------------------------------------------
// Small widgets
// ---------------------------------------------------------------------------

/// The arrow logo (port of `draw_arrow`).
fn paint_logo(ui: &mut egui::Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let p = |fx: f32, fy: f32| rect.min + Vec2::new(fx * size, fy * size);
    let w = size * 0.11;
    let (a, corner, tip) = (p(0.22, 0.14), p(0.22, 0.72), p(0.84, 0.72));
    let head = size * 0.22;
    let (h1, h2) = (tip + Vec2::new(-head, -head), tip + Vec2::new(-head, head));
    let painter = ui.painter();
    let stroke = Stroke::new(w, ACCENT);
    painter.line_segment([a, corner], stroke);
    painter.line_segment([corner, tip], stroke);
    painter.line_segment([h1, tip], stroke);
    painter.line_segment([tip, h2], stroke);
    for c in [a, corner, tip, h1, h2] {
        painter.circle_filled(c, w / 2.0, ACCENT); // round caps and joints
    }
}

/// Accent-filled checkbox like the customtkinter one.
fn check(ui: &mut egui::Ui, label: &str, value: &mut bool) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font(14.0, false), TEXT);
    let size = Vec2::new(20.0 + 8.0 + galley.size().x, 24.0_f32.max(galley.size().y));
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *value = !*value;
        resp.mark_changed();
    }
    let bx = Rect::from_min_size(Pos2::new(rect.left(), rect.center().y - 10.0), Vec2::splat(20.0));
    let painter = ui.painter();
    if *value {
        let fill = if resp.hovered() { ACCENT_HOVER } else { ACCENT };
        painter.rect_filled(bx, 6.0, fill);
        let pts = [bx.min + Vec2::new(5.0, 10.5), bx.min + Vec2::new(8.5, 14.0), bx.min + Vec2::new(15.0, 6.5)];
        painter.line_segment([pts[0], pts[1]], Stroke::new(2.0, Color32::WHITE));
        painter.line_segment([pts[1], pts[2]], Stroke::new(2.0, Color32::WHITE));
    } else {
        let stroke = if resp.hovered() { ACCENT } else { BORDER_STRONG };
        painter.rect(bx, 6.0, SURFACE, Stroke::new(2.0, stroke), egui::StrokeKind::Inside);
    }
    painter.galley(Pos2::new(bx.right() + 8.0, rect.center().y - galley.size().y / 2.0), galley, TEXT);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn number_entry(ui: &mut egui::Ui, value: &mut String) -> egui::Response {
    ui.add(
        egui::TextEdit::singleline(value)
            .desired_width(96.0)
            .min_size(Vec2::new(96.0, 36.0))
            .font(font(14.0, false))
            .text_color(TEXT)
            .background_color(SURFACE)
            .align(egui::Align2::CENTER_CENTER),
    )
}

fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(16)
        .inner_margin(Margin { left: 24, right: 24, top: 14, bottom: 14 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

// ---------------------------------------------------------------------------
// Screen capture
// ---------------------------------------------------------------------------

fn grab_screen() -> Result<RgbaImage, String> {
    let monitors = xcap::Monitor::all().map_err(|e| e.to_string())?;
    let primary = monitors
        .iter()
        .find(|m| m.is_primary().unwrap_or(false))
        .or(monitors.first())
        .ok_or("Nenašel jsem žádný monitor.")?;
    primary.capture_image().map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------

enum Msg {
    Status(String),
    TypingDone,
    OcrLoaded(Option<String>),
    Captured(Result<RgbaImage, String>),
    OcrResult(Result<String, String>),
}

struct Selection {
    img: RgbaImage,
    tex: TextureHandle,
    start: Option<Pos2>,
    cur: Pos2,
}

enum OcrPhase {
    Idle,
    Capturing,
    Selecting(Box<Selection>),
    Reading,
}

struct App {
    text: String,
    join_lines: bool,
    append: bool,
    natural: bool,
    mode: Mode,
    dur: String,
    cpm: String,
    mistakes: String,
    countdown: String,

    status: String,
    status_error: bool,
    typing: bool,
    ocr_loading_since: Option<Instant>,
    ocr: OcrPhase,
    alert: Option<String>,

    ctx: egui::Context,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        setup_fonts(&cc.egui_ctx);
        setup_style(&cc.egui_ctx);
        let (tx, rx) = channel();
        let app = Self {
            text: String::new(),
            join_lines: true,
            append: false,
            natural: true,
            mode: Mode::Sec,
            dur: "60".into(),
            cpm: "250".into(),
            mistakes: "3".into(),
            countdown: "5".into(),
            status: "Připraveno.".into(),
            status_error: false,
            typing: false,
            ocr_loading_since: Some(Instant::now()),
            ocr: OcrPhase::Idle,
            alert: None,
            ctx: cc.egui_ctx.clone(),
            tx,
            rx,
        };
        // check Tesseract in the background; typing works meanwhile
        app.spawn(|| Msg::OcrLoaded(ocr::load().err().map(|e| format!("OCR se nepodařilo načíst: {e}"))));
        app
    }

    /// Run `f` on a thread and deliver its message to the UI.
    fn spawn(&self, f: impl FnOnce() -> Msg + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(f());
            ctx.request_repaint();
        });
    }

    fn set_status(&mut self, s: impl Into<String>) {
        self.status = s.into();
        self.status_error = false;
    }

    /// Show an error where it can't be missed, even if the window is minimized.
    fn alert(&mut self, msg: String) {
        self.status = msg.clone();
        self.status_error = true;
        self.ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        self.ctx.send_viewport_cmd(ViewportCommand::Focus);
        self.ctx.send_viewport_cmd(ViewportCommand::RequestUserAttention(UserAttentionType::Critical));
        self.alert = Some(msg);
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Status(s) => self.set_status(s),
            Msg::TypingDone => self.typing = false,
            Msg::OcrLoaded(err) => {
                self.ocr_loading_since = None;
                if let Some(err) = err {
                    self.alert(err);
                } else if self.status.starts_with("Načítám OCR") {
                    self.set_status("OCR je připravené.");
                }
            }
            Msg::Captured(Ok(img)) => {
                let size = [img.width() as usize, img.height() as usize];
                let tex = self.ctx.load_texture(
                    "screen",
                    egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()),
                    TextureOptions::LINEAR,
                );
                self.ocr = OcrPhase::Selecting(Box::new(Selection { img, tex, start: None, cur: Pos2::ZERO }));
                for cmd in [
                    ViewportCommand::Visible(true),
                    ViewportCommand::Fullscreen(true),
                    ViewportCommand::WindowLevel(WindowLevel::AlwaysOnTop),
                    ViewportCommand::Focus,
                ] {
                    self.ctx.send_viewport_cmd(cmd);
                }
            }
            Msg::Captured(Err(e)) => {
                self.ocr = OcrPhase::Idle;
                self.ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                self.alert(format!("Snímek obrazovky selhal: {e}"));
            }
            Msg::OcrResult(res) => {
                self.ocr = OcrPhase::Idle;
                match res {
                    Ok(t) if t.is_empty() => {
                        self.set_status("Nic se nepodařilo přečíst - zkus označit větší oblast.")
                    }
                    Ok(t) => self.insert_text(&t),
                    Err(e) => self.alert(format!("Chyba OCR: {e}")),
                }
            }
        }
    }

    fn insert_text(&mut self, txt: &str) {
        if self.append && !self.text.trim().is_empty() {
            self.text.push('\n');
            self.text.push_str(txt);
        } else {
            self.text = txt.to_string();
        }
        self.set_status(format!("Načteno {} znaků. Zkontroluj text a dej Start.", txt.chars().count()));
    }

    fn do_ocr(&mut self) {
        self.ocr = OcrPhase::Capturing;
        self.ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        self.spawn(|| {
            std::thread::sleep(Duration::from_millis(400)); // let the window disappear first
            Msg::Captured(grab_screen())
        });
    }

    /// Leave the selection overlay; `rect` is `None` when cancelled.
    fn finish_selection(&mut self, sel: Selection, screen: Rect, rect: Option<Rect>) {
        for cmd in [ViewportCommand::Fullscreen(false), ViewportCommand::WindowLevel(WindowLevel::Normal)] {
            self.ctx.send_viewport_cmd(cmd);
        }
        let rect = rect.filter(|r| r.width() >= 10.0 && r.height() >= 10.0);
        let Some(r) = rect else {
            self.ocr = OcrPhase::Idle;
            self.set_status("Výběr zrušen.");
            return;
        };
        // overlay points -> screenshot pixels
        let (sx, sy) = (sel.img.width() as f32 / screen.width(), sel.img.height() as f32 / screen.height());
        let x = ((r.left() - screen.left()) * sx).max(0.0) as u32;
        let y = ((r.top() - screen.top()) * sy).max(0.0) as u32;
        let w = ((r.width() * sx) as u32).min(sel.img.width().saturating_sub(x));
        let h = ((r.height() * sy) as u32).min(sel.img.height().saturating_sub(y));
        let crop = image::imageops::crop_imm(&sel.img, x, y, w, h).to_image();
        self.ocr = OcrPhase::Reading;
        self.set_status("Čtu text…");
        let join = self.join_lines;
        self.spawn(move || Msg::OcrResult(ocr::read_text(&crop, join)));
    }

    fn start(&mut self) {
        if self.text.trim().is_empty() {
            self.set_status("Nejdřív vlož nebo načti nějaký text.");
            return;
        }
        let raw = if self.mode == Mode::Cpm { &self.cpm } else { &self.dur };
        let value = raw.trim().replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0);
        let mistakes = self.mistakes.trim().parse::<usize>().ok();
        let countdown = self.countdown.trim().parse::<u32>().ok();
        let (Some(value), Some(mistakes), Some(countdown)) = (value, mistakes, countdown) else {
            self.set_status("Zkontroluj čísla v nastavení.");
            return;
        };
        STOP.clear();
        self.typing = true;
        let job = Job { text: self.text.clone(), mode: self.mode, value, mistakes, countdown, natural: self.natural };
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            // re-enable Start even if the worker panics
            struct Done(Sender<Msg>, egui::Context);
            impl Drop for Done {
                fn drop(&mut self) {
                    let _ = self.0.send(Msg::TypingDone);
                    self.1.request_repaint();
                }
            }
            let _done = Done(tx.clone(), ctx.clone());
            psani::worker(job, |s| {
                let _ = tx.send(Msg::Status(s));
                ctx.request_repaint();
            });
        });
    }

    // -----------------------------------------------------------------------
    // Drawing
    // -----------------------------------------------------------------------

    fn selection_overlay(&mut self, ui: &mut egui::Ui) {
        let OcrPhase::Selecting(sel) = &mut self.ocr else { return };
        let screen = ui.max_rect();
        let painter = ui.painter();
        painter.image(sel.tex.id(), screen, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        painter.text(
            Pos2::new(screen.center().x, screen.top() + 30.0),
            egui::Align2::CENTER_CENTER,
            "Tažením myši označ oblast s textem (ESC = zrušit)",
            font(18.0, true),
            Color32::RED,
        );

        #[allow(deprecated)]
        let resp = ui.interact(screen, ui.id().with("select"), Sense::click_and_drag());
        ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        let pointer = ui.input(|i| i.pointer.interact_pos());
        if resp.drag_started() {
            sel.start = ui.input(|i| i.pointer.press_origin()).or(pointer);
        }
        if let Some(p) = pointer {
            sel.cur = p;
        }
        if let Some(start) = sel.start {
            ui.painter().rect_stroke(
                Rect::from_two_pos(start, sel.cur),
                0.0,
                Stroke::new(2.0, Color32::RED),
                egui::StrokeKind::Middle,
            );
        }

        let cancelled = ui.input(|i| i.key_pressed(egui::Key::Escape));
        let finished = resp.drag_stopped() || resp.clicked();
        if cancelled || finished {
            let rect = sel.start.filter(|_| !cancelled).map(|s| Rect::from_two_pos(s, sel.cur));
            if let OcrPhase::Selecting(sel) = std::mem::replace(&mut self.ocr, OcrPhase::Idle) {
                self.finish_selection(*sel, screen, rect);
            }
        }
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            paint_logo(ui, 30.0);
            ui.add_space(2.0);
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.label(text("Klávesník", 28.0, true, TEXT));
            ui.label(text(".", 28.0, true, ACCENT));
        });
        ui.add_space(2.0);
        ui.label(text("Napíše text za tebe, v tempu a s překlepy, které si nastavíš.", 14.0, false, TEXT2));
    }

    fn text_card(&mut self, ui: &mut egui::Ui) {
        Frame::new()
            .fill(SURFACE)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(16)
            .inner_margin(Margin { left: 24, right: 24, top: 14, bottom: 14 })
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                ui.horizontal(|ui| {
                    ui.label(text("Text k napsání", 15.0, true, TEXT));
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        let (label, enabled) = match (&self.ocr_loading_since, &self.ocr) {
                            (Some(_), _) => ("OCR se načítá…", false),
                            (None, OcrPhase::Idle) => (OCR_LABEL, true),
                            _ => (OCR_LABEL, false),
                        };
                        let color = if enabled { TEXT } else { MUTED };
                        let btn = egui::Button::new(text(label, 13.0, true, color))
                            .fill(Color32::TRANSPARENT)
                            .stroke(Stroke::new(1.0, BORDER_STRONG))
                            .corner_radius(10)
                            .min_size(Vec2::new(0.0, 34.0));
                        if ui.add_enabled(enabled, btn).clicked() {
                            self.do_ocr();
                        }
                    });
                });
                ui.add_space(4.0);

                let options_height = 40.0;
                let h = (ui.available_height() - options_height).max(120.0);
                egui::ScrollArea::vertical().max_height(h).auto_shrink(false).show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.text)
                            .font(font(14.0, false))
                            .text_color(TEXT)
                            .background_color(BG)
                            .margin(Margin::symmetric(12, 10))
                            .desired_width(f32::INFINITY)
                            .min_size(Vec2::new(ui.available_width(), h)),
                    );
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    check(ui, "Spojit zalomené řádky", &mut self.join_lines);
                    ui.add_space(28.0);
                    check(ui, "Připojit k existujícímu textu", &mut self.append);
                });
            });
    }

    fn tempo_card(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            ui.label(text("Tempo", 13.0, true, TEXT2));
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                for (label, m) in [("Doba psaní", Mode::Sec), ("Rychlost", Mode::Cpm)] {
                    let active = self.mode == m;
                    let (fill, fg, border) = if active { (ACCENT_SOFT, TEXT, ACCENT) } else { (SURFACE, TEXT2, BORDER) };
                    let btn = egui::Button::new(text(label, 14.0, true, fg))
                        .fill(fill)
                        .stroke(Stroke::new(1.0, border))
                        .corner_radius(10)
                        .min_size(Vec2::new(120.0, 36.0));
                    let resp = ui.add(btn);
                    if !active && resp.hovered() {
                        ui.painter().rect_filled(resp.rect.shrink(1.0), 9.0, ACCENT_SUBTLE.gamma_multiply(0.5));
                    }
                    if resp.clicked() {
                        self.mode = m;
                    }
                }
                ui.add_space(14.0);
                let (value, unit) = match self.mode {
                    Mode::Sec => (&mut self.dur, "sekund"),
                    Mode::Cpm => (&mut self.cpm, "úhozů za minutu"),
                };
                number_entry(ui, value);
                ui.add_space(2.0);
                ui.label(text(unit, 14.0, false, TEXT2));
            });
            ui.add_space(6.0);
            egui::Grid::new("more").spacing(Vec2::new(32.0, 6.0)).show(ui, |ui| {
                ui.label(text("Počet chyb", 13.0, true, TEXT2));
                ui.label(text("Odpočet před startem (s)", 13.0, true, TEXT2));
                ui.end_row();
                number_entry(ui, &mut self.mistakes);
                number_entry(ui, &mut self.countdown);
                ui.end_row();
            });
            ui.add_space(6.0);
            check(ui, "Přirozené psaní", &mut self.natural);
            ui.horizontal(|ui| {
                ui.add_space(28.0);
                ui.label(text(
                    "Nepravidelný rytmus, pauzy po interpunkci a různé druhy překlepů.",
                    13.0,
                    false,
                    TEXT2,
                ));
            });
        });
    }

    fn footer(&mut self, ui: &mut egui::Ui) {
        let (label, fill) = if self.typing { ("Píše se…", BORDER_STRONG) } else { ("Start", ACCENT) };
        let btn = egui::Button::new(text(label, 16.0, true, if self.typing { TEXT2 } else { Color32::WHITE }))
            .fill(fill)
            .corner_radius(10)
            .min_size(Vec2::new(ui.available_width(), 48.0));
        let resp = ui
            .with_layout(egui::Layout::top_down(Align::Center), |ui| ui.add_enabled(!self.typing, btn))
            .inner;
        if resp.hovered() && !self.typing {
            ui.painter().rect_filled(resp.rect, 10.0, ACCENT_HOVER);
            ui.painter().text(resp.rect.center(), egui::Align2::CENTER_CENTER, label, font(16.0, true), Color32::WHITE);
        }
        if resp.clicked() {
            self.start();
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let esc = ui.painter().layout_no_wrap("ESC zastaví psaní".into(), font(13.0, false), MUTED);
            let status_w = (ui.available_width() - esc.size().x - 16.0).max(100.0);
            let color = if self.status_error { ERROR } else { TEXT2 };
            ui.allocate_ui_with_layout(
                Vec2::new(status_w, 20.0),
                egui::Layout::left_to_right(Align::Min),
                |ui| ui.add(egui::Label::new(text(&self.status, 13.0, self.status_error, color)).wrap()),
            );
            ui.with_layout(egui::Layout::right_to_left(Align::Min), |ui| {
                ui.label(text("ESC zastaví psaní", 13.0, false, MUTED));
            });
        });
    }

    fn alert_modal(&mut self, ctx: &egui::Context) {
        let Some(msg) = self.alert.clone() else { return };
        let modal = egui::Modal::new(egui::Id::unique("alert")).show(ctx, |ui| {
            ui.set_max_width(420.0);
            ui.label(text("Klávesník - chyba OCR", 16.0, true, TEXT));
            ui.add_space(6.0);
            ui.label(text(&msg, 14.0, false, TEXT));
            ui.add_space(10.0);
            ui.with_layout(egui::Layout::right_to_left(Align::Min), |ui| {
                let ok = egui::Button::new(text("OK", 14.0, true, Color32::WHITE))
                    .fill(ACCENT)
                    .corner_radius(8)
                    .min_size(Vec2::new(80.0, 32.0));
                ui.add(ok).clicked()
            })
            .inner
        });
        if modal.inner || modal.should_close() {
            self.alert = None;
        }
    }
}

impl eframe::App for App {
    /// Also runs while the window is hidden for the screenshot.
    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(msg) = self.rx.try_recv() {
            self.handle(msg);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if matches!(self.ocr, OcrPhase::Selecting(_)) {
            self.selection_overlay(ui);
            return;
        }
        // ESC while this window has focus (the global hook covers other windows on Windows)
        if self.typing && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            STOP.set();
        }

        if let Some(t0) = self.ocr_loading_since {
            if self.status.starts_with("Načítám OCR") || self.status.starts_with("Připraveno") {
                let sec = t0.elapsed().as_secs();
                let dots = ".".repeat(1 + (sec % 3) as usize);
                self.set_status(format!("Načítám OCR{dots} ({sec} s) - psaní už můžeš používat."));
            }
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        }

        let side = |top: i8, bottom: i8| Margin { left: 32, right: 32, top, bottom };
        egui::Panel::top("head")
            .frame(Frame::new().fill(BG).inner_margin(side(18, 10)))
            .show_separator_line(false)
            .show(ui, |ui| self.header(ui));
        egui::Panel::bottom("foot")
            .frame(Frame::new().fill(BG).inner_margin(side(0, 18)))
            .show_separator_line(false)
            .show(ui, |ui| self.footer(ui));
        egui::Panel::bottom("tempo")
            .frame(Frame::new().fill(BG).inner_margin(side(0, 10)))
            .show_separator_line(false)
            .show(ui, |ui| self.tempo_card(ui));
        egui::CentralPanel::default()
            .frame(Frame::new().fill(BG).inner_margin(side(0, 10)))
            .show(ui, |ui| self.text_card(ui));

        let ctx = ui.ctx().clone();
        self.alert_modal(&ctx);
    }
}

fn main() -> eframe::Result {
    psani::start_esc_listener();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Klávesník")
            .with_inner_size([780.0, 780.0])
            .with_min_inner_size([700.0, 720.0]),
        ..Default::default()
    };
    eframe::run_native("Klávesník", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}
