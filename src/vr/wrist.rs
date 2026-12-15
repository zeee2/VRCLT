pub(super) use super::panel_ui::Layout;
#[cfg(test)]
use super::panel_ui::Part;
use super::panel_ui::{
    Icon, VR_ACCENT, VR_ACCENT_TEXT, VR_ACCENT_TINT, VR_ACTIVE, VR_CARD, VR_CTA_BG, VR_CTA_FG,
    VR_DISABLED, VR_MUTED, VR_PANEL, VR_ROSE_BG, VR_ROSE_FG, VR_SECONDARY, VR_TEXT, VR_TEXT_SUB,
    VR_WELL, r,
};
use super::{
    View,
    menu::{Command, Menu},
};
use crate::labels::{LANGUAGES, Lang};

/// Surface A — Compact Wrist Overlay (`480 × 360 px`, default `0.14 m`).
pub const WIDTH: i32 = 480;
pub const HEIGHT: i32 = 360;

/// Unified VR Console screens (shared by In-World Popup & SteamVR Dashboard).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Live,
    History,
    Captions,
    CaptionDisplaySettings,
    ChatboxReaderSettings,
    ReviewSettings,
    Audio,
    Microphones,
    Voice { page: usize },
    Placement,
    Engines,
    Languages { inbound: bool, page: usize },
}

impl Layout {
    /// Builds the compact `480 × 360` Wrist Overlay:
    /// - Compact Header: VRCLT mark + live dot + mic bar + `시작/중지`
    /// - a. `내 말 번역`: master switch + `목소리 | 텍스트` + `챗박스 전송` & `전송 전 검수`
    /// - b. `상대방 자막`: master switch + `챗박스 번역`
    /// - c. Bottom Bar: `번역기록` | `콘솔 열기/닫기` | `검수`
    pub fn build(m: &Menu, v: &View, l: Lang) -> Self {
        let mut ui = Self::new(WIDTH, HEIGHT);
        let c = &v.cfg;
        let vrchat = c.s("/app/mode") == "vrchat";
        let out_on = c.b("/dashboard/translation_on");
        let in_on = c.b("/dashboard/subtitles_on");
        let text_mode = v.cable.text_only(c);

        // Outer borderless Nocturnal Slate-Indigo glass shell.
        ui.card(r(0, 0, WIDTH, HEIGHT), 20, VR_PANEL, None);

        // ── Compact Header (y = 12..54) ──────────────────────────────────────
        ui.icon(16, 21, 24, Icon::Brand, VR_TEXT);
        ui.label(r(46, 17, 74, 32), "VRCLT", 20, true, VR_TEXT);
        ui.fill(
            r(124, 29, 8, 8),
            4,
            if v.running { VR_ACCENT } else { VR_MUTED },
        );
        ui.mic_bar(r(140, 27, 152, 12), m.mic_level, v.running);

        let (cta_bg, cta_fg, cta_icon, cta_label) = if v.running {
            (
                VR_ROSE_BG,
                VR_ROSE_FG,
                Icon::Stop,
                l.t("중지", "Stop", "停止", "停止"),
            )
        } else {
            (
                VR_CTA_BG,
                VR_CTA_FG,
                Icon::Play,
                l.t("시작", "Start", "開始", "开始"),
            )
        };
        ui.surface(
            r(304, 15, 162, 36),
            18,
            cta_bg,
            None,
            Some(Command::Session),
        );
        ui.icon(322, 25, 16, cta_icon, cta_fg);
        ui.center(r(344, 16, 108, 34), cta_label, 18, true, cta_fg);

        // ── a. 내 말 번역 Card (y = 64..202) ─────────────────────────────────
        ui.card(r(14, 64, 452, 138), 16, VR_CARD, None);
        ui.surface(
            r(20, 70, 440, 36),
            10,
            VR_CARD,
            None,
            Some(Command::Lane(0)),
        );
        ui.label(
            r(28, 72, 352, 32),
            l.t("내 말 번역", "My voice", "自分の声を翻訳", "我的语音"),
            18,
            true,
            VR_TEXT,
        );
        ui.toggle_sm(414, 78, out_on, true);

        // i. 목소리 | 텍스트 segmented toggle (disabled when !VRChat or 내 말 번역 OFF).
        let mode_enabled = vrchat && out_on;
        ui.fill(r(24, 112, 432, 36), 10, VR_WELL);
        for (x, is_text, icon, label) in [
            (
                27,
                false,
                Icon::Voice,
                l.t("목소리", "Voice", "音声", "语音"),
            ),
            (
                242,
                true,
                Icon::Text,
                l.t("텍스트", "Text", "テキスト", "文本"),
            ),
        ] {
            let selected = is_text == text_mode;
            let fill = if selected {
                if mode_enabled { VR_ACTIVE } else { VR_CARD }
            } else {
                VR_WELL
            };
            let fg = if !mode_enabled {
                VR_DISABLED
            } else if selected {
                VR_TEXT
            } else {
                VR_MUTED
            };
            ui.surface(
                r(x, 115, 211, 30),
                8,
                fill,
                None,
                mode_enabled.then_some(Command::TextOnly(is_text)),
            );
            ui.icon(x + 13, 122, 16, icon, fg);
            ui.center(r(x + 33, 116, 168, 28), label, 16, selected, fg);
        }

        // ii. 챗박스 전송 & 전송 전 검수 (single-line, zero "텍스트 모드 활성", disabled-gated).
        let osc_locked = vrchat && out_on && text_mode;
        let osc_on = osc_locked || c.b("/outbound/chatbox");
        let osc_enabled = vrchat && out_on && !osc_locked;
        ui.surface(
            r(24, 156, 211, 36),
            10,
            VR_WELL,
            None,
            osc_enabled.then_some(Command::ToggleChatbox),
        );
        ui.label(
            r(34, 158, 152, 32),
            l.t("챗박스 전송", "Chatbox", "チャット送信", "聊天框发送"),
            15,
            true,
            if osc_enabled {
                VR_TEXT_SUB
            } else {
                VR_DISABLED
            },
        );
        ui.toggle_sm(191, 164, osc_on, osc_enabled);

        let review_enabled = vrchat && out_on && osc_on;
        let review_on = c.b("/review/enabled");
        ui.surface(
            r(245, 156, 211, 36),
            10,
            VR_WELL,
            None,
            review_enabled.then_some(Command::ToggleReview),
        );
        ui.label(
            r(255, 158, 152, 32),
            l.t("전송 전 검수", "Review", "送信前確認", "发送前审核"),
            15,
            true,
            if review_enabled {
                VR_TEXT_SUB
            } else {
                VR_DISABLED
            },
        );
        ui.toggle_sm(412, 164, review_on, review_enabled);

        // ── b. 상대방 자막 Card (y = 212..298) ───────────────────────────────
        ui.card(r(14, 212, 452, 86), 16, VR_CARD, None);
        ui.surface(
            r(20, 217, 440, 36),
            10,
            VR_CARD,
            None,
            Some(Command::Lane(1)),
        );
        ui.label(
            r(28, 219, 352, 32),
            l.t("상대방 자막", "Captions", "相手の字幕", "对方字幕"),
            18,
            true,
            VR_TEXT,
        );
        ui.toggle_sm(414, 225, in_on, true);

        // i. 챗박스 번역 switch (disabled if !VRChat or 상대방 자막 OFF).
        let cb_enabled = vrchat && in_on;
        let cb_on = c.b("/chatbox_reader/enabled");
        ui.surface(
            r(24, 256, 432, 34),
            10,
            VR_WELL,
            None,
            cb_enabled.then_some(Command::ToggleChatboxReader),
        );
        ui.label(
            r(34, 258, 364, 30),
            l.t(
                "챗박스 번역",
                "Chatbox translate",
                "チャットボックス翻訳",
                "聊天框翻译",
            ),
            16,
            true,
            if cb_enabled { VR_TEXT_SUB } else { VR_DISABLED },
        );
        ui.toggle_sm(412, 263, cb_on, cb_enabled);

        // ── c. Bottom Bar — 3 Buttons (y = 308..346) ─────────────────────────
        // 1) 번역기록 -> opens VR Console Popup on History
        ui.surface(
            r(14, 308, 136, 38),
            12,
            VR_SECONDARY,
            None,
            Some(Command::OpenConsoleAt(Screen::History)),
        );
        ui.icon(26, 319, 16, Icon::History, VR_TEXT_SUB);
        ui.center(
            r(46, 310, 96, 34),
            l.t("번역기록", "History", "履歴", "记录"),
            16,
            true,
            VR_TEXT,
        );

        // 2) 콘솔 열기 / 콘솔 닫기 -> toggles menu.console_open
        let (console_bg, console_icon_fg, console_fg, console_label) = if m.console_open {
            (
                VR_ACTIVE,
                VR_ACCENT_TEXT,
                VR_TEXT,
                l.t("콘솔 닫기", "Close", "閉じる", "关闭控制台"),
            )
        } else {
            (
                VR_CTA_BG,
                VR_CTA_FG,
                VR_CTA_FG,
                l.t("콘솔 열기", "Console", "コンソール", "打开控制台"),
            )
        };
        ui.surface(
            r(160, 308, 160, 38),
            12,
            console_bg,
            None,
            Some(Command::ToggleConsole),
        );
        ui.icon(174, 319, 16, Icon::Console, console_icon_fg);
        ui.center(r(194, 310, 118, 34), console_label, 16, true, console_fg);

        // 3) 검수 -> opens pending review or ReviewSettings in VR Console Popup
        let pending_review = v.review.as_ref().and_then(|r| r.snapshot()).is_some();
        ui.surface(
            r(330, 308, 136, 38),
            12,
            if pending_review {
                VR_ACCENT_TINT
            } else {
                VR_SECONDARY
            },
            None,
            Some(Command::OpenReview),
        );
        if pending_review {
            ui.fill(r(342, 323, 8, 8), 4, VR_ACCENT);
            ui.icon(354, 319, 16, Icon::Review, VR_ACCENT_TEXT);
            ui.center(
                r(374, 310, 84, 34),
                l.t("검수 · 1", "Review 1", "確認 1", "审核 1"),
                15,
                true,
                VR_TEXT,
            );
        } else {
            ui.icon(346, 319, 16, Icon::Review, VR_TEXT_SUB);
            ui.center(
                r(366, 310, 90, 34),
                l.t("검수", "Review", "確認", "审核"),
                16,
                true,
                VR_TEXT,
            );
        }

        ui
    }
}

pub(super) fn available(view: &View, inbound: bool) -> Vec<&str> {
    let c = &view.cfg;
    let engine = c.engine(inbound);
    let favorites = c
        .data
        .pointer(if inbound {
            "/inbound/languages"
        } else {
            "/control/languages"
        })
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|s| s.as_str());
    let current = c.s(if inbound {
        "/inbound/target_language"
    } else {
        "/outbound/target_language"
    });
    let mut result = Vec::new();
    for code in favorites
        .chain(["ko", "en", "ja", "zh-Hans", "zh-Hant", current])
        .chain(LANGUAGES.iter().map(|l| l.0))
    {
        if !code.is_empty()
            && !result.contains(&code)
            && crate::provider::supports_target(engine, code)
        {
            result.push(code);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::Config, osc::Action};
    use std::sync::Arc;

    fn view() -> View {
        View {
            cable: crate::setup::Cable::Ready,
            cfg: Config::default(),
            routes: [None, None],
            outputs: vec![],
            running: true,
            history: Arc::new(crate::history::TranslationHistory::open(
                std::env::temp_dir().join("vrclt-test-wrist.sqlite3"),
            )),
            review: None,
        }
    }

    #[test]
    fn compact_wrist_targets_match_bounds_across_languages_and_states() {
        for lang in [Lang::Ko, Lang::En, Lang::Ja, Lang::Zh] {
            for (console_open, text_only, app_mode) in [
                (false, false, "vrchat"),
                (true, false, "vrchat"),
                (false, true, "vrchat"),
                (false, false, "discord"),
            ] {
                let mut v = view();
                v.cfg.data["app"]["mode"] = app_mode.into();
                v.cfg.data["outbound"]["text_only"] = text_only.into();
                v.cfg.data["outbound"]["chatbox"] = true.into();
                let mut menu = Menu::default();
                menu.console_open = console_open;
                let layout = Layout::build(&menu, &v, lang);
                for part in &layout.parts {
                    if let Part::Surface {
                        rect: b,
                        stroke,
                        command: Some(cmd),
                        ..
                    } = part
                    {
                        assert!(stroke.is_none(), "zero-outline rule violated on {cmd:?}");
                        let hit =
                            |x: f32, y: f32| layout.hit(x / WIDTH as f32, 1. - y / HEIGHT as f32);
                        assert_eq!(
                            hit((b.x + b.w / 2) as f32, (b.y + b.h / 2) as f32),
                            Some(cmd),
                            "center hit mismatch for {cmd:?}"
                        );
                        assert_ne!(hit(b.x as f32 + 0.1, b.y as f32 + 0.1), Some(cmd));
                        assert!(
                            b.x >= 0 && b.y >= 0 && b.x + b.w <= WIDTH && b.y + b.h <= HEIGHT,
                            "out of bounds {b:?} for {cmd:?}"
                        );
                    }
                    if let Part::Label(_, text, ..) = part {
                        assert!(
                            !text.contains("텍스트 모드 활성"),
                            "banned badge text found: {text}"
                        );
                    }
                }
                assert!(layout.hit(0.5, 0.5 / HEIGHT as f32).is_none());
            }
        }
    }

    #[test]
    fn compact_wrist_gating_and_bottom_bar_actions() {
        let mut v = view();
        v.cfg.data["outbound"]["chatbox"] = true.into();
        let mut menu = Menu::default();
        let layout = Layout::build(&menu, &v, Lang::Ko);
        let at = |lay: &Layout, x: f32, y: f32| {
            lay.hit(x / WIDTH as f32, 1. - y / HEIGHT as f32).cloned()
        };

        // Start/stop CTA sends ToggleSession.
        assert_eq!(at(&layout, 385., 33.), Some(Command::Session));
        assert!(matches!(
            menu.press(Command::Session, &v, false),
            Some(Action::ToggleSession)
        ));

        // Master switches & mode segmented toggle.
        assert_eq!(at(&layout, 200., 88.), Some(Command::Lane(0)));
        assert_eq!(at(&layout, 130., 130.), Some(Command::TextOnly(false)));
        assert_eq!(at(&layout, 350., 130.), Some(Command::TextOnly(true)));
        assert_eq!(at(&layout, 130., 174.), Some(Command::ToggleChatbox));
        assert_eq!(at(&layout, 350., 174.), Some(Command::ToggleReview));
        assert_eq!(at(&layout, 200., 235.), Some(Command::Lane(1)));
        assert_eq!(at(&layout, 200., 273.), Some(Command::ToggleChatboxReader));

        // Bottom bar 3 buttons: 번역기록 | 콘솔 열기 | 검수.
        assert_eq!(
            at(&layout, 82., 327.),
            Some(Command::OpenConsoleAt(Screen::History))
        );
        assert_eq!(at(&layout, 240., 327.), Some(Command::ToggleConsole));
        assert_eq!(at(&layout, 398., 327.), Some(Command::OpenReview));

        // Clicking 콘솔 열기 toggles menu.console_open.
        menu.press(Command::ToggleConsole, &v, false);
        assert!(menu.console_open);
        menu.press(Command::ToggleConsole, &v, false);
        assert!(!menu.console_open);

        // Clicking 번역기록 opens popup on History.
        menu.press(Command::OpenConsoleAt(Screen::History), &v, false);
        assert!(menu.console_open);
        assert_eq!(menu.screen, Screen::History);

        // Clicking 검수 opens ReviewSettings.
        menu.console_open = false;
        menu.press(Command::OpenReview, &v, false);
        assert!(menu.console_open);
        assert_eq!(menu.screen, Screen::ReviewSettings);

        // Text mode locks OSC switch disabled while keeping Review enabled.
        v.cfg.data["outbound"]["text_only"] = true.into();
        let text_layout = Layout::build(&menu, &v, Lang::Ko);
        assert!(at(&text_layout, 130., 174.).is_none());
        assert_eq!(at(&text_layout, 350., 174.), Some(Command::ToggleReview));

        // Non-VRChat disables mode, OSC, Review, and Chatbox translate.
        v.cfg.data["app"]["mode"] = "discord".into();
        let discord_layout = Layout::build(&menu, &v, Lang::Ko);
        assert!(at(&discord_layout, 130., 130.).is_none());
        assert!(at(&discord_layout, 130., 174.).is_none());
        assert!(at(&discord_layout, 350., 174.).is_none());
        assert!(at(&discord_layout, 200., 273.).is_none());
    }

    #[test]
    fn unified_console_routes_volume_and_paged_monitor_choices() {
        let mut v = view();
        v.outputs = (1..=6).map(|i| format!("Headset {i}")).collect();
        for popup in [false, true] {
            let mut menu = Menu::default();
            menu.press(Command::Open(Screen::Voice { page: 0 }), &v, !popup);
            let lay = super::super::dashboard::layout(&menu, &v, Lang::Ko, popup);
            let find_center = |pred: &dyn Fn(&Command) -> bool| -> Option<Command> {
                lay.parts.iter().find_map(|p| match p {
                    Part::Surface {
                        command: Some(cmd), ..
                    } if pred(cmd) => Some(cmd.clone()),
                    _ => None,
                })
            };
            let minus = find_center(&|c| *c == Command::Volume(-10)).unwrap();
            assert!(matches!(
                menu.press(minus, &v, !popup),
                Some(Action::VoiceVolume(-10))
            ));
            let plus = find_center(&|c| *c == Command::Volume(10)).unwrap();
            assert!(matches!(
                menu.press(plus, &v, !popup),
                Some(Action::VoiceVolume(10))
            ));
            let next = find_center(&|c| *c == Command::Open(Screen::Voice { page: 1 })).unwrap();
            menu.press(next, &v, !popup);
            assert_eq!(menu.screen, Screen::Voice { page: 1 });
            let lay2 = super::super::dashboard::layout(&menu, &v, Lang::Ko, popup);
            let pick = lay2
                .parts
                .iter()
                .find_map(|p| match p {
                    Part::Surface {
                        command: Some(Command::Monitor(n)),
                        ..
                    } if n == "Headset 4" => Some(Command::Monitor(n.clone())),
                    _ => None,
                })
                .unwrap();
            assert!(matches!(
                menu.press(pick, &v, !popup),
                Some(Action::VoiceMonitor(n)) if n == "Headset 4"
            ));
        }
    }
}
