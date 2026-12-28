//! Look and feel: soft warm-neutral desktop surface with restrained dusty-rose accents,
//! crisp tabular typography, one icon font, and optional system fonts as a fallback for
//! scripts egui's built-in fonts do not cover (CJK, Arabic, ...).

use egui::{
    Color32, Context, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle,
    ThemePreference,
};

use crate::config::ColorSchemePref;

use super::palette;

// Colours come from `ui-colors.toml` (see `palette`), one set per theme. These accessors
// return the colour of the theme currently showing.
pub fn accent() -> Color32 {
    palette::active().accent.color()
}

pub fn unread_dot() -> Color32 {
    palette::active().unread_dot.color()
}

pub fn star_color() -> Color32 {
    palette::active().star.color()
}

/// Elevated white (or charcoal in dark mode) surface for the main inbox card and dialogs.
pub fn card_fill(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(0x1f, 0x1c, 0x1d)
    } else {
        Color32::WHITE
    }
}

/// Soft blush-rose pill fill used for Compose, the active sidebar mailbox, and active tab.
pub fn pill_fill(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(0x3b, 0x2a, 0x2d)
    } else {
        Color32::from_rgb(0xee, 0xda, 0xd8)
    }
}

/// Subtle fill for the rounded top search bar.
pub fn search_fill(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(0x28, 0x24, 0x25)
    } else {
        Color32::from_rgb(0xed, 0xe9, 0xe9)
    }
}

/// Subtle fill for hovered list rows and nav items.
pub fn row_hover_fill(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(0x27, 0x23, 0x24)
    } else {
        Color32::from_rgb(0xf8, 0xf4, 0xf4)
    }
}

/// Subtle blush fill for selected list rows.
pub fn row_selected_fill(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(0x33, 0x24, 0x26)
    } else {
        Color32::from_rgb(0xf6, 0xe9, 0xe8)
    }
}

/// Quiet neutral pill fill for secondary sidebar badges (e.g. Drafts count).
pub fn badge_fill(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(0x2e, 0x29, 0x2a)
    } else {
        Color32::from_rgb(0xea, 0xe5, 0xe5)
    }
}

/// Delicate 1px hairline border/divider colour.
pub fn hairline(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(0x32, 0x2c, 0x2e)
    } else {
        Color32::from_rgb(0xe6, 0xe0, 0xe0)
    }
}

pub fn hairline_stroke(dark: bool) -> Stroke {
    Stroke::new(1.0, hairline(dark))
}

pub fn strong_text(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(0xf2, 0xed, 0xed)
    } else {
        Color32::from_rgb(0x22, 0x1d, 0x1d)
    }
}

pub fn body_text(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(0xcb, 0xc3, 0xc3)
    } else {
        Color32::from_rgb(0x47, 0x41, 0x42)
    }
}

pub fn muted_text(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(0x94, 0x8b, 0x8c)
    } else {
        Color32::from_rgb(0x78, 0x71, 0x72)
    }
}

/// Call once per frame, before drawing: records the active theme and picks up edits to
/// `ui-colors.toml` made while the app is running.
pub fn begin_frame(ctx: &Context, dark: bool) {
    palette::set_dark(dark);
    if palette::reload_if_changed() {
        for theme in [egui::Theme::Light, egui::Theme::Dark] {
            let is_dark = matches!(theme, egui::Theme::Dark);
            let colors = palette::palette_for(is_dark);
            ctx.style_mut_of(theme, |style| apply_palette(style, &colors, is_dark));
        }
        ctx.request_repaint();
    }
    // The file is polled, so keep a slow tick going even when the window is idle.
    ctx.request_repaint_after(std::time::Duration::from_secs(2));
}

fn apply_palette(style: &mut egui::Style, colors: &palette::Palette, dark: bool) {
    let border = hairline(dark);
    let strong = strong_text(dark);
    let body = body_text(dark);
    let surface = card_fill(dark);
    let hover = row_hover_fill(dark);

    style.visuals.panel_fill = colors.panel.color();
    style.visuals.window_fill = colors.window.color();
    style.visuals.faint_bg_color = hover;
    style.visuals.extreme_bg_color = surface;
    style.visuals.hyperlink_color = colors.link.color();
    style.visuals.window_stroke = Stroke::new(1.0, border);
    style.visuals.selection.bg_fill = pill_fill(dark);
    style.visuals.selection.stroke = Stroke::new(1.0, colors.accent.color());

    // Refine widget fills and borders so checkboxes, inputs, and buttons look crisp and modern.
    style.visuals.widgets.noninteractive.bg_fill = surface;
    style.visuals.widgets.noninteractive.weak_bg_fill = surface;
    style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, border);
    style.visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, body);

    style.visuals.widgets.inactive.bg_fill = surface;
    style.visuals.widgets.inactive.weak_bg_fill = search_fill(dark);
    style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, border);
    style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, body);

    style.visuals.widgets.hovered.bg_fill = hover;
    style.visuals.widgets.hovered.weak_bg_fill = if dark {
        Color32::from_rgb(0x2f, 0x2a, 0x2b)
    } else {
        Color32::from_rgb(0xf0, 0xeb, 0xeb)
    };
    style.visuals.widgets.hovered.bg_stroke =
        Stroke::new(1.0, colors.accent.color().gamma_multiply(0.55));
    style.visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, strong);

    style.visuals.widgets.active.bg_fill = pill_fill(dark);
    style.visuals.widgets.active.weak_bg_fill = pill_fill(dark);
    style.visuals.widgets.active.bg_stroke = Stroke::new(1.0, colors.accent.color());
    style.visuals.widgets.active.fg_stroke = Stroke::new(1.0, strong);

    style.visuals.widgets.open.bg_fill = hover;
    style.visuals.widgets.open.weak_bg_fill = hover;
    style.visuals.widgets.open.bg_stroke = Stroke::new(1.0, border);
    style.visuals.widgets.open.fg_stroke = Stroke::new(1.0, strong);
}

/// Horizontal breathing room used consistently around the header, sidebar and the main
/// content panel, so none of them feels glued to the window edge.
pub const PANEL_MARGIN: i8 = 18;

pub fn apply_color_scheme(ctx: &Context, pref: ColorSchemePref) {
    ctx.set_theme(match pref {
        ColorSchemePref::System => ThemePreference::System,
        ColorSchemePref::Light => ThemePreference::Light,
        ColorSchemePref::Dark => ThemePreference::Dark,
    });
}

/// Name of the font family used for bold runs in mail.
const BOLD_FAMILY: &str = "mail-bold";

pub fn bold_family() -> FontFamily {
    FontFamily::Name(BOLD_FAMILY.into())
}

/// Registers the bold family: a system bold font first when one can be found, then the normal
/// proportional fonts (so missing glyphs still draw). Without a bold font it simply looks
/// regular; nothing breaks.
fn add_bold_family(fonts: &mut FontDefinitions) {
    let mut list = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    for path in bold_font_candidates() {
        if let Some(bytes) = read_font(&path) {
            let name = "system-bold".to_owned();
            fonts.font_data.insert(
                name.clone(),
                std::sync::Arc::new(FontData::from_owned(bytes)),
            );
            list.insert(0, name);
            break;
        }
    }
    fonts.families.insert(bold_family(), list);
}

/// Fonts larger than this are ignored (a full CJK collection can be tens of megabytes).
const MAX_FONT_BYTES: u64 = 48 * 1024 * 1024;

fn read_font(path: &std::path::Path) -> Option<Vec<u8>> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FONT_BYTES {
        return None;
    }
    std::fs::read(path).ok()
}

#[cfg(windows)]
fn bold_font_candidates() -> Vec<std::path::PathBuf> {
    [
        r"C:\Windows\Fonts\segoeuib.ttf",
        r"C:\Windows\Fonts\arialbd.ttf",
    ]
    .into_iter()
    .map(Into::into)
    .collect()
}

#[cfg(target_os = "macos")]
fn bold_font_candidates() -> Vec<std::path::PathBuf> {
    ["/System/Library/Fonts/Supplemental/Arial Bold.ttf"]
        .into_iter()
        .map(Into::into)
        .collect()
}

#[cfg(all(unix, not(target_os = "macos")))]
fn bold_font_candidates() -> Vec<std::path::PathBuf> {
    find_unix_fonts(&[
        "DejaVuSans-Bold.ttf",
        "LiberationSans-Bold.ttf",
        "NotoSans-Bold.ttf",
        "Cantarell-Bold.otf",
        "Roboto-Bold.ttf",
        "Ubuntu-B.ttf",
    ])
}

/// Finds fonts by file name wherever a Linux/BSD distribution keeps them: the usual system
/// directories (Debian, Fedora, Arch, openSUSE, Alpine), `/usr/local`, the NixOS system
/// profile, Flatpak host fonts and the user's own font directories. The search is bounded
/// (depth and entry count) and returns matches in the order the names were given.
#[cfg(all(unix, not(target_os = "macos")))]
fn find_unix_fonts(names: &[&str]) -> Vec<std::path::PathBuf> {
    use std::path::PathBuf;

    let mut roots: Vec<PathBuf> = [
        "/usr/share/fonts",
        "/usr/local/share/fonts",
        "/run/current-system/sw/share/X11/fonts",
        "/run/host/fonts",
        "/run/host/local-fonts",
    ]
    .into_iter()
    .map(PathBuf::from)
    .collect();
    if let Some(data) = dirs::data_dir() {
        roots.insert(0, data.join("fonts"));
    }
    if let Some(home) = dirs::home_dir() {
        roots.insert(1, home.join(".fonts"));
    }

    let mut found: Vec<Option<PathBuf>> = vec![None; names.len()];
    let mut budget = 30_000usize; // directory entries looked at in total
    let mut stack: Vec<(PathBuf, u8)> = roots.into_iter().rev().map(|r| (r, 0)).collect();
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if budget == 0 {
                return found.into_iter().flatten().collect();
            }
            budget -= 1;
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                if depth < 5 {
                    stack.push((path, depth + 1));
                }
            } else if let Some(file) = path.file_name().and_then(|f| f.to_str()) {
                if let Some(slot) = names.iter().position(|n| n.eq_ignore_ascii_case(file)) {
                    if found[slot].is_none() {
                        found[slot] = Some(path);
                    }
                }
            }
        }
        if found.iter().all(Option::is_some) {
            break;
        }
    }
    found.into_iter().flatten().collect()
}

pub fn install(ctx: &Context) {
    palette::init();
    let mut fonts = FontDefinitions::default();
    super::icons::install(&mut fonts);
    add_system_fallbacks(&mut fonts);
    add_bold_family(&mut fonts);
    ctx.set_fonts(fonts);

    for theme in [egui::Theme::Light, egui::Theme::Dark] {
        let is_dark = matches!(theme, egui::Theme::Dark);
        ctx.style_mut_of(theme, |style| {
            style.text_styles = [
                (TextStyle::Heading, FontId::proportional(22.0)),
                (TextStyle::Body, FontId::proportional(14.5)),
                (TextStyle::Monospace, FontId::monospace(13.5)),
                (TextStyle::Button, FontId::proportional(14.5)),
                (TextStyle::Small, FontId::proportional(12.5)),
            ]
            .into();
            style.spacing.item_spacing = egui::vec2(8.0, 6.0);
            style.spacing.button_padding = egui::vec2(12.0, 7.0);
            style.spacing.interact_size.y = 28.0;
            style.spacing.icon_width = 16.0;
            style.spacing.icon_width_inner = 8.0;
            style.spacing.scroll.bar_width = 8.0;
            style.visuals.window_corner_radius = 14.0.into();
            style.visuals.menu_corner_radius = 12.0.into();
            for widget in [
                &mut style.visuals.widgets.noninteractive,
                &mut style.visuals.widgets.inactive,
                &mut style.visuals.widgets.hovered,
                &mut style.visuals.widgets.active,
                &mut style.visuals.widgets.open,
            ] {
                widget.corner_radius = 8.0.into();
            }
            apply_palette(style, &palette::palette_for(is_dark), is_dark);
            style.animation_time = 0.12;
        });
    }
}

/// The frame used for the header, sidebar and content panels.
pub fn panel_frame(style: &egui::Style, margin: egui::Margin) -> egui::Frame {
    egui::Frame::new()
        .inner_margin(margin)
        .fill(style.visuals.panel_fill)
}

/// Rounded elevated card frame used to contain the main inbox list and open conversations.
pub fn card_frame(dark: bool) -> egui::Frame {
    egui::Frame::new()
        .fill(card_fill(dark))
        .stroke(hairline_stroke(dark))
        .corner_radius(16.0)
}

/// Appends a few widely installed OS fonts after egui's own, only if they exist, so
/// non-Latin mail is readable without shipping any font data in the executable.
fn add_system_fallbacks(fonts: &mut FontDefinitions) {
    for (index, path) in fallback_font_candidates().iter().enumerate() {
        let Some(bytes) = read_font(path) else {
            continue;
        };
        let name = format!("system-fallback-{index}");
        fonts.font_data.insert(
            name.clone(),
            std::sync::Arc::new(FontData::from_owned(bytes)),
        );
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            if let Some(list) = fonts.families.get_mut(&family) {
                list.push(name.clone());
            }
        }
    }
}

#[cfg(windows)]
fn fallback_font_candidates() -> Vec<std::path::PathBuf> {
    [
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\YuGothR.ttc",
        r"C:\Windows\Fonts\malgun.ttf",
        r"C:\Windows\Fonts\seguisym.ttf",
    ]
    .into_iter()
    .map(Into::into)
    .collect()
}

#[cfg(target_os = "macos")]
fn fallback_font_candidates() -> Vec<std::path::PathBuf> {
    [
        "/System/Library/Fonts/PingFang.ttc",
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        "/System/Library/Fonts/AppleSDGothicNeo.ttc",
        "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
    ]
    .into_iter()
    .map(Into::into)
    .collect()
}

#[cfg(all(unix, not(target_os = "macos")))]
fn fallback_font_candidates() -> Vec<std::path::PathBuf> {
    find_unix_fonts(&[
        "NotoSansCJK-Regular.ttc",
        "NotoSansCJKsc-Regular.otf",
        "NotoSans-Regular.ttf",
        "DejaVuSans.ttf",
        "FreeSans.ttf",
        "unifont.otf",
    ])
}

/// A stable, tastefully saturated colour for an avatar, from the sender's address.
pub fn avatar_color(seed: &str) -> Color32 {
    let mut hash: u32 = 2_166_136_261;
    for byte in seed.to_lowercase().bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(16_777_619);
    }
    const PALETTE: [Color32; 8] = [
        Color32::from_rgb(0xc6, 0x43, 0x47),
        Color32::from_rgb(0xd4, 0x76, 0x26),
        Color32::from_rgb(0x8a, 0x6b, 0x5c),
        Color32::from_rgb(0x2f, 0x94, 0x5a),
        Color32::from_rgb(0x2b, 0x86, 0x8f),
        Color32::from_rgb(0x45, 0x69, 0xb8),
        Color32::from_rgb(0x70, 0x52, 0xc9),
        Color32::from_rgb(0xb8, 0x43, 0x82),
    ];
    PALETTE[(hash as usize) % PALETTE.len()]
}

/// Paints a subtle mathematical/geometric boundary pattern onto the outer window canvas
/// (golden-ratio compass arcs, harmonic sine curves, dot-grid matrices, and crosshair ticks).
/// Drawn strictly at very low opacity behind the rounded cards so content stays spotless.
pub fn paint_boundary_pattern(painter: &egui::Painter, rect: egui::Rect, dark: bool) {
    let base_rgb = if dark {
        (0xd8, 0xa8, 0xaa)
    } else {
        (0xb5, 0x8d, 0x8e)
    };
    let line_soft = Color32::from_rgba_unmultiplied(
        base_rgb.0,
        base_rgb.1,
        base_rgb.2,
        if dark { 24 } else { 32 },
    );
    let line_faint = Color32::from_rgba_unmultiplied(
        base_rgb.0,
        base_rgb.1,
        base_rgb.2,
        if dark { 14 } else { 18 },
    );
    let dot_col = Color32::from_rgba_unmultiplied(
        base_rgb.0,
        base_rgb.1,
        base_rgb.2,
        if dark { 42 } else { 54 },
    );

    // 1. Golden-ratio concentric compass arcs anchored near top-right & bottom-left corners.
    const PHI: f32 = 1.618_034;
    let tr = egui::pos2(rect.right() - 28.0, rect.top() + 18.0);
    let bl = egui::pos2(rect.left() + 24.0, rect.bottom() - 20.0);
    for (i, radius) in [84.0_f32, 84.0 * PHI, 84.0 * PHI * PHI].iter().enumerate() {
        let stroke = Stroke::new(
            if i == 0 { 1.0 } else { 0.85 },
            if i == 0 { line_soft } else { line_faint },
        );
        painter.circle_stroke(tr, *radius, stroke);
        painter.circle_stroke(bl, *radius * 0.85, stroke);
    }

    // 2. Delicate harmonic wave curves sweeping across the bottom-left and top-right margins.
    let wave_points = |origin: egui::Pos2, span_x: f32, amp: f32, phase: f32| -> Vec<egui::Pos2> {
        const STEPS: usize = 36;
        (0..=STEPS)
            .map(|i| {
                let t = i as f32 / STEPS as f32;
                let x = origin.x + t * span_x;
                let y = origin.y + (t * std::f32::consts::TAU + phase).sin() * amp;
                egui::pos2(x, y)
            })
            .collect()
    };
    let top_wave_origin = egui::pos2(rect.right() - 360.0, rect.top() + 34.0);
    painter.add(egui::Shape::line(
        wave_points(top_wave_origin, 360.0, 14.0, 0.0),
        Stroke::new(1.0, line_faint),
    ));
    painter.add(egui::Shape::line(
        wave_points(top_wave_origin + egui::vec2(0.0, 9.0), 360.0, 14.0, 0.7),
        Stroke::new(0.9, line_soft),
    ));
    let bot_wave_origin = egui::pos2(rect.left(), rect.bottom() - 48.0);
    painter.add(egui::Shape::line(
        wave_points(bot_wave_origin, 320.0, 16.0, 0.4),
        Stroke::new(1.0, line_faint),
    ));
    painter.add(egui::Shape::line(
        wave_points(bot_wave_origin + egui::vec2(0.0, 10.0), 320.0, 16.0, 1.1),
        Stroke::new(0.9, line_soft),
    ));

    // 3. Minimal architectural dot-grid matrices (5x3) in top margin & lower-left sidebar margin.
    let draw_dot_grid = |origin: egui::Pos2, cols: usize, rows: usize, step: f32| {
        for c in 0..cols {
            for r in 0..rows {
                let pos = origin + egui::vec2(c as f32 * step, r as f32 * step);
                painter.circle_filled(pos, 1.35, dot_col);
            }
        }
    };
    draw_dot_grid(
        egui::pos2(
            (rect.center().x + 120.0).min(rect.right() - 260.0),
            rect.top() + 18.0,
        ),
        5,
        3,
        14.0,
    );
    draw_dot_grid(
        egui::pos2(
            rect.left() + 30.0,
            (rect.bottom() - 150.0).max(rect.top() + 260.0),
        ),
        5,
        3,
        14.0,
    );

    // 4. Tiny geometric crosshair ticks at the top-right and bottom-left golden-section marks.
    let draw_cross = |center: egui::Pos2, half: f32| {
        let s = Stroke::new(1.0, dot_col);
        painter.hline((center.x - half)..=(center.x + half), center.y, s);
        painter.vline(center.x, (center.y - half)..=(center.y + half), s);
    };
    draw_cross(egui::pos2(rect.right() - 14.0, rect.top() + 14.0), 4.5);
    draw_cross(egui::pos2(rect.left() + 14.0, rect.bottom() - 14.0), 4.5);
}
