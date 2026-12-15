mod paint;
use super::menu::Command;
use crate::theme;
use eframe::egui::Color32;
pub(super) use paint::{Icon, Renderer};

// Monochrome Nocturnal Slate-Indigo surface ladder + single #4F8FF7 accent.
pub const VR_PANEL: Color32 = theme::VR_PANEL; // rgba(14, 21, 40, 232)
pub const VR_RAIL: Color32 = theme::VR_RAIL; // rgba(17, 24, 45, 242)
pub const VR_CARD: Color32 = theme::VR_CARD; // rgba(28, 39, 68, 184)
pub const VR_WELL: Color32 = theme::VR_WELL; // rgba(14, 21, 40, 170)
pub const VR_ACTIVE: Color32 = Color32::from_rgba_premultiplied(39, 53, 88, 225); // rgba(42, 57, 94, 225)
pub const VR_SECONDARY: Color32 = theme::SECONDARY_BTN; // rgba(48, 64, 104, 173)

pub const VR_ACCENT: Color32 = theme::ACCENT; // #4F8FF7
pub const VR_ACCENT_TINT: Color32 = theme::ACCENT_TINT; // rgba(79, 143, 247, 51)
pub const VR_ACCENT_TEXT: Color32 = theme::ACCENT_TEXT; // #8BB4F8
pub const VR_ACCENT_DIM: Color32 = Color32::from_rgba_premultiplied(32, 57, 99, 102);

pub const VR_SWITCH_OFF: Color32 = theme::SWITCH_OFF;
pub const VR_SWITCH_OFF_DIM: Color32 = Color32::from_rgba_premultiplied(36, 40, 46, 30);
pub const VR_SWITCH_THUMB: Color32 = theme::SWITCH_THUMB; // #F8FAFC
pub const VR_SWITCH_THUMB_DIM: Color32 = Color32::from_rgba_premultiplied(110, 114, 120, 115);

pub const VR_CTA_BG: Color32 = theme::CTA_BG; // #EEF2FF
pub const VR_CTA_FG: Color32 = theme::CTA_FG; // #090E1C
pub const VR_ROSE_BG: Color32 = theme::ROSE_BG; // Quiet Rose stop only
pub const VR_ROSE_FG: Color32 = theme::ROSE_TEXT; // #F2B8C0

pub const VR_TEXT: Color32 = theme::TEXT; // #F1F5F9
pub const VR_TEXT_SUB: Color32 = theme::TEXT_SECONDARY; // #CBD5E1
pub const VR_MUTED: Color32 = theme::MUTE; // #94A3B8
pub const VR_DISABLED: Color32 = Color32::from_rgba_premultiplied(64, 71, 82, 108);
pub const VR_SHEEN: Color32 = theme::SHEEN; // top-edge 1px glass sheen

/// Distinct harmonized speaker colors for transcript / history / live strip.
pub(super) fn speaker_color(direction: &str, speaker: &str) -> Color32 {
    if speaker.starts_with("[Chatbox]") {
        return theme::SPEAKER_CHATBOX; // #D8B4FE
    }
    if direction == "outbound" {
        return theme::SPEAKER_ME; // #5EEAD4
    }
    let palette = [
        [125, 211, 252], // 화자 1: #7DD3FC
        [253, 186, 116], // 화자 2: #FDBA74
        [134, 239, 172], // 화자 3: #86EFAC
        [249, 168, 212], // 화자 4: #F9A8D4
        [253, 224, 71],  // 화자 5: #FDE047
        [103, 232, 249], // 화자 6: #67E8F9
    ];
    let index = speaker
        .parse::<i64>()
        .map(|n| n.saturating_sub(1).max(0) as usize)
        .unwrap_or_else(|_| {
            speaker
                .chars()
                .enumerate()
                .map(|(i, ch)| (i + 1) * ch as usize)
                .sum()
        });
    let [r, g, b] = palette[index % palette.len()];
    Color32::from_rgb(r, g, b)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) w: i32,
    pub(super) h: i32,
}
impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    fn inset(self, n: i32) -> Self {
        Self::new(self.x + n, self.y + n, self.w - 2 * n, self.h - 2 * n)
    }
    fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x as f32
            && y >= self.y as f32
            && x < (self.x + self.w) as f32
            && y < (self.y + self.h) as f32
    }
    fn contains_rounded(self, x: f32, y: f32, r: i32) -> bool {
        if !self.contains(x, y) {
            return false;
        }
        let r = r.min(self.w / 2).min(self.h / 2) as f32;
        let cx = x.clamp(self.x as f32 + r, (self.x + self.w) as f32 - r);
        let cy = y.clamp(self.y as f32 + r, (self.y + self.h) as f32 - r);
        (x - cx).powi(2) + (y - cy).powi(2) <= r * r
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Align {
    Left,
    Center,
    Right,
}

#[derive(Debug, PartialEq)]
pub(super) enum Part {
    Surface {
        rect: Rect,
        radius: i32,
        fill: Color32,
        stroke: Option<Color32>,
        sheen: bool,
        command: Option<Command>,
    },
    Label(Rect, String, i32, bool, Align, Color32),
    Icon(Rect, Icon, Color32),
}

#[derive(Debug, PartialEq)]
pub struct Layout {
    pub(super) parts: Vec<Part>,
    width: i32,
    height: i32,
}
pub(super) fn r(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect::new(x, y, w, h)
}
impl Default for Layout {
    fn default() -> Self {
        Self::new(super::wrist::WIDTH, super::wrist::HEIGHT)
    }
}
impl Layout {
    pub(super) fn new(width: i32, height: i32) -> Self {
        Self {
            parts: Vec::new(),
            width,
            height,
        }
    }
    pub fn hit(&self, u: f32, v: f32) -> Option<&Command> {
        self.target(u, v).map(|(_, command)| command)
    }
    pub(super) fn target(&self, u: f32, v: f32) -> Option<(usize, &Command)> {
        self.target_pixel(u * self.width as f32, (1. - v) * self.height as f32)
    }
    pub(super) fn target_pixel(&self, x: f32, y: f32) -> Option<(usize, &Command)> {
        self.parts
            .iter()
            .enumerate()
            .rev()
            .find_map(|(index, p)| match p {
                Part::Surface {
                    rect,
                    radius,
                    command: Some(cmd),
                    ..
                } if rect.contains_rounded(x, y, *radius) => Some((index, cmd)),
                _ => None,
            })
    }
    pub(super) fn surface(
        &mut self,
        rect: Rect,
        radius: i32,
        fill: Color32,
        stroke: Option<Color32>,
        command: Option<Command>,
    ) {
        self.parts.push(Part::Surface {
            rect,
            radius,
            fill,
            stroke,
            sheen: false,
            command,
        });
    }
    pub(super) fn card(
        &mut self,
        rect: Rect,
        radius: i32,
        fill: Color32,
        command: Option<Command>,
    ) {
        self.parts.push(Part::Surface {
            rect,
            radius,
            fill,
            stroke: None,
            sheen: true,
            command,
        });
    }
    pub(super) fn fill(&mut self, b: Rect, radius: i32, c: Color32) {
        self.surface(b, radius, c, None, None);
    }
    pub(super) fn button(&mut self, b: Rect, fill: Color32, cmd: Option<Command>) {
        self.surface(b, 12, fill, None, cmd);
    }
    pub(super) fn label(&mut self, b: Rect, s: &str, px: i32, bold: bool, c: Color32) {
        self.parts
            .push(Part::Label(b, s.into(), px, bold, Align::Left, c));
    }
    pub(super) fn center(&mut self, b: Rect, s: &str, px: i32, bold: bool, c: Color32) {
        self.parts
            .push(Part::Label(b, s.into(), px, bold, Align::Center, c));
    }
    pub(super) fn right_label(&mut self, b: Rect, s: &str, px: i32, bold: bool, c: Color32) {
        self.parts
            .push(Part::Label(b, s.into(), px, bold, Align::Right, c));
    }
    pub(super) fn icon(&mut self, x: i32, y: i32, size: i32, id: Icon, c: Color32) {
        self.parts.push(Part::Icon(r(x, y, size, size), id, c));
    }
    /// Standard Apple-proportioned VR switch (`44 × 24`) using unified `#4F8FF7` ON track.
    pub(super) fn toggle(&mut self, x: i32, y: i32, on: bool, enabled: bool) {
        let track = match (on, enabled) {
            (true, true) => VR_ACCENT,
            (true, false) => VR_ACCENT_DIM,
            (false, true) => VR_SWITCH_OFF,
            (false, false) => VR_SWITCH_OFF_DIM,
        };
        let thumb = if !enabled {
            VR_SWITCH_THUMB_DIM
        } else if on {
            VR_SWITCH_THUMB
        } else {
            VR_TEXT_SUB
        };
        self.fill(r(x, y, 44, 24), 12, track);
        self.fill(r(x + if on { 23 } else { 3 }, y + 3, 18, 18), 9, thumb);
    }
    /// Compact switch (`36 × 20`) for dense Wrist Overlay rows.
    pub(super) fn toggle_sm(&mut self, x: i32, y: i32, on: bool, enabled: bool) {
        let track = match (on, enabled) {
            (true, true) => VR_ACCENT,
            (true, false) => VR_ACCENT_DIM,
            (false, true) => VR_SWITCH_OFF,
            (false, false) => VR_SWITCH_OFF_DIM,
        };
        let thumb = if !enabled {
            VR_SWITCH_THUMB_DIM
        } else if on {
            VR_SWITCH_THUMB
        } else {
            VR_TEXT_SUB
        };
        self.fill(r(x, y, 36, 20), 10, track);
        self.fill(r(x + if on { 19 } else { 3 }, y + 3, 14, 14), 7, thumb);
    }
    /// Atmospheric Blue mic level pill bar.
    pub(super) fn mic_bar(&mut self, b: Rect, ratio: f32, active: bool) {
        let rad = b.h / 2;
        self.fill(b, rad, VR_WELL);
        let clamped = if active { ratio.clamp(0., 1.) } else { 0. };
        if clamped > 0.02 {
            let fill_w = ((b.w as f32) * clamped).round().max(b.h as f32) as i32;
            self.fill(r(b.x, b.y, fill_w.min(b.w), b.h), rad, VR_ACCENT);
        }
    }
    pub(super) fn icon_button(&mut self, b: Rect, id: Icon, cmd: Option<Command>) {
        let enabled = cmd.is_some();
        self.surface(
            b,
            10,
            if enabled { VR_SECONDARY } else { VR_WELL },
            None,
            cmd,
        );
        let sz = (b.h - 16).clamp(16, 22);
        self.icon(
            b.x + (b.w - sz) / 2,
            b.y + (b.h - sz) / 2,
            sz,
            id,
            if enabled { VR_TEXT } else { VR_DISABLED },
        );
    }
}
