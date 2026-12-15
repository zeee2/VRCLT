pub(super) use super::panel_ui::Layout;
#[cfg(test)]
use super::panel_ui::Part;
use super::panel_ui::{ACTIVE_TINT, GLASS_BG, GLASS_RIM, Icon, PLATTER, WELL, r};
use super::{
    Panel, View,
    menu::{Command, Menu, MicStatus},
};
use crate::{
    labels::{LANGUAGES, Lang, lang_name},
    theme::{BLUE, GREEN, MUTE, PRIMARY_FILL, SKY, TEXT},
};
use eframe::egui::Color32;
pub const WIDTH: i32 = 720;
pub const HEIGHT: i32 = 480;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Live,
    Settings,
    Captions,
    Placement,
    Microphones,
    Voice { page: usize },
    Languages { inbound: bool, page: usize },
    Interface,
    History,
    Engines { inbound: bool },
}
impl Layout {
    fn header(&mut self, menu: &Menu, v: &View, l: Lang) {
        self.surface(r(0, 0, WIDTH, HEIGHT), 26, GLASS_BG, Some(GLASS_RIM), None);
        self.icon(24, 21, 38, Icon::Brand, SKY);
        self.label(r(72, 13, 112, 52), "VRCLT", 36, true, TEXT);
        self.fill(r(194, 24, 1, 30), 0, GLASS_RIM);
        let section = match menu.screen {
            Screen::Live => match v.cfg.engine(false) {
                "soniox" => "Soniox",
                "openai" => "GPT",
                "qwen" => "Qwen",
                _ => "Gemini",
            },
            Screen::Settings => l.t("설정", "Settings", "設定", "设置"),
            Screen::Captions => l.t("자막 설정", "Caption settings", "字幕設定", "字幕设置"),
            Screen::Placement => l.t("패널 배치", "Panel placement", "パネル配置", "面板位置"),
            Screen::Microphones => l.t("마이크", "Microphone", "マイク", "麦克风"),
            Screen::Voice { .. } => l.voice_output(),
            Screen::Interface => l.t("화면 언어", "Interface language", "表示言語", "界面语言"),
            Screen::Languages { inbound, .. } => {
                if inbound {
                    l.incoming()
                } else {
                    l.out()
                }
            }
            Screen::History => l.t("번역 기록", "Translation history", "翻訳履歴", "翻译记录"),
            Screen::Engines { inbound } => {
                if inbound {
                    l.t("자막 엔진", "Caption engine", "字幕エンジン", "字幕引擎")
                } else {
                    l.t(
                        "내 말 번역 엔진",
                        "Voice engine",
                        "自分の翻訳エンジン",
                        "语音翻译引擎",
                    )
                }
            }
        };
        self.label(
            r(
                218,
                13,
                if menu.screen == Screen::Live {
                    139
                } else {
                    450
                },
                54,
            ),
            section,
            if menu.screen == Screen::Live { 27 } else { 31 },
            true,
            if menu.screen == Screen::Live {
                MUTE
            } else {
                TEXT
            },
        );
        if menu.screen == Screen::Live {
            self.fill(r(374, 34, 10, 10), 5, if v.running { GREEN } else { MUTE });
            self.label(
                r(394, 16, 116, 46),
                if v.running {
                    l.t("통역 중", "Running", "通訳中", "翻译中")
                } else {
                    l.t("대기 중", "Standby", "待機中", "待机中")
                },
                23,
                false,
                if v.running { GREEN } else { MUTE },
            );
            let (label, id) = if v.running {
                (l.t("재시작", "Restart", "再起動", "重启"), Icon::Restart)
            } else {
                (l.start(), Icon::Play)
            };
            self.surface(
                r(520, 14, 176, 52),
                26,
                if v.running { PLATTER } else { PRIMARY_FILL },
                Some(if v.running { GLASS_RIM } else { BLUE }),
                Some(Command::Session),
            );
            let fg = if v.running { TEXT } else { Color32::WHITE };
            self.icon(540, 28, 24, id, fg);
            self.center(r(568, 16, 114, 48), label, 26, true, fg);
        }
        self.fill(r(20, 79, WIDTH - 40, 1), 0, GLASS_RIM);
    }
    fn footer(&mut self, screen: Screen, l: Lang) {
        self.fill(r(24, 394, 672, 1), 0, GLASS_RIM);
        let live = matches!(screen, Screen::Live | Screen::Languages { .. });
        let history = screen == Screen::History;
        let settings = !live && !history;
        for (i, id, label, dest, active) in [
            (
                0,
                Icon::Talk,
                l.t("콘솔", "Console", "コンソール", "控制台"),
                Screen::Live,
                live,
            ),
            (
                1,
                Icon::History,
                l.t("번역 기록", "History", "履歴", "记录"),
                Screen::History,
                history,
            ),
            (
                2,
                Icon::Settings,
                l.t("설정", "Settings", "設定", "设置"),
                Screen::Settings,
                settings,
            ),
        ] {
            let x = 24 + i * 228;
            self.surface(
                r(x, 406, 216, 54),
                18,
                if active { ACTIVE_TINT } else { WELL },
                Some(if active { BLUE } else { GLASS_RIM }),
                Some(Command::Open(dest)),
            );
            self.icon(x + 22, 421, 24, id, if active { SKY } else { MUTE });
            self.center(
                r(x + 52, 408, 148, 50),
                label,
                25,
                true,
                if active { TEXT } else { MUTE },
            );
        }
    }
    fn live(&mut self, v: &View, l: Lang) {
        let c = &v.cfg;
        let vrchat = c.s("/app/mode") == "vrchat";
        if vrchat {
            self.label(
                r(24, 98, 151, 51),
                l.t("보내는 방식", "Send as", "送信方法", "发送方式"),
                24,
                false,
                MUTE,
            );
            let text = v.cable.text_only(c);
            for (x, on, id, title) in [
                (180, false, Icon::Voice, v.cable.voice_label(l)),
                (
                    443,
                    true,
                    Icon::Text,
                    l.t("텍스트 모드", "Text only", "テキストモード", "文本模式"),
                ),
            ] {
                let selected = on == text;
                self.surface(
                    r(x, 96, 253, 56),
                    16,
                    if selected { ACTIVE_TINT } else { WELL },
                    Some(if selected { BLUE } else { GLASS_RIM }),
                    Command::TextOnly(on).into(),
                );
                self.icon(x + 17, 111, 24, id, if selected { SKY } else { MUTE });
                self.center(
                    r(x + 48, 98, 190, 52),
                    title,
                    26,
                    true,
                    if selected { TEXT } else { MUTE },
                );
            }
        }
        let y = if vrchat { 168 } else { 100 };
        for (i, accent, title) in [
            (
                0,
                SKY,
                l.t("내 말 번역", "My voice", "自分の音声", "我的语音"),
            ),
            (
                1,
                GREEN,
                l.t("상대방 자막", "Their captions", "相手の字幕", "对方字幕"),
            ),
        ] {
            let inbound = i == 1;
            let x = 24 + i * 344;
            let width = 328;
            let on = c.b(if inbound {
                "/dashboard/subtitles_on"
            } else {
                "/dashboard/translation_on"
            });
            let code = c.s(if inbound {
                "/inbound/target_language"
            } else {
                "/outbound/target_language"
            });
            self.surface(r(x, y, width, 378 - y), 20, PLATTER, Some(GLASS_RIM), None);
            self.button(
                r(x + 6, y + 6, width - 12, 66),
                PLATTER,
                None,
                Command::Lane(i as usize),
            );
            self.fill(r(x + 16, y + 29, 10, 18), 5, accent);
            self.label(r(x + 34, y + 9, 174, 58), title, 29, true, TEXT);
            self.center(
                r(x + 206, y + 10, 49, 56),
                if on {
                    l.t("켬", "On", "オン", "开")
                } else {
                    l.t("끔", "Off", "オフ", "关")
                },
                21,
                true,
                if on { accent } else { MUTE },
            );
            self.toggle(x + width - 71, y + 24, on, accent);
            self.fill(r(x + 16, y + 76, width - 32, 1), 0, GLASS_RIM);
            let languages = available(v, inbound);
            let page = languages.iter().position(|s| *s == code).unwrap_or(0) / 9;
            let top = y + 85;
            let height = 378 - top - 12;
            self.surface(
                r(x + 12, top, width - 24, height),
                16,
                WELL,
                Some(GLASS_RIM),
                Some(Command::Open(Screen::Languages { inbound, page })),
            );
            self.label(
                r(x + 28, top + 7, width - 60, 32),
                l.t("번역할 언어", "Translate into", "翻訳先", "目标语言"),
                21,
                false,
                MUTE,
            );
            self.label(
                r(x + 28, top + 36, width - 85, height - 40),
                lang_name(code),
                40,
                true,
                TEXT,
            );
            self.icon(
                x + width - 52,
                top + height / 2 - 2,
                24,
                Icon::Chevron,
                accent,
            );
        }
    }
    fn settings(&mut self, v: &View, l: Lang) {
        for (i, inbound) in [false, true].into_iter().enumerate() {
            let x = 24 + i as i32 * 344;
            self.surface(
                r(x, 92, 328, 64),
                16,
                PLATTER,
                Some(GLASS_RIM),
                Some(Command::Open(Screen::Engines { inbound })),
            );
            self.icon(
                x + 16,
                111,
                26,
                Icon::Engine,
                if inbound { GREEN } else { SKY },
            );
            self.label(
                r(x + 54, 96, 190, 56),
                if inbound {
                    l.t("자막 엔진", "Caption engine", "字幕エンジン", "字幕引擎")
                } else {
                    l.t("내 말 엔진", "Voice engine", "自分のエンジン", "语音引擎")
                },
                24,
                true,
                TEXT,
            );
            self.center(
                r(x + 242, 98, 72, 52),
                &crate::labels::engine_name(v.cfg.engine(inbound)),
                17,
                true,
                if inbound { GREEN } else { SKY },
            );
        }
        for (i, (id, label, screen, color)) in [
            (
                Icon::Captions,
                l.t("자막 설정", "Captions", "字幕設定", "字幕设置"),
                Screen::Captions,
                SKY,
            ),
            (
                Icon::Placement,
                l.t("패널 배치", "Panel placement", "パネル配置", "面板位置"),
                Screen::Placement,
                GREEN,
            ),
            (
                Icon::Mic,
                l.t("마이크", "Microphone", "マイク", "麦克风"),
                Screen::Microphones,
                GREEN,
            ),
            (
                Icon::Globe,
                l.t("화면 언어", "Interface language", "表示言語", "界面语言"),
                Screen::Interface,
                SKY,
            ),
            (
                Icon::Voice,
                l.voice_output(),
                Screen::Voice { page: 0 },
                SKY,
            ),
            (
                Icon::History,
                l.t("번역 기록", "History", "翻訳履歴", "翻译记录"),
                Screen::History,
                GREEN,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 24 + (i % 2) as i32 * 344;
            let y = 166 + (i / 2) as i32 * 74;
            self.surface(
                r(x, y, 328, 64),
                16,
                PLATTER,
                Some(GLASS_RIM),
                Some(Command::Open(screen)),
            );
            self.icon(x + 16, y + 19, 26, id, color);
            self.label(r(x + 54, y + 4, 250, 56), label, 25, true, TEXT);
        }
    }
    fn voice(&mut self, v: &View, l: Lang, page: usize) {
        if v.cable != crate::setup::Cable::Ready {
            self.label(r(27, 112, 663, 59), "VB-Audio Cable", 35, true, TEXT);
            self.label(r(27, 182, 663, 59), v.cable.guidance(l), 23, false, TEXT);
            return;
        }
        let volume = v.cfg.voice_volume();
        if v.cfg.b("/outbound/text_only") {
            self.label(r(27, 88, 355, 36), l.voice_volume(), 30, true, TEXT);
            self.label(
                r(27, 124, 370, 28),
                l.text_only_audio_hint(),
                19,
                false,
                MUTE,
            );
        } else {
            self.label(r(27, 93, 355, 57), l.voice_volume(), 31, true, TEXT);
        }
        self.icon_button(
            r(405, 94, 64, 55),
            Icon::Minus,
            (volume > 0).then_some(Command::Volume(-10)),
        );
        self.center(r(474, 94, 148, 55), &format!("{volume}%"), 35, true, SKY);
        self.icon_button(
            r(630, 94, 66, 55),
            Icon::Plus,
            (volume < 200).then_some(Command::Volume(10)),
        );
        let current =
            crate::setup::selected_output(&v.outputs, v.cfg.s("/outbound/monitor_device"));
        let mut names: Vec<_> = v.outputs.iter().map(String::as_str).collect();
        if !current.is_empty() && !names.contains(&current) {
            names.push(current);
        }
        let last = names.len().saturating_sub(1) / 3;
        let page = page.min(last);
        self.label(r(27, 156, 420, 50), l.monitor(), 27, true, TEXT);
        self.icon_button(
            r(515, 158, 51, 45),
            Icon::Back,
            (page > 0).then(|| Command::Open(Screen::Voice { page: page - 1 })),
        );
        self.center(
            r(567, 156, 75, 49),
            &format!("{}/{}", page + 1, last + 1),
            23,
            false,
            MUTE,
        );
        self.icon_button(
            r(645, 158, 51, 45),
            Icon::Next,
            (page < last).then_some(Command::Open(Screen::Voice { page: page + 1 })),
        );
        for (i, name) in std::iter::once("")
            .chain(names.into_iter().skip(page * 3).take(3))
            .enumerate()
        {
            let y = 211 + i as i32 * 45;
            let selected = current == name;
            self.button(
                r(24, y, 672, 41),
                if selected { ACTIVE_TINT } else { PLATTER },
                Some(if selected { GREEN } else { GLASS_RIM }),
                Command::Monitor(name.into()),
            );
            if selected {
                self.icon(40, y + 10, 21, Icon::Check, GREEN);
            }
            self.label(
                r(73, y, 607, 41),
                if name.is_empty() {
                    l.monitor_off()
                } else {
                    name
                },
                25,
                selected,
                TEXT,
            );
        }
    }
    fn stepper(
        &mut self,
        x: i32,
        label: &str,
        val: String,
        minus: Command,
        plus: Command,
        min: bool,
        max: bool,
    ) {
        self.surface(r(x, 99, 328, 130), 16, PLATTER, Some(GLASS_RIM), None);
        self.label(r(x + 16, 108, 295, 39), label, 24, false, MUTE);
        self.icon_button(r(x + 13, 156, 65, 57), Icon::Minus, (!min).then_some(minus));
        self.center(r(x + 81, 152, 166, 64), &val, 37, true, TEXT);
        self.icon_button(r(x + 250, 156, 65, 57), Icon::Plus, (!max).then_some(plus));
    }
    fn switch_line(&mut self, y: i32, label: &str, on: bool, cmd: Command) {
        self.surface(r(24, y, 672, 60), 16, PLATTER, Some(GLASS_RIM), Some(cmd));
        self.label(r(44, y + 2, 545, 56), label, 28, true, TEXT);
        self.toggle(621, y + 15, on, BLUE);
    }
    fn captions(&mut self, v: &View, l: Lang) {
        let c = &v.cfg;
        let font = c.n("/overlay/font_size", 27.);
        let width = c.n("/overlay/width_m", 0.6);
        self.stepper(
            24,
            l.t("오버레이 글자", "Overlay text", "字幕の文字", "字幕字号"),
            format!("{font:.0} px"),
            Command::Font(-1),
            Command::Font(1),
            font <= 18.,
            font >= 72.,
        );
        self.stepper(
            368,
            l.t("자막판 너비", "Panel width", "字幕枠の幅", "字幕板宽度"),
            format!("{width:.2} m"),
            Command::Scale(-1),
            Command::Scale(1),
            width <= 0.45,
            width >= 1.6,
        );
        self.switch_line(
            243,
            l.t("원문 표시", "Show original text", "原文を表示", "显示原文"),
            c.b("/overlay/show_source"),
            Command::Original,
        );
        if c.engine(false) == "soniox" || c.engine(true) == "soniox" {
            self.switch_line(
                314,
                l.t(
                    "잠깐 멈춰도 화자 번호 유지",
                    "Keep speaker IDs during pauses",
                    "短い無音でも話者番号を維持",
                    "短暂停顿时保留说话人编号",
                ),
                c.b("/soniox/keep_speaker_context"),
                Command::SpeakerContext,
            );
        }
    }
    fn placement(&mut self, m: &Menu, v: &View, l: Lang) {
        for (i, (panel, id, label, subtitle, enabled)) in [
            (
                Panel::Wrist,
                Icon::Wrist,
                l.t("손목 메뉴", "Wrist menu", "手首メニュー", "腕部菜单"),
                l.t(
                    "그립으로 이동",
                    "Grip to move",
                    "グリップで移動",
                    "握把移动",
                ),
                v.cfg.b("/wrist_ui/enabled"),
            ),
            (
                Panel::Captions,
                Icon::Captions,
                l.t("자막판", "Caption panel", "字幕パネル", "字幕板"),
                l.t(
                    "그립으로 이동 / 모서리로 크기 조정",
                    "Grip to move / drag a corner to resize",
                    "グリップで移動／角でサイズ変更",
                    "握把移动 / 拖动下角缩放",
                ),
                v.cfg.b("/overlay/enabled"),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 99 + i as i32 * 145;
            let editing = m.edit == Some(panel);
            self.surface(
                r(24, y, 505, 131),
                16,
                if editing { ACTIVE_TINT } else { PLATTER },
                Some(if editing { BLUE } else { GLASS_RIM }),
                enabled.then_some(Command::Edit(panel)),
            );
            self.icon(44, y + 19, 29, id, if enabled { SKY } else { MUTE });
            self.label(r(85, y + 9, 333, 49), label, 32, true, TEXT);
            self.toggle(454, y + 19, editing, BLUE);
            self.label(r(44, y + 69, 462, 46), subtitle, 24, false, MUTE);
            self.surface(
                r(541, y, 155, 131),
                16,
                WELL,
                Some(GLASS_RIM),
                enabled.then_some(Command::Reset(panel)),
            );
            self.icon(605, y + 23, 29, Icon::Reset, MUTE);
            self.center(
                r(545, y + 67, 147, 39),
                l.t("초기화", "Reset", "リセット", "重置"),
                25,
                true,
                TEXT,
            );
        }
    }
    fn languages(&mut self, v: &View, l: Lang, inbound: bool, page: usize) {
        let list = available(v, inbound);
        let current = v.cfg.s(if inbound {
            "/inbound/target_language"
        } else {
            "/outbound/target_language"
        });
        let last = list.len().saturating_sub(1) / 9;
        let page = page.min(last);
        self.label(
            r(25, 93, 431, 51),
            l.t("번역할 언어", "Translate into", "翻訳先", "目标语言"),
            29,
            true,
            TEXT,
        );
        self.icon_button(
            r(469, 93, 59, 49),
            Icon::Back,
            page.checked_sub(1)
                .map(|p| Command::Open(Screen::Languages { inbound, page: p })),
        );
        self.center(
            r(531, 94, 100, 46),
            &format!("{} / {}", page + 1, last + 1),
            24,
            true,
            MUTE,
        );
        self.icon_button(
            r(637, 93, 59, 49),
            Icon::Next,
            (page < last).then_some(Command::Open(Screen::Languages {
                inbound,
                page: page + 1,
            })),
        );
        for (i, code) in list.iter().skip(page * 9).take(9).enumerate() {
            let x = 24 + (i % 3) as i32 * 228;
            let y = 156 + (i / 3) as i32 * 77;
            let sel = *code == current;
            self.button(
                r(x, y, 216, 65),
                if sel { ACTIVE_TINT } else { PLATTER },
                Some(if sel { BLUE } else { GLASS_RIM }),
                Command::Target(inbound, (*code).into()),
            );
            self.center(
                r(x + 9, y + 2, 198, 61),
                lang_name(code),
                29,
                true,
                if sel { SKY } else { TEXT },
            );
        }
    }
    fn interface(&mut self, l: Lang) {
        for (i, (code, lang)) in [
            ("ko", Lang::Ko),
            ("en", Lang::En),
            ("ja", Lang::Ja),
            ("zh", Lang::Zh),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 24 + (i % 2) as i32 * 344;
            let y = 100 + (i / 2) as i32 * 144;
            let sel = lang == l;
            self.surface(
                r(x, y, 328, 129),
                18,
                if sel { ACTIVE_TINT } else { PLATTER },
                Some(if sel { BLUE } else { GLASS_RIM }),
                Some(Command::Interface(code)),
            );
            self.center(
                r(x + 18, y + 19, 292, 91),
                lang_name(code),
                38,
                true,
                if sel { SKY } else { TEXT },
            );
        }
    }
    fn microphones(&mut self, m: &Menu, v: &View, l: Lang) {
        let status = match m.mic {
            MicStatus::Ready => l.t(
                "말해서 내 마이크 찾기",
                "Find my mic by speaking",
                "話してマイクを探す",
                "说话查找麦克风",
            ),
            MicStatus::Listening => l.t(
                "말해 보세요 / 찾기 취소",
                "Speak now / cancel search",
                "話してください／検索中止",
                "请说话 / 取消搜索",
            ),
            MicStatus::Loading => l.t(
                "장치 목록 읽는 중",
                "Reading devices",
                "一覧を取得中",
                "正在获取设备",
            ),
            MicStatus::NoSpeech => l.t(
                "음성 없음 / 다시 찾기",
                "No speech / try again",
                "音声なし／再検索",
                "未检测到声音 / 重试",
            ),
            MicStatus::Unavailable => l.t(
                "마이크 열기 실패 / 다시 찾기",
                "Mic unavailable / retry",
                "マイクを開けません／再検索",
                "麦克风不可用 / 重试",
            ),
        };
        self.surface(
            r(24, 94, 430, 55),
            14,
            ACTIVE_TINT,
            Some(BLUE),
            (m.mic != MicStatus::Loading).then_some(Command::Listen),
        );
        self.icon(40, 108, 26, Icon::Mic, SKY);
        let found = m
            .detected
            .as_ref()
            .filter(|_| m.mic == MicStatus::Ready)
            .map(|name| format!("{}  {name}", l.t("찾음", "Found", "検出", "已找到")));
        self.label(
            r(77, 95, 365, 53),
            found.as_deref().unwrap_or(status),
            26,
            true,
            TEXT,
        );
        self.icon_button(r(465, 94, 55, 55), Icon::Refresh, Some(Command::List));
        let last = m.names.len().saturating_sub(1) / 4;
        self.icon_button(
            r(532, 94, 51, 55),
            Icon::Back,
            (m.mic_page > 0).then_some(Command::More(-1)),
        );
        self.center(
            r(584, 96, 61, 51),
            &format!("{}/{}", m.mic_page + 1, last + 1),
            20,
            false,
            MUTE,
        );
        self.icon_button(
            r(646, 94, 50, 55),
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
            let y = 158 + i as i32 * 46;
            let selected = v.cfg.s("/outbound/mic_device") == id;
            self.button(
                r(24, y, 672, 42),
                if selected { ACTIVE_TINT } else { PLATTER },
                Some(if selected { GREEN } else { GLASS_RIM }),
                Command::Pick(id.into()),
            );
            if selected {
                self.icon(40, y + 10, 22, Icon::Check, GREEN);
            }
            self.label(r(74, y + 1, 604, 40), name, 26, selected, TEXT);
        }
    }
    fn engines(&mut self, v: &View, l: Lang, inbound: bool) {
        let current = v.cfg.engine(inbound);
        let mut options: Vec<(&str, &str)> = Vec::new();
        if inbound {
            options.push((
                "",
                l.t(
                    "내 말 번역과 동일",
                    "Same as voice",
                    "送信側と同じ",
                    "与语音翻译相同",
                ),
            ));
        }
        for (engine, label) in [
            ("gemini", "Gemini"),
            ("qwen", "Qwen"),
            ("openai", "OpenAI"),
            ("soniox", "Soniox"),
        ] {
            options.push((engine, label));
        }
        for (i, (engine, label)) in options.into_iter().enumerate() {
            let x = 24 + (i % 2) as i32 * 344;
            let y = 92 + (i / 2) as i32 * 84;
            let selected = if inbound && engine.is_empty() {
                v.cfg.s("/inbound/provider").is_empty()
            } else {
                current == engine && (!inbound || !v.cfg.s("/inbound/provider").is_empty())
            };
            self.surface(
                r(x, y, 328, 72),
                16,
                if selected { ACTIVE_TINT } else { PLATTER },
                Some(if selected { BLUE } else { GLASS_RIM }),
                Some(Command::Engine(inbound, engine)),
            );
            self.icon(
                x + 16,
                y + 22,
                28,
                Icon::Engine,
                if selected { SKY } else { MUTE },
            );
            self.label(
                r(x + 56, y + 8, 252, 56),
                label,
                28,
                true,
                if selected { TEXT } else { MUTE },
            );
        }
        self.surface(
            r(24, 348, 672, 38),
            14,
            WELL,
            Some(GLASS_RIM),
            Some(Command::Open(Screen::Settings)),
        );
        self.center(
            r(30, 348, 660, 38),
            l.t("← 설정", "← Settings", "← 設定", "← 设置"),
            23,
            true,
            MUTE,
        );
    }
    fn history(&mut self, m: &Menu, v: &View, l: Lang) {
        let lines = v.history.recent(200);
        let per_page = 4;
        let pages = lines.len().saturating_sub(1) / per_page + 1;
        let page = m.history_page.min(pages.saturating_sub(1));
        self.icon_button(
            r(24, 92, 55, 42),
            Icon::Back,
            page.checked_sub(1).map(|_| Command::HistoryPage(-1)),
        );
        self.center(
            r(88, 92, 552, 42),
            l.t("번역 기록", "Translation history", "翻訳履歴", "翻译记录"),
            28,
            true,
            TEXT,
        );
        self.icon_button(
            r(648, 92, 48, 42),
            Icon::Next,
            (page + 1 < pages).then_some(Command::HistoryPage(1)),
        );
        let start = page * per_page;
        for (i, line) in lines.iter().rev().skip(start).take(per_page).enumerate() {
            let y = 146 + i as i32 * 58;
            let outbound = line.direction == "outbound";
            self.surface(
                r(24, y, 672, 52),
                14,
                if outbound { ACTIVE_TINT } else { PLATTER },
                Some(if outbound { BLUE } else { GLASS_RIM }),
                None,
            );
            self.label(
                r(36, y + 2, 96, 26),
                &line.clock,
                18,
                false,
                if outbound { SKY } else { GREEN },
            );
            self.label(
                r(36, y + 25, 96, 24),
                if outbound {
                    l.t("내 말", "Me", "自分", "我的语音")
                } else {
                    l.t("상대", "Them", "相手", "对方")
                },
                17,
                false,
                MUTE,
            );
            let speaker = if line.speaker.is_empty() {
                String::new()
            } else {
                format!(
                    "{} {} · ",
                    l.t("화자", "Speaker", "話者", "说话人"),
                    line.speaker
                )
            };
            let text = if !line.original.trim().is_empty()
                && line.original.trim() != line.translated.trim()
            {
                format!("{speaker}{}\n{}", line.original, line.translated)
            } else {
                format!("{speaker}{}", line.translated)
            };
            self.label(r(138, y + 1, 546, 50), &text, 18, outbound, TEXT);
        }
        if lines.is_empty() {
            self.center(
                r(24, 180, 672, 80),
                l.t(
                    "저장된 번역이 없습니다",
                    "No saved translations",
                    "保存された翻訳はありません",
                    "暂无保存的翻译",
                ),
                25,
                false,
                MUTE,
            );
        }
    }
    pub(super) fn body(&mut self, screen: Screen, m: &Menu, v: &View, l: Lang) {
        match screen {
            Screen::Live => self.live(v, l),
            Screen::Settings => self.settings(v, l),
            Screen::Placement => self.placement(m, v, l),
            Screen::Captions => self.captions(v, l),
            Screen::Microphones => self.microphones(m, v, l),
            Screen::Voice { page } => self.voice(v, l, page),
            Screen::Languages { inbound, page } => self.languages(v, l, inbound, page),
            Screen::Interface => self.interface(l),
            Screen::History => self.history(m, v, l),
            Screen::Engines { inbound } => self.engines(v, l, inbound),
        }
    }
    pub fn build(m: &Menu, v: &View, l: Lang) -> Self {
        let mut layout = Self::default();
        layout.header(m, v, l);
        layout.body(m.screen, m, v, l);
        layout.footer(m.screen, l);
        layout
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
    fn watch_targets_match_their_drawn_bounds_on_every_page() {
        let mut menu = Menu::default();
        menu.names = (1..=7).map(|i| format!("Mic {i}")).collect();
        for lang in [Lang::Ko, Lang::En, Lang::Ja, Lang::Zh] {
            for screen in [
                Screen::Live,
                Screen::Settings,
                Screen::Placement,
                Screen::Captions,
                Screen::Microphones,
                Screen::Interface,
                Screen::Voice { page: 0 },
                Screen::Languages {
                    inbound: true,
                    page: 0,
                },
                Screen::History,
                Screen::Engines { inbound: false },
                Screen::Engines { inbound: true },
            ] {
                menu.screen = screen;
                let layout = Layout::build(&menu, &view(), lang);
                for part in &layout.parts {
                    if let Part::Surface {
                        rect: b,
                        command: Some(cmd),
                        ..
                    } = part
                    {
                        let hit =
                            |x: f32, y: f32| layout.hit(x / WIDTH as f32, 1. - y / HEIGHT as f32);
                        assert_eq!(
                            hit((b.x + b.w / 2) as f32, (b.y + b.h / 2) as f32),
                            Some(cmd)
                        );
                        assert_ne!(hit(b.x as f32 + 0.1, b.y as f32 + 0.1), Some(cmd));
                        assert!(b.x >= 0 && b.y >= 0 && b.x + b.w <= WIDTH && b.y + b.h <= HEIGHT);
                    }
                }
                assert!(layout.hit(0.5, 0.5 / HEIGHT as f32).is_none());
            }
        }
    }
    #[test]
    fn both_panels_route_volume_and_paged_monitor_choices() {
        let mut v = view();
        v.outputs = (1..=6).map(|i| format!("Headset {i}")).collect();
        for dashboard in [false, true] {
            let mut menu = Menu::default();
            menu.press(Command::Open(Screen::Voice { page: 0 }), &v, dashboard);
            let target = |m: &Menu, x: f32, y: f32| {
                if dashboard {
                    super::super::dashboard::layout(m, &v, Lang::Ko)
                        .target_pixel(x + 232., y + 29.)
                        .map(|(_, cmd)| cmd.clone())
                } else {
                    Layout::build(m, &v, Lang::Ko)
                        .target_pixel(x, y)
                        .map(|(_, cmd)| cmd.clone())
                }
            };
            for (x, step) in [(430., -10), (660., 10)] {
                let cmd = target(&menu, x, 120.).unwrap();
                assert!(
                    matches!(menu.press(cmd, &v, dashboard), Some(Action::VoiceVolume(n)) if n == step)
                );
            }
            let cmd = target(&menu, 665., 180.).unwrap();
            menu.press(cmd, &v, dashboard);
            let cmd = target(&menu, 150., 276.).unwrap();
            assert!(
                matches!(menu.press(cmd, &v, dashboard), Some(Action::VoiceMonitor(n)) if n == "Headset 4")
            );
            let cmd = target(&menu, 150., 232.).unwrap();
            assert!(
                matches!(menu.press(cmd, &v, dashboard), Some(Action::VoiceMonitor(n)) if n.is_empty())
            );
        }
    }
    #[test]
    fn console_mode_target_picker_and_settings_dispatch() {
        let mut menu = Menu::default();
        let mut v = view();
        v.cfg.data["provider"] = "openai".into();
        let layout = Layout::build(&menu, &v, Lang::Ko);
        let at = |x: f32, y: f32| {
            layout
                .hit(x / WIDTH as f32, 1. - y / HEIGHT as f32)
                .cloned()
        };
        assert!(at(360., 206.).is_none());
        assert_eq!(at(120., 206.), Some(Command::Lane(0)));
        assert_eq!(at(480., 206.), Some(Command::Lane(1)));
        assert!(matches!(
            menu.press(at(568., 125.).unwrap(), &v, false),
            Some(Action::TextOnly(true))
        ));
        assert!(matches!(
            menu.press(at(604., 47.).unwrap(), &v, false),
            Some(Action::StartSession)
        ));
        menu.press(at(550., 292.).unwrap(), &v, false);
        assert!(matches!(
            menu.screen,
            Screen::Languages { inbound: true, .. }
        ));
        let list = available(&v, true);
        assert!(
            list.iter()
                .all(|code| crate::provider::supports_target("openai", code))
        );
        let picker = Layout::build(&menu, &v, Lang::Ko);
        let cmd = picker
            .hit(100. / WIDTH as f32, 1. - 185. / HEIGHT as f32)
            .unwrap()
            .clone();
        assert!(
            matches!(menu.press(cmd,&v,false),Some(Action::SubtitleLanguage(code)) if code==list[0])
        );
        assert_eq!(menu.screen, Screen::Live);
        menu.press(Command::Open(Screen::Placement), &v, false);
        menu.press(Command::Edit(Panel::Captions), &v, false);
        assert_eq!(menu.edit, Some(Panel::Captions));
        menu.press(Command::Open(Screen::Settings), &v, false);
        assert!(menu.edit.is_none());
        assert!(matches!(
            menu.press(Command::Interface("ja"), &v, false),
            Some(Action::Interface("ja"))
        ));
        assert!(matches!(
            menu.press(Command::SpeakerContext, &v, false),
            Some(Action::SpeakerContext)
        ));
    }
}
