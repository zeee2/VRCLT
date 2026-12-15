mod checkup;
mod subtitles;
use crate::{
    audio,
    captions::Row,
    config::{CHATBOX_READER_MODES, Config, ENGINES, GEMINI_MODELS, KAGI_MODELS, LLM_STYLES},
    history::{HistoryLine, TranslationHistory},
    labels::{LANGUAGES, Lang, engine_name, lang_name},
    osc::{self, Action},
    platform,
    review::{PreReview, Prompt, Review, TIMEOUT_SECS},
    runtime::{Caption, Route},
    setup::Cable,
    theme::*,
};
use eframe::egui::*;
use parking_lot::Mutex;
use std::{
    collections::{HashSet, VecDeque},
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{runtime::Runtime, task::JoinHandle};
use tray_icon::{
    MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};

const TRAY_OPEN: &str = "tray.open";
const TRAY_SESSION: &str = "tray.session";
const TRAY_TRANSLATE: &str = "tray.translate";
const TRAY_SUBTITLES: &str = "tray.subtitles";
const TRAY_HISTORY: &str = "tray.history";
const TRAY_SETTINGS: &str = "tray.settings";
const TRAY_QUIT: &str = "tray.quit";

pub(super) const TAB_APP: usize = 0;
pub(super) const TAB_ENGINE: usize = 1;
pub(super) const TAB_CAPTIONS: usize = 2;
pub(super) const TAB_REVIEW: usize = 3;
pub(super) const TAB_CHATBOX: usize = 4;
pub(super) const TAB_AUDIO: usize = 5;

struct TrayMenu {
    open: MenuItem,
    session: MenuItem,
    translate: CheckMenuItem,
    subtitles: CheckMenuItem,
    history: MenuItem,
    settings: MenuItem,
    quit: MenuItem,
    last_state: Option<(Lang, bool, bool, bool)>,
}

impl TrayMenu {
    fn open_label(l: Lang) -> &'static str {
        l.t("VRCLT 열기", "Open VRCLT", "VRCLT を開く", "打开 VRCLT")
    }
    fn session_label(l: Lang, running: bool) -> &'static str {
        if running {
            l.t("통역 일시 중지", "Stop session", "通訳を停止", "停止翻译")
        } else {
            l.t("통역 시작", "Start session", "通訳を開始", "开始翻译")
        }
    }
    fn translate_label(l: Lang) -> &'static str {
        l.t(
            "음성 번역 켜기",
            "Speech translation",
            "音声翻訳",
            "语音翻译",
        )
    }
    fn subtitles_label(l: Lang) -> &'static str {
        l.t("자막 켜기", "Live captions", "ライブ字幕", "实时字幕")
    }
    fn history_label(l: Lang) -> &'static str {
        l.t("번역 기록", "History", "履歴", "历史记录")
    }
    fn settings_label(l: Lang) -> &'static str {
        l.t("설정", "Settings", "設定", "设置")
    }
    fn quit_label(l: Lang) -> &'static str {
        l.t("종료", "Quit", "終了", "退出")
    }
    fn new(l: Lang, running: bool, translate_on: bool, subtitles_on: bool) -> Option<(Self, Menu)> {
        let open = MenuItem::with_id(TRAY_OPEN, Self::open_label(l), true, None);
        let sep1 = PredefinedMenuItem::separator();
        let session = MenuItem::with_id(TRAY_SESSION, Self::session_label(l, running), true, None);
        let translate = CheckMenuItem::with_id(
            TRAY_TRANSLATE,
            Self::translate_label(l),
            true,
            translate_on,
            None,
        );
        let subtitles = CheckMenuItem::with_id(
            TRAY_SUBTITLES,
            Self::subtitles_label(l),
            true,
            subtitles_on,
            None,
        );
        let sep2 = PredefinedMenuItem::separator();
        let history = MenuItem::with_id(TRAY_HISTORY, Self::history_label(l), true, None);
        let settings = MenuItem::with_id(TRAY_SETTINGS, Self::settings_label(l), true, None);
        let sep3 = PredefinedMenuItem::separator();
        let quit = MenuItem::with_id(TRAY_QUIT, Self::quit_label(l), true, None);
        let menu = Menu::with_items(&[
            &open, &sep1, &session, &translate, &subtitles, &sep2, &history, &settings, &sep3,
            &quit,
        ])
        .ok()?;
        Some((
            Self {
                open,
                session,
                translate,
                subtitles,
                history,
                settings,
                quit,
                last_state: Some((l, running, translate_on, subtitles_on)),
            },
            menu,
        ))
    }
    fn sync(&mut self, l: Lang, running: bool, translate_on: bool, subtitles_on: bool) {
        let next = (l, running, translate_on, subtitles_on);
        if self.last_state == Some(next) {
            return;
        }
        self.open.set_text(Self::open_label(l));
        self.session.set_text(Self::session_label(l, running));
        self.translate.set_text(Self::translate_label(l));
        self.translate.set_checked(translate_on);
        self.subtitles.set_text(Self::subtitles_label(l));
        self.subtitles.set_checked(subtitles_on);
        self.history.set_text(Self::history_label(l));
        self.settings.set_text(Self::settings_label(l));
        self.quit.set_text(Self::quit_label(l));
        self.last_state = Some(next);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Live,
    History,
    Setup(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LogFilter {
    All,
    Sent,
    Received,
    Chatbox,
    System,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HistoryFilter {
    All,
    Sent,
    Received,
    Chatbox,
}

enum ChatEntry {
    Caption {
        at: Instant,
        channel: LogFilter,
        outbound: bool,
        row: Row,
    },
    System {
        at: Instant,
        clock: String,
        text: String,
    },
}

struct SystemEntry {
    at: Instant,
    clock: String,
    text: String,
}

struct TypedResult {
    original: String,
    translation: String,
    source: String,
    pre_review: Option<PreReview>,
}

fn now_clock() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let dt = time::OffsetDateTime::from_unix_timestamp(secs)
        .unwrap_or(time::OffsetDateTime::UNIX_EPOCH)
        .to_offset(time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC));
    format!("{:02}:{:02}", dt.hour(), dt.minute())
}

fn normalize_ocr_option(raw: &str) -> &'static str {
    if raw.trim().is_empty() || raw.trim().eq_ignore_ascii_case("auto") {
        "auto"
    } else {
        "configured"
    }
}

pub(super) fn review_uses_kagi(cfg: &Config) -> bool {
    match cfg.review_backend() {
        "kagi" => true,
        "llm" => false,
        _ => !cfg.use_llm(false),
    }
}

pub struct Studio {
    cfg: Config,
    draft: Config,
    path: PathBuf,
    page: Page,
    last_setup_step: usize,
    lang: Lang,
    checks: checkup::Checkup,
    osc_health: Arc<std::sync::atomic::AtomicU8>,
    installer: Option<Receiver<anyhow::Result<()>>>,
    running: bool,
    pending_volume: Option<(i32, Instant)>,
    rt: Runtime,
    routes: [Option<Route>; 2],
    past_captions: [VecDeque<(Instant, Caption)>; 2],
    system_log: VecDeque<SystemEntry>,
    conversation_cleared_at: Option<Instant>,
    log_filter: LogFilter,
    history_filter: HistoryFilter,
    typed_input: String,
    typed_rx: Option<Receiver<Result<TypedResult, String>>>,
    show_keys: HashSet<String>,
    adv_open: [bool; 6],
    echo: Arc<Mutex<Option<Instant>>>,
    events: Receiver<Action>,
    tx: Sender<Action>,
    osc: Option<JoinHandle<()>>,
    chatbox: Option<osc::Chatbox>,
    chatbox_reader: Option<crate::chatbox_reader::ChatboxReader>,
    chatbox_lane: Option<Arc<crate::runtime::Lane>>,
    review: Option<Arc<Review>>,
    last_review: Option<Prompt>,
    history: Arc<TranslationHistory>,
    history_day: String,
    history_lines: Vec<HistoryLine>,
    history_days: Vec<String>,
    history_more: bool,
    history_sequence: u64,
    history_error: String,
    settings_search: String,
    focus_settings_search: bool,
    search_modal: bool,
    help_modal: bool,
    devices_rx: Option<Receiver<anyhow::Result<crate::setup::Environment>>>,
    devices: crate::setup::Environment,
    devices_ready: bool,
    error: String,
    load_error: bool,
    exiting: bool,
    about: bool,
    voice_help: bool,
    voices: crate::voices::Voices,
    held: bool,
    tray: Option<TrayIcon>,
    tray_menu: Option<TrayMenu>,
    overlay: subtitles::DesktopOverlay,
    vr: Option<crate::vr::Vr>,
    hotkeys: Option<crate::hotkeys::Hotkeys>,
}

impl Studio {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        path: PathBuf,
        profile: Option<String>,
        icon: IconData,
    ) -> Self {
        let ctx = &cc.egui_ctx;
        platform::register_console(cc);
        setup(ctx);
        let config = Config::load(&path);
        let error = config
            .as_ref()
            .err()
            .map(|e| format!("{}  ({})", e, path.display()))
            .unwrap_or_default();
        let mut cfg = config.unwrap_or_default();
        if !path.exists() && cfg.key("gemini").is_empty() {
            cfg.data["provider"] = "soniox".into();
        }
        if let Some(mode) = profile {
            cfg.profile(&mode);
        }
        let current_yolox = cfg.s("/chatbox_reader/yolox_model_path").to_owned();
        if current_yolox.is_empty()
            || !std::path::Path::new(&current_yolox).is_file()
            || current_yolox.ends_with(crate::yolox::LEGACY_MODEL_NAME)
        {
            let auto_model = crate::yolox::auto_select_model_path(Some(&path));
            cfg.data["chatbox_reader"]["yolox_model_path"] =
                auto_model.to_string_lossy().into_owned().into();
        }
        let locale = platform::locale();
        let lang = Lang::new(if cfg.s("/ui/lang").is_empty() {
            &locale
        } else {
            cfg.s("/ui/lang")
        });
        apply_scripts(ctx, Scripts::of(&cfg, lang));
        let first =
            !path.exists() || (!cfg.b("/meta/setup_done") && cfg.key(cfg.engine(false)).is_empty());
        let (tx, events) = mpsc::channel();
        let (notify, paint) = (tx.clone(), ctx.clone());
        TrayIconEvent::set_event_handler(Some(move |e| match e {
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
            | TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            } => {
                let _ = notify.send(Action::Show);
                platform::show_console(&paint);
            }
            _ => {}
        }));
        let (menu_tx, menu_ctx) = (tx.clone(), ctx.clone());
        MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
            let action = match e.id.as_ref() {
                TRAY_OPEN => Some((Action::Show, true)),
                TRAY_SESSION => Some((Action::ToggleSession, false)),
                TRAY_TRANSLATE => Some((Action::ToggleTranslation, false)),
                TRAY_SUBTITLES => Some((Action::ToggleSubtitles, false)),
                TRAY_HISTORY => Some((Action::OpenPage(1), true)),
                TRAY_SETTINGS => Some((Action::OpenPage(2), true)),
                TRAY_QUIT => Some((Action::Quit, false)),
                _ => None,
            };
            if let Some((action, show)) = action {
                let _ = menu_tx.send(action);
                if show {
                    platform::show_console(&menu_ctx);
                } else {
                    platform::wake_console(&menu_ctx);
                }
            }
        }));
        let (tray_menu, tray) = match TrayMenu::new(
            lang,
            false,
            cfg.translation_active(false),
            cfg.translation_active(true),
        ) {
            Some((tray_menu, popup)) => {
                let tray = tray_icon::Icon::from_rgba(icon.rgba, icon.width, icon.height)
                    .ok()
                    .and_then(|icon| {
                        TrayIconBuilder::new()
                            .with_icon(icon)
                            .with_tooltip("VRCLT")
                            .with_menu_on_left_click(false)
                            .with_menu(Box::new(popup))
                            .build()
                            .ok()
                    });
                let tray_menu = tray.is_some().then_some(tray_menu);
                (tray_menu, tray)
            }
            None => (None, None),
        };
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("async runtime");
        let overlay = subtitles::DesktopOverlay::load(&path);
        let mut app = Self {
            draft: cfg.clone(),
            cfg,
            path,
            page: Page::Live,
            last_setup_step: TAB_ENGINE,
            lang,
            checks: Default::default(),
            osc_health: Default::default(),
            installer: None,
            running: false,
            pending_volume: None,
            rt,
            routes: [None, None],
            past_captions: Default::default(),
            system_log: VecDeque::new(),
            conversation_cleared_at: None,
            log_filter: LogFilter::All,
            history_filter: HistoryFilter::All,
            typed_input: String::new(),
            typed_rx: None,
            show_keys: HashSet::new(),
            adv_open: [false; 6],
            echo: Arc::default(),
            events,
            tx,
            osc: None,
            chatbox: None,
            chatbox_reader: None,
            chatbox_lane: None,
            review: None,
            last_review: None,
            history: Arc::new(TranslationHistory::default()),
            history_day: String::new(),
            history_lines: Vec::new(),
            history_days: Vec::new(),
            history_more: false,
            history_sequence: 0,
            history_error: String::new(),
            settings_search: String::new(),
            focus_settings_search: false,
            search_modal: false,
            help_modal: false,
            devices_rx: None,
            devices: Default::default(),
            devices_ready: false,
            load_error: !error.is_empty(),
            error,
            exiting: false,
            about: false,
            voice_help: false,
            voices: Default::default(),
            held: false,
            tray,
            tray_menu,
            overlay,
            vr: None,
            hotkeys: None,
        };
        app.discover(ctx);
        if !first && !app.load_error && Self::validate(&app.cfg, app.lang, app.cable()).is_ok() {
            app.start(ctx);
        } else if !app.load_error {
            app.start_vr(ctx);
            app.sync_chatbox_reader(ctx);
        }
        app
    }
    fn push_system_log(&mut self, text: impl Into<String>) {
        self.system_log.push_back(SystemEntry {
            at: Instant::now(),
            clock: now_clock(),
            text: text.into(),
        });
        while self.system_log.len() > 40 {
            self.system_log.pop_front();
        }
    }
    fn discover(&mut self, ctx: &Context) {
        let (tx, rx) = mpsc::channel();
        self.devices_rx = Some(rx);
        self.checks.last_scan = Some(Instant::now());
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _ = tx.send(audio::devices());
            ctx.request_repaint();
        });
    }
    fn cable(&self) -> Cable {
        if self.devices_ready {
            self.devices.cable()
        } else {
            Cable::Unknown
        }
    }
    fn choose_text_mode(&mut self, text: bool, ctx: &Context) {
        if !text && self.cable() != Cable::Ready {
            self.voice_help = true;
            if self.devices_rx.is_none() {
                self.discover(ctx);
            }
        } else {
            let mut cfg = self.cfg.clone();
            cfg.data["outbound"]["text_only"] = text.into();
            if text && cfg.s("/app/mode") == "vrchat" {
                cfg.data["outbound"]["chatbox"] = true.into();
            }
            if self.save(cfg) {
                self.draft.data["outbound"]["text_only"] =
                    self.cfg.data["outbound"]["text_only"].clone();
                self.draft.data["outbound"]["chatbox"] =
                    self.cfg.data["outbound"]["chatbox"].clone();
                self.route(0, ctx);
            }
        }
    }
    fn setup_page(&mut self, n: usize) {
        let n = n.min(TAB_AUDIO);
        if !matches!(self.page, Page::Setup(_)) {
            self.flush_volume();
            self.draft = self.cfg.clone();
        }
        self.last_setup_step = n;
        self.page = Page::Setup(n);
    }
    fn sync_tray(&mut self) {
        if let Some(menu) = self.tray_menu.as_mut() {
            menu.sync(
                self.lang,
                self.running,
                self.cfg.translation_active(false),
                self.cfg.translation_active(true),
            );
        }
    }
    fn search_tab_for_query(query: &str) -> usize {
        let q = query.trim().to_lowercase();
        if [
            "ocr",
            "yolox",
            "vision",
            "스캔",
            "scan",
            "챗박스 번역",
            "chatbox reader",
        ]
        .iter()
        .any(|w| q.contains(w))
        {
            TAB_CHATBOX
        } else if ["검수", "review", "kagi", "osc", "스트리밍", "자동 전송"]
            .iter()
            .any(|w| q.contains(w))
        {
            TAB_REVIEW
        } else if [
            "자막",
            "caption",
            "subtitle",
            "vad",
            "오버레이",
            "overlay",
            "hmd",
        ]
        .iter()
        .any(|w| q.contains(w))
        {
            TAB_CAPTIONS
        } else if [
            "mic",
            "마이크",
            "device",
            "cable",
            "audio",
            "장치",
            "음성",
            "필터",
            "nemotron",
            "볼륨",
            "모니터",
        ]
        .iter()
        .any(|w| q.contains(w))
        {
            TAB_AUDIO
        } else if [
            "app",
            "vrchat",
            "discord",
            "단축키",
            "hotkey",
            "언어",
            "트레이",
            "닫기",
            "steamvr",
        ]
        .iter()
        .any(|w| q.contains(w))
        {
            TAB_APP
        } else {
            TAB_ENGINE
        }
    }
    fn apply_settings_search(&mut self) {
        let query = self.settings_search.trim().to_owned();
        if query.is_empty() {
            return;
        }
        let page = Self::search_tab_for_query(&query);
        self.setup_page(page);
        self.search_modal = false;
        self.error.clear();
    }
    fn volume(&self) -> i32 {
        self.pending_volume
            .map_or_else(|| self.cfg.voice_volume(), |(v, _)| v)
    }
    fn preview_volume(&mut self, volume: i32) {
        let volume = volume.clamp(0, 200);
        self.pending_volume = Some((volume, Instant::now()));
        if let Some(route) = &self.routes[0] {
            route.lane.set_voice_volume(volume);
        }
    }
    fn flush_volume(&mut self) {
        let Some((volume, _)) = self.pending_volume.take() else {
            return;
        };
        let mut cfg = self.cfg.clone();
        cfg.data["outbound"]["tts_gain"] = (f64::from(volume) / 100.).into();
        if self.save(cfg) {
            self.draft.data["outbound"]["tts_gain"] = self.cfg.data["outbound"]["tts_gain"].clone();
            self.update_vr();
        } else if let Some(route) = &self.routes[0] {
            route.lane.set_voice_volume(self.cfg.voice_volume());
        }
    }
    fn change_monitor(&mut self, name: String) {
        if name == self.cfg.s("/outbound/monitor_device") {
            return;
        }
        let mut cfg = self.cfg.clone();
        cfg.data["outbound"]["monitor_device"] = name.clone().into();
        if self.save(cfg) {
            self.draft.data["outbound"]["monitor_device"] = name.into();
            if self.cable() == Cable::Ready
                && let Some(route) = &mut self.routes[0]
            {
                route.set_monitor(&self.cfg);
            }
            self.update_vr();
        }
    }
    fn save(&mut self, c: Config) -> bool {
        if self.load_error {
            return false;
        }
        match c.save(&self.path) {
            Ok(()) => {
                self.cfg = c;
                self.error.clear();
                true
            }
            Err(e) => {
                self.error = e.to_string();
                false
            }
        }
    }
    fn validate(c: &Config, l: Lang, cable: Cable) -> Result<(), (usize, String)> {
        if !c.b("/outbound/enabled")
            && !c.b("/inbound/enabled")
            && matches!(cable, Cable::Missing | Cable::Inactive)
        {
            return Err((
                TAB_APP,
                l.t(
                    "통역 방향을 하나 이상 선택하세요.",
                    "Select at least one direction.",
                    "通訳の方向を選んでください。",
                    "请至少选择一个翻译方向。",
                )
                .into(),
            ));
        }
        if c.translation_active(true) && c.s("/inbound/process").is_empty() {
            return Err((
                TAB_APP,
                l.t(
                    "자막을 받을 앱의 실행 파일 이름을 입력하세요.",
                    "Enter the app’s executable name.",
                    "対象アプリの実行ファイル名を入力してください。",
                    "请输入目标应用的可执行文件名。",
                )
                .into(),
            ));
        }
        let text_only = cable.text_only(c);
        let osc_active = c.b("/outbound/chatbox") || (c.s("/app/mode") == "vrchat" && text_only);
        let chatbox_review = c.translation_active(false) && c.b("/review/enabled") && osc_active;
        let kagi_for_review = review_uses_kagi(c);
        if chatbox_review && kagi_for_review && c.key("kagi").is_empty() {
            return Err((TAB_REVIEW, format!("Kagi Translate  —  {}", l.key_needed())));
        }
        if chatbox_review && c.review_backend() == "llm" && !c.llm_ready() {
            return Err((
                TAB_ENGINE,
                format!("{}  —  {}", engine_name("llm"), l.key_needed()),
            ));
        }
        for i in [false, true] {
            if c.translation_active(i) {
                let p = c.engine(i);
                let key = c.key(p);
                if key.is_empty() || key.contains("://") {
                    return Err((
                        TAB_ENGINE,
                        format!("{}  —  {}", engine_name(p), l.key_needed()),
                    ));
                }
                if c.use_kagi(i) && c.key("kagi").is_empty() {
                    return Err((TAB_ENGINE, format!("Kagi Translate  —  {}", l.key_needed())));
                }
                if c.use_llm(i) && !c.llm_ready() {
                    return Err((
                        TAB_ENGINE,
                        format!("{}  —  {}", engine_name("llm"), l.key_needed()),
                    ));
                }
                if p == "qwen"
                    && c.s("/qwen/base_url").is_empty()
                    && c.s("/qwen/endpoint") != "beijing"
                    && c.s("/qwen/workspace_id").is_empty()
                {
                    return Err((
                        TAB_ENGINE,
                        l.t(
                            "Qwen workspace ID가 필요합니다.",
                            "A Qwen workspace ID is required.",
                            "Qwen ワークスペース ID が必要です。",
                            "需要 Qwen 工作区 ID。",
                        )
                        .into(),
                    ));
                }
            }
        }
        Ok(())
    }
    fn save_session_settings(&mut self, cfg: Config) -> bool {
        let rebuild_vr = crate::vr::creation_settings_changed(&self.cfg, &cfg);
        if !self.save(cfg) {
            return false;
        }
        if rebuild_vr {
            self.vr.take();
        }
        true
    }
    fn sync_review_settings(&mut self) {
        if let Some(reviewer) = &self.review {
            let key = self.cfg.key("kagi");
            let model = self.cfg.kagi_model().to_owned();
            let target = self.cfg.s("/outbound/target_language").to_owned();
            let review_enabled = self.cfg.b("/review/enabled");
            let auto_send_if_ok = self.cfg.b("/review/auto_send_if_ok");
            let source_hint = self.resolved_source_hint();
            reviewer.configure(
                review_enabled,
                key,
                model,
                target,
                auto_send_if_ok,
                source_hint,
            );
            reviewer.set_backend(self.cfg.review_backend());
        }
    }
    fn resolved_source_hint(&self) -> String {
        let src = self.cfg.s("/outbound/source_language");
        if src.is_empty() {
            self.cfg.s("/inbound/target_language").to_owned()
        } else {
            src.to_owned()
        }
    }
    fn ensure_chatbox_and_review(&mut self, ctx: &Context, review_enabled: bool) -> Arc<Review> {
        let mut chat_cfg = self.cfg.clone();
        chat_cfg.data["outbound"]["text_only"] = self.cable().text_only(&self.cfg).into();
        let key = self.cfg.key("kagi");
        let model = self.cfg.kagi_model().to_owned();
        let target = self.cfg.s("/outbound/target_language").to_owned();
        let auto_send_if_ok = self.cfg.b("/review/auto_send_if_ok");
        let source_hint = self.resolved_source_hint();
        let chat = self
            .chatbox
            .get_or_insert_with(|| osc::Chatbox::start(self.rt.handle(), &chat_cfg));
        let reviewer = self.review.get_or_insert_with(|| {
            Arc::new(Review::new(
                review_enabled,
                key.clone(),
                model.clone(),
                target.clone(),
                auto_send_if_ok,
                source_hint.clone(),
                chat.approved(),
                Some(ctx.clone()),
            ))
        });
        reviewer.configure(
            review_enabled,
            key,
            model,
            target,
            auto_send_if_ok,
            source_hint,
        );
        reviewer.set_backend(self.cfg.review_backend());
        reviewer.clone()
    }
    fn retire_route(&mut self, i: usize) {
        if let Some(route) = self.routes[i].take() {
            let lane = route.lane.clone();
            drop(route);
            let mut transcript = lane.captions.lock();
            let past = &mut self.past_captions[i];
            past.extend(
                transcript
                    .history
                    .drain(..)
                    .map(|line| (line.started, line.caption)),
            );
            past.extend(transcript.pending.drain(..).map(|p| (p.started, p.caption)));
            past.drain(..past.len().saturating_sub(40));
        }
    }
    fn stop(&mut self) {
        let was_running = self.running;
        for i in 0..2 {
            self.retire_route(i);
        }
        if let Some(t) = self.osc.take() {
            t.abort();
        }
        self.hotkeys.take();
        self.chatbox.take();
        if let Some(reader) = &self.chatbox_reader {
            reader.reconfigure(self.cfg.clone(), self.chatbox_lane.clone());
        }
        if let Some(review) = self.review.take() {
            review.invalidate();
        }
        self.held = false;
        self.osc_health = Arc::default();
        self.running = false;
        if was_running {
            self.push_system_log(self.lang.t(
                "실시간 통역 세션이 중지되었습니다.",
                "Live translation session stopped.",
                "リアルタイム通訳セッションを停止しました。",
                "实时翻译会话已停止。",
            ));
        }
        self.update_vr();
    }
    fn start(&mut self, ctx: &Context) {
        if let Err((n, e)) = Self::validate(&self.cfg, self.lang, self.cable()) {
            self.start_vr(ctx);
            self.setup_page(n);
            self.error = e;
            return;
        }
        self.stop();
        self.echo = Arc::default();
        self.running = true;
        for i in 0..2 {
            if i == 0 && !self.devices_ready && self.devices_rx.is_some() {
                continue;
            }
            self.route(i, ctx);
        }
        if self.cfg.b("/control/enabled") {
            self.osc = Some(self.rt.spawn(osc::listen(
                self.osc_health.clone(),
                self.cfg.clone(),
                self.tx.clone(),
                ctx.clone(),
            )));
        }
        self.hotkeys = crate::hotkeys::Hotkeys::start(&self.cfg, self.tx.clone(), ctx.clone());
        self.sync_chatbox_reader(ctx);
        self.start_vr(ctx);
        let eng = engine_name(self.cfg.engine(false));
        let proc_name = self.cfg.s("/inbound/process");
        let msg = match self.lang {
            Lang::Ko => format!("{eng} 실시간 세션 시작됨 · {proc_name}"),
            Lang::Ja => format!("{eng} リアルタイムセッション開始 · {proc_name}"),
            Lang::Zh => format!("{eng} 实时会话已启动 · {proc_name}"),
            Lang::En => format!("{eng} live session started · {proc_name}"),
        };
        self.push_system_log(msg);
    }
    fn active_inbound_lane(&self) -> Option<&Arc<crate::runtime::Lane>> {
        self.routes[1]
            .as_ref()
            .map(|r| &r.lane)
            .or(self.chatbox_lane.as_ref())
    }
    fn ensure_chatbox_lane(&mut self, ctx: &Context) -> Arc<crate::runtime::Lane> {
        if let Some(route) = &self.routes[1] {
            return route.lane.clone();
        }
        if let Some(lane) = &self.chatbox_lane {
            return lane.clone();
        }
        let lane = Arc::new(crate::runtime::Lane::new(
            true,
            16000,
            false,
            ctx.clone(),
            None,
            Some(self.history.clone()),
        ));
        self.chatbox_lane = Some(lane.clone());
        self.update_vr();
        lane
    }
    fn sync_chatbox_reader(&mut self, ctx: &Context) {
        let lane = if self.cfg.b("/chatbox_reader/enabled") || self.chatbox_reader.is_some() {
            Some(self.ensure_chatbox_lane(ctx))
        } else {
            self.active_inbound_lane().cloned()
        };
        if let Some(reader) = &self.chatbox_reader {
            reader.reconfigure(self.cfg.clone(), lane);
        } else if self.cfg.b("/chatbox_reader/enabled") {
            self.chatbox_reader = Some(crate::chatbox_reader::ChatboxReader::start(
                self.rt.handle(),
                self.cfg.clone(),
                lane,
                ctx.clone(),
            ));
        }
    }
    fn trigger_chatbox_scan(&mut self, ctx: &Context) {
        let lane = Some(self.ensure_chatbox_lane(ctx));
        if let Some(reader) = &self.chatbox_reader {
            reader.reconfigure(self.cfg.clone(), lane);
            reader.trigger_scan();
        } else {
            let reader = crate::chatbox_reader::ChatboxReader::start(
                self.rt.handle(),
                self.cfg.clone(),
                lane,
                ctx.clone(),
            );
            reader.trigger_scan();
            self.chatbox_reader = Some(reader);
        }
    }
    fn start_vr(&mut self, ctx: &Context) {
        if self.vr.is_some() {
            self.update_vr();
            return;
        }
        self.vr = crate::vr::Vr::start(
            self.cfg.clone(),
            [
                self.routes[0].as_ref().map(|r| r.lane.clone()),
                self.active_inbound_lane().cloned(),
            ],
            self.running,
            self.devices.outputs.clone(),
            self.cable(),
            self.history.clone(),
            self.review.clone(),
            self.tx.clone(),
            ctx.clone(),
        );
    }
    fn route(&mut self, i: usize, ctx: &Context) {
        self.flush_volume();
        let inbound = i == 1;
        self.retire_route(i);
        let enabled = self.cfg.b(if inbound {
            "/inbound/enabled"
        } else {
            "/outbound/enabled"
        });
        let mut review = None;
        let cable = self.cable();
        if !inbound {
            let text_only = cable.text_only(&self.cfg);
            let wants_chatbox = self.running
                && enabled
                && (self.cfg.b("/outbound/chatbox")
                    || (self.cfg.s("/app/mode") == "vrchat" && text_only));
            if wants_chatbox {
                let review_enabled = self.cfg.b("/review/enabled");
                review = Some(self.ensure_chatbox_and_review(ctx, review_enabled));
            } else {
                self.chatbox.take();
                self.review = None;
            }
        }
        if self.running
            && let Some(route) =
                crate::runtime::AudioRoute::select(&self.cfg, inbound, self.held, &self.devices)
        {
            self.routes[i] = Some(Route::start(
                &self.rt,
                self.cfg.clone(),
                inbound,
                route,
                ctx.clone(),
                self.echo.clone(),
                review,
                Some(self.history.clone()),
            ));
        }
        if inbound {
            self.sync_chatbox_reader(ctx);
        }
        self.update_vr();
    }
    fn update_vr(&self) {
        if let Some(vr) = &self.vr {
            vr.update(
                self.cfg.clone(),
                [
                    self.routes[0].as_ref().map(|r| r.lane.clone()),
                    self.active_inbound_lane().cloned(),
                ],
                self.running,
                self.devices.outputs.clone(),
                self.cable(),
                self.history.clone(),
                self.review.clone(),
            );
        }
    }
    fn change_lane(&mut self, i: usize, path: &str, value: serde_json::Value, ctx: &Context) {
        let mut cfg = self.cfg.clone();
        if let Some(v) = cfg.data.pointer_mut(path) {
            if *v == value {
                return;
            }
            *v = value;
        }
        if self.save(cfg) {
            if self.page != Page::Live
                && let Some(draft) = self.draft.data.pointer_mut(path)
            {
                *draft = self.cfg.data.pointer(path).unwrap().clone();
            }
            if path.contains("language")
                && let Some(review) = &self.review
            {
                review.invalidate();
            }
            self.route(i, ctx);
        }
    }
    fn swap_languages(&mut self, ctx: &Context) {
        let my_lang = self.cfg.s("/inbound/target_language").to_owned();
        let target_lang = self.cfg.s("/outbound/target_language").to_owned();
        if my_lang == target_lang {
            return;
        }
        let mut cfg = self.cfg.clone();
        cfg.data["inbound"]["target_language"] = target_lang.clone().into();
        cfg.data["outbound"]["target_language"] = my_lang.clone().into();
        if self.save(cfg) {
            self.draft.data["inbound"]["target_language"] = target_lang.into();
            self.draft.data["outbound"]["target_language"] = my_lang.into();
            if let Some(review) = &self.review {
                review.invalidate();
            }
            self.route(0, ctx);
            self.route(1, ctx);
        }
    }
    fn toggle_sidebar_collapsed(&mut self) {
        let next = !self.cfg.b("/ui/sidebar_collapsed");
        let mut cfg = self.cfg.clone();
        cfg.data["ui"]["sidebar_collapsed"] = next.into();
        if self.save(cfg) {
            self.draft.data["ui"]["sidebar_collapsed"] = next.into();
        }
    }
    fn toggle_filter_option(&mut self, inbound: bool, model: bool) {
        let path = if model {
            Config::nemotron_path(inbound)
        } else {
            Config::speech_filter_path(inbound)
        };
        let mut cfg = self.cfg.clone();
        let enabled = !cfg.b(path);
        *cfg.data.pointer_mut(path).unwrap() = enabled.into();
        if self.save(cfg) {
            if let Some(draft) = self.draft.data.pointer_mut(path) {
                *draft = enabled.into();
            }
            if let Some(route) = &self.routes[usize::from(inbound)] {
                let option = if model {
                    &route.lane.nemotron
                } else {
                    &route.lane.speech_filter
                };
                option.store(enabled, std::sync::atomic::Ordering::Relaxed);
            }
            self.update_vr();
        }
    }
    fn set_interface_language(&mut self, code: &str) {
        let mut cfg = self.cfg.clone();
        cfg.data["ui"]["lang"] = code.into();
        if self.save(cfg) {
            self.lang = Lang::new(code);
            self.draft.data["ui"]["lang"] = code.into();
            self.update_vr();
        }
    }
    fn finish_setup(&mut self, ctx: &Context) {
        if let Err((n, e)) = Self::validate(&self.draft, self.lang, self.cable()) {
            self.error = e;
            self.page = Page::Setup(n);
            return;
        }
        self.draft.data["meta"]["setup_done"] = true.into();
        if self.save_session_settings(self.draft.clone()) {
            self.sync_review_settings();
            self.page = Page::Live;
            self.start(ctx);
        }
    }
    fn save_draft_only(&mut self, ctx: &Context) {
        if self.save_session_settings(self.draft.clone()) {
            self.sync_review_settings();
            self.sync_chatbox_reader(ctx);
            self.start_vr(ctx);
            self.page = Page::Live;
        }
    }
    fn send_typed_message(&mut self, ctx: &Context) {
        if self.typed_rx.is_some() {
            return;
        }
        let original = self.typed_input.trim().to_owned();
        if original.is_empty() {
            return;
        }
        let target = self.cfg.s("/outbound/target_language").to_owned();
        if target.is_empty() {
            self.error = self
                .lang
                .t(
                    "번역할 상대 언어를 먼저 선택하세요.",
                    "Select a target language first.",
                    "翻訳先の言語を選択してください。",
                    "请先选择目标语言。",
                )
                .into();
            return;
        }
        let source = self.resolved_source_hint();
        let cfg = self.cfg.clone();
        let use_llm = cfg.llm_ready();
        let kagi_key = cfg.key("kagi");
        if !use_llm && kagi_key.is_empty() {
            self.error = self
                .lang
                .t(
                    "텍스트 입력 번역을 사용하려면 번역 엔진에서 LLM API 키(Gemini/OpenAI/Custom) 또는 Kagi API 키를 입력하세요.",
                    "Enter an LLM API key (Gemini/OpenAI/Custom) or Kagi API key in Translation Engine settings to translate typed messages.",
                    "入力テキストを翻訳するには、翻訳エンジン設定で LLM API キーまたは Kagi API キーを入力してください。",
                    "请在翻译引擎设置中输入 LLM API 密钥（Gemini/OpenAI/Custom）或 Kagi API 密钥以翻译输入消息。",
                )
                .into();
            return;
        }
        self.typed_input.clear();
        self.error.clear();
        let (tx, rx) = mpsc::channel();
        self.typed_rx = Some(rx);
        let ctx_clone = ctx.clone();
        let with_review = cfg.b("/review/enabled") && cfg.review_backend() != "kagi";
        self.rt.spawn(async move {
            let outcome: Result<TypedResult, String> = if use_llm {
                match crate::llm::Llm::from_config(&cfg, cfg.s("/outbound/glossary")) {
                    Ok(llm) => match llm
                        .translate(&original, &source, &target, with_review)
                        .await
                    {
                        Ok(out) => Ok(TypedResult {
                            original,
                            translation: out.translation,
                            source,
                            pre_review: out.review,
                        }),
                        Err(e) => Err(e.to_string()),
                    },
                    Err(e) => Err(e.to_string()),
                }
            } else {
                let model = cfg.kagi_model().to_owned();
                let glossary = cfg.s("/outbound/glossary").to_owned();
                let orig2 = original.clone();
                let src2 = source.clone();
                let tgt2 = target.clone();
                let res = tokio::task::spawn_blocking(move || {
                    let client = crate::kagi::Kagi::new(&kagi_key, &model)
                        .ok_or_else(|| "Kagi API key is empty.".to_owned())?;
                    let gctx = crate::kagi::context(&glossary);
                    client
                        .translate(&orig2, &src2, &tgt2, &gctx)
                        .map_err(|e| e.to_string())
                })
                .await;
                match res {
                    Ok(Ok(translation)) => Ok(TypedResult {
                        original,
                        translation,
                        source,
                        pre_review: None,
                    }),
                    Ok(Err(e)) => Err(e),
                    Err(e) => Err(e.to_string()),
                }
            };
            let _ = tx.send(outcome);
            ctx_clone.request_repaint();
        });
    }
    fn poll_typed_message(&mut self, ctx: &Context) {
        let Some(result) = self.typed_rx.as_ref().and_then(|rx| rx.try_recv().ok()) else {
            return;
        };
        self.typed_rx = None;
        match result {
            Ok(res) => {
                let now = Instant::now();
                self.past_captions[0].push_back((
                    now,
                    Caption {
                        source: res.original.clone(),
                        text: res.translation.clone(),
                        speaker: String::new(),
                    },
                ));
                while self.past_captions[0].len() > 40 {
                    self.past_captions[0].pop_front();
                }
                self.history
                    .add("outbound", &res.original, &res.translation, "");
                let wants_osc =
                    self.cfg.s("/app/mode") == "vrchat" || self.cfg.b("/outbound/chatbox");
                if wants_osc {
                    if self.cfg.b("/review/enabled") {
                        let reviewer = self.ensure_chatbox_and_review(ctx, true);
                        reviewer.offer_reviewed(
                            &res.original,
                            &res.translation,
                            &res.source,
                            res.pre_review,
                        );
                    } else {
                        let chat = self.chatbox.get_or_insert_with(|| {
                            osc::Chatbox::start(self.rt.handle(), &self.cfg)
                        });
                        let payload =
                            if self.cfg.b("/osc/show_source") && !res.original.trim().is_empty() {
                                format!("{}\n{}", res.original.trim(), res.translation.trim())
                            } else {
                                res.translation.clone()
                            };
                        let _ = chat.approved().send(payload);
                    }
                    self.update_vr();
                }
            }
            Err(err) => {
                self.error = err;
            }
        }
    }
    fn active_banner_error(&self) -> String {
        if !self.error.is_empty() {
            return self.error.clone();
        }
        for route in self.routes.iter().flatten() {
            let audio = [
                route.lane.audio_issue.lock().clone(),
                route.lane.output_issue.lock().clone(),
                route.lane.monitor_issue.lock().clone(),
            ]
            .into_iter()
            .filter(|s| !s.trim().is_empty())
            .collect::<Vec<_>>()
            .join(" ");
            if !audio.is_empty() {
                return audio;
            }
            let net = route.lane.issue.lock().clone();
            if !net.trim().is_empty() {
                return format_lane_issue(self.cfg.engine(route.lane.inbound), &net, self.lang);
            }
        }
        if let Some(reader) = &self.chatbox_reader {
            let (_, err) = reader.status();
            if !err.trim().is_empty() {
                return err;
            }
        }
        String::new()
    }
    fn reset_panel(&mut self, panel: crate::vr::Panel, ctx: &Context) {
        let mut next = self.cfg.clone();
        let section = panel.section();
        next.data[section]["transform"] = serde_json::Value::Null;
        match panel {
            crate::vr::Panel::Wrist => {
                next.data[section]["width_m"] = 0.14.into();
                let _ = std::fs::remove_file(Config::path().with_file_name("wrist_transform.json"));
            }
            crate::vr::Panel::Console => {
                next.data[section]["width_m"] = 0.64.into();
                next.data[section]["height_m"] = 0.36.into();
            }
            crate::vr::Panel::Captions => {
                next.data[section]["width_m"] = 0.6.into();
                next.data[section]["height_m"] = 0.225.into();
                let _ =
                    std::fs::remove_file(Config::path().with_file_name("subtitle_transform.json"));
            }
        }
        if self.save_session_settings(next) {
            self.draft.data[section] = self.cfg.data[section].clone();
            self.start_vr(ctx);
        }
    }

    // ── LEFT FLOATING COLLAPSIBLE SIDEBAR (252 ↔ 60 px, height 624 px) ────────
    fn sidebar(&mut self, ui: &mut Ui, ctx: &Context, rect: Rect, smooth_t: f32) {
        let l = self.lang;
        let show_collapsed = smooth_t > 0.55;
        let is_vrc = self.cfg.s("/app/mode") == "vrchat";
        let out_on = self.cfg.translation_active(false);
        let in_on = self.cfg.translation_active(true);
        let text_on = is_vrc && out_on && self.cable().text_only(&self.cfg);
        let osc_locked = text_on;
        let osc_effective = is_vrc && out_on && (self.cfg.b("/outbound/chatbox") || osc_locked);
        let rev_effective = osc_effective && self.cfg.b("/review/enabled");
        let ocr_effective = is_vrc && in_on && self.cfg.b("/chatbox_reader/enabled");
        let banner_err = !self.active_banner_error().is_empty();
        let issues = self.check_issue_count();

        ui.scope_builder(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::top_down(Align::Min)),
            |ui| {
                ui.set_clip_rect(rect);
                Frame::new()
                    .fill(SHELL)
                    .stroke(Stroke::NONE)
                    .corner_radius(16)
                    .inner_margin(if show_collapsed {
                        Margin::symmetric(8, 10)
                    } else {
                        Margin::symmetric(11, 10)
                    })
                    .shadow(Shadow {
                        offset: [0, 10],
                        blur: 28,
                        spread: 0,
                        color: Color32::from_rgba_unmultiplied(2, 6, 18, 90),
                    })
                    .show(ui, |ui| {
                        ui.set_min_size(vec2(
                            (rect.width() - if show_collapsed { 16. } else { 22. }).max(24.),
                            (rect.height() - 20.).max(100.),
                        ));
                        ui.spacing_mut().item_spacing = vec2(6., 6.);

                        if show_collapsed {
                            self.sidebar_collapsed(
                                ui,
                                ctx,
                                is_vrc,
                                out_on,
                                in_on,
                                osc_locked,
                                osc_effective,
                                rev_effective,
                                ocr_effective,
                                banner_err,
                                issues,
                            );
                            return;
                        }

                        // ── Brand Header (28px, ZERO subtitle chip, ZERO presets)
                        ui.horizontal(|ui| {
                            ui.set_height(28.);
                            let (mark_r, mark_resp) =
                                ui.allocate_exact_size(vec2(24., 24.), Sense::click());
                            mark(ui.painter(), mark_r.min, 24.);
                            let word_resp = ui
                                .add(Button::new(bold("VRCLT", 17.).color(MARK_IVORY)).frame(false))
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .on_hover_text("VRCLT / Licenses");
                            if mark_resp
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .clicked()
                                || word_resp.clicked()
                            {
                                self.about = true;
                            }
                            let (dot_r, _) = ui.allocate_exact_size(vec2(10., 16.), Sense::hover());
                            let dot_col = if banner_err {
                                ROSE_TEXT
                            } else if self.running {
                                ACCENT
                            } else {
                                MUTE
                            };
                            ui.painter().circle_filled(dot_r.center(), 4., dot_col);

                            // Drag handle in remaining empty space before collapse button
                            let drag_w = (ui.available_width() - 32.).max(0.);
                            if drag_w > 6. {
                                let (_, drag_resp) =
                                    ui.allocate_exact_size(vec2(drag_w, 26.), Sense::drag());
                                if drag_resp.drag_started() {
                                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                                }
                            }

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let (btn_r, resp) =
                                    ui.allocate_exact_size(vec2(26., 26.), Sense::click());
                                ui.painter().rect_filled(
                                    btn_r,
                                    8.,
                                    if resp.hovered() { ACTIVE } else { PAPER },
                                );
                                let c = btn_r.center();
                                ui.painter().add(Shape::line(
                                    vec![c + vec2(2., -4.5), c + vec2(-2.5, 0.), c + vec2(2., 4.5)],
                                    Stroke::new(1.6_f32, if resp.hovered() { TEXT } else { MUTE }),
                                ));
                                if resp
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .on_hover_text(l.t(
                                        "사이드바 접기",
                                        "Collapse sidebar",
                                        "サイドバーを折りたたむ",
                                        "折叠侧边栏",
                                    ))
                                    .clicked()
                                {
                                    self.toggle_sidebar_collapsed();
                                }
                            });
                        });

                        // ── Group A: 내 말 번역 (Uniform PAPER card)
                        Frame::new()
                            .fill(PAPER)
                            .stroke(Stroke::NONE)
                            .corner_radius(14)
                            .inner_margin(Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.spacing_mut().item_spacing.y = 5.;

                                // Master switch row
                                ui.horizontal(|ui| {
                                    ui.label(bold(
                                        l.t("내 말 번역", "My voice", "自分の声を翻訳", "我的语音"),
                                        13.5,
                                    ));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if switch(ui, out_on, ACCENT, l.out()).clicked() {
                                            self.toggle_direction(false, !out_on, ctx);
                                        }
                                    });
                                });

                                // Compact 목소리 | 텍스트 segmented pill
                                self.sidebar_send_mode_pill(ui, ctx, out_on, is_vrc, text_on);

                                // Single-line 챗박스 전송 (locked ON & dimmed in text mode, no extra helper text)
                                let osc_can_edit = is_vrc && out_on && !osc_locked;
                                if sidebar_well_switch(
                                    ui,
                                    l.t("챗박스 전송", "Chatbox OSC", "チャット送信", "聊天框发送"),
                                    osc_effective,
                                    osc_can_edit,
                                ) {
                                    let next = !self.cfg.b("/outbound/chatbox");
                                    self.change_lane(0, "/outbound/chatbox", next.into(), ctx);
                                }

                                // Single-line 전송 전 검수 (disabled if !osc_effective)
                                if sidebar_well_switch(
                                    ui,
                                    l.t(
                                        "전송 전 검수",
                                        "Pre-send review",
                                        "送信前確認",
                                        "发送前审核",
                                    ),
                                    rev_effective,
                                    osc_effective,
                                ) {
                                    let next = !self.cfg.b("/review/enabled");
                                    let mut c = self.cfg.clone();
                                    c.data["review"]["enabled"] = next.into();
                                    if self.save_session_settings(c) {
                                        self.draft.data["review"]["enabled"] = next.into();
                                        self.sync_review_settings();
                                        self.route(0, ctx);
                                        self.start_vr(ctx);
                                    }
                                }
                            });

                        // ── Group B: 상대방 자막 (Uniform PAPER card)
                        Frame::new()
                            .fill(PAPER)
                            .stroke(Stroke::NONE)
                            .corner_radius(14)
                            .inner_margin(Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.spacing_mut().item_spacing.y = 5.;

                                ui.horizontal(|ui| {
                                    ui.label(bold(
                                        l.t("상대방 자막", "Captions", "相手の字幕", "对方字幕"),
                                        13.5,
                                    ));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if switch(ui, in_on, ACCENT, l.incoming()).clicked() {
                                            self.toggle_direction(true, !in_on, ctx);
                                        }
                                    });
                                });

                                if sidebar_well_switch(
                                    ui,
                                    l.t(
                                        "챗박스 번역",
                                        "Chatbox reader",
                                        "チャット翻訳",
                                        "聊天框翻译",
                                    ),
                                    ocr_effective,
                                    is_vrc && in_on,
                                ) {
                                    let next = !self.cfg.b("/chatbox_reader/enabled");
                                    let mut c = self.cfg.clone();
                                    c.data["chatbox_reader"]["enabled"] = next.into();
                                    if self.save(c) {
                                        self.draft.data["chatbox_reader"]["enabled"] = next.into();
                                        self.sync_chatbox_reader(ctx);
                                        self.update_vr();
                                    }
                                }
                            });

                        // ── Group C: 언어 설정 (내 언어 ⇅ 상대 언어)
                        Frame::new()
                            .fill(PAPER)
                            .stroke(Stroke::NONE)
                            .corner_radius(14)
                            .inner_margin(Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.spacing_mut().item_spacing.y = 4.;
                                ui.label(
                                    RichText::new(l.t(
                                        "언어 설정",
                                        "Languages",
                                        "言語設定",
                                        "语言设置",
                                    ))
                                    .size(11.5)
                                    .color(MUTE),
                                );

                                // 내 언어 (/inbound/target_language)
                                let mut my_lang = self.cfg.s("/inbound/target_language").to_owned();
                                let prev_my = my_lang.clone();
                                sidebar_lang_picker(
                                    ui,
                                    "sb-my-lang",
                                    l.t("내 언어", "My language", "自分の言語", "我的语言"),
                                    &mut my_lang,
                                    self.cfg.engine(true),
                                );
                                if my_lang != prev_my {
                                    self.change_lane(
                                        1,
                                        "/inbound/target_language",
                                        my_lang.into(),
                                        ctx,
                                    );
                                }

                                // ⇅ 서로 번역 atomic swap
                                ui.vertical_centered(|ui| {
                                    let swap_btn = ui.add(
                                        Button::new(
                                            RichText::new(l.t(
                                                "⇅ 서로 번역",
                                                "⇅ Swap",
                                                "⇅ 入れ替え",
                                                "⇅ 互换语言",
                                            ))
                                            .size(11.5)
                                            .color(TEXT_SECONDARY),
                                        )
                                        .fill(WELL)
                                        .stroke(Stroke::NONE)
                                        .corner_radius(99)
                                        .min_size(vec2(96., 22.)),
                                    );
                                    if swap_btn.on_hover_cursor(CursorIcon::PointingHand).clicked()
                                    {
                                        self.swap_languages(ctx);
                                    }
                                });

                                // 상대 언어 (/outbound/target_language)
                                let mut tgt_lang =
                                    self.cfg.s("/outbound/target_language").to_owned();
                                let prev_tgt = tgt_lang.clone();
                                sidebar_lang_picker(
                                    ui,
                                    "sb-target-lang",
                                    l.t("상대 언어", "Their language", "相手の言語", "对方语言"),
                                    &mut tgt_lang,
                                    self.cfg.engine(false),
                                );
                                if tgt_lang != prev_tgt {
                                    self.change_lane(
                                        0,
                                        "/outbound/target_language",
                                        tgt_lang.into(),
                                        ctx,
                                    );
                                }
                            });

                        // Anchor footer cleanly to the bottom of the 624px sidebar
                        let footer_h = 98.;
                        let spacer = (ui.available_height() - footer_h).max(4.);
                        ui.add_space(spacer);

                        // ── Footer: CTA + Mic Meter + 3-Button Utility Strip
                        let cta_w = ui.available_width();
                        if self.running {
                            let btn = ui
                                .add(
                                    Button::new(
                                        bold(
                                            l.t(
                                                "■  통역 중지",
                                                "■  Stop",
                                                "■  通訳を停止",
                                                "■  停止翻译",
                                            ),
                                            13.5,
                                        )
                                        .color(ROSE_TEXT),
                                    )
                                    .fill(ROSE_BG)
                                    .stroke(Stroke::NONE)
                                    .corner_radius(99)
                                    .min_size(vec2(cta_w, 36.)),
                                )
                                .on_hover_cursor(CursorIcon::PointingHand);
                            if btn.clicked() {
                                self.stop();
                                self.start_vr(ctx);
                            }
                        } else {
                            let btn = ui
                                .add(
                                    Button::new(
                                        bold(
                                            l.t(
                                                "▶  통역 시작",
                                                "▶  Start",
                                                "▶  通訳を開始",
                                                "▶  开始翻译",
                                            ),
                                            13.5,
                                        )
                                        .color(CTA_FG),
                                    )
                                    .fill(CTA_BG)
                                    .stroke(Stroke::NONE)
                                    .corner_radius(99)
                                    .min_size(vec2(cta_w, 36.)),
                                )
                                .on_hover_cursor(CursorIcon::PointingHand);
                            if btn.clicked() {
                                self.start(ctx);
                            }
                        }

                        // Reactive #4F8FF7 mic dB meter
                        let mic_level = if self.running && out_on {
                            self.routes[0].as_ref().map_or(0, |r| {
                                r.lane.level.load(std::sync::atomic::Ordering::Relaxed)
                            })
                        } else {
                            0
                        };
                        sidebar_mic_meter(ui, l, mic_level, self.running && out_on);

                        // 3-Button Utility Strip (설정 · 기록 · 점검)
                        ui.columns(3, |cols| {
                            let is_settings = matches!(self.page, Page::Setup(_));
                            let is_history = self.page == Page::History;
                            if sidebar_nav_btn(
                                &mut cols[0],
                                l.t("설정", "Settings", "設定", "设置"),
                                is_settings,
                                None,
                            ) {
                                self.setup_page(self.last_setup_step);
                            }
                            if sidebar_nav_btn(
                                &mut cols[1],
                                l.t("기록", "History", "履歴", "记录"),
                                is_history,
                                None,
                            ) {
                                self.page = Page::History;
                            }
                            let check_lbl = if issues > 0 {
                                format!("{}({issues})", l.t("확인", "Check", "確認", "检查"))
                            } else {
                                l.t("점검", "Check", "点検", "检查").to_owned()
                            };
                            let dot_color = if issues > 0 { ROSE_TEXT } else { ACCENT };
                            if sidebar_nav_btn(&mut cols[2], &check_lbl, false, Some(dot_color)) {
                                self.open_checks(ctx);
                            }
                        });
                    });
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn sidebar_collapsed(
        &mut self,
        ui: &mut Ui,
        ctx: &Context,
        is_vrc: bool,
        out_on: bool,
        in_on: bool,
        osc_locked: bool,
        osc_effective: bool,
        rev_effective: bool,
        ocr_effective: bool,
        banner_err: bool,
        issues: usize,
    ) {
        let l = self.lang;
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 8.;
            // Expand button >
            let (r, resp) = ui.allocate_exact_size(vec2(36., 36.), Sense::click());
            ui.painter()
                .rect_filled(r, 11., if resp.hovered() { ACTIVE } else { PAPER });
            let c = r.center();
            ui.painter().add(Shape::line(
                vec![c + vec2(-2., -4.5), c + vec2(2.5, 0.), c + vec2(-2., 4.5)],
                Stroke::new(1.7_f32, TEXT),
            ));
            if resp
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(l.t("사이드바 펼치기", "Expand sidebar", "展開", "展开"))
                .clicked()
            {
                self.toggle_sidebar_collapsed();
            }

            let (mr, mresp) = ui.allocate_exact_size(vec2(26., 26.), Sense::click());
            mark(ui.painter(), mr.min, 26.);
            if mresp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.about = true;
            }
            let (dr, _) = ui.allocate_exact_size(vec2(10., 10.), Sense::hover());
            ui.painter().circle_filled(
                dr.center(),
                4.,
                if banner_err {
                    ROSE_TEXT
                } else if self.running {
                    ACCENT
                } else {
                    MUTE
                },
            );

            ui.add_space(10.);

            if rail_icon_btn(
                ui,
                "mic",
                out_on,
                true,
                l.t("내 말 번역", "My voice", "自分の声を翻訳", "我的语音"),
            ) {
                self.toggle_direction(false, !out_on, ctx);
            }
            if rail_icon_btn(
                ui,
                "cap",
                in_on,
                true,
                l.t("상대방 자막", "Captions", "相手の字幕", "对方字幕"),
            ) {
                self.toggle_direction(true, !in_on, ctx);
            }
            if rail_icon_btn(
                ui,
                "osc",
                osc_effective,
                is_vrc && out_on && !osc_locked,
                l.t("챗박스 전송", "Chatbox OSC", "チャット送信", "聊天框发送"),
            ) {
                let next = !self.cfg.b("/outbound/chatbox");
                self.change_lane(0, "/outbound/chatbox", next.into(), ctx);
            }
            if rail_icon_btn(
                ui,
                "ocr",
                ocr_effective,
                is_vrc && in_on,
                l.t(
                    "챗박스 번역",
                    "Chatbox reader",
                    "チャット翻訳",
                    "聊天框翻译",
                ),
            ) {
                let next = !self.cfg.b("/chatbox_reader/enabled");
                let mut c = self.cfg.clone();
                c.data["chatbox_reader"]["enabled"] = next.into();
                if self.save(c) {
                    self.draft.data["chatbox_reader"]["enabled"] = next.into();
                    self.sync_chatbox_reader(ctx);
                    self.update_vr();
                }
            }
            if rail_icon_btn(
                ui,
                "rev",
                rev_effective,
                osc_effective,
                l.t(
                    "전송 전 검수",
                    "Pre-send review",
                    "送信前確認",
                    "发送前审核",
                ),
            ) {
                let next = !self.cfg.b("/review/enabled");
                let mut c = self.cfg.clone();
                c.data["review"]["enabled"] = next.into();
                if self.save_session_settings(c) {
                    self.draft.data["review"]["enabled"] = next.into();
                    self.sync_review_settings();
                    self.route(0, ctx);
                    self.start_vr(ctx);
                }
            }

            // Round Start/Stop CTA
            let (cta_r, cta_resp) = ui.allocate_exact_size(vec2(36., 36.), Sense::click());
            let bg = if self.running { ROSE_BG } else { CTA_BG };
            ui.painter().circle_filled(cta_r.center(), 18., bg);
            let cc = cta_r.center();
            if self.running {
                ui.painter()
                    .rect_filled(Rect::from_center_size(cc, vec2(10., 10.)), 2., ROSE_TEXT);
            } else {
                ui.painter().add(Shape::convex_polygon(
                    vec![
                        cc + vec2(-3.5, -5.5),
                        cc + vec2(6., 0.),
                        cc + vec2(-3.5, 5.5),
                    ],
                    CTA_FG,
                    Stroke::NONE,
                ));
            }
            if cta_resp
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(if self.running {
                    l.t("통역 중지", "Stop session", "通訳を停止", "停止翻译")
                } else {
                    l.start()
                })
                .clicked()
            {
                if self.running {
                    self.stop();
                    self.start_vr(ctx);
                } else {
                    self.start(ctx);
                }
            }

            let spacer = (ui.available_height() - 122.).max(8.);
            ui.add_space(spacer);

            if rail_icon_btn(
                ui,
                "history",
                self.page == Page::History,
                true,
                l.t("기록", "History", "履歴", "记录"),
            ) {
                self.page = Page::History;
            }
            if rail_icon_btn(
                ui,
                "settings",
                matches!(self.page, Page::Setup(_)),
                true,
                l.t("설정", "Settings", "設定", "设置"),
            ) {
                self.setup_page(self.last_setup_step);
            }
            let (ck_r, ck_resp) = ui.allocate_exact_size(vec2(36., 30.), Sense::click());
            ui.painter()
                .rect_filled(ck_r, 10., if ck_resp.hovered() { ACTIVE } else { PAPER });
            ui.painter().circle_filled(
                ck_r.center(),
                4.5,
                if issues > 0 { ROSE_TEXT } else { ACCENT },
            );
            if ck_resp
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(l.t("설정 점검", "Setup check", "設定チェック", "设置检查"))
                .clicked()
            {
                self.open_checks(ctx);
            }
        });
    }

    fn toggle_direction(&mut self, inbound: bool, next_on: bool, ctx: &Context) {
        let direction = if inbound { "inbound" } else { "outbound" };
        let path = if inbound {
            "/dashboard/subtitles_on"
        } else {
            "/dashboard/translation_on"
        };
        let mut c = self.cfg.clone();
        c.data[direction]["enabled"] = true.into();
        *c.data.pointer_mut(path).unwrap() = next_on.into();
        if self.save(c) {
            self.draft.data[direction]["enabled"] = true.into();
            if let Some(d) = self.draft.data.pointer_mut(path) {
                *d = next_on.into();
            }
            if self.running && next_on && self.cfg.key(self.cfg.engine(inbound)).is_empty() {
                self.setup_page(TAB_ENGINE);
                self.error = self.lang.key_needed().into();
            } else {
                self.route(usize::from(inbound), ctx);
            }
        }
    }

    fn sidebar_send_mode_pill(
        &mut self,
        ui: &mut Ui,
        ctx: &Context,
        out_on: bool,
        is_vrc: bool,
        text_on: bool,
    ) {
        let l = self.lang;
        let full_w = ui.available_width();
        let seg_w = (full_w - 6.) * 0.5;
        let (outer, _) = ui.allocate_exact_size(vec2(full_w, 26.), Sense::hover());
        let dim = if out_on { 1.0 } else { 0.40 };
        let p = ui.painter();
        p.rect_filled(outer, 13., WELL.gamma_multiply(dim));
        let anim_x = ui
            .ctx()
            .animate_bool_with_time(Id::new("sb-sendmode-pill"), text_on, 0.16);
        let pill = Rect::from_min_size(
            pos2(outer.left() + 3. + seg_w * anim_x, outer.top() + 3.),
            vec2(seg_w, 20.),
        );
        p.rect_filled(pill, 10., ACTIVE.gamma_multiply(dim));

        let voice_rect =
            Rect::from_min_size(pos2(outer.left() + 3., outer.top() + 3.), vec2(seg_w, 20.));
        let text_rect = Rect::from_min_size(
            pos2(outer.left() + 3. + seg_w, outer.top() + 3.),
            vec2(seg_w, 20.),
        );
        let voice_lbl = l.t("목소리", "Voice", "音声", "语音");
        let text_lbl = l.t("텍스트", "Text", "テキスト", "文本");

        let v_resp = ui.interact(voice_rect, Id::new("sb-mode-voice"), Sense::click());
        let t_resp = ui.interact(text_rect, Id::new("sb-mode-text"), Sense::click());

        let v_col = (if !text_on { TEXT } else { TEXT_SECONDARY }).gamma_multiply(dim);
        let t_dim = if out_on && is_vrc { 1.0 } else { 0.40 };
        let t_col = (if text_on { TEXT } else { TEXT_SECONDARY }).gamma_multiply(t_dim);

        p.text(
            voice_rect.center(),
            Align2::CENTER_CENTER,
            voice_lbl,
            FontId::new(12., family(voice_lbl, scripts(), !text_on)),
            v_col,
        );
        p.text(
            text_rect.center(),
            Align2::CENTER_CENTER,
            text_lbl,
            FontId::new(12., family(text_lbl, scripts(), text_on)),
            t_col,
        );

        if out_on && v_resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.choose_text_mode(false, ctx);
        }
        if out_on && is_vrc && t_resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.choose_text_mode(true, ctx);
        }
    }

    // ── RIGHT MAIN STAGE ─────────────────────────────────────────────────────
    fn right_stage(&mut self, ui: &mut Ui, ctx: &Context, rect: Rect) {
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::top_down(Align::Min)),
            |ui| {
                ui.set_clip_rect(rect);
                ui.set_min_size(rect.size());
                match self.page {
                    Page::Live => self.live_console_view(ui, ctx, rect),
                    Page::History => self.history_view(ui, ctx, rect),
                    Page::Setup(tab) => self.settings_view(ui, tab, ctx, rect),
                }
            },
        );
    }

    // ── VIEW 1: LIVE CONSOLE ─────────────────────────────────────────────────
    fn live_console_view(&mut self, ui: &mut Ui, ctx: &Context, _rect: Rect) {
        let l = self.lang;
        let is_vrc = self.cfg.s("/app/mode") == "vrchat";
        let in_on = self.cfg.translation_active(true);
        let ocr_effective = is_vrc && in_on && self.cfg.b("/chatbox_reader/enabled");

        // 1. Top Toolbar (42px, draggable, NO Maximize!)
        let bar_rect = ui.available_rect_before_wrap();
        let bar_rect = Rect::from_min_size(bar_rect.min, vec2(bar_rect.width(), 42.));
        let drag_resp = ui.interact(bar_rect, Id::new("live-titlebar-drag"), Sense::drag());
        if drag_resp.drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }

        ui.horizontal(|ui| {
            ui.set_height(42.);
            ui.spacing_mut().item_spacing.x = 6.;
            if let Some(filter) = segmented(
                ui,
                self.log_filter,
                &[
                    (LogFilter::All, l.t("전체", "All", "すべて", "全部")),
                    (LogFilter::Sent, l.t("보냄", "Sent", "送信", "发出")),
                    (LogFilter::Received, l.t("받음", "In", "受信", "收到")),
                    (
                        LogFilter::Chatbox,
                        l.t("챗박스", "Chatbox", "チャット", "聊天框"),
                    ),
                    (
                        LogFilter::System,
                        l.t("시스템", "System", "システム", "系统"),
                    ),
                ],
                308.,
            ) {
                self.log_filter = filter;
            }

            if ui
                .add(
                    Button::new(
                        RichText::new(l.t("지우기", "Clear", "消去", "清空"))
                            .size(11.5)
                            .color(MUTE),
                    )
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::NONE)
                    .corner_radius(99)
                    .min_size(vec2(0., 28.)),
                )
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                self.conversation_cleared_at = Some(Instant::now());
                for past in &mut self.past_captions {
                    past.clear();
                }
                self.system_log.clear();
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 5.;
                window_min_close_buttons(ui, ctx, l);

                // ? Help button
                let (hr, hresp) = ui.allocate_exact_size(vec2(28., 28.), Sense::click());
                ui.painter().circle_filled(
                    hr.center(),
                    14.,
                    if hresp.hovered() { ACTIVE } else { PAPER },
                );
                ui.painter().text(
                    hr.center(),
                    Align2::CENTER_CENTER,
                    "?",
                    FontId::new(13., FontFamily::Name("Heading".into())),
                    TEXT_SECONDARY,
                );
                if hresp
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(l.t(
                        "도움말 및 단축키",
                        "Help & shortcuts",
                        "ヘルプとショートカット",
                        "帮助与快捷键",
                    ))
                    .clicked()
                {
                    self.help_modal = true;
                }

                // Scan button (gated by 챗박스 번역)
                let (scanning, _) = self
                    .chatbox_reader
                    .as_ref()
                    .map(|r| r.status())
                    .unwrap_or((false, String::new()));
                let scan_enabled = ocr_effective && !scanning;
                ui.add_enabled_ui(scan_enabled, |ui| {
                    let dim = if scan_enabled { 1.0 } else { 0.40 };
                    let lbl = if scanning {
                        l.t("스캔 중…", "Scanning…", "スキャン中…", "扫描中…")
                    } else {
                        l.t("스캔", "Scan", "スキャン", "扫描")
                    };
                    let btn = ui.add(
                        Button::new(bold(lbl, 12.).color(TEXT_SECONDARY.gamma_multiply(dim)))
                            .fill(SECONDARY_BTN.gamma_multiply(dim))
                            .stroke(Stroke::NONE)
                            .corner_radius(99)
                            .min_size(vec2(58., 28.)),
                    );
                    let btn = if scan_enabled {
                        btn.on_hover_cursor(CursorIcon::PointingHand)
                    } else {
                        btn.on_hover_cursor(CursorIcon::NotAllowed)
                    };
                    if btn.clicked() {
                        self.trigger_chatbox_scan(ctx);
                    }
                });
            });
        });

        // 2. Multi-Line Wrapped Error Banner (Quiet Rose, ZERO ellipsis/clipping)
        let banner_error = self.active_banner_error();
        if !banner_error.is_empty() {
            ui.add_space(4.);
            Frame::new()
                .fill(ROSE_BG)
                .stroke(Stroke::NONE)
                .corner_radius(14)
                .inner_margin(Margin::symmetric(12, 9))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal_top(|ui| {
                        let actions_w = 198.;
                        let text_w = (ui.available_width() - actions_w).max(160.);
                        ui.allocate_ui_with_layout(
                            vec2(text_w, 0.),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.add(
                                    Label::new(
                                        RichText::new(&banner_error).size(12.5).color(ROSE_TEXT),
                                    )
                                    .wrap(),
                                );
                            },
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.;
                            if ui
                                .add(
                                    Button::new(
                                        bold(
                                            l.t("API 키 입력", "API key", "API キー", "输入密钥"),
                                            11.5,
                                        )
                                        .color(CTA_FG),
                                    )
                                    .fill(CTA_BG)
                                    .stroke(Stroke::NONE)
                                    .corner_radius(99)
                                    .min_size(vec2(78., 28.)),
                                )
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .clicked()
                            {
                                self.setup_page(TAB_ENGINE);
                            }
                            if ui
                                .add(
                                    Button::new(
                                        bold(
                                            l.t("오디오 확인", "Audio", "オーディオ", "检查音频"),
                                            11.5,
                                        )
                                        .color(ROSE_TEXT),
                                    )
                                    .fill(ROSE_BG_HOVER)
                                    .stroke(Stroke::NONE)
                                    .corner_radius(99)
                                    .min_size(vec2(74., 28.)),
                                )
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .clicked()
                            {
                                self.setup_page(TAB_AUDIO);
                            }
                        });
                    });
                });
        }

        // Optional Desktop Overlay edit bar
        if self.overlay.editing {
            ui.add_space(6.);
            self.overlay.geometry_controls(ui, l);
        }

        ui.add_space(6.);

        // 3. Editorial Chat Stream (reserves spacing + 46px bottom input bar symmetrically)
        let input_bar_h = 58.;
        let stream_h = (ui.available_height() - input_bar_h).max(140.);
        let show_source = self.cfg.b("/overlay/show_source");
        let console_font = self.cfg.n("/ui/caption_font_size", 15.).clamp(12., 48.) as f32;

        let mut entries = Vec::new();
        for (i, lane) in [
            self.routes[0].as_ref().map(|r| &r.lane),
            self.active_inbound_lane(),
        ]
        .into_iter()
        .enumerate()
        {
            let outbound = i == 0;
            let mut remaining = 30usize;
            let mut push_cap = |at: Instant, cap: &Caption, partial: bool| {
                if self
                    .conversation_cleared_at
                    .is_some_and(|cutoff| at <= cutoff)
                {
                    return;
                }
                let channel = if outbound {
                    LogFilter::Sent
                } else if cap.speaker.starts_with("[Chatbox]") {
                    LogFilter::Chatbox
                } else {
                    LogFilter::Received
                };
                entries.push(ChatEntry::Caption {
                    at,
                    channel,
                    outbound,
                    row: Row::new(cap, l, show_source, partial, outbound),
                });
            };
            if let Some(lane) = lane {
                let t = lane.captions.lock();
                for line in t.history.iter().rev().take(30) {
                    push_cap(line.started, &line.caption, false);
                    remaining = remaining.saturating_sub(1);
                }
                for p in &t.pending {
                    if !p.displayed.text.is_empty() || !p.displayed.source.is_empty() {
                        push_cap(p.started, &p.displayed, true);
                    }
                }
            }
            for (at, cap) in self.past_captions[i].iter().rev().take(remaining) {
                push_cap(*at, cap, false);
            }
        }
        for sys in &self.system_log {
            if self
                .conversation_cleared_at
                .is_some_and(|cutoff| sys.at <= cutoff)
            {
                continue;
            }
            entries.push(ChatEntry::System {
                at: sys.at,
                clock: sys.clock.clone(),
                text: sys.text.clone(),
            });
        }
        entries.sort_by_key(|e| match e {
            ChatEntry::Caption { at, .. } | ChatEntry::System { at, .. } => *at,
        });
        let filtered: Vec<&ChatEntry> = entries
            .iter()
            .filter(|e| match (self.log_filter, e) {
                (LogFilter::All, _) => true,
                (LogFilter::System, ChatEntry::System { .. }) => true,
                (f, ChatEntry::Caption { channel, .. }) => f == *channel,
                _ => false,
            })
            .collect();

        Frame::new()
            .fill(SHELL)
            .stroke(Stroke::NONE)
            .corner_radius(16)
            .inner_margin(Margin::symmetric(16, 12))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let inner_h = (stream_h - 24.).max(120.);
                ScrollArea::vertical()
                    .id_salt("v5-live-chat-stream")
                    .auto_shrink([false, false])
                    .max_height(inner_h)
                    .min_scrolled_height(inner_h)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        if filtered.is_empty() {
                            ui.add_space((inner_h * 0.34).max(20.));
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    bold(
                                        l.t(
                                            "표시할 대화가 없습니다",
                                            "No conversation to display",
                                            "表示する会話はありません",
                                            "暂无对话",
                                        ),
                                        15.,
                                    )
                                    .color(TEXT_SECONDARY),
                                );
                                ui.add_space(4.);
                                hint(
                                    ui,
                                    if self.running {
                                        l.t(
                                            "말을 시작하거나 하단 입력창에 메시지를 입력해 보세요.",
                                            "Start speaking or type a message below.",
                                            "話し始めるか、下の入力欄にメッセージを入力してください。",
                                            "请开始说话或在下方输入框中输入消息。",
                                        )
                                    } else {
                                        l.t(
                                            "통역을 시작하거나 하단 입력창에서 바로 번역 전송할 수 있습니다.",
                                            "Start translation or type a message below to send.",
                                            "通訳を開始するか、下の入力欄から翻訳送信できます。",
                                            "开始翻译或在下方输入框直接翻译发送。",
                                        )
                                    },
                                );
                            });
                            return;
                        }
                        ui.spacing_mut().item_spacing.y = 12.;
                        let full_w = ui.available_width();
                        for entry in filtered {
                            match entry {
                                ChatEntry::System { clock, text, .. } => {
                                    ui.vertical_centered(|ui| {
                                        Frame::new()
                                            .fill(WELL)
                                            .stroke(Stroke::NONE)
                                            .corner_radius(99)
                                            .inner_margin(Margin::symmetric(12, 4))
                                            .show(ui, |ui| {
                                                ui.label(
                                                    RichText::new(format!("{clock} · {text}"))
                                                        .size(11.5)
                                                        .color(MUTE),
                                                );
                                            });
                                    });
                                }
                                ChatEntry::Caption {
                                    channel,
                                    outbound,
                                    row,
                                    ..
                                } => {
                                    let max_w = (full_w * 0.82).max(220.);
                                    if *outbound {
                                        // Right-aligned 내 말 (#5EEAD4)
                                        ui.with_layout(Layout::top_down(Align::Max), |ui| {
                                            ui.set_max_width(full_w);
                                            ui.allocate_ui_with_layout(
                                                vec2(max_w, 0.),
                                                Layout::top_down(Align::Max),
                                                |ui| {
                                                    let tag = if row.label.is_empty() {
                                                        l.t("내 말", "Me", "自分", "我")
                                                    } else {
                                                        row.label.as_str()
                                                    };
                                                    ui.label(bold(tag, 11.5).color(row.color));
                                                    if !row.original.is_empty() {
                                                        let mut rt = named(&row.original)
                                                            .size((console_font * 0.84).max(11.5))
                                                            .color(MUTE);
                                                        if row.partial {
                                                            rt = rt.italics();
                                                        }
                                                        ui.add(Label::new(rt).wrap());
                                                    }
                                                    let mut body = RichText::new(&row.body)
                                                        .font(FontId::new(
                                                            console_font,
                                                            family(&row.body, scripts(), true),
                                                        ))
                                                        .color(if row.partial { MUTE } else { TEXT });
                                                    if row.partial {
                                                        body = body.italics();
                                                    }
                                                    ui.add(Label::new(body).wrap());
                                                },
                                            );
                                        });
                                    } else {
                                        // Left-aligned 화자 1/2/3+ or [Chatbox] (#D8B4FE)
                                        ui.allocate_ui_with_layout(
                                            vec2(max_w, 0.),
                                            Layout::top_down(Align::Min),
                                            |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 6.;
                                                    if *channel == LogFilter::Chatbox {
                                                        badge(
                                                            ui,
                                                            &row.label,
                                                            Color32::from_rgba_unmultiplied(
                                                                216, 180, 254, 36,
                                                            ),
                                                            row.color,
                                                        );
                                                    } else {
                                                        let (dr, _) = ui.allocate_exact_size(
                                                            vec2(7., 14.),
                                                            Sense::hover(),
                                                        );
                                                        ui.painter().circle_filled(
                                                            dr.center(),
                                                            3.2,
                                                            row.color,
                                                        );
                                                        let who = if row.label.is_empty() {
                                                            l.t("상대방", "Speaker", "相手", "对方")
                                                        } else {
                                                            row.label.as_str()
                                                        };
                                                        ui.label(bold(who, 11.5).color(row.color));
                                                    }
                                                    if row.partial {
                                                        ui.label(
                                                            RichText::new("●")
                                                                .size(9.)
                                                                .color(ACCENT),
                                                        );
                                                    }
                                                });
                                                if !row.original.is_empty() {
                                                    let mut rt = named(&row.original)
                                                        .size((console_font * 0.84).max(11.5))
                                                        .color(MUTE);
                                                    if row.partial {
                                                        rt = rt.italics();
                                                    }
                                                    ui.add(Label::new(rt).wrap());
                                                }
                                                let mut body = RichText::new(&row.body)
                                                    .font(FontId::new(
                                                        console_font,
                                                        family(&row.body, scripts(), true),
                                                    ))
                                                    .color(if row.partial { MUTE } else { TEXT });
                                                if row.partial {
                                                    body = body.italics();
                                                }
                                                ui.add(Label::new(body).wrap());
                                            },
                                        );
                                    }
                                }
                            }
                        }
                    });
            });

        // 4. Bottom "메시지 입력…" Bar (46px, right-to-left anchored so 전송 button never clips)
        let review_open = self.review.as_ref().is_some_and(|r| r.snapshot().is_some());
        let busy = self.typed_rx.is_some();
        let input_enabled = !busy && !review_open;
        let can_send = input_enabled && !self.typed_input.trim().is_empty();
        let mut submit = false;
        Frame::new()
            .fill(PAPER)
            .stroke(Stroke::NONE)
            .corner_radius(14)
            .inner_margin(Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.;
                    let btn_w = 72.;
                    ui.add_enabled_ui(can_send, |ui| {
                        let lbl = if busy {
                            l.t("번역…", "…", "翻訳…", "翻译…")
                        } else {
                            l.t("전송", "Send", "送信", "发送")
                        };
                        let dim = if can_send { 1.0 } else { 0.45 };
                        let btn = ui.add(
                            Button::new(bold(lbl, 13.).color(CTA_FG))
                                .fill(CTA_BG.gamma_multiply(dim))
                                .stroke(Stroke::NONE)
                                .corner_radius(10)
                                .min_size(vec2(btn_w, 34.)),
                        );
                        if can_send && btn.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                            submit = true;
                        }
                    });
                    let field_w = ui.available_width().max(120.);
                    Frame::new()
                        .fill(WELL)
                        .stroke(Stroke::NONE)
                        .corner_radius(10)
                        .inner_margin(Margin::symmetric(12, 7))
                        .show(ui, |ui| {
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                let resp = ui.add_enabled(
                                    input_enabled,
                                    TextEdit::singleline(&mut self.typed_input)
                                        .id(Id::new("chat-message-input"))
                                        .frame(false)
                                        .desired_width((field_w - 24.).max(96.))
                                        .hint_text(l.t(
                                            "메시지 입력… (Enter로 번역 후 챗박스 전송)",
                                            "Type a message… (Enter to translate & send)",
                                            "メッセージを入力… (Enter で翻訳して送信)",
                                            "输入消息… (按 Enter 翻译并发送)",
                                        )),
                                );
                                if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                                    submit = true;
                                    resp.request_focus();
                                }
                            });
                        });
                });
            });
        if submit {
            self.send_typed_message(ctx);
        }
        if self.running || busy {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
    }

    // ── VIEW 2: HISTORY ARCHIVE ──────────────────────────────────────────────
    fn refresh_history(&mut self, older: bool) {
        self.history_error.clear();
        if self.history_days.is_empty() {
            match self.history.days() {
                Ok(days) => self.history_days = days,
                Err(e) => self.history_error = e.to_string(),
            }
        }
        if self.history_day.is_empty() {
            self.history_day = self.history_days.first().cloned().unwrap_or_default();
        }
        if self.history_day.is_empty() {
            self.history_lines = self.history.recent(100);
            self.history_more = false;
            return;
        }
        let before = older
            .then(|| self.history_lines.first().map(|line| line.id))
            .flatten();
        match self.history.page(&self.history_day, before, None) {
            Ok((mut lines, more)) => {
                if older {
                    lines.extend(std::mem::take(&mut self.history_lines));
                    self.history_lines = lines;
                } else {
                    self.history_lines = lines;
                }
                self.history_more = more;
            }
            Err(e) => self.history_error = e.to_string(),
        }
        self.history_sequence = self
            .history
            .changes(self.history_sequence)
            .map_or(self.history_sequence, |(sequence, _)| sequence);
    }

    fn history_view(&mut self, ui: &mut Ui, ctx: &Context, _rect: Rect) {
        let l = self.lang;
        if self.history_lines.is_empty() {
            self.refresh_history(false);
        }
        if let Some((sequence, _)) = self.history.changes(self.history_sequence)
            && sequence != self.history_sequence
        {
            self.history_sequence = sequence;
            self.refresh_history(false);
        }

        // Top Header (draggable)
        let bar_rect = ui.available_rect_before_wrap();
        let bar_rect = Rect::from_min_size(bar_rect.min, vec2(bar_rect.width(), 42.));
        if ui
            .interact(bar_rect, Id::new("history-titlebar-drag"), Sense::drag())
            .drag_started()
        {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }

        let mut day_changed = false;
        let mut selected = self.history_day.clone();
        ui.horizontal(|ui| {
            ui.set_height(42.);
            if back_to_console_btn(ui, l) {
                self.page = Page::Live;
            }
            ui.label(bold(
                l.t("번역 기록", "Translation history", "翻訳履歴", "翻译记录"),
                16.,
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.;
                window_min_close_buttons(ui, ctx, l);
                if ui
                    .add(
                        Button::new(
                            bold(l.t("새로 고침", "Refresh", "更新", "刷新"), 12.)
                                .color(TEXT_SECONDARY),
                        )
                        .fill(SECONDARY_BTN)
                        .stroke(Stroke::NONE)
                        .corner_radius(99)
                        .min_size(vec2(68., 28.)),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    self.history_days.clear();
                    self.history_lines.clear();
                    self.refresh_history(false);
                }
                ComboBox::from_id_salt("history-day")
                    .width(150.)
                    .selected_text(if selected.is_empty() {
                        l.t("기록 없음", "No entries", "履歴なし", "无记录")
                    } else {
                        &selected
                    })
                    .show_ui(ui, |ui| {
                        for day in &self.history_days {
                            ui.selectable_value(&mut selected, day.clone(), day);
                        }
                    });
                if selected != self.history_day {
                    self.history_day = selected;
                    self.history_lines.clear();
                    day_changed = true;
                }
            });
        });
        if day_changed {
            self.refresh_history(false);
        }

        // Filter row
        ui.horizontal(|ui| {
            if let Some(f) = segmented(
                ui,
                self.history_filter,
                &[
                    (HistoryFilter::All, l.t("전체", "All", "すべて", "全部")),
                    (HistoryFilter::Sent, l.t("보냄", "Sent", "送信", "发出")),
                    (HistoryFilter::Received, l.t("받음", "In", "受信", "收到")),
                    (
                        HistoryFilter::Chatbox,
                        l.t("챗박스", "Chatbox", "チャット", "聊天框"),
                    ),
                ],
                272.,
            ) {
                self.history_filter = f;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.history_more
                    && ui
                        .add(
                            Button::new(
                                RichText::new(l.t(
                                    "이전 기록 더 보기",
                                    "Load older",
                                    "以前の履歴を読む",
                                    "加载更早记录",
                                ))
                                .size(12.)
                                .color(ACCENT_TEXT),
                            )
                            .frame(false),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                {
                    self.refresh_history(true);
                }
            });
        });

        if !self.history_error.is_empty() {
            ui.colored_label(ROSE_TEXT, &self.history_error);
        }
        if self.history.failed() {
            ui.colored_label(
                ROSE_TEXT,
                l.t(
                    "번역 기록을 저장하지 못했습니다.",
                    "Translation history could not be saved.",
                    "翻訳履歴を保存できませんでした。",
                    "无法保存翻译记录。",
                ),
            );
        }

        ui.add_space(6.);

        let filtered: Vec<&HistoryLine> = self
            .history_lines
            .iter()
            .filter(|line| {
                let outbound = line.direction == "outbound";
                let is_cb = line.speaker.starts_with("[Chatbox]");
                match self.history_filter {
                    HistoryFilter::All => true,
                    HistoryFilter::Sent => outbound,
                    HistoryFilter::Chatbox => !outbound && is_cb,
                    HistoryFilter::Received => !outbound && !is_cb,
                }
            })
            .collect();

        Frame::new()
            .fill(SHELL)
            .stroke(Stroke::NONE)
            .corner_radius(16)
            .inner_margin(Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let max_h = (ui.available_height() - 4.).max(160.);
                ScrollArea::vertical()
                    .id_salt("v5-translation-history")
                    .auto_shrink([false, false])
                    .max_height(max_h)
                    .min_scrolled_height(max_h)
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        if filtered.is_empty() {
                            ui.add_space(max_h * 0.35);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new(l.t(
                                        "저장된 번역이 없습니다.",
                                        "No saved translations yet.",
                                        "保存された翻訳はありません。",
                                        "暂无保存的翻译。",
                                    ))
                                    .color(MUTE),
                                );
                            });
                            return;
                        }
                        ui.spacing_mut().item_spacing.y = 8.;
                        for line in filtered {
                            let outbound = line.direction == "outbound";
                            let row = Row::new(
                                &Caption {
                                    source: line.original.clone(),
                                    text: line.translated.clone(),
                                    speaker: line.speaker.clone(),
                                },
                                l,
                                true,
                                false,
                                outbound,
                            );
                            well(ui, |ui| {
                                ui.horizontal(|ui| {
                                    if line.speaker.starts_with("[Chatbox]") {
                                        badge(
                                            ui,
                                            &row.label,
                                            Color32::from_rgba_unmultiplied(216, 180, 254, 36),
                                            row.color,
                                        );
                                    } else {
                                        let who = if outbound {
                                            l.t("내 말", "My voice", "自分の音声", "我的语音")
                                        } else if row.label.is_empty() {
                                            l.t("상대방", "Incoming", "相手", "对方")
                                        } else {
                                            row.label.as_str()
                                        };
                                        ui.label(bold(who, 12.).color(row.color));
                                    }
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            RichText::new(&line.clock)
                                                .font(FontId::monospace(11.5))
                                                .color(MUTE),
                                        );
                                    });
                                });
                                if !line.original.trim().is_empty() {
                                    ui.add(
                                        Label::new(named(&line.original).size(12.5).color(MUTE))
                                            .wrap(),
                                    );
                                }
                                ui.add(
                                    Label::new(
                                        RichText::new(&line.translated)
                                            .font(FontId::new(
                                                14.,
                                                family(&line.translated, scripts(), true),
                                            ))
                                            .color(TEXT),
                                    )
                                    .wrap(),
                                );
                            });
                        }
                    });
            });
    }

    // ── VIEW 3: 6 ZERO-SCROLLBAR SETTINGS TABS + STICKY FOOTER ───────────────
    fn settings_view(&mut self, ui: &mut Ui, tab: usize, ctx: &Context, _rect: Rect) {
        let l = self.lang;
        let tab = tab.min(TAB_AUDIO);

        // 1. Top Header (40px, draggable)
        let bar_rect = ui.available_rect_before_wrap();
        let bar_rect = Rect::from_min_size(bar_rect.min, vec2(bar_rect.width(), 40.));
        if ui
            .interact(bar_rect, Id::new("settings-titlebar-drag"), Sense::drag())
            .drag_started()
        {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }

        ui.horizontal(|ui| {
            ui.set_height(40.);
            if back_to_console_btn(ui, l) {
                self.page = Page::Live;
                self.error.clear();
            }
            ui.label(bold(l.t("설정", "Settings", "設定", "设置"), 16.));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.;
                window_min_close_buttons(ui, ctx, l);
                if ui
                    .add(
                        Button::new(
                            RichText::new(l.t(
                                "검색  Ctrl+K",
                                "Search  Ctrl+K",
                                "検索  Ctrl+K",
                                "搜索  Ctrl+K",
                            ))
                            .size(12.)
                            .color(TEXT_SECONDARY),
                        )
                        .fill(SHELL)
                        .stroke(Stroke::NONE)
                        .corner_radius(99)
                        .min_size(vec2(106., 28.)),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    self.search_modal = true;
                    self.focus_settings_search = true;
                }
            });
        });

        // 2. Fixed 6 Big Tabs Bar (38px, zero outlines, clean tab titles)
        Frame::new()
            .fill(SHELL)
            .stroke(Stroke::NONE)
            .corner_radius(13)
            .inner_margin(Margin::same(4))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let tabs = [
                    (
                        TAB_APP,
                        l.t("대상 앱", "Target App", "対象アプリ", "目标应用"),
                    ),
                    (
                        TAB_ENGINE,
                        l.t("번역 엔진", "Engine", "翻訳エンジン", "翻译引擎"),
                    ),
                    (TAB_CAPTIONS, l.t("자막", "Captions", "字幕", "字幕")),
                    (
                        TAB_REVIEW,
                        l.t("챗박스 검수", "Review", "送信前検収", "聊天框审核"),
                    ),
                    (
                        TAB_CHATBOX,
                        l.t("챗박스 번역", "Chatbox", "チャット翻訳", "聊天框翻译"),
                    ),
                    (
                        TAB_AUDIO,
                        l.t("오디오 장치", "Audio", "オーディオ", "音频设备"),
                    ),
                ];
                ui.columns(6, |cols| {
                    for (col, (idx, label)) in cols.iter_mut().zip(tabs) {
                        let active = tab == idx;
                        let resp = col.add(
                            Button::new(
                                RichText::new(label)
                                    .font(FontId::new(12., family(label, scripts(), active)))
                                    .color(if active { TEXT } else { TEXT_SECONDARY }),
                            )
                            .fill(if active { ACTIVE } else { Color32::TRANSPARENT })
                            .stroke(Stroke::NONE)
                            .corner_radius(9)
                            .min_size(vec2(col.available_width(), 30.)),
                        );
                        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                            self.setup_page(idx);
                            self.error.clear();
                        }
                    }
                });
            });

        if !self.error.is_empty() {
            ui.add_space(4.);
            Frame::new()
                .fill(ROSE_BG)
                .stroke(Stroke::NONE)
                .corner_radius(10)
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.add(
                        Label::new(RichText::new(&self.error).size(12.).color(ROSE_TEXT)).wrap(),
                    );
                });
        }

        ui.add_space(6.);

        // 3. Settings Content Plane + Sticky Footer
        let footer_h = 44.;
        let body_h = (ui.available_height() - footer_h - 4.).max(180.);

        Frame::new()
            .fill(SHELL)
            .stroke(Stroke::NONE)
            .corner_radius(16)
            .inner_margin(Margin::same(0))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 0.;

                // Body area (zero scrollbar when all drawers collapsed!)
                Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .inner_margin(Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        let scroll_h = (body_h - 20.).max(140.);
                        ScrollArea::vertical()
                            .id_salt(("settings-tab-body", tab))
                            .auto_shrink([false, false])
                            .max_height(scroll_h)
                            .min_scrolled_height(scroll_h)
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.spacing_mut().item_spacing = vec2(8., 8.);
                                match tab {
                                    TAB_APP => self.tab_app(ui),
                                    TAB_ENGINE => self.tab_engine(ui),
                                    TAB_CAPTIONS => self.tab_captions(ui),
                                    TAB_REVIEW => self.tab_review(ui),
                                    TAB_CHATBOX => self.tab_chatbox(ui),
                                    _ => self.tab_audio(ui, ctx),
                                }
                            });
                    });

                // Sticky Footer (44px, WELL fill)
                Frame::new()
                    .fill(WELL)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius {
                        nw: 0,
                        ne: 0,
                        sw: 16,
                        se: 16,
                    })
                    .inner_margin(Margin::symmetric(14, 6))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.set_height(32.);
                        ui.horizontal_centered(|ui| {
                            if ui
                                .add(
                                    Button::new(
                                        RichText::new(l.t(
                                            "원클릭 설정 체크 열기",
                                            "Open setup check",
                                            "設定チェックを開く",
                                            "打开设置检查",
                                        ))
                                        .size(12.)
                                        .color(ACCENT_TEXT),
                                    )
                                    .frame(false),
                                )
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .clicked()
                            {
                                self.open_checks(ctx);
                            }

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 8.;
                                let save_apply_lbl = if self.running {
                                    l.t(
                                        "저장하고 적용",
                                        "Save & apply",
                                        "保存して適用",
                                        "保存并应用",
                                    )
                                } else {
                                    l.t(
                                        "저장하고 통역 시작",
                                        "Save & start",
                                        "保存して開始",
                                        "保存并开始",
                                    )
                                };
                                if ui
                                    .add(
                                        Button::new(bold(save_apply_lbl, 12.5).color(CTA_FG))
                                            .fill(CTA_BG)
                                            .stroke(Stroke::NONE)
                                            .corner_radius(99)
                                            .min_size(vec2(104., 30.)),
                                    )
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    self.finish_setup(ctx);
                                }
                                if ui
                                    .add(
                                        Button::new(
                                            bold(
                                                l.t(
                                                    "설정만 저장",
                                                    "Save only",
                                                    "設定のみ保存",
                                                    "仅保存",
                                                ),
                                                12.,
                                            )
                                            .color(TEXT_SECONDARY),
                                        )
                                        .fill(SECONDARY_BTN)
                                        .stroke(Stroke::NONE)
                                        .corner_radius(99)
                                        .min_size(vec2(86., 30.)),
                                    )
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    self.save_draft_only(ctx);
                                }
                            });
                        });
                    });
            });
    }

    // ── SETTINGS TAB 0: 대상 앱 ──────────────────────────────────────────────
    fn tab_app(&mut self, ui: &mut Ui) {
        let l = self.lang;
        let is_vrc = self.draft.s("/app/mode") == "vrchat";
        let out_on = self.draft.translation_active(false);
        let cable = self.cable();
        let text_only = is_vrc && cable.text_only(&self.draft);

        // 3 App mode tiles
        let current_mode = self.draft.s("/app/mode").to_owned();
        let mut next_mode = None;
        ui.columns(3, |cols| {
            for (col, (key, title, desc)) in cols.iter_mut().zip([
                (
                    "vrchat",
                    "VRChat",
                    l.t(
                        "음성 · OSC 챗박스 · VR 연동",
                        "Voice, OSC chatbox & VR",
                        "音声・OSC・VR連動",
                        "语音、OSC聊天框与VR",
                    ),
                ),
                (
                    "discord",
                    "Discord",
                    l.t(
                        "음성 통화 실시간 자막",
                        "Real-time voice call captions",
                        "通話のリアルタイム字幕",
                        "语音通话实时字幕",
                    ),
                ),
                (
                    "custom",
                    l.t("다른 앱", "Another app", "その他のアプリ", "其他应用"),
                    l.t(
                        ".exe 프로세스 직접 지정",
                        "Specify .exe executable",
                        ".exe プロセスを指定",
                        "指定 .exe 进程",
                    ),
                ),
            ]) {
                let active = current_mode == key;
                let (r, resp) =
                    col.allocate_exact_size(vec2(col.available_width(), 62.), Sense::click());
                let p = col.painter();
                p.rect_filled(
                    r,
                    13.,
                    if active {
                        ACTIVE
                    } else if resp.hovered() {
                        ELEVATED
                    } else {
                        PAPER
                    },
                );
                p.text(
                    pos2(r.left() + 12., r.top() + 14.),
                    Align2::LEFT_TOP,
                    title,
                    FontId::new(13.5, FontFamily::Name("Heading".into())),
                    TEXT,
                );
                if active {
                    p.circle_filled(pos2(r.right() - 14., r.top() + 20.), 4., ACCENT);
                }
                p.text(
                    pos2(r.left() + 12., r.bottom() - 12.),
                    Align2::LEFT_BOTTOM,
                    desc,
                    FontId::proportional(11.5),
                    if active { TEXT_SECONDARY } else { MUTE },
                );
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    next_mode = Some(key);
                }
            }
        });
        if let Some(key) = next_mode
            && key != current_mode.as_str()
        {
            self.draft.profile(key);
        }

        // Custom executable row (ONLY visible when Custom)
        if self.draft.s("/app/mode") == "custom" {
            group_card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(bold(
                        l.t(
                            "대상 프로세스",
                            "Target process",
                            "対象プロセス",
                            "目标进程",
                        ),
                        12.5,
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let mut proc_name = self.draft.s("/inbound/process").to_owned();
                        if ui
                            .add(
                                TextEdit::singleline(&mut proc_name)
                                    .desired_width(240.)
                                    .background_color(WELL)
                                    .hint_text("AppName.exe"),
                            )
                            .changed()
                        {
                            self.draft.data["inbound"]["process"] = proc_name.clone().into();
                            self.draft.data["app"]["profiles"]["custom"]["process"] =
                                proc_name.into();
                        }
                    });
                });
            });
        }

        // VRChat 전송 방식 (Gating Rule 1 & 2)
        let sendmode_allowed = is_vrc && out_on;
        ui.add_enabled_ui(sendmode_allowed, |ui| {
            group_card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(bold(
                                l.t(
                                    "VRChat 전송 방식",
                                    "VRChat send mode",
                                    "VRChat 送信方式",
                                    "VRChat 发送方式",
                                ),
                                13.,
                            ));
                            if !sendmode_allowed {
                                badge(
                                    ui,
                                    if !is_vrc {
                                        l.t(
                                            "VRChat 전용",
                                            "VRChat only",
                                            "VRChat 専用",
                                            "仅 VRChat",
                                        )
                                    } else {
                                        l.t(
                                            "내 말 번역 꺼짐",
                                            "Outbound off",
                                            "送信翻訳オフ",
                                            "语音翻译关闭",
                                        )
                                    },
                                    WELL,
                                    MUTE,
                                );
                            }
                        });
                        hint(
                            ui,
                            l.t(
                                "목소리 모드(VB-CABLE) 또는 무언세용 챗박스 텍스트 모드",
                                "Voice mode (VB-CABLE) or chatbox text-only mode",
                                "音声モード (VB-CABLE) またはテキストモード",
                                "语音模式 (VB-CABLE) 或纯文本聊天框模式",
                            ),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(picked) = segmented(
                            ui,
                            text_only,
                            &[
                                (false, l.t("목소리 모드", "Voice", "音声モード", "语音模式")),
                                (true, l.t("텍스트 모드", "Text", "テキスト", "文本模式")),
                            ],
                            210.,
                        ) {
                            if !picked && cable != Cable::Ready {
                                self.voice_help = true;
                            } else {
                                self.draft.data["outbound"]["text_only"] = picked.into();
                                if picked {
                                    self.draft.data["outbound"]["chatbox"] = true.into();
                                }
                            }
                        }
                    });
                });
            });
        });

        // Interface language + Window close behavior (2 columns)
        let mut next_lang: Option<&'static str> = None;
        ui.columns(2, |cols| {
            group_card(&mut cols[0], |ui| {
                ui.horizontal(|ui| {
                    ui.label(bold(
                        l.t("화면 언어", "Interface", "表示言語", "界面语言"),
                        12.5,
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let cur = match l {
                            Lang::Ko => "ko",
                            Lang::Ja => "ja",
                            Lang::Zh => "zh",
                            Lang::En => "en",
                        };
                        ComboBox::from_id_salt("set-ui-lang")
                            .width(116.)
                            .selected_text(named(lang_name(cur)))
                            .show_ui(ui, |ui| {
                                for code in ["ko", "en", "ja", "zh"] {
                                    if ui
                                        .selectable_label(cur == code, named(lang_name(code)))
                                        .clicked()
                                    {
                                        next_lang = Some(code);
                                    }
                                }
                            });
                    });
                });
            });
            group_card(&mut cols[1], |ui| {
                ui.horizontal(|ui| {
                    ui.label(bold(
                        l.t("창 닫기 동작", "Close action", "閉じる動作", "关闭窗口"),
                        12.5,
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let mut act = self.draft.s("/ui/close_action").to_owned();
                        if act.is_empty() {
                            act = "tray".into();
                        }
                        let tray_lbl = l.t(
                            "트레이 최소화",
                            "Minimize to tray",
                            "トレイへ格納",
                            "最小化到托盘",
                        );
                        let exit_lbl = l.t("완전 종료", "Quit app", "アプリ終了", "完全退出");
                        ComboBox::from_id_salt("set-close-action")
                            .width(122.)
                            .selected_text(if act == "exit" { exit_lbl } else { tray_lbl })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut act, "tray".into(), tray_lbl);
                                ui.selectable_value(&mut act, "exit".into(), exit_lbl);
                            });
                        self.draft.data["ui"]["close_action"] = act.into();
                    });
                });
            });
        });
        if let Some(code) = next_lang {
            self.set_interface_language(code);
        }

        // Collapsible 고급 설정 drawer
        let open = &mut self.adv_open[TAB_APP];
        adv_drawer(
            ui,
            open,
            l.t(
                "고급 설정 (글로벌 단축키 · UI 모드 · SteamVR 자동 등록 · OSC 제어)",
                "Advanced (Global hotkeys · UI mode · SteamVR auto-register · OSC control)",
                "詳細設定 (ホットキー · UI モード · SteamVR 登録 · OSC 制御)",
                "高级设置（全局快捷键 · UI 模式 · SteamVR 注册 · OSC 控制）",
            ),
            |ui| {
                ui.columns(2, |cols| {
                    edit_inline(
                        &mut cols[0],
                        &mut self.draft,
                        "/hotkeys/translation_toggle",
                        l.t("통역 토글", "Toggle translation", "通訳切替", "翻译开关"),
                    );
                    edit_inline(
                        &mut cols[1],
                        &mut self.draft,
                        "/hotkeys/subtitles_toggle",
                        l.t("자막 토글", "Toggle captions", "字幕切替", "字幕开关"),
                    );
                });
                ui.columns(2, |cols| {
                    check_card(
                        &mut cols[0],
                        &mut self.draft,
                        "/steamvr/register",
                        l.t(
                            "SteamVR 자동 시작 등록",
                            "SteamVR auto-start",
                            "SteamVR 自動登録",
                            "SteamVR 自动注册",
                        ),
                    );
                    check_card(
                        &mut cols[1],
                        &mut self.draft,
                        "/steamvr/dashboard_panel",
                        l.t(
                            "SteamVR 대시보드 패널",
                            "SteamVR dashboard",
                            "SteamVR ダッシュボード",
                            "SteamVR 仪表板面板",
                        ),
                    );
                });
                ui.columns(2, |cols| {
                    check_card(
                        &mut cols[0],
                        &mut self.draft,
                        "/control/enabled",
                        l.t(
                            "아바타 OSC 제어 수신",
                            "Avatar OSC control",
                            "アバター OSC 制御",
                            "虚拟形象 OSC 控制",
                        ),
                    );
                    group_card(&mut cols[1], |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(l.t(
                                    "OSC 제어 포트",
                                    "OSC port",
                                    "OSC ポート",
                                    "OSC 端口",
                                ))
                                .size(12.)
                                .color(TEXT_SECONDARY),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let mut port =
                                    self.draft.n("/control/osc_listen_port", 9001.) as u16;
                                if ui
                                    .add(DragValue::new(&mut port).range(1024..=65535))
                                    .changed()
                                {
                                    self.draft.data["control"]["osc_listen_port"] = port.into();
                                }
                            });
                        });
                    });
                });
                group_card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(l.t("UI 실행 모드", "UI mode", "UI モード", "界面模式"))
                                .size(12.)
                                .color(TEXT_SECONDARY),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let cur_ui = match self.draft.s("/ui/mode") {
                                "desktop" => "desktop",
                                "vr" => "vr",
                                _ => "auto",
                            };
                            if let Some(picked) = segmented(
                                ui,
                                cur_ui,
                                &[
                                    ("auto", l.t("자동", "Auto", "自動", "自动")),
                                    (
                                        "desktop",
                                        l.t("데스크톱", "Desktop", "デスクトップ", "桌面"),
                                    ),
                                    ("vr", "VR"),
                                ],
                                236.,
                            ) {
                                self.draft.data["ui"]["mode"] = picked.into();
                            }
                        });
                    });
                });
                check_card(
                    ui,
                    &mut self.draft,
                    "/control/feedback_chatbox",
                    l.t(
                        "번역 ON/OFF를 VRChat 챗박스에 표시",
                        "Show ON/OFF feedback in VRChat chatbox",
                        "ON/OFF をチャットボックスに表示",
                        "在 VRChat 聊天框显示开关反馈",
                    ),
                );
            },
        );
    }

    // ── SETTINGS TAB 1: 번역 엔진 (ONLY active provider's fields!) ───────────
    fn tab_engine(&mut self, ui: &mut Ui) {
        let l = self.lang;
        let out_on = self.draft.translation_active(false);
        let is_vrc = self.draft.s("/app/mode") == "vrchat";
        let text_on = is_vrc && out_on && self.cable().text_only(&self.draft);

        if let Some(p) = engines(ui, self.draft.engine(false), self.draft.gemini_model(), l) {
            self.draft.data["provider"] = p.into();
        }

        let p = self.draft.engine(false).to_owned();
        match p.as_str() {
            "soniox" => {
                // Key + Region (2 columns: 8/12 + 4/12)
                group_card(ui, |ui| {
                    let total_w = ui.available_width();
                    let region_w = 154.;
                    let key_w = (total_w - region_w - 10.).max(200.);
                    ui.horizontal_top(|ui| {
                        ui.allocate_ui_with_layout(
                            vec2(key_w, 0.),
                            Layout::top_down(Align::Min),
                            |ui| {
                                key_input_row(
                                    ui,
                                    &mut self.draft,
                                    &mut self.show_keys,
                                    "soniox",
                                    "/soniox/api_key",
                                    l.t(
                                        "Soniox API 키",
                                        "Soniox API Key",
                                        "Soniox API キー",
                                        "Soniox API 密钥",
                                    ),
                                    "https://console.soniox.com/",
                                    l,
                                );
                            },
                        );
                        ui.allocate_ui_with_layout(
                            vec2(region_w, 0.),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.label(
                                    RichText::new(l.t("서버 리전", "Region", "リージョン", "区域"))
                                        .size(12.)
                                        .color(TEXT_SECONDARY),
                                );
                                let prev_region = self.draft.soniox_region().to_owned();
                                let mut region = prev_region.clone();
                                let rlabel = |r: &str| match r {
                                    "eu" => "Europe (eu)",
                                    "jp" => "Japan (jp)",
                                    "in" => "India (in)",
                                    _ => "US (us)",
                                };
                                ComboBox::from_id_salt("set-soniox-region")
                                    .width(region_w)
                                    .selected_text(rlabel(&region))
                                    .show_ui(ui, |ui| {
                                        for code in ["us", "eu", "jp", "in"] {
                                            ui.selectable_value(
                                                &mut region,
                                                code.into(),
                                                rlabel(code),
                                            );
                                        }
                                    });
                                if region != prev_region {
                                    self.draft.data["soniox"]["region"] = region.into();
                                }
                            },
                        );
                    });
                });

                // Backend selector (Soniox | LLM+Skill | Kagi) + slim Voice Studio row
                group_card(ui, |ui| {
                    let mut backend = self.draft.s("/soniox/translation_backend").to_owned();
                    let cur_b = match backend.as_str() {
                        "llm" => "llm",
                        "kagi" => "kagi",
                        _ => "soniox",
                    };
                    ui.horizontal(|ui| {
                        ui.label(bold(
                            l.t(
                                "번역 백엔드",
                                "Translation backend",
                                "翻訳バックエンド",
                                "翻译后端",
                            ),
                            12.5,
                        ));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if let Some(picked) = segmented(
                                ui,
                                cur_b,
                                &[("soniox", "Soniox"), ("llm", "LLM+Skill"), ("kagi", "Kagi")],
                                252.,
                            ) {
                                backend = picked.into();
                            }
                        });
                    });
                    self.draft.data["soniox"]["translation_backend"] = backend.clone().into();

                    if backend == "llm" {
                        ui.columns(3, |cols| {
                            // LLM provider
                            let mut prov = self.draft.llm_provider().to_owned();
                            let prev = prov.clone();
                            cols[0].label(
                                RichText::new(l.t(
                                    "LLM 제공자",
                                    "LLM provider",
                                    "LLM",
                                    "LLM 提供商",
                                ))
                                .size(11.5)
                                .color(MUTE),
                            );
                            ComboBox::from_id_salt("set-llm-provider")
                                .width(cols[0].available_width())
                                .selected_text(match prov.as_str() {
                                    "openai" => "OpenAI",
                                    "openai_compatible" => "Custom",
                                    _ => "Gemini",
                                })
                                .show_ui(&mut cols[0], |ui| {
                                    ui.selectable_value(&mut prov, "gemini".into(), "Gemini");
                                    ui.selectable_value(&mut prov, "openai".into(), "OpenAI");
                                    ui.selectable_value(
                                        &mut prov,
                                        "openai_compatible".into(),
                                        "Custom (OpenAI)",
                                    );
                                });
                            if prov != prev {
                                self.draft.data["llm"]["provider"] = prov.clone().into();
                                let cur_m = self.draft.s("/llm/model");
                                if cur_m.is_empty() || cur_m == crate::llm::default_model_for(&prev)
                                {
                                    self.draft.data["llm"]["model"] =
                                        crate::llm::default_model_for(&prov).into();
                                }
                            }

                            // LLM model
                            cols[1].label(
                                RichText::new(l.t("모델", "Model", "モデル", "模型"))
                                    .size(11.5)
                                    .color(MUTE),
                            );
                            let mut model = self.draft.s("/llm/model").to_owned();
                            if cols[1]
                                .add(
                                    TextEdit::singleline(&mut model)
                                        .desired_width(cols[1].available_width())
                                        .background_color(WELL)
                                        .hint_text(crate::llm::default_model_for(
                                            self.draft.llm_provider(),
                                        )),
                                )
                                .changed()
                            {
                                self.draft.data["llm"]["model"] = model.into();
                            }

                            // LLM style
                            cols[2].label(
                                RichText::new(l.t("말투", "Style", "口調", "风格"))
                                    .size(11.5)
                                    .color(MUTE),
                            );
                            let mut style = self.draft.llm_style().to_owned();
                            let slabel = |s: &str| match s {
                                "casual" => l.t("캐주얼 반말", "Casual", "カジュアル", "轻松口语"),
                                "polite" => l.t("정중한 존댓말", "Polite", "丁寧語", "礼貌敬语"),
                                "literal" => l.t("원문 직역", "Literal", "直訳", "忠实直译"),
                                _ => l.t("VRChat 구어체", "VRChat", "VRChat 会話", "VRChat 口语"),
                            };
                            ComboBox::from_id_salt("set-llm-style")
                                .width(cols[2].available_width())
                                .selected_text(slabel(&style))
                                .show_ui(&mut cols[2], |ui| {
                                    for opt in LLM_STYLES {
                                        ui.selectable_value(&mut style, opt.into(), slabel(opt));
                                    }
                                });
                            self.draft.data["llm"]["style"] = style.into();
                        });

                        if self.draft.llm_provider() == "openai_compatible" {
                            let mut base = self.draft.s("/llm/base_url").to_owned();
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Base URL").size(11.5).color(MUTE));
                                if ui
                                    .add(
                                        TextEdit::singleline(&mut base)
                                            .id_salt("/llm/base_url")
                                            .background_color(WELL)
                                            .desired_width(ui.available_width())
                                            .font(FontId::monospace(12.))
                                            .hint_text("https://.../v1"),
                                    )
                                    .changed()
                                {
                                    self.draft.data["llm"]["base_url"] = base.into();
                                }
                            });
                        }
                        let llm_key_lbl = if self.draft.s("/llm/api_key").is_empty()
                            && !self.draft.llm_key().is_empty()
                        {
                            l.t(
                                "LLM API 키 (기존 키 자동 재사용 중)",
                                "LLM API Key (auto-reusing configured key)",
                                "LLM API キー (既存キー自動再利用中)",
                                "LLM API 密钥（自动复用已有密钥）",
                            )
                        } else {
                            l.t(
                                "LLM API 키 (비워두면 기존 키 재사용)",
                                "LLM API Key (optional if Gemini/OpenAI key set)",
                                "LLM API キー (空欄で既存キー再利用)",
                                "LLM API 密钥（留空复用已有密钥）",
                            )
                        };
                        key_input_row(
                            ui,
                            &mut self.draft,
                            &mut self.show_keys,
                            "llm",
                            "/llm/api_key",
                            llm_key_lbl,
                            "",
                            l,
                        );
                    } else if backend == "kagi" {
                        let total_w = ui.available_width();
                        let mod_w = 140.;
                        let key_w = (total_w - mod_w - 10.).max(200.);
                        ui.horizontal_top(|ui| {
                            ui.allocate_ui_with_layout(
                                vec2(key_w, 0.),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    key_input_row(
                                        ui,
                                        &mut self.draft,
                                        &mut self.show_keys,
                                        "kagi",
                                        "/kagi/api_key",
                                        l.t(
                                            "Kagi API 키",
                                            "Kagi API Key",
                                            "Kagi API キー",
                                            "Kagi API 密钥",
                                        ),
                                        "https://translate.kagi.com/settings/api-keys",
                                        l,
                                    );
                                },
                            );
                            ui.allocate_ui_with_layout(
                                vec2(mod_w, 0.),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.label(
                                        RichText::new(l.t(
                                            "Kagi 모델",
                                            "Kagi model",
                                            "Kagi モデル",
                                            "Kagi 模型",
                                        ))
                                        .size(12.)
                                        .color(TEXT_SECONDARY),
                                    );
                                    let mut model = self.draft.kagi_model().to_owned();
                                    ComboBox::from_id_salt("set-soniox-kagi-model")
                                        .width(mod_w)
                                        .selected_text(&model)
                                        .show_ui(ui, |ui| {
                                            for opt in KAGI_MODELS {
                                                ui.selectable_value(&mut model, opt.into(), opt);
                                            }
                                        });
                                    self.draft.data["kagi"]["model"] = model.into();
                                },
                            );
                        });
                    }

                    // Slim Voice Studio Row (Gating Rules 2 & 3)
                    let voice_allowed = out_on && !text_on;
                    ui.add_enabled_ui(voice_allowed, |ui| {
                        self.voices.panel(ui, &mut self.draft, l, &self.rt);
                    });
                });
            }
            "gemini" => {
                group_card(ui, |ui| {
                    key_input_row(
                        ui,
                        &mut self.draft,
                        &mut self.show_keys,
                        "gemini",
                        "/api_key",
                        l.t(
                            "Gemini API 키",
                            "Gemini API Key",
                            "Gemini API キー",
                            "Gemini API 密钥",
                        ),
                        "https://aistudio.google.com/apikey",
                        l,
                    );
                    ui.add_space(4.);
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(bold(
                                l.t(
                                    "Gemini Live 모델",
                                    "Gemini Live model",
                                    "Gemini Live モデル",
                                    "Gemini Live 模型",
                                ),
                                12.5,
                            ));
                            hint(
                                ui,
                                l.t(
                                    "Google AI Studio 무료 등급 한도 안에서 음성-음성 직통 번역",
                                    "Speech-to-speech translation within Google AI Studio free tier",
                                    "Google AI Studio の無料枠でリアルタイム翻訳",
                                    "可在 Google AI Studio 免费层限额内使用",
                                ),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let model = self.draft.s("/model").to_owned();
                            ComboBox::from_id_salt("set-gemini-model")
                                .width(196.)
                                .selected_text(format!("Gemini {}", self.draft.gemini_model()))
                                .show_ui(ui, |ui| {
                                    for (id, name) in GEMINI_MODELS {
                                        if ui
                                            .selectable_label(model == id, format!("Gemini {name}"))
                                            .clicked()
                                        {
                                            self.draft.data["model"] = id.into();
                                        }
                                    }
                                });
                        });
                    });
                });
            }
            "qwen" => {
                group_card(ui, |ui| {
                    let qwen_url = if self.draft.s("/qwen/endpoint") == "beijing" {
                        "https://bailian.console.aliyun.com/?tab=model#/api-key"
                    } else {
                        "https://modelstudio.console.alibabacloud.com/?tab=model#/api-key"
                    };
                    key_input_row(
                        ui,
                        &mut self.draft,
                        &mut self.show_keys,
                        "qwen",
                        "/qwen/api_key",
                        l.t(
                            "Qwen (DashScope) API 키",
                            "Qwen (DashScope) API Key",
                            "Qwen API キー",
                            "Qwen (百炼) API 密钥",
                        ),
                        qwen_url,
                        l,
                    );
                    ui.add_space(4.);
                    ui.columns(3, |cols| {
                        cols[0].label(
                            RichText::new(l.t(
                                "Qwen 모델",
                                "Qwen model",
                                "Qwen モデル",
                                "Qwen 模型",
                            ))
                            .size(11.5)
                            .color(MUTE),
                        );
                        let mut model = self.draft.s("/qwen/model").to_owned();
                        ComboBox::from_id_salt("set-qwen-model")
                            .width(cols[0].available_width())
                            .selected_text(if model.contains("3.5") {
                                "Qwen 3.5"
                            } else {
                                "Qwen 3.8"
                            })
                            .show_ui(&mut cols[0], |ui| {
                                for (id, label) in [
                                    (
                                        "qwen3.8-livetranslate-flash-realtime",
                                        "Qwen 3.8 (화자 분리)",
                                    ),
                                    ("qwen3.5-livetranslate-flash-realtime", "Qwen 3.5"),
                                ] {
                                    ui.selectable_value(&mut model, id.into(), label);
                                }
                            });
                        self.draft.data["qwen"]["model"] = model.into();

                        cols[1].label(
                            RichText::new(l.t("리전", "Region", "リージョン", "区域"))
                                .size(11.5)
                                .color(MUTE),
                        );
                        let mut ep = self.draft.s("/qwen/endpoint").to_owned();
                        if ep.is_empty() {
                            ep = "intl".into();
                        }
                        ComboBox::from_id_salt("set-qwen-region")
                            .width(cols[1].available_width())
                            .selected_text(&ep)
                            .show_ui(&mut cols[1], |ui| {
                                ui.selectable_value(&mut ep, "intl".into(), "intl");
                                ui.selectable_value(&mut ep, "beijing".into(), "beijing");
                            });
                        self.draft.data["qwen"]["endpoint"] = ep.into();

                        cols[2].label(RichText::new("Workspace ID").size(11.5).color(MUTE));
                        let mut ws = self.draft.s("/qwen/workspace_id").to_owned();
                        if cols[2]
                            .add(
                                TextEdit::singleline(&mut ws)
                                    .desired_width(cols[2].available_width())
                                    .background_color(WELL)
                                    .hint_text("ws-..."),
                            )
                            .changed()
                        {
                            self.draft.data["qwen"]["workspace_id"] = ws.into();
                        }
                    });
                });
            }
            _ => {
                // OpenAI GPT Realtime
                group_card(ui, |ui| {
                    key_input_row(
                        ui,
                        &mut self.draft,
                        &mut self.show_keys,
                        "openai",
                        "/openai/api_key",
                        l.t(
                            "OpenAI API 키",
                            "OpenAI API Key",
                            "OpenAI API キー",
                            "OpenAI API 密钥",
                        ),
                        "https://platform.openai.com/api-keys",
                        l,
                    );
                    ui.add_space(4.);
                    ui.columns(2, |cols| {
                        cols[0].label(
                            RichText::new(l.t(
                                "노이즈 감소",
                                "Noise reduction",
                                "ノイズ低減",
                                "降噪模式",
                            ))
                            .size(11.5)
                            .color(MUTE),
                        );
                        let mut nr = self.draft.s("/openai/noise_reduction").to_owned();
                        let nr_label = |v: &str| match v {
                            "far_field" => "far_field",
                            "" => "off",
                            _ => "near_field (headset)",
                        };
                        ComboBox::from_id_salt("set-gpt-nr")
                            .width(cols[0].available_width())
                            .selected_text(nr_label(&nr))
                            .show_ui(&mut cols[0], |ui| {
                                ui.selectable_value(
                                    &mut nr,
                                    "near_field".into(),
                                    "near_field (headset)",
                                );
                                ui.selectable_value(&mut nr, "far_field".into(), "far_field");
                                ui.selectable_value(&mut nr, String::new(), "off");
                            });
                        self.draft.data["openai"]["noise_reduction"] = nr.into();

                        cols[1].label(
                            RichText::new(l.t(
                                "전사 모델",
                                "Transcription",
                                "文字起こし",
                                "转录模型",
                            ))
                            .size(11.5)
                            .color(MUTE),
                        );
                        let mut tr = self.draft.s("/openai/transcribe_model").to_owned();
                        ComboBox::from_id_salt("set-gpt-trans")
                            .width(cols[1].available_width())
                            .selected_text(if tr.is_empty() {
                                "gpt-realtime-whisper"
                            } else {
                                &tr
                            })
                            .show_ui(&mut cols[1], |ui| {
                                for opt in [
                                    "gpt-realtime-whisper",
                                    "gpt-4o-transcribe",
                                    "gpt-4o-mini-transcribe",
                                ] {
                                    ui.selectable_value(&mut tr, opt.into(), opt);
                                }
                            });
                        self.draft.data["openai"]["transcribe_model"] = tr.into();
                    });
                });
            }
        }

        // Collapsible 고급 설정 drawer
        let open = &mut self.adv_open[TAB_ENGINE];
        adv_drawer(
            ui,
            open,
            l.t(
                "고급 설정 (용어집 Glossary · 스킬 파일 · 문장 끊기 지연 · 화자 유지)",
                "Advanced (Glossary · Skill file · Endpoint delay · Speaker IDs)",
                "詳細設定 (用語集 · スキルファイル · エンドポイント待機 · 話者保持)",
                "高级设置（术语表 · 技能文件 · 断句延迟 · 说话人保持）",
            ),
            |ui| {
                edit_multiline(
                    ui,
                    &mut self.draft,
                    "/outbound/glossary",
                    l.t(
                        "번역 용어집 (원문=번역, 한 줄에 하나)",
                        "Glossary (source=target, one per line)",
                        "用語集 (原文=訳文)",
                        "术语表 (原文=译文)",
                    ),
                );
                if p == "soniox" {
                    ui.columns(2, |cols| {
                        check_card(
                            &mut cols[0],
                            &mut self.draft,
                            "/soniox/quick_endpoints",
                            l.t(
                                "빠른 문장 확정",
                                "Quick endpoints",
                                "早い文確定",
                                "快速断句",
                            ),
                        );
                        check_card(
                            &mut cols[1],
                            &mut self.draft,
                            "/soniox/keep_speaker_context",
                            l.t(
                                "짧은 무음 중 화자 번호 유지",
                                "Keep speaker IDs",
                                "話者番号を保持",
                                "保留说话人编号",
                            ),
                        );
                    });
                    let mut delay = self.draft.soniox_max_endpoint_delay_ms() as u32;
                    group_card(ui, |ui| {
                        setting_row(
                            ui,
                            l.t(
                                "발화 종료 대기 (ms)",
                                "Endpoint delay (ms)",
                                "発話終了待機 (ms)",
                                "结束等待 (ms)",
                            ),
                            |ui| {
                                ui.visuals_mut().selection.bg_fill = ACCENT;
                                ui.add(
                                    Slider::new(&mut delay, 300..=3000)
                                        .step_by(50.)
                                        .suffix(" ms")
                                        .trailing_fill(true),
                                );
                            },
                        );
                    });
                    self.draft.data["soniox"]["max_endpoint_delay_ms"] = delay.into();
                    edit_inline(
                        ui,
                        &mut self.draft,
                        "/soniox/voice",
                        l.t(
                            "목소리 이름 / ID",
                            "Voice name / ID",
                            "音声名 / ID",
                            "声音名称 / ID",
                        ),
                    );
                    if self.draft.s("/soniox/translation_backend") == "llm" {
                        edit_inline(
                            ui,
                            &mut self.draft,
                            "/llm/custom_instructions",
                            l.t(
                                "추가 스타일 지시",
                                "Extra style note",
                                "追加スタイル指示",
                                "附加风格说明",
                            ),
                        );
                        ui.horizontal_wrapped(|ui| {
                            if secondary(
                                ui,
                                l.t(
                                    "스킬 파일 생성 및 열기",
                                    "Create & open skill file",
                                    "スキルファイルを開く",
                                    "创建并打开技能文件",
                                ),
                            )
                            .clicked()
                            {
                                match crate::llm::ensure_local_skill_file(&self.path) {
                                    Ok(skill_path) => {
                                        let path_str = skill_path.to_string_lossy().into_owned();
                                        self.draft.data["llm"]["skill_path"] =
                                            path_str.clone().into();
                                        #[cfg(windows)]
                                        {
                                            use std::os::windows::process::CommandExt;
                                            let _ = std::process::Command::new("cmd")
                                                .creation_flags(0x08000000)
                                                .args(["/C", "start", "", &path_str])
                                                .spawn();
                                        }
                                    }
                                    Err(e) => self.error = e.to_string(),
                                }
                            }
                            if !self.draft.s("/llm/skill_path").is_empty()
                                && secondary(
                                    ui,
                                    l.t(
                                        "기본 스킬 사용",
                                        "Use bundled skill",
                                        "標準スキル",
                                        "内置技能",
                                    ),
                                )
                                .clicked()
                            {
                                self.draft.data["llm"]["skill_path"] = "".into();
                            }
                        });
                    }
                } else if p == "qwen" && self.draft.s("/qwen/model").contains("3.5") {
                    let mut src = self.draft.s("/outbound/source_language").to_owned();
                    let default_lbl = l.t(
                        "기본값 (영어)",
                        "Default (English)",
                        "既定 (英語)",
                        "默认 (英语)",
                    );
                    group_card(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(l.t(
                                "내가 말하는 언어",
                                "Spoken language",
                                "話す言語",
                                "我说的语言",
                            ));
                            ComboBox::from_id_salt("set-qwen-src")
                                .selected_text(if src.is_empty() {
                                    named(default_lbl)
                                } else {
                                    named(lang_name(&src))
                                })
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut src, String::new(), default_lbl);
                                    for &(code, _) in LANGUAGES {
                                        ui.selectable_value(
                                            &mut src,
                                            code.into(),
                                            named(lang_name(code)),
                                        );
                                    }
                                });
                        });
                    });
                    self.draft.data["outbound"]["source_language"] = src.into();
                }
            },
        );
    }

    // ── SETTINGS TAB 2: 자막 ─────────────────────────────────────────────────
    fn tab_captions(&mut self, ui: &mut Ui) {
        let l = self.lang;
        let in_on = self.draft.translation_active(true);

        // Master switch card
        group_card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(bold(
                        l.t(
                            "상대방 자막 활성화",
                            "Enable incoming captions",
                            "相手の字幕を有効化",
                            "启用对方字幕",
                        ),
                        13.,
                    ));
                    hint(
                        ui,
                        l.t(
                            "끄면 데스크톱·HMD 자막과 챗박스 번역이 함께 비활성화됩니다.",
                            "Turning this off disables desktop/HMD captions and chatbox translation.",
                            "オフにするとデスクトップ・HMD字幕とチャット翻訳が無効になります。",
                            "关闭后桌面/HMD字幕和聊天框翻译将同时禁用。",
                        ),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if switch(ui, in_on, ACCENT, l.incoming()).clicked() {
                        self.draft.data["inbound"]["enabled"] = true.into();
                        self.draft.data["dashboard"]["subtitles_on"] = (!in_on).into();
                    }
                });
            });
        });

        // Dependent group (Gating Rule 7: disabled when 상대방 자막 OFF)
        ui.add_enabled_ui(in_on, |ui| {
            // Desktop & HMD overlay toggles (2 columns)
            ui.columns(2, |cols| {
                group_card(&mut cols[0], |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(bold(
                                l.t(
                                    "데스크톱 자막 창",
                                    "Desktop captions",
                                    "デスクトップ字幕",
                                    "桌面字幕窗",
                                ),
                                12.5,
                            ));
                            let desk_on = self.draft.b("/ui/desktop_subtitles");
                            if ui
                                .add_enabled(
                                    desk_on,
                                    Button::new(
                                        RichText::new(if self.overlay.editing {
                                            l.t("편집 완료", "Done editing", "調整完了", "完成调整")
                                        } else {
                                            l.t(
                                                "창 크기·위치 편집",
                                                "Move & resize",
                                                "サイズ・位置編集",
                                                "调整大小和位置",
                                            )
                                        })
                                        .size(11.5)
                                        .color(ACCENT_TEXT),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                if self.overlay.editing {
                                    self.overlay.finish_edit();
                                } else {
                                    self.overlay.editing = true;
                                }
                            }
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let on = self.draft.b("/ui/desktop_subtitles");
                            if switch(ui, on, ACCENT, "Desktop captions").clicked() {
                                self.draft.data["ui"]["desktop_subtitles"] = (!on).into();
                                if on {
                                    self.overlay.finish_edit();
                                }
                            }
                        });
                    });
                });

                group_card(&mut cols[1], |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(bold(
                                l.t(
                                    "SteamVR HMD 자막",
                                    "SteamVR HMD captions",
                                    "SteamVR HMD 字幕",
                                    "SteamVR HMD 字幕",
                                ),
                                12.5,
                            ));
                            hint(
                                ui,
                                l.t(
                                    "시야 하단 부유 글래스",
                                    "Floating HMD glass",
                                    "視界下部の字幕",
                                    "视野下方悬浮字幕",
                                ),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let on = self.draft.b("/overlay/enabled");
                            if switch(ui, on, ACCENT, "SteamVR HMD captions").clicked() {
                                self.draft.data["overlay"]["enabled"] = (!on).into();
                            }
                        });
                    });
                });
            });

            // Caption engine + 3 sliders
            group_card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(bold(
                        l.t(
                            "자막 전용 엔진",
                            "Caption engine",
                            "字幕専用エンジン",
                            "字幕专用引擎",
                        ),
                        12.5,
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let mut selected = self.draft.s("/inbound/provider").to_owned();
                        let same = l.t(
                            "내 말 번역과 동일",
                            "Same as outbound",
                            "送信側と同じ",
                            "与语音翻译相同",
                        );
                        ComboBox::from_id_salt("set-cap-engine")
                            .width(210.)
                            .selected_text(if selected.is_empty() {
                                same
                            } else {
                                engine_name(&selected)
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut selected, String::new(), same);
                                for p in ENGINES {
                                    ui.selectable_value(&mut selected, p.into(), engine_name(p));
                                }
                            });
                        self.draft.data["inbound"]["provider"] = selected.into();
                    });
                });

                ui.add_space(4.);
                ui.columns(3, |cols| {
                    let mut cfont =
                        self.draft.n("/ui/caption_font_size", 15.).clamp(12., 48.) as u32;
                    cols[0].horizontal(|ui| {
                        hint(ui, l.t("콘솔 글자", "Console", "コンソール", "控制台"));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(bold(&format!("{cfont}px"), 12.));
                        });
                    });
                    cols[0].visuals_mut().selection.bg_fill = ACCENT;
                    cols[0].spacing_mut().slider_width = cols[0].available_width();
                    cols[0].add(
                        Slider::new(&mut cfont, 12..=48)
                            .show_value(false)
                            .trailing_fill(true),
                    );
                    self.draft.data["ui"]["caption_font_size"] = cfont.into();

                    let mut ofont = self.draft.n("/overlay/font_size", 27.).clamp(18., 40.) as u32;
                    cols[1].horizontal(|ui| {
                        hint(
                            ui,
                            l.t("오버레이 글자", "Overlay", "オーバーレイ", "浮窗字号"),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(bold(&format!("{ofont}px"), 12.));
                        });
                    });
                    cols[1].visuals_mut().selection.bg_fill = ACCENT;
                    cols[1].spacing_mut().slider_width = cols[1].available_width();
                    cols[1].add(
                        Slider::new(&mut ofont, 18..=40)
                            .show_value(false)
                            .trailing_fill(true),
                    );
                    self.draft.data["overlay"]["font_size"] = ofont.into();

                    let mut lines = self.draft.n("/overlay/lines", 3.).clamp(1., 6.) as u32;
                    let hold = self
                        .draft
                        .n("/overlay/display_sec", 7.)
                        .round()
                        .clamp(3., 15.) as u32;
                    cols[2].horizontal(|ui| {
                        hint(
                            ui,
                            l.t(
                                "표시 줄 · 유지",
                                "Lines · Hold",
                                "行数 · 維持",
                                "行数 · 停留",
                            ),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(bold(&format!("{lines} / {hold}s"), 12.));
                        });
                    });
                    cols[2].visuals_mut().selection.bg_fill = ACCENT;
                    cols[2].spacing_mut().slider_width = cols[2].available_width();
                    cols[2].add(
                        Slider::new(&mut lines, 1..=6)
                            .show_value(false)
                            .trailing_fill(true),
                    );
                    self.draft.data["overlay"]["lines"] = lines.into();
                });
            });

            // Collapsible 고급 설정 drawer
            let open = &mut self.adv_open[TAB_CAPTIONS];
            let vad_on = self.draft.b("/inbound/vad_enabled");
            adv_drawer(
                ui,
                open,
                l.t(
                    "고급 설정 (원문 병기 · 유지 시간 · 인바운드 VAD · 상대 음성 재생)",
                    "Advanced (Show original · Hold time · Inbound VAD · Incoming audio)",
                    "詳細設定 (原文表示 · 維持時間 · インバウンド VAD · 音声再生)",
                    "高级设置（显示原文 · 停留时间 · 入站 VAD · 播放对方语音）",
                ),
                |ui| {
                    ui.columns(2, |cols| {
                        check_card(
                            &mut cols[0],
                            &mut self.draft,
                            "/overlay/show_source",
                            l.t(
                                "원문 함께 표시",
                                "Show original text",
                                "原文を表示",
                                "显示原文",
                            ),
                        );
                        check_card(
                            &mut cols[1],
                            &mut self.draft,
                            "/inbound/vad_enabled",
                            l.t(
                                "인바운드 VAD",
                                "Inbound VAD",
                                "インバウンド VAD",
                                "入站 VAD",
                            ),
                        );
                    });

                    // Hold sec slider
                    let mut hold = self.draft.n("/overlay/display_sec", 7.).clamp(3., 15.) as f32;
                    group_card(ui, |ui| {
                        setting_row(
                            ui,
                            l.t(
                                "자막 유지 시간 (초)",
                                "Hold time (s)",
                                "維持時間 (秒)",
                                "停留时间（秒）",
                            ),
                            |ui| {
                                ui.visuals_mut().selection.bg_fill = ACCENT;
                                ui.add(
                                    Slider::new(&mut hold, 3.0..=15.0)
                                        .step_by(1.0)
                                        .suffix(" s")
                                        .trailing_fill(true),
                                );
                            },
                        );
                    });
                    self.draft.data["overlay"]["display_sec"] = (hold as f64).into();

                    // Gating Rule 11: VAD sliders disabled when 인바운드 VAD OFF
                    ui.add_enabled_ui(in_on && vad_on, |ui| {
                        ui.columns(2, |cols| {
                            let mut th =
                                self.draft.n("/inbound/vad_threshold", 0.5).clamp(0.1, 0.9) as f32;
                            group_card(&mut cols[0], |ui| {
                                ui.horizontal(|ui| {
                                    hint(
                                        ui,
                                        l.t("VAD 임계값", "VAD threshold", "VAD 閾値", "VAD 阈值"),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(bold(&format!("{th:.2}"), 12.));
                                    });
                                });
                                ui.visuals_mut().selection.bg_fill = ACCENT;
                                ui.spacing_mut().slider_width = ui.available_width();
                                ui.add(
                                    Slider::new(&mut th, 0.1..=0.9)
                                        .step_by(0.05)
                                        .show_value(false)
                                        .trailing_fill(true),
                                );
                            });
                            self.draft.data["inbound"]["vad_threshold"] = (th as f64).into();

                            let mut hang = self
                                .draft
                                .n("/inbound/vad_hangover_sec", 0.35)
                                .clamp(0.1, 1.5) as f32;
                            group_card(&mut cols[1], |ui| {
                                ui.horizontal(|ui| {
                                    hint(
                                        ui,
                                        l.t("발화 후 유지", "Hangover", "発話後維持", "语音保持"),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(bold(&format!("{:.0} ms", hang * 1000.), 12.));
                                    });
                                });
                                ui.visuals_mut().selection.bg_fill = ACCENT;
                                ui.spacing_mut().slider_width = ui.available_width();
                                ui.add(
                                    Slider::new(&mut hang, 0.1..=1.5)
                                        .step_by(0.05)
                                        .show_value(false)
                                        .trailing_fill(true),
                                );
                            });
                            self.draft.data["inbound"]["vad_hangover_sec"] = (hang as f64).into();
                        });
                    });

                    ui.columns(2, |cols| {
                        check_card(
                            &mut cols[0],
                            &mut self.draft,
                            "/inbound/play_audio",
                            l.t(
                                "상대 번역 음성 재생",
                                "Play incoming voice",
                                "相手の翻訳音声再生",
                                "播放对方译音",
                            ),
                        );
                        check_card(
                            &mut cols[1],
                            &mut self.draft,
                            "/inbound/allow_system_audio",
                            l.t(
                                "시스템 오디오 폴백",
                                "System audio fallback",
                                "システム音声フォールバック",
                                "系统音频回退",
                            ),
                        );
                    });
                    if self.draft.b("/inbound/play_audio") {
                        group_card(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(l.t(
                                        "상대 음성 출력 장치",
                                        "Incoming audio output",
                                        "相手音声の出力先",
                                        "对方语音输出设备",
                                    ))
                                    .size(12.)
                                    .color(TEXT_SECONDARY),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let saved = self.draft.s("/inbound/audio_device");
                                    let matched =
                                        crate::setup::selected_output(&self.devices.outputs, saved)
                                            .to_owned();
                                    let mut dev = matched.clone();
                                    ComboBox::from_id_salt("set-cap-audio-dev")
                                        .width(240.)
                                        .truncate()
                                        .selected_text(if dev.is_empty() {
                                            RichText::new(l.default_device())
                                        } else {
                                            named(&dev)
                                        })
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(
                                                &mut dev,
                                                String::new(),
                                                l.default_device(),
                                            );
                                            for n in &self.devices.outputs {
                                                ui.selectable_value(&mut dev, n.clone(), named(n));
                                            }
                                        });
                                    if dev != matched {
                                        self.draft.data["inbound"]["audio_device"] = dev.into();
                                    }
                                });
                            });
                        });
                    }
                },
            );
        });
    }

    // ── SETTINGS TAB 3: 챗박스 검수 (BOTH Kagi 역번역 + LLM 자체 검수!) ──────
    fn tab_review(&mut self, ui: &mut Ui) {
        let l = self.lang;
        let is_vrc = self.draft.s("/app/mode") == "vrchat";
        let out_on = self.draft.translation_active(false);
        let text_on = is_vrc && out_on && self.cable().text_only(&self.draft);
        let osc_locked = text_on;
        let osc_effective = is_vrc && out_on && (self.draft.b("/outbound/chatbox") || osc_locked);
        let rev_effective = osc_effective && self.draft.b("/review/enabled");
        let is_kagi = review_uses_kagi(&self.draft);

        // Row 1: OSC Chatbox + Pre-send Review (2 columns)
        ui.columns(2, |cols| {
            // Gating Rules 1, 2, 3, 12 (locked ON & dimmed when osc_locked, no redundant chip)
            let osc_editable = is_vrc && out_on && !osc_locked;
            cols[0].add_enabled_ui(osc_editable, |ui| {
                group_card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(bold(
                                l.t(
                                    "VRChat 챗박스 전송",
                                    "VRChat chatbox",
                                    "VRChat チャット送信",
                                    "VRChat 聊天框",
                                ),
                                12.5,
                            ));
                            hint(
                                ui,
                                if !is_vrc {
                                    l.t("VRChat 전용", "VRChat only", "VRChat 専用", "仅 VRChat")
                                } else if !out_on {
                                    l.t(
                                        "내 말 번역 꺼짐",
                                        "Outbound off",
                                        "送信翻訳オフ",
                                        "语音翻译关闭",
                                    )
                                } else {
                                    l.t("OSC 자동 출력", "OSC output", "OSC 出力", "OSC 输出")
                                },
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if switch(ui, osc_effective, ACCENT, "VRChat chatbox").clicked() {
                                let next = !self.draft.b("/outbound/chatbox");
                                self.draft.data["outbound"]["chatbox"] = next.into();
                            }
                        });
                    });
                });
            });

            // Gating Rule 4: 전송 전 검수 disabled when OSC OFF
            cols[1].add_enabled_ui(osc_effective, |ui| {
                group_card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(bold(
                                l.t(
                                    "전송 전 검수",
                                    "Pre-send review",
                                    "送信前確認",
                                    "发送前审核",
                                ),
                                12.5,
                            ));
                            hint(
                                ui,
                                if !osc_effective {
                                    l.t(
                                        "챗박스 전송 꺼짐",
                                        "Chatbox off",
                                        "チャット送信オフ",
                                        "聊天框发送关闭",
                                    )
                                } else {
                                    l.t(
                                        "5초 내 역번역 확인",
                                        "5s back-translation check",
                                        "5秒間の逆翻訳確認",
                                        "5秒内回译确认",
                                    )
                                },
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if switch(ui, rev_effective, ACCENT, "Pre-send review").clicked() {
                                let next = !self.draft.b("/review/enabled");
                                self.draft.data["review"]["enabled"] = next.into();
                            }
                        });
                    });
                });
            });
        });

        // Row 2: 검수 역번역 엔진 (Gating Rule 5: disabled when !rev_effective)
        ui.add_enabled_ui(rev_effective, |ui| {
            group_card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(bold(
                        l.t(
                            "검수 역번역 엔진",
                            "Review back-translation engine",
                            "検収逆翻訳エンジン",
                            "审核回译引擎",
                        ),
                        12.5,
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let cur = if is_kagi { "kagi" } else { "llm" };
                        if let Some(picked) = segmented(
                            ui,
                            cur,
                            &[
                                (
                                    "kagi",
                                    l.t("Kagi 역번역", "Kagi", "Kagi 逆翻訳", "Kagi 回译"),
                                ),
                                (
                                    "llm",
                                    l.t("LLM 자체 검수", "LLM review", "LLM 自己検収", "LLM 自检"),
                                ),
                            ],
                            238.,
                        ) {
                            self.draft.data["review"]["backend"] = picked.into();
                        }
                    });
                });

                ui.add_space(4.);
                if is_kagi {
                    let total_w = ui.available_width();
                    let mod_w = 136.;
                    let key_w = (total_w - mod_w - 10.).max(200.);
                    ui.horizontal_top(|ui| {
                        ui.allocate_ui_with_layout(
                            vec2(key_w, 0.),
                            Layout::top_down(Align::Min),
                            |ui| {
                                key_input_row(
                                    ui,
                                    &mut self.draft,
                                    &mut self.show_keys,
                                    "kagi",
                                    "/kagi/api_key",
                                    l.t("Kagi API 키", "Kagi API Key", "Kagi API キー", "Kagi API 密钥"),
                                    "https://translate.kagi.com/settings/api-keys",
                                    l,
                                );
                            },
                        );
                        ui.allocate_ui_with_layout(
                            vec2(mod_w, 0.),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.label(
                                    RichText::new(l.t("Kagi 모델", "Kagi model", "Kagi モデル", "Kagi 模型"))
                                        .size(12.)
                                        .color(TEXT_SECONDARY),
                                );
                                let mut model = self.draft.kagi_model().to_owned();
                                ComboBox::from_id_salt("set-review-kagi-model")
                                    .width(mod_w)
                                    .selected_text(&model)
                                    .show_ui(ui, |ui| {
                                        for opt in KAGI_MODELS {
                                            ui.selectable_value(&mut model, opt.into(), opt);
                                        }
                                    });
                                self.draft.data["kagi"]["model"] = model.into();
                            },
                        );
                    });
                } else {
                    well(ui, |ui| {
                        ui.horizontal_top(|ui| {
                            let model = self.draft.llm_model();
                            let msg = match l {
                                Lang::Ko => format!(
                                    "LLM 자체 검수 활성 · {model} 모델이 어조·의미·역번역을 함께 검증합니다."
                                ),
                                Lang::Ja => format!(
                                    "LLM 自己検収有効 · {model} がニュアンスと逆翻訳を同時検証します。"
                                ),
                                Lang::Zh => format!(
                                    "LLM 自检已启用 · {model} 将同时检查语气、含义与回译。"
                                ),
                                Lang::En => format!(
                                    "LLM self-review active · {model} verifies tone, meaning & back-translation."
                                ),
                            };
                            let text_w = (ui.available_width() - 120.).max(180.);
                            ui.allocate_ui_with_layout(
                                vec2(text_w, 0.),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.add(
                                        Label::new(
                                            RichText::new(msg).size(12.).color(TEXT_SECONDARY),
                                        )
                                        .wrap(),
                                    );
                                },
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                badge(
                                    ui,
                                    if self.draft.llm_ready() {
                                        l.t("별도 키 불필요", "Ready", "追加キー不要", "无需额外密钥")
                                    } else {
                                        l.t("LLM 키 필요", "LLM key needed", "LLM キー必要", "需要 LLM 密钥")
                                    },
                                    if self.draft.llm_ready() {
                                        ACCENT_TINT
                                    } else {
                                        ROSE_BG
                                    },
                                    if self.draft.llm_ready() {
                                        ACCENT_TEXT
                                    } else {
                                        ROSE_TEXT
                                    },
                                );
                            });
                        });
                    });
                }
            });
        });

        // Row 3: AI 검수 통과 시 자동 전송 (Gating Rules 5 & 6: disabled when !rev_effective OR Kagi!)
        let auto_send_allowed = rev_effective && !is_kagi;
        ui.add_enabled_ui(auto_send_allowed, |ui| {
            group_card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(bold(
                                l.t(
                                    "AI 검수 통과 시 자동 전송",
                                    "Auto-send when AI review passes",
                                    "AI 検収通過時に自動送信",
                                    "AI 审核通过时自动发送",
                                ),
                                12.5,
                            ));
                            if !auto_send_allowed {
                                badge(
                                    ui,
                                    if !rev_effective {
                                        l.t(
                                            "전송 전 검수 꺼짐",
                                            "Review off",
                                            "検収オフ",
                                            "审核关闭",
                                        )
                                    } else {
                                        l.t(
                                            "LLM 검수 전용",
                                            "LLM review only",
                                            "LLM 検収専用",
                                            "仅 LLM 审核",
                                        )
                                    },
                                    WELL,
                                    MUTE,
                                );
                            }
                        });
                        hint(
                            ui,
                            l.t(
                                "오역·어조 이상이 감지될 때만 검수 모달을 띄웁니다.",
                                "Opens review only when translation or tone is uncertain.",
                                "誤訳や口調の不安がある時だけ検収モーダルを表示します。",
                                "仅在检测到误译或语气异常时弹出审核窗口。",
                            ),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let on = self.draft.b("/review/auto_send_if_ok");
                        if switch(ui, on, ACCENT, "Auto-send if ok").clicked() {
                            self.draft.data["review"]["auto_send_if_ok"] = (!on).into();
                        }
                    });
                });
            });
        });

        // Row 4: Collapsible 고급 설정 drawer (Gating Rule 4: gated by osc_effective)
        ui.add_enabled_ui(osc_effective, |ui| {
            let open = &mut self.adv_open[TAB_REVIEW];
            adv_drawer(
                ui,
                open,
                l.t(
                    "고급 설정 (VR 검수 패널 너비 · OSC 스트리밍 · 원문 병기 · 알림음)",
                    "Advanced (VR review width · OSC streaming · Include original · SFX)",
                    "詳細設定 (VR 検収パネル幅 · OSC ストリーミング · 原文併記 · 通知音)",
                    "高级设置（VR 审核面板宽度 · OSC 流式传输 · 附带原文 · 提示音）",
                ),
                |ui| {
                    ui.columns(2, |cols| {
                        cols[0].add_enabled_ui(rev_effective, |ui| {
                            let mut w =
                                self.draft.n("/review/width_m", 0.55).clamp(0.35, 0.80) as f32;
                            group_card(ui, |ui| {
                                ui.horizontal(|ui| {
                                    hint(
                                        ui,
                                        l.t(
                                            "VR 검수 패널 너비",
                                            "VR review width",
                                            "VR 検収パネル幅",
                                            "VR 审核面板宽度",
                                        ),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(bold(&format!("{w:.2} m"), 12.));
                                    });
                                });
                                ui.visuals_mut().selection.bg_fill = ACCENT;
                                ui.spacing_mut().slider_width = ui.available_width();
                                ui.add(
                                    Slider::new(&mut w, 0.35..=0.80)
                                        .step_by(0.05)
                                        .show_value(false)
                                        .trailing_fill(true),
                                );
                            });
                            self.draft.data["review"]["width_m"] = (w as f64).into();
                        });
                        check_card(
                            &mut cols[1],
                            &mut self.draft,
                            "/osc/stream_sentences",
                            l.t(
                                "OSC 문장 스트리밍",
                                "OSC sentence streaming",
                                "OSC ストリーミング",
                                "OSC 逐句流式发送",
                            ),
                        );
                    });
                    ui.columns(2, |cols| {
                        check_card(
                            &mut cols[0],
                            &mut self.draft,
                            "/osc/show_source",
                            l.t(
                                "챗박스 원문 병기",
                                "Include original in chatbox",
                                "チャットボックス原文併記",
                                "聊天框附带原文",
                            ),
                        );
                        check_card(
                            &mut cols[1],
                            &mut self.draft,
                            "/osc/notification_sfx",
                            l.t(
                                "챗박스 알림음",
                                "Chatbox notification SFX",
                                "チャット通知音",
                                "聊天框提示音",
                            ),
                        );
                    });
                },
            );
        });
    }

    // ── SETTINGS TAB 4: 챗박스 번역 (Clean rename, 2-option language select)
    fn tab_chatbox(&mut self, ui: &mut Ui) {
        let l = self.lang;
        let is_vrc = self.draft.s("/app/mode") == "vrchat";
        let in_on = self.draft.translation_active(true);
        let cb_master_allowed = is_vrc && in_on;
        let ocr_effective = cb_master_allowed && self.draft.b("/chatbox_reader/enabled");

        // Master switch (Gating Rules 1 & 7)
        ui.add_enabled_ui(cb_master_allowed, |ui| {
            group_card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(bold(
                                l.t(
                                    "상대 챗박스 자동 번역",
                                    "Auto-translate others' chatboxes",
                                    "相手のチャットボックス自動翻訳",
                                    "自动翻译对方聊天框",
                                ),
                                13.,
                            ));
                            if !cb_master_allowed {
                                badge(
                                    ui,
                                    if !is_vrc {
                                        l.t(
                                            "VRChat 전용",
                                            "VRChat only",
                                            "VRChat 専用",
                                            "仅 VRChat",
                                        )
                                    } else {
                                        l.t(
                                            "상대방 자막 꺼짐",
                                            "Captions off",
                                            "字幕オフ",
                                            "字幕关闭",
                                        )
                                    },
                                    WELL,
                                    MUTE,
                                );
                            }
                        });
                        hint(
                            ui,
                            l.t(
                                "무언세(無言勢) 유저의 챗박스 말풍선을 자동 인식해 번역합니다.",
                                "Detects and translates other players' floating VRChat chatboxes.",
                                "無言勢プレイヤーのチャットボックスを自動認識して翻訳します。",
                                "自动识别并翻译无言玩家的 VRChat 聊天框气泡。",
                            ),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if switch(ui, ocr_effective, ACCENT, "Auto chatbox translation").clicked() {
                            let next = !self.draft.b("/chatbox_reader/enabled");
                            self.draft.data["chatbox_reader"]["enabled"] = next.into();
                        }
                    });
                });
            });
        });

        // Dependent body (Gating Rule 8: disabled when 챗박스 번역 OFF)
        ui.add_enabled_ui(ocr_effective, |ui| {
            let mut mode = self.draft.chatbox_reader_mode().to_owned();
            group_card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(bold(
                        l.t("인식 방식", "Recognition mode", "認識方式", "识别方式"),
                        12.5,
                    ));
                    if !ocr_effective {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            hint(
                                ui,
                                if !is_vrc {
                                    l.t("VRChat 전용", "VRChat only", "VRChat 専用", "仅 VRChat")
                                } else if !in_on {
                                    l.t("상대방 자막 꺼짐", "Captions off", "字幕オフ", "字幕关闭")
                                } else {
                                    l.t(
                                        "챗박스 번역 꺼짐",
                                        "Chatbox translation off",
                                        "チャット翻訳オフ",
                                        "聊天框翻译关闭",
                                    )
                                },
                            );
                        });
                    }
                });
                let cur_m = match mode.as_str() {
                    "yolox_ocr" => "yolox_ocr",
                    "ocr" => "ocr",
                    _ => "vision",
                };
                if let Some(picked) = segmented(
                    ui,
                    cur_m,
                    &[
                        ("yolox_ocr", "YOLOX-Nano + OCR"),
                        ("vision", "Vision LLM"),
                        ("ocr", "Windows OCR + LLM"),
                    ],
                    ui.available_width(),
                ) {
                    mode = picked.into();
                }
                self.draft.data["chatbox_reader"]["mode"] = mode.clone().into();

                // Gating Rule 9: YOLOX status row ONLY visible in yolox_ocr
                if mode == "yolox_ocr" {
                    let resolved_model = crate::yolox::resolve_model_path_with_config(
                        self.draft.s("/chatbox_reader/yolox_model_path"),
                        Some(&self.path),
                    );
                    if self.draft.s("/chatbox_reader/yolox_model_path").is_empty()
                        && resolved_model.is_file()
                    {
                        self.draft.data["chatbox_reader"]["yolox_model_path"] =
                            resolved_model.to_string_lossy().into_owned().into();
                    }
                    well(ui, |ui| {
                        ui.horizontal(|ui| {
                            if let Ok(meta) = std::fs::metadata(&resolved_model)
                                && meta.is_file()
                            {
                                let mb = meta.len() as f64 / (1024.0 * 1024.0);
                                let (dr, _) = ui.allocate_exact_size(vec2(8., 14.), Sense::hover());
                                ui.painter().circle_filled(dr.center(), 3.5, ACCENT);
                                ui.label(bold("YOLOX-Nano FP32", 12.));
                                ui.label(
                                    RichText::new(format!(
                                        "{mb:.1} MB {}",
                                        l.t("준비됨", "ready", "準備済み", "就绪")
                                    ))
                                    .size(11.5)
                                    .color(ACCENT_TEXT),
                                );
                            } else {
                                let (dr, _) = ui.allocate_exact_size(vec2(8., 14.), Sense::hover());
                                ui.painter().circle_filled(dr.center(), 3.5, ROSE_TEXT);
                                ui.label(
                                    RichText::new(l.t(
                                        "YOLOX-Nano 모델 미배치",
                                        "YOLOX-Nano model missing",
                                        "YOLOX モデル未配置",
                                        "未找到 YOLOX 模型",
                                    ))
                                    .size(12.)
                                    .color(ROSE_TEXT),
                                );
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add(
                                        Button::new(
                                            RichText::new(l.t(
                                                "자동 선택",
                                                "Auto-locate",
                                                "自動選択",
                                                "自动定位",
                                            ))
                                            .size(11.5)
                                            .color(TEXT_SECONDARY),
                                        )
                                        .fill(SECONDARY_BTN)
                                        .stroke(Stroke::NONE)
                                        .corner_radius(99)
                                        .min_size(vec2(68., 22.)),
                                    )
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    let auto_path =
                                        crate::yolox::auto_select_model_path(Some(&self.path));
                                    self.draft.data["chatbox_reader"]["yolox_model_path"] =
                                        auto_path.to_string_lossy().into_owned().into();
                                }
                            });
                        });
                    });
                }

                // 2-column row: Strictly 2-option OCR 언어 (gated in Vision LLM!) + 스캔 주기
                ui.columns(2, |cols| {
                    let ocr_lang_allowed = ocr_effective && mode != "vision";
                    let mut ocr_opt =
                        normalize_ocr_option(self.draft.s("/chatbox_reader/ocr_language"))
                            .to_owned();
                    let counterpart = lang_name(self.draft.s("/outbound/target_language"));
                    let helper_text = if mode == "vision" {
                        l.t(
                            "Vision LLM 자체 인식",
                            "Vision LLM auto-detect",
                            "Vision LLM 自動認識",
                            "Vision LLM 自动识别",
                        )
                        .to_owned()
                    } else if ocr_opt == "configured" {
                        match l {
                            Lang::Ko => format!("현재 상대 언어({counterpart}) 적용"),
                            Lang::Ja => format!("現在の相手言語({counterpart})を使用"),
                            Lang::Zh => format!("应用当前对方语言({counterpart})"),
                            Lang::En => format!("Uses counterpart ({counterpart})"),
                        }
                    } else {
                        l.t(
                            "Windows 다국어 자동",
                            "Windows multi-lang auto",
                            "Windows 多言語自動",
                            "Windows 多语言自动",
                        )
                        .to_owned()
                    };
                    cols[0].add_enabled_ui(ocr_lang_allowed, |ui| {
                        ui.horizontal(|ui| {
                            hint(ui, l.t("OCR 언어", "OCR language", "OCR 言語", "OCR 语言"));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(RichText::new(&helper_text).size(11.5).color(ACCENT_TEXT));
                            });
                        });
                        let auto_lbl = l.t("자동", "Auto", "自動", "自动");
                        let cfg_lbl = l.t(
                            "설정된 언어",
                            "Configured language",
                            "設定された言語",
                            "已设定的语言",
                        );
                        ComboBox::from_id_salt("set-chatbox-ocr-lang")
                            .width(ui.available_width())
                            .selected_text(if ocr_opt == "configured" {
                                cfg_lbl
                            } else {
                                auto_lbl
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut ocr_opt, "auto".into(), auto_lbl);
                                ui.selectable_value(&mut ocr_opt, "configured".into(), cfg_lbl);
                            });
                    });
                    if ocr_opt != self.draft.s("/chatbox_reader/ocr_language")
                        && (ocr_opt == "auto" || ocr_opt == "configured")
                    {
                        self.draft.data["chatbox_reader"]["ocr_language"] = ocr_opt.into();
                    }

                    let mut interval = self.draft.chatbox_reader_interval_sec() as f32;
                    cols[1].horizontal(|ui| {
                        hint(
                            ui,
                            l.t("스캔 주기", "Scan interval", "スキャン周期", "扫描间隔"),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(bold(&format!("{interval:.1}s"), 12.));
                        });
                    });
                    cols[1].visuals_mut().selection.bg_fill = ACCENT;
                    cols[1].spacing_mut().slider_width = cols[1].available_width();
                    cols[1].add(
                        Slider::new(&mut interval, 1.0..=10.0)
                            .step_by(0.5)
                            .show_value(false)
                            .trailing_fill(true),
                    );
                    self.draft.data["chatbox_reader"]["interval_sec"] = (interval as f64).into();
                });

                // Manual scan hotkey well
                well(ui, |ui| {
                    ui.horizontal(|ui| {
                        hint(
                            ui,
                            l.t(
                                "수동 스캔 단축키",
                                "Manual scan hotkey",
                                "手動スキャンキー",
                                "手动扫描快捷键",
                            ),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let mut hk = self.draft.s("/hotkeys/chatbox_scan").to_owned();
                            if ui
                                .add(
                                    TextEdit::singleline(&mut hk)
                                        .desired_width(140.)
                                        .background_color(SHELL)
                                        .font(FontId::monospace(12.)),
                                )
                                .changed()
                            {
                                self.draft.data["hotkeys"]["chatbox_scan"] = hk.into();
                            }
                        });
                    });
                });
            });

            // Collapsible 고급 설정 drawer
            let open = &mut self.adv_open[TAB_CHATBOX];
            adv_drawer(
                ui,
                open,
                l.t(
                    "고급 설정 (YOLOX 신뢰도 · 모델 경로 · 캡처 대상 프로세스)",
                    "Advanced (YOLOX confidence · Model path · Target process)",
                    "詳細設定 (YOLOX 閾値 · モデルパス · 対象プロセス)",
                    "高级设置（YOLOX 阈值 · 模型路径 · 捕获目标进程）",
                ),
                |ui| {
                    if mode == "yolox_ocr" {
                        let mut conf = self.draft.chatbox_reader_yolox_confidence();
                        group_card(ui, |ui| {
                            setting_row(
                                ui,
                                l.t(
                                    "YOLOX 감지 임계값",
                                    "YOLOX confidence",
                                    "YOLOX 検出閾値",
                                    "YOLOX 检测阈值",
                                ),
                                |ui| {
                                    ui.visuals_mut().selection.bg_fill = ACCENT;
                                    ui.add(
                                        Slider::new(&mut conf, 0.20..=0.90)
                                            .step_by(0.05)
                                            .trailing_fill(true),
                                    );
                                },
                            );
                        });
                        self.draft.data["chatbox_reader"]["yolox_confidence"] =
                            (conf as f64).into();
                        edit_inline(
                            ui,
                            &mut self.draft,
                            "/chatbox_reader/yolox_model_path",
                            l.t(
                                "YOLOX 모델 경로",
                                "YOLOX model path",
                                "YOLOX パス",
                                "YOLOX 模型路径",
                            ),
                        );
                    }
                    edit_inline(
                        ui,
                        &mut self.draft,
                        "/chatbox_reader/process",
                        l.t(
                            "대상 프로세스 (비우면 대상 앱 사용)",
                            "Capture process (empty = app)",
                            "対象プロセス",
                            "目标进程",
                        ),
                    );
                },
            );
        });
    }

    // ── SETTINGS TAB 5: 오디오 장치 ──────────────────────────────────────────
    fn tab_audio(&mut self, ui: &mut Ui, ctx: &Context) {
        let l = self.lang;
        let is_vrc = self.draft.s("/app/mode") == "vrchat";
        let out_on = self.draft.translation_active(false);
        let text_on = is_vrc && out_on && self.cable().text_only(&self.draft);

        group_card(ui, |ui| {
            // Mic row + 내 마이크 찾기 + 다시 찾기
            ui.label(RichText::new(l.input()).size(11.5).color(MUTE));
            ui.horizontal(|ui| {
                let mut mic = self.draft.s("/outbound/mic_device").to_owned();
                let btns_w = 188.;
                let combo_w = (ui.available_width() - btns_w - 10.).max(140.);
                ComboBox::from_id_salt("set-audio-mic")
                    .width(combo_w)
                    .truncate()
                    .selected_text(if mic.is_empty() {
                        RichText::new(l.auto_mic())
                    } else {
                        named(&mic)
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut mic, String::new(), l.auto_mic());
                        for n in &self.devices.inputs {
                            ui.selectable_value(&mut mic, n.clone(), named(n));
                        }
                    });
                self.draft.data["outbound"]["mic_device"] = mic.into();

                if ui
                    .add(
                        Button::new(
                            bold(
                                l.t("내 마이크 찾기", "Find mic", "マイク検索", "查找麦克风"),
                                12.,
                            )
                            .color(ACCENT_TEXT),
                        )
                        .fill(ACCENT_TINT)
                        .stroke(Stroke::NONE)
                        .corner_radius(9)
                        .min_size(vec2(102., 28.)),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    self.open_mic_finder(ctx);
                }
                if ui
                    .add(
                        Button::new(
                            bold(l.t("다시 찾기", "Refresh", "再検出", "刷新"), 12.)
                                .color(TEXT_SECONDARY),
                        )
                        .fill(SECONDARY_BTN)
                        .stroke(Stroke::NONE)
                        .corner_radius(9)
                        .min_size(vec2(76., 28.)),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    self.discover(ctx);
                }
            });

            ui.add_space(4.);

            // TTS Output group (Gating Rule 3: disabled in 텍스트 모드)
            ui.add_enabled_ui(!text_on, |ui| {
                ui.columns(2, |cols| {
                    cols[0].horizontal(|ui| {
                        hint(
                            ui,
                            l.t(
                                "가상 마이크 출력",
                                "Virtual mic output",
                                "仮想マイク出力",
                                "虚拟麦克风输出",
                            ),
                        );
                        if text_on {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                hint(ui, l.t("텍스트 모드", "Text mode", "テキスト", "文本模式"));
                            });
                        }
                    });
                    let saved_tts = self.draft.s("/outbound/tts_device");
                    let matched_tts =
                        crate::setup::selected_output(&self.devices.outputs, saved_tts).to_owned();
                    let mut tts = matched_tts.clone();
                    ComboBox::from_id_salt("set-audio-tts")
                        .width(cols[0].available_width())
                        .truncate()
                        .selected_text(if tts.is_empty() {
                            RichText::new(l.default_device())
                        } else {
                            named(&tts)
                        })
                        .show_ui(&mut cols[0], |ui| {
                            ui.selectable_value(&mut tts, String::new(), l.default_device());
                            for n in &self.devices.outputs {
                                ui.selectable_value(&mut tts, n.clone(), named(n));
                            }
                        });
                    if tts != matched_tts {
                        self.draft.data["outbound"]["tts_device"] = tts.into();
                    }

                    cols[1].label(
                        RichText::new(l.t(
                            "모니터링 출력",
                            "Monitor output",
                            "モニター出力",
                            "监听输出",
                        ))
                        .size(11.5)
                        .color(MUTE),
                    );
                    let saved_mon = self.draft.s("/outbound/monitor_device");
                    let matched_mon =
                        crate::setup::selected_output(&self.devices.outputs, saved_mon).to_owned();
                    let mut mon = matched_mon.clone();
                    ComboBox::from_id_salt("set-audio-mon")
                        .width(cols[1].available_width())
                        .truncate()
                        .selected_text(if mon.is_empty() {
                            RichText::new(l.monitor_off())
                        } else {
                            named(&mon)
                        })
                        .show_ui(&mut cols[1], |ui| {
                            ui.selectable_value(&mut mon, String::new(), l.monitor_off());
                            for n in &self.devices.outputs {
                                ui.selectable_value(&mut mon, n.clone(), named(n));
                            }
                        });
                    if mon != matched_mon {
                        self.draft.data["outbound"]["monitor_device"] = mon.into();
                    }
                });

                ui.add_space(4.);
                let mut volume = self.draft.voice_volume();
                ui.horizontal(|ui| {
                    hint(ui, l.voice_volume());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(bold(&format!("{volume}%"), 12.));
                    });
                });
                ui.visuals_mut().selection.bg_fill = ACCENT;
                ui.spacing_mut().slider_width = ui.available_width();
                ui.add(
                    Slider::new(&mut volume, 0..=200)
                        .step_by(5.)
                        .show_value(false)
                        .trailing_fill(true),
                );
                if volume != self.draft.voice_volume() {
                    self.draft.data["outbound"]["tts_gain"] = (f64::from(volume) / 100.).into();
                }
            });

            if self.cable() == Cable::Missing {
                ui.add_space(4.);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled_ui(self.installer.is_none(), |ui| {
                            secondary(
                                ui,
                                l.t(
                                    "VB-Cable 설치",
                                    "Install VB-Cable",
                                    "VB-Cable を導入",
                                    "安装 VB-Cable",
                                ),
                            )
                        })
                        .inner
                        .clicked()
                    {
                        self.install_driver(ctx);
                    }
                    ui.hyperlink_to(
                        l.t(
                            "VB-Audio 공식 페이지 ↗",
                            "VB-Audio ↗",
                            "VB-Audio 公式 ↗",
                            "VB-Audio 官网 ↗",
                        ),
                        "https://vb-audio.com/Cable/",
                    );
                });
            }
        });

        // Speech restoration filter + Nemotron GPU | DeepFilterNet3 CPU (Gating Rule 10)
        group_card(ui, |ui| {
            let sf_path = Config::speech_filter_path(false);
            let nem_path = Config::nemotron_path(false);
            let sf_on = self.draft.b(sf_path);
            let mut gpu = self.draft.b(nem_path);
            ui.horizontal(|ui| {
                if switch(ui, sf_on, ACCENT, l.speech_filter()).clicked()
                    && let Some(v) = self.draft.data.pointer_mut(sf_path)
                {
                    *v = (!sf_on).into();
                }
                ui.label(bold(
                    l.t(
                        "음성 복원 필터",
                        "Speech restoration",
                        "音声復元フィルター",
                        "语音修复滤镜",
                    ),
                    12.5,
                ));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_enabled_ui(sf_on, |ui| {
                        if let Some(picked) = segmented(
                            ui,
                            gpu,
                            &[(true, "Nemotron GPU"), (false, "DeepFilterNet3 CPU")],
                            252.,
                        ) {
                            gpu = picked;
                            if let Some(v) = self.draft.data.pointer_mut(nem_path) {
                                *v = gpu.into();
                            }
                        }
                    });
                });
            });
        });

        // Collapsible 고급 설정 drawer
        let open = &mut self.adv_open[TAB_AUDIO];
        adv_drawer(
            ui,
            open,
            l.t(
                "고급 설정 (원본 마이크 패스스루 · 에코 가드 · RMS 음성 게이트)",
                "Advanced (Original mic passthrough · Echo guard · RMS gate)",
                "詳細設定 (原音パススルー · エコーガード · RMS ゲート)",
                "高级设置（原声直通 · 回声抑制 · RMS 门限）",
            ),
            |ui| {
                ui.columns(2, |cols| {
                    check_card(
                        &mut cols[0],
                        &mut self.draft,
                        "/outbound/passthrough_while_translating",
                        l.t(
                            "통역 중 원본 패스스루",
                            "Raw mic passthrough",
                            "翻訳中の原音出力",
                            "翻译时直通原声",
                        ),
                    );
                    check_card(
                        &mut cols[1],
                        &mut self.draft,
                        "/outbound/echo_target_language",
                        l.t(
                            "대상 언어 음성 테스트",
                            "Echo target language",
                            "対象言語テスト",
                            "目标语言回声测试",
                        ),
                    );
                });
                ui.columns(2, |cols| {
                    let mut rms = self
                        .draft
                        .n("/audio/voice_rms_threshold", 90.)
                        .clamp(10., 500.) as f32;
                    group_card(&mut cols[0], |ui| {
                        ui.horizontal(|ui| {
                            hint(
                                ui,
                                l.t("RMS 음성 게이트", "RMS threshold", "RMS 閾値", "RMS 门限"),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(bold(&format!("{rms:.0}"), 12.));
                            });
                        });
                        ui.visuals_mut().selection.bg_fill = ACCENT;
                        ui.spacing_mut().slider_width = ui.available_width();
                        ui.add(
                            Slider::new(&mut rms, 10.0..=500.0)
                                .step_by(5.)
                                .show_value(false)
                                .trailing_fill(true),
                        );
                    });
                    self.draft.data["audio"]["voice_rms_threshold"] = (rms as f64).into();

                    let mut eg = self
                        .draft
                        .n("/audio/echo_guard_multiplier", 4.0)
                        .clamp(1.0, 8.0) as f32;
                    group_card(&mut cols[1], |ui| {
                        ui.horizontal(|ui| {
                            hint(
                                ui,
                                l.t(
                                    "에코 가드 배율",
                                    "Echo guard",
                                    "エコーガード",
                                    "回声抑制倍率",
                                ),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(bold(&format!("{eg:.1}x"), 12.));
                            });
                        });
                        ui.visuals_mut().selection.bg_fill = ACCENT;
                        ui.spacing_mut().slider_width = ui.available_width();
                        ui.add(
                            Slider::new(&mut eg, 1.0..=8.0)
                                .step_by(0.5)
                                .show_value(false)
                                .trailing_fill(true),
                        );
                    });
                    self.draft.data["audio"]["echo_guard_multiplier"] = (eg as f64).into();
                });
            },
        );
    }

    // ── CENTERED REVIEW MODAL OVER RIGHT CHAT AREA ONLY ──────────────────────
    fn review_modal_right_area(&mut self, ctx: &Context, right_rect: Rect) {
        let active_prompt = self.review.as_ref().and_then(|r| r.snapshot());
        let is_open = active_prompt.is_some();
        if let Some(p) = &active_prompt {
            self.last_review = Some(p.clone());
            // Ensure desktop window becomes visible if hidden in tray
            platform::ensure_console_visible(ctx);
        }
        let anim = ctx.animate_bool_with_time(Id::new("v5-review-modal-anim"), is_open, 0.20);
        if !is_open && anim <= 0.01 {
            self.last_review = None;
            return;
        }
        let Some(prompt) = active_prompt
            .as_ref()
            .or(self.last_review.as_ref())
            .cloned()
        else {
            return;
        };
        let smooth = anim * anim * (3. - 2. * anim);
        let l = self.lang;

        // Keyboard shortcuts Enter / Esc while active
        let mut decision: Option<bool> = None;
        if is_open {
            // Release focus from the bottom chat input so Enter immediately approves review.
            ctx.memory_mut(|m| m.surrender_focus(Id::new("chat-message-input")));
            let (enter, esc) =
                ctx.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
            if esc {
                decision = Some(false);
            } else if enter && prompt.can_send() {
                decision = Some(true);
            }
            ctx.request_repaint_after(Duration::from_millis(50));
        }

        // Layer 1: Dimmed Scrim STRICTLY over right_rect (Left Sidebar stays bright & interactive!)
        Area::new(Id::new("v5-review-scrim"))
            .order(Order::Middle)
            .fixed_pos(right_rect.min)
            .interactable(is_open)
            .show(ctx, |ui| {
                ui.set_clip_rect(right_rect);
                let (r, _) = ui.allocate_exact_size(right_rect.size(), Sense::click());
                ui.painter().rect_filled(
                    r,
                    16.,
                    Color32::from_rgba_unmultiplied(5, 9, 20, (184. * smooth).round() as u8),
                );
            });

        // Layer 2: Centered Frosted MODAL Card over right_rect
        let card_w = (right_rect.width() - 48.).clamp(340., 512.);
        let remaining = self
            .review
            .as_ref()
            .and_then(|r| r.remaining_sec(&prompt.id))
            .unwrap_or(if is_open { TIMEOUT_SECS } else { 0.0 })
            .clamp(0.0, TIMEOUT_SECS);
        let ratio = (remaining / TIMEOUT_SECS).clamp(0.0, 1.0);
        let slide_y = lerp(12.0..=0.0, smooth);
        let approx_h = 370.;
        let card_pos = pos2(
            right_rect.center().x - card_w * 0.5,
            (right_rect.center().y - approx_h * 0.5 + slide_y).max(right_rect.top() + 18.),
        );

        Area::new(Id::new("v5-review-card"))
            .order(Order::Foreground)
            .fixed_pos(card_pos)
            .interactable(is_open)
            .show(ctx, |ui| {
                ui.set_clip_rect(right_rect);
                Frame::new()
                    .fill(MODAL.gamma_multiply(smooth))
                    .stroke(Stroke::NONE)
                    .corner_radius(20)
                    .inner_margin(20)
                    .shadow(Shadow {
                        offset: [0, 18],
                        blur: 48,
                        spread: 0,
                        color: Color32::from_rgba_unmultiplied(2, 6, 18, (175. * smooth) as u8),
                    })
                    .show(ui, |ui| {
                        ui.set_width(card_w - 40.);
                        ui.spacing_mut().item_spacing.y = 10.;

                        // Header: dot + title + AI reason chip + live 5.0s countdown bar
                        ui.horizontal(|ui| {
                            let (dr, _) = ui.allocate_exact_size(vec2(10., 16.), Sense::hover());
                            ui.painter().circle_filled(
                                dr.center(),
                                4.5,
                                ACCENT.gamma_multiply(smooth),
                            );
                            ui.label(
                                bold(
                                    l.t(
                                        "챗박스 전송 검수",
                                        "Chatbox review",
                                        "チャット送信検収",
                                        "聊天框发送审核",
                                    ),
                                    16.,
                                )
                                .color(TEXT.gamma_multiply(smooth)),
                            );
                            if !prompt.reason.is_empty() {
                                badge(
                                    ui,
                                    &prompt.reason,
                                    ACCENT_TINT.gamma_multiply(smooth),
                                    ACCENT_TEXT.gamma_multiply(smooth),
                                );
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let sec_text = match l {
                                    Lang::Ko => format!("{remaining:.1}초"),
                                    Lang::Ja => format!("{remaining:.1}秒"),
                                    Lang::Zh => format!("{remaining:.1}秒"),
                                    Lang::En => format!("{remaining:.1}s"),
                                };
                                ui.label(
                                    RichText::new(sec_text)
                                        .font(FontId::monospace(12.5))
                                        .color(ACCENT_TEXT.gamma_multiply(smooth)),
                                );
                                let (bar_r, _) =
                                    ui.allocate_exact_size(vec2(76., 6.), Sense::hover());
                                ui.painter()
                                    .rect_filled(bar_r, 3., WELL.gamma_multiply(smooth));
                                if ratio > 0.01 {
                                    let fill = Rect::from_min_size(
                                        bar_r.min,
                                        vec2((bar_r.width() * ratio).max(4.), bar_r.height()),
                                    );
                                    ui.painter().rect_filled(
                                        fill,
                                        3.,
                                        ACCENT.gamma_multiply(smooth),
                                    );
                                }
                            });
                        });

                        // Card 1: 원문 (full-wrapping)
                        well(ui, |ui| {
                            ui.label(
                                bold(l.t("원문", "Original", "原文", "原文"), 11.5).color(MUTE),
                            );
                            ui.add(
                                Label::new(named(&prompt.original).size(14.).color(TEXT_SECONDARY))
                                    .wrap(),
                            );
                        });

                        // Card 2: 보낼 번역 (19px bold, full-wrapping)
                        group_card(ui, |ui| {
                            ui.label(
                                bold(
                                    l.t(
                                        "보낼 번역 (VRChat 챗박스)",
                                        "Outgoing translation (VRChat)",
                                        "送信する訳文 (VRChat)",
                                        "发送译文 (VRChat)",
                                    ),
                                    12.,
                                )
                                .color(ACCENT_TEXT),
                            );
                            ui.add(
                                Label::new(
                                    RichText::new(&prompt.translated)
                                        .font(FontId::new(
                                            19.,
                                            family(&prompt.translated, scripts(), true),
                                        ))
                                        .color(TEXT),
                                )
                                .wrap(),
                            );
                        });

                        // Card 3: 역번역 (full-wrapping)
                        well(ui, |ui| {
                            ui.label(
                                bold(
                                    l.t(
                                        "역번역 검증",
                                        "Back-translation",
                                        "逆翻訳検証",
                                        "回译验证",
                                    ),
                                    11.5,
                                )
                                .color(MUTE),
                            );
                            if !prompt.error.is_empty() {
                                let message = match prompt.error.as_str() {
                                    "review_missing_original" => l.t(
                                        "원문이 없어 전송할 수 없습니다.",
                                        "There is no original text, so this cannot be sent.",
                                        "原文がないため送信できません。",
                                        "没有原文，无法发送。",
                                    ),
                                    "err_kagi_api_key_empty" => l.t(
                                        "Kagi API 키가 필요합니다.",
                                        "A Kagi API key is required.",
                                        "Kagi API キーが必要です。",
                                        "需要 Kagi API 密钥。",
                                    ),
                                    _ => l.t(
                                        "역번역에 실패했습니다. 전송할 수 없습니다.",
                                        "Back-translation failed. This cannot be sent.",
                                        "逆翻訳に失敗しました。送信できません。",
                                        "回译失败，无法发送。",
                                    ),
                                };
                                ui.add(
                                    Label::new(RichText::new(message).size(13.5).color(ROSE_TEXT))
                                        .wrap(),
                                );
                            } else if prompt.reverse.trim().is_empty() {
                                hint(
                                    ui,
                                    l.t(
                                        "역번역 준비 중…",
                                        "Preparing back-translation…",
                                        "逆翻訳を準備中…",
                                        "正在准备回译…",
                                    ),
                                );
                            } else {
                                ui.add(
                                    Label::new(named(&prompt.reverse).size(14.5).color(TEXT))
                                        .wrap(),
                                );
                            }
                        });

                        // Action Buttons: 전송 (Enter) | 건너뛰기 (Esc)
                        ui.add_space(2.);
                        ui.columns(2, |cols| {
                            let can = is_open && prompt.can_send();
                            cols[0].add_enabled_ui(can, |ui| {
                                let dim = if can { 1.0 } else { 0.40 };
                                let btn = ui.add(
                                    Button::new(
                                        bold(
                                            l.t(
                                                "전송  (Enter)",
                                                "Send  (Enter)",
                                                "送信  (Enter)",
                                                "发送  (Enter)",
                                            ),
                                            14.,
                                        )
                                        .color(CTA_FG),
                                    )
                                    .fill(CTA_BG.gamma_multiply(dim))
                                    .stroke(Stroke::NONE)
                                    .corner_radius(13)
                                    .min_size(vec2(ui.available_width(), 42.)),
                                );
                                if can && btn.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                    decision = Some(true);
                                }
                            });

                            let skip_btn = cols[1].add(
                                Button::new(
                                    bold(
                                        l.t(
                                            "건너뛰기  (Esc)",
                                            "Skip  (Esc)",
                                            "スキップ  (Esc)",
                                            "跳过  (Esc)",
                                        ),
                                        14.,
                                    )
                                    .color(TEXT_SECONDARY),
                                )
                                .fill(SECONDARY_BTN)
                                .stroke(Stroke::NONE)
                                .corner_radius(13)
                                .min_size(vec2(cols[1].available_width(), 42.)),
                            );
                            if is_open
                                && skip_btn.on_hover_cursor(CursorIcon::PointingHand).clicked()
                            {
                                decision = Some(false);
                            }
                        });
                    });
            });

        if let (Some(approve), Some(review)) = (decision, &self.review) {
            review.decide(&prompt.id, approve);
            ctx.request_repaint();
        }
    }

    // ── UTILITY MODALS (Search Ctrl+K, Help ?, Voice Cable, About) ───────────
    fn search_dialog(&mut self, ctx: &Context) {
        if !self.search_modal {
            return;
        }
        let l = self.lang;
        let mut close = false;
        let mut jump: Option<usize> = None;
        let modal = Modal::new(Id::new("v5-settings-search"))
            .frame(
                Frame::new()
                    .fill(MODAL)
                    .stroke(Stroke::NONE)
                    .corner_radius(18)
                    .inner_margin(20),
            )
            .show(ctx, |ui| {
                ui.set_width(440.);
                ui.horizontal(|ui| {
                    ui.label(bold(
                        l.t(
                            "빠른 설정 이동 (Ctrl+K)",
                            "Quick jump (Ctrl+K)",
                            "クイック設定移動 (Ctrl+K)",
                            "快速跳转设置 (Ctrl+K)",
                        ),
                        15.,
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if secondary(ui, l.t("닫기", "Close", "閉じる", "关闭")).clicked() {
                            close = true;
                        }
                    });
                });
                ui.add_space(8.);
                let id = Id::new("settings-search-input");
                if self.focus_settings_search {
                    ui.memory_mut(|m| m.request_focus(id));
                    self.focus_settings_search = false;
                }
                let resp = ui.add(
                    TextEdit::singleline(&mut self.settings_search)
                        .id(id)
                        .desired_width(f32::INFINITY)
                        .background_color(WELL)
                        .margin(Margin::symmetric(12, 8))
                        .hint_text(l.t(
                            "키워드 입력 (예: Kagi, YOLOX, 마이크, VAD, 단축키…)",
                            "Type keyword (e.g. Kagi, YOLOX, mic, VAD, hotkey…)",
                            "キーワード入力 (例: Kagi, YOLOX, マイク, VAD…)",
                            "输入关键词（例如 Kagi、YOLOX、麦克风、VAD…）",
                        )),
                );
                if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    self.apply_settings_search();
                }
                ui.add_space(8.);
                let shortcuts = [
                    (
                        TAB_ENGINE,
                        l.t(
                            "API 키 · 용어집",
                            "API Keys · Glossary",
                            "API キー · 用語集",
                            "API 密钥 · 术语表",
                        ),
                        l.t("번역 엔진", "Engine", "翻訳エンジン", "翻译引擎"),
                    ),
                    (
                        TAB_CAPTIONS,
                        l.t(
                            "자막 · 인바운드 VAD",
                            "Captions · VAD",
                            "字幕 · VAD",
                            "字幕 · 入站 VAD",
                        ),
                        l.t("자막", "Captions", "字幕", "字幕"),
                    ),
                    (
                        TAB_REVIEW,
                        l.t(
                            "Kagi/LLM 검수 · OSC",
                            "Kagi/LLM Review · OSC",
                            "Kagi/LLM 検収 · OSC",
                            "Kagi/LLM 审核 · OSC",
                        ),
                        l.t("챗박스 검수", "Review", "送信前検収", "聊天框审核"),
                    ),
                    (
                        TAB_CHATBOX,
                        l.t(
                            "YOLOX-Nano · OCR 언어",
                            "YOLOX-Nano · OCR lang",
                            "YOLOX · OCR 言語",
                            "YOLOX · OCR 语言",
                        ),
                        l.t("챗박스 번역", "Chatbox", "チャット翻訳", "聊天框翻译"),
                    ),
                    (
                        TAB_AUDIO,
                        l.t(
                            "마이크 · 음성 복원 필터",
                            "Mic · Restoration",
                            "マイク · 音声復元",
                            "麦克风 · 语音修复",
                        ),
                        l.t("오디오 장치", "Audio", "オーディオ", "音频设备"),
                    ),
                    (
                        TAB_APP,
                        l.t(
                            "전송 방식 · 단축키",
                            "Send mode · Hotkeys",
                            "送信方式 · キー",
                            "发送方式 · 快捷键",
                        ),
                        l.t("대상 앱", "Target App", "対象アプリ", "目标应用"),
                    ),
                ];
                let q = self.settings_search.trim().to_lowercase();
                for pair in shortcuts.chunks(2) {
                    ui.columns(2, |cols| {
                        for (col, &(tab_idx, title, sub)) in cols.iter_mut().zip(pair.iter()) {
                            let matched = q.is_empty()
                                || title.to_lowercase().contains(&q)
                                || sub.to_lowercase().contains(&q);
                            let dim = if matched { 1.0 } else { 0.40 };
                            let (r, resp) = col.allocate_exact_size(
                                vec2(col.available_width(), 48.),
                                Sense::click(),
                            );
                            col.painter().rect_filled(
                                r,
                                11.,
                                (if resp.hovered() { ACTIVE } else { PAPER }).gamma_multiply(dim),
                            );
                            col.painter().text(
                                pos2(r.left() + 10., r.top() + 10.),
                                Align2::LEFT_TOP,
                                title,
                                FontId::new(12.5, FontFamily::Name("Heading".into())),
                                TEXT.gamma_multiply(dim),
                            );
                            col.painter().text(
                                pos2(r.left() + 10., r.bottom() - 10.),
                                Align2::LEFT_BOTTOM,
                                sub,
                                FontId::proportional(11.),
                                MUTE.gamma_multiply(dim),
                            );
                            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                jump = Some(tab_idx);
                            }
                        }
                    });
                    ui.add_space(4.);
                }
            });
        if let Some(tab_idx) = jump {
            self.setup_page(tab_idx);
            self.search_modal = false;
            self.settings_search.clear();
        } else if close || modal.should_close() {
            self.search_modal = false;
            self.settings_search.clear();
        }
    }

    fn help_dialog(&mut self, ctx: &Context) {
        if !self.help_modal {
            return;
        }
        let l = self.lang;
        let mut close = false;
        let modal = Modal::new(Id::new("v5-help-modal"))
            .frame(
                Frame::new()
                    .fill(MODAL)
                    .stroke(Stroke::NONE)
                    .corner_radius(18)
                    .inner_margin(20),
            )
            .show(ctx, |ui| {
                ui.set_width(420.);
                ui.horizontal(|ui| {
                    ui.label(bold(
                        l.t(
                            "빠른 사용 가이드 & 단축키",
                            "Quick guide & shortcuts",
                            "ガイド＆ショートカット",
                            "快速指南与快捷键",
                        ),
                        15.5,
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if secondary(ui, l.t("닫기", "Close", "閉じる", "关闭")).clicked() {
                            close = true;
                        }
                    });
                });
                ui.add_space(8.);
                for (desc, key) in [
                    (
                        l.t(
                            "통역 켜기 / 끄기",
                            "Toggle translation",
                            "翻訳オン/オフ",
                            "开关翻译",
                        ),
                        self.cfg.s("/hotkeys/translation_toggle"),
                    ),
                    (
                        l.t(
                            "자막 오버레이 토글",
                            "Toggle captions",
                            "字幕切替",
                            "开关字幕",
                        ),
                        self.cfg.s("/hotkeys/subtitles_toggle"),
                    ),
                    (
                        l.t(
                            "상대 챗박스 수동 스캔",
                            "Manual chatbox scan",
                            "チャットスキャン",
                            "手动扫描聊天框",
                        ),
                        self.cfg.s("/hotkeys/chatbox_scan"),
                    ),
                    (
                        l.t(
                            "검수 모달 전송 / 건너뛰기",
                            "Review send / skip",
                            "検収送信 / スキップ",
                            "审核发送 / 跳过",
                        ),
                        "Enter / Esc",
                    ),
                    (
                        l.t(
                            "빠른 설정 검색",
                            "Quick settings jump",
                            "クイック設定検索",
                            "快速搜索设置",
                        ),
                        "Ctrl + K",
                    ),
                ] {
                    well(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(desc).size(12.5).color(TEXT_SECONDARY));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(key)
                                        .font(FontId::monospace(12.))
                                        .color(ACCENT_TEXT),
                                );
                            });
                        });
                    });
                    ui.add_space(4.);
                }
            });
        if close || modal.should_close() {
            self.help_modal = false;
        }
    }

    fn voice_help_dialog(&mut self, ctx: &Context) {
        if !self.voice_help {
            return;
        }
        let l = self.lang;
        let cable = self.cable();
        let mut close = false;
        let modal = Modal::new(Id::new("voice-cable-help"))
            .frame(
                Frame::new()
                    .fill(MODAL)
                    .stroke(Stroke::NONE)
                    .corner_radius(18)
                    .inner_margin(20),
            )
            .show(ctx, |ui| {
                ui.set_max_width(400.);
                ui.label(bold(
                    l.t(
                        "번역 음성 설정",
                        "Translated voice",
                        "翻訳音声の設定",
                        "翻译语音设置",
                    ),
                    16.,
                ));
                ui.add_space(6.);
                ui.add(Label::new(RichText::new(cable.guidance(l)).size(13.).color(TEXT)).wrap());
                ui.add_space(4.);
                hint(
                    ui,
                    l.t(
                        "텍스트 번역과 상대방 자막은 케이블 없이 사용할 수 있습니다.",
                        "Text translation and incoming captions work without the cable.",
                        "テキスト翻訳と相手の字幕はケーブルなしで使えます。",
                        "文字翻译和对方字幕无需虚拟声卡。",
                    ),
                );
                ui.add_space(10.);
                ui.horizontal_wrapped(|ui| {
                    if cable == Cable::Missing {
                        ui.hyperlink_to(
                            l.t(
                                "VB-Audio 공식 설치 페이지 ↗",
                                "VB-Audio download page ↗",
                                "VB-Audio 公式配布ページ ↗",
                                "VB-Audio 官方下载页 ↗",
                            ),
                            "https://vb-audio.com/Cable/",
                        );
                    }
                    if ui
                        .add_enabled_ui(self.devices_rx.is_none(), |ui| {
                            secondary(
                                ui,
                                l.t(
                                    "장치 다시 찾기",
                                    "Refresh devices",
                                    "機器を再検出",
                                    "刷新设备",
                                ),
                            )
                        })
                        .inner
                        .clicked()
                    {
                        self.discover(ctx);
                    }
                    if primary(ui, l.t("닫기", "Close", "閉じる", "关闭")).clicked() {
                        close = true;
                    }
                });
            });
        if close || modal.should_close() {
            self.voice_help = false;
        }
    }

    fn about_dialog(&mut self, ctx: &Context) {
        if !self.about {
            return;
        }
        let l = self.lang;
        let mut close = false;
        let modal = Modal::new(Id::new("v5-about-modal"))
            .frame(
                Frame::new()
                    .fill(MODAL)
                    .stroke(Stroke::NONE)
                    .corner_radius(18)
                    .inner_margin(20),
            )
            .show(ctx, |ui| {
                ui.set_width(470.);
                ui.horizontal(|ui| {
                    logo_lockup(ui, 26., true);
                    ui.label(
                        RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                            .size(12.5)
                            .color(MUTE),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if secondary(ui, l.t("닫기", "Close", "閉じる", "关闭")).clicked() {
                            close = true;
                        }
                    });
                });
                ui.add_space(8.);
                ScrollArea::vertical().max_height(310.).show(ui, |ui| {
                    for (name, body) in [
                        ("VRCLT", include_str!("../LICENSE")),
                        (
                            "Nemotron RE-USE",
                            include_str!("../licenses/nemotron-reuse.txt"),
                        ),
                        ("audio.cpp", include_str!("../licenses/audiocpp.txt")),
                        ("Silero VAD", include_str!("../licenses/silero-vad.txt")),
                        ("ONNX Runtime", include_str!("../licenses/onnxruntime.txt")),
                        ("YOLOX (Apache-2.0)", include_str!("../licenses/yolox.txt")),
                        (
                            "DeepFilterNet3",
                            include_str!("../licenses/deepfilternet.txt"),
                        ),
                        (
                            "Pretendard JP",
                            include_str!("../assets/fonts/LICENSE-PretendardJP.txt"),
                        ),
                        (
                            "Noto Sans CJK",
                            include_str!("../assets/fonts/LICENSE-NotoSansCJK.txt"),
                        ),
                    ] {
                        ui.collapsing(name, |ui| {
                            ui.label(RichText::new(body).size(11.5).color(TEXT_SECONDARY));
                        });
                    }
                });
            });
        if close || modal.should_close() {
            self.about = false;
        }
    }

    // ── EXHAUSTIVE ACTION DISPATCH (ALL 39 VARIANTS) ─────────────────────────
    fn handle_actions(&mut self, ctx: &Context) {
        while let Ok(a) = self.events.try_recv() {
            match a {
                Action::Interface(code) => self.set_interface_language(code),
                Action::VoiceVolume(delta) => {
                    self.preview_volume(self.volume() + delta);
                    self.flush_volume();
                }
                Action::VoiceMonitor(name) => self.change_monitor(name),
                Action::TextOnly(on) => {
                    if self.cfg.s("/app/mode") == "vrchat" {
                        self.choose_text_mode(on, ctx);
                    }
                }
                Action::SpeakerContext => {
                    let mut c = self.cfg.clone();
                    let on = !c.b("/soniox/keep_speaker_context");
                    c.data["soniox"]["keep_speaker_context"] = on.into();
                    if self.save(c) {
                        self.draft.data["soniox"]["keep_speaker_context"] = on.into();
                        for i in 0..2 {
                            if self.cfg.engine(i == 1) == "soniox" {
                                self.route(i, ctx);
                            }
                        }
                    }
                }
                Action::Nemotron(inbound) => self.toggle_filter_option(inbound, true),
                Action::SpeechFilter(inbound) => self.toggle_filter_option(inbound, false),
                Action::StartSession => {
                    if Self::validate(&self.cfg, self.lang, self.cable()).is_err() {
                        platform::show_console(ctx);
                    }
                    self.start(ctx);
                }
                Action::Show => platform::show_console(ctx),
                Action::ToggleSession => {
                    if self.running {
                        self.stop();
                        self.start_vr(ctx);
                    } else {
                        if Self::validate(&self.cfg, self.lang, self.cable()).is_err() {
                            platform::show_console(ctx);
                        }
                        self.start(ctx);
                    }
                }
                Action::OpenPage(target) => {
                    match target {
                        0 => self.page = Page::Live,
                        1 => self.page = Page::History,
                        _ => self.setup_page(self.last_setup_step),
                    }
                    platform::show_console(ctx);
                }
                Action::Quit => {
                    self.exiting = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                Action::Hold(v) => {
                    if self.held != v {
                        self.held = v;
                        self.route(0, ctx);
                    }
                }
                Action::Warning(e) => self.error = e,
                Action::PlacePanel(placement) => {
                    let mut next = self.cfg.clone();
                    placement.save_to(&mut next);
                    if self.save(next) {
                        if self.page != Page::Live {
                            placement.save_to(&mut self.draft);
                        }
                        self.update_vr();
                    }
                }
                Action::ResetPanel(panel) => self.reset_panel(panel, ctx),
                Action::Microphone(name) => {
                    if self.devices.was_cable_mic(&name) {
                        continue;
                    }
                    self.change_lane(0, "/outbound/mic_device", name.clone().into(), ctx);
                    if self.page != Page::Live
                        && self.cfg.s("/outbound/mic_device") == name.as_str()
                    {
                        self.draft.data["outbound"]["mic_device"] = name.into();
                    }
                }
                Action::CaptionDisplay(change) => {
                    let mut next = self.cfg.clone();
                    change.apply(&mut next);
                    if self.save(next) {
                        if self.page != Page::Live {
                            for key in match change {
                                crate::vr::DisplayChange::Font(_) => &["font_size"][..],
                                crate::vr::DisplayChange::Scale(_) => &["width_m", "height_m"][..],
                                crate::vr::DisplayChange::Original => &["show_source"][..],
                                crate::vr::DisplayChange::Lines(_) => &["lines"][..],
                                crate::vr::DisplayChange::HoldSec(_) => &["display_sec"][..],
                            } {
                                self.draft.data["overlay"][*key] =
                                    self.cfg.data["overlay"][*key].clone();
                            }
                        }
                        self.update_vr();
                    }
                }
                Action::Translation(on) => self.toggle_direction(false, on, ctx),
                Action::ToggleTranslation => {
                    let next = !self.cfg.translation_active(false);
                    self.toggle_direction(false, next, ctx);
                }
                Action::ToggleSubtitles => {
                    let next = !self.cfg.translation_active(true);
                    self.toggle_direction(true, next, ctx);
                }
                Action::ToggleChatbox => {
                    let is_vrc = self.cfg.s("/app/mode") == "vrchat";
                    let locked = is_vrc
                        && self.cfg.translation_active(false)
                        && self.cable().text_only(&self.cfg);
                    if is_vrc && !locked {
                        let next = !self.cfg.b("/outbound/chatbox");
                        self.change_lane(0, "/outbound/chatbox", next.into(), ctx);
                    }
                }
                Action::ToggleReview => {
                    let next = !self.cfg.b("/review/enabled");
                    let mut c = self.cfg.clone();
                    c.data["review"]["enabled"] = next.into();
                    if self.save_session_settings(c) {
                        self.draft.data["review"]["enabled"] = next.into();
                        self.sync_review_settings();
                        self.route(0, ctx);
                        self.start_vr(ctx);
                    }
                }
                Action::ToggleReviewAutoSend => {
                    let next = !self.cfg.b("/review/auto_send_if_ok");
                    let mut c = self.cfg.clone();
                    c.data["review"]["auto_send_if_ok"] = next.into();
                    if self.save(c) {
                        self.draft.data["review"]["auto_send_if_ok"] = next.into();
                        self.sync_review_settings();
                        self.update_vr();
                    }
                }
                Action::SetReviewBackend(backend) => {
                    let norm = match backend.trim().to_ascii_lowercase().as_str() {
                        "kagi" => "kagi",
                        "llm" => "llm",
                        _ => "auto",
                    };
                    let mut c = self.cfg.clone();
                    c.data["review"]["backend"] = norm.into();
                    if self.save(c) {
                        self.draft.data["review"]["backend"] = norm.into();
                        self.sync_review_settings();
                        self.update_vr();
                    }
                }
                Action::SetReviewWidth(width) => {
                    let clamped = width.clamp(0.35, 0.80);
                    let mut c = self.cfg.clone();
                    c.data["review"]["width_m"] = clamped.into();
                    if self.save_session_settings(c) {
                        self.draft.data["review"]["width_m"] = clamped.into();
                        self.start_vr(ctx);
                    }
                }
                Action::ToggleOscStreaming => {
                    let next = !self.cfg.b("/osc/stream_sentences");
                    let mut c = self.cfg.clone();
                    c.data["osc"]["stream_sentences"] = next.into();
                    if self.save(c) {
                        self.draft.data["osc"]["stream_sentences"] = next.into();
                        self.route(0, ctx);
                    }
                }
                Action::ToggleOscShowSource => {
                    let next = !self.cfg.b("/osc/show_source");
                    let mut c = self.cfg.clone();
                    c.data["osc"]["show_source"] = next.into();
                    if self.save(c) {
                        self.draft.data["osc"]["show_source"] = next.into();
                        self.route(0, ctx);
                    }
                }
                Action::ScanChatbox => self.trigger_chatbox_scan(ctx),
                Action::ToggleChatboxReader => {
                    let mut next = self.cfg.clone();
                    let on = !next.b("/chatbox_reader/enabled");
                    next.data["chatbox_reader"]["enabled"] = on.into();
                    if self.save(next) {
                        self.draft.data["chatbox_reader"]["enabled"] = on.into();
                        self.sync_chatbox_reader(ctx);
                        self.update_vr();
                    }
                }
                Action::SetChatboxReaderMode(mode) => {
                    let norm = if CHATBOX_READER_MODES.contains(&mode.as_str()) {
                        mode
                    } else {
                        "vision".into()
                    };
                    let mut next = self.cfg.clone();
                    next.data["chatbox_reader"]["mode"] = norm.clone().into();
                    if self.save(next) {
                        self.draft.data["chatbox_reader"]["mode"] = norm.into();
                        self.sync_chatbox_reader(ctx);
                        self.update_vr();
                    }
                }
                Action::SetChatboxReaderInterval(sec) => {
                    let clamped = sec.clamp(1.0, 10.0);
                    let mut next = self.cfg.clone();
                    next.data["chatbox_reader"]["interval_sec"] = clamped.into();
                    if self.save(next) {
                        self.draft.data["chatbox_reader"]["interval_sec"] = clamped.into();
                        self.sync_chatbox_reader(ctx);
                        self.update_vr();
                    }
                }
                Action::SetChatboxOcrLang(lang) => {
                    let norm = if lang.trim().is_empty() {
                        "auto".to_owned()
                    } else {
                        lang.trim().to_owned()
                    };
                    let mut next = self.cfg.clone();
                    next.data["chatbox_reader"]["ocr_language"] = norm.clone().into();
                    if self.save(next) {
                        self.draft.data["chatbox_reader"]["ocr_language"] = norm.into();
                        self.sync_chatbox_reader(ctx);
                        self.update_vr();
                    }
                }
                Action::ToggleWristAutoHide => {
                    let next_val = !self.cfg.wrist_auto_hide();
                    let mut next = self.cfg.clone();
                    next.data["wrist_ui"]["auto_hide"] = next_val.into();
                    if self.save(next) {
                        self.draft.data["wrist_ui"]["auto_hide"] = next_val.into();
                        self.update_vr();
                    }
                }
                Action::ToggleWristHand => {
                    let next_hand = if self.cfg.s("/wrist_ui/hand") == "right" {
                        "left"
                    } else {
                        "right"
                    };
                    let mut next = self.cfg.clone();
                    next.data["wrist_ui"]["hand"] = next_hand.into();
                    if self.save_session_settings(next) {
                        self.draft.data["wrist_ui"]["hand"] = next_hand.into();
                        self.start_vr(ctx);
                    }
                }
                Action::ReviewDecision(id, approve) => {
                    if let Some(review) = &self.review {
                        review.decide(&id, approve);
                        ctx.request_repaint();
                    }
                }
                Action::Language(s) => {
                    self.change_lane(0, "/outbound/target_language", s.into(), ctx)
                }
                Action::SubtitleLanguage(s) => {
                    self.change_lane(1, "/inbound/target_language", s.into(), ctx)
                }
                Action::Engine(inbound, engine) => {
                    let mut c = self.cfg.clone();
                    if inbound {
                        c.data["inbound"]["provider"] = engine.into();
                    } else {
                        c.data["provider"] = engine.into();
                    }
                    let p = c.engine(inbound);
                    let key = c.key(p);
                    if key.is_empty() {
                        self.error = format!("{}  —  {}", engine_name(p), self.lang.key_needed());
                    } else if c.use_kagi(inbound) && c.key("kagi").is_empty() {
                        self.error = format!("Kagi Translate  —  {}", self.lang.key_needed());
                    } else if c.use_llm(inbound) && !c.llm_ready() {
                        self.error =
                            format!("{}  —  {}", engine_name("llm"), self.lang.key_needed());
                    } else if p == "qwen"
                        && c.s("/qwen/base_url").is_empty()
                        && c.s("/qwen/endpoint") != "beijing"
                        && c.s("/qwen/workspace_id").is_empty()
                    {
                        self.error = self
                            .lang
                            .t(
                                "Qwen workspace ID가 필요합니다.",
                                "A Qwen workspace ID is required.",
                                "Qwen ワークスペース ID が必要です。",
                                "需要 Qwen 工作区 ID。",
                            )
                            .into();
                    } else if self.save(c) {
                        self.draft.data["provider"] = self.cfg.data["provider"].clone();
                        self.draft.data["inbound"]["provider"] =
                            self.cfg.data["inbound"]["provider"].clone();
                        if let Some(review) = &self.review {
                            review.invalidate();
                        }
                        self.error.clear();
                        self.route(usize::from(inbound), ctx);
                        if !inbound && self.cfg.s("/inbound/provider").is_empty() {
                            self.route(1, ctx);
                        }
                    }
                }
            }
        }
    }
}

impl eframe::App for Studio {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        apply_scripts(ctx, Scripts::of(&self.cfg, self.lang));

        // Periodic device refresh for live checkup indicator
        let scan_delay = Duration::from_secs(12);
        if self.devices_rx.is_none()
            && self
                .checks
                .last_scan
                .is_none_or(|stamp| stamp.elapsed() >= scan_delay)
        {
            self.discover(ctx);
        }

        let (ctrl, one, two, three, four, k) = ctx.input(|i| {
            (
                i.modifiers.ctrl && !i.modifiers.alt && !i.modifiers.shift,
                i.key_pressed(Key::Num1),
                i.key_pressed(Key::Num2),
                i.key_pressed(Key::Num3),
                i.key_pressed(Key::Num4),
                i.key_pressed(Key::K),
            )
        });
        if ctrl {
            if one {
                self.page = Page::Live;
            } else if two {
                self.page = Page::History;
            } else if three {
                self.setup_page(self.last_setup_step);
            } else if four {
                self.about = true;
            } else if k {
                self.search_modal = true;
                self.focus_settings_search = true;
            }
        }

        self.handle_actions(ctx);
        self.poll_typed_message(ctx);

        if let Some(result) = self.installer.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.installer = None;
            match result {
                Ok(()) => self.discover(ctx),
                Err(e) => self.error = e.to_string(),
            }
        }
        if let Some(rx) = &self.devices_rx
            && let Ok(devices) = rx.try_recv()
        {
            let previous = self.cable();
            let previous_output = self
                .devices
                .passthrough_output(self.cfg.s("/outbound/tts_device"))
                .map(str::to_owned);
            let mut mic_changed = false;
            match devices {
                Ok(snapshot) => {
                    self.devices = snapshot;
                    self.devices_ready = true;
                    if self
                        .devices
                        .was_cable_mic(self.draft.s("/outbound/mic_device"))
                    {
                        self.draft.data["outbound"]["mic_device"] = "".into();
                    }
                    if self
                        .devices
                        .was_cable_mic(self.cfg.s("/outbound/mic_device"))
                    {
                        let mut c = self.cfg.clone();
                        c.data["outbound"]["mic_device"] = "".into();
                        mic_changed = self.save(c);
                    }
                }
                Err(e) => {
                    self.devices = Default::default();
                    self.devices_ready = false;
                    self.error = e.to_string();
                }
            }
            self.devices_rx = None;
            if self.running
                && (mic_changed
                    || previous_output.as_deref()
                        != self
                            .devices
                            .passthrough_output(self.cfg.s("/outbound/tts_device"))
                    || self.routes[0].is_none() && self.cfg.b("/outbound/enabled")
                    || (previous == Cable::Ready) != (self.cable() == Cable::Ready))
            {
                self.route(0, ctx);
            } else {
                self.update_vr();
            }
        }

        if ctx.input(|i| i.viewport().close_requested())
            && !self.exiting
            && self.tray.is_some()
            && self.cfg.s("/ui/close_action") == "tray"
        {
            self.voices.close();
            self.checks.close();
            self.overlay.finish_edit();
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }

        if let Some((_, at)) = self.pending_volume {
            let delay = Duration::from_millis(220).saturating_sub(at.elapsed());
            if delay.is_zero() {
                self.flush_volume();
            } else {
                ctx.request_repaint_after(delay);
            }
        }

        self.sync_tray();

        // Animated Left Floating Collapsible Sidebar + Right Main Stage (940 × 640)
        let collapsed = self.cfg.b("/ui/sidebar_collapsed");
        let anim_t = ctx.animate_bool_with_time(Id::new("v5-sidebar-collapse"), collapsed, 0.22);
        let smooth_t = anim_t * anim_t * (3. - 2. * anim_t);
        let sidebar_w = lerp(252.0..=60.0, smooth_t);
        let mut right_rect_out = Rect::NOTHING;

        CentralPanel::default()
            .frame(Frame::new().fill(CANVAS).inner_margin(Margin::same(8)))
            .show(ctx, |ui| {
                let total = ui.max_rect();
                let gap = 10.;
                let sidebar_rect = Rect::from_min_size(total.min, vec2(sidebar_w, total.height()));
                let right_rect =
                    Rect::from_min_max(pos2(total.min.x + sidebar_w + gap, total.min.y), total.max);
                right_rect_out = right_rect;

                self.sidebar(ui, ctx, sidebar_rect, smooth_t);
                self.right_stage(ui, ctx, right_rect);
            });

        // Centered Review Modal strictly over right_rect ONLY (Sidebar stays bright & interactive!)
        if right_rect_out.is_positive() {
            self.review_modal_right_area(ctx, right_rect_out);
        }

        // Utility dialogs
        self.checkup_dialog(ctx);
        self.search_dialog(ctx);
        self.help_dialog(ctx);
        self.voice_help_dialog(ctx);
        self.voices
            .dialog(ctx, &mut self.draft, self.lang, &self.rt);
        self.about_dialog(ctx);

        resize(ctx);
        let inbound_lane = self.routes[1]
            .as_ref()
            .map(|r| &r.lane)
            .or(self.chatbox_lane.as_ref());
        self.overlay.show(
            ctx,
            self.lang,
            &self.cfg,
            [self.routes[0].as_ref().map(|r| &r.lane), inbound_lane],
        );
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.flush_volume();
        self.overlay.finish_edit();
        self.vr.take();
        self.chatbox_reader.take();
        self.stop();
        self.history.close();
    }
}

// ── UI HELPERS (Zero-Outline Monochrome Slate-Indigo) ────────────────────────

fn sidebar_well_switch(ui: &mut Ui, label: &str, checked: bool, enabled: bool) -> bool {
    let mut clicked = false;
    let dim = if enabled { 1.0 } else { 0.40 };
    Frame::new()
        .fill(WELL.gamma_multiply(dim))
        .stroke(Stroke::NONE)
        .corner_radius(9)
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.set_height(24.);
            ui.horizontal_centered(|ui| {
                ui.add(
                    Label::new(
                        RichText::new(label)
                            .size(12.5)
                            .color(TEXT_SECONDARY.gamma_multiply(dim)),
                    )
                    .extend(),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_enabled_ui(enabled, |ui| {
                        if switch(ui, checked, ACCENT, label).clicked() && enabled {
                            clicked = true;
                        }
                    });
                });
            });
        });
    clicked
}

fn sidebar_lang_picker(ui: &mut Ui, id: &str, caption: &str, current: &mut String, engine: &str) {
    Frame::new()
        .fill(WELL)
        .stroke(Stroke::NONE)
        .corner_radius(10)
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(caption).size(11.5).color(MUTE));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ComboBox::from_id_salt(id)
                        .width(126.)
                        .truncate()
                        .selected_text(named(lang_name(current)))
                        .show_ui(ui, |ui| {
                            for code in ["ko", "en", "ja", "zh-Hans", "zh-Hant"] {
                                ui.selectable_value(current, code.into(), named(lang_name(code)));
                            }
                            ui.separator();
                            for &(code, _) in LANGUAGES {
                                if crate::provider::supports_target(engine, code)
                                    && !["ko", "en", "ja", "zh-Hans", "zh-Hant"].contains(&code)
                                {
                                    ui.selectable_value(
                                        current,
                                        code.into(),
                                        named(lang_name(code)),
                                    );
                                }
                            }
                        });
                });
            });
        });
}

fn sidebar_mic_meter(ui: &mut Ui, l: Lang, level: u32, active: bool) {
    ui.horizontal(|ui| {
        ui.set_height(18.);
        ui.spacing_mut().item_spacing.x = 6.;
        ui.label(
            RichText::new(l.t("마이크", "Mic", "マイク", "麦克风"))
                .size(11.5)
                .color(MUTE),
        );
        let db = 20. * ((level.max(1) as f32) / 32768.).log10();
        let ratio = if active && level > 0 {
            ((db + 60.) / 60.).clamp(0., 1.)
        } else {
            0.
        };
        let label_text = if !active {
            l.t("대기", "Idle", "待機", "待机").to_owned()
        } else if level == 0 {
            "−∞ dB".to_owned()
        } else {
            format!("{db:.0} dB")
        };
        let bar_w = (ui.available_width() - 50.).max(40.);
        let (r, _) = ui.allocate_exact_size(vec2(bar_w, 6.), Sense::hover());
        let p = ui.painter();
        p.rect_filled(r, 3., WELL);
        if ratio > 0.01 {
            let fill = Rect::from_min_size(r.min, vec2((r.width() * ratio).max(5.), r.height()));
            p.rect_filled(fill, 3., if ratio > 0.94 { ROSE_TEXT } else { ACCENT });
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(named(&label_text).size(11.).color(if active && level > 0 {
                ACCENT_TEXT
            } else {
                MUTE
            }));
        });
    });
}

fn sidebar_nav_btn(ui: &mut Ui, label: &str, active: bool, dot: Option<Color32>) -> bool {
    let w = ui.available_width();
    let (r, resp) = ui.allocate_exact_size(vec2(w, 28.), Sense::click());
    let p = ui.painter();
    let bg = if active {
        ACTIVE
    } else if resp.hovered() {
        ELEVATED
    } else {
        Color32::TRANSPARENT
    };
    p.rect_filled(r, 9., bg);
    let fg = if active {
        TEXT
    } else if dot.is_some() {
        ACCENT_TEXT
    } else if resp.hovered() {
        TEXT
    } else {
        TEXT_SECONDARY
    };
    if let Some(dot_col) = dot {
        let g = p.layout_no_wrap(
            label.to_owned(),
            FontId::new(11.5, family(label, scripts(), active)),
            fg,
        );
        let total = g.size().x + 11.;
        let start_x = r.center().x - total * 0.5;
        p.circle_filled(pos2(start_x + 3.5, r.center().y), 3., dot_col);
        p.galley(pos2(start_x + 11., r.center().y - g.size().y * 0.5), g, fg);
    } else {
        p.text(
            r.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::new(12., family(label, scripts(), active)),
            fg,
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

fn rail_icon_btn(ui: &mut Ui, kind: &str, active: bool, enabled: bool, tooltip: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(36., 34.), Sense::click());
    let dim = if !enabled {
        0.30
    } else if active {
        1.0
    } else {
        0.48
    };
    let bg = if active {
        ACTIVE
    } else if enabled && resp.hovered() {
        ELEVATED
    } else {
        PAPER
    };
    let p = ui.painter();
    p.rect_filled(r, 10., bg.gamma_multiply(if enabled { 1.0 } else { 0.45 }));
    let c = r.center();
    let stroke = Stroke::new(
        1.6_f32,
        (if active { ACCENT_TEXT } else { TEXT_SECONDARY }).gamma_multiply(dim),
    );
    match kind {
        "mic" => {
            p.rect_stroke(
                Rect::from_center_size(c + vec2(0., -2.5), vec2(6., 10.)),
                3.,
                stroke,
                StrokeKind::Inside,
            );
            p.line_segment([c + vec2(-5., 1.), c + vec2(5., 1.)], stroke);
            p.line_segment([c + vec2(0., 3.5), c + vec2(0., 7.)], stroke);
        }
        "cap" => {
            p.rect_stroke(
                Rect::from_center_size(c, vec2(15., 11.)),
                2.5,
                stroke,
                StrokeKind::Inside,
            );
            p.line_segment([c + vec2(-4., 1.5), c + vec2(4., 1.5)], stroke);
        }
        "osc" => {
            p.rect_stroke(
                Rect::from_center_size(c + vec2(0., -1.), vec2(14., 10.)),
                3.,
                stroke,
                StrokeKind::Inside,
            );
            p.line_segment([c + vec2(-3., 4.), c + vec2(-6., 7.)], stroke);
        }
        "ocr" => {
            for (dx, dy) in [(-6., -5.), (6., -5.), (-6., 5.), (6., 5.)] {
                let corner = c + vec2(dx, dy);
                p.line_segment([corner, corner + vec2(-dx.signum() * 3.5, 0.)], stroke);
                p.line_segment([corner, corner + vec2(0., -dy.signum() * 3.)], stroke);
            }
            p.circle_filled(c, 2., stroke.color);
        }
        "rev" => {
            p.add(Shape::line(
                vec![c + vec2(-4.5, 0.), c + vec2(-1., 3.5), c + vec2(5., -3.5)],
                stroke,
            ));
        }
        "history" => {
            p.circle_stroke(c, 6.5, stroke);
            p.line_segment([c, c + vec2(0., -3.5)], stroke);
            p.line_segment([c, c + vec2(2.8, 1.8)], stroke);
        }
        _ => {
            p.circle_stroke(c, 5.5, stroke);
            p.circle_filled(c, 2., stroke.color);
        }
    }
    let resp = resp.on_hover_text(tooltip).on_hover_cursor(if enabled {
        CursorIcon::PointingHand
    } else {
        CursorIcon::NotAllowed
    });
    enabled && resp.clicked()
}

fn back_to_console_btn(ui: &mut Ui, l: Lang) -> bool {
    ui.add(
        Button::new(bold(l.t("‹ 콘솔", "‹ Console", "‹ コンソール", "‹ 控制台"), 12.).color(TEXT))
            .fill(PAPER)
            .stroke(Stroke::NONE)
            .corner_radius(99)
            .min_size(vec2(68., 28.)),
    )
    .on_hover_cursor(CursorIcon::PointingHand)
    .clicked()
}

fn window_min_close_buttons(ui: &mut Ui, ctx: &Context, l: Lang) {
    // Close × (rightmost in RTL) then Minimize — (NO Maximize button: locked 940 × 640!)
    for (is_close, label) in [
        (true, l.t("닫기", "Close", "閉じる", "关闭")),
        (false, l.t("최소화", "Minimize", "最小化", "最小化")),
    ] {
        let (r, resp) = ui.allocate_exact_size(vec2(28., 28.), Sense::click());
        let p = ui.painter();
        if resp.hovered() {
            p.circle_filled(
                r.center(),
                14.,
                if is_close { ROSE_BG_HOVER } else { ACTIVE },
            );
        }
        let c = r.center();
        let col = if resp.hovered() && is_close {
            ROSE_TEXT
        } else if resp.hovered() {
            TEXT
        } else {
            MUTE
        };
        let stroke = Stroke::new(1.5_f32, col);
        if is_close {
            p.line_segment([c - vec2(4., 4.), c + vec2(4., 4.)], stroke);
            p.line_segment([c + vec2(-4., 4.), c + vec2(4., -4.)], stroke);
        } else {
            p.line_segment([c + vec2(-5., 1.), c + vec2(5., 1.)], stroke);
        }
        if resp
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(label)
            .clicked()
        {
            ctx.send_viewport_cmd(if is_close {
                ViewportCommand::Close
            } else {
                ViewportCommand::Minimized(true)
            });
        }
    }
}

fn adv_drawer(ui: &mut Ui, open: &mut bool, title: &str, add_body: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(WELL)
        .stroke(Stroke::NONE)
        .corner_radius(13)
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.), Sense::click());
            let p = ui.painter();
            p.text(
                pos2(r.left(), r.center().y),
                Align2::LEFT_CENTER,
                title,
                FontId::new(12., family(title, scripts(), false)),
                if resp.hovered() { TEXT } else { TEXT_SECONDARY },
            );
            let cx = r.right() - 6.;
            let cy = r.center().y;
            let dy = if *open { -2. } else { 2. };
            p.add(Shape::line(
                vec![
                    pos2(cx - 4., cy - dy),
                    pos2(cx, cy + dy),
                    pos2(cx + 4., cy - dy),
                ],
                Stroke::new(1.5_f32, MUTE),
            ));
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                *open = !*open;
            }
            if *open {
                ui.add_space(6.);
                ui.spacing_mut().item_spacing.y = 6.;
                add_body(ui);
            }
        });
}

#[allow(clippy::too_many_arguments)]
fn key_input_row(
    ui: &mut Ui,
    cfg: &mut Config,
    show_keys: &mut HashSet<String>,
    key_id: &str,
    path: &str,
    label: &str,
    url: &str,
    l: Lang,
) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(12.).color(TEXT_SECONDARY));
        if !url.is_empty() {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.hyperlink_to(
                    RichText::new(l.t("키 발급 ↗", "Get key ↗", "キー取得 ↗", "获取密钥 ↗"))
                        .size(11.5)
                        .color(ACCENT_TEXT),
                    url,
                );
            });
        }
    });
    let revealed = show_keys.contains(path);
    let mut s = cfg
        .data
        .pointer(path)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_owned();
    let btn_w = 50.;
    let input_w = (ui.available_width() - btn_w - 6.).max(100.);
    ui.horizontal(|ui| {
        if ui
            .add(
                TextEdit::singleline(&mut s)
                    .id_salt(path)
                    .password(!revealed)
                    .background_color(WELL)
                    .desired_width(input_w)
                    .font(FontId::monospace(12.))
                    .hint_text("API key"),
            )
            .changed()
            && let Some(v) = cfg.data.pointer_mut(path)
        {
            *v = s.into();
        }
        let toggle_lbl = if revealed {
            l.t("숨김", "Hide", "隠す", "隐藏")
        } else {
            l.t("보기", "Show", "表示", "显示")
        };
        if ui
            .add(
                Button::new(RichText::new(toggle_lbl).size(11.5).color(TEXT_SECONDARY))
                    .fill(SECONDARY_BTN)
                    .stroke(Stroke::NONE)
                    .corner_radius(8)
                    .min_size(vec2(btn_w, 26.)),
            )
            .on_hover_cursor(CursorIcon::PointingHand)
            .clicked()
        {
            if revealed {
                show_keys.remove(path);
            } else {
                show_keys.insert(path.to_owned());
            }
        }
    });
    if cfg.s(path).is_empty() && key_id != "llm" && !cfg.key(key_id).is_empty() {
        hint(
            ui,
            l.t(
                "환경 변수의 키를 사용 중입니다.",
                "Using key from environment.",
                "環境変数のキーを使用中です。",
                "正在使用环境变量中的密钥。",
            ),
        );
    }
}

fn check_card(ui: &mut Ui, cfg: &mut Config, path: &str, label: &str) {
    let on = cfg.b(path);
    group_card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(label).size(12.).color(TEXT_SECONDARY));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if switch(ui, on, ACCENT, label).clicked()
                    && let Some(v) = cfg.data.pointer_mut(path)
                {
                    *v = (!on).into();
                }
            });
        });
    });
}

fn edit_inline(ui: &mut Ui, cfg: &mut Config, path: &str, label: &str) {
    let mut s = cfg
        .data
        .pointer(path)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_owned();
    group_card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(label).size(12.).color(TEXT_SECONDARY));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(
                        TextEdit::singleline(&mut s)
                            .id_salt(path)
                            .background_color(WELL)
                            .desired_width((ui.available_width()).min(210.))
                            .font(FontId::monospace(12.)),
                    )
                    .changed()
                    && let Some(v) = cfg.data.pointer_mut(path)
                {
                    *v = s.into();
                }
            });
        });
    });
}

fn edit_multiline(ui: &mut Ui, cfg: &mut Config, path: &str, label: &str) {
    let mut s = cfg
        .data
        .pointer(path)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_owned();
    group_card(ui, |ui| {
        ui.label(RichText::new(label).size(12.).color(TEXT_SECONDARY));
        if ui
            .add(
                TextEdit::multiline(&mut s)
                    .id_salt(path)
                    .desired_rows(2)
                    .background_color(WELL)
                    .desired_width(f32::INFINITY),
            )
            .changed()
            && let Some(v) = cfg.data.pointer_mut(path)
        {
            *v = s.into();
        }
    });
}

fn format_lane_issue(engine: &str, net: &str, lang: Lang) -> String {
    if engine == "soniox"
        && !net.starts_with("Kagi: ")
        && !net.starts_with("LLM: ")
        && crate::provider::key_rejected(net)
    {
        format!("{net}\n{}", lang.soniox_region_check())
    } else {
        net.to_owned()
    }
}

#[cfg(test)]
mod tray_tests {
    use super::*;

    #[test]
    fn tray_menu_syncs_labels_and_checked_state() {
        let (mut menu, _popup) = TrayMenu::new(Lang::Ko, false, true, false).expect("tray menu");
        assert_eq!(menu.open.text(), "VRCLT 열기");
        assert_eq!(menu.session.text(), "통역 시작");
        assert!(menu.translate.is_checked());
        assert!(!menu.subtitles.is_checked());

        menu.sync(Lang::En, true, false, true);
        assert_eq!(menu.open.text(), "Open VRCLT");
        assert_eq!(menu.session.text(), "Stop session");
        assert!(!menu.translate.is_checked());
        assert!(menu.subtitles.is_checked());
        assert_eq!(menu.history.text(), "History");
        assert_eq!(menu.settings.text(), "Settings");
        assert_eq!(menu.quit.text(), "Quit");
    }

    #[test]
    fn v5_review_backend_validation_and_ocr_option_normalization() {
        assert_eq!(normalize_ocr_option(""), "auto");
        assert_eq!(normalize_ocr_option("auto"), "auto");
        assert_eq!(normalize_ocr_option("configured"), "configured");
        assert_eq!(normalize_ocr_option("ja"), "configured");

        let mut cfg = Config::default();
        cfg.data["provider"] = "soniox".into();
        cfg.data["soniox"]["api_key"] = "snx-test".into();
        cfg.data["soniox"]["translation_backend"] = "llm".into();
        cfg.data["llm"]["provider"] = "gemini".into();
        cfg.data["api_key"] = "gem-test".into();
        cfg.data["outbound"]["chatbox"] = true.into();
        cfg.data["review"]["enabled"] = true.into();

        // LLM review passes without a Kagi key.
        cfg.data["review"]["backend"] = "llm".into();
        assert!(!review_uses_kagi(&cfg));
        assert!(Studio::validate(&cfg, Lang::Ko, Cable::Ready).is_ok());

        // Switching to Kagi review requires a Kagi key and routes to TAB_REVIEW.
        cfg.data["review"]["backend"] = "kagi".into();
        cfg.data["kagi"]["api_key"] = "".into();
        assert!(review_uses_kagi(&cfg));
        if std::env::var("KAGI_API_KEY").unwrap_or_default().is_empty() {
            let err = Studio::validate(&cfg, Lang::Ko, Cable::Ready).unwrap_err();
            assert_eq!(err.0, TAB_REVIEW);
        }
        cfg.data["kagi"]["api_key"] = "kagi-test".into();
        assert!(Studio::validate(&cfg, Lang::Ko, Cable::Ready).is_ok());

        // Quick-jump search maps keywords to the 6 v5 settings tabs.
        assert_eq!(Studio::search_tab_for_query("kagi"), TAB_REVIEW);
        assert_eq!(Studio::search_tab_for_query("YOLOX"), TAB_CHATBOX);
        assert_eq!(Studio::search_tab_for_query("마이크"), TAB_AUDIO);
        assert_eq!(Studio::search_tab_for_query("VAD"), TAB_CAPTIONS);
        assert_eq!(Studio::search_tab_for_query("VRChat"), TAB_APP);
        assert_eq!(Studio::search_tab_for_query("soniox"), TAB_ENGINE);
    }

    #[test]
    fn soniox_region_hint_applies_only_to_soniox_key_rejection() {
        let refused = "Soniox 401: Incorrect API key provided";
        let with_hint = format_lane_issue("soniox", refused, Lang::En);
        assert!(with_hint.starts_with(refused));
        assert!(with_hint.contains(Lang::En.soniox_region_check()));

        // Kagi/LLM failures under Soniox STT must not blame the Soniox region.
        let kagi_err = "Kagi: HTTP 401 Unauthorized";
        assert_eq!(format_lane_issue("soniox", kagi_err, Lang::En), kagi_err);
        let llm_err = "LLM: HTTP 401 invalid api key";
        assert_eq!(format_lane_issue("soniox", llm_err, Lang::En), llm_err);

        // Non-Soniox engines and transient disconnects do not get the Soniox hint.
        assert_eq!(format_lane_issue("gemini", refused, Lang::En), refused);
        let net_err = "Connection reset without closing handshake";
        assert_eq!(format_lane_issue("soniox", net_err, Lang::En), net_err);
    }
}
