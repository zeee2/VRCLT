use ab_glyph::{Font as _, FontRef};
use eframe::egui::{self, *};
use std::sync::{
    LazyLock, OnceLock,
    atomic::{AtomicU8, Ordering},
};
// ── Nocturnal Slate-Indigo Surface Ladder (Zero-Outline Monochrome) ──────────
pub const CANVAS: Color32 = Color32::from_rgb(9, 14, 28); // #090E1C L0_Canvas
pub const SHELL: Color32 = Color32::from_rgba_premultiplied(16, 23, 43, 235); // unmultiplied (17, 24, 45, 235)
pub const WELL: Color32 = Color32::from_rgba_premultiplied(9, 15, 31, 163); // unmultiplied (14, 21, 40, 163)
pub const PAPER: Color32 = Color32::from_rgba_premultiplied(22, 31, 56, 173); // unmultiplied (28, 39, 68, 173)
pub const ELEVATED: Color32 = Color32::from_rgba_premultiplied(31, 43, 73, 199); // unmultiplied (36, 49, 82, 199)
pub const ACTIVE: Color32 = Color32::from_rgba_premultiplied(38, 52, 87, 217); // unmultiplied (42, 57, 94, 217)
pub const MODAL: Color32 = Color32::from_rgba_premultiplied(22, 32, 57, 245); // unmultiplied (23, 33, 58, 245)
pub const SECONDARY_BTN: Color32 = Color32::from_rgba_premultiplied(39, 52, 86, 173); // unmultiplied (48, 64, 104, 173)
pub const SECONDARY_BTN_HOVER: Color32 = Color32::from_rgba_premultiplied(53, 71, 112, 214); // unmultiplied (58, 77, 122, 214)
pub const SHEEN: Color32 = Color32::from_rgba_premultiplied(61, 61, 61, 12); // unmultiplied (255, 255, 255, 12)

// VR Monochrome Surfaces
pub const VR_PANEL: Color32 = Color32::from_rgba_premultiplied(13, 20, 38, 232); // unmultiplied (14, 21, 40, 232)
pub const VR_RAIL: Color32 = Color32::from_rgba_premultiplied(16, 23, 44, 242); // unmultiplied (17, 24, 45, 242)
pub const VR_CARD: Color32 = Color32::from_rgba_premultiplied(23, 32, 58, 184); // unmultiplied (28, 39, 68, 184)
pub const VR_WELL: Color32 = Color32::from_rgba_premultiplied(10, 16, 32, 170); // unmultiplied (14, 21, 40, 170)
pub const VR_CAPTION: Color32 = Color32::from_rgba_premultiplied(8, 13, 26, 227); // unmultiplied (9, 14, 28, 227)

// ── Single Unified Accent, Typography & Quiet Rose ───────────────────────────
pub const ACCENT: Color32 = Color32::from_rgb(79, 143, 247); // #4F8FF7
pub const ACCENT_TINT: Color32 = Color32::from_rgba_premultiplied(34, 66, 119, 51); // unmultiplied (79, 143, 247, 51)
pub const ACCENT_TEXT: Color32 = Color32::from_rgb(139, 180, 248); // #8BB4F8
pub const SWITCH_THUMB: Color32 = Color32::from_rgb(248, 250, 252); // #F8FAFC
pub const SWITCH_OFF: Color32 = Color32::from_rgba_premultiplied(72, 80, 91, 56); // unmultiplied (148, 163, 184, 56)
pub const SWITCH_OFF_HOVER: Color32 = Color32::from_rgba_premultiplied(87, 96, 109, 82); // unmultiplied (148, 163, 184, 82)
pub const CTA_BG: Color32 = Color32::from_rgb(238, 242, 255); // #EEF2FF
pub const CTA_FG: Color32 = Color32::from_rgb(9, 14, 28); // #090E1C
pub const TEXT: Color32 = Color32::from_rgb(241, 245, 249); // #F1F5F9
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(203, 213, 225); // #CBD5E1
pub const MUTE: Color32 = Color32::from_rgb(148, 163, 184); // #94A3B8
pub const ROSE_BG: Color32 = Color32::from_rgba_premultiplied(95, 46, 53, 36); // unmultiplied (232, 121, 138, 36)
pub const ROSE_BG_HOVER: Color32 = Color32::from_rgba_premultiplied(117, 58, 67, 56); // unmultiplied (232, 121, 138, 56)
pub const ROSE_TEXT: Color32 = Color32::from_rgb(242, 184, 192); // #F2B8C0

// ── Distinct Transcript / Caption Speaker Colors ─────────────────────────────
pub const SPEAKER_ME: Color32 = Color32::from_rgb(94, 234, 212); // #5EEAD4
pub const SPEAKER_CHATBOX: Color32 = Color32::from_rgb(216, 180, 254); // #D8B4FE

// ── Brand Mark Palette (assets/icon.svg) ─────────────────────────────────────
pub const MARK_BG: Color32 = Color32::from_rgb(25, 44, 61); // #192C3D
pub const MARK_IVORY: Color32 = Color32::from_rgb(245, 243, 237); // #F5F3ED
pub const MARK_BLUE: Color32 = Color32::from_rgb(140, 200, 242); // #8CC8F2

// ── Legacy Aliases (Unified Monochrome Mapping) ──────────────────────────────
pub const INK: Color32 = Color32::from_rgb(14, 21, 40);
pub static CJK: &[u8] = include_bytes!("../assets/fonts/NotoSansCJKkr-Regular.otf");
pub static PRETENDARD: &[u8] = include_bytes!("../assets/fonts/PretendardJP-Regular.otf");
pub static PRETENDARD_BOLD: &[u8] = include_bytes!("../assets/fonts/PretendardJP-Bold.otf");

// Fonts are chosen for a whole text, never character by character. Pretendard JP
// holds the 7,000 Han characters Japanese uses, so Chinese drawn through it took
// about a third of its characters from the fallback font: two typefaces inside
// one word, and regular weight inside bold headings.
const HEADING: &str = "Heading";
const PLAIN: [&str; 2] = ["Pretendard", "PretendardHeading"];
const CHINESE: [&str; 2] = ["Chinese", "ChineseHeading"];

/// The Chinese the current settings can show.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Scripts {
    /// The interface is Chinese: every label uses the Chinese fonts.
    pub chinese_ui: bool,
    /// Chinese is the interface or a translation language. Text made only of Han
    /// characters is then Chinese, and the system's Chinese font is worth loading.
    pub chinese: bool,
}
impl Scripts {
    pub fn of(cfg: &crate::config::Config, lang: crate::labels::Lang) -> Self {
        let chinese_ui = lang == crate::labels::Lang::Zh;
        let target = |path| {
            let code = cfg.s(path);
            code.starts_with("zh") || code == "yue"
        };
        Self {
            chinese_ui,
            chinese: chinese_ui
                || target("/outbound/target_language")
                || target("/inbound/target_language"),
        }
    }
}
static ACTIVE_SCRIPTS: AtomicU8 = AtomicU8::new(0);
/// The console sets the scripts from the saved settings. The caption windows and
/// the headset panels draw on other threads and follow on their next frame.
pub fn set_scripts(scripts: Scripts) {
    ACTIVE_SCRIPTS.store(
        u8::from(scripts.chinese_ui) | u8::from(scripts.chinese) << 1,
        Ordering::Relaxed,
    );
}
pub fn scripts() -> Scripts {
    let bits = ACTIVE_SCRIPTS.load(Ordering::Relaxed);
    Scripts {
        chinese_ui: bits & 1 != 0,
        chinese: bits & 2 != 0,
    }
}
/// Called every frame: does nothing until the settings change what is shown.
pub fn apply_scripts(ctx: &Context, wanted: Scripts) {
    if wanted != scripts() {
        set_scripts(wanted);
        ctx.set_fonts(fonts(wanted));
    }
}

/// The fonts that suit a text as a whole.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Face {
    /// Whatever the interface language uses.
    Interface,
    /// Pretendard JP: text with kana or Hangul in it.
    Plain,
    Chinese,
}
pub fn face(text: &str, scripts: Scripts) -> Face {
    static PRETENDARD_GLYPHS: LazyLock<FontRef<'static>> =
        LazyLock::new(|| FontRef::try_from_slice(PRETENDARD).unwrap());
    let (mut han, mut uncovered) = (false, false);
    for ch in text.chars() {
        match ch as u32 {
            // Kana or Hangul: Japanese or Korean, whatever Han characters come with it.
            0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F => return Face::Plain,
            0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7A3 => return Face::Plain,
            0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F => {
                han = true;
                uncovered |= PRETENDARD_GLYPHS.glyph_id(ch).0 == 0;
            }
            _ => {}
        }
    }
    if han && (scripts.chinese || uncovered) {
        Face::Chinese
    } else {
        Face::Interface
    }
}
/// The font family for a caption or a name, which may not be in the interface language.
pub fn family(text: &str, scripts: Scripts, bold: bool) -> FontFamily {
    match face(text, scripts) {
        Face::Chinese => FontFamily::Name(CHINESE[usize::from(bold)].into()),
        // Only a Chinese interface draws its own labels with other fonts than these.
        Face::Plain if scripts.chinese_ui => FontFamily::Name(PLAIN[usize::from(bold)].into()),
        _ if bold => FontFamily::Name(HEADING.into()),
        _ => FontFamily::Proportional,
    }
}
/// A device, language or voice name, drawn with one font throughout.
pub fn named(text: &str) -> RichText {
    RichText::new(text).family(family(text, scripts(), false))
}

/// Microsoft YaHei, which every Windows 10 and 11 has. Read on the first Chinese
/// text and kept for the life of the process.
pub struct ChineseFaces {
    pub regular: FontRef<'static>,
    pub bold: FontRef<'static>,
    data: [(&'static [u8], u32); 2],
}
pub fn chinese_faces() -> Option<&'static ChineseFaces> {
    static FACES: OnceLock<Option<ChineseFaces>> = OnceLock::new();
    FACES
        .get_or_init(|| {
            let dir = std::path::PathBuf::from(std::env::var_os("WINDIR")?).join("Fonts");
            let load = |file: &str| {
                let bytes: &'static [u8] =
                    Box::leak(std::fs::read(dir.join(file)).ok()?.into_boxed_slice());
                // The second face of each collection is the interface cut: the same
                // glyphs with a line height closer to Pretendard's.
                [1, 0].into_iter().find_map(|index| {
                    let font = FontRef::try_from_slice_and_index(bytes, index).ok()?;
                    (font.glyph_id('译').0 != 0).then_some((font, (bytes, index)))
                })
            };
            let (regular, regular_data) = load("msyh.ttc")?;
            let (bold, bold_data) = load("msyhbd.ttc")?;
            Some(ChineseFaces {
                regular,
                bold,
                data: [regular_data, bold_data],
            })
        })
        .as_ref()
}

/// Windows fonts for the scripts the bundled fonts leave out, such as Thai, Arabic,
/// Hebrew, the Indic scripts, Burmese and Amharic. A caption in one of them drew as
/// empty boxes. Read once and kept; a file this Windows lacks is skipped.
pub fn world_faces() -> &'static [(FontRef<'static>, &'static [u8])] {
    static FACES: OnceLock<Vec<(FontRef<'static>, &'static [u8])>> = OnceLock::new();
    FACES.get_or_init(|| {
        let Some(windows) = std::env::var_os("WINDIR") else {
            return Vec::new();
        };
        let dir = std::path::PathBuf::from(windows).join("Fonts");
        WORLD_FONTS
            .iter()
            .filter_map(|file| {
                let bytes: &'static [u8] =
                    Box::leak(std::fs::read(dir.join(file)).ok()?.into_boxed_slice());
                Some((FontRef::try_from_slice(bytes).ok()?, bytes))
            })
            .collect()
    })
}
/// Segoe UI (Greek, Cyrillic, Arabic, Hebrew, Armenian, Georgian, Vietnamese),
/// Leelawadee UI (Thai, Lao, Khmer), Nirmala UI (Indic scripts and Sinhala),
/// Myanmar Text and Ebrima (Ethiopic).
const WORLD_FONTS: [&str; 5] = [
    "segoeui.ttf",
    "LeelawUI.ttf",
    "Nirmala.ttc",
    "mmrtext.ttf",
    "ebrima.ttf",
];

pub fn fonts(scripts: Scripts) -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let builtin = fonts.families[&FontFamily::Proportional].clone();
    for (name, bytes) in [
        ("Pretendard", PRETENDARD),
        ("Bold", PRETENDARD_BOLD),
        ("CJK", CJK),
    ] {
        fonts
            .font_data
            .insert(name.into(), FontData::from_static(bytes).into());
    }
    let system = scripts.chinese.then(chinese_faces).flatten();
    if let Some(faces) = system {
        for (name, (bytes, index)) in ["Chinese", "ChineseBold"].into_iter().zip(faces.data) {
            let mut data = FontData::from_static(bytes);
            data.index = index;
            fonts.font_data.insert(name.into(), data.into());
        }
    }
    // Each stack ends with the built-in symbol fonts, the full CJK font and the
    // system fonts for every other script.
    let mut world = Vec::new();
    for (i, (_, bytes)) in world_faces().iter().enumerate() {
        world.push(format!("World{i}"));
        let data = FontData::from_static(bytes);
        fonts.font_data.insert(world[i].clone(), data.into());
    }
    let stack = |first: &[&str]| {
        let mut names: Vec<String> = Vec::new();
        for name in first
            .iter()
            .map(|name| name.to_string())
            .chain(builtin.iter().cloned())
            .chain(["CJK".to_owned()])
            .chain(world.iter().cloned())
        {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    };
    let plain = [stack(&["Pretendard"]), stack(&["Bold", "Pretendard"])];
    // Without the system font the bundled one draws everything, in one weight.
    let chinese = if system.is_some() {
        [
            stack(&["Chinese", "Pretendard"]),
            stack(&["ChineseBold", "Chinese", "Bold", "Pretendard"]),
        ]
    } else {
        [
            stack(&["CJK", "Pretendard"]),
            stack(&["CJK", "Bold", "Pretendard"]),
        ]
    };
    let interface = if scripts.chinese_ui { &chinese } else { &plain };
    for (family, names) in [
        (FontFamily::Proportional, &interface[0]),
        (FontFamily::Name(HEADING.into()), &interface[1]),
        (FontFamily::Name(PLAIN[0].into()), &plain[0]),
        (FontFamily::Name(PLAIN[1].into()), &plain[1]),
        (FontFamily::Name(CHINESE[0].into()), &chinese[0]),
        (FontFamily::Name(CHINESE[1].into()), &chinese[1]),
    ] {
        fonts.families.insert(family, names.clone());
    }
    fonts
}
pub fn color_lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0., 1.);
    let mix = |x: u8, y: u8| -> u8 { (x as f32 + (y as f32 - x as f32) * t).round() as u8 };
    Color32::from_rgba_premultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}
pub fn setup(ctx: &Context) {
    ctx.set_fonts(fonts(scripts()));
    ctx.set_theme(Theme::Dark);
    let mut v = Visuals::dark();
    v.panel_fill = CANVAS;
    v.window_fill = MODAL;
    v.extreme_bg_color = INK;
    v.faint_bg_color = WELL;
    v.override_text_color = Some(TEXT);
    v.hyperlink_color = ACCENT_TEXT;
    v.window_corner_radius = 16.into();
    v.menu_corner_radius = 12.into();
    v.window_stroke = Stroke::NONE;
    v.window_shadow = Shadow {
        offset: [0, 12],
        blur: 32,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(2, 6, 18, 135),
    };
    v.popup_shadow = Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(2, 6, 18, 125),
    };
    v.widgets.noninteractive.bg_fill = WELL;
    v.widgets.noninteractive.weak_bg_fill = WELL;
    v.widgets.noninteractive.bg_stroke = Stroke::NONE;
    v.widgets.noninteractive.fg_stroke = Stroke::new(1_f32, TEXT);
    v.widgets.noninteractive.corner_radius = 10.into();
    v.widgets.inactive.bg_fill = WELL;
    v.widgets.inactive.weak_bg_fill = SECONDARY_BTN;
    v.widgets.inactive.bg_stroke = Stroke::NONE;
    v.widgets.inactive.fg_stroke = Stroke::new(1_f32, TEXT_SECONDARY);
    v.widgets.inactive.corner_radius = 10.into();
    v.widgets.hovered.bg_fill = ACTIVE;
    v.widgets.hovered.weak_bg_fill = SECONDARY_BTN_HOVER;
    v.widgets.hovered.bg_stroke = Stroke::NONE;
    v.widgets.hovered.fg_stroke = Stroke::new(1_f32, TEXT);
    v.widgets.hovered.corner_radius = 10.into();
    v.widgets.active.bg_fill = ACTIVE;
    v.widgets.active.weak_bg_fill = ACTIVE;
    v.widgets.active.bg_stroke = Stroke::NONE;
    v.widgets.active.fg_stroke = Stroke::new(1_f32, TEXT);
    v.widgets.active.corner_radius = 10.into();
    v.widgets.open.bg_fill = ACTIVE;
    v.widgets.open.weak_bg_fill = ACTIVE;
    v.widgets.open.bg_stroke = Stroke::NONE;
    v.widgets.open.fg_stroke = Stroke::new(1_f32, TEXT);
    v.widgets.open.corner_radius = 10.into();
    v.selection.bg_fill = ACCENT_TINT;
    v.selection.stroke = Stroke::NONE;
    v.text_cursor.stroke = Stroke::new(1.5_f32, ACCENT_TEXT);
    ctx.all_styles_mut(|s| {
        s.visuals = v.clone();
        s.spacing.item_spacing = vec2(8., 8.);
        s.spacing.button_padding = vec2(12., 7.);
        s.spacing.interact_size.y = 32.;
        s.text_styles
            .insert(TextStyle::Body, FontId::proportional(13.5));
        s.text_styles
            .insert(TextStyle::Button, FontId::proportional(13.));
        s.text_styles
            .insert(TextStyle::Small, FontId::proportional(12.));
        s.visuals.window_corner_radius = 16.into();
    });
}
pub fn bold(s: &str, size: f32) -> RichText {
    RichText::new(s).font(FontId::new(size, FontFamily::Name("Heading".into())))
}
pub fn hint(ui: &mut Ui, s: &str) {
    ui.label(RichText::new(s).size(12.5).color(MUTE));
}
#[allow(dead_code)]
pub fn section_header(ui: &mut Ui, title: &str) {
    ui.add_space(2.);
    ui.label(bold(title, 12.5).color(MUTE));
}
#[allow(dead_code)]
pub fn card_frame() -> Frame {
    Frame::new()
        .fill(PAPER)
        .stroke(Stroke::NONE)
        .inner_margin(Margin::symmetric(14, 12))
        .corner_radius(14)
}
#[allow(dead_code)]
pub fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    card_frame().show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        add(ui);
    });
}
pub fn group_card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(PAPER)
        .stroke(Stroke::NONE)
        .inner_margin(Margin::symmetric(12, 10))
        .corner_radius(14)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add(ui);
        });
}
pub fn well_frame() -> Frame {
    Frame::new()
        .fill(WELL)
        .stroke(Stroke::NONE)
        .inner_margin(Margin::symmetric(10, 8))
        .corner_radius(10)
}
pub fn well(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    well_frame().show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        add(ui);
    });
}
pub fn badge(ui: &mut Ui, text: &str, bg: Color32, fg: Color32) {
    Frame::new()
        .fill(bg)
        .stroke(Stroke::NONE)
        .inner_margin(Margin::symmetric(8, 3))
        .corner_radius(99)
        .show(ui, |ui| {
            ui.label(bold(text, 11.5).color(fg));
        });
}
pub fn switch(ui: &mut Ui, on: bool, _tint: Color32, a11y_label: &str) -> Response {
    let enabled = ui.is_enabled();
    let (r, response) = ui.allocate_exact_size(vec2(38., 22.), Sense::click());
    let anim = ui.ctx().animate_bool_with_time(response.id, on, 0.18);
    // Smoothstep track interpolation + subtle Apple-spring ease for the thumb.
    let smooth = anim * anim * (3. - 2. * anim);
    let dim = if enabled { 1.0 } else { 0.40 };
    let off_track = if enabled && response.hovered() {
        SWITCH_OFF_HOVER
    } else {
        SWITCH_OFF
    };
    let track = color_lerp(off_track, ACCENT, smooth).gamma_multiply(dim);
    let p = ui.painter();
    let radius = r.height() * 0.5;
    p.rect_filled(r, radius, track);
    let inset = 11.;
    let thumb_x = lerp((r.left() + inset)..=(r.right() - inset), smooth);
    let thumb = pos2(thumb_x, r.center().y);
    let shadow_alpha = if enabled {
        if on { 48 } else { 32 }
    } else {
        14
    };
    p.circle_filled(
        thumb + vec2(0., 1.),
        8.5,
        Color32::from_black_alpha(shadow_alpha),
    );
    p.circle_filled(thumb, 8.5, SWITCH_THUMB.gamma_multiply(dim));
    response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, enabled, on, a11y_label));
    if response.has_focus() {
        p.rect_stroke(
            r.expand(2.),
            radius + 2.,
            Stroke::new(2_f32, ACCENT_TEXT),
            StrokeKind::Outside,
        );
    }
    response.on_hover_cursor(if enabled {
        CursorIcon::PointingHand
    } else {
        CursorIcon::NotAllowed
    })
}
pub fn segmented<T: Copy + PartialEq>(
    ui: &mut Ui,
    current: T,
    items: &[(T, &str)],
    min_width: f32,
) -> Option<T> {
    if items.is_empty() {
        return None;
    }
    let enabled = ui.is_enabled();
    let dim = if enabled { 1.0 } else { 0.40 };
    let mut picked = None;
    let n = items.len() as f32;
    let seg_w = ((min_width - 6.) / n).max(44.);
    let full_w = seg_w * n + 6.;
    let (outer, _) = ui.allocate_exact_size(vec2(full_w, 32.), Sense::hover());
    let p = ui.painter();
    p.rect_filled(outer, 10, WELL.gamma_multiply(dim));
    let active_idx = items.iter().position(|(v, _)| *v == current).unwrap_or(0);
    let anim_id = ui.id().with(("seg_pill", items.len(), items[0].1));
    let anim_idx = ui
        .ctx()
        .animate_value_with_time(anim_id, active_idx as f32, 0.16);
    let pill = Rect::from_min_size(
        pos2(outer.left() + 3. + seg_w * anim_idx, outer.top() + 3.),
        vec2(seg_w, outer.height() - 6.),
    );
    p.rect_filled(pill, 8, ACTIVE.gamma_multiply(dim));
    for (idx, (val, label)) in items.iter().enumerate() {
        let seg = Rect::from_min_size(
            pos2(outer.left() + 3. + seg_w * idx as f32, outer.top() + 3.),
            vec2(seg_w, outer.height() - 6.),
        );
        let active = *val == current;
        let resp = ui.interact(seg, ui.id().with(("seg", idx, *label)), Sense::click());
        if !active && enabled && resp.hovered() {
            p.rect_filled(seg, 8, Color32::from_rgba_unmultiplied(42, 57, 94, 96));
        }
        p.text(
            seg.center(),
            Align2::CENTER_CENTER,
            *label,
            FontId::new(12.5, family(*label, scripts(), active)),
            (if active { TEXT } else { MUTE }).gamma_multiply(dim),
        );
        resp.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, enabled, active, *label));
        if resp.has_focus() {
            p.rect_stroke(
                seg.expand(1.5),
                9,
                Stroke::new(2_f32, ACCENT_TEXT),
                StrokeKind::Outside,
            );
        }
        if resp
            .on_hover_cursor(if enabled {
                CursorIcon::PointingHand
            } else {
                CursorIcon::NotAllowed
            })
            .clicked()
            && enabled
        {
            picked = Some(*val);
        }
    }
    picked
}
pub fn setting_row(ui: &mut Ui, label: &str, add_control: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.label(named(label).size(13.5).color(TEXT));
        ui.with_layout(Layout::right_to_left(Align::Center), add_control);
    });
}
pub fn primary(ui: &mut Ui, text: &str) -> Response {
    let enabled = ui.is_enabled();
    let resp = ui.add(
        Button::new(bold(text, 13.5).color(CTA_FG))
            .fill(CTA_BG)
            .stroke(Stroke::NONE)
            .min_size(vec2(120., 36.))
            .corner_radius(10),
    );
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
}
pub fn secondary(ui: &mut Ui, text: &str) -> Response {
    let enabled = ui.is_enabled();
    let resp = ui.add(
        Button::new(bold(text, 13.).color(TEXT_SECONDARY))
            .fill(SECONDARY_BTN)
            .stroke(Stroke::NONE)
            .min_size(vec2(92., 34.))
            .corner_radius(10),
    );
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
}
pub fn secondary_danger(ui: &mut Ui, text: &str) -> Response {
    let enabled = ui.is_enabled();
    let resp = ui.add(
        Button::new(bold(text, 13.5).color(ROSE_TEXT))
            .fill(ROSE_BG)
            .stroke(Stroke::NONE)
            .min_size(vec2(120., 36.))
            .corner_radius(10),
    );
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
}
pub fn mark(p: &Painter, pos: Pos2, size: f32) {
    let s = size / 256.;
    let pt = |x: f32, y: f32| pos + vec2(x * s, y * s);
    let rect = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(pt(x, y), vec2(w * s, h * s));

    // Rounded squircle base (#192C3D) from assets/icon.svg
    p.rect_filled(rect(8., 8., 240., 240.), (56. * s).max(2.), MARK_BG);

    // Top-left ivory voice bubble (#F5F3ED)
    p.rect_filled(rect(44., 56., 108., 80.), (20. * s).max(1.5), MARK_IVORY);
    p.add(Shape::convex_polygon(
        vec![pt(68., 134.), pt(68., 158.), pt(96., 134.)],
        MARK_IVORY,
        Stroke::NONE,
    ));

    // Cutout halo behind bottom-right reply bubble (#192C3D, approximating stroke-width 12)
    p.rect_filled(rect(98., 102., 120., 92.), (26. * s).max(2.), MARK_BG);
    p.add(Shape::convex_polygon(
        vec![pt(194., 186.), pt(194., 218.), pt(154., 186.)],
        MARK_BG,
        Stroke::NONE,
    ));

    // Bottom-right blue reply bubble (#8CC8F2)
    p.rect_filled(rect(104., 108., 108., 80.), (20. * s).max(1.5), MARK_BLUE);
    p.add(Shape::convex_polygon(
        vec![pt(188., 186.), pt(188., 210.), pt(160., 186.)],
        MARK_BLUE,
        Stroke::NONE,
    ));
}
pub fn logo_lockup(ui: &mut Ui, size: f32, show_wordmark: bool) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.;
        let (r, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
        mark(ui.painter(), r.min, size);
        if show_wordmark {
            ui.label(bold("VRCLT", (size * 0.56).clamp(14., 22.)).color(TEXT));
        }
    });
}
#[allow(dead_code)]
pub fn choice(
    ui: &mut Ui,
    id: &str,
    title: &str,
    description: &str,
    tag: &str,
    selected: bool,
) -> bool {
    let w = ui.available_width();
    let h = if description.is_empty() { 46. } else { 62. };
    let (r, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    let p = ui.painter();
    p.rect_filled(
        r,
        12,
        if selected {
            ACCENT_TINT
        } else if resp.hovered() {
            ACTIVE
        } else {
            PAPER
        },
    );
    let center = pos2(r.left() + 22., r.center().y);
    if selected {
        p.circle_filled(center, 8., ACCENT);
        p.circle_filled(center, 3., SWITCH_THUMB);
    } else {
        p.circle_stroke(center, 7.5, Stroke::new(1.5_f32, MUTE));
    }
    let y = if description.is_empty() {
        r.center().y
    } else {
        r.top() + 20.
    };
    let rect = p.text(
        pos2(r.left() + 42., y),
        Align2::LEFT_CENTER,
        title,
        FontId::new(15., FontFamily::Name("Heading".into())),
        TEXT,
    );
    if !tag.is_empty() {
        p.text(
            pos2(rect.right() + 10., y),
            Align2::LEFT_CENTER,
            tag,
            FontId::proportional(12.),
            ACCENT_TEXT,
        );
    }
    if !description.is_empty() {
        p.text(
            pos2(r.left() + 42., r.top() + 42.),
            Align2::LEFT_CENTER,
            description,
            FontId::proportional(12.5),
            MUTE,
        );
    }
    resp.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, selected, id));
    if resp.has_focus() {
        p.rect_stroke(
            r.expand(2.),
            14,
            Stroke::new(2_f32, ACCENT_TEXT),
            StrokeKind::Outside,
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}
pub fn engines(
    ui: &mut Ui,
    selected: &str,
    gemini: &str,
    l: crate::labels::Lang,
) -> Option<&'static str> {
    let mut picked = None;
    ui.columns(4, |cols| {
        for (col, (id, name, model, tag)) in cols.iter_mut().zip([
            (
                "soniox",
                "Soniox",
                "Speech-to-Text + TTS",
                l.t("추천", "Top pick", "おすすめ", "推荐"),
            ),
            (
                "gemini",
                "Gemini",
                gemini,
                l.t("무료", "Free tier", "無料枠", "免费"),
            ),
            ("qwen", "Qwen", "LiveTranslate", ""),
            ("openai", "GPT", "OpenAI Realtime", ""),
        ]) {
            let active = selected == id;
            let (r, response) =
                col.allocate_exact_size(vec2(col.available_width(), 70.), Sense::click());
            let p = col.painter();
            p.rect_filled(
                r,
                12,
                if active {
                    ACCENT_TINT
                } else if response.hovered() {
                    ACTIVE
                } else {
                    PAPER
                },
            );
            let x = r.left() + 12.;
            let y = r.top() + 12.;
            p.text(
                pos2(x, y),
                Align2::LEFT_TOP,
                name,
                FontId::new(17.5, FontFamily::Name("Heading".into())),
                TEXT,
            );
            if !tag.is_empty() {
                let g = p.layout_no_wrap(
                    tag.to_owned(),
                    FontId::new(10.5, FontFamily::Name(HEADING.into())),
                    ACCENT_TEXT,
                );
                let pill = Rect::from_min_size(
                    pos2(r.right() - g.size().x - 20., y + 1.),
                    vec2(g.size().x + 10., 18.),
                );
                p.rect_filled(pill, 9., ACCENT_TINT);
                p.galley(
                    pos2(pill.left() + 5., pill.center().y - g.size().y * 0.5),
                    g,
                    ACCENT_TEXT,
                );
            }
            p.text(
                pos2(x, r.bottom() - 11.),
                Align2::LEFT_BOTTOM,
                model,
                FontId::proportional(12.),
                if active { TEXT_SECONDARY } else { MUTE },
            );
            response
                .widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, active, name));
            if response.has_focus() {
                p.rect_stroke(
                    r.expand(2.),
                    14,
                    Stroke::new(2_f32, ACCENT_TEXT),
                    StrokeKind::Outside,
                );
            }
            if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                picked = Some(id);
            }
        }
    });
    picked
}
pub fn meter(ui: &mut Ui, level: u32, _inbound: bool) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.), Sense::hover());
    let p = ui.painter();
    let track_w = (r.width() - 56.).max(40.);
    let track = Rect::from_min_size(pos2(r.left(), r.center().y - 3.), vec2(track_w, 6.));
    let db = 20. * ((level.max(1) as f32) / 32768.).log10();
    let ratio = ((db + 60.) / 60.).clamp(0., 1.);
    p.rect_filled(track, 3., WELL);
    if ratio > 0.005 {
        let fill_w = (track.width() * ratio).max(6.);
        let fill = Rect::from_min_size(track.min, vec2(fill_w, track.height()));
        let tint = if ratio > 0.94 { ROSE_TEXT } else { ACCENT };
        p.rect_filled(fill, 3., tint);
    }
    let value = if level == 0 {
        "−∞ dB".to_owned()
    } else {
        format!("{db:.0} dB")
    };
    p.text(
        pos2(r.right(), r.center().y),
        Align2::RIGHT_CENTER,
        value,
        FontId::monospace(11.),
        if level == 0 {
            MUTE
        } else if ratio > 0.94 {
            ROSE_TEXT
        } else {
            ACCENT_TEXT
        },
    );
}
#[allow(dead_code)]
pub fn device(
    ui: &mut Ui,
    id: &str,
    label: &str,
    value: &mut String,
    names: &[String],
    empty: &str,
) {
    ui.label(bold(label, 13.5));
    egui::ComboBox::from_id_salt(id)
        .width(ui.available_width().min(540.))
        .selected_text(if value.is_empty() {
            RichText::new(empty)
        } else {
            named(value)
        })
        .show_ui(ui, |ui| {
            ui.selectable_value(value, String::new(), empty);
            for n in names {
                ui.selectable_value(value, n.clone(), named(n));
            }
        });
}
pub fn resize(_ctx: &Context) {
    // Fixed non-resizable 940 × 640 window (v5 spec).
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::Config, labels::Lang};

    const CHINESE_UI: Scripts = Scripts {
        chinese_ui: true,
        chinese: true,
    };
    const CHINESE_TEXT: Scripts = Scripts {
        chinese_ui: false,
        chinese: true,
    };
    fn is_han(ch: &char) -> bool {
        matches!(*ch as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF)
    }

    #[test]
    fn scripts_outside_the_bundled_fonts_use_windows_fonts() {
        let bundled = [PRETENDARD, CJK].map(|bytes| FontRef::try_from_slice(bytes).unwrap());
        let world = world_faces();
        let installed = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap()).join("Fonts");
        for (file, sample) in [
            ("segoeui.ttf", "مرحبا שלום Привет Γειά Việt բարև გამარჯობა"),
            ("LeelawUI.ttf", "สวัสดีครับ ສະບາຍດີ សួស្តី"),
            (
                "Nirmala.ttc",
                "नमस्ते বাংলা தமிழ் తెలుగు ಕನ್ನಡ മലയാളം ગુજરાતી ਪੰਜਾਬੀ සිංහල",
            ),
            ("mmrtext.ttf", "မင်္ဂလာပါ"),
            ("ebrima.ttf", "ሰላም"),
        ] {
            // Server editions of Windows ship fewer fonts; a missing file is skipped there.
            if !installed.join(file).exists() {
                continue;
            }
            for ch in sample.chars().filter(|ch| !ch.is_whitespace()) {
                let faces = bundled.iter().chain(world.iter().map(|face| &face.0));
                assert!(
                    faces.into_iter().any(|font| font.glyph_id(ch).0 != 0),
                    "{ch} ({file})"
                );
            }
        }
        // The system fonts close every stack, so the bundled fonts keep drawing all they can.
        let stack = &fonts(Scripts::default()).families[&FontFamily::Proportional];
        let cjk = stack.iter().position(|name| name == "CJK").unwrap();
        assert_eq!(stack.len() - cjk - 1, world.len());
    }

    #[test]
    fn settings_decide_which_chinese_is_shown() {
        let mut cfg = Config::default();
        cfg.data["outbound"]["target_language"] = "ja".into();
        cfg.data["inbound"]["target_language"] = "ko".into();
        assert_eq!(Scripts::of(&cfg, Lang::Ko), Scripts::default());
        assert_eq!(Scripts::of(&cfg, Lang::Zh), CHINESE_UI);
        for code in ["zh-Hans", "zh-Hant", "yue"] {
            cfg.data["inbound"]["target_language"] = code.into();
            assert_eq!(Scripts::of(&cfg, Lang::Ja), CHINESE_TEXT, "{code}");
        }
    }

    #[test]
    fn a_text_chooses_its_fonts_as_a_whole() {
        let none = Scripts::default();
        // Pretendard JP lacks 译 and 你: one missing character moves the whole text.
        assert_eq!(face("翻译控制台", none), Face::Chinese);
        assert_eq!(face("你好", none), Face::Chinese);
        assert_eq!(face("简体中文", none), Face::Chinese);
        // Han characters Japanese shares are only Chinese when Chinese is in use.
        assert_eq!(face("日本語", none), Face::Interface);
        assert_eq!(face("好的", none), Face::Interface);
        assert_eq!(face("好的", CHINESE_TEXT), Face::Chinese);
        // Kana and Hangul settle it, whatever else the text holds.
        assert_eq!(face("設定を保存する", CHINESE_UI), Face::Plain);
        assert_eq!(face("나 (화자 1) 你好", CHINESE_UI), Face::Plain);
        assert_eq!(face("VB-CABLE 200%", CHINESE_UI), Face::Interface);

        let name = |family| match family {
            FontFamily::Name(name) => name.to_string(),
            other => format!("{other:?}"),
        };
        assert_eq!(name(family("你好", none, true)), "ChineseHeading");
        assert_eq!(name(family("你好", none, false)), "Chinese");
        // Nothing changes for Korean or Japanese text outside a Chinese interface.
        assert_eq!(name(family("안녕하세요", CHINESE_TEXT, true)), "Heading");
        assert_eq!(family("こんにちは", none, false), FontFamily::Proportional);
        assert_eq!(
            name(family("こんにちは", CHINESE_UI, true)),
            "PretendardHeading"
        );
        assert_eq!(family("Hello", CHINESE_UI, false), FontFamily::Proportional);
    }

    #[test]
    fn chinese_comes_from_one_font_in_each_weight() {
        let text = include_str!("voices/zh.txt");
        let labels = "翻译控制台设置检查清单翻译我的语音对方字幕通话应用点击穿透字幕监听我的译音";
        for scripts in [Scripts::default(), CHINESE_TEXT, CHINESE_UI] {
            let fonts = fonts(scripts);
            let mut families = vec![
                FontFamily::Name("Chinese".into()),
                FontFamily::Name("ChineseHeading".into()),
            ];
            if scripts.chinese_ui {
                families.extend([FontFamily::Proportional, FontFamily::Name("Heading".into())]);
            }
            for family in families {
                let first = &fonts.font_data[&fonts.families[&family][0]];
                let font = FontRef::try_from_slice_and_index(&first.font, first.index).unwrap();
                let missing: String = text
                    .chars()
                    .chain(labels.chars())
                    .filter(is_han)
                    .filter(|ch| font.glyph_id(*ch).0 == 0)
                    .collect();
                assert!(missing.is_empty(), "{scripts:?} {family:?} lacks {missing}");
            }
        }
        // With the system font, bold Chinese is bold: the reported headings mixed weights.
        if chinese_faces().is_some() {
            let fonts = fonts(CHINESE_UI);
            assert_eq!(fonts.families[&FontFamily::Proportional][0], "Chinese");
            assert_eq!(
                fonts.families[&FontFamily::Name("Heading".into())][..2],
                ["ChineseBold", "Chinese"]
            );
        }
    }

    #[test]
    fn other_interfaces_keep_pretendard_first() {
        for scripts in [Scripts::default(), CHINESE_TEXT] {
            let fonts = fonts(scripts);
            let plain = &fonts.families[&FontFamily::Proportional];
            let bold = &fonts.families[&FontFamily::Name("Heading".into())];
            // Only the system fonts for other scripts come after the full CJK font.
            let last_bundled = |names: &[String]| {
                let bundled = names.iter().rev().find(|n| !n.starts_with("World"));
                bundled.unwrap().clone()
            };
            assert_eq!(
                (plain[0].as_str(), last_bundled(plain).as_str()),
                ("Pretendard", "CJK")
            );
            assert_eq!(bold[..2], ["Bold", "Pretendard"]);
            assert_eq!(last_bundled(bold), "CJK");
            assert_eq!(
                plain,
                &fonts.families[&FontFamily::Name("Pretendard".into())]
            );
            // No font is listed twice, and every listed font exists.
            for names in fonts.families.values() {
                for (i, name) in names.iter().enumerate() {
                    assert!(!names[..i].contains(name), "{name} twice");
                    assert!(fonts.font_data.contains_key(name), "{name} missing");
                }
            }
        }
        // The system font is only read when Chinese is shown.
        assert!(!fonts(Scripts::default()).font_data.contains_key("Chinese"));
    }

    #[test]
    fn monochrome_tokens_and_speaker_colors_match_v5_spec() {
        assert_eq!(CANVAS, Color32::from_rgb(9, 14, 28));
        assert_eq!(SHELL, Color32::from_rgba_unmultiplied(17, 24, 45, 235));
        assert_eq!(WELL, Color32::from_rgba_unmultiplied(14, 21, 40, 163));
        assert_eq!(PAPER, Color32::from_rgba_unmultiplied(28, 39, 68, 173));
        assert_eq!(ELEVATED, Color32::from_rgba_unmultiplied(36, 49, 82, 199));
        assert_eq!(ACTIVE, Color32::from_rgba_unmultiplied(42, 57, 94, 217));
        assert_eq!(MODAL, Color32::from_rgba_unmultiplied(23, 33, 58, 245));
        assert_eq!(
            SECONDARY_BTN,
            Color32::from_rgba_unmultiplied(48, 64, 104, 173)
        );
        assert_eq!(ACCENT, Color32::from_rgb(79, 143, 247));
        assert_eq!(
            ACCENT_TINT,
            Color32::from_rgba_unmultiplied(79, 143, 247, 51)
        );
        assert_eq!(CTA_BG, Color32::from_rgb(238, 242, 255));
        assert_eq!(CTA_FG, Color32::from_rgb(9, 14, 28));
        assert_eq!(ROSE_BG, Color32::from_rgba_unmultiplied(232, 121, 138, 36));
        assert_eq!(ROSE_TEXT, Color32::from_rgb(242, 184, 192));
        assert_eq!(SPEAKER_ME, Color32::from_rgb(94, 234, 212));
        assert_eq!(SPEAKER_CHATBOX, Color32::from_rgb(216, 180, 254));
        assert_eq!(card_frame().stroke, Stroke::NONE);
        assert_eq!(well_frame().stroke, Stroke::NONE);
    }
}
