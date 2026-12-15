use super::{
    View,
    menu::{Command, Menu, MicStatus},
    panel_ui::{
        Icon, Layout, VR_ACCENT, VR_ACCENT_TEXT, VR_ACCENT_TINT, VR_ACTIVE, VR_CARD, VR_CTA_BG,
        VR_CTA_FG, VR_DISABLED, VR_MUTED, VR_PANEL, VR_RAIL, VR_ROSE_BG, VR_ROSE_FG, VR_SECONDARY,
        VR_TEXT, VR_TEXT_SUB, VR_WELL, r, speaker_color,
    },
    placement::Panel,
    wrist::{Screen, available},
};
use crate::labels::{Lang, lang_name};

/// Surface B — Restrained Unified VR Console (`960 × 540 px`, 16:9).
/// Shared identically by In-World Popup (`vrclt.rust.console`, `0.64 m`)
/// and SteamVR Dashboard (`vrclt.rust.dashboard`, `2.40 m`).
pub const WIDTH: i32 = 960;
pub const HEIGHT: i32 = 540;
pub const WIDTH_METERS: f32 = 2.4;

const RAIL_W: i32 = 168;
const PLANE_X: i32 = 188;
const PLANE_W: i32 = 752;

pub fn configure(ov: &openvr_sys::VR_IVROverlay_FnTable, handle: u64) -> anyhow::Result<()> {
    unsafe {
        super::check(ov.SetOverlayWidthInMeters.unwrap()(handle, WIDTH_METERS))?;
        super::check(ov.SetOverlayInputMethod.unwrap()(
            handle,
            openvr_sys::VROverlayInputMethod_Mouse,
        ))?;
        super::check(ov.SetOverlayMouseScale.unwrap()(
            handle,
            &mut openvr_sys::HmdVector2_t {
                v: [WIDTH as f32, HEIGHT as f32],
            },
        ))
    }
}

pub fn filter_status(screen: Screen, v: &View, l: Lang) -> Option<&'static str> {
    if !matches!(
        screen,
        Screen::Audio | Screen::Microphones | Screen::Captions
    ) {
        return None;
    }
    use crate::audio::reuse::Status;
    for lane in v.routes.iter().flatten() {
        match &*lane.gpu_filter.lock() {
            Status::Preparing => {
                return Some(l.t("GPU 준비 중", "Preparing GPU", "GPU 準備中", "GPU 准备中"));
            }
            Status::Assisted => {
                return Some(l.t(
                    "GPU 혼잡 / CPU 보조",
                    "GPU busy / CPU assist",
                    "GPU 混雑 / CPU 補助",
                    "GPU 繁忙 / CPU 辅助",
                ));
            }
            Status::Fallback(_) => {
                return Some(l.t(
                    "CPU 필터로 전환",
                    "Using CPU fallback",
                    "CPU フィルターに切替",
                    "已切换至 CPU",
                ));
            }
            _ => {}
        }
    }
    None
}

fn lane_filter_status(inbound: bool, v: &View, l: Lang) -> Option<&'static str> {
    let lane = v.routes[usize::from(inbound)].as_ref()?;
    use crate::audio::reuse::Status;
    match &*lane.gpu_filter.lock() {
        Status::Preparing => Some(l.t("GPU 준비 중", "Preparing GPU", "GPU 準備中", "GPU 准备中")),
        Status::Assisted => Some(l.t(
            "GPU 혼잡 / CPU 보조",
            "GPU busy / CPU assist",
            "GPU 混雑 / CPU 補助",
            "GPU 繁忙 / CPU 辅助",
        )),
        Status::Fallback(_) => Some(l.t(
            "CPU 필터로 전환",
            "Using CPU fallback",
            "CPU フィルターに切替",
            "已切换至 CPU",
        )),
        _ => None,
    }
}

#[derive(Default)]
pub struct Pointer {
    pixel: Option<(f32, f32)>,
    pressed: Option<(usize, Command)>,
}
impl Pointer {
    pub fn clear(&mut self) {
        self.pixel = None;
        self.pressed = None;
    }
    pub fn moved(&mut self, x: f32, y: f32) {
        self.pixel = ((0.0..=WIDTH as f32).contains(&x) && (0.0..=HEIGHT as f32).contains(&y))
            .then_some((x, HEIGHT as f32 - y));
    }
    fn target<'a>(&self, layout: &'a Layout) -> Option<(usize, &'a Command)> {
        let (x, y) = self.pixel?;
        layout.target_pixel(x, y)
    }
    pub fn focus(&self, layout: &Layout) -> (Option<usize>, Option<usize>) {
        let hovered = self.target(layout);
        let pressed = self
            .pressed
            .as_ref()
            .and_then(|(id, cmd)| (Some((*id, cmd)) == hovered).then_some(*id));
        (hovered.map(|(id, _)| id), pressed)
    }
    pub fn down(&mut self, layout: &Layout, x: f32, y: f32) {
        self.moved(x, y);
        self.pressed = self.target(layout).map(|(i, cmd)| (i, cmd.clone()));
    }
    pub fn up(&mut self, layout: &Layout, x: f32, y: f32) -> Option<Command> {
        self.moved(x, y);
        let released = self.target(layout);
        let (id, cmd) = self.pressed.take()?;
        (released == Some((id, &cmd))).then_some(cmd)
    }
}

fn short_engine(p: &str) -> &'static str {
    match p {
        "soniox" => "Soniox",
        "gemini" => "Gemini",
        "openai" => "GPT",
        _ => "Qwen",
    }
}

fn nav_label(screen: Screen, l: Lang) -> &'static str {
    match screen {
        Screen::Live => l.t("콘솔", "Console", "コンソール", "控制台"),
        Screen::History => l.t("번역 기록", "History", "翻訳履歴", "翻译记录"),
        Screen::Captions => l.t(
            "자막 · 챗박스",
            "Captions",
            "字幕・チャット",
            "字幕与聊天框",
        ),
        Screen::Audio => l.t("오디오 · 음성", "Audio", "音声・マイク", "音频与语音"),
        Screen::Placement => l.t("패널 배치", "Placement", "パネル配置", "面板位置"),
        Screen::Engines => l.t(
            "언어 · 엔진",
            "Lang · Engine",
            "言語・エンジン",
            "语言与引擎",
        ),
        _ => "",
    }
}

fn page_title(screen: Screen, l: Lang) -> &'static str {
    match screen {
        Screen::Live => l.t("콘솔", "Console", "コンソール", "控制台"),
        Screen::History => l.t("번역 기록", "Translation history", "翻訳履歴", "翻译记录"),
        Screen::Captions => l.t(
            "자막 · 챗박스",
            "Captions & Chatbox",
            "字幕・チャットボックス",
            "字幕与聊天框",
        ),
        Screen::CaptionDisplaySettings => l.t(
            "자막 표시 설정",
            "Caption display",
            "字幕表示設定",
            "字幕显示设置",
        ),
        Screen::ChatboxReaderSettings => l.t(
            "챗박스 번역 설정",
            "Chatbox translation",
            "チャットボックス翻訳設定",
            "聊天框翻译设置",
        ),
        Screen::ReviewSettings => l.t(
            "챗박스 검수 설정",
            "Chatbox review",
            "チャットボックス確認設定",
            "聊天框审核设置",
        ),
        Screen::Audio => l.t(
            "오디오 · 음성",
            "Audio & Voice",
            "音声・マイク",
            "音频与语音",
        ),
        Screen::Microphones => l.t("마이크 선택", "Microphone", "マイク選択", "麦克风选择"),
        Screen::Voice { .. } => l.voice_output(),
        Screen::Placement => l.t("패널 배치", "Panel placement", "パネル配置", "面板位置"),
        Screen::Engines => l.t(
            "언어 · 엔진",
            "Language & Engine",
            "言語・エンジン",
            "语言与引擎",
        ),
        Screen::Languages { inbound: false, .. } => l.t(
            "내 말 번역 언어",
            "My target language",
            "自分の翻訳先言語",
            "我的目标语言",
        ),
        Screen::Languages { inbound: true, .. } => l.t(
            "상대방 자막 언어",
            "Caption language",
            "相手の字幕言語",
            "对方字幕语言",
        ),
    }
}

fn rail_active(current: Screen, tab: Screen) -> bool {
    match tab {
        Screen::Live => current == Screen::Live,
        Screen::History => current == Screen::History,
        Screen::Captions => matches!(
            current,
            Screen::Captions
                | Screen::CaptionDisplaySettings
                | Screen::ChatboxReaderSettings
                | Screen::ReviewSettings
        ),
        Screen::Audio => matches!(
            current,
            Screen::Audio | Screen::Microphones | Screen::Voice { .. }
        ),
        Screen::Placement => current == Screen::Placement,
        Screen::Engines => matches!(current, Screen::Engines | Screen::Languages { .. }),
        _ => false,
    }
}

fn mode_short(mode: &str, l: Lang) -> &'static str {
    match mode {
        "yolox_ocr" => "YOLOX+OCR",
        "ocr" => "Win OCR+LLM",
        _ => l.t("Vision LLM", "Vision LLM", "Vision LLM", "Vision LLM"),
    }
}

fn effective_review_kagi(v: &View) -> bool {
    match v.cfg.review_backend() {
        "kagi" => true,
        "llm" => false,
        _ => !v.cfg.llm_ready(),
    }
}

pub fn layout(menu: &Menu, v: &View, l: Lang, popup: bool) -> Layout {
    let mut ui = Layout::new(WIDTH, HEIGHT);
    let screen = menu.screen;

    // Outer borderless Nocturnal Slate-Indigo glass shell.
    ui.card(r(0, 0, WIDTH, HEIGHT), 20, VR_PANEL, None);

    // ── Left Navigation Rail (168 × 540 px) ──────────────────────────────────
    ui.fill(r(0, 0, RAIL_W, HEIGHT), 20, VR_RAIL);
    ui.fill(r(RAIL_W - 20, 0, 20, HEIGHT), 0, VR_RAIL);
    ui.icon(18, 20, 24, Icon::Brand, VR_TEXT);
    ui.label(r(48, 16, 84, 32), "VRCLT", 21, true, VR_TEXT);
    ui.fill(
        r(138, 28, 8, 8),
        4,
        if v.running { VR_ACCENT } else { VR_MUTED },
    );

    for (i, (dest, icon)) in [
        (Screen::Live, Icon::Talk),
        (Screen::History, Icon::History),
        (Screen::Captions, Icon::Captions),
        (Screen::Audio, Icon::Mic),
        (Screen::Placement, Icon::Placement),
        (Screen::Engines, Icon::Engine),
    ]
    .into_iter()
    .enumerate()
    {
        let top = 66 + i as i32 * 48;
        let selected = rail_active(screen, dest);
        ui.surface(
            r(12, top, 144, 44),
            10,
            if selected { VR_ACTIVE } else { VR_RAIL },
            None,
            Some(Command::Open(dest)),
        );
        ui.icon(
            24,
            top + 14,
            16,
            icon,
            if selected { VR_ACCENT_TEXT } else { VR_MUTED },
        );
        ui.label(
            r(48, top + 6, 102, 32),
            nav_label(dest, l),
            15,
            selected,
            if selected { VR_TEXT } else { VR_MUTED },
        );
    }

    // Bottom rail context pill.
    ui.fill(r(12, 466, 144, 58), 12, VR_WELL);
    let ctx_line = if popup {
        format!(
            "{} · {:.2}m",
            l.t("인월드", "Popup", "浮動", "浮窗"),
            v.cfg.n("/vr_console/width_m", 0.64)
        )
    } else {
        format!("{} · 2.40m", l.t("대시보드", "Dash", "ダッシュ", "仪表板"))
    };
    ui.label(r(22, 473, 124, 20), &ctx_line, 13, false, VR_MUTED);
    ui.label(
        r(22, 495, 124, 24),
        short_engine(v.cfg.engine(false)),
        15,
        true,
        VR_TEXT_SUB,
    );

    // ── Right Content Plane Hero Bar (y = 18..70, h = 52) ────────────────────
    if screen == Screen::Live {
        ui.fill(
            r(PLANE_X, 39, 10, 10),
            5,
            if v.running { VR_ACCENT } else { VR_MUTED },
        );
        ui.label(
            r(PLANE_X + 18, 25, 144, 38),
            if v.running {
                l.t("통역 실행 중", "Running", "通訳実行中", "翻译运行中")
            } else {
                l.t("대기 중", "Standby", "待機中", "待机中")
            },
            20,
            true,
            VR_TEXT,
        );
        let mode_pill = match v.cfg.s("/app/mode") {
            "vrchat" => {
                if v.cable.text_only(&v.cfg) {
                    l.t(
                        "VRChat · 텍스트 모드",
                        "VRChat · Text",
                        "VRChat · テキスト",
                        "VRChat · 文本",
                    )
                } else {
                    l.t(
                        "VRChat · 목소리 모드",
                        "VRChat · Voice",
                        "VRChat · 音声",
                        "VRChat · 语音",
                    )
                }
            }
            "discord" => "Discord",
            _ => l.t("사용자 지정 앱", "Custom app", "カスタム", "自定义应用"),
        };
        ui.fill(r(356, 28, 176, 32), 16, VR_CARD);
        ui.center(r(364, 29, 160, 30), mode_pill, 14, true, VR_TEXT_SUB);
    } else {
        ui.label(
            r(PLANE_X, 22, 360, 44),
            page_title(screen, l),
            24,
            true,
            VR_TEXT,
        );
    }

    let (cta_bg, cta_fg, cta_icon, cta_label) = if v.running {
        (
            VR_ROSE_BG,
            VR_ROSE_FG,
            Icon::Stop,
            l.t("통역 중지", "Stop", "通訳停止", "停止翻译"),
        )
    } else {
        (
            VR_CTA_BG,
            VR_CTA_FG,
            Icon::Play,
            l.t("통역 시작", "Start", "通訳開始", "开始翻译"),
        )
    };
    if popup {
        ui.mic_bar(r(556, 38, 144, 12), menu.mic_level, v.running);
        ui.surface(
            r(712, 26, 178, 36),
            18,
            cta_bg,
            None,
            Some(Command::Session),
        );
        ui.icon(730, 36, 16, cta_icon, cta_fg);
        ui.center(r(752, 27, 126, 34), cta_label, 16, true, cta_fg);
        ui.surface(
            r(900, 26, 36, 36),
            18,
            VR_SECONDARY,
            None,
            Some(Command::CloseConsole),
        );
        ui.icon(910, 36, 16, Icon::Close, VR_TEXT);
    } else {
        ui.mic_bar(r(592, 38, 156, 12), menu.mic_level, v.running);
        ui.surface(
            r(760, 26, 178, 36),
            18,
            cta_bg,
            None,
            Some(Command::Session),
        );
        ui.icon(778, 36, 16, cta_icon, cta_fg);
        ui.center(r(800, 27, 126, 34), cta_label, 16, true, cta_fg);
    }

    // ── Active Page Body (x = 188..940, y = 82..522) ─────────────────────────
    match screen {
        Screen::Live => draw_live(&mut ui, v, l),
        Screen::History => draw_history(&mut ui, menu, v, l),
        Screen::Captions => draw_captions_overview(&mut ui, v, l),
        Screen::CaptionDisplaySettings => draw_caption_display_sheet(&mut ui, v, l),
        Screen::ChatboxReaderSettings => draw_chatbox_reader_sheet(&mut ui, v, l),
        Screen::ReviewSettings => draw_review_sheet(&mut ui, v, l),
        Screen::Audio => draw_audio(&mut ui, v, l),
        Screen::Microphones => draw_microphones(&mut ui, menu, v, l),
        Screen::Voice { page } => draw_voice(&mut ui, v, l, page),
        Screen::Placement => draw_placement(&mut ui, menu, v, l),
        Screen::Engines => draw_engines(&mut ui, v, l),
        Screen::Languages { inbound, page } => draw_languages(&mut ui, menu, v, l, inbound, page),
    }

    ui
}

fn sub_header(ui: &mut Layout, back: Screen, title: &str, l: Lang) {
    ui.surface(
        r(PLANE_X, 82, 134, 38),
        10,
        VR_SECONDARY,
        None,
        Some(Command::Open(back)),
    );
    ui.icon(PLANE_X + 12, 93, 16, Icon::Back, VR_TEXT);
    ui.center(
        r(PLANE_X + 30, 84, 96, 34),
        l.t("돌아가기", "Back", "戻る", "返回"),
        15,
        true,
        VR_TEXT,
    );
    ui.center(r(PLANE_X + 148, 82, 466, 38), title, 18, true, VR_TEXT);
    ui.surface(
        r(PLANE_X + PLANE_W - 104, 82, 104, 38),
        10,
        VR_CTA_BG,
        None,
        Some(Command::Open(back)),
    );
    ui.center(
        r(PLANE_X + PLANE_W - 100, 84, 96, 34),
        l.t("완료", "Done", "完了", "完成"),
        16,
        true,
        VR_CTA_FG,
    );
}

fn draw_live(ui: &mut Layout, v: &View, l: Lang) {
    let c = &v.cfg;
    let vrchat = c.s("/app/mode") == "vrchat";
    let out_on = c.b("/dashboard/translation_on");
    let in_on = c.b("/dashboard/subtitles_on");
    let text_mode = v.cable.text_only(c);

    // ── Left Card: 내 말 번역 (x = 188, w = 369, y = 82..406) ────────────────
    let lx = PLANE_X;
    let cw = 369;
    ui.card(r(lx, 82, cw, 324), 16, VR_CARD, None);
    ui.surface(
        r(lx + 6, 88, cw - 12, 42),
        10,
        VR_CARD,
        None,
        Some(Command::Lane(0)),
    );
    ui.label(r(lx + 18, 91, 276, 36), l.out(), 19, true, VR_TEXT);
    ui.toggle(lx + cw - 60, 97, out_on, true);

    // 목소리 모드 | 텍스트 모드 segmented pill.
    let mode_enabled = vrchat && out_on;
    ui.fill(r(lx + 14, 136, cw - 28, 38), 10, VR_WELL);
    for (dx, is_text, icon, label) in [
        (
            17,
            false,
            Icon::Voice,
            l.t("목소리 모드", "Voice mode", "音声モード", "语音模式"),
        ),
        (
            186,
            true,
            Icon::Text,
            l.t("텍스트 모드", "Text mode", "テキストモード", "文本模式"),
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
            r(lx + dx, 139, 166, 32),
            8,
            fill,
            None,
            mode_enabled.then_some(Command::TextOnly(is_text)),
        );
        ui.icon(lx + dx + 10, 147, 16, icon, fg);
        ui.center(r(lx + dx + 28, 140, 130, 30), label, 15, selected, fg);
    }

    // Outbound target language picker.
    let out_code = c.s("/outbound/target_language");
    let out_page = available(v, false)
        .iter()
        .position(|s| *s == out_code)
        .unwrap_or(0)
        / 9;
    ui.surface(
        r(lx + 14, 182, cw - 28, 60),
        12,
        VR_WELL,
        None,
        Some(Command::Open(Screen::Languages {
            inbound: false,
            page: out_page,
        })),
    );
    ui.label(
        r(lx + 26, 188, 250, 20),
        l.t("번역할 언어", "Translate into", "翻訳先", "目标语言"),
        13,
        false,
        VR_MUTED,
    );
    ui.label(
        r(lx + 26, 208, 270, 30),
        lang_name(out_code),
        22,
        true,
        VR_TEXT,
    );
    ui.icon(lx + cw - 42, 203, 18, Icon::Chevron, VR_MUTED);

    // Nested Switch 1: 챗박스 전송 (OSC) — single-line, zero "텍스트 모드 활성".
    let osc_locked = vrchat && out_on && text_mode;
    let osc_on = osc_locked || c.b("/outbound/chatbox");
    let osc_enabled = vrchat && out_on && !osc_locked;
    ui.surface(
        r(lx + 14, 250, cw - 28, 44),
        10,
        VR_WELL,
        None,
        osc_enabled.then_some(Command::ToggleChatbox),
    );
    ui.label(
        r(lx + 26, 256, 248, 32),
        l.t(
            "챗박스 전송 (OSC)",
            "Send to Chatbox (OSC)",
            "チャット送信 (OSC)",
            "发送聊天框 (OSC)",
        ),
        15,
        true,
        if osc_enabled {
            VR_TEXT_SUB
        } else {
            VR_DISABLED
        },
    );
    ui.toggle(lx + cw - 68, 260, osc_on, osc_enabled);

    // Nested Switch 2: 전송 전 검수.
    let review_enabled = vrchat && out_on && osc_on;
    let review_on = c.b("/review/enabled");
    ui.surface(
        r(lx + 14, 302, cw - 28, 44),
        10,
        VR_WELL,
        None,
        review_enabled.then_some(Command::ToggleReview),
    );
    ui.label(
        r(lx + 26, 308, 248, 32),
        l.t(
            "전송 전 검수",
            "Pre-send review",
            "送信前確認",
            "发送前审核",
        ),
        15,
        true,
        if review_enabled {
            VR_TEXT_SUB
        } else {
            VR_DISABLED
        },
    );
    ui.toggle(lx + cw - 68, 312, review_on, review_enabled);

    // Mic shortcut row.
    let mic = c.s("/outbound/mic_device");
    let mic_name = if mic.is_empty() { l.auto_mic() } else { mic };
    ui.surface(
        r(lx + 14, 354, cw - 28, 40),
        10,
        VR_WELL,
        None,
        Some(Command::Open(Screen::Microphones)),
    );
    ui.icon(lx + 26, 366, 16, Icon::Mic, VR_MUTED);
    ui.label(r(lx + 48, 358, 266, 32), mic_name, 14, false, VR_TEXT_SUB);
    ui.icon(lx + cw - 40, 366, 16, Icon::Chevron, VR_MUTED);

    // ── Right Card: 상대방 자막 (x = 571, w = 369, y = 82..406) ──────────────
    let rx = lx + cw + 14;
    ui.card(r(rx, 82, cw, 324), 16, VR_CARD, None);
    ui.surface(
        r(rx + 6, 88, cw - 12, 42),
        10,
        VR_CARD,
        None,
        Some(Command::Lane(1)),
    );
    ui.label(r(rx + 18, 91, 276, 36), l.incoming(), 19, true, VR_TEXT);
    ui.toggle(rx + cw - 60, 97, in_on, true);

    // Inbound target language picker.
    let in_code = c.s("/inbound/target_language");
    let in_page = available(v, true)
        .iter()
        .position(|s| *s == in_code)
        .unwrap_or(0)
        / 9;
    ui.surface(
        r(rx + 14, 136, cw - 28, 60),
        12,
        VR_WELL,
        None,
        Some(Command::Open(Screen::Languages {
            inbound: true,
            page: in_page,
        })),
    );
    ui.label(
        r(rx + 26, 142, 250, 20),
        l.t("번역할 언어", "Translate into", "翻訳先", "目标语言"),
        13,
        false,
        VR_MUTED,
    );
    ui.label(
        r(rx + 26, 162, 270, 30),
        lang_name(in_code),
        22,
        true,
        VR_TEXT,
    );
    ui.icon(rx + cw - 42, 157, 18, Icon::Chevron, VR_MUTED);

    // Nested Chatbox Translate well (recessed slate-indigo, compact secondary 지금 스캔).
    let cb_enabled = vrchat && in_on;
    let cb_on = c.b("/chatbox_reader/enabled");
    let scan_enabled = cb_enabled && cb_on;
    ui.fill(r(rx + 14, 204, cw - 28, 138), 12, VR_WELL);
    ui.surface(
        r(rx + 20, 210, cw - 40, 44),
        10,
        VR_WELL,
        None,
        cb_enabled.then_some(Command::ToggleChatboxReader),
    );
    ui.label(
        r(rx + 28, 216, 240, 32),
        l.t(
            "챗박스 번역",
            "Chatbox translation",
            "チャットボックス翻訳",
            "聊天框翻译",
        ),
        16,
        true,
        if cb_enabled { VR_TEXT } else { VR_DISABLED },
    );
    ui.toggle(rx + cw - 72, 220, cb_on, cb_enabled);

    let cb_summary = format!(
        "{} · {:.1}{}",
        mode_short(c.chatbox_reader_mode(), l),
        c.chatbox_reader_interval_sec(),
        l.t("초", "s", "秒", "秒")
    );
    ui.label(
        r(rx + 28, 256, 300, 22),
        &cb_summary,
        13,
        false,
        if cb_enabled { VR_MUTED } else { VR_DISABLED },
    );

    // Compact secondary slate 지금 스캔 button.
    ui.surface(
        r(rx + 24, 288, 174, 40),
        10,
        if scan_enabled { VR_SECONDARY } else { VR_CARD },
        None,
        scan_enabled.then_some(Command::ScanChatbox),
    );
    ui.icon(
        rx + 38,
        300,
        16,
        Icon::Scan,
        if scan_enabled { VR_TEXT } else { VR_DISABLED },
    );
    ui.center(
        r(rx + 58, 290, 130, 36),
        l.t("지금 스캔", "Scan now", "今すぐスキャン", "立即扫描"),
        15,
        true,
        if scan_enabled { VR_TEXT } else { VR_DISABLED },
    );

    ui.surface(
        r(rx + 206, 288, 139, 40),
        10,
        VR_CARD,
        None,
        Some(Command::Open(Screen::ChatboxReaderSettings)),
    );
    ui.center(
        r(rx + 212, 290, 127, 36),
        l.t("세부 설정 ›", "Settings ›", "詳細設定 ›", "详细设置 ›"),
        14,
        true,
        VR_TEXT_SUB,
    );

    // Caption shortcut row.
    let lines = c.n("/overlay/lines", 3.).clamp(1., 6.) as i32;
    let src_txt = if c.b("/overlay/show_source") {
        l.t("원문 표시", "Source on", "原文表示", "显示原文")
    } else {
        l.t("번역만", "Translated only", "訳文のみ", "仅译文")
    };
    let cap_summary = format!(
        "{} {}{} · {}",
        l.t("자막", "Captions", "字幕", "字幕"),
        lines,
        l.t("줄", "L", "行", "行"),
        src_txt
    );
    ui.surface(
        r(rx + 14, 350, cw - 28, 44),
        10,
        VR_WELL,
        None,
        Some(Command::Open(Screen::CaptionDisplaySettings)),
    );
    ui.icon(rx + 26, 364, 16, Icon::Captions, VR_MUTED);
    ui.label(
        r(rx + 50, 356, 264, 32),
        &cap_summary,
        15,
        false,
        VR_TEXT_SUB,
    );
    ui.icon(rx + cw - 40, 364, 16, Icon::Chevron, VR_MUTED);

    // ── Live Last-Utterance Strip (y = 418..466, h = 48) ─────────────────────
    ui.card(
        r(PLANE_X, 418, PLANE_W, 48),
        12,
        VR_CARD,
        Some(Command::Open(Screen::History)),
    );
    let recent = v.history.recent(1);
    if let Some(last) = recent.last() {
        let sp_color = speaker_color(&last.direction, &last.speaker);
        let sp_label = format_speaker_tag(&last.direction, &last.speaker, l);
        ui.fill(r(PLANE_X + 14, 438, 8, 8), 4, sp_color);
        ui.label(r(PLANE_X + 30, 424, 118, 36), &sp_label, 14, true, sp_color);
        ui.label(
            r(PLANE_X + 152, 424, 512, 36),
            &last.translated,
            16,
            false,
            VR_TEXT,
        );
    } else {
        ui.label(
            r(PLANE_X + 18, 424, 620, 36),
            l.t(
                "최근 번역 대기 중…",
                "Waiting for recent translation…",
                "最新の翻訳を待機中…",
                "等待最近翻译…",
            ),
            15,
            false,
            VR_MUTED,
        );
    }
    ui.right_label(
        r(PLANE_X + PLANE_W - 96, 424, 80, 36),
        l.t("기록 ›", "History ›", "履歴 ›", "记录 ›"),
        14,
        true,
        VR_MUTED,
    );

    // ── Slim Slate Pending-Review Bar (y = 476..522, h = 46) ─────────────────
    let pending = v.review.as_ref().and_then(|rev| rev.snapshot());
    if let Some(prompt) = pending {
        ui.card(r(PLANE_X, 476, PLANE_W, 46), 12, VR_CARD, None);
        ui.fill(r(PLANE_X + 14, 495, 8, 8), 4, VR_ACCENT);
        ui.label(
            r(PLANE_X + 30, 481, 466, 36),
            &prompt.translated,
            15,
            true,
            VR_TEXT,
        );
        ui.surface(
            r(PLANE_X + 510, 483, 112, 32),
            10,
            VR_CTA_BG,
            None,
            Some(Command::ReviewDecision(prompt.id.clone(), true)),
        );
        ui.center(
            r(PLANE_X + 514, 484, 104, 30),
            l.t("전송", "Send", "送信", "发送"),
            15,
            true,
            VR_CTA_FG,
        );
        ui.surface(
            r(PLANE_X + 630, 483, 110, 32),
            10,
            VR_SECONDARY,
            None,
            Some(Command::ReviewDecision(prompt.id, false)),
        );
        ui.center(
            r(PLANE_X + 634, 484, 102, 30),
            l.t("건너뛰기", "Skip", "スキップ", "跳过"),
            14,
            true,
            VR_TEXT,
        );
    } else {
        let active = review_enabled && review_on;
        ui.card(
            r(PLANE_X, 476, PLANE_W, 46),
            12,
            VR_CARD,
            Some(Command::Open(Screen::ReviewSettings)),
        );
        ui.fill(
            r(PLANE_X + 14, 495, 8, 8),
            4,
            if active { VR_ACCENT } else { VR_DISABLED },
        );
        ui.label(
            r(PLANE_X + 30, 481, 560, 36),
            if active {
                l.t(
                    "전송 전 5초 검수 활성 · 대기 건수 0",
                    "Pre-send 5s review active · 0 pending",
                    "送信前5秒確認オン · 待機 0件",
                    "发送前5秒审核已启用 · 待审核 0",
                )
            } else {
                l.t(
                    "전송 전 검수 꺼짐",
                    "Pre-send review off",
                    "送信前確認オフ",
                    "发送前审核已关闭",
                )
            },
            14,
            false,
            if active { VR_TEXT_SUB } else { VR_DISABLED },
        );
        ui.right_label(
            r(PLANE_X + PLANE_W - 126, 481, 110, 36),
            l.t("검수 설정 ›", "Review ›", "確認設定 ›", "审核设置 ›"),
            14,
            true,
            if active { VR_MUTED } else { VR_DISABLED },
        );
    }
}

fn format_speaker_tag(direction: &str, speaker: &str, l: Lang) -> String {
    if speaker.starts_with("[Chatbox]") {
        return speaker.to_owned();
    }
    if direction == "outbound" {
        return l.t("내 말", "Me", "自分", "我的语音").into();
    }
    if speaker.is_empty() {
        return l.t("상대", "Other", "相手", "对方").into();
    }
    format!("{} {}", l.t("화자", "Speaker", "話者", "说话人"), speaker)
}

fn draw_history(ui: &mut Layout, m: &Menu, v: &View, l: Lang) {
    let lines = v.history.recent(200);
    let per_page = 6;
    let pages = lines.len().saturating_sub(1) / per_page + 1;
    let page = m.history_page.min(pages.saturating_sub(1));

    ui.icon_button(
        r(PLANE_X, 82, 44, 36),
        Icon::Back,
        page.checked_sub(1).map(|_| Command::HistoryPage(-1)),
    );
    ui.center(
        r(PLANE_X + 52, 82, 104, 36),
        &format!("{} / {}", page + 1, pages),
        16,
        true,
        VR_TEXT_SUB,
    );
    ui.icon_button(
        r(PLANE_X + 164, 82, 44, 36),
        Icon::Next,
        (page + 1 < pages).then_some(Command::HistoryPage(1)),
    );
    ui.right_label(
        r(PLANE_X + 460, 82, 292, 36),
        &format!(
            "{} {}",
            lines.len(),
            l.t("건 기록됨", "entries", "件の履歴", "条记录")
        ),
        14,
        false,
        VR_MUTED,
    );

    if lines.is_empty() {
        ui.card(r(PLANE_X, 130, PLANE_W, 180), 16, VR_CARD, None);
        ui.center(
            r(PLANE_X + 20, 180, PLANE_W - 40, 80),
            l.t(
                "저장된 번역 기록이 없습니다",
                "No saved translations yet",
                "保存された翻訳履歴はありません",
                "暂无保存的翻译记录",
            ),
            18,
            false,
            VR_MUTED,
        );
        return;
    }

    let start = page * per_page;
    for (i, line) in lines.iter().rev().skip(start).take(per_page).enumerate() {
        let y = 130 + i as i32 * 64;
        let sp_color = speaker_color(&line.direction, &line.speaker);
        let sp_tag = format_speaker_tag(&line.direction, &line.speaker, l);
        ui.card(r(PLANE_X, y, PLANE_W, 56), 12, VR_CARD, None);
        ui.fill(r(PLANE_X + 14, y + 14, 8, 8), 4, sp_color);
        ui.label(r(PLANE_X + 28, y + 6, 122, 24), &sp_tag, 14, true, sp_color);
        ui.label(
            r(PLANE_X + 28, y + 30, 122, 20),
            &line.clock,
            13,
            false,
            VR_MUTED,
        );
        let show_orig =
            !line.original.trim().is_empty() && line.original.trim() != line.translated.trim();
        if show_orig {
            ui.label(
                r(PLANE_X + 158, y + 6, PLANE_W - 174, 21),
                &line.original,
                13,
                false,
                VR_MUTED,
            );
            ui.label(
                r(PLANE_X + 158, y + 27, PLANE_W - 174, 25),
                &line.translated,
                16,
                true,
                VR_TEXT,
            );
        } else {
            ui.label(
                r(PLANE_X + 158, y + 12, PLANE_W - 174, 32),
                &line.translated,
                16,
                true,
                VR_TEXT,
            );
        }
    }
}

fn draw_captions_overview(ui: &mut Layout, v: &View, l: Lang) {
    let c = &v.cfg;
    let show_src = c.b("/overlay/show_source");
    let lines = c.n("/overlay/lines", 3.).clamp(1., 6.) as i32;
    let hold = c.n("/overlay/display_sec", 7.).round().clamp(3., 15.) as i32;
    let font = c.n("/overlay/font_size", 27.).round().clamp(18., 40.) as i32;

    // Row 1: HMD 원문 함께 표시 inline switch.
    ui.card(
        r(PLANE_X, 86, PLANE_W, 66),
        14,
        VR_CARD,
        Some(Command::Original),
    );
    ui.label(
        r(PLANE_X + 20, 96, 520, 26),
        l.t(
            "HMD 원문 함께 표시",
            "Show original text on HMD",
            "HMD に原文も表示",
            "在 HMD 同时显示原文",
        ),
        17,
        true,
        VR_TEXT,
    );
    ui.label(
        r(PLANE_X + 20, 122, 520, 22),
        l.t(
            "번역문 위에 원문을 작게 함께 표시합니다",
            "Displays source speech above translated captions",
            "訳文の上に原文を小さく表示します",
            "在译文上方小字显示原文",
        ),
        13,
        false,
        VR_MUTED,
    );
    ui.toggle(PLANE_X + PLANE_W - 64, 107, show_src, true);

    // Row 2: 자막 표시 설정 -> sub-sheet.
    let cap_val = format!(
        "{}{} · {}{} · {}px",
        lines,
        l.t("줄", "L", "行", "行"),
        hold,
        l.t("초", "s", "秒", "秒"),
        font
    );
    overview_nav_row(
        ui,
        164,
        l.t(
            "자막 표시 설정",
            "Caption display settings",
            "字幕表示設定",
            "字幕显示设置",
        ),
        l.t(
            "표시 줄 수, 유지 시간, 글자 크기 조정",
            "Adjust visible lines, hold time, and font size",
            "表示行数・維持時間・文字サイズを調整",
            "调整显示行数、停留时间与字号",
        ),
        &cap_val,
        Command::Open(Screen::CaptionDisplaySettings),
    );

    // Row 3: 챗박스 번역 설정 -> sub-sheet.
    let cb_on = c.b("/chatbox_reader/enabled");
    let cb_val = if cb_on {
        format!(
            "{} · {}",
            l.t("켜짐", "On", "オン", "开"),
            mode_short(c.chatbox_reader_mode(), l)
        )
    } else {
        l.t("꺼짐", "Off", "オフ", "关").into()
    };
    overview_nav_row(
        ui,
        242,
        l.t(
            "챗박스 번역 설정",
            "Chatbox translation settings",
            "チャットボックス翻訳設定",
            "聊天框翻译设置",
        ),
        l.t(
            "상대방 VRChat 챗박스 자동 감지 · 인식 방식 · OCR 언어",
            "Auto-detect other players' VRChat chatboxes & OCR language",
            "相手のチャットボックス自動検出・認識方式・OCR言語",
            "自动检测对方聊天框、识别方式与 OCR 语言",
        ),
        &cb_val,
        Command::Open(Screen::ChatboxReaderSettings),
    );

    // Row 4: 챗박스 검수 설정 -> sub-sheet.
    let rev_on = c.b("/review/enabled");
    let rev_engine = if effective_review_kagi(v) {
        "Kagi"
    } else {
        "LLM"
    };
    let rev_val = if rev_on {
        format!("{} · {rev_engine}", l.t("켜짐", "On", "オン", "开"))
    } else {
        l.t("꺼짐", "Off", "オフ", "关").into()
    };
    overview_nav_row(
        ui,
        320,
        l.t(
            "챗박스 검수 설정",
            "Chatbox review settings",
            "チャットボックス確認設定",
            "聊天框审核设置",
        ),
        l.t(
            "전송 전 5초 역번역 검수 · LLM / Kagi 선택 · OSC 옵션",
            "5s back-translation review, LLM/Kagi engine, and OSC options",
            "送信前5秒逆翻訳確認・LLM/Kagi切替・OSC設定",
            "发送前5秒回译审核、LLM/Kagi 引擎与 OSC 选项",
        ),
        &rev_val,
        Command::Open(Screen::ReviewSettings),
    );

    // Optional Row 5: Soniox 화자 ID 유지 inline switch.
    if c.engine(false) == "soniox" || c.engine(true) == "soniox" {
        let keep = c.b("/soniox/keep_speaker_context");
        ui.card(
            r(PLANE_X, 398, PLANE_W, 60),
            14,
            VR_CARD,
            Some(Command::SpeakerContext),
        );
        ui.label(
            r(PLANE_X + 20, 412, 520, 32),
            l.t(
                "화자 ID 유지 (Soniox)",
                "Keep speaker IDs (Soniox)",
                "話者 ID を維持 (Soniox)",
                "保留说话人 ID (Soniox)",
            ),
            16,
            true,
            VR_TEXT,
        );
        ui.toggle(PLANE_X + PLANE_W - 64, 416, keep, true);
    }
}

fn overview_nav_row(
    ui: &mut Layout,
    y: i32,
    title: &str,
    subtitle: &str,
    value: &str,
    cmd: Command,
) {
    ui.card(r(PLANE_X, y, PLANE_W, 66), 14, VR_CARD, Some(cmd));
    ui.label(r(PLANE_X + 20, y + 10, 450, 26), title, 17, true, VR_TEXT);
    ui.label(
        r(PLANE_X + 20, y + 36, 470, 22),
        subtitle,
        13,
        false,
        VR_MUTED,
    );
    ui.right_label(
        r(PLANE_X + 498, y + 18, 212, 30),
        value,
        15,
        true,
        VR_ACCENT_TEXT,
    );
    ui.icon(PLANE_X + PLANE_W - 34, y + 24, 18, Icon::Chevron, VR_MUTED);
}

fn stepper_row(
    ui: &mut Layout,
    y: i32,
    h: i32,
    title: &str,
    value: &str,
    minus: Option<Command>,
    plus: Option<Command>,
    enabled: bool,
) {
    ui.card(r(PLANE_X, y, PLANE_W, h), 14, VR_CARD, None);
    ui.label(
        r(PLANE_X + 20, y + (h - 30) / 2, 420, 30),
        title,
        16,
        true,
        if enabled { VR_TEXT } else { VR_DISABLED },
    );
    let btn_y = y + (h - 38) / 2;
    ui.icon_button(
        r(PLANE_X + PLANE_W - 216, btn_y, 44, 38),
        Icon::Minus,
        if enabled { minus } else { None },
    );
    ui.center(
        r(PLANE_X + PLANE_W - 166, btn_y, 100, 38),
        value,
        18,
        true,
        if enabled { VR_ACCENT_TEXT } else { VR_DISABLED },
    );
    ui.icon_button(
        r(PLANE_X + PLANE_W - 60, btn_y, 44, 38),
        Icon::Plus,
        if enabled { plus } else { None },
    );
}

fn draw_caption_display_sheet(ui: &mut Layout, v: &View, l: Lang) {
    sub_header(
        ui,
        Screen::Captions,
        l.t(
            "자막 표시 설정",
            "Caption display settings",
            "字幕表示設定",
            "字幕显示设置",
        ),
        l,
    );
    let c = &v.cfg;
    let lines = c.n("/overlay/lines", 3.).clamp(1., 6.) as i32;
    let hold = c.n("/overlay/display_sec", 7.).round().clamp(3., 15.) as i32;
    let font = c.n("/overlay/font_size", 27.).round().clamp(18., 72.) as i32;

    stepper_row(
        ui,
        132,
        64,
        l.t(
            "표시 줄 (1–6줄)",
            "Visible lines (1–6)",
            "表示行数 (1–6行)",
            "显示行数 (1–6行)",
        ),
        &format!("{lines}{}", l.t("줄", " lines", "行", "行")),
        (lines > 1).then_some(Command::CaptionLines(-1)),
        (lines < 6).then_some(Command::CaptionLines(1)),
        true,
    );
    stepper_row(
        ui,
        206,
        64,
        l.t(
            "유지 시간 (3–15초)",
            "Hold duration (3–15s)",
            "維持時間 (3–15秒)",
            "停留时间 (3–15秒)",
        ),
        &format!("{hold}{}", l.t("초", "s", "秒", "秒")),
        (hold > 3).then_some(Command::CaptionHold(-1)),
        (hold < 15).then_some(Command::CaptionHold(1)),
        true,
    );
    stepper_row(
        ui,
        280,
        64,
        l.t(
            "글자 크기 (18–40px)",
            "Font size (18–40px)",
            "文字サイズ (18–40px)",
            "字号 (18–40px)",
        ),
        &format!("{font} px"),
        (font > 18).then_some(Command::Font(-2)),
        (font < 40).then_some(Command::Font(2)),
        true,
    );

    // Live HMD Mini Preview card with distinct speaker colors.
    ui.fill(r(PLANE_X, 358, PLANE_W, 158), 14, VR_WELL);
    ui.label(
        r(PLANE_X + 18, 368, 360, 22),
        l.t(
            "HMD 자막 미리보기",
            "HMD caption preview",
            "HMD 字幕プレビュー",
            "HMD 字幕预览",
        ),
        13,
        true,
        VR_MUTED,
    );
    let show_src = c.b("/overlay/show_source");
    let sp1 = speaker_color("inbound", "1");
    let me = speaker_color("outbound", "");
    ui.label(
        r(PLANE_X + 18, 400, 96, 26),
        l.t("화자 1", "Speaker 1", "話者 1", "说话人 1"),
        15,
        true,
        sp1,
    );
    if show_src {
        ui.label(
            r(PLANE_X + 122, 396, 610, 18),
            "こんにちは、今日はいい天気ですね。",
            13,
            false,
            VR_MUTED,
        );
        ui.label(
            r(PLANE_X + 122, 414, 610, 26),
            l.t(
                "안녕하세요, 오늘 날씨가 좋네요.",
                "Hello, the weather is nice today.",
                "こんにちは、いい天気ですね。",
                "你好，今天天气真好。",
            ),
            16,
            true,
            VR_TEXT,
        );
    } else {
        ui.label(
            r(PLANE_X + 122, 400, 610, 26),
            l.t(
                "안녕하세요, 오늘 날씨가 좋네요.",
                "Hello, the weather is nice today.",
                "こんにちは、いい天気ですね。",
                "你好，今天天气真好。",
            ),
            16,
            true,
            VR_TEXT,
        );
    }
    if lines >= 2 {
        ui.label(
            r(PLANE_X + 18, 460, 96, 26),
            l.t("내 말", "Me", "自分", "我"),
            15,
            true,
            me,
        );
        ui.label(
            r(PLANE_X + 122, 460, 610, 26),
            l.t(
                "네, 정말 포근하네요!",
                "Yes, it feels really warm!",
                "はい、とても暖かいですね！",
                "是的，真的很暖和！",
            ),
            16,
            true,
            VR_TEXT,
        );
    }
}

fn draw_chatbox_reader_sheet(ui: &mut Layout, v: &View, l: Lang) {
    sub_header(
        ui,
        Screen::Captions,
        l.t(
            "챗박스 번역 설정",
            "Chatbox translation settings",
            "チャットボックス翻訳設定",
            "聊天框翻译设置",
        ),
        l,
    );
    let c = &v.cfg;
    let vrchat = c.s("/app/mode") == "vrchat";
    let in_on = c.b("/dashboard/subtitles_on");
    let can_toggle = vrchat && in_on;
    let master_on = c.b("/chatbox_reader/enabled");
    let active = can_toggle && master_on;
    let mode = c.chatbox_reader_mode();

    // Row 1: Master switch.
    ui.card(
        r(PLANE_X, 132, PLANE_W, 56),
        14,
        VR_CARD,
        can_toggle.then_some(Command::ToggleChatboxReader),
    );
    ui.label(
        r(PLANE_X + 20, 144, 540, 32),
        l.t(
            "상대 챗박스 자동 감지",
            "Auto-detect other players' chatboxes",
            "相手のチャットボックス自動検出",
            "自动检测对方聊天框",
        ),
        16,
        true,
        if can_toggle { VR_TEXT } else { VR_DISABLED },
    );
    ui.toggle(PLANE_X + PLANE_W - 64, 148, master_on, can_toggle);

    // Row 2: Recognition mode 3-way segmented.
    ui.card(r(PLANE_X, 198, PLANE_W, 68), 14, VR_CARD, None);
    ui.label(
        r(PLANE_X + 20, 217, 170, 30),
        l.t("인식 방식", "Engine mode", "認識方式", "识别方式"),
        16,
        true,
        if active { VR_TEXT } else { VR_DISABLED },
    );
    ui.fill(r(PLANE_X + 196, 211, 540, 42), 10, VR_WELL);
    for (i, (id, label)) in [
        ("yolox_ocr", "YOLOX+OCR"),
        ("vision", "Vision LLM"),
        ("ocr", "Win OCR+LLM"),
    ]
    .into_iter()
    .enumerate()
    {
        let selected = mode == id;
        let sx = PLANE_X + 200 + i as i32 * 178;
        ui.surface(
            r(sx, 215, 174, 34),
            8,
            if selected {
                if active { VR_ACTIVE } else { VR_CARD }
            } else {
                VR_WELL
            },
            None,
            active.then_some(Command::ChatboxMode(id)),
        );
        ui.center(
            r(sx + 4, 217, 166, 30),
            label,
            14,
            selected,
            if !active {
                VR_DISABLED
            } else if selected {
                VR_TEXT
            } else {
                VR_MUTED
            },
        );
    }

    // Row 3: Interval stepper (1.0 - 10.0s).
    let interval = c.chatbox_reader_interval_sec();
    stepper_row(
        ui,
        276,
        58,
        l.t(
            "감시 주기 (1.0–10.0초)",
            "Scan interval (1.0–10.0s)",
            "監視間隔 (1.0–10.0秒)",
            "扫描间隔 (1.0–10.0秒)",
        ),
        &format!("{interval:.1}{}", l.t("초", "s", "秒", "秒")),
        (interval > 1.05).then_some(Command::ChatboxInterval(-5)),
        (interval < 9.95).then_some(Command::ChatboxInterval(5)),
        active,
    );

    // Row 4: Strictly 2-option OCR language (자동 | 설정된 언어), gated in Vision LLM.
    let ocr_enabled = active && mode != "vision";
    let ocr_lang = c.s("/chatbox_reader/ocr_language");
    let is_configured = ocr_lang == "configured";
    ui.card(r(PLANE_X, 344, PLANE_W, 74), 14, VR_CARD, None);
    ui.label(
        r(PLANE_X + 20, 355, 290, 26),
        l.t("OCR 언어", "OCR language", "OCR 言語", "OCR 语言"),
        16,
        true,
        if ocr_enabled { VR_TEXT } else { VR_DISABLED },
    );
    let helper = if mode == "vision" {
        l.t(
            "Vision LLM 자체 인식",
            "Auto-detected by Vision LLM",
            "Vision LLM 自動認識",
            "Vision LLM 自动识别",
        )
        .into()
    } else if is_configured {
        format!(
            "{} ({})",
            l.t(
                "상대 언어 적용",
                "Counterpart lang",
                "相手言語適用",
                "应用对方语言"
            ),
            lang_name(c.s("/outbound/target_language"))
        )
    } else {
        l.t(
            "Windows 다국어 자동",
            "Windows multi-lang auto",
            "Windows 多言語自動",
            "Windows 多语言自动",
        )
        .into()
    };
    ui.label(
        r(PLANE_X + 20, 383, 320, 22),
        &helper,
        13,
        false,
        if ocr_enabled { VR_MUTED } else { VR_DISABLED },
    );
    ui.fill(r(PLANE_X + 360, 360, 376, 42), 10, VR_WELL);
    for (i, (val, label)) in [
        ("auto", l.t("자동", "Auto", "自動", "自动")),
        (
            "configured",
            l.t("설정된 언어", "Configured", "設定言語", "已设语言"),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let selected = (val == "configured") == is_configured;
        let sx = PLANE_X + 364 + i as i32 * 185;
        ui.surface(
            r(sx, 364, 182, 34),
            8,
            if selected {
                if ocr_enabled { VR_ACTIVE } else { VR_CARD }
            } else {
                VR_WELL
            },
            None,
            ocr_enabled.then_some(Command::ChatboxOcrLang(val)),
        );
        ui.center(
            r(sx + 6, 366, 170, 30),
            label,
            15,
            selected,
            if !ocr_enabled {
                VR_DISABLED
            } else if selected {
                VR_TEXT
            } else {
                VR_MUTED
            },
        );
    }

    // Row 5: Compact secondary 지금 챗박스 스캔 pill.
    ui.surface(
        r(PLANE_X, 432, 240, 44),
        12,
        if active { VR_SECONDARY } else { VR_CARD },
        None,
        active.then_some(Command::ScanChatbox),
    );
    ui.icon(
        PLANE_X + 18,
        446,
        16,
        Icon::Scan,
        if active { VR_TEXT } else { VR_DISABLED },
    );
    ui.center(
        r(PLANE_X + 40, 436, 186, 36),
        l.t(
            "지금 챗박스 스캔",
            "Scan chatbox now",
            "今すぐスキャン",
            "立即扫描聊天框",
        ),
        15,
        true,
        if active { VR_TEXT } else { VR_DISABLED },
    );
}

fn draw_review_sheet(ui: &mut Layout, v: &View, l: Lang) {
    sub_header(
        ui,
        Screen::Captions,
        l.t(
            "챗박스 검수 설정",
            "Chatbox review settings",
            "チャットボックス確認設定",
            "聊天框审核设置",
        ),
        l,
    );
    let c = &v.cfg;
    let vrchat = c.s("/app/mode") == "vrchat";
    let out_on = c.b("/dashboard/translation_on");
    let osc_on = (vrchat && out_on && v.cable.text_only(c)) || c.b("/outbound/chatbox");
    let can_review = vrchat && out_on && osc_on;
    let rev_on = c.b("/review/enabled");
    let active = can_review && rev_on;
    let is_kagi = effective_review_kagi(v);

    // Row 1: Master switch.
    ui.card(
        r(PLANE_X, 130, PLANE_W, 52),
        14,
        VR_CARD,
        can_review.then_some(Command::ToggleReview),
    );
    ui.label(
        r(PLANE_X + 20, 141, 540, 30),
        l.t(
            "전송 전 5초 검수",
            "5-second pre-send review",
            "送信前5秒確認",
            "发送前5秒审核",
        ),
        16,
        true,
        if can_review { VR_TEXT } else { VR_DISABLED },
    );
    ui.toggle(PLANE_X + PLANE_W - 64, 144, rev_on, can_review);

    // Row 2: LLM vs Kagi 2-way backend selector.
    ui.card(r(PLANE_X, 190, PLANE_W, 60), 14, VR_CARD, None);
    ui.label(
        r(PLANE_X + 20, 205, 250, 30),
        l.t(
            "검수 역번역 엔진",
            "Review engine",
            "確認逆翻訳エンジン",
            "审核回译引擎",
        ),
        16,
        true,
        if active { VR_TEXT } else { VR_DISABLED },
    );
    ui.fill(r(PLANE_X + 320, 200, 416, 40), 10, VR_WELL);
    for (i, (id, label)) in [
        (
            "llm",
            l.t(
                "LLM 자체 검수",
                "LLM Self-Review",
                "LLM 自己確認",
                "LLM 自检",
            ),
        ),
        (
            "kagi",
            l.t(
                "Kagi 역번역",
                "Kagi Back-Translate",
                "Kagi 逆翻訳",
                "Kagi 回译",
            ),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let selected = (id == "kagi") == is_kagi;
        let sx = PLANE_X + 324 + i as i32 * 205;
        ui.surface(
            r(sx, 204, 202, 32),
            8,
            if selected {
                if active { VR_ACTIVE } else { VR_CARD }
            } else {
                VR_WELL
            },
            None,
            active.then_some(Command::ReviewBackend(id)),
        );
        ui.center(
            r(sx + 6, 205, 190, 30),
            label,
            14,
            selected,
            if !active {
                VR_DISABLED
            } else if selected {
                VR_TEXT
            } else {
                VR_MUTED
            },
        );
    }

    // Row 3: Auto-send if OK (disabled in Kagi mode).
    let auto_enabled = active && !is_kagi;
    let auto_on = c.b("/review/auto_send_if_ok");
    ui.card(
        r(PLANE_X, 258, PLANE_W, 54),
        14,
        VR_CARD,
        auto_enabled.then_some(Command::ToggleReviewAutoSend),
    );
    ui.label(
        r(PLANE_X + 20, 266, 480, 24),
        l.t(
            "AI 검수 통과 시 자동 전송",
            "Auto-send when LLM review passes",
            "AI 確認通過時に自動送信",
            "AI 审核通过时自动发送",
        ),
        15,
        true,
        if auto_enabled { VR_TEXT } else { VR_DISABLED },
    );
    if is_kagi {
        ui.label(
            r(PLANE_X + 20, 290, 480, 18),
            l.t(
                "LLM 검수 전용",
                "LLM review only",
                "LLM 確認専用",
                "仅限 LLM 审核",
            ),
            12,
            false,
            VR_DISABLED,
        );
    }
    ui.toggle(PLANE_X + PLANE_W - 64, 273, auto_on, auto_enabled);

    // Row 4: OSC streaming & OSC show source (2 side-by-side monochrome cards).
    let half_w = (PLANE_W - 12) / 2;
    let osc_stream = c.b("/osc/stream_sentences");
    ui.card(
        r(PLANE_X, 320, half_w, 52),
        14,
        VR_CARD,
        can_review.then_some(Command::ToggleOscStreaming),
    );
    ui.label(
        r(PLANE_X + 18, 331, half_w - 86, 30),
        l.t(
            "OSC 문장 스트리밍",
            "OSC streaming",
            "OSC ストリーミング",
            "OSC 逐句流式发送",
        ),
        15,
        true,
        if can_review { VR_TEXT } else { VR_DISABLED },
    );
    ui.toggle(PLANE_X + half_w - 58, 334, osc_stream, can_review);

    let osc_src = c.b("/osc/show_source");
    let rx = PLANE_X + half_w + 12;
    ui.card(
        r(rx, 320, half_w, 52),
        14,
        VR_CARD,
        can_review.then_some(Command::ToggleOscShowSource),
    );
    ui.label(
        r(rx + 18, 331, half_w - 86, 30),
        l.t(
            "챗박스 원문 병기",
            "Include original",
            "チャット原文併記",
            "聊天框附带原文",
        ),
        15,
        true,
        if can_review { VR_TEXT } else { VR_DISABLED },
    );
    ui.toggle(rx + half_w - 58, 334, osc_src, can_review);

    // Row 5: VR review panel width stepper (0.35 - 0.80m).
    let width_m = c.n("/review/width_m", 0.55).clamp(0.35, 0.80);
    stepper_row(
        ui,
        380,
        56,
        l.t(
            "VR 검수 패널 너비 (0.35–0.80m)",
            "VR review panel width (0.35–0.80m)",
            "VR 確認パネル幅 (0.35–0.80m)",
            "VR 审核面板宽度 (0.35–0.80m)",
        ),
        &format!("{width_m:.2} m"),
        (width_m > 0.36).then_some(Command::ReviewWidth(-5)),
        (width_m < 0.79).then_some(Command::ReviewWidth(5)),
        active,
    );

    // Row 6: Active pending review prompt card (approve/skip right inside the sheet).
    let pending = v.review.as_ref().and_then(|rev| rev.snapshot());
    if let Some(prompt) = pending {
        ui.card(r(PLANE_X, 446, PLANE_W, 70), 14, VR_ACTIVE, None);
        ui.fill(r(PLANE_X + 16, 463, 8, 8), 4, VR_ACCENT);
        ui.label(
            r(PLANE_X + 32, 454, 464, 26),
            &prompt.translated,
            16,
            true,
            VR_TEXT,
        );
        let rev_txt = if !prompt.error.is_empty() {
            l.t(
                "역번역 실패",
                "Back-translation failed",
                "逆翻訳失敗",
                "回译失败",
            )
        } else if prompt.reverse.trim().is_empty() {
            l.t(
                "역번역 준비 중…",
                "Preparing…",
                "逆翻訳準備中…",
                "准备回译中…",
            )
        } else {
            prompt.reverse.as_str()
        };
        ui.label(
            r(PLANE_X + 32, 482, 464, 24),
            rev_txt,
            14,
            false,
            VR_TEXT_SUB,
        );
        ui.surface(
            r(PLANE_X + 510, 462, 112, 38),
            10,
            VR_CTA_BG,
            None,
            Some(Command::ReviewDecision(prompt.id.clone(), true)),
        );
        ui.center(
            r(PLANE_X + 514, 464, 104, 34),
            l.t("전송", "Send", "送信", "发送"),
            15,
            true,
            VR_CTA_FG,
        );
        ui.surface(
            r(PLANE_X + 630, 462, 110, 38),
            10,
            VR_SECONDARY,
            None,
            Some(Command::ReviewDecision(prompt.id, false)),
        );
        ui.center(
            r(PLANE_X + 634, 464, 102, 34),
            l.t("건너뛰기", "Skip", "スキップ", "跳过"),
            14,
            true,
            VR_TEXT,
        );
    } else {
        ui.fill(r(PLANE_X, 446, PLANE_W, 58), 14, VR_WELL);
        ui.center(
            r(PLANE_X + 16, 458, PLANE_W - 32, 34),
            l.t(
                "현재 대기 중인 검수 항목이 없습니다",
                "No pending chatbox review",
                "現在待機中の確認項目はありません",
                "当前没有待审核的聊天框消息",
            ),
            15,
            false,
            VR_MUTED,
        );
    }
}

fn draw_audio(ui: &mut Layout, v: &View, l: Lang) {
    let c = &v.cfg;
    let text_mode = v.cable.text_only(c);
    let voice_ready = v.cable == crate::setup::Cable::Ready && !text_mode;

    // Row 0: Mic picker shortcut.
    let mic = c.s("/outbound/mic_device");
    let mic_label = if mic.is_empty() { l.auto_mic() } else { mic };
    overview_nav_row(
        ui,
        86,
        l.input(),
        l.t(
            "말해서 내 마이크 찾기 또는 장치 선택",
            "Find by speaking or pick an input device",
            "話して探す、または入力デバイスを選択",
            "说话查找或选择输入麦克风",
        ),
        mic_label,
        Command::Open(Screen::Microphones),
    );

    // Row 1: Voice output / monitor shortcut.
    let monitor = crate::setup::selected_output(&v.outputs, c.s("/outbound/monitor_device"));
    let mon_label = if v.cable != crate::setup::Cable::Ready {
        "VB-CABLE"
    } else if monitor.is_empty() {
        l.monitor_off()
    } else {
        monitor
    };
    overview_nav_row(
        ui,
        164,
        l.voice_output(),
        if text_mode {
            l.text_only_audio_hint()
        } else {
            l.monitor()
        },
        mon_label,
        Command::Open(Screen::Voice { page: 0 }),
    );

    // Row 2: Voice volume stepper (gated in text mode or without VB-Cable).
    let volume = c.voice_volume();
    stepper_row(
        ui,
        242,
        64,
        l.voice_volume(),
        &format!("{volume}%"),
        (volume > 0).then_some(Command::Volume(-10)),
        (volume < 200).then_some(Command::Volume(10)),
        voice_ready,
    );

    // Row 3 & 4: Outbound & Inbound speech restoration filters + GPU/CPU engine toggle.
    for (idx, inbound, title) in [
        (
            0,
            false,
            l.t(
                "내 말 배경음 줄이기",
                "Outbound voice filter",
                "自分の背景音抑制",
                "我的语音降噪",
            ),
        ),
        (
            1,
            true,
            l.t(
                "상대방 배경음 줄이기",
                "Inbound voice filter",
                "相手の背景音抑制",
                "对方语音降噪",
            ),
        ),
    ] {
        let y = 318 + idx * 74;
        let enabled = c.b(crate::config::Config::speech_filter_path(inbound));
        let gpu = c.b(crate::config::Config::nemotron_path(inbound));
        ui.card(
            r(PLANE_X, y, 368, 62),
            14,
            VR_CARD,
            Some(Command::SpeechFilter(inbound)),
        );
        ui.label(r(PLANE_X + 18, y + 16, 274, 30), title, 16, true, VR_TEXT);
        ui.toggle(PLANE_X + 308, y + 19, enabled, true);

        let engine_label = if !enabled {
            l.original_audio()
        } else if gpu {
            lane_filter_status(inbound, v, l).unwrap_or("Nemotron RE-USE (GPU)")
        } else {
            "DeepFilterNet3 (CPU)"
        };
        ui.card(
            r(PLANE_X + 380, y, 372, 62),
            14,
            if enabled { VR_CARD } else { VR_WELL },
            enabled.then_some(Command::Nemotron(inbound)),
        );
        ui.center(
            r(PLANE_X + 392, y + 16, 348, 30),
            engine_label,
            15,
            enabled,
            if enabled { VR_ACCENT_TEXT } else { VR_DISABLED },
        );
    }
}

fn draw_microphones(ui: &mut Layout, m: &Menu, v: &View, l: Lang) {
    sub_header(
        ui,
        Screen::Audio,
        l.t("마이크 선택", "Microphone", "マイク選択", "麦克风选择"),
        l,
    );
    let status = match m.mic {
        MicStatus::Ready => l.t(
            "말해서 내 마이크 찾기",
            "Find my mic by speaking",
            "話してマイクを探す",
            "说话查找麦克风",
        ),
        MicStatus::Listening => l.t(
            "말해 보세요 · 찾기 취소",
            "Speak now · cancel",
            "話してください・中止",
            "请说话 · 取消搜索",
        ),
        MicStatus::Loading => l.t(
            "장치 목록 읽는 중…",
            "Reading devices…",
            "デバイス一覧を取得中…",
            "正在获取设备列表…",
        ),
        MicStatus::NoSpeech => l.t(
            "음성 없음 · 다시 찾기",
            "No speech · retry",
            "音声なし・再検索",
            "未检测到声音 · 重试",
        ),
        MicStatus::Unavailable => l.t(
            "마이크 열기 실패 · 다시 찾기",
            "Mic unavailable · retry",
            "マイクを開けません・再検索",
            "麦克风不可用 · 重试",
        ),
    };
    let found = m
        .detected
        .as_ref()
        .filter(|_| m.mic == MicStatus::Ready)
        .map(|name| format!("{} · {name}", l.t("찾음", "Found", "検出", "已找到")));
    ui.surface(
        r(PLANE_X, 134, 470, 48),
        12,
        if m.mic == MicStatus::Listening {
            VR_ACCENT_TINT
        } else {
            VR_ACTIVE
        },
        None,
        (m.mic != MicStatus::Loading).then_some(Command::Listen),
    );
    ui.icon(PLANE_X + 16, 148, 20, Icon::Mic, VR_ACCENT_TEXT);
    ui.label(
        r(PLANE_X + 46, 142, 410, 32),
        found.as_deref().unwrap_or(status),
        16,
        true,
        VR_TEXT,
    );
    ui.icon_button(
        r(PLANE_X + 482, 134, 48, 48),
        Icon::Refresh,
        Some(Command::List),
    );
    let last = m.names.len().saturating_sub(1) / 4;
    ui.icon_button(
        r(PLANE_X + 542, 134, 48, 48),
        Icon::Back,
        (m.mic_page > 0).then_some(Command::More(-1)),
    );
    ui.center(
        r(PLANE_X + 596, 134, 100, 48),
        &format!("{}/{}", m.mic_page + 1, last + 1),
        16,
        true,
        VR_MUTED,
    );
    ui.icon_button(
        r(PLANE_X + 704, 134, 48, 48),
        Icon::Next,
        (m.mic_page < last).then_some(Command::More(1)),
    );

    let default = l.auto_mic();
    for (i, (id, name)) in std::iter::once(("", default))
        .chain(
            m.names
                .iter()
                .skip(m.mic_page * 4)
                .take(4)
                .map(|n| (n.as_str(), n.as_str())),
        )
        .enumerate()
    {
        let y = 196 + i as i32 * 60;
        let selected = v.cfg.s("/outbound/mic_device") == id;
        ui.button(
            r(PLANE_X, y, PLANE_W, 52),
            if selected { VR_ACTIVE } else { VR_CARD },
            Some(Command::Pick(id.into())),
        );
        if selected {
            ui.icon(PLANE_X + 18, y + 17, 18, Icon::Check, VR_ACCENT_TEXT);
        }
        ui.label(
            r(PLANE_X + 48, y + 11, PLANE_W - 64, 30),
            name,
            16,
            selected,
            if selected { VR_TEXT } else { VR_TEXT_SUB },
        );
    }
}

fn draw_voice(ui: &mut Layout, v: &View, l: Lang, page: usize) {
    sub_header(ui, Screen::Audio, l.voice_output(), l);
    if v.cable != crate::setup::Cable::Ready {
        ui.card(r(PLANE_X, 138, PLANE_W, 180), 16, VR_CARD, None);
        ui.label(
            r(PLANE_X + 24, 158, PLANE_W - 48, 40),
            "VB-Audio Cable",
            24,
            true,
            VR_TEXT,
        );
        ui.label(
            r(PLANE_X + 24, 212, PLANE_W - 48, 80),
            v.cable.guidance(l),
            17,
            false,
            VR_TEXT_SUB,
        );
        return;
    }
    let volume = v.cfg.voice_volume();
    let text_only = v.cfg.b("/outbound/text_only");
    stepper_row(
        ui,
        134,
        60,
        l.voice_volume(),
        &format!("{volume}%"),
        (volume > 0).then_some(Command::Volume(-10)),
        (volume < 200).then_some(Command::Volume(10)),
        !text_only,
    );

    let current = crate::setup::selected_output(&v.outputs, v.cfg.s("/outbound/monitor_device"));
    let mut names: Vec<_> = v.outputs.iter().map(String::as_str).collect();
    if !current.is_empty() && !names.contains(&current) {
        names.push(current);
    }
    let last = names.len().saturating_sub(1) / 3;
    let page = page.min(last);

    ui.label(r(PLANE_X, 208, 420, 38), l.monitor(), 17, true, VR_TEXT);
    ui.icon_button(
        r(PLANE_X + PLANE_W - 196, 208, 44, 38),
        Icon::Back,
        (page > 0).then(|| Command::Open(Screen::Voice { page: page - 1 })),
    );
    ui.center(
        r(PLANE_X + PLANE_W - 144, 208, 92, 38),
        &format!("{}/{}", page + 1, last + 1),
        15,
        true,
        VR_MUTED,
    );
    ui.icon_button(
        r(PLANE_X + PLANE_W - 44, 208, 44, 38),
        Icon::Next,
        (page < last).then_some(Command::Open(Screen::Voice { page: page + 1 })),
    );

    for (i, name) in std::iter::once("")
        .chain(names.into_iter().skip(page * 3).take(3))
        .enumerate()
    {
        let y = 258 + i as i32 * 60;
        let selected = current == name;
        ui.button(
            r(PLANE_X, y, PLANE_W, 52),
            if selected { VR_ACTIVE } else { VR_CARD },
            Some(Command::Monitor(name.into())),
        );
        if selected {
            ui.icon(PLANE_X + 18, y + 17, 18, Icon::Check, VR_ACCENT_TEXT);
        }
        ui.label(
            r(PLANE_X + 48, y + 11, PLANE_W - 64, 30),
            if name.is_empty() {
                l.monitor_off()
            } else {
                name
            },
            16,
            selected,
            if selected { VR_TEXT } else { VR_TEXT_SUB },
        );
    }
}

/// Handle-Only `패널 배치` — ZERO coordinate / tilt / roll / distance / width sliders!
fn draw_placement(ui: &mut Layout, m: &Menu, v: &View, l: Lang) {
    let c = &v.cfg;
    let wrist_enabled = c.b("/wrist_ui/enabled");
    let sub_enabled = c.b("/overlay/enabled");
    let left_hand = c.s("/wrist_ui/hand") != "right";
    let auto_hide = c.wrist_auto_hide();

    ui.fill(r(PLANE_X, 84, PLANE_W, 42), 12, VR_WELL);
    ui.label(
        r(PLANE_X + 16, 91, PLANE_W - 32, 28),
        l.t(
            "위치 이동을 켠 뒤 그립으로 이동하고, 아래 모서리를 트리거로 드래그해 크기를 조절하세요.",
            "Enable move, hold Grip to reposition, or drag a bottom corner with Trigger to resize.",
            "位置移動をオンにしてグリップで移動、下の角をトリガーでドラッグしてサイズ調整できます。",
            "开启位置移动后按住握把移动，扣住扳机拖动下角即可调整大小。",
        ),
        14,
        false,
        VR_TEXT_SUB,
    );

    // ── Panel 1: 손목 오버레이 (y = 138..272) ─────────────────────────────────
    let edit_wrist = m.edit == Some(Panel::Wrist);
    ui.card(r(PLANE_X, 138, PLANE_W, 134), 16, VR_CARD, None);
    ui.surface(
        r(PLANE_X + 14, 148, 566, 52),
        12,
        if edit_wrist { VR_ACTIVE } else { VR_WELL },
        None,
        wrist_enabled.then_some(Command::Edit(Panel::Wrist)),
    );
    ui.icon(
        PLANE_X + 28,
        163,
        22,
        Icon::Wrist,
        if !wrist_enabled {
            VR_DISABLED
        } else if edit_wrist {
            VR_ACCENT_TEXT
        } else {
            VR_TEXT_SUB
        },
    );
    ui.label(
        r(PLANE_X + 60, 159, 440, 30),
        l.t(
            "손목 위치 이동",
            "Move wrist overlay",
            "手首オーバーレイ位置移動",
            "移动手腕面板",
        ),
        17,
        true,
        if wrist_enabled { VR_TEXT } else { VR_DISABLED },
    );
    ui.toggle(PLANE_X + 522, 162, edit_wrist, wrist_enabled);

    ui.surface(
        r(PLANE_X + 592, 148, 146, 52),
        12,
        VR_SECONDARY,
        None,
        wrist_enabled.then_some(Command::Reset(Panel::Wrist)),
    );
    ui.icon(
        PLANE_X + 610,
        165,
        18,
        Icon::Reset,
        if wrist_enabled {
            VR_TEXT_SUB
        } else {
            VR_DISABLED
        },
    );
    ui.center(
        r(PLANE_X + 634, 158, 92, 32),
        l.t("초기화", "Reset", "リセット", "重置"),
        15,
        true,
        if wrist_enabled { VR_TEXT } else { VR_DISABLED },
    );

    // 왼손 | 오른손 segmented toggle + 각도 자동 숨김 switch.
    ui.fill(r(PLANE_X + 14, 212, 360, 46), 10, VR_WELL);
    for (i, (is_left, label)) in [
        (true, l.t("왼손", "Left hand", "左手", "左手")),
        (false, l.t("오른손", "Right hand", "右手", "右手")),
    ]
    .into_iter()
    .enumerate()
    {
        let selected = is_left == left_hand;
        let sx = PLANE_X + 18 + i as i32 * 177;
        ui.surface(
            r(sx, 216, 175, 38),
            8,
            if selected {
                if wrist_enabled { VR_ACTIVE } else { VR_CARD }
            } else {
                VR_WELL
            },
            None,
            (wrist_enabled && !selected).then_some(Command::ToggleWristHand),
        );
        ui.center(
            r(sx + 6, 220, 163, 30),
            label,
            15,
            selected,
            if !wrist_enabled {
                VR_DISABLED
            } else if selected {
                VR_TEXT
            } else {
                VR_MUTED
            },
        );
    }

    ui.surface(
        r(PLANE_X + 386, 212, 352, 46),
        10,
        VR_WELL,
        None,
        wrist_enabled.then_some(Command::ToggleWristAutoHide),
    );
    ui.label(
        r(PLANE_X + 402, 220, 266, 30),
        l.t(
            "각도 자동 숨김 (40°/55°)",
            "Wrist-angle auto-hide",
            "手首角度で自動非表示",
            "手腕角度自动隐藏",
        ),
        15,
        true,
        if wrist_enabled {
            VR_TEXT_SUB
        } else {
            VR_DISABLED
        },
    );
    ui.toggle(PLANE_X + 680, 223, auto_hide, wrist_enabled);

    // ── Panel 2: VR 콘솔 팝업 (y = 284..390) ─────────────────────────────────
    let edit_console = m.edit == Some(Panel::Console);
    ui.card(r(PLANE_X, 284, PLANE_W, 106), 16, VR_CARD, None);
    ui.surface(
        r(PLANE_X + 14, 294, 566, 52),
        12,
        if edit_console { VR_ACTIVE } else { VR_WELL },
        None,
        Some(Command::Edit(Panel::Console)),
    );
    ui.icon(
        PLANE_X + 28,
        309,
        22,
        Icon::Console,
        if edit_console {
            VR_ACCENT_TEXT
        } else {
            VR_TEXT_SUB
        },
    );
    ui.label(
        r(PLANE_X + 60, 305, 440, 30),
        l.t(
            "콘솔 팝업 위치 이동",
            "Move VR console popup",
            "VRコンソール位置移動",
            "移动 VR 控制台浮窗",
        ),
        17,
        true,
        VR_TEXT,
    );
    ui.toggle(PLANE_X + 522, 308, edit_console, true);

    ui.surface(
        r(PLANE_X + 592, 294, 146, 52),
        12,
        VR_SECONDARY,
        None,
        Some(Command::Reset(Panel::Console)),
    );
    ui.icon(PLANE_X + 610, 311, 18, Icon::Reset, VR_TEXT_SUB);
    ui.center(
        r(PLANE_X + 634, 304, 92, 32),
        l.t("초기화", "Reset", "リセット", "重置"),
        15,
        true,
        VR_TEXT,
    );
    ui.label(
        r(PLANE_X + 22, 355, 708, 24),
        l.t(
            "그립으로 3D 이동 · 아래 모서리 트리거로 크기 조정",
            "Grip to move in 3D · Trigger bottom corners to resize",
            "グリップで3D移動・下の角をトリガーでサイズ調整",
            "握把 3D 移动 · 扳机拖动下角缩放",
        ),
        14,
        false,
        VR_MUTED,
    );

    // ── Panel 3: HMD 자막 (y = 402..508) ─────────────────────────────────────
    let edit_cap = m.edit == Some(Panel::Captions);
    ui.card(r(PLANE_X, 402, PLANE_W, 106), 16, VR_CARD, None);
    ui.surface(
        r(PLANE_X + 14, 412, 566, 52),
        12,
        if edit_cap { VR_ACTIVE } else { VR_WELL },
        None,
        sub_enabled.then_some(Command::Edit(Panel::Captions)),
    );
    ui.icon(
        PLANE_X + 28,
        427,
        22,
        Icon::Captions,
        if !sub_enabled {
            VR_DISABLED
        } else if edit_cap {
            VR_ACCENT_TEXT
        } else {
            VR_TEXT_SUB
        },
    );
    ui.label(
        r(PLANE_X + 60, 423, 440, 30),
        l.t(
            "자막 위치 이동",
            "Move HMD captions",
            "HMD 字幕位置移動",
            "移动 HMD 字幕面板",
        ),
        17,
        true,
        if sub_enabled { VR_TEXT } else { VR_DISABLED },
    );
    ui.toggle(PLANE_X + 522, 426, edit_cap, sub_enabled);

    ui.surface(
        r(PLANE_X + 592, 412, 146, 52),
        12,
        VR_SECONDARY,
        None,
        sub_enabled.then_some(Command::Reset(Panel::Captions)),
    );
    ui.icon(
        PLANE_X + 610,
        429,
        18,
        Icon::Reset,
        if sub_enabled {
            VR_TEXT_SUB
        } else {
            VR_DISABLED
        },
    );
    ui.center(
        r(PLANE_X + 634, 422, 92, 32),
        l.t("초기화", "Reset", "リセット", "重置"),
        15,
        true,
        if sub_enabled { VR_TEXT } else { VR_DISABLED },
    );
    ui.label(
        r(PLANE_X + 22, 473, 708, 24),
        l.t(
            "그립으로 3D 이동 · 아래 모서리 트리거로 가로/세로 크기 조정",
            "Grip to move in 3D · Trigger bottom corners to resize width & height",
            "グリップで3D移動・下の角をトリガーで縦横サイズ調整",
            "握把 3D 移动 · 扳机拖动下角缩放宽高",
        ),
        14,
        false,
        VR_MUTED,
    );
}

fn draw_engines(ui: &mut Layout, v: &View, l: Lang) {
    let c = &v.cfg;
    let cw = 369;

    // Row 1: Outbound & Inbound Target Language Cards.
    for (i, inbound, label, path) in [
        (
            0,
            false,
            l.t(
                "내 말 번역 언어",
                "My target language",
                "自分の翻訳先",
                "我的目标语言",
            ),
            "/outbound/target_language",
        ),
        (
            1,
            true,
            l.t(
                "상대방 자막 언어",
                "Caption language",
                "相手の字幕言語",
                "对方字幕语言",
            ),
            "/inbound/target_language",
        ),
    ] {
        let x = PLANE_X + i * (cw + 14);
        let code = c.s(path);
        let page = available(v, inbound)
            .iter()
            .position(|s| *s == code)
            .unwrap_or(0)
            / 9;
        ui.card(
            r(x, 86, cw, 82),
            14,
            VR_CARD,
            Some(Command::Open(Screen::Languages { inbound, page })),
        );
        ui.label(r(x + 18, 96, 260, 22), label, 14, false, VR_MUTED);
        ui.label(r(x + 18, 122, 286, 36), lang_name(code), 24, true, VR_TEXT);
        ui.icon(x + cw - 36, 118, 18, Icon::Chevron, VR_MUTED);
    }

    // Row 2: Outbound Engine (4 pills).
    let out_engine = c.engine(false);
    ui.card(r(PLANE_X, 180, PLANE_W, 96), 14, VR_CARD, None);
    ui.label(
        r(PLANE_X + 18, 190, 400, 24),
        l.t(
            "내 말 번역 엔진",
            "Outbound translation engine",
            "自分の翻訳エンジン",
            "语音翻译引擎",
        ),
        15,
        true,
        VR_MUTED,
    );
    for (i, (id, label)) in [
        ("soniox", "Soniox"),
        ("gemini", "Gemini"),
        ("qwen", "Qwen"),
        ("openai", "GPT"),
    ]
    .into_iter()
    .enumerate()
    {
        let selected = out_engine == id;
        let x = PLANE_X + 18 + i as i32 * 181;
        ui.surface(
            r(x, 222, 173, 42),
            10,
            if selected { VR_ACTIVE } else { VR_WELL },
            None,
            Some(Command::Engine(false, id)),
        );
        ui.center(
            r(x + 6, 225, 161, 36),
            label,
            16,
            selected,
            if selected {
                VR_ACCENT_TEXT
            } else {
                VR_TEXT_SUB
            },
        );
    }

    // Row 3: Inbound Engine (5 pills: Same + 4 engines).
    let in_override = c.s("/inbound/provider");
    let in_engine = c.engine(true);
    ui.card(r(PLANE_X, 288, PLANE_W, 96), 14, VR_CARD, None);
    ui.label(
        r(PLANE_X + 18, 298, 400, 24),
        l.t(
            "상대방 자막 엔진",
            "Caption translation engine",
            "相手の字幕エンジン",
            "字幕翻译引擎",
        ),
        15,
        true,
        VR_MUTED,
    );
    for (i, (id, label)) in [
        ("", l.t("동일", "Same", "同じ", "相同")),
        ("soniox", "Soniox"),
        ("gemini", "Gemini"),
        ("qwen", "Qwen"),
        ("openai", "GPT"),
    ]
    .into_iter()
    .enumerate()
    {
        let selected = if id.is_empty() {
            in_override.is_empty()
        } else {
            !in_override.is_empty() && in_engine == id
        };
        let x = PLANE_X + 18 + i as i32 * 145;
        ui.surface(
            r(x, 330, 137, 42),
            10,
            if selected { VR_ACTIVE } else { VR_WELL },
            None,
            Some(Command::Engine(true, id)),
        );
        ui.center(
            r(x + 4, 333, 129, 36),
            label,
            15,
            selected,
            if selected {
                VR_ACCENT_TEXT
            } else {
                VR_TEXT_SUB
            },
        );
    }

    // Row 4: Interface Language (4 inline pills).
    ui.card(r(PLANE_X, 396, PLANE_W, 96), 14, VR_CARD, None);
    ui.label(
        r(PLANE_X + 18, 406, 400, 24),
        l.t("화면 언어", "Interface language", "表示言語", "界面语言"),
        15,
        true,
        VR_MUTED,
    );
    for (i, (code, lang)) in [
        ("ko", Lang::Ko),
        ("en", Lang::En),
        ("ja", Lang::Ja),
        ("zh", Lang::Zh),
    ]
    .into_iter()
    .enumerate()
    {
        let selected = lang == l;
        let x = PLANE_X + 18 + i as i32 * 181;
        ui.surface(
            r(x, 438, 173, 42),
            10,
            if selected { VR_ACTIVE } else { VR_WELL },
            None,
            Some(Command::Interface(code)),
        );
        ui.center(
            r(x + 6, 441, 161, 36),
            lang_name(code),
            16,
            selected,
            if selected {
                VR_ACCENT_TEXT
            } else {
                VR_TEXT_SUB
            },
        );
    }
}

fn draw_languages(ui: &mut Layout, m: &Menu, v: &View, l: Lang, inbound: bool, page: usize) {
    let list = available(v, inbound);
    let current = v.cfg.s(if inbound {
        "/inbound/target_language"
    } else {
        "/outbound/target_language"
    });
    let last = list.len().saturating_sub(1) / 9;
    let page = page.min(last);

    ui.surface(
        r(PLANE_X, 82, 134, 38),
        10,
        VR_SECONDARY,
        None,
        Some(Command::Open(m.lang_return)),
    );
    ui.icon(PLANE_X + 12, 93, 16, Icon::Back, VR_TEXT);
    ui.center(
        r(PLANE_X + 30, 84, 96, 34),
        l.t("돌아가기", "Back", "戻る", "返回"),
        15,
        true,
        VR_TEXT,
    );

    ui.icon_button(
        r(PLANE_X + PLANE_W - 208, 82, 48, 38),
        Icon::Back,
        page.checked_sub(1)
            .map(|p| Command::Open(Screen::Languages { inbound, page: p })),
    );
    ui.center(
        r(PLANE_X + PLANE_W - 154, 82, 100, 38),
        &format!("{} / {}", page + 1, last + 1),
        16,
        true,
        VR_MUTED,
    );
    ui.icon_button(
        r(PLANE_X + PLANE_W - 48, 82, 48, 38),
        Icon::Next,
        (page < last).then_some(Command::Open(Screen::Languages {
            inbound,
            page: page + 1,
        })),
    );

    for (i, code) in list.iter().skip(page * 9).take(9).enumerate() {
        let col = (i % 3) as i32;
        let row = (i / 3) as i32;
        let x = PLANE_X + col * 256;
        let y = 138 + row * 124;
        let sel = *code == current;
        ui.surface(
            r(x, y, 240, 108),
            14,
            if sel { VR_ACTIVE } else { VR_CARD },
            None,
            Some(Command::Target(inbound, (*code).into())),
        );
        ui.center(
            r(x + 12, y + 26, 216, 56),
            lang_name(code),
            24,
            true,
            if sel { VR_ACCENT_TEXT } else { VR_TEXT },
        );
    }
}
