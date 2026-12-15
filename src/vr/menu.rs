use super::{DisplayChange, Panel, View, wrist::Screen};
use crate::{
    audio::mic_search::{Found, Search},
    osc::Action,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Open(Screen),
    ToggleConsole,
    CloseConsole,
    OpenConsoleAt(Screen),
    OpenReview,
    Session,
    Lane(usize),
    TextOnly(bool),
    ToggleChatbox,
    ToggleReview,
    ToggleReviewAutoSend,
    ReviewBackend(&'static str),
    ReviewWidth(i32),
    ReviewDecision(String, bool),
    ToggleOscStreaming,
    ToggleOscShowSource,
    ToggleChatboxReader,
    ScanChatbox,
    ChatboxMode(&'static str),
    ChatboxInterval(i32),
    ChatboxOcrLang(&'static str),
    Original,
    CaptionLines(i32),
    CaptionHold(i32),
    Font(i32),
    SpeakerContext,
    Volume(i32),
    Monitor(String),
    SpeechFilter(bool),
    Nemotron(bool),
    List,
    Listen,
    Pick(String),
    More(i32),
    Edit(Panel),
    Reset(Panel),
    ToggleWristAutoHide,
    ToggleWristHand,
    Target(bool, String),
    Engine(bool, &'static str),
    Interface(&'static str),
    HistoryPage(i32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MicStatus {
    Ready,
    Loading,
    Listening,
    NoSpeech,
    Unavailable,
}

pub struct Menu {
    /// Active VR Console tab/screen — shared & synchronized across In-World Popup & SteamVR Dashboard.
    pub screen: Screen,
    /// Whether the In-World Floating VR Console Popup (`vrclt.rust.console`) is open.
    pub console_open: bool,
    /// Active 3D handle-editing panel (`Panel::Wrist | Panel::Console | Panel::Captions`).
    pub edit: Option<Panel>,
    pub dirty: bool,
    pub(super) mic_level: f32,
    pub(super) lang_return: Screen,
    pub(super) names: Vec<String>,
    pub(super) mic_page: usize,
    pub(super) mic: MicStatus,
    pub(super) detected: Option<String>,
    pub(super) history_page: usize,
    search: Option<Search>,
}
impl Default for Menu {
    fn default() -> Self {
        Self {
            screen: Screen::Live,
            console_open: false,
            edit: None,
            dirty: true,
            mic_level: 0.,
            lang_return: Screen::Live,
            names: vec![],
            mic_page: 0,
            mic: MicStatus::Ready,
            detected: None,
            history_page: 0,
            search: None,
        }
    }
}
impl Menu {
    fn open_screen(&mut self, screen: Screen) {
        if matches!(screen, Screen::Languages { .. })
            && !matches!(self.screen, Screen::Languages { .. })
        {
            self.lang_return = self.screen;
        }
        if self.screen != screen {
            self.screen = screen;
            if self.screen != Screen::Microphones {
                self.search = None;
                self.mic = MicStatus::Ready;
            }
            if screen != Screen::Placement {
                self.edit = None;
            }
            if screen == Screen::Microphones && self.search.is_none() {
                self.load(false);
            }
            if screen == Screen::History {
                self.history_page = 0;
            }
        }
    }

    pub fn press(&mut self, cmd: Command, view: &View, dashboard: bool) -> Option<Action> {
        self.dirty = true;
        match cmd {
            Command::Open(screen) => {
                self.open_screen(screen);
            }
            Command::ToggleConsole => {
                self.console_open = !self.console_open;
                if !self.console_open && self.edit == Some(Panel::Console) {
                    self.edit = None;
                }
            }
            Command::CloseConsole => {
                self.console_open = false;
                if self.edit == Some(Panel::Console) {
                    self.edit = None;
                }
            }
            Command::OpenConsoleAt(screen) => {
                if !dashboard {
                    self.console_open = true;
                }
                self.open_screen(screen);
            }
            Command::OpenReview => {
                if !dashboard {
                    self.console_open = true;
                }
                self.open_screen(Screen::ReviewSettings);
            }
            Command::TextOnly(false) if view.cable != crate::setup::Cable::Ready => {
                if !dashboard {
                    self.console_open = true;
                }
                self.open_screen(Screen::Voice { page: 0 });
                return None;
            }
            Command::TextOnly(on) => return Some(Action::TextOnly(on)),
            Command::Session => return Some(Action::ToggleSession),
            Command::Lane(0) => return Some(Action::ToggleTranslation),
            Command::Lane(1) => return Some(Action::ToggleSubtitles),
            Command::Lane(_) => {}
            Command::ToggleChatbox => return Some(Action::ToggleChatbox),
            Command::ToggleReview => return Some(Action::ToggleReview),
            Command::ToggleReviewAutoSend => return Some(Action::ToggleReviewAutoSend),
            Command::ReviewBackend(backend) => {
                return Some(Action::SetReviewBackend(backend.into()));
            }
            Command::ReviewWidth(delta_cm) => {
                let current = (view.cfg.n("/review/width_m", 0.55) * 100.).round() as i32;
                let next = (current + delta_cm).clamp(35, 80) as f64 / 100.;
                return Some(Action::SetReviewWidth(next));
            }
            Command::ReviewDecision(id, approve) => {
                return Some(Action::ReviewDecision(id, approve));
            }
            Command::ToggleOscStreaming => return Some(Action::ToggleOscStreaming),
            Command::ToggleOscShowSource => return Some(Action::ToggleOscShowSource),
            Command::ToggleChatboxReader => return Some(Action::ToggleChatboxReader),
            Command::ScanChatbox => return Some(Action::ScanChatbox),
            Command::ChatboxMode(mode) => return Some(Action::SetChatboxReaderMode(mode.into())),
            Command::ChatboxInterval(delta_tenths) => {
                let current = (view.cfg.chatbox_reader_interval_sec() * 10.).round() as i32;
                let next = (current + delta_tenths).clamp(10, 100) as f64 / 10.;
                return Some(Action::SetChatboxReaderInterval(next));
            }
            Command::ChatboxOcrLang(lang) => return Some(Action::SetChatboxOcrLang(lang.into())),
            Command::Original => return Some(Action::CaptionDisplay(DisplayChange::Original)),
            Command::CaptionLines(step) => {
                return Some(Action::CaptionDisplay(DisplayChange::Lines(step)));
            }
            Command::CaptionHold(step) => {
                return Some(Action::CaptionDisplay(DisplayChange::HoldSec(step)));
            }
            Command::Font(step) => return Some(Action::CaptionDisplay(DisplayChange::Font(step))),
            Command::SpeakerContext => return Some(Action::SpeakerContext),
            Command::Volume(step) => return Some(Action::VoiceVolume(step)),
            Command::Monitor(name) => return Some(Action::VoiceMonitor(name)),
            Command::SpeechFilter(inbound) => return Some(Action::SpeechFilter(inbound)),
            Command::Nemotron(inbound) => return Some(Action::Nemotron(inbound)),
            Command::List => self.load(false),
            Command::Listen => {
                if self.mic == MicStatus::Listening {
                    self.search = None;
                    self.mic = MicStatus::Ready;
                } else {
                    self.load(true);
                }
            }
            Command::Pick(id) => {
                self.search = None;
                self.mic = MicStatus::Ready;
                self.detected = None;
                return Some(Action::Microphone(id));
            }
            Command::More(step) => {
                self.mic_page = self
                    .mic_page
                    .saturating_add_signed(step as isize)
                    .min(self.names.len().saturating_sub(1) / 4);
            }
            Command::Edit(panel) => {
                self.edit = (self.edit != Some(panel)).then_some(panel);
            }
            Command::Reset(_) => {}
            Command::ToggleWristAutoHide => return Some(Action::ToggleWristAutoHide),
            Command::ToggleWristHand => return Some(Action::ToggleWristHand),
            Command::Target(inbound, code) => {
                if crate::provider::supports_target(view.cfg.engine(inbound), &code) {
                    let back = self.lang_return;
                    self.open_screen(back);
                    return Some(if inbound {
                        Action::SubtitleLanguage(code)
                    } else {
                        Action::Language(code)
                    });
                }
            }
            Command::Engine(inbound, engine) => {
                return Some(Action::Engine(inbound, engine.into()));
            }
            Command::Interface(code) => return Some(Action::Interface(code)),
            Command::HistoryPage(step) => {
                self.history_page = self.history_page.saturating_add_signed(step as isize);
            }
        }
        None
    }
    fn load(&mut self, listen: bool) {
        self.detected = None;
        self.search = Some(Search::start(listen));
        self.mic = if listen {
            MicStatus::Listening
        } else {
            MicStatus::Loading
        };
    }
    pub fn poll(&mut self) -> Option<Action> {
        use std::sync::mpsc::TryRecvError;
        let result = match self.search.as_ref()?.result.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("scan stopped")),
        };
        self.search = None;
        self.finish_search(result)
    }
    fn finish_search(&mut self, result: anyhow::Result<Found>) -> Option<Action> {
        self.dirty = true;
        self.mic = MicStatus::Ready;
        match result {
            Ok(Found::Devices(names)) => {
                self.names = names;
                self.mic_page = 0;
            }
            Ok(Found::Speaking(Some(name))) => {
                let i = self
                    .names
                    .iter()
                    .position(|n| n == &name)
                    .unwrap_or_else(|| {
                        self.names.push(name.clone());
                        self.names.len() - 1
                    });
                self.mic_page = i / 4;
                self.detected = Some(name.clone());
                return Some(Action::Microphone(name));
            }
            Ok(Found::Speaking(None)) => self.mic = MicStatus::NoSpeech,
            Err(_) => self.mic = MicStatus::Unavailable,
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    #[test]
    fn unavailable_voice_mode_opens_help_inside_unified_console() {
        use crate::setup::Cable;
        let mut view = View {
            cfg: Default::default(),
            outputs: vec![],
            routes: [None, None],
            running: true,
            cable: Cable::Missing,
            history: Arc::new(crate::history::TranslationHistory::open(
                std::env::temp_dir().join("vrclt-test-menu.sqlite3"),
            )),
            review: None,
        };
        let mut menu = Menu::default();
        for state in [Cable::Missing, Cable::Inactive, Cable::Unknown] {
            view.cable = state;
            for dashboard in [false, true] {
                menu.console_open = false;
                menu.press(Command::Open(Screen::Live), &view, dashboard);
                assert!(
                    menu.press(Command::TextOnly(false), &view, dashboard)
                        .is_none()
                );
                assert_eq!(menu.screen, Screen::Voice { page: 0 });
                assert_eq!(menu.console_open, !dashboard);
                assert!(matches!(
                    menu.press(Command::TextOnly(true), &view, dashboard),
                    Some(Action::TextOnly(true))
                ));
            }
        }
        view.cable = Cable::Ready;
        assert!(matches!(
            menu.press(Command::TextOnly(false), &view, false),
            Some(Action::TextOnly(false))
        ));
    }
    #[test]
    fn microphone_picker_routes_manual_default_and_detected_inputs() {
        let view = View {
            cable: crate::setup::Cable::Ready,
            cfg: Default::default(),
            running: true,
            routes: [None, None],
            outputs: vec![],
            history: Arc::new(crate::history::TranslationHistory::open(
                std::env::temp_dir().join("vrclt-test-menu.sqlite3"),
            )),
            review: None,
        };
        let mut menu = Menu {
            screen: Screen::Microphones,
            ..Default::default()
        };
        let names = (1..=6).map(|i| format!("Headset {i}")).collect();
        assert!(menu.finish_search(Ok(Found::Devices(names))).is_none());
        assert_eq!(menu.names.len(), 6);
        menu.press(Command::More(1), &view, false);
        assert_eq!(menu.mic_page, 1);
        let pick = Command::Pick(menu.names[5].clone());
        assert!(
            matches!(menu.press(pick, &view, false), Some(Action::Microphone(n)) if n == "Headset 6")
        );
        assert!(
            matches!(menu.finish_search(Ok(Found::Speaking(Some("New microphone".into())))), Some(Action::Microphone(n)) if n == "New microphone")
        );
        assert_eq!(menu.detected.as_deref(), Some("New microphone"));
        assert!(menu.finish_search(Ok(Found::Speaking(None))).is_none());
        assert!(
            matches!(menu.press(Command::Pick(String::new()), &view, false), Some(Action::Microphone(n)) if n.is_empty())
        );
    }
}
