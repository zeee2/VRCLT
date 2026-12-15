mod dashboard;
mod hands;
mod menu;
mod panel_ui;
mod placement;
mod pointer;
#[cfg(test)]
mod tests;
mod textures;
mod wrist;
use crate::{
    config::Config,
    labels::Lang,
    osc::Action,
    platform,
    runtime::{Caption, Lane},
};
use anyhow::{Context as _, Result, ensure};
use eframe::egui::Context;
use hands::{Frame, Hands};
use menu::{Command, Menu};
use openvr_sys as vr;
use parking_lot::Mutex;
pub use placement::{Panel, Placement};
use placement::{Pose, Size, WristAngle};
use std::{
    ffi::CString,
    fs,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
    },
    thread,
    time::{Duration, Instant},
};
use wrist::Screen;

type Routes = [Option<Arc<Lane>>; 2];
struct View {
    cfg: Config,
    cable: crate::setup::Cable,
    outputs: Vec<String>,
    routes: Routes,
    running: bool,
    history: Arc<crate::history::TranslationHistory>,
    review: Option<Arc<crate::review::Review>>,
}
impl View {
    fn mic_ratio(&self) -> f32 {
        if !self.running {
            return 0.;
        }
        let Some(lane) = self.routes[0].as_ref() else {
            return 0.;
        };
        let level = lane.level.load(Ordering::Relaxed);
        if level == 0 {
            return 0.;
        }
        let db = 20. * ((level.max(1) as f32) / 32768.).log10();
        ((db + 60.) / 60.).clamp(0., 1.)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum DisplayChange {
    Font(i32),
    #[allow(dead_code)]
    Scale(i32),
    Original,
    Lines(i32),
    HoldSec(i32),
}
impl DisplayChange {
    pub fn apply(self, cfg: &mut Config) {
        match self {
            Self::Original => {
                cfg.data["overlay"]["show_source"] = (!cfg.b("/overlay/show_source")).into()
            }
            Self::Font(step) => {
                cfg.data["overlay"]["font_size"] = (cfg.n("/overlay/font_size", 27.) as i32 + step)
                    .clamp(18, 72)
                    .into()
            }
            Self::Scale(step) => {
                let width = cfg.n("/overlay/width_m", 0.6).clamp(0.45, 1.6);
                let next = ((width * 100.).round() + f64::from(step) * 5.).clamp(45., 160.) / 100.;
                let height = (cfg.n("/overlay/height_m", 0.225) * next / width).clamp(0.10, 0.60);
                cfg.data["overlay"]["width_m"] = next.into();
                cfg.data["overlay"]["height_m"] = height.into();
            }
            Self::Lines(step) => {
                cfg.data["overlay"]["lines"] = (cfg.n("/overlay/lines", 3.) as i32 + step)
                    .clamp(1, 6)
                    .into()
            }
            Self::HoldSec(step) => {
                let next = (cfg.n("/overlay/display_sec", 7.).round() as i32 + step).clamp(3, 15);
                cfg.data["overlay"]["display_sec"] = f64::from(next).into();
            }
        }
    }
}

pub struct Vr {
    state: Arc<Mutex<Arc<View>>>,
    alive: Arc<AtomicBool>,
    worker: thread::Thread,
}
// The renderer owns the menu, placement, gaze fade and SteamVR handles.
// Only changes to settings consumed when creating those resources require a rebuild.
pub fn creation_settings_changed(old: &Config, new: &Config) -> bool {
    (old.s("/ui/mode") == "desktop") != (new.s("/ui/mode") == "desktop")
        || [
            "/steamvr/register",
            "/steamvr/dashboard_panel",
            "/wrist_ui/enabled",
            "/wrist_ui/hand",
            "/wrist_ui/width_m",
            "/wrist_ui/pointer_tilt_deg",
            "/wrist_ui/transform",
            "/wrist_ui/tilt_deg",
            "/wrist_ui/roll_deg",
            "/wrist_ui/offset",
            "/vr_console/transform",
            "/vr_console/width_m",
            "/vr_console/height_m",
            "/vr_console/distance_m",
            "/vr_console/below_m",
            "/vr_console/tilt_deg",
            "/overlay/enabled",
            "/overlay/transform",
            "/overlay/tilt_deg",
            "/overlay/below_m",
            "/overlay/distance_m",
            "/overlay/width_m",
            "/overlay/height_m",
            "/review/enabled",
            "/review/width_m",
        ]
        .iter()
        .any(|path| old.data.pointer(path) != new.data.pointer(path))
}
impl Vr {
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        cfg: Config,
        routes: Routes,
        running: bool,
        outputs: Vec<String>,
        cable: crate::setup::Cable,
        history: Arc<crate::history::TranslationHistory>,
        review: Option<Arc<crate::review::Review>>,
        tx: Sender<Action>,
        ctx: Context,
    ) -> Option<Self> {
        let panels = cfg.s("/ui/mode") != "desktop"
            && [
                "/wrist_ui/enabled",
                "/steamvr/dashboard_panel",
                "/overlay/enabled",
                "/review/enabled",
            ]
            .iter()
            .any(|k| cfg.b(k));
        let startup = cfg.b("/steamvr/register");
        if !panels && !startup {
            return None;
        }
        let state = Arc::new(Mutex::new(Arc::new(View {
            cfg,
            cable,
            outputs,
            routes,
            running,
            history,
            review,
        })));
        let alive = Arc::new(AtomicBool::new(true));
        let (state2, alive2) = (state.clone(), alive.clone());
        let worker = thread::spawn(move || {
            // OpenVR initialization and shutdown are process-global, including during a settings restart.
            static OWNER: Mutex<()> = Mutex::new(());
            let _owner = OWNER.lock();
            // Utility mode can install the startup entry without a connected headset.
            // Release that OpenVR session before creating the overlay session.
            if startup && alive2.load(Ordering::Acquire) && unsafe { vr::VR_IsRuntimeInstalled() } {
                if let Err(e) = register_startup() {
                    let _ = tx.send(Action::Warning(format!("SteamVR: {e}")));
                    platform::wake_console(&ctx);
                }
            }
            if !panels {
                return;
            }
            while alive2.load(Ordering::Acquire) {
                if platform::process_id("vrcompositor").is_some() {
                    if let Err(e) = render(&state2, &alive2, &tx, &ctx) {
                        if alive2.load(Ordering::Acquire) {
                            let _ = tx.send(Action::Warning(format!("SteamVR: {e}")));
                            ctx.request_repaint();
                        }
                    }
                }
                if alive2.load(Ordering::Acquire) {
                    thread::park_timeout(Duration::from_secs(4));
                }
            }
        })
        .thread()
        .clone();
        Some(Self {
            state,
            alive,
            worker,
        })
    }
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &self,
        cfg: Config,
        routes: Routes,
        running: bool,
        outputs: Vec<String>,
        cable: crate::setup::Cable,
        history: Arc<crate::history::TranslationHistory>,
        review: Option<Arc<crate::review::Review>>,
    ) {
        *self.state.lock() = Arc::new(View {
            cfg,
            cable,
            outputs,
            routes,
            running,
            history,
            review,
        });
        self.worker.unpark();
    }
}
impl Drop for Vr {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
        self.worker.unpark();
    }
}
struct Session;
#[derive(Default)]
struct WristTracking {
    last_visible: Option<(u32, Instant)>,
}
impl WristTracking {
    // A known look-away starts the fade immediately. Hold the gaze target only
    // during brief tracking gaps on the same hand.
    fn display(&mut self, hand: u32, looking: Option<bool>, now: Instant) -> Option<u32> {
        self.last_visible = match looking {
            Some(true) if hand != u32::MAX => Some((hand, now)),
            Some(_) => None,
            None => self.last_visible.filter(|&(old, at)| {
                (hand == u32::MAX || hand == old) && now - at < Duration::from_millis(200)
            }),
        };
        self.last_visible.map(|(index, _)| index)
    }
}
#[derive(Default)]
struct WristFade {
    hand: Option<u32>,
    showing: bool,
    phase: f32,
    updated: Option<Instant>,
}
impl WristFade {
    #[cfg(test)]
    fn sample(&mut self, target: Option<u32>, now: Instant) -> (Option<u32>, f32) {
        self.sample_with(target, now, 200, 160)
    }
    fn sample_with(
        &mut self,
        target: Option<u32>,
        now: Instant,
        fade_in_ms: u64,
        fade_out_ms: u64,
    ) -> (Option<u32>, f32) {
        let elapsed = self
            .updated
            .replace(now)
            .map_or(0., |last| (now - last).as_secs_f32());
        // Advance the previous direction up to this sample, then accept the
        // new target. Reversing gaze retains the exact current opacity.
        self.phase = if self.showing {
            if fade_in_ms == 0 {
                1.
            } else {
                (self.phase + elapsed / (fade_in_ms as f32 / 1000.)).min(1.)
            }
        } else if fade_out_ms == 0 {
            0.
        } else {
            (self.phase - elapsed / (fade_out_ms as f32 / 1000.)).max(0.)
        };
        if let Some(hand) = target {
            if self.hand != Some(hand) {
                self.phase = 0.;
                self.hand = Some(hand);
            }
        } else if self.phase == 0. {
            self.hand = None;
        }
        self.showing = target.is_some();
        let t = self.phase;
        (self.hand, t * t * (3. - 2. * t))
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            vr::VR_ShutdownInternal();
        }
    }
}
unsafe fn table<'a, T>(_: &'a Session, version: &[u8]) -> Result<&'a T> {
    let name = [b"FnTable:".as_slice(), version].concat();
    let mut err = 0;
    let ptr = unsafe { vr::VR_GetGenericInterface(name.as_ptr().cast(), &mut err) };
    ensure!(err == 0 && ptr != 0, "OpenVR interface error {err}");
    Ok(unsafe { &*(ptr as *const T) })
}
fn check(n: i32) -> Result<()> {
    ensure!(n == 0, "overlay error {n}");
    Ok(())
}
const APP_KEY: &std::ffi::CStr = c"shgeum.vrclt";
fn register_startup() -> Result<()> {
    unsafe {
        let mut err = 0;
        vr::VR_InitInternal(&mut err, vr::EVRApplicationType_VRApplication_Utility);
        ensure!(err == 0, "startup registration error {err}");
        let session = Session;
        register(table(&session, vr::IVRApplications_Version)?)
    }
}
fn register(apps: &vr::VR_IVRApplications_FnTable) -> Result<()> {
    let config = Config::path();
    let dir = config.parent().context("config directory")?;
    register_manifest(apps, APP_KEY, dir, &std::env::current_exe()?)
}
fn register_manifest(
    apps: &vr::VR_IVRApplications_FnTable,
    app_key: &std::ffi::CStr,
    dir: &std::path::Path,
    exe: &std::path::Path,
) -> Result<()> {
    use std::io::Write;
    fs::create_dir_all(dir)?;
    let path = std::path::absolute(dir.join("vrclt.vrmanifest"))?;
    let manifest = serde_json::to_vec(&serde_json::json!({
        "source": "builtin", "applications": [{
            "app_key": app_key.to_str()?, "launch_type": "binary",
            "binary_path_windows": exe, "arguments": "run --steamvr-startup",
            "is_dashboard_overlay": true,
            "strings": {"en_us": {"name": "VRCLT", "description": "Live translation"}}
        }]
    }))?;
    if fs::read(&path).ok().as_deref() != Some(&manifest) {
        let mut f = tempfile::NamedTempFile::new_in(dir)?;
        f.write_all(&manifest)?;
        f.persist(&path)?;
    }
    let p = CString::new(path.to_string_lossy().as_bytes())?;
    let key = app_key.as_ptr().cast_mut();
    let known = unsafe { apps.IsApplicationInstalled.unwrap()(key) };
    let err = unsafe { apps.AddApplicationManifest.unwrap()(p.as_ptr().cast_mut(), false) };
    ensure!(err == 0, "SteamVR manifest error {err}");
    // SteamVR owns this preference. Only a fresh registration gets the default.
    if !known {
        let err = unsafe { apps.SetApplicationAutoLaunch.unwrap()(key, true) };
        ensure!(err == 0, "SteamVR auto-launch error {err}");
    }
    Ok(())
}
// Keep panel geometry in metres and font controls in the original 640-unit layout.
const CAPTION_DENSITY: usize = 2;
const W: usize = 640 * CAPTION_DENSITY;
fn caption_rgba(
    pixel: eframe::egui::Color32,
    background: eframe::egui::Color32,
    background_rgba: [u8; 4],
) -> [u8; 4] {
    if pixel == background {
        background_rgba
    } else {
        pixel.to_srgba_unmultiplied()
    }
}

/// Draws Atmospheric Blue (`#4F8FF7`) corner L-brackets + bottom resize grip ticks
/// around any active edit panel (`Panel::Wrist`, `Panel::Console`, or `Panel::Captions`).
fn draw_handles(rgba: &mut [u8], width: usize, height: usize, scale: usize) {
    let s = scale.max(1);
    let thick = 3 * s;
    let arm = (height / 5).clamp(16 * s, 38 * s);
    let reach = (height / 3).clamp(14 * s, 36 * s);
    let accent = [79, 143, 247, 248]; // #4F8FF7
    let hi = [139, 180, 248, 248]; // #8BB4F8
    for y in 0..height {
        for x in 0..width {
            let side = x.min(width - 1 - x);
            let vert = y.min(height - 1 - y);
            let bottom = height - 1 - y;
            let diag = side + bottom;
            let corner_bracket = (side < thick && vert < arm) || (vert < thick && side < arm);
            let resize_grip = diag < reach && diag >= 6 * s && diag % (8 * s) < 3 * s;
            if corner_bracket || resize_grip {
                let i = (y * width + x) * 4;
                rgba[i..i + 4].copy_from_slice(if resize_grip && !corner_bracket {
                    &hi
                } else {
                    &accent
                });
            }
        }
    }
}

/// Clips rounded overlay corners with optional subtle top-edge glass sheen (zero boxed borders).
fn finish_glass_overlay(rgba: &mut [u8], width: usize, height: usize, editing: bool) {
    let radius = (16 * CAPTION_DENSITY) as f32;
    for y in 0..height {
        for x in 0..width {
            let dx = x.min(width - 1 - x) as f32 + 0.5;
            let dy = y.min(height - 1 - y) as f32 + 0.5;
            let corner = (radius - dx).max(0.).hypot((radius - dy).max(0.));
            let i = (y * width + x) * 4;
            if corner > radius {
                rgba[i..i + 4].fill(0);
            } else if !editing && y < 2 && corner <= radius - 1. && rgba[i + 3] > 0 {
                let a = 0.045_f32;
                for c in &mut rgba[i..i + 3] {
                    *c = (*c as f32 * (1. - a) + 255. * a).round() as u8;
                }
            }
        }
    }
}

fn render(
    state: &Mutex<Arc<View>>,
    alive: &AtomicBool,
    tx: &Sender<Action>,
    ctx: &Context,
) -> Result<()> {
    // All handles, tables and pointers below live on this thread under a single initialized session.
    unsafe {
        let mut err = 0;
        vr::VR_InitInternal(&mut err, vr::EVRApplicationType_VRApplication_Overlay);
        ensure!(err == 0, "initialization error {err}");
        let session = Session;
        let ov = table::<vr::VR_IVROverlay_FnTable>(&session, vr::IVROverlay_Version)?;
        let sys = table::<vr::VR_IVRSystem_FnTable>(&session, vr::IVRSystem_Version)?;
        let mut textures = textures::Textures::new(sys, ov)?;
        let view = state.lock().clone();
        let c = &view.cfg;
        if c.b("/steamvr/register") {
            if let Err(e) = table(&session, vr::IVRApplications_Version).and_then(
                |apps: &vr::VR_IVRApplications_FnTable| {
                    register(apps)?;
                    let err = apps.IdentifyApplication.unwrap()(0, APP_KEY.as_ptr().cast_mut());
                    ensure!(err == 0, "SteamVR identification error {err}");
                    Ok(())
                },
            ) {
                let _ = tx.send(Action::Warning(format!("SteamVR: {e}")));
                platform::wake_console(ctx);
            }
        }
        let mut wrist = 0;
        let mut console = 0;
        let mut sub = 0;
        let mut review_panel = 0;
        let mut dash = 0;
        let mut thumb = 0;
        let (mut laser, mut dot) = (0, 0);
        let create = |key: &std::ffi::CStr, h: &mut u64| {
            check(ov.CreateOverlay.unwrap()(
                key.as_ptr().cast_mut(),
                c"VRCLT".as_ptr().cast_mut(),
                h,
            ))
        };
        if c.b("/wrist_ui/enabled") {
            create(c"vrclt.rust.wrist", &mut wrist)?;
            check(ov.SetOverlayAlpha.unwrap()(wrist, 0.))?;
            check(ov.SetOverlayWidthInMeters.unwrap()(
                wrist,
                Size::configured_for(Panel::Wrist, c).width,
            ))?;
        }
        if wrist != 0 || c.b("/overlay/enabled") || c.b("/steamvr/dashboard_panel") {
            create(c"vrclt.rust.console", &mut console)?;
            check(ov.SetOverlayWidthInMeters.unwrap()(
                console,
                Size::configured_for(Panel::Console, c).width,
            ))?;
            check(ov.SetOverlaySortOrder.unwrap()(console, 150))?;
            check(ov.HideOverlay.unwrap()(console))?;
        }
        if c.b("/overlay/enabled") {
            create(c"vrclt.rust.captions", &mut sub)?;
            check(ov.SetOverlayWidthInMeters.unwrap()(
                sub,
                Size::configured_for(Panel::Captions, c).width,
            ))?;
        }
        if c.b("/review/enabled") {
            create(c"vrclt.rust.review", &mut review_panel)?;
            check(ov.SetOverlayWidthInMeters.unwrap()(
                review_panel,
                c.n("/review/width_m", 0.55).clamp(0.35, 0.8) as f32,
            ))?;
            check(ov.SetOverlaySortOrder.unwrap()(review_panel, 300))?;
            let pose = Pose::pitch(-8.).at([0., -0.04, -0.62]);
            check(ov.SetOverlayTransformTrackedDeviceRelative.unwrap()(
                review_panel,
                0,
                &mut openvr_sys::HmdMatrix34_t { m: pose.0 },
            ))?;
            check(ov.HideOverlay.unwrap()(review_panel))?;
        }
        if c.b("/steamvr/dashboard_panel") {
            check(ov.CreateDashboardOverlay.unwrap()(
                c"vrclt.rust.dashboard".as_ptr().cast_mut(),
                c"VRCLT".as_ptr().cast_mut(),
                &mut dash,
                &mut thumb,
            ))?;
            dashboard::configure(ov, dash)?;
            let img = image::load_from_memory(include_bytes!("../assets/icon.png"))?
                .thumbnail(128, 128)
                .to_rgba8();
            textures.upload(thumb, img.as_raw(), img.width(), img.height())?;
        }
        let marks = if wrist != 0 || console != 0 || sub != 0 || review_panel != 0 {
            create(c"vrclt.rust.pointer", &mut laser)?;
            create(c"vrclt.rust.cursor", &mut dot)?;
            Some((
                pointer::Mark::new(ov, &mut textures, laser, true)?,
                pointer::Mark::new(ov, &mut textures, dot, false)?,
            ))
        } else {
            None
        };
        let mut marks = marks;
        let tilt = Pose::pitch(-c.n("/wrist_ui/pointer_tilt_deg", 50.) as f32);
        let mut hands = Hands::new(
            Panel::Wrist.configured(c),
            Size::configured_for(Panel::Wrist, c),
            Panel::Console.configured(c),
            Size::configured_for(Panel::Console, c),
            Panel::Captions.configured(c),
            Size::configured_for(Panel::Captions, c),
        );
        let mut saved_watch_size = hands.watch_size;
        let mut saved_console_size = hands.console_size;
        let mut saved_caption_size = hands.size;
        let mut menu = Menu::default();
        let painter = (wrist != 0 || console != 0 || dash != 0).then(panel_ui::Renderer::default);
        let mut layout = wrist::Layout::default();
        let mut last_wrist_focus = (None, None);
        let mut last_wrist_edit = false;
        let mut last_wrist_width = hands.watch_size.width;
        let mut console_layout = panel_ui::Layout::new(dashboard::WIDTH, dashboard::HEIGHT);
        let mut last_console_focus = (None, None);
        let mut last_console_edit = false;
        let mut console_visible = false;
        let mut last_console_pose = None;
        let mut last_console_width = hands.console_size.width;
        let mut dash_layout = panel_ui::Layout::new(dashboard::WIDTH, dashboard::HEIGHT);
        let mut dash_pointer = dashboard::Pointer::default();
        let mut dash_focus = (None, None);
        let mut last_filter_status = None;
        let mut last_watch = None;
        let mut last_sub = None;
        let mut last_edit = false;
        let mut input_devices = (u32::MAX, u32::MAX);
        let send = |action| {
            if tx.send(action).is_ok() {
                platform::wake_console(ctx);
            }
        };
        let locale = platform::locale();
        let mut last_caption = Vec::new();
        let mut caption_visible = false;
        let mut last_font = 0.;
        let mut last_width = hands.size.width;
        let mut last_height = 0;
        let mut last_review_width = c.n("/review/width_m", 0.55).clamp(0.35, 0.8) as f32;
        let renderer =
            (sub != 0 || review_panel != 0).then(crate::captions::TextRenderer::for_headset);
        let mut buffer = Vec::new();
        let mut img = Vec::new();
        let mut last_review: Option<(String, String, String, String)> = None;
        let mut review_visible = false;
        let mut last_review_gesture: Option<f32> = None;
        let mut last_history_gesture: Option<f32> = None;
        let mut last_history_seq: u64 = 0;
        let caption_thread = Arc::new(thread::current());
        let caption_bg = crate::theme::VR_CAPTION;
        let caption_bg_rgba = caption_bg.to_srgba_unmultiplied();
        let review_bg = crate::theme::VR_PANEL;
        let review_bg_rgba = review_bg.to_srgba_unmultiplied();
        let mut tracking = WristTracking::default();
        let mut fade = WristFade::default();
        let mut last_wrist_alpha = 0.;
        let mut attached = None;
        let mut previous_view: Option<Arc<View>> = None;
        let mut health = Instant::now();
        let mut last_mic_sample = Instant::now();
        let hz = sys.GetFloatTrackedDeviceProperty.unwrap()(
            0,
            vr::ETrackedDeviceProperty_Prop_DisplayFrequency_Float,
            std::ptr::null_mut(),
        );
        let frame_time = Duration::from_secs_f32(
            1. / if hz.is_finite() && hz >= 30. {
                hz.min(240.)
            } else {
                90.
            },
        );
        let sync_timeout_ms = frame_time.as_micros().div_ceil(1000) as u32;
        while alive.load(Ordering::Acquire) {
            let tick_start = Instant::now();
            if health.elapsed() > Duration::from_secs(3) {
                if platform::process_id("vrserver").is_none() {
                    break;
                }
                health = Instant::now();
            }
            let view = state.lock().clone();
            let c = &view.cfg;
            let l = Lang::new(if c.s("/ui/lang").is_empty() {
                &locale
            } else {
                c.s("/ui/lang")
            });
            let mut wrist_changed = false;
            let mut console_changed = false;
            let mut dash_changed = false;
            if let Some(action) = menu.poll() {
                send(action);
            }
            let filter_status = dashboard::filter_status(menu.screen, &view, l);
            if filter_status != last_filter_status {
                last_filter_status = filter_status;
                menu.dirty = true;
            }
            if last_mic_sample.elapsed() >= Duration::from_millis(100) {
                last_mic_sample = Instant::now();
                let quantized = ((view.mic_ratio() * 12.).round() / 12.).clamp(0., 1.);
                if (quantized - menu.mic_level).abs() > 0.01 {
                    menu.mic_level = quantized;
                    menu.dirty = true;
                }
            }
            let view_changed = !previous_view
                .as_ref()
                .is_some_and(|old| Arc::ptr_eq(old, &view));
            if view_changed {
                if sub != 0 {
                    for lane in view.routes.iter().flatten() {
                        lane.wake_on_caption(&caption_thread);
                    }
                }
                let cfg_watch = Size::configured_for(Panel::Wrist, c);
                if saved_watch_size != cfg_watch {
                    hands.watch_size = cfg_watch;
                    saved_watch_size = cfg_watch;
                }
                let cfg_console = Size::configured_for(Panel::Console, c);
                if saved_console_size != cfg_console {
                    hands.console_size = cfg_console;
                    saved_console_size = cfg_console;
                }
                let cfg_caption = Size::configured_for(Panel::Captions, c);
                if saved_caption_size != cfg_caption {
                    hands.size = cfg_caption;
                    saved_caption_size = cfg_caption;
                }
                if review_panel != 0 {
                    let rw = c.n("/review/width_m", 0.55).clamp(0.35, 0.8) as f32;
                    if (rw - last_review_width).abs() > 1e-4 {
                        check(ov.SetOverlayWidthInMeters.unwrap()(review_panel, rw))?;
                        last_review_width = rw;
                    }
                }
            }
            let dashboard = ov.IsDashboardVisible.unwrap()();
            let mut command = None;
            if dash != 0 {
                let active = dashboard && ov.IsActiveDashboardOverlay.unwrap()(dash);
                let mut event = vr::VREvent_t::default();
                while ov.PollNextOverlayEvent.unwrap()(dash, &mut event, size_of_val(&event) as u32)
                {
                    match event.eventType as i32 {
                        vr::EVREventType_VREvent_Quit => return Ok(()),
                        vr::EVREventType_VREvent_OverlayHidden
                        | vr::EVREventType_VREvent_FocusLeave => {
                            dash_pointer.clear();
                        }
                        vr::EVREventType_VREvent_MouseMove if active => {
                            dash_pointer.moved(event.data.mouse.x, event.data.mouse.y);
                        }
                        vr::EVREventType_VREvent_MouseButtonDown
                            if active
                                && event.data.mouse.button
                                    == vr::EVRMouseButton_VRMouseButton_Left as u32 =>
                        {
                            dash_pointer.down(&dash_layout, event.data.mouse.x, event.data.mouse.y);
                        }
                        vr::EVREventType_VREvent_MouseButtonUp
                            if active
                                && event.data.mouse.button
                                    == vr::EVRMouseButton_VRMouseButton_Left as u32 =>
                        {
                            command = dash_pointer.up(
                                &dash_layout,
                                event.data.mouse.x,
                                event.data.mouse.y,
                            );
                            if command.is_some() {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                if !active {
                    dash_pointer.clear();
                }
            }
            let role = if c.s("/wrist_ui/hand") != "right" {
                1
            } else {
                2
            };
            let hand = if wrist != 0 {
                sys.GetTrackedDeviceIndexForControllerRole.unwrap()(role)
            } else {
                u32::MAX
            };
            let other = sys.GetTrackedDeviceIndexForControllerRole.unwrap()(3 - role);
            if input_devices != (hand, other) {
                hands.cancel();
                input_devices = (hand, other);
            }
            let sample = if !dashboard && marks.is_some() {
                pointer::input(sys, hand, other, tilt)
            } else {
                pointer::Tracking::default()
            };
            if let Some(frame) = sample.input {
                let y = frame.stick[1];
                let gesture = (frame.trigger && y.abs() > 0.6).then_some(y.signum());
                if let Some(review) = &view.review
                    && let Some(prompt) = review.snapshot()
                    && last_review.as_ref().map(|k| k.0.as_str()) == Some(prompt.id.as_str())
                    && gesture.is_some()
                    && gesture != last_review_gesture
                {
                    review.decide(&prompt.id, y > 0.);
                    last_review_gesture = gesture;
                } else if gesture.is_some() {
                    // Hold state across idle frames so a stick held before a
                    // prompt appears cannot accidentally approve or reject it.
                    last_review_gesture = gesture;
                } else if !frame.trigger || y.abs() < 0.3 {
                    last_review_gesture = None;
                }
            } else {
                last_review_gesture = Some(0.);
            }
            if menu.screen == Screen::History
                && menu.console_open
                && let Some(frame) = sample.input
            {
                let y = frame.stick[1];
                let gesture = (y.abs() > 0.6).then_some(y.signum());
                if gesture != last_history_gesture {
                    if let Some(direction) = gesture {
                        menu.history_page = menu
                            .history_page
                            .saturating_add_signed(if direction < 0. { 1 } else { -1 });
                        menu.dirty = true;
                    }
                    last_history_gesture = gesture;
                }
            } else {
                last_history_gesture = None;
            }
            let wrist_angle = WristAngle::configured(c);
            let feedback = hands.tick(
                sample.input,
                menu.edit,
                menu.console_open,
                wrist_angle,
                &layout,
                &console_layout,
            );
            let clicked = feedback.click.is_some();
            if let Some(placement) = feedback.placed {
                send(Action::PlacePanel(placement));
            }
            if let Some(cmd) = command.or(feedback.click) {
                if let Command::Reset(panel) = cmd {
                    hands.cancel();
                    let defaults = Config::default();
                    let pose = match panel {
                        Panel::Wrist => panel.configured(&defaults),
                        Panel::Captions | Panel::Console => panel.fallback(&defaults),
                    };
                    let p = Placement {
                        panel,
                        pose,
                        size: Some(Size::configured_for(panel, &defaults)),
                    };
                    hands.apply(p);
                    send(Action::PlacePanel(p));
                }
                if let Some(action) = menu.press(cmd, &view, dashboard) {
                    send(action);
                }
            }
            if let Some(renderer) = &renderer {
                if sub != 0 {
                    if last_sub != Some(hands.captions) {
                        pointer::relative(ov, sub, 0, hands.captions)?;
                        last_sub = Some(hands.captions);
                    }
                    let editing = menu.edit == Some(Panel::Captions);
                    let value = crate::captions::recent_pair(
                        view.routes[0]
                            .as_deref()
                            .filter(|_| c.b("/dashboard/subtitles_on")),
                        view.routes[1].as_deref(),
                        l,
                        c.n("/overlay/lines", 3.).clamp(1., 80.) as usize,
                        c.n("/overlay/display_sec", 7.),
                        c.b("/overlay/show_source"),
                    );
                    let font = c.n("/overlay/font_size", 27.).clamp(18., 72.) as f32;
                    let width = hands.size.width;
                    if (width - last_width).abs() > 1e-4 {
                        check(ov.SetOverlayWidthInMeters.unwrap()(sub, width))?;
                        last_width = width;
                    }
                    let height = (W as f32 * hands.size.height / width).round() as usize;
                    if value != last_caption
                        || font != last_font
                        || height != last_height
                        || last_edit != editing
                    {
                        let show = !value.is_empty() || editing;
                        if show {
                            let edit_hint;
                            let rows = if value.is_empty() {
                                edit_hint = [crate::captions::Row::new(
                                    &Caption {
                                        text: l
                                            .t(
                                                "그립으로 이동    아래 모서리는 트리거로 크기 조정",
                                                "Grip to move    Drag a lower corner with the trigger",
                                                "グリップで移動    下の角はトリガーでサイズ調整",
                                                "握把移动    扳机拖动下角缩放",
                                            )
                                            .into(),
                                        ..Default::default()
                                    },
                                    l,
                                    false,
                                    false,
                                    false,
                                )];
                                &edit_hint[..]
                            } else {
                                &value[..]
                            };
                            buffer.resize(W * height, caption_bg);
                            buffer.fill(caption_bg);
                            renderer.draw(
                                rows,
                                W,
                                height,
                                font * CAPTION_DENSITY as f32,
                                &mut buffer,
                            );
                            img.resize(W * height * 4, 0);
                            for (dst, &pixel) in img.chunks_exact_mut(4).zip(&buffer) {
                                dst.copy_from_slice(&caption_rgba(
                                    pixel,
                                    caption_bg,
                                    caption_bg_rgba,
                                ));
                            }
                            finish_glass_overlay(&mut img, W, height, editing);
                            if editing {
                                draw_handles(&mut img, W, height, CAPTION_DENSITY);
                            }
                            textures.upload(sub, &img, W as u32, height as u32)?;
                        }
                        if show != caption_visible {
                            check(if show {
                                ov.ShowOverlay.unwrap()(sub)
                            } else {
                                ov.HideOverlay.unwrap()(sub)
                            })?;
                            caption_visible = show;
                        }
                        last_caption = value;
                        last_font = font;
                        last_height = height;
                        last_edit = editing;
                    }
                }
            }
            if review_panel != 0 {
                let prompt = view.review.as_ref().and_then(|review| review.snapshot());
                let key = prompt.as_ref().map(|prompt| {
                    (
                        prompt.id.clone(),
                        prompt.reverse.clone(),
                        prompt.error.clone(),
                        prompt.reason.clone(),
                    )
                });
                if key != last_review {
                    menu.dirty = true;
                    if let (Some(renderer), Some(prompt)) = (renderer.as_ref(), prompt.as_ref()) {
                        let width = W;
                        let height = 540;
                        let reverse_text = if !prompt.error.is_empty() {
                            l.t(
                                "역번역 실패 · 전송할 수 없습니다",
                                "Back-translation failed · cannot send",
                                "逆翻訳に失敗 · 送信できません",
                                "回译失败 · 无法发送",
                            )
                        } else if prompt.reverse.trim().is_empty() {
                            l.t(
                                "역번역 준비 중…",
                                "Preparing back-translation…",
                                "逆翻訳を準備中…",
                                "正在准备回译…",
                            )
                        } else {
                            prompt.reverse.as_str()
                        };
                        let mut rows = vec![
                            crate::captions::Row {
                                label: l.t("원문", "Original", "原文", "原文").into(),
                                color: crate::theme::MUTE,
                                original: String::new(),
                                body: prompt.original.clone(),
                                partial: false,
                            },
                            crate::captions::Row {
                                label: l
                                    .t("보낼 번역", "Outgoing", "送信する訳文", "发送译文")
                                    .into(),
                                color: crate::theme::ACCENT_TEXT,
                                original: String::new(),
                                body: prompt.translated.clone(),
                                partial: false,
                            },
                            crate::captions::Row {
                                label: l.t("역번역", "Back-translation", "逆翻訳", "回译").into(),
                                color: if prompt.error.is_empty() {
                                    crate::theme::SPEAKER_ME
                                } else {
                                    crate::theme::ROSE_TEXT
                                },
                                original: String::new(),
                                body: reverse_text.into(),
                                partial: false,
                            },
                        ];
                        if !prompt.reason.is_empty() {
                            rows.push(crate::captions::Row {
                                label: l.t("확인 필요", "Needs check", "要確認", "需确认").into(),
                                color: crate::theme::ROSE_TEXT,
                                original: String::new(),
                                body: prompt.reason.clone(),
                                partial: false,
                            });
                        }
                        rows.push(crate::captions::Row {
                            label: String::new(),
                            color: crate::theme::MUTE,
                            original: String::new(),
                            body: l
                                .t(
                                    "트리거 + 스틱 위: 전송 / 아래: 거절 (5초 후 자동 거절)",
                                    "Trigger + Stick Up: Send / Down: Reject (5s auto reject)",
                                    "トリガー + スティック上: 送信 / 下: 拒否 (5秒で自動拒否)",
                                    "扳机 + 摇杆上: 发送 / 下: 拒绝 (5秒自动拒绝)",
                                )
                                .into(),
                            partial: true,
                        });
                        buffer.resize(width * height, review_bg);
                        buffer.fill(review_bg);
                        renderer.draw(
                            &rows,
                            width,
                            height,
                            20. * CAPTION_DENSITY as f32,
                            &mut buffer,
                        );
                        img.resize(width * height * 4, 0);
                        for (dst, &pixel) in img.chunks_exact_mut(4).zip(&buffer) {
                            dst.copy_from_slice(&caption_rgba(pixel, review_bg, review_bg_rgba));
                        }
                        finish_glass_overlay(&mut img, width, height, false);
                        textures.upload(review_panel, &img, width as u32, height as u32)?;
                        if !review_visible {
                            check(ov.ShowOverlay.unwrap()(review_panel))?;
                            review_visible = true;
                        }
                    } else if review_visible {
                        check(ov.HideOverlay.unwrap()(review_panel))?;
                        review_visible = false;
                    }
                    last_review = key;
                }
            }
            if matches!(menu.screen, Screen::History | Screen::Live)
                && let Some((seq, _)) = view.history.changes(last_history_seq)
            {
                last_history_seq = seq;
                menu.dirty = true;
            }
            if menu.dirty || view_changed {
                if dash != 0 {
                    let next = dashboard::layout(&menu, &view, l, false);
                    if next != dash_layout {
                        dash_layout = next;
                        dash_changed = true;
                    }
                }
                if console != 0 {
                    let next = dashboard::layout(&menu, &view, l, true);
                    if next != console_layout {
                        console_layout = next;
                        console_changed = true;
                    }
                }
                if wrist != 0 {
                    let next = wrist::Layout::build(&menu, &view, l);
                    if next != layout {
                        layout = next;
                        wrist_changed = true;
                    }
                }
                menu.dirty = false;
                previous_view = Some(view.clone());
            }
            let mut haptic_duration: u16 = 0;
            if let Some(painter) = painter.as_ref().filter(|_| wrist != 0) {
                let w_hover = feedback.wrist_uv.and_then(|(u, v)| layout.target(u, v));
                let w_pressed = hands
                    .pressed_for(Panel::Wrist)
                    .and_then(|cmd| w_hover.filter(|(_, c)| *c == cmd).map(|(i, _)| i));
                let focus = (w_hover.map(|(i, _)| i), w_pressed);
                let editing = menu.edit == Some(Panel::Wrist);
                if (hands.watch_size.width - last_wrist_width).abs() > 1e-4 {
                    check(ov.SetOverlayWidthInMeters.unwrap()(
                        wrist,
                        hands.watch_size.width,
                    ))?;
                    last_wrist_width = hands.watch_size.width;
                }
                if wrist_changed || focus != last_wrist_focus || editing != last_wrist_edit {
                    let mut pixels = painter.render_targets(&layout, focus.0, focus.1);
                    if editing {
                        draw_handles(
                            &mut pixels,
                            wrist::WIDTH as usize,
                            wrist::HEIGHT as usize,
                            1,
                        );
                    }
                    textures.upload(wrist, &pixels, wrist::WIDTH as u32, wrist::HEIGHT as u32)?;
                    if focus.1.is_some() && focus.1 != last_wrist_focus.1 {
                        haptic_duration = haptic_duration.max(1100);
                    } else if focus.0.is_some() && focus.0 != last_wrist_focus.0 {
                        haptic_duration = haptic_duration.max(500);
                    }
                    last_wrist_focus = focus;
                    last_wrist_edit = editing;
                }
            }
            if let Some(painter) = painter.as_ref().filter(|_| console != 0) {
                let show_console =
                    (menu.console_open || menu.edit == Some(Panel::Console)) && !dashboard;
                if show_console {
                    if last_console_pose != Some(hands.console) {
                        pointer::relative(ov, console, 0, hands.console)?;
                        last_console_pose = Some(hands.console);
                    }
                    if (hands.console_size.width - last_console_width).abs() > 1e-4 {
                        check(ov.SetOverlayWidthInMeters.unwrap()(
                            console,
                            hands.console_size.width,
                        ))?;
                        last_console_width = hands.console_size.width;
                    }
                    let c_hover = feedback
                        .console_uv
                        .and_then(|(u, v)| console_layout.target(u, v));
                    let c_pressed = hands
                        .pressed_for(Panel::Console)
                        .and_then(|cmd| c_hover.filter(|(_, c)| *c == cmd).map(|(i, _)| i));
                    let focus = (c_hover.map(|(i, _)| i), c_pressed);
                    let editing = menu.edit == Some(Panel::Console);
                    if console_changed
                        || focus != last_console_focus
                        || editing != last_console_edit
                        || !console_visible
                    {
                        let mut pixels = painter.render_targets(&console_layout, focus.0, focus.1);
                        if editing {
                            draw_handles(
                                &mut pixels,
                                dashboard::WIDTH as usize,
                                dashboard::HEIGHT as usize,
                                1,
                            );
                        }
                        textures.upload(
                            console,
                            &pixels,
                            dashboard::WIDTH as u32,
                            dashboard::HEIGHT as u32,
                        )?;
                        if focus.1.is_some() && focus.1 != last_console_focus.1 {
                            haptic_duration = haptic_duration.max(1100);
                        } else if focus.0.is_some() && focus.0 != last_console_focus.0 {
                            haptic_duration = haptic_duration.max(500);
                        }
                        last_console_focus = focus;
                        last_console_edit = editing;
                    }
                    if !console_visible {
                        check(ov.ShowOverlay.unwrap()(console))?;
                        console_visible = true;
                    }
                } else if console_visible {
                    check(ov.HideOverlay.unwrap()(console))?;
                    console_visible = false;
                    last_console_focus = (None, None);
                }
            }
            if other != u32::MAX && !dashboard {
                let duration = if clicked { 1800 } else { haptic_duration };
                if duration > 0 {
                    if let Some(pulse) = sys.TriggerHapticPulse {
                        pulse(other, 0, duration);
                    }
                }
            }
            if dash != 0 {
                let focus = dash_pointer.focus(&dash_layout);
                if dash_changed || focus != dash_focus {
                    let img =
                        painter
                            .as_ref()
                            .unwrap()
                            .render_targets(&dash_layout, focus.0, focus.1);
                    textures.upload(
                        dash,
                        &img,
                        dashboard::WIDTH as u32,
                        dashboard::HEIGHT as u32,
                    )?;
                    dash_focus = focus;
                }
            }
            if let Some((beam, cursor)) = &mut marks {
                beam.show(
                    ov,
                    feedback.beam.map(|b| b.0),
                    feedback.beam.map_or(0., |b| b.1 / 128.),
                )?;
                cursor.show(
                    ov,
                    feedback.cursor,
                    if feedback.wrist_uv.is_some() {
                        0.006
                    } else if feedback.console_uv.is_some() {
                        0.014
                    } else {
                        0.020
                    },
                )?;
            }
            if wrist != 0 {
                let wrist_editing =
                    menu.edit == Some(Panel::Wrist) || hands.dragging() == Some(Panel::Wrist);
                let looking = if dashboard {
                    Some(false)
                } else if wrist_editing && hand != u32::MAX {
                    Some(true)
                } else {
                    sample.head_and_wrist.map(|(head, w)| {
                        head.wrist_visible(
                            w.compose(hands.watch),
                            tracking
                                .last_visible
                                .is_some_and(|(index, _)| index == hand),
                            wrist_angle,
                        )
                    })
                };
                let now = Instant::now();
                let target = tracking.display(hand, looking, now);
                let (visible_hand, alpha) =
                    fade.sample_with(target, now, c.wrist_fade_in_ms(), c.wrist_fade_out_ms());
                if alpha != last_wrist_alpha {
                    check(ov.SetOverlayAlpha.unwrap()(wrist, alpha))?;
                    last_wrist_alpha = alpha;
                }
                if let Some(hand) = visible_hand {
                    if attached != visible_hand || last_watch != Some(hands.watch) {
                        pointer::relative(ov, wrist, hand, hands.watch)?;
                        last_watch = Some(hands.watch);
                    }
                    if attached.is_none() {
                        check(ov.ShowOverlay.unwrap()(wrist))?;
                    }
                } else if attached.is_some() {
                    check(ov.HideOverlay.unwrap()(wrist))?;
                }
                attached = visible_hand;
            }
            let active_tracking =
                attached.is_some() || console_visible || (menu.edit.is_some() && !dashboard);
            let live_captions = sub != 0 && view.routes.iter().any(Option::is_some);
            if active_tracking && !live_captions {
                // Sample the hands at the headset cadence while the wrist UI, console popup, or placement tool is in use.
                if !ov
                    .WaitFrameSync
                    .is_some_and(|wait| wait(sync_timeout_ms) == 0)
                {
                    thread::park_timeout(frame_time.saturating_sub(tick_start.elapsed()));
                }
            } else {
                // The compositor's blocking wait cannot be interrupted by a
                // caption. Keep the same hand cadence and wake on new words.
                let cadence = if active_tracking {
                    frame_time
                } else {
                    Duration::from_millis(33)
                };
                thread::park_timeout(cadence.saturating_sub(tick_start.elapsed()));
            }
        }
        for h in [dot, laser, thumb, dash, console, wrist, sub, review_panel]
            .into_iter()
            .filter(|&h| h != 0)
        {
            ov.DestroyOverlay.unwrap()(h);
        }
    }
    Ok(())
}
