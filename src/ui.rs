// SPDX-License-Identifier: GPL-3.0-or-later
//! User interface (egui) following the UI concept: sidebar with devices and games,
//! grouped settings, switches, mode control and a display sketch.

use crate::config::{self, Config, HomeDisplay, Profile, ProfileMode, ProgramOrder, ProgramPriority, VirtualSource, FALLBACK};
use crate::controller::{Command, Shared, Status, TEST_SECONDS};
use crate::display::{self, DisplayInfo, Mode};
use crate::parsec;
use crate::updater::{self, InstallKind, Updater};
use crate::winutil::{self, APP_TITLE};
use eframe::egui::{
    self, Align, Align2, Color32, FontFamily, FontId, Layout, Margin, Pos2, Rect, Response, RichText, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

// --- colors (dark, grouped scheme) ----------------------------------------------------
const BG: Color32 = Color32::from_rgb(14, 14, 16);
const SIDEBAR: Color32 = Color32::from_rgb(22, 22, 24);
const CELL: Color32 = Color32::from_rgb(28, 28, 30);
const ELEV: Color32 = Color32::from_rgb(44, 44, 46);
const HOVER: Color32 = Color32::from_rgb(36, 36, 39);
const OFF: Color32 = Color32::from_rgb(58, 58, 60);
const SEP: Color32 = Color32::from_rgb(44, 44, 46);
const BORDER: Color32 = Color32::from_rgb(72, 72, 74);
const TEXT: Color32 = Color32::from_rgb(245, 245, 247);
const TEXT2: Color32 = Color32::from_rgb(154, 154, 160);
const TEXT3: Color32 = Color32::from_rgb(199, 199, 204);
const ACCENT: Color32 = Color32::from_rgb(10, 132, 255);
const ACCENT_TEXT: Color32 = Color32::from_rgb(63, 158, 255);
const BUTTON: Color32 = Color32::from_rgb(0, 113, 236);
const GREEN: Color32 = Color32::from_rgb(48, 209, 88);
const GREEN_BG: Color32 = Color32::from_rgb(22, 38, 27);
const GREEN_BORDER: Color32 = Color32::from_rgb(35, 74, 46);
const GREEN_TEXT: Color32 = Color32::from_rgb(168, 201, 177);
const ORANGE: Color32 = Color32::from_rgb(255, 159, 10);
const RED: Color32 = Color32::from_rgb(255, 105, 97);
const RED_BG: Color32 = Color32::from_rgb(44, 24, 24);

const PRESETS: &[(&str, u32, u32)] = &[
    ("Steam Deck", 1280, 800),
    ("720p", 1280, 720),
    ("1080p", 1920, 1080),
    ("1200p", 1920, 1200),
    ("1440p", 2560, 1440),
    ("4K", 3840, 2160),
];
/// Project page on GitHub (help links).
const PROJECT_URL: &str = "https://github.com/Sok00/SteamPlay-Screen-Changer";
const HZ_CHOICES: &[u32] = &[30, 60, 90, 120, 144];

thread_local! {
    // The tray icon belongs to the main thread; keeping it here lets us remove it on quit.
    static TRAY: RefCell<Option<TrayIcon>> = const { RefCell::new(None) };
    // Tray menu entry for updates; its text follows the update state.
    static UPDATE_ITEM: RefCell<Option<MenuItem>> = const { RefCell::new(None) };
    // Tray menu "pause" entry; its check mark follows the controller (emergency stop).
    static PAUSE_ITEM: RefCell<Option<CheckMenuItem>> = const { RefCell::new(None) };
}

/// Sets the tray menu's update entry to match the update state (main thread only).
fn refresh_update_item(updates: &Updater) {
    let text = match updates.state() {
        updater::State::Available(r) => trf!("Update auf Version {} installieren", "Install update to version {}", r.version),
        updater::State::Downloading(r, p, _) => trf!("Update auf {} wird geladen ({p} %)", "Downloading update to {} ({p} %)", r.version),
        updater::State::Installing(_) => tr!("Update wird installiert …", "Installing update …").to_string(),
        _ => tr!("Nach Updates suchen", "Check for updates").to_string(),
    };
    UPDATE_ITEM.with(|i| {
        if let Some(item) = i.borrow().as_ref() {
            item.set_text(&text);
        }
    });
}

#[derive(PartialEq, Clone, Copy)]
enum Sel {
    Welcome,
    Guide,
    Device(usize),
    Game(usize),
    AddGame,
    Program(usize),
    AddProgram,
    Settings,
    Log,
    Help,
}

/// Which list a profile page shows.
#[derive(Clone, Copy, PartialEq)]
enum PKind {
    Device,
    Game,
    Program,
}

#[derive(Clone, Copy)]
enum Glyph {
    Program,
    Handheld,
    Pc,
    All,
    Game,
    Gear,
    Log,
    Help,
}

pub struct App {
    updates: Updater,
    /// Page shown last and when it appeared (for the fade-in on page changes)
    page_key: (Sel, usize),
    page_since: f64,
    cfg: Config,
    saved_cfg: Config,
    shared: Shared,
    tx: Sender<Command>,
    sel: Sel,
    displays: Vec<DisplayInfo>,
    displays_at: Instant,
    modes: HashMap<String, Vec<Mode>>,
    autostart: bool,
    /// Version we were updated from (notice after an update; cleared when dismissed)
    updated_from: Option<String>,
    adding_device: bool,
    /// Put the cursor into the new device field once it opens
    focus_new_name: bool,
    new_name: String,
    game_search: String,
    manual_game: String,
    program_search: String,
    manual_program: String,
    /// Programs with a window, for "Add program" (filled when the page opens)
    windowed: Option<Vec<String>>,
    installed: Option<Vec<(String, String)>>,
    info: Option<(String, bool)>,
    guide: Guide,
    logo: Option<egui::TextureHandle>,
    /// Unsaved changes to a program profile (programs apply only after "Save")
    prog_draft: Option<ProgDraft>,
    /// Where the "test before saving?" question stands
    prog_ask: ProgAsk,
}

/// A program profile being edited. Only valid while the saved profile at `idx`
/// still equals `orig`, so moving or removing programs drops it.
struct ProgDraft {
    idx: usize,
    orig: Profile,
    edit: Profile,
}

#[derive(Clone, Copy, PartialEq)]
enum ProgAsk {
    None,
    /// "Save" was clicked: test first?
    Confirm,
    /// A test was asked for; `seen` once it ran
    Testing { seen: bool },
}

/// State of the setup assistant.
struct Guide {
    step: usize,
    device: String,
    new_device: String,
    mode: ProfileMode,
    auto_res: bool,
    width: u32,
    height: u32,
    hz: u32,
    autostart: bool,
}

impl Default for Guide {
    fn default() -> Self {
        Self {
            step: 0,
            device: String::new(),
            new_device: String::new(),
            mode: ProfileMode::Resolution,
            auto_res: true,
            width: 1280,
            height: 800,
            hz: 60,
            autostart: false,
        }
    }
}

fn guide_steps() -> [&'static str; 4] {
    [tr!("Gerät", "Device"), tr!("Modus", "Mode"), tr!("Auflösung", "Resolution"), tr!("Fertig", "Done")]
}

/// Restores everything and quits.
pub fn exit_app(tx: &Sender<Command>) {
    exit_with(tx, Command::Exit)
}

/// Quits without touching the display.
fn exit_app_keep(tx: &Sender<Command>) {
    exit_with(tx, Command::ExitKeep)
}

fn exit_with(tx: &Sender<Command>, cmd: fn(std::sync::mpsc::Sender<()>) -> Command) {
    let (done_tx, done_rx) = channel();
    if tx.send(cmd(done_tx)).is_ok() {
        let _ = done_rx.recv_timeout(Duration::from_secs(20));
    }
    // Only hide the tray icon. Dropping it here would free the menu while its own
    // event handler is still running (Quit from the tray menu) and abort the process.
    winutil::hide_tray_icon();
    TRAY.with(|t| std::mem::forget(t.borrow_mut().take()));
    std::process::exit(0);
}

fn sb() -> FontFamily {
    FontFamily::Name("sb".into())
}

/// Segoe UI has more room above its letters than below, so centred text looked about
/// 1.5 px too low on buttons. Lifting the glyphs a little centres the capitals.
const SEGOE_TWEAK: egui::FontTweak = egui::FontTweak { scale: 1.0, y_offset_factor: -0.1, y_offset: 0.0, baseline_offset_factor: 0.0 };

/// Loads Segoe UI (from the Windows fonts folder) as the UI font.
/// The fonts are read from the system at runtime and not shipped.
fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let dir = std::path::PathBuf::from(std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into())).join("Fonts");
    let base = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    if let Ok(bytes) = std::fs::read(dir.join("segoeui.ttf")) {
        fonts.font_data.insert("segoe".into(), Arc::new(egui::FontData::from_owned(bytes).tweak(SEGOE_TWEAK)));
        if let Some(f) = fonts.families.get_mut(&FontFamily::Proportional) {
            f.insert(0, "segoe".into());
        }
    }
    let mut semibold = base.clone();
    if let Ok(bytes) = std::fs::read(dir.join("seguisb.ttf")) {
        fonts.font_data.insert("segoe-sb".into(), Arc::new(egui::FontData::from_owned(bytes).tweak(SEGOE_TWEAK)));
        semibold.insert(0, "segoe-sb".into());
    } else if let Some(f) = fonts.families.get(&FontFamily::Proportional) {
        semibold = f.clone();
    }
    fonts.families.insert(sb(), semibold);
    ctx.set_fonts(fonts);
}

fn install_style(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(12.0, 6.0);
    style.spacing.interact_size.y = 30.0;
    for (ts, size) in [
        (egui::TextStyle::Body, 14.0),
        (egui::TextStyle::Button, 14.0),
        (egui::TextStyle::Heading, 26.0),
        (egui::TextStyle::Small, 12.5),
        (egui::TextStyle::Monospace, 12.5),
    ] {
        if let Some(f) = style.text_styles.get_mut(&ts) {
            f.size = size;
        }
    }
    let v = &mut style.visuals;
    *v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = CELL;
    v.extreme_bg_color = Color32::from_rgb(18, 18, 20);
    v.faint_bg_color = CELL;
    v.override_text_color = Some(TEXT);
    v.hyperlink_color = ACCENT_TEXT;
    v.selection.bg_fill = ACCENT;
    v.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.window_stroke = Stroke::new(1.0_f32, SEP);
    v.window_corner_radius = 10.into();
    v.menu_corner_radius = 10.into();
    for (w, fill) in [
        (&mut v.widgets.inactive, ELEV),
        (&mut v.widgets.hovered, OFF),
        (&mut v.widgets.active, Color32::from_rgb(72, 72, 74)),
        (&mut v.widgets.open, OFF),
    ] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.bg_stroke = Stroke::NONE;
        w.corner_radius = 7.into();
        w.fg_stroke = Stroke::new(1.4_f32, TEXT);
    }
    // Combo boxes and text fields: a visible border on hover, accent while open.
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_gray(96));
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    v.widgets.open.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    v.widgets.hovered.expansion = 0.0;
    v.widgets.active.expansion = 0.0;
    v.interact_cursor = Some(egui::CursorIcon::PointingHand);
    style.animation_time = 0.15;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, SEP);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.noninteractive.corner_radius = 7.into();
    ctx.set_style(style);
}

fn create_tray(ctx: &egui::Context, tx: Sender<Command>, updates: Updater) {
    let menu = Menu::new();
    let open = MenuItem::new(tr!("Programmfenster öffnen", "Open window"), true, None);
    let viewer = MenuItem::new(tr!("Vorschau des virtuellen Bildschirms öffnen", "Show virtual display preview"), true, None);
    let pull = MenuItem::new(tr!("Aktives Fenster auf den virtuellen Bildschirm verschieben", "Move active window to virtual display"), true, None);
    let restore = MenuItem::new(tr!("Ursprüngliche Anzeige jetzt wiederherstellen", "Restore original display now"), true, None);
    let pause = CheckMenuItem::new(tr!("Automatische Umstellung pausieren", "Pause automatic switching"), true, false, None);
    let quit = MenuItem::new(tr!("Beenden (stellt die Anzeige wieder her)", "Quit (restores the display)"), true, None);
    let quit_keep = MenuItem::new(tr!("Beenden", "Quit"), true, None);
    let update = MenuItem::new(tr!("Nach Updates suchen", "Check for updates"), true, None);
    let _ = menu.append_items(&[
        &open,
        &PredefinedMenuItem::separator(),
        &viewer,
        &pull,
        &restore,
        &PredefinedMenuItem::separator(),
        &pause,
        &PredefinedMenuItem::separator(),
        &update,
        &quit,
        &quit_keep,
    ]);
    let ids = (
        open.id().clone(),
        viewer.id().clone(),
        pull.id().clone(),
        restore.id().clone(),
        pause.id().clone(),
        quit.id().clone(),
        update.id().clone(),
        quit_keep.id().clone(),
    );
    UPDATE_ITEM.with(|i| *i.borrow_mut() = Some(update));
    PAUSE_ITEM.with(|i| *i.borrow_mut() = Some(pause));

    let (size, px) = crate::icon::sized(crate::icon::small_icon_size());
    let icon = tray_icon::Icon::from_rgba(px, size, size).ok();
    let mut builder = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip(APP_TITLE)
        .with_menu_on_left_click(false);
    if let Some(i) = icon {
        builder = builder.with_icon(i);
    }
    match builder.build() {
        Ok(t) => TRAY.with(|cell| *cell.borrow_mut() = Some(t)),
        Err(e) => crate::logger::log(trf!("Tray-Symbol konnte nicht erstellt werden: {e}", "Couldn't create the tray icon: {e}")),
    }

    let c1 = ctx.clone();
    let updates_tray = updates.clone();
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        // Runs before the menu opens: bring the update entry up to date.
        refresh_update_item(&updates_tray);
        let paused = crate::controller::PAUSED.load(Ordering::Relaxed);
        PAUSE_ITEM.with(|i| {
            if let Some(item) = i.borrow().as_ref() {
                item.set_checked(paused);
            }
        });
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            winutil::show_main();
            c1.request_repaint();
        }
    }));
    let c2 = ctx.clone();
    MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
        let (open_id, viewer_id, pull_id, restore_id, pause_id, quit_id, update_id, quit_keep_id) = &ids;
        if e.id == *open_id {
            winutil::show_main();
            c2.request_repaint();
        } else if e.id == *viewer_id {
            let _ = tx.send(Command::OpenViewer);
        } else if e.id == *pull_id {
            let _ = tx.send(Command::MoveForeground);
        } else if e.id == *restore_id {
            let _ = tx.send(Command::Restore);
        } else if e.id == *pause_id {
            let now = !crate::controller::PAUSED.load(Ordering::Relaxed);
            crate::controller::PAUSED.store(now, Ordering::Relaxed);
            let _ = tx.send(Command::Pause(now));
        } else if e.id == *quit_id {
            exit_app(&tx);
        } else if e.id == *quit_keep_id {
            exit_app_keep(&tx);
        } else if e.id == *update_id {
            match updates.available() {
                Some(r) => updates.install(r),
                None => {
                    updates.check(true);
                    winutil::show_main();
                    c2.request_repaint();
                }
            }
        }
    }));
}

// --- small building blocks ----------------------------------------------------------

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// Linear blend that also blends alpha (for transparent hover fills).
fn lerp_rgba(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t.clamp(0.0, 1.0)).round() as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// Hover (0..1) and press (0..1) amounts of a widget, animated.
fn interact_anim(ui: &Ui, resp: &Response, enabled: bool) -> (f32, f32) {
    let ctx = ui.ctx();
    let h = ctx.animate_bool_with_time(resp.id.with("hover"), enabled && resp.hovered(), 0.12);
    let d = ctx.animate_bool_with_time(resp.id.with("press"), enabled && resp.is_pointer_button_down_on(), 0.07);
    (h, d)
}

/// Click feedback: a soft light that follows the exact rounded shape of the widget,
/// grows a little and fades out.
fn click_ripple(ui: &Ui, resp: &Response, body: Rect, radius: f32) -> f32 {
    let key = resp.id.with("ripple");
    let now = ui.input(|i| i.time);
    if resp.clicked() {
        ui.data_mut(|d| d.insert_temp(key, now));
    }
    let Some(t0) = ui.data(|d| d.get_temp::<f64>(key)) else { return 0.0 };
    const DUR: f64 = 0.35;
    let age = now - t0;
    if age > DUR {
        ui.data_mut(|d| d.remove::<f64>(key));
        return 0.0;
    }
    let k = (age / DUR) as f32;
    let fade = 1.0 - ease_out(k);
    // Inner glow on the widget itself.
    ui.painter().rect_filled(body, radius, Color32::from_white_alpha((fade * 34.0) as u8));
    // Thin ring that moves outward, same corner radius as the widget.
    let grow = 5.0 * ease_out(k);
    ui.painter().rect_stroke(
        body.expand(grow),
        radius + grow,
        Stroke::new(1.5_f32, Color32::from_white_alpha((fade * 70.0) as u8)),
        StrokeKind::Outside,
    );
    ui.ctx().request_repaint();
    fade
}

const KEYBOARD_NAV: &str = "keyboard_nav";

/// Called once per frame: remembers whether the keyboard (Tab) was used since the last
/// mouse click. Focus rings only show for keyboard use, not after clicking.
fn track_keyboard_nav(ctx: &egui::Context) {
    let key = egui::Id::new(KEYBOARD_NAV);
    let (tab, click) = ctx.input(|i| (i.key_pressed(egui::Key::Tab), i.pointer.any_pressed()));
    if tab || click {
        ctx.data_mut(|d| d.insert_temp(key, tab));
    }
}

fn keyboard_nav(ui: &Ui) -> bool {
    ui.data(|d| d.get_temp::<bool>(egui::Id::new(KEYBOARD_NAV))).unwrap_or(false)
}

#[derive(Clone, Copy, PartialEq)]
enum Btn {
    Primary,
    Secondary,
    Danger,
    Link,
    DangerLink,
    Chip(bool),
}

#[derive(Clone, Copy)]
enum BtnIcon {
    Close,
}

/// Button with hover fade, press effect and click ripple; all buttons in the app use it.
fn button(ui: &mut Ui, text: &str, kind: Btn, enabled: bool) -> Response {
    button_ex(ui, text, None, kind, enabled)
}

fn button_ex(ui: &mut Ui, text: &str, icon: Option<BtnIcon>, kind: Btn, enabled: bool) -> Response {
    let enabled = enabled && ui.is_enabled();
    let clear = Color32::TRANSPARENT;
    // (fill, hover fill, pressed fill, text, border, radius, min height)
    let (fill, hover, press, fg, border, radius, min_h) = match kind {
        Btn::Primary => (BUTTON, Color32::from_rgb(30, 136, 255), Color32::from_rgb(0, 92, 196), Color32::WHITE, None, 8.0, 36.0),
        Btn::Secondary => (ELEV, OFF, Color32::from_rgb(76, 76, 80), TEXT, None, 8.0, 32.0),
        Btn::Danger => (ELEV, Color32::from_rgb(74, 38, 38), Color32::from_rgb(96, 44, 44), RED, None, 8.0, 32.0),
        Btn::Link => (clear, clear, clear, ACCENT_TEXT, None, 7.0, 28.0),
        Btn::DangerLink => (clear, clear, clear, RED, None, 7.0, 28.0),
        Btn::Chip(true) => (ACCENT, Color32::from_rgb(40, 150, 255), Color32::from_rgb(0, 104, 214), Color32::WHITE, Some(ACCENT), 15.0, 30.0),
        Btn::Chip(false) => (clear, HOVER, ELEV, TEXT, Some(BORDER), 15.0, 30.0),
    };
    let font = match kind {
        Btn::Primary => FontId::new(14.0, sb()),
        Btn::Chip(_) => FontId::proportional(13.0),
        _ => FontId::proportional(14.0),
    };
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, fg);
    let pad = match kind {
        Btn::Link | Btn::DangerLink => Vec2::new(8.0, 4.0),
        _ => Vec2::new(14.0, 6.0),
    };
    let size = match icon {
        Some(_) => Vec2::splat(32.0),
        None => Vec2::new(galley.size().x + pad.x * 2.0, (galley.size().y + pad.y * 2.0).max(min_h)),
    };
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    if ui.is_rect_visible(rect) {
        let (h, d) = interact_anim(ui, &resp, enabled);
        let is_link = matches!(kind, Btn::Link | Btn::DangerLink);
        let body = if is_link { rect } else { rect.shrink(d * 1.2) };
        let mut bg = lerp_rgba(fill, hover, h);
        bg = lerp_rgba(bg, press, d);
        let stroke = match border {
            Some(c) => Stroke::new(1.0_f32, lerp_color(c, if matches!(kind, Btn::Chip(false)) { Color32::from_gray(110) } else { c }, h)),
            None => Stroke::NONE,
        };
        let alpha = if enabled { 1.0 } else { 0.4 };
        ui.painter().rect(body, radius, bg.gamma_multiply(alpha), stroke, StrokeKind::Inside);
        // Click feedback; links get it as a rounded pill around the text.
        let flash = if enabled { click_ripple(ui, &resp, body, if is_link { body.height() / 2.0 } else { radius }) } else { 0.0 };
        // Links: brighter on hover, a little dimmer while pressed.
        let fg = if is_link { lerp_color(lerp_color(fg, Color32::WHITE, h * 0.35), fg, d * 0.6) } else { fg };
        let color = fg.gamma_multiply(alpha);
        match icon {
            Some(BtnIcon::Close) => {
                let c = body.center();
                let s = 5.0;
                let st = Stroke::new(1.6_f32, color);
                ui.painter().line_segment([c + Vec2::new(-s, -s), c + Vec2::new(s, s)], st);
                ui.painter().line_segment([c + Vec2::new(-s, s), c + Vec2::new(s, -s)], st);
            }
            None => {
                let pos = body.center() - galley.size() / 2.0;
                if is_link && (h > 0.01 || flash > 0.01) {
                    // Underline grows from the middle on hover and flashes to full width on click.
                    let y = pos.y + galley.size().y + 1.0;
                    let mid = pos.x + galley.size().x / 2.0;
                    let half = galley.size().x / 2.0 * ease_out(h.max(flash));
                    ui.painter().line_segment([Pos2::new(mid - half, y), Pos2::new(mid + half, y)], Stroke::new(1.2_f32, color.gamma_multiply(0.8)));
                }
                ui.painter().galley_with_override_text_color(pos, galley, color);
            }
        }
        if resp.has_focus() && keyboard_nav(ui) {
            ui.painter().rect_stroke(rect.expand(2.0), radius + 2.0, Stroke::new(2.0_f32, ACCENT_TEXT), StrokeKind::Outside);
        }
    }
    let label = text.to_string();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label.clone()));
    resp
}

/// Blends a colour towards its grey value (`t` = 0 unchanged, 1 fully grey). Works on
/// premultiplied colours and keeps the alpha.
fn grey(c: Color32, t: f32) -> Color32 {
    if c == Color32::PLACEHOLDER {
        return c;
    }
    let l = (0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32).round();
    let mix = |v: u8| egui::lerp(v as f32..=l, t).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_premultiplied(mix(c.r()), mix(c.g()), mix(c.b()), c.a())
}

/// Turns every colour of an already painted shape grey.
fn grey_shape(shape: &mut egui::Shape, t: f32) {
    use egui::Shape;
    let stroke = |s: &mut Stroke| s.color = grey(s.color, t);
    let path_stroke = |s: &mut egui::epaint::PathStroke| {
        if let egui::epaint::ColorMode::Solid(c) = &mut s.color {
            *c = grey(*c, t);
        }
    };
    match shape {
        Shape::Vec(v) => v.iter_mut().for_each(|s| grey_shape(s, t)),
        Shape::Circle(c) => {
            c.fill = grey(c.fill, t);
            stroke(&mut c.stroke);
        }
        Shape::Ellipse(e) => {
            e.fill = grey(e.fill, t);
            stroke(&mut e.stroke);
        }
        Shape::LineSegment { stroke: s, .. } => stroke(s),
        Shape::Path(p) => {
            p.fill = grey(p.fill, t);
            path_stroke(&mut p.stroke);
        }
        Shape::Rect(r) => {
            r.fill = grey(r.fill, t);
            stroke(&mut r.stroke);
        }
        Shape::Text(text) => {
            text.fallback_color = grey(text.fallback_color, t);
            text.override_text_color = text.override_text_color.map(|c| grey(c, t));
            stroke(&mut text.underline);
            let galley = std::sync::Arc::make_mut(&mut text.galley);
            for row in &mut galley.rows {
                for v in &mut row.visuals.mesh.vertices {
                    v.color = grey(v.color, t);
                }
            }
        }
        Shape::Mesh(m) => {
            for v in &mut std::sync::Arc::make_mut(m).vertices {
                v.color = grey(v.color, t);
            }
        }
        Shape::QuadraticBezier(b) => {
            b.fill = grey(b.fill, t);
            path_stroke(&mut b.stroke);
        }
        Shape::CubicBezier(b) => {
            b.fill = grey(b.fill, t);
            path_stroke(&mut b.stroke);
        }
        Shape::Noop | Shape::Callback(_) => {}
    }
}

/// Content that can be switched off: when inactive it can't be used, turns grey and gets
/// a faint frosted veil (egui can't blur, so this stands in for it). Fades over 0.25 s.
fn muted_region<R>(ui: &mut Ui, active: bool, add: impl FnOnce(&mut Ui) -> R) -> R {
    let t = ui.ctx().animate_bool_with_time(ui.id().with("muted_region"), !active, 0.25);
    let layer = ui.layer_id();
    let start = ui.ctx().graphics_mut(|g| g.entry(layer).next_idx());
    let inner = ui.add_enabled_ui(active, add);
    if t > 0.001 {
        let end = ui.ctx().graphics_mut(|g| g.entry(layer).next_idx());
        ui.ctx().graphics_mut(|g| {
            let list = g.entry(layer);
            for i in start.0..end.0 {
                list.mutate_shape(egui::layers::ShapeIdx(i), |cs| grey_shape(&mut cs.shape, t));
            }
        });
        let veil = Color32::from_rgba_unmultiplied(BG.r(), BG.g(), BG.b(), (t * 170.0) as u8);
        ui.painter().rect_filled(inner.response.rect.expand(4.0), 12.0, veil);
    }
    inner.inner
}

/// Single-line text field: rounded, with inner padding, a soft border on hover and an
/// accent border with a faint glow while typing. `width` may be `f32::INFINITY`.
fn text_field(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
    text_field_sized(ui, text, hint, width, 34.0)
}

fn text_field_sized(ui: &mut Ui, text: &mut String, hint: &str, width: f32, height: f32) -> Response {
    let width = width.min(ui.available_width());
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    // Reserve the background slot first so it is drawn below the text.
    let bg = ui.painter().add(egui::Shape::Noop);
    let inner = rect.shrink2(Vec2::new(11.0, 0.0));
    // A child Ui for the text: it doesn't move the parent's cursor, so the next widget
    // keeps its normal spacing to the field's outer edge.
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::centered_and_justified(egui::Direction::TopDown)),
    );
    let resp = child.add(
        egui::TextEdit::singleline(text)
            .hint_text(RichText::new(hint).color(Color32::from_gray(120)))
            .frame(false)
            .margin(Margin::ZERO)
            .vertical_align(egui::Align::Center)
            .font(FontId::proportional(14.0))
            .text_color(TEXT)
            .desired_width(inner.width()),
    );
    let ctx = ui.ctx();
    let h = ctx.animate_bool_with_time(resp.id.with("field_hover"), resp.hovered(), 0.12);
    let f = ctx.animate_bool_with_time(resp.id.with("field_focus"), resp.has_focus(), 0.15);
    let fill = lerp_color(lerp_color(Color32::from_rgb(20, 20, 22), Color32::from_rgb(24, 24, 27), h), Color32::from_rgb(18, 18, 20), f);
    let border = lerp_color(lerp_color(BORDER, Color32::from_gray(108), h), ACCENT, f);
    // Everything stays inside the field's rect, so nothing overlaps its neighbours.
    let mut shapes = vec![egui::Shape::rect_filled(rect, 9.0, fill)];
    if f > 0.01 {
        let glow = Color32::from_rgba_unmultiplied(ACCENT.r(), ACCENT.g(), ACCENT.b(), (f * 45.0) as u8);
        shapes.push(egui::Shape::rect_stroke(rect, 9.0, Stroke::new(4.0_f32, glow), StrokeKind::Inside));
    }
    shapes.push(egui::Shape::rect_stroke(rect, 9.0, Stroke::new(1.0 + f * 0.5, border), StrokeKind::Inside));
    ui.painter().set(bg, egui::Shape::Vec(shapes));
    resp
}

/// Toggle switch (44 × 26) like in system settings.
fn toggle(ui: &mut Ui, on: &mut bool) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(44.0, 26.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let (h, d) = interact_anim(ui, &resp, true);
    let p = ui.painter();
    let track_off = lerp_color(OFF, Color32::from_rgb(76, 76, 80), h);
    let track_on = lerp_color(GREEN, Color32::from_rgb(70, 222, 110), h);
    p.rect_filled(rect, 13.0, lerp_color(track_off, track_on, t));
    // The knob stretches a little while pressed and grows slightly on hover.
    let stretch = 5.0 * d;
    let x = egui::lerp(rect.left() + 13.0 + stretch / 2.0..=rect.right() - 13.0 - stretch / 2.0, t);
    let knob = Rect::from_center_size(Pos2::new(x, rect.center().y), Vec2::new(20.0 + h * 1.0 + stretch, 20.0 + h * 1.0));
    p.rect_filled(knob.translate(Vec2::new(0.0, 0.6)), 11.0, Color32::from_black_alpha(50));
    p.rect_filled(knob, 11.0, Color32::WHITE);
    if resp.has_focus() && keyboard_nav(ui) {
        p.rect_stroke(rect.expand(2.0), 15.0, Stroke::new(2.0_f32, ACCENT_TEXT), StrokeKind::Outside);
    }
    let state = *on;
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, state, ""));
    resp
}

fn primary_button(ui: &mut Ui, text: &str) -> Response {
    button(ui, text, Btn::Primary, true)
}

fn secondary_button(ui: &mut Ui, text: &str) -> Response {
    button(ui, text, Btn::Secondary, true)
}

/// Explanations for the (i) icons, looked up by the row or group title (either language).
fn info_text(title: &str) -> Option<&'static str> {
    Some(match title.trim() {
        "Beim Start anlegen" | "Add on startup" => tr!(
            "Das Programm legt beim Start einen virtuellen Bildschirm an (Treiber Parsec VDD) und entfernt ihn beim Beenden. Profile mit „Virtueller Bildschirm“ und Quelle Parsec nutzen dann diesen Bildschirm, statt erst beim Stream einen anzulegen.\n\nDer Vorteil: Ein Spiel, das kurz vor dem Stream startet, findet ihn schon. In vielen Spielen kannst du ihn in den Grafikeinstellungen als Bildschirm wählen.\n\nAchtung: Die Maus und neue Fenster können auf den unsichtbaren Bildschirm wandern. Das Vorschaufenster zeigt, was dort ist, und Strg + Alt + Umschalt + V holt ein Fenster dorthin.",
            "The app adds a virtual display on startup (Parsec VDD driver) and removes it when it quits. Profiles with “Virtual display” and the Parsec source then use this display instead of adding one when the stream starts.\n\nThe benefit: a game that starts just before the stream already finds it. Many games let you pick it as their display in the graphics settings.\n\nNote: the mouse and new windows can wander onto the invisible display. The preview window shows what's there, and Ctrl + Alt + Shift + V moves a window to it."
        ),
        "Hauptbildschirm, wenn der Monitor aus ist" | "Main display while the monitor is off" => tr!(
            "Ist dein Monitor aus, wird der virtuelle Bildschirm nach etwa 4 Sekunden zum Hauptbildschirm. Spiele starten dann dort, auch im exklusiven Vollbild, und der Stream bleibt nicht schwarz.\n\nSchaltest du den Monitor wieder ein, kommt die alte Anordnung zurück. Während eines Streams stellt das Programm hier nichts um.",
            "When your monitor is off, the virtual display becomes the main display after about 4 seconds. Games then start there, even in exclusive fullscreen, and the stream doesn't go black.\n\nSwitch the monitor back on and the old layout returns. Nothing is switched here during a stream."
        ),
        "Geräte" | "Devices" => tr!(
            "Jedes Gerät, zu dem Steam schon einmal gestreamt hat, taucht hier von selbst auf, zuerst ausgeschaltet. Den Namen findest du am Steam Deck unter Einstellungen → System → Gerätename.\n\n„Alle anderen Geräte“ gilt für jedes Gerät ohne eigenes, eingeschaltetes Profil.",
            "Every device Steam has streamed to shows up here on its own, switched off at first. On a Steam Deck you'll find the name under Settings → System → Device name.\n\n“All other devices” covers every device that has no profile of its own switched on."
        ),
        "Spiele" | "Games" => tr!(
            "Ein Spielprofil schlägt das Geräteprofil. Startest du dieses Spiel über Remote Play, bekommt es seine eigene Einstellung, egal auf welchem Gerät. Für alle anderen Spiele bleibt es beim Geräteprofil.",
            "A game profile beats the device profile. Start this game via Remote Play and it gets its own settings on any device. Every other game keeps using the device profile."
        ),
        "Modus" | "Mode" => tr!(
            "Auflösung ändern: Dein Monitor läuft während des Streams in einer anderen Auflösung. Das ist die einfachste und zuverlässigste Variante.\n\nVirtueller Bildschirm: Steam streamt einen zusätzlichen, unsichtbaren Bildschirm. Dein Monitor bleibt unverändert, und das Vorschaufenster zeigt dir, was gestreamt wird.",
            "Change resolution: your monitor runs at a different resolution while you stream. It's the simplest and most reliable option.\n\nVirtual display: Steam streams an extra, invisible display. Your monitor stays untouched, and a preview window shows you what's being streamed."
        ),
        "Programme" | "Programs" => tr!(
            "Für alles außerhalb von Remote Play, etwa OBS beim Streamen auf Twitch: Solange das Programm läuft, gilt seine Auflösung oder sein virtueller Bildschirm. Wird es beendet, kommt die alte Anzeige zurück.\n\nÄnderungen gelten erst nach „Speichern“. Vorher fragt das Programm, ob du sie erst testen willst.\n\nErkannt wird das Programm am Dateinamen der .exe. Was gilt, wenn zugleich ein Stream oder mehrere Programme laufen, legst du in den Einstellungen fest.",
            "For anything outside Remote Play, such as OBS while streaming to Twitch: while the program runs, its resolution or virtual display applies. When it quits, your old display comes back.\n\nChanges apply only after “Save”. Before that, the app asks whether you want to test them first.\n\nThe program is recognised by the file name of its .exe. Settings decide what applies when a stream or several programs run at the same time."
        ),
        "Während das Programm läuft" | "While the program runs" => tr!(
            "Eine Skizze deiner echten Bildschirme. Blau markiert, was sich ändert, solange das Programm läuft. Danach stellt das Programm alles wieder her.",
            "A sketch of your actual displays. Blue marks what changes while the program runs. Afterwards the app puts everything back."
        ),
        "Während des Streams" | "While streaming" => tr!(
            "Eine Skizze deiner echten Bildschirme. Blau markiert, was während des Streams zu sehen ist bzw. gestreamt wird. Danach stellt das Programm alles wieder her.",
            "A sketch of your actual displays. Blue marks what's shown or streamed during the stream. Afterwards the app puts everything back."
        ),
        "Auflösung" | "Resolution" => tr!(
            "Fest eingestellt: immer die Auflösung, die du einstellst.\n\nWie das Gerät: Die Auflösung folgt dem, was das Gerät gerade ausgibt. Ein Steam Deck in der Hand liefert 1280 × 800, am Fernseher z. B. 1920 × 1080. Steckst du das Deck mitten im Stream um, zieht die Auflösung nach. Die Angabe stammt aus dem Streaming-Protokoll von Steam.",
            "Fixed: always the resolution you set.\n\nMatch device: the resolution follows whatever the device outputs right now. A handheld Steam Deck gives 1280 × 800, docked to a TV maybe 1920 × 1080. Dock or undock mid-stream and the resolution follows. The app reads this from Steam's streaming log."
        ),
        "Ersatz-Auflösung" | "Fallback resolution" => tr!(
            "Gilt nur, bis Steam die Ausgabe des Geräts meldet, etwa beim allerersten Stream. Meist stellt das Programm ein paar Sekunden später um.",
            "Only used until Steam reports what the device outputs, for example on the very first stream. Usually the app switches a few seconds later."
        ),
        "Umzustellender Monitor" | "Monitor to switch" => tr!(
            "Der Monitor, der während des Streams umgestellt wird. „Aktueller Hauptbildschirm“ nimmt den, der gerade Hauptbildschirm ist.",
            "The monitor that changes resolution while you stream. “Current main display” uses whichever one is the main display at the time."
        ),
        "Bildschirm für den Stream" | "Display to stream" => tr!(
            "Ein schon eingerichteter virtueller Bildschirm oder ein HDMI-Dummy. Das Programm schaltet ihn für den Stream ein und danach wieder in den alten Zustand.",
            "A virtual display or HDMI dummy you've already set up. The app turns it on for the stream and puts it back the way it was afterwards."
        ),
        "Bildwiederholrate" | "Refresh rate" => tr!(
            "Wie oft der Bildschirm pro Sekunde ein neues Bild zeigt. Das Steam Deck LCD hat 60 Hz, das OLED-Modell 90 Hz. Mehr, als das Gerät anzeigen kann, bringt im Stream nichts.",
            "How many frames per second the display shows. The Steam Deck LCD runs at 60 Hz, the OLED model at 90 Hz. Going higher than the device can show doesn't help the stream."
        ),
        "Quelle des virtuellen Bildschirms" | "Virtual display source" => tr!(
            "Parsec VDD erzeugt den virtuellen Bildschirm zu Beginn des Streams und entfernt ihn danach wieder. Der Treiber ist kostenlos, muss aber separat installiert werden.\n\nVorhandener Bildschirm: ein virtueller Treiber, den du schon eingerichtet hast (z. B. „Virtual Display Driver“), oder ein HDMI-Dummy-Stecker. Er wird nur für den Stream eingeschaltet.",
            "Parsec VDD creates the virtual display when the stream starts and removes it afterwards. The driver is free but has to be installed separately.\n\nExisting display: a virtual driver you've already set up (e.g. “Virtual Display Driver”) or an HDMI dummy plug. It's only switched on for the stream."
        ),
        "Auflösung fehlt im Treiber?" | "Resolution missing in driver?" => tr!(
            "Parsec VDD bietet nur bestimmte Auflösungen an. Hier trägst du deine eigene im Treiber ein. Windows fragt dafür nach Administratorrechten.",
            "Parsec VDD only offers certain resolutions. This adds yours to the driver; Windows will ask for admin rights."
        ),
        "Zum Hauptbildschirm machen" | "Make it the main display" => tr!(
            "Windows öffnet neue Spiele auf dem Hauptbildschirm. Ist das der virtuelle Bildschirm, landen Spiele von selbst dort und damit im Stream.",
            "Windows opens new games on the main display. If that's the virtual display, games land there, and in the stream, on their own."
        ),
        "Spielfenster dorthin verschieben" | "Move the game window there" => tr!(
            "Steam meldet, welches Fenster zum gestreamten Spiel gehört, und das Programm schiebt es auf den virtuellen Bildschirm. Andere Fenster holst du mit dem Tastenkürzel nach.",
            "Steam reports which window belongs to the streamed game, and the app moves it to the virtual display. Use the shortcut for any other window."
        ),
        "Vorschaufenster beim Stream öffnen" | "Open preview while streaming" => tr!(
            "Zeigt den virtuellen Bildschirm als Fenster auf deinem Monitor. Bewegst du die Maus darüber, erscheint eine Leiste mit „Im Vordergrund“, 50 % und 100 %.",
            "Shows the virtual display as a window on your monitor. Move the mouse over it for a bar with “On top”, 50 % and 100 %."
        ),
        "Vorschau des virtuellen Bildschirms" | "Virtual display preview" => tr!(
            "Im Modus „Virtueller Bildschirm“ siehst du auf deinem Monitor nicht, was gestreamt wird. Das Vorschaufenster zeigt es verkleinert, damit du dort zum Beispiel Fenster bedienen kannst.",
            "In “Virtual display” mode your monitor doesn't show what's being streamed. The preview window shows a scaled-down copy, so you can click around in it if you need to."
        ),
        "Mit Windows starten" | "Start with Windows" => tr!(
            "Trägt das Programm in den Autostart deines Windows-Benutzerkontos ein.",
            "Adds the app to autostart for your Windows user account."
        ),
        "Minimiert starten" | "Start minimized" => tr!(
            "Beim Start erscheint nur das Symbol im Infobereich unten rechts. Ein Klick darauf öffnet das Fenster.",
            "At startup only the icon in the notification area (bottom right) appears. Click it to open the window."
        ),
        "Tastenkürzel für den virtuellen Bildschirm" | "Virtual display shortcut" => tr!(
            "Strg + Alt + Umschalt + V schiebt das gerade aktive Fenster auf den virtuellen Bildschirm.",
            "Ctrl + Alt + Shift + V moves the active window to the virtual display."
        ),
        "Bildrate der Vorschau" | "Preview frame rate" => tr!(
            "Gilt nur für das Vorschaufenster im Modus „Virtueller Bildschirm“: So oft pro Sekunde wird es neu gezeichnet. Auf den Stream zum Gerät hat das keinen Einfluss.",
            "Only applies to the preview window in “Virtual display” mode: how often per second it redraws. It has no effect on the stream to your device."
        ),
        "Parsec VDD" => tr!(
            "Kostenloser Treiber für virtuelle Bildschirme von Parsec. Du brauchst ihn nur für den Modus „Virtueller Bildschirm“ mit der Quelle Parsec.",
            "Free virtual display driver from Parsec. You only need it for “Virtual display” mode with Parsec as the source."
        ),
        "Zuletzt per Remote Play gestartet" | "Recently started via Remote Play" => tr!(
            "Spiele, die Steam beim Streamen zuletzt gemeldet hat.",
            "Games Steam reported during recent streams."
        ),
        "Andere Anwendung" | "Other app" => tr!(
            "Auch Nicht-Steam-Spiele, die du über Remote Play startest, meldet Steam mit Namen. Den genauen Namen findest du im Protokoll bei „Spiel erkannt“.",
            "Steam also reports non-Steam games you start via Remote Play by name. You'll find the exact name in the log under “Game detected”."
        ),
        "Nach dem Stream" | "After the stream" => tr!(
            "Fest: Der Monitor kehrt nach jedem Stream zur Auflösung unten zurück. Das hilft, wenn sich die Auflösung während des Streams ändert, etwa weil du den Bildschirm einschaltest.\n\nAutomatisch: Der Monitor bekommt die Auflösung zurück, die er vor dem Stream hatte.\n\nBeim ersten Start erkennt das Programm deine Anzeige von selbst.",
            "Fixed: after every stream the monitor goes back to the resolution below. This helps when the resolution changes during a stream, for example because you switch the screen on.\n\nAutomatic: the monitor gets back the resolution it had before the stream.\n\nOn first start the app detects your display on its own."
        ),
        _ => return None,
    })
}

/// Small (i): explanation on hover or click.
fn info_icon(ui: &mut Ui, text: &str) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::splat(17.0), Sense::click());
    let hot = resp.hovered() || resp.has_focus();
    let color = if hot { ACCENT_TEXT } else { Color32::from_gray(120) };
    let p = ui.painter();
    p.circle_stroke(rect.center(), 7.0, Stroke::new(1.3_f32, color));
    p.text(rect.center() + Vec2::new(0.0, 0.5), Align2::CENTER_CENTER, "i", FontId::new(11.5, sb()), color);
    let pinned_id = resp.id.with("pinned");
    let mut pinned = ui.data(|d| d.get_temp::<bool>(pinned_id).unwrap_or(false));
    if resp.clicked() {
        pinned = !pinned;
    }
    if pinned && ui.input(|i| i.pointer.any_click()) && !resp.clicked() {
        pinned = false;
    }
    ui.data_mut(|d| d.insert_temp(pinned_id, pinned));
    let body = |ui: &mut Ui| {
        ui.set_max_width(340.0);
        ui.label(RichText::new(text).size(13.0).color(TEXT));
    };
    if pinned {
        egui::show_tooltip_for(ui.ctx(), ui.layer_id(), resp.id, &rect, body);
    } else {
        resp = resp.on_hover_ui(body);
    }
    resp
}

fn section_label(ui: &mut Ui, text: &str) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(RichText::new(text).family(sb()).size(12.5).color(TEXT2));
        if let Some(i) = info_text(text) {
            info_icon(ui, i);
        }
    });
}

/// Rounded group (cell background) with an optional heading.
fn group<R>(ui: &mut Ui, label: Option<&str>, add: impl FnOnce(&mut Ui) -> R) -> R {
    if let Some(l) = label {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(RichText::new(l).family(sb()).size(12.5).color(TEXT2));
            if let Some(i) = info_text(l) {
                info_icon(ui, i);
            }
        });
    }
    egui::Frame::default()
        .fill(CELL)
        .corner_radius(12)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            add(ui)
        })
        .inner
}

/// A row in a group: title (+ hint) on the left, control on the right.
fn row(ui: &mut Ui, first: bool, title: &str, hint: Option<&str>, right: impl FnOnce(&mut Ui)) {
    if !first {
        let r = ui.available_rect_before_wrap();
        ui.painter().hline(r.left() + 16.0..=r.right(), r.top(), Stroke::new(1.0_f32, SEP));
    }
    egui::Frame::default().inner_margin(Margin::symmetric(16, 9)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 2.0);
        // A row with a fixed minimum height first, control right-aligned inside it;
        // otherwise centering would use the whole (unbounded) scroll height.
        ui.horizontal(|ui| {
            ui.set_min_height(34.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                right(ui);
                let title_line = |ui: &mut Ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        ui.label(RichText::new(title).size(14.0));
                        if let Some(i) = info_text(title) {
                            info_icon(ui, i);
                        }
                    });
                };
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| match hint {
                    Some(h) => {
                        ui.vertical(|ui| {
                            title_line(ui);
                            ui.label(RichText::new(h).size(12.5).color(TEXT2));
                        });
                    }
                    None => title_line(ui),
                });
            });
        });
    });
}

/// Free-form row in a group (for full-width content).
fn row_block(ui: &mut Ui, first: bool, add: impl FnOnce(&mut Ui)) {
    if !first {
        let r = ui.available_rect_before_wrap();
        ui.painter().hline(r.left() + 16.0..=r.right(), r.top(), Stroke::new(1.0_f32, SEP));
    }
    egui::Frame::default().inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
        add(ui);
    });
}

fn chip(ui: &mut Ui, selected: bool, text: &str) -> Response {
    button(ui, text, Btn::Chip(selected), true)
}

/// Icons as simple line drawings.
fn glyph(p: &egui::Painter, c: Pos2, g: Glyph, color: Color32) {
    let s = Stroke::new(1.6_f32, color);
    let r = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(Pos2::new(c.x + x0, c.y + y0), Pos2::new(c.x + x1, c.y + y1));
    match g {
        Glyph::Handheld => {
            p.rect_stroke(r(-9.0, -5.0, 9.0, 5.0), 3.0, s, StrokeKind::Middle);
            p.rect_stroke(r(-3.5, -3.0, 3.5, 3.0), 1.0, s, StrokeKind::Middle);
            p.circle_filled(Pos2::new(c.x - 6.2, c.y - 0.5), 1.1, color);
            p.circle_filled(Pos2::new(c.x + 6.2, c.y + 1.0), 1.1, color);
        }
        Glyph::Pc => {
            p.rect_stroke(r(-8.5, -7.0, 8.5, 4.0), 2.0, s, StrokeKind::Middle);
            p.line_segment([Pos2::new(c.x, c.y + 4.0), Pos2::new(c.x, c.y + 7.5)], s);
            p.line_segment([Pos2::new(c.x - 4.0, c.y + 7.5), Pos2::new(c.x + 4.0, c.y + 7.5)], s);
        }
        Glyph::All => {
            p.rect_stroke(r(-8.5, -7.0, 2.5, 1.5), 2.0, s, StrokeKind::Middle);
            p.rect_stroke(r(-2.5, -1.5, 8.5, 7.0), 2.0, s, StrokeKind::Middle);
        }
        Glyph::Program => {
            // a window with a title bar
            p.rect_stroke(r(-9.0, -7.0, 9.0, 7.0), 2.5, s, StrokeKind::Middle);
            p.line_segment([Pos2::new(c.x - 9.0, c.y - 3.0), Pos2::new(c.x + 9.0, c.y - 3.0)], s);
            p.circle_filled(Pos2::new(c.x - 6.0, c.y - 5.0), 0.9, color);
        }
        Glyph::Game => {
            p.rect_stroke(r(-9.0, -5.0, 9.0, 6.0), 5.0, s, StrokeKind::Middle);
            p.line_segment([Pos2::new(c.x - 5.5, c.y + 0.5), Pos2::new(c.x - 1.5, c.y + 0.5)], s);
            p.line_segment([Pos2::new(c.x - 3.5, c.y - 1.5), Pos2::new(c.x - 3.5, c.y + 2.5)], s);
            p.circle_filled(Pos2::new(c.x + 3.0, c.y + 1.5), 1.1, color);
            p.circle_filled(Pos2::new(c.x + 5.5, c.y - 0.8), 1.1, color);
        }
        Glyph::Gear => {
            // One closed outline: six square-ish teeth on a ring, and a hole in the middle.
            const TEETH: usize = 6;
            let (outer, inner) = (8.5_f32, 6.0_f32);
            let at = |rad: f32, a: f32| Pos2::new(c.x + rad * a.cos(), c.y + rad * a.sin());
            let step = std::f32::consts::TAU / TEETH as f32;
            let mut pts = Vec::new();
            for i in 0..TEETH {
                let m = i as f32 * step - std::f32::consts::FRAC_PI_2;
                pts.push(at(inner, m - 0.36));
                pts.push(at(outer, m - 0.24));
                pts.push(at(outer, m + 0.24));
                pts.push(at(inner, m + 0.36));
                // ring between this tooth and the next
                for k in 1..4 {
                    pts.push(at(inner, m + 0.36 + (step - 0.72) * k as f32 / 4.0));
                }
            }
            p.add(egui::Shape::closed_line(pts, s));
            p.circle_stroke(c, 2.6, s);
        }
        Glyph::Log => {
            p.rect_stroke(r(-6.5, -8.0, 6.5, 8.0), 1.5, s, StrokeKind::Middle);
            for y in [-3.5, 0.0, 3.5] {
                p.line_segment([Pos2::new(c.x - 3.5, c.y + y), Pos2::new(c.x + 3.5, c.y + y)], s);
            }
        }
        Glyph::Help => {
            p.circle_stroke(c, 8.0, s);
            p.text(c + Vec2::new(0.0, 0.5), Align2::CENTER_CENTER, "?", FontId::new(12.0, sb()), color);
        }
    }
}

/// Sidebar entry (device/game).
#[allow(clippy::too_many_arguments)]
fn nav_item(ui: &mut Ui, selected: bool, g: Glyph, tile: Color32, title: &str, sub: &str, sub_color: Color32, live: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 52.0), Sense::click());
    nav_background(ui, &resp, rect, selected);
    let p = ui.painter();
    let tile_rect = Rect::from_center_size(Pos2::new(rect.left() + 26.0, rect.center().y), Vec2::splat(32.0));
    p.rect_filled(tile_rect, 8.0, tile);
    glyph(p, tile_rect.center(), g, Color32::WHITE);
    let right = if live { rect.right() - 24.0 } else { rect.right() - 8.0 };
    let clip = p.with_clip_rect(Rect::from_min_max(Pos2::new(rect.left() + 52.0, rect.top()), Pos2::new(right, rect.bottom())));
    clip.text(Pos2::new(rect.left() + 52.0, rect.top() + 8.0), Align2::LEFT_TOP, title, FontId::new(14.0, sb()), TEXT);
    clip.text(Pos2::new(rect.left() + 52.0, rect.top() + 28.0), Align2::LEFT_TOP, sub, FontId::proportional(12.0), sub_color);
    if live {
        p.circle_filled(Pos2::new(rect.right() - 13.0, rect.center().y), 4.0, GREEN);
    }
    if resp.has_focus() && keyboard_nav(ui) {
        p.rect_stroke(rect.shrink2(Vec2::new(6.0, 2.0)), 10.0, Stroke::new(2.0_f32, ACCENT_TEXT), StrokeKind::Inside);
    }
    let t = title.to_string();
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, t.clone()));
    resp
}

/// Status dot: colour changes fade over, and while something is applied (stream or
/// test) a ring pulses out of it.
/// How long the status dot pulses after a profile was applied (five rounds).
const PULSE_SECONDS: f64 = 8.0;

fn status_dot(ui: &Ui, c: Pos2, color: Color32, pulsing: bool) {
    let id = egui::Id::new("status-dot");
    let now = ui.input(|i| i.time);
    // (from, to, start time) of the current colour fade
    let (from, to, t0) = ui.data(|d| d.get_temp::<(Color32, Color32, f64)>(id)).unwrap_or((color, color, now));
    let (from, to, t0) = if to != color { (lerp_color(from, to, ((now - t0) / 0.3) as f32), color, now) } else { (from, to, t0) };
    ui.data_mut(|d| d.insert_temp(id, (from, to, t0)));
    let k = ((now - t0) / 0.3) as f32;
    let col = lerp_color(from, to, ease_out(k));
    if k < 1.0 {
        ui.ctx().request_repaint();
    }
    // The ring pulses for a few rounds after the state turns on, then the dot stays
    // still: every animation frame redraws the whole window.
    let pulse_id = egui::Id::new("status-dot-pulse");
    let since = if pulsing { ui.data_mut(|d| *d.get_temp_mut_or_insert_with(pulse_id, || now)) } else {
        ui.data_mut(|d| d.remove::<f64>(pulse_id));
        now
    };
    if pulsing && now - since < PULSE_SECONDS && winutil::main_visible() {
        let phase = (((now - since) % 1.6) / 1.6) as f32;
        let ring = 4.0 + 7.0 * ease_out(phase);
        ui.painter().circle_stroke(c, ring, Stroke::new(1.5_f32, col.gamma_multiply(0.6 * (1.0 - phase))));
        ui.ctx().request_repaint_after(Duration::from_millis(33));
    }
    ui.painter().circle_filled(c, 4.0, col);
}

/// Sidebar entry background: fades in on hover, darkens while pressed, and the
/// selected entry gets an accent bar that grows in.
fn nav_background(ui: &Ui, resp: &Response, rect: Rect, selected: bool) {
    let (h, d) = interact_anim(ui, resp, true);
    let s = ui.ctx().animate_bool_with_time(resp.id.with("sel"), selected, 0.18);
    let mut bg = lerp_rgba(Color32::TRANSPARENT, HOVER, h);
    bg = lerp_rgba(bg, ELEV, s);
    bg = lerp_rgba(bg, Color32::from_rgb(52, 52, 56), d);
    // Inset from the sidebar edges so the rounded corners show.
    let body = rect.shrink2(Vec2::new(6.0, 2.0)).shrink(d * 1.0);
    ui.painter().rect_filled(body, 10.0, bg);
    if s > 0.01 {
        let hgt = (body.height() - 18.0) * ease_out(s);
        // In the free margin left of the background, clear of the icon.
        let bar = Rect::from_center_size(Pos2::new(rect.left() + 2.5, body.center().y), Vec2::new(3.0, hgt));
        ui.painter().rect_filled(bar, 1.5, ACCENT);
    }
    click_ripple(ui, resp, body, 10.0);

}

/// Sidebar action like "+ Add device": same height, indent and hover as the entries,
/// the plus centred under the icons and the text in line with the names.
fn nav_action(ui: &mut Ui, title: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::click());
    nav_background(ui, &resp, rect, false);
    let h = ui.ctx().animate_bool_with_time(resp.id.with("hover"), resp.hovered(), 0.12);
    let color = lerp_color(ACCENT_TEXT, Color32::WHITE, h * 0.3);
    let p = ui.painter();
    let c = Pos2::new(rect.left() + 26.0, rect.center().y);
    let st = Stroke::new(1.6_f32, color);
    p.line_segment([c - Vec2::new(6.0, 0.0), c + Vec2::new(6.0, 0.0)], st);
    p.line_segment([c - Vec2::new(0.0, 6.0), c + Vec2::new(0.0, 6.0)], st);
    p.text(Pos2::new(rect.left() + 52.0, rect.center().y), Align2::LEFT_CENTER, title, FontId::proportional(14.0), color);
    if resp.has_focus() && keyboard_nav(ui) {
        p.rect_stroke(rect.shrink2(Vec2::new(6.0, 2.0)), 10.0, Stroke::new(2.0_f32, ACCENT_TEXT), StrokeKind::Inside);
    }
    let t = title.to_string();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, t.clone()));
    resp
}

/// Yellow of Buy Me a Coffee
const COFFEE: Color32 = Color32::from_rgb(255, 221, 0);
const SUPPORT_URL: &str = "https://buymeacoffee.com/sok00";

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Opens the fixed support page in the browser (no other address can get here).
fn open_support_page() {
    let (op, url) = (crate::ffi::wide("open"), crate::ffi::wide(SUPPORT_URL));
    unsafe { crate::ffi::ShellExecuteW(std::ptr::null_mut(), op.as_ptr(), url.as_ptr(), std::ptr::null(), std::ptr::null(), 1) };
}

/// Cup with handle and steam, centred near `c`.
fn coffee_cup(p: &egui::Painter, c: Pos2, color: Color32) {
    let s = Stroke::new(1.5_f32, color);
    p.rect_stroke(Rect::from_min_max(Pos2::new(c.x - 6.0, c.y - 3.5), Pos2::new(c.x + 4.0, c.y + 5.0)), 2.0, s, StrokeKind::Middle);
    p.circle_stroke(Pos2::new(c.x + 5.5, c.y + 0.5), 2.2, s);
    for dx in [-3.0, 1.0] {
        p.line_segment([Pos2::new(c.x + dx, c.y - 9.0), Pos2::new(c.x + dx, c.y - 6.0)], s);
    }
}

/// Just the cup, quiet in the sidebar at `rect`; a yellow circle under the mouse.
fn coffee_icon(ui: &mut Ui, rect: Rect) -> Response {
    let resp = ui.interact(rect, ui.id().with("coffee"), Sense::click());
    let t = ui.ctx().animate_bool_with_time(resp.id, resp.hovered() || resp.has_focus(), 0.15);
    let p = ui.painter();
    if t > 0.0 {
        p.circle_filled(rect.center(), 15.0, COFFEE.gamma_multiply(t));
    }
    coffee_cup(p, rect.center() + Vec2::new(-0.5, 1.5), TEXT3.lerp_to_gamma(Color32::from_rgb(20, 20, 22), t));
    if keyboard_nav(ui) && resp.has_focus() {
        p.circle_stroke(rect.center(), 17.0, Stroke::new(2.0_f32, ACCENT));
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!("Kaffee spendieren", "Buy me a coffee"))
}

/// "Buy me a coffee" pill with a cup; turns yellow under the mouse.
fn coffee_button(ui: &mut Ui) -> Response {
    let text = tr!("Kaffee spendieren", "Buy me a coffee");
    let font = FontId::new(13.0, sb());
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, TEXT);
    let size = Vec2::new(galley.size().x + 46.0, 30.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let t = ui.ctx().animate_bool_with_time(resp.id, resp.hovered() || resp.has_focus(), 0.15);
    let fill = Color32::from_rgb(38, 38, 42).lerp_to_gamma(COFFEE, t);
    let fg = TEXT2.lerp_to_gamma(Color32::from_rgb(20, 20, 22), t);
    let radius = rect.height() / 2.0;
    let p = ui.painter();
    p.rect_filled(rect, radius, fill);
    coffee_cup(p, Pos2::new(rect.left() + 20.0, rect.center().y + 1.0), fg);
    p.galley(Pos2::new(rect.left() + 34.0, rect.center().y - galley.size().y / 2.0), galley, fg);
    if keyboard_nav(ui) && resp.has_focus() {
        p.rect_stroke(rect.expand(2.0), radius + 2.0, Stroke::new(2.0_f32, ACCENT), StrokeKind::Outside);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(SUPPORT_URL)
}

/// Sidebar line for a program profile, with the refresh rate (the usual reason for one).
fn program_summary(p: &Profile) -> String {
    if p.enabled && p.mode == ProfileMode::Virtual {
        trf!("Virtuell {} × {}", "Virtual {} × {}", p.virt_width, p.virt_height)
    } else if p.enabled {
        format!("{} × {} @ {} Hz", p.width, p.height, p.hz)
    } else {
        tr!("Aus", "Off").into()
    }
}

fn nav_simple(ui: &mut Ui, selected: bool, g: Glyph, title: &str) -> Response {
    nav_simple_badge(ui, selected, g, title, false)
}

/// Like `nav_simple`, with an optional dot at the right (e.g. update waiting).
fn nav_simple_badge(ui: &mut Ui, selected: bool, g: Glyph, title: &str, badge: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::click());
    nav_background(ui, &resp, rect, selected);
    let p = ui.painter();
    glyph(p, Pos2::new(rect.left() + 22.0, rect.center().y), g, TEXT3);
    p.text(Pos2::new(rect.left() + 44.0, rect.center().y), Align2::LEFT_CENTER, title, FontId::proportional(14.0), TEXT);
    if badge {
        p.circle_filled(Pos2::new(rect.right() - 20.0, rect.center().y), 4.0, GREEN);
    }
    resp
}

fn link_button(ui: &mut Ui, text: &str) -> Response {
    button(ui, text, Btn::Link, true)
}

/// Mode control "Change resolution | Virtual display".
fn segmented(ui: &mut Ui, mode: &mut ProfileMode) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::hover());
    let half = (rect.width() - 6.0) / 2.0;
    let items = [(ProfileMode::Resolution, tr!("Auflösung ändern", "Change resolution")), (ProfileMode::Virtual, tr!("Virtueller Bildschirm", "Virtual display"))];
    let t = ui.ctx().animate_value_with_time(
        ui.id().with("seg_anim"),
        if *mode == ProfileMode::Virtual { 1.0 } else { 0.0 },
        0.18,
    );
    ui.painter().rect_filled(rect, 10.0, CELL);
    for (i, (m, _)) in items.iter().enumerate() {
        let r = Rect::from_min_size(rect.min + Vec2::new(3.0 + i as f32 * half, 3.0), Vec2::new(half, 34.0));
        let resp = ui.interact(r, ui.id().with(("seg", i)), Sense::click());
        if resp.clicked() {
            *mode = *m;
        }
        let (h, d) = interact_anim(ui, &resp, *mode != *m);
        if h > 0.0 {
            ui.painter().rect_filled(r.shrink(d), 8.0, lerp_rgba(Color32::TRANSPARENT, HOVER, h));
        }
    }
    let ind = Rect::from_min_size(rect.min + Vec2::new(3.0 + t * half, 3.0), Vec2::new(half, 34.0));
    ui.painter().rect_filled(ind, 8.0, OFF);
    for (i, (m, label)) in items.iter().enumerate() {
        let center = rect.min + Vec2::new(3.0 + i as f32 * half + half / 2.0, 20.0);
        let color = if *mode == *m { Color32::WHITE } else { TEXT2 };
        ui.painter().text(center, Align2::CENTER_CENTER, *label, FontId::new(14.0, sb()), color);
    }
}

fn banner(ui: &mut Ui, fill: Color32, border: Color32, dot: Color32, add: impl FnOnce(&mut Ui)) {
    egui::Frame::default()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(12)
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                // Long banner text wraps instead of running out of the window.
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                let (r, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 5.0, dot);
                add(ui);
            });
        });
}

/// Row "Resolution: Match device | Fixed" with a hint about the detected output size.
fn res_source_row(ui: &mut Ui, p: &mut Profile, known: Option<(u32, u32)>, is_device: bool) {
    let hint = match (p.auto_res, known, is_device) {
        (true, Some((w, h)), true) => trf!("Folgt der Anzeige des Geräts, zuletzt {w} × {h}", "Follows the device's display, last seen at {w} × {h}"),
        (true, None, true) => tr!("Folgt der Anzeige des Geräts (wird beim ersten Stream erkannt)", "Follows the device's display (detected on the first stream)").to_string(),
        (true, _, false) => tr!("Folgt der Anzeige des Geräts, das gerade streamt", "Follows the display of whichever device is streaming").to_string(),
        (false, _, _) => tr!("Immer die Auflösung unten, egal was das Gerät ausgibt", "Always the resolution below, whatever the device outputs").to_string(),
    };
    row(ui, true, tr!("Auflösung", "Resolution"), Some(&hint), |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if chip(ui, !p.auto_res, tr!("Fest eingestellt", "Fixed")).clicked() {
            p.auto_res = false;
        }
        if chip(ui, p.auto_res, tr!("Wie das Gerät", "Match device")).on_hover_text(tr!("Steam Deck in der Hand: 1280 × 800. Am Fernseher: dessen Auflösung, z. B. 1920 × 1080.", "Steam Deck handheld: 1280 × 800. Docked to a TV: the TV's resolution, e.g. 1920 × 1080.")).clicked() {
            p.auto_res = true;
        }
    });
}

fn modes_for(cache: &mut HashMap<String, Vec<Mode>>, device: &str) -> Vec<Mode> {
    cache.entry(device.to_string()).or_insert_with(|| display::list_modes(device)).clone()
}

// --- App ------------------------------------------------------------------------

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, cfg: Config, shared: Shared, tx: Sender<Command>, updates: Updater) -> Self {
        let ctx = cc.egui_ctx.clone();
        let rp = ctx.clone();
        crate::logger::set_repaint(Box::new(move || rp.request_repaint()));
        install_fonts(&ctx);
        install_style(&ctx);
        create_tray(&ctx, tx.clone(), updates.clone());
        // Just updated? Compare with the version that ran last time (empty on a new install).
        let mut cfg = cfg;
        let saved_cfg = cfg.clone();
        let current = updater::current_version().to_string();
        let updated_from = Some(cfg.last_version.clone()).filter(|prev| !prev.is_empty() && updater::is_newer(&current, prev));
        cfg.last_version = current.clone();
        if cfg.first_start == 0 {
            cfg.first_start = unix_now();
        }
        if updated_from.is_some() {
            crate::logger::log(trf!("Aktualisiert auf Version {}.", "Updated to version {}.", current));
            if cfg.notify_toast {
                let text = trf!(
                    "SteamPlay Screen Changer wurde auf {} aktualisiert.",
                    "SteamPlay Screen Changer was updated to {}.",
                    current
                );
                std::thread::spawn(move || {
                    // Give the tray icon a moment; skip if the window is open anyway.
                    std::thread::sleep(Duration::from_secs(4));
                    if !winutil::main_visible() {
                        updater::notify(tr!("Update installiert", "Update installed"), &text);
                    }
                });
            }
        }
        Self {
            updates,
            updated_from,
            page_key: (Sel::Welcome, usize::MAX),
            page_since: 0.0,
            saved_cfg,
            cfg,
            shared,
            tx,
            sel: Sel::Device(0),
            displays: display::list_displays(true),
            displays_at: Instant::now(),
            modes: HashMap::new(),
            autostart: config::autostart_enabled(),
            adding_device: false,
            focus_new_name: false,
            new_name: String::new(),
            game_search: String::new(),
            manual_game: String::new(),
            program_search: String::new(),
            manual_program: String::new(),
            windowed: None,
            installed: None,
            info: None,
            guide: Guide::default(),
            logo: None,
            prog_draft: None,
            prog_ask: ProgAsk::None,
        }
        .with_start_page()
    }

    /// Developer aid for screenshots: `SPSC_PAGE=help|settings|log|game|addgame|program|addprogram|adddevice|guide|welcome`
    /// opens the app on that page.
    fn with_start_page(mut self) -> Self {
        let page = std::env::var("SPSC_PAGE").unwrap_or_default().to_ascii_lowercase();
        self.sel = match page.as_str() {
            "help" => Sel::Help,
            "settings" => Sel::Settings,
            "log" => Sel::Log,
            "addgame" => Sel::AddGame,
            "addprogram" => {
                // Made-up list: screenshots must not show what runs on this PC.
                self.windowed = Some(["Discord.exe", "obs64.exe", "Spotify.exe"].map(String::from).to_vec());
                Sel::AddProgram
            }
            "program" if !self.cfg.programs.is_empty() => {
                // SPSC_TEXT=unsaved|ask shows the save step with a made-up change.
                let ask = std::env::var("SPSC_TEXT").unwrap_or_default();
                if ask == "unsaved" || ask == "ask" {
                    let orig = self.cfg.programs[0].clone();
                    let edit = Profile { mode: ProfileMode::Virtual, ..orig.clone() };
                    self.prog_draft = Some(ProgDraft { idx: 0, orig, edit });
                    self.prog_ask = if ask == "ask" { ProgAsk::Confirm } else { ProgAsk::None };
                }
                Sel::Program(0)
            }
            "adddevice" => {
                self.adding_device = true;
                self.new_name = std::env::var("SPSC_TEXT").unwrap_or_default();
                self.focus_new_name = true;
                Sel::Device(0)
            }
            "game" if !self.cfg.games.is_empty() => Sel::Game(0),
            "welcome" => Sel::Welcome,
            "guide" => {
                self.start_guide();
                if let Some(step) = std::env::var("SPSC_STEP").ok().and_then(|v| v.parse().ok()) {
                    self.guide.step = step;
                }
                Sel::Guide
            }
            _ => match page.strip_prefix("device").and_then(|n| n.parse::<usize>().ok()) {
                Some(n) if n < self.cfg.profiles.len() => Sel::Device(n),
                _ => self.sel,
            },
        };
        self
    }

    /// The app icon as a texture (loaded once).
    fn logo(&mut self, ctx: &egui::Context) -> egui::TextureHandle {
        self.logo
            .get_or_insert_with(|| {
                let img = egui::ColorImage::from_rgba_unmultiplied([256, 256], &crate::icon::app_256());
                ctx.load_texture("app-logo", img, egui::TextureOptions::LINEAR)
            })
            .clone()
    }

    fn start_guide(&mut self) {
        let mut g = Guide { autostart: self.autostart, ..Default::default() };
        // Preselect the first known device, preferring a Steam Deck
        let devices: Vec<&Profile> = self.cfg.profiles.iter().filter(|p| !p.is_fallback()).collect();
        if let Some(p) = devices.iter().find(|p| p.device.to_lowercase().contains("deck")).or(devices.first()) {
            g.device = p.device.clone();
            g.mode = p.mode;
            g.auto_res = p.auto_res || !p.enabled;
            (g.width, g.height, g.hz) = (p.width, p.height, p.hz);
        }
        self.guide = g;
        self.sel = Sel::Guide;
    }

    fn finish_guide(&mut self) {
        let g = &self.guide;
        let name = if g.device.is_empty() { g.new_device.trim().to_string() } else { g.device.clone() };
        let idx = match self.cfg.profiles.iter().position(|p| p.device.eq_ignore_ascii_case(&name)) {
            Some(i) => i,
            None => {
                self.cfg.profiles.push(Profile::new(&name));
                self.cfg.profiles.len() - 1
            }
        };
        let p = &mut self.cfg.profiles[idx];
        p.enabled = true;
        p.mode = g.mode;
        p.auto_res = g.auto_res;
        match g.mode {
            ProfileMode::Resolution => (p.width, p.height, p.hz) = (g.width, g.height, g.hz),
            ProfileMode::Virtual => (p.virt_width, p.virt_height, p.virt_hz) = (g.width, g.height, g.hz),
        }
        if g.autostart != self.autostart {
            match config::set_autostart(g.autostart) {
                Ok(()) => self.autostart = g.autostart,
                Err(e) => crate::logger::log(trf!("Autostart konnte nicht geändert werden: {e}", "Couldn't change autostart: {e}")),
            }
        }
        self.cfg.onboarded = true;
        crate::logger::log(trf!("Einrichtung abgeschlossen: Profil „{name}“ ist eingeschaltet.", "Setup finished: profile “{name}” is on."));
        self.sel = Sel::Device(idx);
    }

    // ------------------------------------------------------------- welcome

    fn welcome_view(&mut self, ui: &mut Ui, st: &Status) {
        ui.vertical_centered(|ui| {
            ui.add_space(30.0);
            let logo = self.logo(ui.ctx());
            ui.add(egui::Image::new((logo.id(), Vec2::splat(96.0))));
            ui.add_space(18.0);
            ui.label(RichText::new(tr!("Willkommen bei SteamPlay Screen Changer", "Welcome to SteamPlay Screen Changer")).family(sb()).size(28.0));
            ui.add_space(2.0);
            ui.label(
                RichText::new(tr!("Sobald du mit Steam Remote Play streamst, stellt das Programm deinen PC auf eine passende Auflösung um. Endet der Stream, kommt die alte zurück.", "When you stream with Steam Remote Play, your PC switches to a resolution that fits the device. When the stream ends, the old one comes back."))
                    .size(15.0)
                    .color(TEXT2),
            );
        });
        ui.add_space(26.0);
        let features: [(Glyph, &str, &str); 4] = [
            (Glyph::Handheld, tr!("Pro Gerät", "Per device"), tr!("Steam Deck, Laptop, Fernseher: Jedes Gerät bekommt seine eigene Auflösung.", "Steam Deck, laptop, TV: each device gets its own resolution.")),
            (Glyph::All, tr!("Erkennt den Fernseher", "Spots the TV"), tr!("Deck in der Hand 1280 × 800, am Fernseher 1920 × 1080. Das Programm liest es aus dem Steam-Protokoll.", "A handheld Deck is 1280 × 800, docked to a TV it's 1920 × 1080. The app reads this from Steam's log.")),
            (Glyph::Game, tr!("Pro Spiel", "Per game"), tr!("Einzelne Spiele können eine eigene Auflösung bekommen.", "Single games can have their own resolution.")),
            (Glyph::Pc, tr!("Sicher zurück", "Always restored"), tr!("Nach dem Stream, beim Beenden und sogar nach einem Absturz kommt die alte Anzeige zurück.", "After the stream, on quit, even after a crash, your old display settings come back.")),
        ];
        group(ui, None, |ui| {
            for (i, (g, t, d)) in features.iter().enumerate() {
                row_block(ui, i == 0, |ui| {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                        ui.painter().rect_filled(r, 9.0, ELEV);
                        glyph(ui.painter(), r.center(), *g, ACCENT_TEXT);
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.label(RichText::new(*t).family(sb()));
                            ui.label(RichText::new(*d).size(13.0).color(TEXT2));
                        });
                    });
                });
            }
        });
        if let Some(h) = &self.cfg.home {
            ui.add_space(8.0);
            banner(ui, CELL, BORDER, GREEN, |ui| {
                ui.label(trf!(
                    "Deine normale Anzeige: {} × {} @ {} Hz auf {}. Nach jedem Stream kehrt der Monitor dahin zurück. Ändern kannst du das unter Einstellungen.",
                    "Your normal display: {} × {} @ {} Hz on {}. After every stream the monitor goes back to it. You can change this in Settings.",
                    h.width, h.height, h.hz, h.monitor_name
                ));
            });
        }
        ui.add_space(8.0);
        group(ui, None, |ui| {
            row(
                ui,
                true,
                tr!("Updates automatisch installieren", "Install updates automatically"),
                Some(tr!(
                    "Neue Versionen kommen von GitHub, sind signiert und werden nie während eines Streams installiert. Ändern kannst du das jederzeit unter Einstellungen.",
                    "New versions come from GitHub, are signed and are never installed during a stream. You can change this any time in Settings."
                )),
                |ui| {
                    if toggle(ui, &mut self.cfg.update_auto_install).changed() && self.cfg.update_auto_install {
                        self.cfg.update_check = true;
                    }
                },
            );
        });
        if st.steam_dir.is_none() {
            ui.add_space(8.0);
            banner(ui, RED_BG, Color32::from_rgb(90, 40, 40), RED, |ui| {
                ui.label(tr!("Steam wurde nicht gefunden. Installiere oder starte Steam, das Programm wartet so lange.", "Steam wasn't found. Install or start Steam; the app waits until it shows up."));
            });
        }
        ui.add_space(24.0);
        ui.vertical_centered(|ui| {
            if primary_button(ui, tr!("   Einrichtung starten   ", "   Start setup   ")).clicked() {
                self.start_guide();
            }
            ui.add_space(4.0);
            if link_button(ui, tr!("Überspringen und selbst einstellen", "Skip and set it up myself")).clicked() {
                self.cfg.onboarded = true;
                self.sel = Sel::Device(0);
            }
            ui.add_space(6.0);
            ui.label(RichText::new(tr!("Dauert etwa eine Minute. Unter Einstellungen kannst du den Assistenten später noch einmal starten.", "Takes about a minute. You can run it again later from Settings.")).size(12.5).color(TEXT2));
        });
    }

    // ------------------------------------------------------------- setup assistant

    fn guide_view(&mut self, ui: &mut Ui, st: &Status) {
        // progress
        ui.horizontal(|ui| {
            for (i, name) in guide_steps().iter().enumerate() {
                let done = i < self.guide.step;
                let cur = i == self.guide.step;
                let (r, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                let fill = if done || cur { ACCENT } else { OFF };
                ui.painter().circle_filled(r.center(), 11.0, fill);
                let t = if done { "✓".to_string() } else { (i + 1).to_string() };
                ui.painter().text(r.center(), Align2::CENTER_CENTER, t, FontId::new(12.0, sb()), Color32::WHITE);
                ui.label(RichText::new(*name).color(if cur { TEXT } else { TEXT2 }).family(if cur { sb() } else { FontFamily::Proportional }));
                if i + 1 < guide_steps().len() {
                    let (l, _) = ui.allocate_exact_size(Vec2::new(28.0, 24.0), Sense::hover());
                    ui.painter().hline(l.x_range(), l.center().y, Stroke::new(1.5_f32, if done { ACCENT } else { OFF }));
                }
            }
        });
        ui.add_space(22.0);

        let can_next = match self.guide.step {
            0 => !self.guide.device.is_empty() || !self.guide.new_device.trim().is_empty(),
            _ => true,
        };
        match self.guide.step {
            0 => self.guide_device(ui, st),
            1 => self.guide_mode(ui, st),
            2 => self.guide_resolution(ui),
            _ => self.guide_done(ui),
        }

        ui.add_space(26.0);
        ui.horizontal(|ui| {
            if self.guide.step > 0 {
                if secondary_button(ui, tr!("Zurück", "Back")).clicked() {
                    self.guide.step -= 1;
                }
            } else if secondary_button(ui, tr!("Abbrechen", "Cancel")).clicked() {
                self.sel = if self.cfg.onboarded { Sel::Settings } else { Sel::Welcome };
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let last = self.guide.step + 1 == guide_steps().len();
                let label = if last { tr!("Fertig, Profil einschalten", "Done, turn profile on") } else { tr!("Weiter", "Next") };
                let b = ui.add_enabled_ui(can_next, |ui| primary_button(ui, &format!("  {label}  "))).inner;
                if b.clicked() {
                    if last {
                        self.finish_guide();
                    } else {
                        self.guide.step += 1;
                    }
                }
            });
        });
    }

    fn guide_device(&mut self, ui: &mut Ui, st: &Status) {
        ui.label(RichText::new(tr!("Wohin streamst du?", "Where do you stream to?")).family(sb()).size(26.0));
        ui.label(RichText::new(tr!("Wähle das Gerät, auf dem du spielst. Weitere kannst du später hinzufügen.", "Pick the device you play on. You can add more later.")).color(TEXT2));
        ui.add_space(10.0);
        let devices: Vec<String> = self.cfg.profiles.iter().filter(|p| !p.is_fallback()).map(|p| p.device.clone()).collect();
        if !devices.is_empty() {
            group(ui, Some(tr!("Von Steam erkannte Geräte", "Devices Steam has seen")), |ui| {
                for (i, d) in devices.iter().enumerate() {
                    let sel = self.guide.device == *d;
                    let live = st.stream_active && st.stream_device.eq_ignore_ascii_case(d);
                    let g = if d.to_lowercase().contains("deck") { Glyph::Handheld } else { Glyph::Pc };
                    if i > 0 {
                        let r = ui.available_rect_before_wrap();
                        ui.painter().hline(r.left() + 16.0..=r.right(), r.top(), Stroke::new(1.0_f32, SEP));
                    }
                    egui::Frame::default().inner_margin(Margin::symmetric(8, 4)).show(ui, |ui| {
                        let sub = if live { tr!("streamt gerade", "streaming now") } else if sel { tr!("ausgewählt", "selected") } else { "" };
                        if nav_item(ui, sel, g, if sel { ACCENT } else { OFF }, d, sub, ACCENT_TEXT, live).clicked() {
                            self.guide.device = d.clone();
                            self.guide.new_device.clear();
                        }
                    });
                }
            });
        } else {
            banner(ui, CELL, SEP, ORANGE, |ui| {
                ui.label(
                    RichText::new(tr!("Steam hat noch kein Gerät gemeldet. Starte kurz einen Stream oder trag den Namen unten ein.", "Steam hasn't reported a device yet. Start a short stream, or type the name below."))
                        .color(TEXT3),
                );
            });
        }
        group(ui, Some(tr!("Anderes Gerät", "Other device")), |ui| {
            row_block(ui, true, |ui| {
                ui.label(RichText::new(tr!("Gerätename wie in Steam (am Steam Deck: Einstellungen → System → Gerätename)", "Device name as Steam shows it (on a Steam Deck: Settings → System → Device name)")).size(12.5).color(TEXT2));
                let te = text_field(ui, &mut self.guide.new_device, tr!("z. B. steamdeck", "e.g. steamdeck"), 280.0);
                if te.changed() && !self.guide.new_device.trim().is_empty() {
                    self.guide.device.clear();
                }
            });
        });
    }

    fn guide_mode(&mut self, ui: &mut Ui, st: &Status) {
        ui.label(RichText::new(tr!("Wie soll umgestellt werden?", "How should it switch?")).family(sb()).size(26.0));
        ui.label(RichText::new(tr!("Im Zweifel „Auflösung ändern“: Das klappt immer und braucht keine Zusatzsoftware.", "If unsure, pick “Change resolution”. It always works and needs nothing extra.")).color(TEXT2));
        ui.add_space(10.0);
        let parsec = if st.parsec_installed { tr!("Parsec VDD ist installiert.", "Parsec VDD is installed.") } else { tr!("Braucht den kostenlosen Treiber Parsec VDD (lässt sich später einrichten).", "Needs the free Parsec VDD driver (you can set that up later).") };
        let cards = [
            (ProfileMode::Resolution, Glyph::Pc, tr!("Auflösung ändern", "Change resolution"), tr!("Empfohlen", "Recommended"), tr!("Dein Monitor läuft während des Streams in der Auflösung des Geräts und bekommt danach seine alte zurück.", "Your monitor runs at the device's resolution while you stream, then gets its old one back.").to_string()),
            (ProfileMode::Virtual, Glyph::All, tr!("Virtueller Bildschirm", "Virtual display"), tr!("Für Fortgeschrittene", "For advanced users"), trf!("Steam streamt einen zusätzlichen, unsichtbaren Bildschirm, und dein Monitor bleibt, wie er ist. {parsec}", "Steam streams an extra, invisible display and your monitor stays as it is. {parsec}")),
        ];
        ui.columns(2, |cols| {
            for (col, (m, g, t, tag, d)) in cols.iter_mut().zip(cards.iter()) {
                let sel = self.guide.mode == *m;
                let resp = egui::Frame::default()
                    .fill(if sel { Color32::from_rgb(18, 36, 60) } else { CELL })
                    .stroke(Stroke::new(if sel { 2.0_f32 } else { 1.0_f32 }, if sel { ACCENT } else { SEP }))
                    .corner_radius(14)
                    .inner_margin(Margin::same(18))
                    .show(col, |ui| {
                        ui.set_width(ui.available_width());
                        ui.set_min_height(170.0);
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                        ui.painter().rect_filled(r, 10.0, if sel { ACCENT } else { ELEV });
                        glyph(ui.painter(), r.center(), *g, Color32::WHITE);
                        ui.add_space(4.0);
                        ui.label(RichText::new(*t).family(sb()).size(17.0));
                        ui.label(RichText::new(*tag).size(12.5).color(if sel { ACCENT_TEXT } else { TEXT2 }));
                        ui.add_space(2.0);
                        ui.label(RichText::new(d).size(13.0).color(TEXT3));
                    })
                    .response
                    .interact(Sense::click());
                if resp.clicked() {
                    self.guide.mode = *m;
                }
            }
        });
    }

    fn guide_resolution(&mut self, ui: &mut Ui) {
        ui.label(RichText::new(tr!("Welche Auflösung?", "Which resolution?")).family(sb()).size(26.0));
        ui.label(RichText::new(tr!("„Wie das Gerät“ merkt, ob du in der Hand oder am Fernseher spielst.", "“Match device” notices whether you're playing handheld or on a TV.")).color(TEXT2));
        ui.add_space(10.0);
        let g = &mut self.guide;
        group(ui, None, |ui| {
            for (i, (auto, t, d)) in [
                (true, tr!("Wie das Gerät (empfohlen)", "Match device (recommended)"), tr!("Folgt dem, was das Gerät ausgibt: Steam Deck in der Hand 1280 × 800, am Fernseher z. B. 1920 × 1080. Steckst du das Deck mitten im Stream um, zieht die Auflösung nach.", "Follows what the device outputs: Steam Deck handheld 1280 × 800, on a TV e.g. 1920 × 1080. Dock or undock mid-stream and the resolution follows.")),
                (false, tr!("Feste Auflösung", "Fixed resolution"), tr!("Immer genau die Auflösung, die du hier wählst.", "Always exactly the resolution you pick here.")),
            ]
            .into_iter()
            .enumerate()
            {
                row_block(ui, i == 0, |ui| {
                    let resp = ui
                        .horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                            let sel = g.auto_res == auto;
                            ui.painter().circle_stroke(r.center(), 9.0, Stroke::new(1.5_f32, if sel { ACCENT } else { BORDER }));
                            if sel {
                                ui.painter().circle_filled(r.center(), 5.5, ACCENT);
                            }
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                ui.label(RichText::new(t).family(sb()));
                                ui.label(RichText::new(d).size(13.0).color(TEXT2));
                            });
                        })
                        .response
                        .interact(Sense::click());
                    if resp.clicked() {
                        g.auto_res = auto;
                    }
                });
            }
        });
        let title = if g.auto_res { tr!("Ersatz-Auflösung, bis das Gerät erkannt ist", "Fallback until the device is detected") } else { tr!("Auflösung", "Resolution") };
        group(ui, Some(title), |ui| {
            row_block(ui, true, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (name, w, h) in PRESETS.iter().take(5) {
                        let sel = g.width == *w && g.height == *h;
                        if chip(ui, sel, &format!("{name}  {w} × {h}")).clicked() {
                            g.width = *w;
                            g.height = *h;
                        }
                    }
                });
            });
            row(ui, false, tr!("Bildwiederholrate", "Refresh rate"), None, |ui| {
                egui::ComboBox::from_id_salt("guide_hz").width(120.0).selected_text(format!("{} Hz", g.hz)).show_ui(ui, |ui| {
                    for z in HZ_CHOICES {
                        ui.selectable_value(&mut g.hz, *z, format!("{z} Hz"));
                    }
                });
            });
        });
    }

    fn guide_done(&mut self, ui: &mut Ui) {
        ui.label(RichText::new(tr!("Alles bereit", "All set")).family(sb()).size(26.0));
        ui.label(RichText::new(tr!("Ab jetzt reicht es, einen Stream zu starten.", "From now on, just start a stream.")).color(TEXT2));
        ui.add_space(10.0);
        let g = &mut self.guide;
        let name = if g.device.is_empty() { g.new_device.trim().to_string() } else { g.device.clone() };
        let mode = match g.mode {
            ProfileMode::Resolution => tr!("Auflösung ändern", "Change resolution"),
            ProfileMode::Virtual => tr!("Virtueller Bildschirm", "Virtual display"),
        };
        let res = if g.auto_res { trf!("Wie das Gerät (sonst {} × {})", "Match device (otherwise {} × {})", g.width, g.height) } else { format!("{} × {}", g.width, g.height) };
        group(ui, Some(tr!("Zusammenfassung", "Summary")), |ui| {
            row(ui, true, tr!("Gerät", "Device"), None, |ui| {
                ui.label(RichText::new(&name).color(TEXT2));
            });
            row(ui, false, tr!("Modus", "Mode"), None, |ui| {
                ui.label(RichText::new(mode).color(TEXT2));
            });
            row(ui, false, tr!("Auflösung", "Resolution"), None, |ui| {
                ui.label(RichText::new(&res).color(TEXT2));
            });
            row(ui, false, tr!("Bildwiederholrate", "Refresh rate"), None, |ui| {
                ui.label(RichText::new(format!("{} Hz", g.hz)).color(TEXT2));
            });
        });
        group(ui, Some(tr!("Allgemein", "General")), |ui| {
            row(ui, true, tr!("Mit Windows starten", "Start with Windows"), Some(tr!("Läuft im Infobereich und verpasst so keinen Stream", "Sits in the notification area so it never misses a stream")), |ui| {
                toggle(ui, &mut g.autostart);
            });
        });
        ui.add_space(6.0);
        group(ui, Some(tr!("So geht es weiter", "What happens next")), |ui| {
            for (i, t) in [
                tr!("1.  Starte einen Stream auf dem Gerät, und die Auflösung wird umgestellt.", "1.  Start a stream on the device and the resolution switches."),
                tr!("2.  Beende den Stream, und die alte Auflösung kommt zurück.", "2.  End the stream and the old resolution comes back."),
                tr!("3.  Schließt du das Fenster, läuft das Programm im Infobereich unten rechts weiter. Dort kannst du es auch pausieren.", "3.  Closing the window only hides it. The app keeps running in the notification area (bottom right), where you can also pause it."),
                tr!("4.  Das (i) neben einer Einstellung erklärt, wofür sie gut ist.", "4.  The (i) next to a setting explains what it's for."),
            ]
            .into_iter()
            .enumerate()
            {
                row_block(ui, i == 0, |ui| {
                    ui.label(RichText::new(t).color(TEXT3));
                });
            }
        });
    }

    fn refresh_displays(&mut self) {
        self.displays = display::list_displays(true);
        self.displays_at = Instant::now();
        self.modes.clear();
    }

    fn sync_config(&mut self, st: &Status) {
        // Add devices Steam has seen (switched off). Skipped in screenshot mode
        // (SPSC_PAGE set) so real device names don't end up in published images.
        let screenshot_mode = std::env::var_os("SPSC_PAGE").is_some();
        for d in st.known_devices.iter().filter(|_| !screenshot_mode) {
            if !self.cfg.has_device(d) {
                self.cfg.profiles.push(Profile::new(d));
            }
        }
        if self.cfg != self.saved_cfg {
            if let Err(e) = self.cfg.save() {
                crate::logger::log(trf!("Einstellungen konnten nicht gespeichert werden: {e}", "Couldn't save settings: {e}"));
            }
            let _ = self.tx.send(Command::Config(self.cfg.clone()));
            self.updates.set_settings(self.cfg.update_settings());
            self.saved_cfg = self.cfg.clone();
        }
        match self.sel {
            Sel::Device(i) if i >= self.cfg.profiles.len() => self.sel = Sel::Device(0),
            Sel::Game(i) if i >= self.cfg.games.len() => self.sel = Sel::Device(0),
            Sel::Program(i) if i >= self.cfg.programs.len() => self.sel = Sel::Device(0),
            _ => {}
        }
    }

    // ------------------------------------------------------------- sidebar

    fn sidebar(&mut self, ui: &mut Ui, st: &Status) {
        // status card
        let (dot, title, sub) = if st.paused {
            (ORANGE, tr!("Pausiert", "Paused").to_string(), tr!("Streams stellen nichts um", "Streams won't switch anything").to_string())
        } else if let Some(a) = st.applied.as_ref().filter(|a| a.is_test) {
            let _ = a;
            (ACCENT, tr!("Test läuft", "Test running").to_string(), trf!("Zurück in {} s", "Back in {} s", st.test_remaining.unwrap_or(0)))
        } else if let Some(prog) = st.applied.as_ref().and_then(|a| a.program.clone()) {
            (GREEN, tr!("Programm aktiv", "Program active").to_string(), trf!("{prog} läuft", "{prog} is running"))
        } else if st.applied.is_some() {
            let sub = match &st.stream_game {
                Some(g) => format!("{}: {}", st.stream_device, g),
                None => trf!("{} streamt gerade", "{} is streaming", st.stream_device),
            };
            (GREEN, tr!("Stream aktiv", "Streaming").to_string(), sub)
        } else if st.stream_active {
            (ORANGE, tr!("Stream ohne Profil", "Stream without profile").to_string(), trf!("{} streamt ohne Profil", "{} is streaming", st.stream_device))
        } else if st.steam_dir.is_none() {
            (RED, tr!("Steam nicht gefunden", "Steam not found").to_string(), tr!("Steam installieren und starten", "Install and start Steam").to_string())
        } else {
            (GREEN, tr!("Bereit", "Ready").to_string(), tr!("Wartet auf Steam Remote Play", "Waiting for Steam Remote Play").to_string())
        };
        // While idle, an available update takes the second line of the card.
        let update_line = self
            .updates
            .available()
            .filter(|_| self.cfg.notify_in_app && !st.stream_active && st.applied.is_none() && !st.paused)
            .map(|r| trf!("Update {} verfügbar", "Update {} available", r.version));
        let card = egui::Frame::default()
            .fill(Color32::from_rgb(31, 31, 34))
            .corner_radius(10)
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                    status_dot(ui, r.center(), dot, st.applied.is_some());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if st.paused {
                            if chip(ui, false, tr!("Fortsetzen", "Resume")).on_hover_text(tr!("Automatische Umstellung wieder einschalten", "Switch automatic switching back on")).clicked() {
                                crate::controller::PAUSED.store(false, Ordering::Relaxed);
                                let _ = self.tx.send(Command::Pause(false));
                            }
                        }
                        // Preview of the virtual display, whenever there is one.
                        if st.virtual_available {
                            let hint = if st.viewer_open { tr!("Vorschaufenster schließen", "Close the preview window") } else { tr!("Zeigt den virtuellen Bildschirm in einem Fenster", "Shows the virtual display in a window") };
                            if chip(ui, st.viewer_open, tr!("Vorschau", "Preview")).on_hover_text(hint).clicked() {
                                let _ = self.tx.send(if st.viewer_open { Command::CloseViewer } else { Command::OpenViewer });
                            }
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                ui.label(RichText::new(title).family(sb()).size(13.0));
                                match &update_line {
                                    Some(u) => ui.add(egui::Label::new(RichText::new(u).size(12.0).color(ACCENT_TEXT)).truncate()),
                                    None => ui.add(egui::Label::new(RichText::new(sub).size(12.0).color(TEXT2)).truncate()),
                                };
                            });
                        });
                    });
                });
            });
        if update_line.is_some() {
            let card = card.response.interact(Sense::click()).on_hover_text(tr!("Zu den Updates in den Einstellungen", "Go to updates in Settings"));
            if card.clicked() {
                self.sel = Sel::Settings;
            }
        }
        ui.add_space(8.0);

        let bottom_h = 140.0;
        egui::ScrollArea::vertical()
            .max_height((ui.available_height() - bottom_h).max(120.0))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                section_label(ui, tr!("   Geräte", "   Devices"));
                for i in 0..self.cfg.profiles.len() {
                    let p = &self.cfg.profiles[i];
                    let g = if p.is_fallback() {
                        Glyph::All
                    } else if p.device.to_lowercase().contains("steamdeck") || p.device.to_lowercase().contains("deck") {
                        Glyph::Handheld
                    } else {
                        Glyph::Pc
                    };
                    let live = st.stream_active && !p.is_fallback() && p.device.eq_ignore_ascii_case(&st.stream_device);
                    let tile = if p.enabled { ACCENT } else { OFF };
                    let sub_color = if p.enabled { ACCENT_TEXT } else { TEXT2 };
                    let (title, sub) = (p.title(), p.summary());
                    if nav_item(ui, self.sel == Sel::Device(i), g, tile, &title, &sub, sub_color, live).clicked() {
                        self.sel = Sel::Device(i);
                    }
                }
                // The input row fades in and slides into place; the link fades back in on cancel.
                let open = ease_out(ui.ctx().animate_bool_with_time(egui::Id::new("add_device_open"), self.adding_device, 0.22));
                if self.adding_device {
                    ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 40.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.multiply_opacity(open);
                        // Same 6 px inset as the entries on both sides, 6 px between the parts,
                        // and all three 32 px high, so the row lines up with the entries above.
                        const GAP: f32 = 6.0;
                        ui.spacing_mut().item_spacing.x = GAP;
                        let slide = (1.0 - open) * 16.0;
                        ui.add_space(GAP + slide);
                        let ok_w = ui.painter().layout_no_wrap("OK".into(), FontId::proportional(14.0), TEXT).size().x + 28.0;
                        let field_w = ui.available_width() - GAP - ok_w - 32.0 - 2.0 * GAP;
                        let te = text_field_sized(ui, &mut self.new_name, tr!("Name wie in Steam", "Name as in Steam"), field_w, 32.0);
                        if std::mem::take(&mut self.focus_new_name) {
                            te.request_focus();
                        }
                        let name = self.new_name.trim().to_string();
                        let ok = !name.is_empty() && name != FALLBACK && !self.cfg.has_device(&name);
                        let enter = te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if button(ui, "OK", Btn::Secondary, ok).clicked() || (enter && ok) {
                            self.cfg.profiles.push(Profile::new(&name));
                            self.sel = Sel::Device(self.cfg.profiles.len() - 1);
                            self.new_name.clear();
                            self.adding_device = false;
                        }
                        if button_ex(ui, "", Some(BtnIcon::Close), Btn::Secondary, true).on_hover_text(tr!("Abbrechen", "Cancel")).clicked() {
                            self.adding_device = false;
                        }
                    });
                } else {
                    let r = ui.scope(|ui| {
                        ui.multiply_opacity(1.0 - open);
                        nav_action(ui, tr!("Gerät hinzufügen", "Add device"))
                    });
                    if r.inner.clicked() {
                        self.adding_device = true;
                        self.focus_new_name = true;
                    }
                }

                ui.add_space(10.0);
                section_label(ui, tr!("   Spiele", "   Games"));
                if self.cfg.games.is_empty() {
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        ui.label(RichText::new(tr!("Eigene Auflösung für einzelne Spiele", "Own resolution for single games")).size(12.0).color(TEXT2));
                    });
                }
                for i in 0..self.cfg.games.len() {
                    let g = &self.cfg.games[i];
                    let live = st.applied.as_ref().is_some_and(|a| a.profile_key == g.key(true));
                    let tile = if g.enabled { ACCENT } else { OFF };
                    let sub_color = if g.enabled { ACCENT_TEXT } else { TEXT2 };
                    let (title, sub) = (g.title(), g.summary());
                    if nav_item(ui, self.sel == Sel::Game(i), Glyph::Game, tile, &title, &sub, sub_color, live).clicked() {
                        self.sel = Sel::Game(i);
                    }
                }
                if nav_action(ui, tr!("Spiel hinzufügen", "Add game")).clicked() {
                    self.sel = Sel::AddGame;
                }

                ui.add_space(10.0);
                section_label(ui, tr!("   Programme", "   Programs"));
                if self.cfg.programs.is_empty() {
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        ui.label(RichText::new(tr!("Eigene Anzeige, solange ein Programm läuft", "Own display while a program runs")).size(12.0).color(TEXT2));
                    });
                }
                for i in 0..self.cfg.programs.len() {
                    let g = &self.cfg.programs[i];
                    let live = st.applied.as_ref().is_some_and(|a| a.profile_key == g.program_key());
                    let tile = if g.enabled { ACCENT } else { OFF };
                    let sub_color = if g.enabled { ACCENT_TEXT } else { TEXT2 };
                    let sub = program_summary(g);
                    if nav_item(ui, self.sel == Sel::Program(i), Glyph::Program, tile, &g.title(), &sub, sub_color, live).clicked() {
                        self.sel = Sel::Program(i);
                    }
                }
                if nav_action(ui, tr!("Programm hinzufügen", "Add program")).clicked() {
                    self.windowed = None;
                    self.sel = Sel::AddProgram;
                }
            });

        // Bottom: help, settings and log
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            if nav_simple(ui, self.sel == Sel::Log, Glyph::Log, tr!("Protokoll", "Log")).clicked() {
                self.sel = Sel::Log;
            }
            let update_dot = self.cfg.notify_in_app && self.updates.available().is_some();
            if nav_simple_badge(ui, self.sel == Sel::Settings, Glyph::Gear, tr!("Einstellungen", "Settings"), update_dot).clicked() {
                self.sel = Sel::Settings;
            }
            let help = nav_simple(ui, self.sel == Sel::Help, Glyph::Help, tr!("Hilfe", "Help"));
            // The cup sits in the same row, at the right; it is checked after the row, so it wins the click.
            let cup = Rect::from_center_size(Pos2::new(help.rect.right() - 22.0, help.rect.center().y), Vec2::splat(30.0));
            if coffee_icon(ui, cup).clicked() {
                open_support_page();
            } else if help.clicked() {
                self.sel = Sel::Help;
            }
            ui.add_space(4.0);
            let r = ui.available_rect_before_wrap();
            ui.painter().hline(r.left() + 4.0..=r.right() - 4.0, r.bottom(), Stroke::new(1.0_f32, SEP));
        });
    }

    // ------------------------------------------------------------- profile view

    fn header(ui: &mut Ui, title: &str, detail: &str, right: impl FnOnce(&mut Ui)) {
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                right(ui);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(RichText::new(title).family(sb()).size(26.0));
                        ui.label(RichText::new(detail).color(TEXT2));
                    });
                });
            });
        });
    }

    fn profile_view(&mut self, ui: &mut Ui, st: &Status, kind: PKind, idx: usize) {
        let is_game = kind == PKind::Game;
        let is_prog = kind == PKind::Program;
        let mut p = match kind {
            PKind::Device => self.cfg.profiles[idx].clone(),
            PKind::Game => self.cfg.games[idx].clone(),
            PKind::Program => {
                let saved = &self.cfg.programs[idx];
                match self.prog_draft.as_ref().filter(|d| d.idx == idx && d.orig == *saved) {
                    Some(d) => d.edit.clone(),
                    None => saved.clone(),
                }
            }
        };
        if is_prog {
            // Programs run on this PC: there is no device to follow.
            p.auto_res = false;
        }
        let key = if is_prog { p.program_key() } else { p.key(is_game) };
        let detail = if is_prog {
            if st.programs_running.iter().any(|n| n.eq_ignore_ascii_case(p.device.trim())) {
                tr!("Läuft gerade", "Running now").to_string()
            } else {
                tr!("Gilt, sobald das Programm startet, bis es beendet wird", "Applies when the program starts, until it quits").to_string()
            }
        } else if is_game {
            if p.app_id.is_empty() {
                tr!("Eigene Anwendung, erkannt am Namen", "Custom app, matched by name").to_string()
            } else {
                trf!("Steam-App {}, hat Vorrang vor Geräteprofilen", "Steam app {}, overrides device profiles", p.app_id)
            }
        } else if p.is_fallback() {
            tr!("Gilt für jedes Gerät ohne eigenes aktives Profil", "Used for every device without its own active profile").to_string()
        } else if st.stream_active && st.stream_device.eq_ignore_ascii_case(&p.device) {
            trf!("Streamt gerade ({})", "Streaming now ({})", st.stream_ip)
        } else {
            tr!("Im Netzwerk gefunden", "Found on your network").to_string()
        };
        let switch_label = if is_game || is_prog { tr!("Profil aktiv", "Profile on") } else { tr!("Bei Stream anwenden", "Use when streaming") };
        Self::header(ui, &p.title(), &detail, |ui| {
            egui::Frame::default().fill(CELL).corner_radius(10).inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    toggle(ui, &mut p.enabled).on_hover_text(if is_prog {
                        tr!("Wenn eingeschaltet, gilt diese Einstellung, solange das Programm läuft.", "When on, these settings apply while the program runs.")
                    } else if is_game {
                        tr!("Wenn eingeschaltet, bekommt dieses Spiel beim Start über Remote Play diese Einstellung.", "When on, this game gets these settings when started via Remote Play.")
                    } else {
                        tr!("Wenn eingeschaltet, gilt das Profil bei jedem Stream zu diesem Gerät.", "When on, this profile applies whenever you stream to this device.")
                    });
                    ui.label(switch_label);
                    info_icon(
                        ui,
                        if is_prog {
                            tr!(
                                "Eingeschaltet: Startet das Programm, gilt die Einstellung unten. Wird es beendet, kommt die alte Anzeige zurück. Ausgeschaltet: Das Profil wird ignoriert.",
                                "On: when the program starts, the settings below apply; when it quits, your old display comes back. Off: the profile is ignored."
                            )
                        } else if is_game {
                            tr!(
                                "Eingeschaltet: Startest du dieses Spiel über Remote Play, gelten diese Einstellungen statt der des Geräts. Ausgeschaltet: Das Profil wird ignoriert.",
                                "On: start this game via Remote Play and these settings replace the device's. Off: the profile is ignored."
                            )
                        } else {
                            tr!(
                                "Eingeschaltet: Sobald du zu diesem Gerät streamst, gilt die Einstellung unten. Nach dem Stream kommt die alte zurück. Ausgeschaltet: Bei diesem Gerät passiert nichts.",
                                "On: whenever you stream to this device, the settings below apply and the old ones return afterwards. Off: nothing happens for this device."
                            )
                        },
                    );
                });
            });
        });
        ui.add_space(12.0);

        if is_prog {
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("Dateiname der .exe", "File name of the .exe")).color(TEXT2));
                text_field(ui, &mut p.device, "obs64.exe", 260.0);
            });
            ui.add_space(4.0);
        } else if !is_game && !p.is_fallback() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("Gerätename in Steam", "Device name in Steam")).color(TEXT2));
                text_field(ui, &mut p.device, "", 260.0);
            });
            ui.add_space(4.0);
        } else if is_game && p.app_id.is_empty() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("Name wie im Steam-Log", "Name as in the Steam log")).color(TEXT2));
                text_field(ui, &mut p.device, "", 260.0);
            });
            ui.add_space(4.0);
        }

        if let Some(e) = &st.last_error {
            banner(ui, RED_BG, Color32::from_rgb(90, 40, 40), RED, |ui| {
                ui.label(RichText::new(trf!("Letzter Fehler: {e}", "Last error: {e}")).color(Color32::from_rgb(255, 200, 196)));
            });
            ui.add_space(8.0);
        }
        if let Some(a) = st.applied.as_ref().filter(|a| a.profile_key == key && !a.is_test) {
            let summary = a.summary.clone();
            let since = a.since.clone();
            let is_virtual = a.is_virtual;
            let viewer_open = st.viewer_open;
            let tx = self.tx.clone();
            banner(ui, GREEN_BG, GREEN_BORDER, GREEN, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if secondary_button(ui, tr!("Anzeige jetzt wiederherstellen", "Restore display now")).clicked() {
                        let _ = tx.send(Command::Restore);
                    }
                    if is_virtual && !viewer_open && secondary_button(ui, tr!("Vorschau des virtuellen Bildschirms", "Virtual display preview")).clicked() {
                        let _ = tx.send(Command::OpenViewer);
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            let (head, foot) = if is_prog {
                                (
                                    trf!("Programm läuft: {summary}", "Program running: {summary}"),
                                    trf!("Seit {since} Uhr. Wird das Programm beendet, kommt die alte Anzeige zurück.", "Since {since}. Your old display comes back when the program quits."),
                                )
                            } else {
                                (
                                    trf!("Stream läuft: {summary}", "Streaming: {summary}"),
                                    trf!("Seit {since} Uhr. Endet der Stream, kommt die alte Anzeige zurück.", "Since {since}. Your old display comes back when the stream ends."),
                                )
                            };
                            ui.label(RichText::new(head).family(sb()));
                            ui.label(RichText::new(foot).size(12.5).color(GREEN_TEXT));
                        });
                    });
                });
            });
            ui.add_space(8.0);
        }

        let is_device = kind == PKind::Device && !p.is_fallback();
        let known = if is_device {
            st.last_outputs.iter().find(|(k, _)| k.eq_ignore_ascii_case(&p.device)).map(|(_, v)| *v)
        } else {
            None
        };
        let enabled = p.enabled;
        muted_region(ui, enabled, |ui| {
            section_label(ui, tr!(" Modus", " Mode"));
            segmented(ui, &mut p.mode);
            ui.add_space(10.0);
            let sketch_title = if is_prog { tr!("Während das Programm läuft", "While the program runs") } else { tr!("Während des Streams", "While streaming") };
            self.sketch_card(ui, &p.with_client_size(known), sketch_title);
            match p.mode {
                ProfileMode::Resolution => self.resolution_group(ui, &mut p, known, is_device, !is_prog),
                ProfileMode::Virtual => self.virtual_groups(ui, &mut p, st, known, is_device, is_prog),
            }
        });

        ui.add_space(16.0);
        let stream_profile_active = st.applied.as_ref().is_some_and(|a| !a.is_test);
        if is_prog {
            // filled in below, once the input is checked
        } else {
        ui.horizontal(|ui| {
            if st.applied.as_ref().is_some_and(|a| a.is_test) {
                if primary_button(ui, &trf!("Test beenden ({} s)", "Stop test ({} s)", st.test_remaining.unwrap_or(0))).clicked() {
                    let _ = self.tx.send(Command::Restore);
                }
            } else {
                let b = ui.add_enabled_ui(!stream_profile_active, |ui| primary_button(ui, &trf!("Profil {TEST_SECONDS} Sekunden testen", "Test profile for {TEST_SECONDS} seconds"))).inner;
                if b.clicked() {
                    let mut t = p.clone();
                    t.enabled = true;
                    let _ = self.tx.send(Command::Test(t));
                }
            }
            ui.label(
                RichText::new(tr!("Änderungen speichern sich sofort. Nach dem Test kommt die alte Anzeige zurück.", "Changes save right away. After the test your old display comes back."))
                    .size(12.5)
                    .color(TEXT2),
            );
        });
        }
        if let Some((msg, ok)) = &self.info {
            ui.add_space(6.0);
            ui.label(RichText::new(msg).color(if *ok { GREEN } else { RED }));
        }

        // Order matters only when the list decides between programs.
        if is_prog && self.cfg.program_order == ProgramOrder::List && self.cfg.programs.len() > 1 && p == self.cfg.programs[idx] {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(trf!("Platz {} von {} in der Liste. Weiter oben gewinnt.", "Position {} of {} in the list. Higher up wins.", idx + 1, self.cfg.programs.len())).size(12.5).color(TEXT2));
                if button(ui, tr!("Nach oben", "Move up"), Btn::Link, idx > 0).clicked() {
                    self.cfg.programs.swap(idx, idx - 1);
                    self.sel = Sel::Program(idx - 1);
                    return;
                }
                if button(ui, tr!("Nach unten", "Move down"), Btn::Link, idx + 1 < self.cfg.programs.len()).clicked() {
                    self.cfg.programs.swap(idx, idx + 1);
                    self.sel = Sel::Program(idx + 1);
                }
            });
            if self.sel != Sel::Program(idx) {
                return;
            }
        }

        // save or remove
        let list = match kind {
            PKind::Device => &self.cfg.profiles,
            PKind::Game => &self.cfg.games,
            PKind::Program => &self.cfg.programs,
        };
        let dup = !p.is_fallback()
            && list.iter().enumerate().any(|(i, o)| {
                i != idx && o.device.trim().eq_ignore_ascii_case(p.device.trim()) && (!is_game || o.app_id == p.app_id)
            });
        if dup {
            ui.label(RichText::new(tr!("Dieser Name ist schon vergeben.", "That name is already taken.")).color(RED));
        } else if p.device.trim().is_empty() {
            ui.label(RichText::new(tr!("Bitte einen Namen eingeben.", "Please enter a name.")).color(RED));
        } else if is_prog && !crate::programs::valid_exe_name(&p.device) {
            ui.label(RichText::new(tr!("Nur der Dateiname, der auf .exe endet, ohne Ordner, z. B. obs64.exe.", "Just the file name ending in .exe, no folder, e.g. obs64.exe.")).color(RED));
        } else if !is_prog {
            let list = match kind {
                PKind::Device => &mut self.cfg.profiles,
                PKind::Game => &mut self.cfg.games,
                PKind::Program => &mut self.cfg.programs,
            };
            if list[idx] != p {
                list[idx] = p.clone();
            }
        }
        if is_prog {
            let valid = !dup && !p.device.trim().is_empty() && crate::programs::valid_exe_name(&p.device);
            self.program_save_block(ui, st, idx, &p, valid);
            if self.sel != Sel::Program(idx) {
                return;
            }
        }
        if !p.is_fallback() {
            ui.add_space(24.0);
            let r = button(ui, tr!("Profil entfernen", "Remove profile"), Btn::DangerLink, true);
            if r.clicked() {
                match kind {
                    PKind::Device => drop(self.cfg.profiles.remove(idx)),
                    PKind::Game => drop(self.cfg.games.remove(idx)),
                    PKind::Program => drop(self.cfg.programs.remove(idx)),
                }
                self.sel = Sel::Device(0);
            }
        }
    }

    /// Programs: changes wait for "Save", which first asks whether to test them.
    fn program_save_block(&mut self, ui: &mut Ui, st: &Status, idx: usize, p: &Profile, valid: bool) {
        let saved = self.cfg.programs[idx].clone();
        let dirty = *p != saved;
        if dirty {
            self.prog_draft = Some(ProgDraft { idx, orig: saved.clone(), edit: p.clone() });
        } else {
            if self.prog_draft.as_ref().is_some_and(|d| d.idx == idx) {
                self.prog_draft = None;
            }
            self.prog_ask = ProgAsk::None;
        }
        let test_running = st.applied.as_ref().is_some_and(|a| a.is_test);
        // A stream must not be disturbed; a program profile steps aside for a test.
        let can_test = !st.applied.as_ref().is_some_and(|a| !a.is_test && a.program.is_none());
        if let ProgAsk::Testing { seen: false } = self.prog_ask {
            if test_running {
                self.prog_ask = ProgAsk::Testing { seen: true };
            }
        }
        let mut save = false;
        let mut discard = false;
        let mut test = false;
        let note = |ui: &mut Ui, t: &str| {
            ui.label(RichText::new(t).size(12.5).color(TEXT2));
        };

        if test_running {
            ui.horizontal(|ui| {
                if primary_button(ui, &trf!("Test beenden ({} s)", "Stop test ({} s)", st.test_remaining.unwrap_or(0))).clicked() {
                    let _ = self.tx.send(Command::Restore);
                }
                note(ui, tr!("Danach kommt die alte Anzeige zurück. Gespeichert ist noch nichts.", "Afterwards your old display comes back. Nothing is saved yet."));
            });
        } else if !dirty {
            ui.horizontal(|ui| {
                let b = ui.add_enabled_ui(can_test, |ui| primary_button(ui, &trf!("Profil {TEST_SECONDS} Sekunden testen", "Test profile for {TEST_SECONDS} seconds"))).inner;
                if b.clicked() {
                    test = true;
                }
                note(ui, tr!("Alles gespeichert. Es gilt, sobald das Programm läuft.", "Everything is saved. It applies while the program runs."));
            });
        } else {
            match self.prog_ask {
                ProgAsk::None => {
                    ui.horizontal(|ui| {
                        if button(ui, tr!("Speichern", "Save"), Btn::Primary, valid).clicked() {
                            if can_test {
                                self.prog_ask = ProgAsk::Confirm;
                            } else {
                                save = true;
                            }
                        }
                        if secondary_button(ui, tr!("Verwerfen", "Discard")).clicked() {
                            discard = true;
                        }
                        note(ui, tr!("Nicht gespeichert. Die Änderungen gelten erst nach dem Speichern.", "Not saved. Changes apply only once you save them."));
                    });
                }
                ProgAsk::Confirm => {
                    banner(ui, CELL, BORDER, ACCENT, |ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(tr!("Vorher testen?", "Test first?")).family(sb()));
                            ui.label(
                                RichText::new(trf!(
                                    "Die neue Einstellung gilt dann {TEST_SECONDS} Sekunden lang, danach kommt die alte Anzeige zurück. Speichern kannst du danach.",
                                    "The new settings then apply for {TEST_SECONDS} seconds and your old display comes back afterwards. You can save after that."
                                ))
                                .size(12.5)
                                .color(TEXT2),
                            );
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                if primary_button(ui, tr!("Erst testen", "Test first")).clicked() {
                                    test = true;
                                }
                                if secondary_button(ui, tr!("Ohne Test speichern", "Save without testing")).clicked() {
                                    save = true;
                                }
                                if button(ui, tr!("Abbrechen", "Cancel"), Btn::Link, true).clicked() {
                                    self.prog_ask = ProgAsk::None;
                                }
                            });
                        });
                    });
                }
                ProgAsk::Testing { seen } => {
                    ui.horizontal(|ui| {
                        if button(ui, tr!("Speichern", "Save"), Btn::Primary, valid).clicked() {
                            save = true;
                        }
                        if secondary_button(ui, tr!("Verwerfen", "Discard")).clicked() {
                            discard = true;
                        }
                        if button(ui, tr!("Noch einmal testen", "Test again"), Btn::Link, can_test).clicked() {
                            test = true;
                        }
                        note(
                            ui,
                            if seen {
                                tr!("Test vorbei. Passt es? Dann speichern.", "Test done. Happy with it? Then save.")
                            } else {
                                tr!("Der Test startet …", "Starting the test …")
                            },
                        );
                    });
                }
            }
        }

        if test {
            let mut t = p.clone();
            t.enabled = true;
            let _ = self.tx.send(Command::Test(t));
            if dirty {
                self.prog_ask = ProgAsk::Testing { seen: false };
            }
        }
        if save && valid {
            self.cfg.programs[idx] = p.clone();
            self.prog_draft = None;
            self.prog_ask = ProgAsk::None;
            self.info = Some((tr!("Gespeichert.", "Saved.").into(), true));
        }
        if discard {
            self.prog_draft = None;
            self.prog_ask = ProgAsk::None;
        }
    }

    /// Sketch: the real displays and, if used, the virtual one, to scale.
    fn sketch_card(&mut self, ui: &mut Ui, p: &Profile, title: &str) {
        let physical: Vec<DisplayInfo> = self
            .displays
            .iter()
            .filter(|d| d.attached && !d.is_parsec() && !(p.mode == ProfileMode::Virtual && p.virt_source == VirtualSource::Existing && d.monitor_id == p.virt_monitor_id && !p.virt_monitor_id.is_empty()))
            .cloned()
            .collect();
        let target = if p.monitor_id.is_empty() && p.monitor_device.is_empty() {
            physical.iter().find(|d| d.primary).map(|d| d.device.clone())
        } else {
            physical.iter().find(|d| (!p.monitor_id.is_empty() && d.monitor_id == p.monitor_id) || d.device == p.monitor_device).map(|d| d.device.clone())
        };
        group(ui, Some(title), |ui| {
            egui::Frame::default().inner_margin(Margin::symmetric(20, 16)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 160.0), Sense::hover());
                let painter = ui.painter();
                if physical.is_empty() {
                    return;
                }
                let virt = p.mode == ProfileMode::Virtual;
                let min_x = physical.iter().map(|d| d.x).min().unwrap_or(0) as f32;
                let min_y = physical.iter().map(|d| d.y).min().unwrap_or(0) as f32;
                let max_x = physical.iter().map(|d| d.x + d.width as i32).max().unwrap_or(1) as f32;
                let max_y = physical.iter().map(|d| d.y + d.height as i32).max().unwrap_or(1) as f32;
                let (vw, vh) = (p.virt_width as f32, p.virt_height as f32);
                let gap = 36.0;
                let total_w = (max_x - min_x) + if virt { vw } else { 0.0 };
                let total_h = (max_y - min_y).max(if virt { vh } else { 0.0 });
                let avail = Vec2::new(rect.width() - if virt { gap } else { 0.0 }, rect.height() - 26.0);
                let scale = (avail.x / total_w).min(avail.y / total_h).min(0.12);
                let origin = rect.min;
                for d in &physical {
                    let r = Rect::from_min_size(
                        origin + Vec2::new((d.x as f32 - min_x) * scale, (d.y as f32 - min_y) * scale),
                        Vec2::new(d.width as f32 * scale, d.height as f32 * scale),
                    );
                    painter.rect_filled(r, 6.0, Color32::from_rgb(17, 17, 19));
                    painter.rect_stroke(r, 6.0, Stroke::new(2.0_f32, BORDER), StrokeKind::Inside);
                    let is_target = !virt && target.as_deref() == Some(d.device.as_str());
                    if is_target {
                        let fx = (p.width as f32 / d.width.max(1) as f32).min(1.0);
                        let fy = (p.height as f32 / d.height.max(1) as f32).min(1.0);
                        let inner = Rect::from_center_size(r.center(), Vec2::new((r.width() - 12.0) * fx, (r.height() - 12.0) * fy));
                        painter.rect_filled(inner, 4.0, ACCENT.gamma_multiply(0.22));
                        painter.rect_stroke(inner, 4.0, Stroke::new(2.0_f32, ACCENT), StrokeKind::Inside);
                        painter.text(inner.center(), Align2::CENTER_CENTER, format!("{} × {}", p.width, p.height), FontId::new(14.0, sb()), TEXT);
                    } else {
                        let txt = if virt { trf!("bleibt {} × {}", "stays {} × {}", d.width, d.height) } else { tr!("unverändert", "unchanged").into() };
                        painter.text(r.center(), Align2::CENTER_CENTER, txt, FontId::proportional(13.0), TEXT2);
                    }
                    painter.text(Pos2::new(r.center().x, r.bottom() + 8.0), Align2::CENTER_TOP, &d.monitor_name, FontId::proportional(12.5), TEXT3);
                }
                if virt {
                    let r = Rect::from_min_size(
                        origin + Vec2::new((max_x - min_x) * scale + gap, 0.0),
                        Vec2::new(vw * scale, vh * scale),
                    );
                    painter.rect_filled(r, 6.0, ACCENT.gamma_multiply(0.22));
                    painter.rect_stroke(r, 6.0, Stroke::new(2.0_f32, ACCENT), StrokeKind::Inside);
                    painter.text(r.center() - Vec2::new(0.0, 8.0), Align2::CENTER_CENTER, format!("{} × {}", p.virt_width, p.virt_height), FontId::new(13.5, sb()), TEXT);
                    let role = if p.virt_primary { tr!("Hauptbildschirm", "Main display") } else { tr!("Zusatzbildschirm", "Extra display") };
                    painter.text(r.center() + Vec2::new(0.0, 9.0), Align2::CENTER_CENTER, role, FontId::proportional(11.5), TEXT3);
                    painter.text(Pos2::new(r.center().x, r.bottom() + 8.0), Align2::CENTER_TOP, tr!("Virtueller Bildschirm", "Virtual display"), FontId::proportional(12.5), TEXT3);
                }
            });
        });
    }

    fn resolution_group(&mut self, ui: &mut Ui, p: &mut Profile, known: Option<(u32, u32)>, is_device: bool, show_source: bool) {
        let attached: Vec<DisplayInfo> = self.displays.iter().filter(|d| d.attached && !d.is_parsec()).cloned().collect();
        let resolved = attached
            .iter()
            .find(|d| (!p.monitor_id.is_empty() && d.monitor_id == p.monitor_id) || (!p.monitor_device.is_empty() && d.device == p.monitor_device))
            .cloned();
        let target = resolved.clone().or_else(|| attached.iter().find(|d| d.primary).cloned());
        let modes = target.as_ref().map(|d| modes_for(&mut self.modes, &d.device)).unwrap_or_default();
        let mut sizes: Vec<(u32, u32)> = Vec::new();
        for m in &modes {
            if !sizes.contains(&(m.width, m.height)) {
                sizes.push((m.width, m.height));
            }
        }
        let hzs: Vec<u32> = modes.iter().filter(|m| m.width == p.width && m.height == p.height).map(|m| m.hz).collect();
        let exists = modes.is_empty() || modes.contains(&Mode { width: p.width, height: p.height, hz: p.hz });

        let res_title = if p.auto_res { tr!("Ersatz-Auflösung", "Fallback resolution") } else { tr!("Auflösung", "Resolution") };
        let res_hint = if p.auto_res { Some(tr!("Gilt, bis die Ausgabe des Geräts bekannt ist", "Used until the device's output is known")) } else { None };
        group(ui, Some(tr!("Anzeige", "Display")), |ui| {
            if show_source {
                res_source_row(ui, p, known, is_device);
            }
            row(ui, !show_source, tr!("Umzustellender Monitor", "Monitor to switch"), None, |ui| {
                let current = match &resolved {
                    Some(d) => d.label(),
                    None => tr!("Aktueller Hauptbildschirm", "Current main display").into(),
                };
                egui::ComboBox::from_id_salt("monitor").width(300.0).selected_text(current).show_ui(ui, |ui| {
                    if ui.selectable_label(resolved.is_none(), tr!("Aktueller Hauptbildschirm", "Current main display")).clicked() {
                        p.monitor_id.clear();
                        p.monitor_device.clear();
                    }
                    for d in &attached {
                        if ui.selectable_label(resolved.as_ref().is_some_and(|r| r.device == d.device), d.label()).clicked() {
                            p.monitor_id = d.monitor_id.clone();
                            p.monitor_device = d.device.clone();
                        }
                    }
                });
            });
            row(ui, false, res_title, res_hint, |ui| {
                egui::ComboBox::from_id_salt("res").width(160.0).selected_text(format!("{} × {}", p.width, p.height)).show_ui(ui, |ui| {
                    for &(w, h) in &sizes {
                        if ui.selectable_label(p.width == w && p.height == h, format!("{w} × {h}")).clicked() {
                            p.width = w;
                            p.height = h;
                            let hz: Vec<u32> = modes.iter().filter(|m| m.width == w && m.height == h).map(|m| m.hz).collect();
                            if !hz.contains(&p.hz) {
                                p.hz = hz.iter().copied().filter(|&z| z <= 60).max().or(hz.first().copied()).unwrap_or(60);
                            }
                        }
                    }
                });
            });
            row(ui, false, tr!("Bildwiederholrate", "Refresh rate"), None, |ui| {
                egui::ComboBox::from_id_salt("hz").width(160.0).selected_text(format!("{} Hz", p.hz)).show_ui(ui, |ui| {
                    for z in &hzs {
                        ui.selectable_value(&mut p.hz, *z, format!("{z} Hz"));
                    }
                });
            });
            if !exists {
                row_block(ui, false, |ui| {
                    ui.label(RichText::new(tr!("Diese Kombination bietet der Monitor nicht an, also wird die nächstliegende verwendet.", "The monitor doesn't offer this combination, so the closest one is used.")).color(ORANGE));
                });
            }
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new(if show_source {
                tr!("Nur vorübergehend: Nach dem Stream, beim Beenden und nach einem Neustart des Programms bekommt der Monitor seine alte Auflösung zurück.", "Only temporary: after the stream, on quit and after restarting the app, the monitor gets its old resolution back.")
            } else {
                tr!("Nur vorübergehend: Wird das Programm beendet, bekommt der Monitor seine alte Auflösung und Bildwiederholrate zurück.", "Only temporary: when the program quits, the monitor gets its old resolution and refresh rate back.")
            })
                .size(12.5)
                .color(TEXT2),
        );
    }

    fn virtual_groups(&mut self, ui: &mut Ui, p: &mut Profile, st: &Status, known: Option<(u32, u32)>, is_device: bool, is_prog: bool) {
        let candidates: Vec<DisplayInfo> = self.displays.iter().filter(|d| !d.primary && !d.is_parsec()).cloned().collect();
        group(ui, Some(tr!("Anzeige", "Display")), |ui| {
            if !is_prog {
                res_source_row(ui, p, known, is_device);
            }
            row(ui, is_prog, tr!("Quelle des virtuellen Bildschirms", "Virtual display source"), None, |ui| {
                let parsec_label = if st.parsec_installed { tr!("Parsec VDD (installiert)", "Parsec VDD (installed)") } else { tr!("Parsec VDD (nicht installiert)", "Parsec VDD (not installed)") };
                let cur = match p.virt_source {
                    VirtualSource::Parsec => parsec_label,
                    VirtualSource::Existing => tr!("Vorhandener Bildschirm", "Existing display"),
                };
                egui::ComboBox::from_id_salt("source").width(240.0).selected_text(cur).show_ui(ui, |ui| {
                    ui.selectable_value(&mut p.virt_source, VirtualSource::Parsec, parsec_label);
                    ui.selectable_value(&mut p.virt_source, VirtualSource::Existing, tr!("Vorhandener Bildschirm (Treiber oder HDMI-Dummy)", "Existing display (driver or HDMI dummy)"));
                });
            });
            match p.virt_source {
                VirtualSource::Parsec if !st.parsec_installed => {
                    row_block(ui, false, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(tr!("Der Treiber fehlt noch.", "The driver isn't installed yet.")).color(ORANGE));
                            ui.hyperlink_to(tr!("Download und Anleitung", "Download and guide"), parsec::DOWNLOAD_URL);
                            ui.label(RichText::new(tr!("Freeware von Parsec, nicht quelloffen und nicht Teil dieses Programms.", "Freeware by Parsec, not open source and not part of this app.")).size(12.5).color(TEXT2));
                        });
                    });
                }
                VirtualSource::Existing => {
                    row(ui, false, tr!("Bildschirm für den Stream", "Display to stream"), Some(tr!("Virtueller Treiber (z. B. „Virtual Display Driver“) oder HDMI-Dummy", "A virtual driver (e.g. “Virtual Display Driver”) or an HDMI dummy")), |ui| {
                        let cur = candidates
                            .iter()
                            .find(|d| (!p.virt_monitor_id.is_empty() && d.monitor_id == p.virt_monitor_id) || d.device == p.virt_monitor_device)
                            .map(|d| d.label())
                            .unwrap_or_else(|| tr!("Bitte wählen", "Please choose").into());
                        egui::ComboBox::from_id_salt("virt_mon").width(260.0).selected_text(cur).show_ui(ui, |ui| {
                            for d in &candidates {
                                let mut label = d.label();
                                if !d.attached {
                                    label.push_str(tr!(" (deaktiviert)", " (disabled)"));
                                }
                                if ui.selectable_label(d.monitor_id == p.virt_monitor_id, label).clicked() {
                                    p.virt_monitor_id = d.monitor_id.clone();
                                    p.virt_monitor_device = d.device.clone();
                                }
                            }
                        });
                    });
                }
                _ => {}
            }
            row_block(ui, false, |ui| {
                ui.horizontal(|ui| {
                    ui.label(if p.auto_res { tr!("Ersatz-Auflösung, bis etwas erkannt ist", "Fallback until something is detected") } else { tr!("Auflösung", "Resolution") });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add(egui::DragValue::new(&mut p.virt_height).range(360..=4320).speed(8.0));
                        ui.label(RichText::new("×").color(TEXT2));
                        ui.add(egui::DragValue::new(&mut p.virt_width).range(640..=7680).speed(8.0));
                        ui.label(RichText::new(tr!("Eigene:", "Custom:")).color(TEXT2));
                    });
                });
                ui.horizontal_wrapped(|ui| {
                    for (name, w, h) in PRESETS {
                        let sel = p.virt_width == *w && p.virt_height == *h;
                        if chip(ui, sel, &format!("{name}  {w} × {h}")).clicked() {
                            p.virt_width = *w;
                            p.virt_height = *h;
                        }
                    }
                });
            });
            row(ui, false, tr!("Bildwiederholrate", "Refresh rate"), None, |ui| {
                egui::ComboBox::from_id_salt("vhz").width(120.0).selected_text(format!("{} Hz", p.virt_hz)).show_ui(ui, |ui| {
                    for z in HZ_CHOICES {
                        ui.selectable_value(&mut p.virt_hz, *z, format!("{z} Hz"));
                    }
                });
            });
            if p.virt_source == VirtualSource::Parsec && st.parsec_installed {
                row(ui, false, tr!("Auflösung fehlt im Treiber?", "Resolution missing in driver?"), Some(tr!("Trägt sie in den Treiber ein (fragt nach Administratorrechten).", "Adds it to the driver (asks for admin rights).")), |ui| {
                    let can = st.applied.is_none();
                    if button(ui, tr!("Im Treiber eintragen", "Add to driver"), Btn::Secondary, can).clicked() {
                        self.info = Some(match parsec::register_custom_resolution(p.virt_width, p.virt_height, p.virt_hz) {
                            Ok(m) => (m, true),
                            Err(e) => (e, false),
                        });
                    }
                });
            }
        });

        group(ui, Some(tr!("Verhalten", "Behaviour")), |ui| {
            let (primary_hint, move_title, move_hint, viewer_title) = if is_prog {
                (
                    tr!("Damit neue Fenster direkt auf dem virtuellen Bildschirm aufgehen", "So new windows open right on the virtual display").to_string(),
                    tr!("Programmfenster dorthin verschieben", "Move the program's windows there"),
                    trf!("Die offenen Fenster des Programms, wenn das Profil startet. Andere mit {}", "The program's open windows when the profile starts. Others with {}", winutil::hotkey_text()),
                    tr!("Vorschaufenster öffnen, solange das Programm läuft", "Open preview while the program runs"),
                )
            } else {
                (
                    tr!("Damit Spiele direkt auf dem virtuellen Bildschirm starten", "So games start right on the virtual display").to_string(),
                    tr!("Spielfenster dorthin verschieben", "Move the game window there"),
                    trf!("Das gestreamte Spiel von selbst, andere Fenster mit {}", "The streamed game on its own, other windows with {}", winutil::hotkey_text()),
                    tr!("Vorschaufenster beim Stream öffnen", "Open preview while streaming"),
                )
            };
            row(ui, true, tr!("Zum Hauptbildschirm machen", "Make it the main display"), Some(&primary_hint), |ui| {
                toggle(ui, &mut p.virt_primary);
            });
            row(ui, false, move_title, Some(&move_hint), |ui| {
                toggle(ui, &mut p.virt_move_windows);
            });
            row(ui, false, viewer_title, Some(tr!("Zeigt den virtuellen Bildschirm als Fenster auf deinem Monitor", "Shows the virtual display in a window on your monitor")), |ui| {
                toggle(ui, &mut p.virt_viewer);
            });
        });
    }

    // ------------------------------------------------------------- add game

    fn add_game_view(&mut self, ui: &mut Ui, st: &Status) {
        Self::header(ui, tr!("Spiel hinzufügen", "Add game"), tr!("Dieses Spiel bekommt beim Start über Remote Play eine eigene Einstellung.", "This game gets its own settings when started via Remote Play."), |_| {});
        ui.add_space(12.0);
        if self.installed.is_none() {
            self.installed = Some(st.steam_dir.as_ref().map(|d| crate::steam::installed_games(std::path::Path::new(d))).unwrap_or_default());
        }
        text_field(ui, &mut self.game_search, tr!("Suchen …", "Search …"), f32::INFINITY);
        let q = self.game_search.trim().to_lowercase();
        let mut add: Option<(String, String)> = None;

        let recent: Vec<(String, String)> = st.recent_games.iter().filter(|(_, n)| q.is_empty() || n.to_lowercase().contains(&q)).cloned().collect();
        if !recent.is_empty() {
            group(ui, Some(tr!("Zuletzt per Remote Play gestartet", "Recently started via Remote Play")), |ui| {
                for (i, (id, name)) in recent.iter().enumerate() {
                    let exists = self.cfg.has_game(id, name);
                    row(ui, i == 0, name, Some(&format!("App {id}")), |ui| {
                        if exists {
                            ui.label(RichText::new(tr!("Vorhanden", "Added")).color(TEXT2));
                        } else if secondary_button(ui, tr!("Hinzufügen", "Add")).clicked() {
                            add = Some((id.clone(), name.clone()));
                        }
                    });
                }
            });
        }
        let installed: Vec<(String, String)> = self
            .installed
            .as_ref()
            .map(|v| v.iter().filter(|(_, n)| q.is_empty() || n.to_lowercase().contains(&q)).cloned().collect())
            .unwrap_or_default();
        group(ui, Some(tr!("Installierte Spiele", "Installed games")), |ui| {
            if installed.is_empty() {
                row_block(ui, true, |ui| {
                    ui.label(RichText::new(tr!("Keine passenden Spiele gefunden.", "No matching games.")).color(TEXT2));
                });
            }
            for (i, (id, name)) in installed.iter().enumerate() {
                let exists = self.cfg.has_game(id, name);
                row(ui, i == 0, name, None, |ui| {
                    if exists {
                        ui.label(RichText::new(tr!("Vorhanden", "Added")).color(TEXT2));
                    } else if secondary_button(ui, tr!("Hinzufügen", "Add")).clicked() {
                        add = Some((id.clone(), name.clone()));
                    }
                });
            }
        });
        group(ui, Some(tr!("Andere Anwendung", "Other app")), |ui| {
            row_block(ui, true, |ui| {
                ui.label(RichText::new(tr!("Für Nicht-Steam-Spiele: der Name, wie er im Protokoll bei „Spiel erkannt“ steht.", "For non-Steam games: the name exactly as the log shows it under “Game detected”.")).size(12.5).color(TEXT2));
                ui.horizontal(|ui| {
                    text_field(ui, &mut self.manual_game, tr!("Name der Anwendung", "App name"), 320.0);
                    let name = self.manual_game.trim().to_string();
                    let ok = !name.is_empty() && !self.cfg.has_game("", &name);
                    if button(ui, tr!("Hinzufügen", "Add"), Btn::Secondary, ok).clicked() {
                        add = Some((String::new(), name));
                        self.manual_game.clear();
                    }
                });
            });
        });
        if let Some((id, name)) = add {
            self.cfg.games.push(Profile::new_game(&id, &name));
            self.sel = Sel::Game(self.cfg.games.len() - 1);
            self.game_search.clear();
        }
    }

    fn add_program_view(&mut self, ui: &mut Ui) {
        Self::header(
            ui,
            tr!("Programm hinzufügen", "Add program"),
            tr!("Solange dieses Programm läuft, gilt eine eigene Auflösung oder ein virtueller Bildschirm. Danach kommt die alte Anzeige zurück.", "While this program runs, it gets its own resolution or a virtual display. Afterwards your old display comes back."),
            |_| {},
        );
        ui.add_space(12.0);
        let windowed = self.windowed.get_or_insert_with(crate::programs::windowed).clone();
        text_field(ui, &mut self.program_search, tr!("Suchen …", "Search …"), f32::INFINITY);
        let q = self.program_search.trim().to_lowercase();
        let mut add: Option<String> = None;
        let shown: Vec<&String> = windowed.iter().filter(|n| q.is_empty() || n.to_lowercase().contains(&q)).collect();
        group(ui, Some(tr!("Gerade geöffnet", "Open right now")), |ui| {
            if shown.is_empty() {
                row_block(ui, true, |ui| {
                    ui.label(RichText::new(tr!("Keine passenden Programme. Starte das Programm, dann erscheint es hier.", "No matching programs. Start the program and it shows up here.")).color(TEXT2));
                });
            }
            for (i, name) in shown.iter().enumerate() {
                let exists = self.cfg.has_program(name);
                row(ui, i == 0, name, None, |ui| {
                    if exists {
                        ui.label(RichText::new(tr!("Vorhanden", "Added")).color(TEXT2));
                    } else if secondary_button(ui, tr!("Hinzufügen", "Add")).clicked() {
                        add = Some((*name).clone());
                    }
                });
            }
            row_block(ui, false, |ui| {
                if link_button(ui, tr!("Liste neu laden", "Reload list")).clicked() {
                    self.windowed = None;
                }
            });
        });
        group(ui, Some(tr!("Von Hand eintragen", "Enter by hand")), |ui| {
            row_block(ui, true, |ui| {
                ui.label(RichText::new(tr!("Der Dateiname der .exe, ohne Ordner. Im Task-Manager unter Details zu finden.", "The file name of the .exe, without a folder. Task Manager shows it under Details.")).size(12.5).color(TEXT2));
                ui.horizontal(|ui| {
                    text_field(ui, &mut self.manual_program, "obs64.exe", 320.0);
                    let name = self.manual_program.trim().to_string();
                    let ok = crate::programs::valid_exe_name(&name) && !self.cfg.has_program(&name);
                    if button(ui, tr!("Hinzufügen", "Add"), Btn::Secondary, ok).clicked() {
                        add = Some(name);
                        self.manual_program.clear();
                    }
                });
            });
        });
        if let Some(name) = add {
            // Stored switched off; it only applies once "Save" is clicked.
            let edit = Profile::new_program(&name);
            let orig = Profile { enabled: false, ..edit.clone() };
            self.cfg.programs.push(orig.clone());
            let idx = self.cfg.programs.len() - 1;
            self.prog_draft = Some(ProgDraft { idx, orig, edit });
            self.prog_ask = ProgAsk::None;
            self.sel = Sel::Program(idx);
            self.program_search.clear();
        }
    }

    /// Asks once, three days after the first start, for a coffee. Any answer ends it.
    fn coffee_banner(&mut self, ui: &mut Ui) {
        const WAIT: u64 = 3 * 24 * 60 * 60;
        let due = !self.cfg.coffee_asked && self.cfg.first_start > 0 && unix_now().saturating_sub(self.cfg.first_start) >= WAIT;
        if !due {
            return;
        }
        let mut answered = false;
        banner(ui, CELL, BORDER, COFFEE, |ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(tr!("Gefällt dir diese App?", "Do you like this app?")).family(sb()));
                ui.label(RichText::new(tr!("Ich würde mich über einen Kaffee freuen.", "I'd be happy about a coffee.")).size(12.5).color(TEXT2));
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if coffee_button(ui).clicked() {
                        open_support_page();
                        answered = true;
                    }
                    if link_button(ui, tr!("Nein danke", "No thanks")).clicked() {
                        answered = true;
                    }
                });
            });
        });
        ui.add_space(4.0);
        if answered {
            self.cfg.coffee_asked = true;
        }
    }

    /// Settings: which wins between stream and programs, and between programs.
    fn programs_group(&mut self, ui: &mut Ui) {
        group(ui, Some(tr!("Programme", "Programs")), |ui| {
            row(ui, true, tr!("Vorrang", "Comes first"), Some(tr!("Was gilt, wenn ein Remote-Play-Stream läuft und zugleich ein Programm mit Profil.", "What applies when a Remote Play stream and a program with a profile run at the same time.")), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if chip(ui, self.cfg.program_priority == ProgramPriority::Program, tr!("Programm", "Program")).clicked() {
                    self.cfg.program_priority = ProgramPriority::Program;
                }
                if chip(ui, self.cfg.program_priority == ProgramPriority::Steam, tr!("Steam Remote Play", "Steam Remote Play")).clicked() {
                    self.cfg.program_priority = ProgramPriority::Steam;
                }
            });
            let hint = match self.cfg.program_order {
                ProgramOrder::List => tr!("Das Programm weiter oben in der Liste gewinnt.", "The program higher up in the list wins."),
                ProgramOrder::First => tr!("Das zuerst gestartete Programm behält seine Einstellung, bis es beendet wird.", "The program started first keeps its settings until it quits."),
                ProgramOrder::Last => tr!("Das zuletzt gestartete Programm gewinnt.", "The program started last wins."),
            };
            row(ui, false, tr!("Mehrere Programme gleichzeitig", "Several programs at once"), Some(hint), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (o, label) in [
                    (ProgramOrder::Last, tr!("Zuletzt gestartet", "Started last")),
                    (ProgramOrder::First, tr!("Zuerst gestartet", "Started first")),
                    (ProgramOrder::List, tr!("Reihenfolge der Liste", "List order")),
                ] {
                    if chip(ui, self.cfg.program_order == o, label).clicked() {
                        self.cfg.program_order = o;
                    }
                }
            });
        });
    }

    // ------------------------------------------------------------- settings

    /// Settings: a virtual display that exists while the app runs.
    fn standby_group(&mut self, ui: &mut Ui, st: &Status) {
        let c = &mut self.cfg;
        group(ui, Some(tr!("Virtueller Bildschirm", "Virtual display")), |ui| {
            row(ui, true, tr!("Beim Start anlegen", "Add on startup"), Some(tr!("Hält einen virtuellen Bildschirm bereit, solange das Programm läuft. Spiele finden ihn schon vor dem Stream.", "Keeps a virtual display while the app runs. Games find it before the stream starts.")), |ui| {
                toggle(ui, &mut c.standby_virtual);
            });
            if !c.standby_virtual {
                return;
            }
            if !st.parsec_installed {
                row_block(ui, false, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(tr!("Dafür fehlt der Treiber Parsec VDD.", "This needs the Parsec VDD driver.")).color(ORANGE));
                        ui.hyperlink_to(tr!("Download und Anleitung", "Download and guide"), parsec::DOWNLOAD_URL);
                    });
                });
            }
            row_block(ui, false, |ui| {
                ui.horizontal(|ui| {
                    ui.label(tr!("Auflösung", "Resolution"));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        egui::ComboBox::from_id_salt("standby_hz").width(90.0).selected_text(format!("{} Hz", c.standby_hz)).show_ui(ui, |ui| {
                            for z in HZ_CHOICES {
                                ui.selectable_value(&mut c.standby_hz, *z, format!("{z} Hz"));
                            }
                        });
                        ui.add_space(8.0);
                        ui.add(egui::DragValue::new(&mut c.standby_height).range(360..=4320).speed(8.0));
                        ui.label(RichText::new("×").color(TEXT2));
                        ui.add(egui::DragValue::new(&mut c.standby_width).range(640..=7680).speed(8.0));
                    });
                });
                ui.horizontal_wrapped(|ui| {
                    for (name, w, h) in PRESETS {
                        let sel = c.standby_width == *w && c.standby_height == *h;
                        if chip(ui, sel, &format!("{name}  {w} × {h}")).clicked() {
                            c.standby_width = *w;
                            c.standby_height = *h;
                        }
                    }
                });
            });
            row(ui, false, tr!("Hauptbildschirm, wenn der Monitor aus ist", "Main display while the monitor is off"), Some(tr!("Schaltest du deinen Monitor aus, starten Spiele auf dem virtuellen Bildschirm. Ist er wieder an, ist er wieder Hauptbildschirm.", "Switch your monitor off and games start on the virtual display. Switch it on and it is the main display again.")), |ui| {
                toggle(ui, &mut c.standby_primary_when_off);
            });
            let (color, text) = match &st.standby_info {
                Some(info) if st.standby_primary => (GREEN, trf!("Aktiv: {info}, gerade Hauptbildschirm", "Active: {info}, main display right now")),
                Some(info) => (GREEN, trf!("Aktiv: {info}, Zusatzbildschirm", "Active: {info}, extra display")),
                None => (TEXT2, tr!("Nicht aktiv. Gründe stehen im Protokoll.", "Not active. The log says why.").to_string()),
            };
            row(ui, false, tr!("Zustand", "State"), None, |ui| {
                ui.label(RichText::new(text).color(color));
            });
        });
    }

    fn settings_view(&mut self, ui: &mut Ui, st: &Status) {
        Self::header(ui, tr!("Einstellungen", "Settings"), tr!("So verhält sich das Programm", "How the app behaves"), |ui| {
            if coffee_button(ui).clicked() {
                open_support_page();
            }
        });
        ui.add_space(8.0);
        let mut autostart = self.autostart;
        let mut set_auto = false;
        group(ui, Some(tr!("Allgemein", "General")), |ui| {
            row(ui, true, tr!("Mit Windows starten", "Start with Windows"), Some(tr!("Startet bei der Anmeldung, unsichtbar im Infobereich", "Starts when you sign in, hidden in the notification area")), |ui| {
                if toggle(ui, &mut autostart).changed() {
                    set_auto = true;
                }
            });
            row(ui, false, tr!("Minimiert starten", "Start minimized"), Some(tr!("Beim Programmstart kein Fenster, nur das Symbol im Infobereich (unten rechts)", "No window at startup, just the icon in the notification area (bottom right)")), |ui| {
                toggle(ui, &mut self.cfg.start_minimized);
            });
            row(ui, false, tr!("Not-Aus", "Emergency stop"), Some(&trf!(
                "{} setzt sofort alles zurück (Anzeige, virtueller Bildschirm, Vorschau, Test) und pausiert das Programm. Fortsetzen über das Tray-Menü oder die Statuskarte. Immer aktiv.",
                "{} undoes everything right away (display, virtual display, preview, test) and pauses the app. Resume from the tray menu or the status card. Always on.",
                winutil::emergency_hotkey_text()
            )), |_| {});
            row(ui, false, tr!("Tastenkürzel für den virtuellen Bildschirm", "Virtual display shortcut"), Some(&trf!("{} schiebt das aktive Fenster dorthin. Gilt nach einem Neustart des Programms.", "{} moves the active window there. Takes effect after restarting the app.", winutil::hotkey_text())), |ui| {
                toggle(ui, &mut self.cfg.hotkey_enabled);
            });
        });
        if set_auto {
            match config::set_autostart(autostart) {
                Ok(()) => self.autostart = autostart,
                Err(e) => crate::logger::log(trf!("Autostart konnte nicht geändert werden: {e}", "Couldn't change autostart: {e}")),
            }
        }
        self.home_group(ui);
        self.programs_group(ui);
        self.updates_group(ui, st);
        self.notifications_group(ui);
        self.standby_group(ui, st);
        group(ui, Some(tr!("Vorschau des virtuellen Bildschirms", "Virtual display preview")), |ui| {
            row(ui, true, tr!("Bildrate der Vorschau", "Preview frame rate"), Some(tr!("Nur für das Vorschaufenster: Mehr ist flüssiger, kostet aber Leistung. Auf den Stream hat das keinen Einfluss.", "Preview window only: higher is smoother but costs performance. It doesn't affect the stream.")), |ui| {
                ui.add(egui::Slider::new(&mut self.cfg.viewer_fps, 5..=60));
            });
        });
        let mut refresh = false;
        group(ui, Some("Status"), |ui| {
            row(ui, true, "Steam", st.steam_dir.as_deref(), |ui| {
                let (c, t) = if st.steam_dir.is_some() { (GREEN, tr!("gefunden", "found")) } else { (RED, tr!("nicht gefunden", "not found")) };
                ui.label(RichText::new(t).color(c));
            });
            row(ui, false, "Parsec VDD", Some(tr!("Treiber für den Modus „Virtueller Bildschirm“ (Quelle Parsec)", "Driver for “Virtual display” mode (Parsec source)")), |ui| {
                if st.parsec_installed {
                    ui.label(RichText::new(tr!("installiert", "installed")).color(GREEN));
                } else {
                    ui.hyperlink_to(tr!("nicht installiert: Download", "not installed: download"), parsec::DOWNLOAD_URL);
                }
            });
            for d in self.displays.iter().filter(|d| d.attached) {
                let hint = format!("{} × {} @ {} Hz, Position {} / {}", d.width, d.height, d.hz, d.x, d.y);
                row(ui, false, &d.label(), Some(&hint), |_| {});
            }
            row(ui, false, tr!("Angeschlossene Bildschirme neu einlesen", "Rescan displays"), Some(tr!("Nach dem Anschließen oder Abstecken eines Monitors", "After plugging in or unplugging a monitor")), |ui| {
                if secondary_button(ui, tr!("Aktualisieren", "Refresh")).clicked() {
                    refresh = true;
                }
            });
        });
        if refresh {
            self.refresh_displays();
        }
        let mut restart_guide = false;
        group(ui, Some(tr!("Programm", "App")), |ui| {
            row(ui, true, tr!("Einrichtungs-Assistent", "Setup assistant"), Some(tr!("Führt Schritt für Schritt durch die Einrichtung", "Walks you through setup step by step")), |ui| {
                if secondary_button(ui, tr!("Starten", "Start")).clicked() {
                    restart_guide = true;
                }
            });
            row(ui, false, tr!("Einstellungsordner", "Settings folder"), Some(tr!("Enthält config.json (Profile) und log.txt (Protokoll)", "Holds config.json (profiles) and log.txt (log)")), |ui| {
                if secondary_button(ui, tr!("Öffnen", "Open")).clicked() {
                    winutil::shell_open(&config::app_dir().display().to_string());
                }
            });
            row(ui, false, tr!("Programm beenden", "Quit app"), Some(tr!("Stellt die alte Anzeige wieder her und beendet das Programm samt Tray-Symbol", "Restores the original display, then closes the app and its tray icon")), |ui| {
                if button(ui, tr!("Beenden", "Quit"), Btn::Danger, true).clicked() {
                    exit_app(&self.tx);
                }
            });
        });
        if restart_guide {
            self.start_guide();
            return;
        }
        group(ui, Some(tr!("Lizenz", "License")), |ui| {
            row_block(ui, true, |ui| {
                ui.label(RichText::new(format!("{APP_TITLE} {}", env!("CARGO_PKG_VERSION"))).family(sb()));
                ui.label(
                    RichText::new(
                        tr!(
                            "Freie Software unter der GNU General Public License, Version 3 oder später, ohne jede Gewährleistung. Die verwendeten Bibliotheken stehen unter MIT, Apache 2.0 und weiteren GPL-kompatiblen Lizenzen. Details: THIRD-PARTY-LICENSES.txt im Programmordner.",
                            "Free software under the GNU General Public License, version 3 or later, with no warranty. The libraries it uses are under MIT, Apache 2.0 and other GPL-compatible licenses. Details: THIRD-PARTY-LICENSES.txt in the program folder."
                        ),
                    )
                    .size(12.5)
                    .color(TEXT2),
                );
                ui.hyperlink_to(tr!("GNU GPL v3 lesen", "Read the GNU GPL v3"), "https://www.gnu.org/licenses/gpl-3.0.html");
            });
        });
    }

    // ------------------------------------------------------------- help

    /// Notice at the top of every page while a new version is available or being installed.
    fn update_banner(&mut self, ui: &mut Ui, st: &Status) {
        let state = self.updates.state();
        let streaming = st.stream_active || st.applied.is_some();
        if let (Some(prev), true) = (self.updated_from.clone(), self.cfg.notify_in_app) {
            let mut close = false;
            banner(ui, CELL, BORDER, GREEN, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(trf!("Aktualisiert auf Version {}", "Updated to version {}", updater::current_version())).family(sb()));
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(trf!("Vorher {}.", "Before: {}.", prev)).size(12.5).color(TEXT2));
                            if link_button(ui, tr!("Was ist neu?", "What's new?")).clicked() {
                                updater::open_url(&format!("https://github.com/Sok00/SteamPlay-Screen-Changer/releases/tag/v{}", updater::current_version()));
                            }
                        });
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if button_ex(ui, "", Some(BtnIcon::Close), Btn::Secondary, true).on_hover_text(tr!("Ausblenden", "Dismiss")).clicked() {
                            close = true;
                        }
                    });
                });
            });
            ui.add_space(4.0);
            if close {
                self.updated_from = None;
            }
        }
        match state {
            updater::State::Available(_) if !self.cfg.notify_in_app => {}
            updater::State::Available(r) => {
                banner(ui, CELL, ACCENT, ACCENT, |ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(trf!("Version {} ist verfügbar", "Version {} is available", r.version)).family(sb()));
                        ui.label(RichText::new(trf!("Du hast {}.", "You have {}.", updater::current_version())).size(12.5).color(TEXT2));
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            let b = button(ui, tr!("Herunterladen und installieren", "Download and install"), Btn::Primary, !streaming);
                            let b = b.on_disabled_hover_text(tr!("Geht nach dem Stream.", "Available after the stream."));
                            if b.clicked() {
                                self.updates.install(r.clone());
                            }
                            if link_button(ui, tr!("Was ist neu?", "What's new?")).clicked() {
                                updater::open_url(&r.page_url);
                            }
                            if link_button(ui, tr!("Selbst herunterladen", "Download it yourself"))
                                .on_hover_text(tr!("Öffnet die Download-Seite im Browser", "Opens the download page in your browser"))
                                .clicked()
                            {
                                updater::open_url(updater::RELEASES_URL);
                            }
                            if link_button(ui, tr!("Diese Version überspringen", "Skip this version")).clicked() {
                                self.cfg.update_skipped = r.version.clone();
                                self.updates.skip();
                            }
                        });
                    });
                });
                ui.add_space(4.0);
            }
            updater::State::Downloading(r, p, url) => {
                banner(ui, CELL, BORDER, ACCENT, |ui| {
                    ui.vertical(|ui| {
                        ui.label(trf!("Update auf {} wird geladen: {p} %", "Downloading update to {}: {p} %", r.version));
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(tr!("Sichere Verbindung zu", "Secure connection to")).size(12.0).color(TEXT2));
                            ui.label(RichText::new(url.as_str()).size(12.0).monospace().color(TEXT));
                        });
                    });
                });
                ui.ctx().request_repaint_after(Duration::from_millis(250));
                ui.add_space(4.0);
            }
            updater::State::Installing(r) => {
                banner(ui, CELL, BORDER, GREEN, |ui| {
                    ui.label(trf!(
                        "Update auf {} wird installiert. Das Programm schließt sich, stellt die Anzeige wieder her und startet danach neu.",
                        "Installing the update to {}. The app closes, restores the display and starts again afterwards.",
                        r.version
                    ));
                });
                ui.add_space(4.0);
            }
            _ => {}
        }
    }

    /// Settings: which update notices to show.
    fn notifications_group(&mut self, ui: &mut Ui) {
        group(ui, Some(tr!("Benachrichtigungen", "Notifications")), |ui| {
            row(ui, true, tr!("Windows-Benachrichtigungen", "Windows notifications"), Some(tr!("Bei einer neuen Version und nach einem Update, nur wenn das Fenster zu ist. Windows-Ruhezeiten gelten.", "For a new version and after an update, only while the window is closed. Windows quiet hours apply.")), |ui| {
                toggle(ui, &mut self.cfg.notify_toast);
            });
            row(ui, false, tr!("Punkt am Tray-Symbol", "Dot on the tray icon"), Some(tr!("Grüner Punkt am Symbol im Infobereich, solange ein Update bereitliegt.", "Green dot on the notification area icon while an update is waiting.")), |ui| {
                toggle(ui, &mut self.cfg.notify_tray_dot);
            });
            row(ui, false, tr!("Hinweise im Fenster", "Notices in the window"), Some(tr!("Hinweis oben auf den Seiten, Zeile in der Statuskarte und Punkt bei Einstellungen.", "Notice at the top of the pages, line in the status card and dot at Settings.")), |ui| {
                toggle(ui, &mut self.cfg.notify_in_app);
            });
        });
    }

    /// Settings: update check and automatic install.
    fn updates_group(&mut self, ui: &mut Ui, st: &Status) {
        let portable = updater::install_kind() == InstallKind::Portable;
        let state = self.updates.state();
        group(ui, Some("Updates"), |ui| {
            row(ui, true, tr!("Automatisch nach Updates suchen", "Check for updates automatically"), Some(tr!("Einmal am Tag bei GitHub nachsehen. Abgefragt wird nur die neueste Version, das Programm sendet keine Daten über dich.", "Looks on GitHub once a day. Only the latest version is requested; the app sends no data about you.")), |ui| {
                toggle(ui, &mut self.cfg.update_check);
            });
            let hint = if portable {
                tr!("Ohne Nachfrage, aber nie während eines Streams. Die Portable-Version ersetzt ihre Programmdatei im Ordner und startet neu.", "Without asking, but never during a stream. The portable version replaces its program file in its folder and restarts.")
            } else {
                tr!("Ohne Nachfrage, aber nie während eines Streams. Bei einer Installation für alle Benutzer fragt Windows nach Adminrechten.", "Without asking, but never during a stream. For an all-users installation Windows asks for admin rights.")
            };
            row(ui, false, tr!("Updates automatisch installieren", "Install updates automatically"), Some(hint), |ui| {
                muted_region(ui, self.cfg.update_check, |ui| toggle(ui, &mut self.cfg.update_auto_install));
            });
            let status = match &state {
                updater::State::Checking => tr!("Suche …", "Checking …").to_string(),
                updater::State::UpToDate => tr!("Das ist die neueste Version.", "This is the latest version.").to_string(),
                updater::State::Available(r) => trf!("Version {} ist verfügbar.", "Version {} is available.", r.version),
                updater::State::Downloading(r, p, _) => trf!("Lade {}: {p} %", "Downloading {}: {p} %", r.version),
                updater::State::Installing(r) => trf!("Installiere {} …", "Installing {} …", r.version),
                updater::State::Failed(e) => trf!("Fehler: {e}", "Error: {e}"),
                updater::State::Idle => String::new(),
            };
            let title = trf!("Installierte Version {}", "Installed version {}", updater::current_version());
            row(ui, false, &title, (!status.is_empty()).then_some(status.as_str()), |ui| {
                let busy = matches!(state, updater::State::Checking | updater::State::Downloading(..) | updater::State::Installing(_));
                if let updater::State::Available(r) = &state {
                    let streaming = st.stream_active || st.applied.is_some();
                    let b = button(ui, tr!("Installieren", "Install"), Btn::Primary, !streaming)
                        .on_disabled_hover_text(tr!("Geht nach dem Stream.", "Available after the stream."));
                    if b.clicked() {
                        self.updates.install(r.clone());
                    }
                } else if button(ui, tr!("Jetzt suchen", "Check now"), Btn::Secondary, !busy).clicked() {
                    self.updates.check(true);
                }
            });
        });
        let _ = st;
    }

    /// Settings: which resolution the monitor returns to after a stream.
    fn home_group(&mut self, ui: &mut Ui) {
        let attached: Vec<DisplayInfo> = self.displays.iter().filter(|d| d.attached && !d.is_parsec()).cloned().collect();
        let fixed = self.cfg.home_fixed;
        group(ui, Some(tr!("Nach dem Stream", "After the stream")), |ui| {
            let hint = if fixed {
                tr!("Immer die Auflösung unten, auch wenn sie sich während des Streams geändert hat", "Always the resolution below, even if it changed during the stream")
            } else {
                tr!("Die Auflösung, die vor dem Stream eingestellt war", "The resolution that was set before the stream")
            };
            row(ui, true, tr!("Zurück zu", "Return to"), Some(hint), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                // Right-to-left layout: the first chip ends up on the right.
                if chip(ui, self.cfg.home_fixed, tr!("Fest (Standard)", "Fixed (default)")).clicked() {
                    self.cfg.home_fixed = true;
                }
                if chip(ui, !self.cfg.home_fixed, tr!("Automatisch", "Automatic")).clicked() {
                    self.cfg.home_fixed = false;
                }
            });
            if !self.cfg.home_fixed {
                return;
            }
            let Some(home) = self.cfg.home.as_mut() else {
                row_block(ui, false, |ui| {
                    ui.label(RichText::new(tr!("Noch keine feste Auflösung gespeichert.", "No fixed resolution saved yet.")).color(ORANGE));
                    if let Some(d) = attached.iter().find(|d| d.primary) {
                        if secondary_button(ui, tr!("Aktuelle Anzeige übernehmen", "Use the current display")).clicked() {
                            self.cfg.home = Some(HomeDisplay::from_display(d));
                        }
                    }
                });
                return;
            };
            let resolved = attached
                .iter()
                .find(|d| (!home.monitor_id.is_empty() && d.monitor_id == home.monitor_id) || d.device == home.monitor_device)
                .cloned();
            row(ui, false, tr!("Monitor", "Monitor"), None, |ui| {
                let current = match &resolved {
                    Some(d) => d.label(),
                    None => trf!("{} (nicht eingeschaltet)", "{} (not switched on)", home.monitor_name),
                };
                egui::ComboBox::from_id_salt("home_monitor").width(300.0).selected_text(current).show_ui(ui, |ui| {
                    for d in &attached {
                        if ui.selectable_label(resolved.as_ref().is_some_and(|r| r.device == d.device), d.label()).clicked() {
                            *home = HomeDisplay::from_display(d);
                        }
                    }
                });
            });
            let modes = resolved.as_ref().map(|d| modes_for(&mut self.modes, &d.device)).unwrap_or_default();
            let mut sizes: Vec<(u32, u32)> = Vec::new();
            for m in &modes {
                if !sizes.contains(&(m.width, m.height)) {
                    sizes.push((m.width, m.height));
                }
            }
            let hzs: Vec<u32> = modes.iter().filter(|m| m.width == home.width && m.height == home.height).map(|m| m.hz).collect();
            row(ui, false, tr!("Auflösung", "Resolution"), None, |ui| {
                egui::ComboBox::from_id_salt("home_res").width(160.0).selected_text(format!("{} × {}", home.width, home.height)).show_ui(ui, |ui| {
                    for &(w, h) in &sizes {
                        if ui.selectable_label(home.width == w && home.height == h, format!("{w} × {h}")).clicked() {
                            home.width = w;
                            home.height = h;
                            let hz: Vec<u32> = modes.iter().filter(|m| m.width == w && m.height == h).map(|m| m.hz).collect();
                            if !hz.contains(&home.hz) {
                                home.hz = hz.iter().copied().max().unwrap_or(60);
                            }
                        }
                    }
                });
            });
            row(ui, false, tr!("Bildwiederholrate", "Refresh rate"), None, |ui| {
                egui::ComboBox::from_id_salt("home_hz").width(160.0).selected_text(format!("{} Hz", home.hz)).show_ui(ui, |ui| {
                    for z in &hzs {
                        ui.selectable_value(&mut home.hz, *z, format!("{z} Hz"));
                    }
                });
            });
            if let Some(d) = resolved.as_ref().filter(|d| (d.width, d.height, d.hz) != (home.width, home.height, home.hz)) {
                row(ui, false, tr!("Gerade eingestellt", "Currently set"), Some(&format!("{} × {} @ {} Hz", d.width, d.height, d.hz)), |ui| {
                    if secondary_button(ui, tr!("Übernehmen", "Use this")).clicked() {
                        *home = HomeDisplay::from_display(d);
                    }
                });
            }
        });
    }

    fn help_view(&mut self, ui: &mut Ui) {
        Self::header(ui, tr!("Hilfe", "Help"), tr!("Kurz erklärt, und was tun, wenn etwas hakt", "The short version, and what to do when something's off"), |_| {});
        ui.add_space(8.0);

        group(ui, Some(tr!("So funktioniert es", "How it works")), |ui| {
            let steps: [(&str, &str); 4] = [
                (
                    tr!("Gerät einschalten", "Turn on a device"),
                    tr!(
                        "Links unter „Geräte“ das Gerät wählen und „Bei Stream anwenden“ einschalten. Geräte, zu denen Steam schon gestreamt hat, stehen dort bereits.",
                        "Pick the device under “Devices” on the left and switch on “Use when streaming”. Devices Steam has already streamed to are listed there."
                    ),
                ),
                (
                    tr!("Stream starten", "Start a stream"),
                    tr!(
                        "Starte am Gerät ein Spiel über Steam Remote Play. Ein bis zwei Sekunden später läuft dein PC in der neuen Auflösung.",
                        "Start a game on the device via Steam Remote Play. A second or two later your PC runs at the new resolution."
                    ),
                ),
                (
                    tr!("Stream beenden", "End the stream"),
                    tr!(
                        "Sobald der Stream endet, bekommt der PC seine alte Auflösung zurück. Das passiert auch beim Beenden des Programms und beim nächsten Start nach einem Absturz.",
                        "As soon as the stream ends, the PC gets its old resolution back. The same happens when you quit the app, and on the next start after a crash."
                    ),
                ),
                (
                    tr!("Im Hintergrund", "In the background"),
                    tr!(
                        "Schließt du das Fenster, läuft das Programm im Infobereich unten rechts weiter. Rechtsklick auf das Symbol zeigt Pause, Wiederherstellen und Beenden.",
                        "Closing the window keeps the app running in the notification area (bottom right). Right-click the icon for pause, restore and quit."
                    ),
                ),
            ];
            for (i, (title, text)) in steps.iter().enumerate() {
                row_block(ui, i == 0, |ui| {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 12.0, ACCENT);
                        ui.painter().text(r.center(), Align2::CENTER_CENTER, (i + 1).to_string(), FontId::new(13.0, sb()), Color32::WHITE);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(RichText::new(*title).family(sb()));
                            ui.label(RichText::new(*text).size(13.0).color(TEXT2));
                        });
                    });
                });
            }
        });

        group(ui, Some(tr!("Die zwei Modi", "The two modes")), |ui| {
            row_block(ui, true, |ui| {
                ui.label(RichText::new(tr!("Auflösung ändern", "Change resolution")).family(sb()));
                ui.label(
                    RichText::new(tr!(
                        "Dein Monitor läuft während des Streams in der Auflösung des Geräts. Das klappt mit jedem PC und braucht keine Zusatzsoftware. Nebenbei am Monitor arbeiten ist in der Zeit unbequem, weil das Bild anders aussieht.",
                        "Your monitor runs at the device's resolution during the stream. It works on any PC and needs nothing extra. Using the monitor for other things meanwhile is awkward, because the picture looks different."
                    ))
                    .size(13.0)
                    .color(TEXT2),
                );
            });
            row_block(ui, false, |ui| {
                ui.label(RichText::new(tr!("Virtueller Bildschirm", "Virtual display")).family(sb()));
                ui.label(
                    RichText::new(tr!(
                        "Steam streamt einen zusätzlichen Bildschirm, den es nur im Computer gibt. Dein Monitor bleibt unverändert, und ein Vorschaufenster zeigt dir den Stream. Dafür brauchst du den kostenlosen Treiber Parsec VDD, einen anderen virtuellen Treiber oder einen HDMI-Dummy-Stecker.",
                        "Steam streams an extra display that only exists inside the PC. Your monitor stays as it is, and a preview window shows you the stream. You need the free Parsec VDD driver, another virtual display driver, or an HDMI dummy plug."
                    ))
                    .size(13.0)
                    .color(TEXT2),
                );
            });
        });

        group(ui, Some(tr!("Häufige Fragen", "Common questions")), |ui| {
            let faq: [(&str, &str); 11] = [
                (
                    tr!("Beim Stream passiert nichts.", "Nothing happens when I stream."),
                    tr!(
                        "Prüfe im Gerät, ob „Bei Stream anwenden“ eingeschaltet ist und ob der Name genau so heißt wie in Steam. Im Infobereich darf „Automatische Umstellung pausieren“ nicht aktiv sein. Unter „Protokoll“ siehst du, ob der Stream erkannt wurde.",
                        "Check that “Use when streaming” is on for the device and that the name matches Steam exactly. “Pause automatic switching” in the tray menu must be off. The Log page shows whether the stream was detected."
                    ),
                ),
                (
                    tr!("Am Fernseher stimmt die Auflösung nicht.", "The resolution is wrong on my TV."),
                    tr!(
                        "Stell im Gerät die Auflösung auf „Wie das Gerät“. Dann übernimmt das Programm, was das Deck gerade ausgibt. Im Protokoll steht dazu „gibt jetzt … aus“.",
                        "Set the device's resolution to “Match device”. The app then uses whatever the Deck is outputting. The log shows a line like “now outputs …”."
                    ),
                ),
                (
                    tr!("Nach einem Absturz ist die Auflösung falsch.", "The resolution is wrong after a crash."),
                    tr!(
                        "Starte das Programm einfach neu, es setzt die alte Anzeige beim Start zurück. Im Modus „Auflösung ändern“ reicht notfalls auch ein Neustart von Windows, weil die Änderung nicht dauerhaft gespeichert wird.",
                        "Just start the app again; it restores the old display on startup. In “Change resolution” mode a Windows restart also does it, because the change is never saved permanently."
                    ),
                ),
                (
                    tr!("Ein Spiel startet auf dem falschen Bildschirm.", "A game opens on the wrong display."),
                    tr!(
                        "Im Modus „Virtueller Bildschirm“ hilft „Zum Hauptbildschirm machen“. Einzelne Fenster schiebst du mit Strg + Alt + Umschalt + V hinüber.",
                        "In “Virtual display” mode, turn on “Make it the main display”. Move single windows across with Ctrl + Alt + Shift + V."
                    ),
                ),
                (
                    tr!("Virtueller Bildschirm: Im Stream ist das Bild schwarz.", "Virtual display: the stream shows a black picture."),
                    tr!(
                        "Meist läuft das Spiel im exklusiven Vollbild. Es ist gestartet, bevor es den virtuellen Bildschirm gab, und zeichnet nach dem Verschieben weiter für den alten Bildschirm. Stell im Spiel „Randloses Fenster“ (auch „Vollbild im Fenster“) ein. Oder schalte unter Einstellungen → Virtueller Bildschirm „Beim Start anlegen“ ein, dann gibt es ihn schon vor dem Spiel. Oder starte erst den Stream, etwa den Desktop, und dann das Spiel.",
                        "Usually the game runs in exclusive fullscreen. It started before the virtual display existed and keeps drawing for the old display after it was moved. Set the game to “Borderless window” (also called “Windowed fullscreen”). Or turn on Settings → Virtual display → “Add on startup”, so it exists before the game. Or start the stream first, for example the desktop, and the game after that."
                    ),
                ),
                (
                    tr!("Virtueller Bildschirm: Mein Monitor wechselt trotzdem die Auflösung.", "Virtual display: my monitor still changes resolution."),
                    tr!(
                        "Das macht das Spiel, nicht dieses Programm: Im exklusiven Vollbild stellt es den Bildschirm um, auf dem es startet. Die Windows-Taste holt die alte Auflösung zurück, weil das Spiel dann den Vollbildmodus verlässt. Abhilfe wie oben: „Randloses Fenster“ im Spiel oder das Spiel erst nach dem Streamstart starten. Im Protokoll siehst du, dass das Programm deinen Monitor nicht angefasst hat.",
                        "That is the game, not this app: in exclusive fullscreen it changes the display it starts on. The Windows key brings the old resolution back because the game leaves fullscreen. Same fix as above: “Borderless window” in the game, or start the game after the stream. The log shows that the app didn't touch your monitor."
                    ),
                ),
                (
                    tr!("Das Vorschaufenster ist nicht zu sehen.", "I can't see the preview window."),
                    tr!(
                        "Ist der Monitor beim Streamstart aus, meldet Windows ihn nicht. Die Vorschau landet dann zuerst auf dem virtuellen Bildschirm und kommt auf den Monitor, sobald er wieder an ist. Sonst prüfe, ob im Profil „Vorschaufenster beim Stream öffnen“ an ist, oder öffne sie über das Tray-Menü.",
                        "If the monitor is off when the stream starts, Windows doesn't report it. The preview then opens on the virtual display first and moves to the monitor as soon as it is back on. Otherwise check that “Open preview while streaming” is on in the profile, or open it from the tray menu."
                    ),
                ),
                (
                    tr!("Es gibt zwei virtuelle Bildschirme.", "There are two virtual displays."),
                    tr!(
                        "Den zweiten legt meist ein anderes Programm an, zum Beispiel „ParsecVDisplay“ oder Parsec selbst. Dieses Programm braucht nur den Treiber Parsec VDD. Beende das andere Programm, wenn du es nicht brauchst, sonst verschiebt sein Bildschirm die Anordnung.",
                        "The second one usually comes from another program, such as “ParsecVDisplay” or Parsec itself. This app only needs the Parsec VDD driver. Quit the other program if you don't need it, or its display will shift the layout."
                    ),
                ),
                (
                    tr!("Die gewünschte Auflösung fehlt.", "The resolution I want isn't listed."),
                    tr!(
                        "Die Liste kommt vom Monitor bzw. Grafiktreiber. Bei Parsec VDD kannst du mit „Im Treiber eintragen“ eine eigene hinzufügen. Für den Monitor geht das über die Software der Grafikkarte.",
                        "The list comes from the monitor and graphics driver. With Parsec VDD you can add your own via “Add to driver”. For a monitor, use your graphics card's control panel."
                    ),
                ),
                (
                    tr!("Ein Spiel soll eine andere Auflösung bekommen.", "One game should get a different resolution."),
                    tr!(
                        "Unter „Spiele“ ein Spielprofil anlegen. Es gilt immer, wenn dieses Spiel über Remote Play startet, und hat Vorrang vor dem Geräteprofil.",
                        "Add a game profile under “Games”. It applies whenever that game starts via Remote Play and takes priority over the device profile."
                    ),
                ),
                (
                    tr!("Wo liegen meine Einstellungen?", "Where are my settings stored?"),
                    tr!(
                        "In %APPDATA%\\SteamPlay Screen Changer: config.json enthält die Profile, log.txt das Protokoll. Unter Einstellungen öffnet „Öffnen“ den Ordner.",
                        "In %APPDATA%\\SteamPlay Screen Changer: config.json holds the profiles, log.txt the log. Settings → “Open” takes you there."
                    ),
                ),
            ];
            for (i, (q, a)) in faq.iter().enumerate() {
                row_block(ui, i == 0, |ui| {
                    egui::CollapsingHeader::new(RichText::new(*q).size(14.0))
                        .id_salt(("faq", i))
                        .show(ui, |ui| {
                            ui.label(RichText::new(*a).size(13.0).color(TEXT2));
                        });
                });
            }
        });

        group(ui, Some(tr!("Weiterhelfen", "More help")), |ui| {
            row(ui, true, tr!("Anleitung und Quellcode", "Guide and source code"), Some("github.com/Sok00/SteamPlay-Screen-Changer"), |ui| {
                if secondary_button(ui, tr!("Öffnen", "Open")).clicked() {
                    winutil::shell_open(PROJECT_URL);
                }
            });
            row(ui, false, tr!("Fehler melden", "Report a problem"), Some(tr!("Am besten mit dem Inhalt der Logdatei", "Ideally with the contents of the log file")), |ui| {
                if secondary_button(ui, tr!("Öffnen", "Open")).clicked() {
                    winutil::shell_open(&format!("{PROJECT_URL}/issues"));
                }
            });
            row(ui, false, tr!("Einrichtungs-Assistent", "Setup assistant"), None, |ui| {
                if secondary_button(ui, tr!("Starten", "Start")).clicked() {
                    self.start_guide();
                }
            });
        });
    }

    fn log_view(&mut self, ui: &mut Ui) {
        Self::header(ui, tr!("Protokoll", "Log"), tr!("Was erkannt und geändert wurde, neueste Einträge oben", "What was detected and changed, newest first"), |ui| {
            if secondary_button(ui, tr!("Logdatei öffnen", "Open log file")).clicked() {
                winutil::shell_open(&config::log_path().display().to_string());
            }
        });
        ui.add_space(8.0);
        group(ui, None, |ui| {
            egui::Frame::default().inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 4.0;
                for line in crate::logger::snapshot().iter().rev() {
                    ui.label(RichText::new(line).monospace().color(TEXT3));
                }
            });
        });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        track_keyboard_nav(ctx);
        // Close = hide to the tray
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            winutil::hide_main();
        }
        if self.displays_at.elapsed() > Duration::from_secs(5) && winutil::main_visible() {
            self.refresh_displays();
        }

        let st = self.shared.lock().unwrap().clone();
        self.sync_config(&st);

        if !self.cfg.onboarded && self.sel != Sel::Guide {
            self.sel = Sel::Welcome;
        }
        // Fade and slide in the content when the page (or assistant step) changes.
        let now = ctx.input(|i| i.time);
        let key = (self.sel, self.guide.step);
        if key != self.page_key {
            self.page_key = key;
            self.page_since = now;
        }
        let page_t = ease_out(((now - self.page_since) / 0.22) as f32);
        if page_t < 1.0 {
            ctx.request_repaint();
        }
        let full_page = matches!(self.sel, Sel::Welcome | Sel::Guide);
        if full_page {
            egui::CentralPanel::default().frame(egui::Frame::default().fill(BG)).show(ctx, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.multiply_opacity(page_t);
                    ui.add_space((1.0 - page_t) * 10.0);
                    let w = ui.available_width().min(720.0);
                    let side = ((ui.available_width() - w) / 2.0).max(0.0);
                    ui.horizontal(|ui| {
                        ui.add_space(side);
                        ui.vertical(|ui| {
                            ui.set_width(w);
                            ui.add_space(36.0);
                            ui.spacing_mut().item_spacing.y = 8.0;
                            if self.sel == Sel::Welcome {
                                self.welcome_view(ui, &st);
                            } else {
                                self.guide_view(ui, &st);
                            }
                            ui.add_space(36.0);
                        });
                    });
                });
            });
            self.sync_config(&st);
            return;
        }

        egui::SidePanel::left("sidebar")
            .exact_width(272.0)
            .resizable(false)
            .frame(egui::Frame::default().fill(SIDEBAR).inner_margin(Margin::same(12)).stroke(Stroke::new(1.0_f32, Color32::from_rgb(35, 35, 38))))
            .show(ctx, |ui| self.sidebar(ui, &st));

        egui::CentralPanel::default().frame(egui::Frame::default().fill(BG)).show(ctx, |ui| {
            let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
            // Screenshots of the lower part of a page: SPSC_SCROLL=<pixels> (only with SPSC_PAGE).
            if let Some(px) = std::env::var_os("SPSC_PAGE").and(std::env::var("SPSC_SCROLL").ok()).and_then(|v| v.parse::<f32>().ok()) {
                area = area.vertical_scroll_offset(px);
            }
            area.show(ui, |ui| {
                // Centred column: grows with the window up to a readable width (the log
                // may use more), with at least 40 px on each side.
                let max_w = if self.sel == Sel::Log { 1400.0 } else { 960.0 };
                let w = (ui.available_width() - 80.0).clamp(200.0, max_w);
                let side = ((ui.available_width() - w) / 2.0).max(0.0);
                ui.horizontal_top(|ui| {
                ui.add_space(side);
                ui.vertical(|ui| {
                ui.set_width(w);
                egui::Frame::default().inner_margin(Margin { left: 0, right: 0, top: 28, bottom: 40 }).show(ui, |ui| {
                    ui.set_width(w);
                    ui.spacing_mut().item_spacing.y = 8.0;
                    ui.multiply_opacity(page_t);
                    ui.add_space((1.0 - page_t) * 10.0);
                    self.coffee_banner(ui);
                    self.update_banner(ui, &st);
                    match self.sel {
                        Sel::Device(i) => self.profile_view(ui, &st, PKind::Device, i),
                        Sel::Game(i) => self.profile_view(ui, &st, PKind::Game, i),
                        Sel::AddGame => self.add_game_view(ui, &st),
                        Sel::Program(i) => self.profile_view(ui, &st, PKind::Program, i),
                        Sel::AddProgram => self.add_program_view(ui),
                        Sel::Settings => self.settings_view(ui, &st),
                        Sel::Log => self.log_view(ui),
                        Sel::Help => self.help_view(ui),
                        Sel::Welcome | Sel::Guide => {}
                    }
                });
                });
                });
            });
        });
        self.sync_config(&st);

    }
}
