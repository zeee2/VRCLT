use super::*;
use wrist::Screen;

#[test]
#[ignore = "requires the SteamVR application registry"]
fn startup_registration_enables_a_new_entry_and_respects_opt_out() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let key = CString::new(format!("vrclt.qa.startup.{}", std::process::id()))?;
    let exe = std::env::current_exe()?;
    let manifest = CString::new(
        dir.path()
            .join("vrclt.vrmanifest")
            .to_string_lossy()
            .as_bytes(),
    )?;
    unsafe {
        let mut err = 0;
        vr::VR_InitInternal(&mut err, vr::EVRApplicationType_VRApplication_Utility);
        ensure!(err == 0, "SteamVR utility initialization error {err}");
        let session = Session;
        let apps = table::<vr::VR_IVRApplications_FnTable>(&session, vr::IVRApplications_Version)?;
        let id = key.as_ptr().cast_mut();
        let check_registration = || -> Result<()> {
            register_manifest(apps, &key, dir.path(), &exe)?;
            ensure!(apps.IsApplicationInstalled.unwrap()(id));
            ensure!(apps.GetApplicationAutoLaunch.unwrap()(id));
            ensure!(apps.SetApplicationAutoLaunch.unwrap()(id, false) == 0);
            register_manifest(apps, &key, dir.path(), &exe)?;
            ensure!(!apps.GetApplicationAutoLaunch.unwrap()(id));
            Ok(())
        };
        let result = check_registration();
        let cleanup = apps.RemoveApplicationManifest.unwrap()(manifest.as_ptr().cast_mut());
        result?;
        ensure!(cleanup == 0);
    }
    Ok(())
}

#[test]
fn headset_caption_blends_edges_and_keeps_the_transparent_background() {
    use crate::captions::{Row, TextRenderer};
    use eframe::egui::Color32;
    let row = Row::new(
        &Caption {
            text: "지금 말씀하세요。你好".into(),
            ..Default::default()
        },
        Lang::Ko,
        false,
        true,
        false,
    );
    let height = 160 * CAPTION_DENSITY;
    let mut reference = vec![Color32::TRANSPARENT; W * height];
    let mut smooth = reference.clone();
    let size = 27. * CAPTION_DENSITY as f32;
    TextRenderer::default().draw(std::slice::from_ref(&row), W, height, size, &mut reference);
    TextRenderer::for_headset().draw(&[row], W, height, size, &mut smooth);
    assert_ne!(reference, smooth);
    assert!(smooth[..W].iter().all(|px| *px == Color32::TRANSPARENT));
    assert!(smooth.iter().any(|px| (1..255).contains(&px.a())));
    let ink = |image: &[Color32]| image.iter().map(|p| f64::from(p.a())).sum::<f64>();
    assert!((ink(&smooth) / ink(&reference) - 1.).abs() < 0.02);
}

#[test]
fn restarting_translation_does_not_change_overlay_creation_settings() {
    let c = Config::default();
    let mut next = c.clone();
    next.data["outbound"]["target_language"] = "ja".into();
    next.data["dashboard"]["translation_on"] = false.into();
    next.data["overlay"]["font_size"] = 32.into();
    assert!(!creation_settings_changed(&c, &next));
    next.data["vr_console"]["width_m"] = 0.72.into();
    assert!(creation_settings_changed(&c, &next));
    next = c.clone();
    next.data["wrist_ui"]["enabled"] = (!c.b("/wrist_ui/enabled")).into();
    assert!(creation_settings_changed(&c, &next));
}

#[test]
fn wrist_is_hidden_until_looked_at_and_only_holds_through_missing_poses() {
    let mut tracking = WristTracking::default();
    let start = Instant::now();
    let t = |ms| start + Duration::from_millis(ms);
    assert_eq!(tracking.display(2, Some(false), t(0)), None);
    assert_eq!(tracking.display(2, Some(true), t(1)), Some(2));
    assert_eq!(tracking.display(u32::MAX, None, t(99)), Some(2));
    assert_eq!(tracking.display(2, Some(false), t(100)), None);
    assert_eq!(tracking.display(2, None, t(101)), None);
    assert_eq!(tracking.display(2, Some(true), t(133)), Some(2));
    assert_eq!(tracking.display(2, None, t(334)), None);
    assert_eq!(tracking.display(2, Some(true), t(350)), Some(2));
    assert_eq!(tracking.display(3, None, t(355)), None);
}

#[test]
fn wrist_fades_from_zero_to_full_and_reverses_without_a_jump() {
    let mut fade = WristFade::default();
    let start = Instant::now();
    let mut sample = |target, ms| fade.sample(target, start + Duration::from_millis(ms));
    assert_eq!(sample(None, 0), (None, 0.));
    assert_eq!(sample(Some(2), 1000), (Some(2), 0.));
    assert_eq!(sample(Some(2), 1050), (Some(2), 0.15625));
    assert_eq!(sample(None, 1100), (Some(2), 0.5));
    assert_eq!(sample(Some(2), 1140), (Some(2), 0.15625));
    assert_eq!(sample(Some(2), 1300), (Some(2), 1.));
    assert_eq!(sample(None, 1400), (Some(2), 1.));
    assert_eq!(sample(None, 1480), (Some(2), 0.5));
    assert_eq!(sample(None, 1560), (None, 0.));
    assert_eq!(sample(Some(2), 1600), (Some(2), 0.));
    assert_eq!(sample(Some(2), 1820), (Some(2), 1.));
    assert_eq!(sample(Some(3), 1821), (Some(3), 0.));
}

#[test]
fn wrist_angle_auto_hide_hysteresis_and_manual_override() {
    let head = Pose::IDENTITY;
    let cfg = WristAngle::default(); // 40°/55° wrist, 28°/42° gaze, 0.85m/1.15m dist

    // Facing straight at head (0°): visible.
    let facing = Pose::IDENTITY.at([0., 0., -0.5]);
    assert!(head.wrist_angle_deg(facing).unwrap() < 0.1);
    assert!(head.wrist_visible(facing, false, cfg));

    // Tilted 35° (<= 40°): shows from hidden.
    let tilted_35 = Pose::pitch(35.).at([0., 0., -0.5]);
    assert!((head.wrist_angle_deg(tilted_35).unwrap() - 35.).abs() < 0.1);
    assert!(head.wrist_visible(tilted_35, false, cfg));

    // Tilted 48° (between 40° and 55°): hidden if disengaged, holds visible if engaged.
    let tilted_48 = Pose::pitch(48.).at([0., 0., -0.5]);
    assert!(!head.wrist_visible(tilted_48, false, cfg));
    assert!(head.wrist_visible(tilted_48, true, cfg));

    // Tilted 60° (> 55°): hides even if engaged.
    let tilted_60 = Pose::pitch(60.).at([0., 0., -0.5]);
    assert!(!head.wrist_visible(tilted_60, true, cfg));

    // Gaze cone hysteresis (28° show / 42° hide):
    let head_35 = Pose::pitch(35.);
    assert!(!head_35.wrist_visible(facing, false, cfg));
    assert!(head_35.wrist_visible(facing, true, cfg));
    let head_45 = Pose::pitch(45.);
    assert!(!head_45.wrist_visible(facing, true, cfg));

    // Distance hysteresis (0.85m show / 1.15m hide):
    let mid_dist = Pose::IDENTITY.at([0., 0., -1.0]);
    assert!(!head.wrist_visible(mid_dist, false, cfg));
    assert!(head.wrist_visible(mid_dist, true, cfg));
    let far_dist = Pose::IDENTITY.at([0., 0., -1.25]);
    assert!(!head.wrist_visible(far_dist, true, cfg));

    // auto_hide = false keeps wrist visible even at 75° tilt.
    let always_on = WristAngle {
        auto_hide: false,
        ..cfg
    };
    let tilted_75 = Pose::pitch(75.).at([0., 0., -0.5]);
    assert!(head.wrist_visible(tilted_75, false, always_on));
}

fn view() -> View {
    View {
        cable: crate::setup::Cable::Ready,
        cfg: Config::default(),
        running: true,
        routes: [None, None],
        outputs: vec![],
        history: Arc::new(crate::history::TranslationHistory::open(
            std::env::temp_dir().join(format!("vrclt-test-{}.sqlite3", std::process::id())),
        )),
        review: None,
    }
}
fn approx(a: [f32; 3], b: [f32; 3]) {
    assert!(
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4),
        "{a:?} != {b:?}"
    );
}
fn frame() -> Frame {
    Frame {
        head: Pose::IDENTITY,
        wrist: Some(Pose::IDENTITY.at([0., 0., -0.5])),
        pointer: Pose::IDENTITY,
        trigger: false,
        grip: false,
        stick: [0., 0.],
    }
}
fn hands() -> Hands {
    Hands::new(
        Pose::IDENTITY,
        Size::for_panel(Panel::Wrist, 0.14, 0.),
        Pose::IDENTITY.at([0., 0., -0.85]),
        Size::for_panel(Panel::Console, 0.64, 0.),
        Pose::IDENTITY.at([0., 0., -1.]),
        Size::new(0.9, 0.225),
    )
}

#[test]
fn wrist_gaze_controls_beam_and_trigger_requires_release_on_same_button() {
    let menu = Menu::default();
    let v = view();
    let wrist_lay = wrist::Layout::build(&menu, &v, Lang::Ko);
    let console_lay = dashboard::layout(&menu, &v, Lang::Ko, true);
    let angle = WristAngle::default();
    let mut hands = hands();
    let mut f = frame();

    // Aim at `내 말 번역` master row (`Command::Lane(0)`): px (240, 88) => x=0, y=+0.0268.
    f.pointer = Pose::IDENTITY.at([0., 0.0268, 0.]);
    let aimed = hands.tick(Some(f), None, false, angle, &wrist_lay, &console_lay);
    assert!(aimed.beam.is_some() && aimed.cursor.is_some() && aimed.wrist_uv.is_some());
    f.trigger = true;
    assert!(
        hands
            .tick(Some(f), None, false, angle, &wrist_lay, &console_lay)
            .click
            .is_none()
    );
    // Slide off to `상대방 자막` master row (`Command::Lane(1)`): px (240, 235) => x=0, y=-0.016.
    f.pointer = Pose::IDENTITY.at([0., -0.016, 0.]);
    f.trigger = false;
    assert!(
        hands
            .tick(Some(f), None, false, angle, &wrist_lay, &console_lay)
            .click
            .is_none()
    );
    // Press and release on `Command::Lane(1)`.
    f.trigger = true;
    hands.tick(Some(f), None, false, angle, &wrist_lay, &console_lay);
    f.trigger = false;
    assert_eq!(
        hands
            .tick(Some(f), None, false, angle, &wrist_lay, &console_lay)
            .click,
        Some(Command::Lane(1))
    );
    // Gaze hysteresis: 35° holds while engaged, 45° disengages, back to 35° stays disengaged.
    f.head = Pose::pitch(35.);
    assert!(
        hands
            .tick(Some(f), None, false, angle, &wrist_lay, &console_lay)
            .beam
            .is_some()
    );
    f.head = Pose::pitch(45.);
    assert!(
        hands
            .tick(Some(f), None, false, angle, &wrist_lay, &console_lay)
            .beam
            .is_none()
    );
    f.head = Pose::pitch(35.);
    assert!(
        hands
            .tick(Some(f), None, false, angle, &wrist_lay, &console_lay)
            .beam
            .is_none()
    );
    f.head = Pose::IDENTITY;
    f.wrist = Some(Pose::IDENTITY.at([0., 0., -1.4]));
    assert!(
        hands
            .tick(Some(f), None, false, angle, &wrist_lay, &console_lay)
            .beam
            .is_none()
    );
}

#[test]
fn in_world_console_popup_laser_hits_and_closes_cleanly() {
    let mut menu = Menu::default();
    menu.console_open = true;
    let v = view();
    let wrist_lay = wrist::Layout::build(&menu, &v, Lang::Ko);
    let console_lay = dashboard::layout(&menu, &v, Lang::Ko, true);
    let angle = WristAngle::default();
    let mut hands = hands();
    let mut f = frame();
    f.wrist = None; // Aim directly at the floating 0.64m × 0.36m console popup.

    // Popup close `×` button is at r(900, 26, 36, 36) -> center px (918, 44).
    let u = 918. / dashboard::WIDTH as f32;
    let vv = 1. - 44. / dashboard::HEIGHT as f32;
    let x = (u - 0.5) * 0.64;
    let y = (vv - 0.5) * 0.36;
    f.pointer = Pose::IDENTITY.at([x, y, 0.]);
    let aimed = hands.tick(Some(f), None, true, angle, &wrist_lay, &console_lay);
    assert!(aimed.console_uv.is_some() && aimed.beam.is_some() && aimed.cursor.is_some());
    f.trigger = true;
    hands.tick(Some(f), None, true, angle, &wrist_lay, &console_lay);
    f.trigger = false;
    assert_eq!(
        hands
            .tick(Some(f), None, true, angle, &wrist_lay, &console_lay)
            .click,
        Some(Command::CloseConsole)
    );
}

#[test]
fn all_three_panels_drag_relative_to_anchor_and_commit_on_release() {
    let wrist_lay = wrist::Layout::default();
    let console_lay = panel_ui::Layout::new(dashboard::WIDTH, dashboard::HEIGHT);
    let angle = WristAngle::default();
    for panel in [Panel::Wrist, Panel::Console, Panel::Captions] {
        let mut h = hands();
        let mut f = frame();
        if panel != Panel::Wrist {
            f.wrist = None;
        }
        let console_open = panel == Panel::Console;
        let tick = |h: &mut Hands, f| {
            h.tick(
                Some(f),
                Some(panel),
                console_open,
                angle,
                &wrist_lay,
                &console_lay,
            )
        };
        tick(&mut h, f);
        f.grip = true;
        tick(&mut h, f);
        f.pointer = Pose::pitch(20.).at([0.12, 0.05, 0.]);
        if panel == Panel::Wrist {
            f.wrist = Some(Pose::pitch(-14.).at([0.09, 0.015, -0.55]));
        } else {
            f.head = Pose::pitch(7.).at([0.08, 0., 0.]);
        }
        assert!(tick(&mut h, f).placed.is_none());
        let (anchor, relative, original) = match panel {
            Panel::Wrist => (f.wrist.unwrap(), h.watch, [0., 0., -0.5]),
            Panel::Console => (f.head, h.console, [0., 0., -0.85]),
            Panel::Captions => (f.head, h.captions, [0., 0., -1.]),
        };
        approx(
            anchor.compose(relative).pos(),
            f.pointer.offset(original).pos(),
        );
        f.grip = false;
        let saved = tick(&mut h, f).placed.unwrap();
        assert_eq!(saved.panel, panel);
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("config.yaml");
        let mut cfg = Config::default();
        saved.save_to(&mut cfg);
        cfg.save(&path).unwrap();
        assert_eq!(panel.configured(&Config::load(&path).unwrap()), saved.pose);
        assert!(tick(&mut h, f).placed.is_none());
    }
}

#[test]
fn all_three_panels_bottom_corners_resize_with_opposite_corner_fixed() {
    let wrist_lay = wrist::Layout::default();
    let console_lay = panel_ui::Layout::new(dashboard::WIDTH, dashboard::HEIGHT);
    let angle = WristAngle::default();

    // 1. Panel::Captions (both bottom corners, free aspect).
    for side in [-1., 1.] {
        let mut h = hands();
        let start = h.captions;
        let size = h.size;
        let mut f = frame();
        f.wrist = None;
        f.pointer = f.pointer.at([side * 0.44, -0.1, 0.]);
        let edit = Some(Panel::Captions);
        h.tick(Some(f), edit, false, angle, &wrist_lay, &console_lay);
        f.trigger = true;
        h.tick(Some(f), edit, false, angle, &wrist_lay, &console_lay);
        assert_eq!(h.size, size);
        f.pointer = f.pointer.at([side * 0.68, -0.24, 0.]);
        h.tick(Some(f), edit, false, angle, &wrist_lay, &console_lay);
        approx([h.size.width, h.size.height, 0.], [1.14, 0.365, 0.]);
        approx(
            start
                .offset([-side * size.width / 2., size.height / 2., 0.])
                .pos(),
            h.captions
                .offset([-side * h.size.width / 2., h.size.height / 2., 0.])
                .pos(),
        );
        f.trigger = false;
        let p = h
            .tick(Some(f), edit, false, angle, &wrist_lay, &console_lay)
            .placed
            .unwrap();
        let mut cfg = Config::default();
        p.save_to(&mut cfg);
        assert_eq!(Size::configured(&cfg), h.size);
    }

    // 2. Panel::Console (16:9 aspect locked, 0.45..=0.90m).
    {
        let mut h = hands();
        let start = h.console;
        let size = h.console_size;
        let mut f = frame();
        f.wrist = None;
        f.pointer = f.pointer.at([0.30, -0.16, 0.]);
        let edit = Some(Panel::Console);
        h.tick(Some(f), edit, true, angle, &wrist_lay, &console_lay);
        f.trigger = true;
        h.tick(Some(f), edit, true, angle, &wrist_lay, &console_lay);
        f.pointer = f.pointer.at([0.40, -0.16, 0.]);
        h.tick(Some(f), edit, true, angle, &wrist_lay, &console_lay);
        approx(
            [h.console_size.width, h.console_size.height, 0.],
            [0.74, 0.74 * Size::CONSOLE_ASPECT, 0.],
        );
        approx(
            start.offset([-size.width / 2., size.height / 2., 0.]).pos(),
            h.console
                .offset([-h.console_size.width / 2., h.console_size.height / 2., 0.])
                .pos(),
        );
        f.trigger = false;
        let p = h
            .tick(Some(f), edit, true, angle, &wrist_lay, &console_lay)
            .placed
            .unwrap();
        let mut cfg = Config::default();
        p.save_to(&mut cfg);
        assert_eq!(Size::configured_for(Panel::Console, &cfg), h.console_size);
    }

    // 3. Panel::Wrist (4:3 aspect locked, 0.10..=0.24m).
    {
        let mut h = hands();
        let start = h.watch;
        let size = h.watch_size;
        let mut f = frame();
        f.pointer = f.pointer.at([0.06, -0.045, 0.]);
        let edit = Some(Panel::Wrist);
        h.tick(Some(f), edit, false, angle, &wrist_lay, &console_lay);
        f.trigger = true;
        h.tick(Some(f), edit, false, angle, &wrist_lay, &console_lay);
        f.pointer = f.pointer.at([0.10, -0.045, 0.]);
        h.tick(Some(f), edit, false, angle, &wrist_lay, &console_lay);
        approx(
            [h.watch_size.width, h.watch_size.height, 0.],
            [0.18, 0.18 * Size::WRIST_ASPECT, 0.],
        );
        approx(
            start.offset([-size.width / 2., size.height / 2., 0.]).pos(),
            h.watch
                .offset([-h.watch_size.width / 2., h.watch_size.height / 2., 0.])
                .pos(),
        );
        f.trigger = false;
        let p = h
            .tick(Some(f), edit, false, angle, &wrist_lay, &console_lay)
            .placed
            .unwrap();
        let mut cfg = Config::default();
        p.save_to(&mut cfg);
        assert_eq!(Size::configured_for(Panel::Wrist, &cfg), h.watch_size);
    }
}

#[test]
fn interrupted_drag_reverts_and_held_grip_does_not_regrab() {
    let wrist_lay = wrist::Layout::default();
    let console_lay = panel_ui::Layout::new(dashboard::WIDTH, dashboard::HEIGHT);
    let angle = WristAngle::default();
    let mut h = hands();
    let original = h.captions;
    let mut f = frame();
    f.wrist = None;
    let edit = Some(Panel::Captions);
    h.tick(Some(f), edit, false, angle, &wrist_lay, &console_lay);
    f.grip = true;
    h.tick(Some(f), edit, false, angle, &wrist_lay, &console_lay);
    f.pointer = f.pointer.at([0.22, 0., 0.]);
    h.tick(Some(f), edit, false, angle, &wrist_lay, &console_lay);
    assert_ne!(h.captions, original);
    let lost = h.tick(None, edit, false, angle, &wrist_lay, &console_lay);
    assert!(lost.placed.is_none() && lost.cursor.is_none() && lost.beam.is_none());
    assert_eq!(h.captions, original);
    h.tick(Some(f), edit, false, angle, &wrist_lay, &console_lay);
    f.pointer = f.pointer.at([0.31, 0., 0.]);
    h.tick(Some(f), edit, false, angle, &wrist_lay, &console_lay);
    f.grip = false;
    assert!(
        h.tick(Some(f), edit, false, angle, &wrist_lay, &console_lay)
            .placed
            .is_none()
    );
    assert_eq!(h.captions, original);
    f.grip = true;
    h.tick(Some(f), None, false, angle, &wrist_lay, &console_lay);
    f.pointer = f.pointer.at([0.33, 0., 0.]);
    h.tick(Some(f), None, false, angle, &wrist_lay, &console_lay);
    assert_eq!(h.captions, original);
}

#[test]
fn unified_console_syncs_tabs_and_dispatches_sub_sheets_and_handle_only_placement() {
    use panel_ui::Part;
    let mut v = view();
    let mut menu = Menu::default();

    // Shared menu.screen sync across SteamVR Dashboard and In-World Popup.
    menu.press(Command::Open(Screen::Captions), &v, true);
    assert_eq!(menu.screen, Screen::Captions);
    let dash_lay = dashboard::layout(&menu, &v, Lang::Ko, false);
    let popup_lay = dashboard::layout(&menu, &v, Lang::Ko, true);
    let has_cmd = |lay: &panel_ui::Layout, target: &Command| {
        lay.parts
            .iter()
            .any(|p| matches!(p, Part::Surface { command: Some(c), .. } if c == target))
    };
    assert!(has_cmd(&dash_lay, &Command::Original));
    assert!(has_cmd(
        &dash_lay,
        &Command::Open(Screen::CaptionDisplaySettings)
    ));
    assert!(has_cmd(
        &dash_lay,
        &Command::Open(Screen::ChatboxReaderSettings)
    ));
    assert!(has_cmd(&dash_lay, &Command::Open(Screen::ReviewSettings)));
    // Popup includes CloseConsole, Dashboard does not.
    assert!(has_cmd(&popup_lay, &Command::CloseConsole));
    assert!(!has_cmd(&dash_lay, &Command::CloseConsole));

    // Sub-sheet 1: CaptionDisplaySettings (lines 1-6, hold 3-15s, font 18-40px).
    menu.press(Command::Open(Screen::CaptionDisplaySettings), &v, false);
    for (cmd, check) in [
        (Command::CaptionLines(1), 4.),
        (Command::CaptionLines(-1), 3.),
        (Command::CaptionHold(1), 8.),
        (Command::Font(2), 29.),
    ] {
        let Some(Action::CaptionDisplay(change)) = menu.press(cmd.clone(), &v, false) else {
            panic!("expected CaptionDisplay for {cmd:?}")
        };
        change.apply(&mut v.cfg);
        match cmd {
            Command::CaptionLines(_) => assert_eq!(v.cfg.n("/overlay/lines", 0.), check),
            Command::CaptionHold(_) => assert_eq!(v.cfg.n("/overlay/display_sec", 0.), check),
            Command::Font(_) => assert_eq!(v.cfg.n("/overlay/font_size", 0.), check),
            _ => {}
        }
    }

    // Sub-sheet 2: ChatboxReaderSettings (2-option OCR gated in vision mode).
    v.cfg.data["chatbox_reader"]["enabled"] = true.into();
    v.cfg.data["chatbox_reader"]["mode"] = "vision".into();
    menu.press(Command::Open(Screen::ChatboxReaderSettings), &v, false);
    let vision_sheet = dashboard::layout(&menu, &v, Lang::Ko, true);
    assert!(!has_cmd(&vision_sheet, &Command::ChatboxOcrLang("auto")));
    assert!(!has_cmd(
        &vision_sheet,
        &Command::ChatboxOcrLang("configured")
    ));
    v.cfg.data["chatbox_reader"]["mode"] = "yolox_ocr".into();
    let ocr_sheet = dashboard::layout(&menu, &v, Lang::Ko, true);
    assert!(has_cmd(&ocr_sheet, &Command::ChatboxOcrLang("auto")));
    assert!(has_cmd(&ocr_sheet, &Command::ChatboxOcrLang("configured")));

    // Sub-sheet 3: ReviewSettings (Kagi disables LLM auto-send).
    v.cfg.data["outbound"]["chatbox"] = true.into();
    v.cfg.data["review"]["enabled"] = true.into();
    v.cfg.data["review"]["backend"] = "kagi".into();
    menu.press(Command::Open(Screen::ReviewSettings), &v, false);
    let kagi_sheet = dashboard::layout(&menu, &v, Lang::Ko, true);
    assert!(!has_cmd(&kagi_sheet, &Command::ToggleReviewAutoSend));
    assert!(has_cmd(&kagi_sheet, &Command::ReviewBackend("llm")));
    v.cfg.data["review"]["backend"] = "llm".into();
    let llm_sheet = dashboard::layout(&menu, &v, Lang::Ko, true);
    assert!(has_cmd(&llm_sheet, &Command::ToggleReviewAutoSend));

    // Handle-only Placement: 3-panel Edit/Reset + Wrist hand/auto-hide, ZERO coordinate sliders.
    menu.press(Command::Open(Screen::Placement), &v, true);
    let placement_lay = dashboard::layout(&menu, &v, Lang::Ko, false);
    for panel in [Panel::Wrist, Panel::Console, Panel::Captions] {
        assert!(has_cmd(&placement_lay, &Command::Edit(panel)));
        assert!(has_cmd(&placement_lay, &Command::Reset(panel)));
    }
    assert!(has_cmd(&placement_lay, &Command::ToggleWristAutoHide));
    assert!(has_cmd(&placement_lay, &Command::ToggleWristHand));
    for part in &placement_lay.parts {
        if let Part::Label(_, text, ..) = part {
            for banned in ["좌우 X", "상하 Y", "앞뒤 Z", "기울기 Tilt", "회전 Roll"] {
                assert!(
                    !text.contains(banned),
                    "coordinate slider label found: {text}"
                );
            }
        }
    }
    menu.press(Command::Edit(Panel::Console), &v, true);
    assert_eq!(menu.edit, Some(Panel::Console));
    menu.press(Command::Open(Screen::Live), &v, true);
    assert!(menu.edit.is_none());

    // Audio speech filter gating.
    menu.press(Command::Open(Screen::Audio), &v, true);
    v.cfg.data["outbound"]["speech_filter"] = false.into();
    let off = dashboard::layout(&menu, &v, Lang::Ko, false);
    assert!(!has_cmd(&off, &Command::Nemotron(false)));
    v.cfg.data["outbound"]["speech_filter"] = true.into();
    let on = dashboard::layout(&menu, &v, Lang::Ko, false);
    assert!(has_cmd(&on, &Command::Nemotron(false)));
    assert!(has_cmd(&on, &Command::SpeechFilter(false)));
}

#[test]
fn dashboard_pointer_uses_native_pixels_without_a_vertical_offset() {
    let v = view();
    let layout = dashboard::layout(&Menu::default(), &v, Lang::Ko, false);
    let mut pointer = dashboard::Pointer::default();
    let x = 300.;
    for (top_y, expected) in [(110., Some(Command::Lane(0))), (133., None)] {
        let y = dashboard::HEIGHT as f32 - top_y;
        pointer.down(&layout, x, y);
        assert_eq!(pointer.up(&layout, x, y), expected);
    }
    pointer.moved(x, f32::NAN);
    assert_eq!(pointer.focus(&layout), (None, None));
    pointer.clear();
    assert_eq!(pointer.focus(&layout), (None, None));
}

#[test]
fn unified_console_targets_fit_every_screen_sub_sheet_mode_and_language() {
    use panel_ui::Part;
    let mut menu = Menu::default();
    menu.names = (1..=8).map(|n| format!("Microphone {n}")).collect();
    let mut v = view();
    v.outputs = (1..=5).map(|n| format!("Output {n}")).collect();
    v.cfg.data["outbound"]["chatbox"] = true.into();
    v.cfg.data["chatbox_reader"]["enabled"] = true.into();
    v.cfg.data["chatbox_reader"]["mode"] = "yolox_ocr".into();
    v.history.add("outbound", "안녕", "Hello", "");
    v.history.add("inbound", "Hi", "안녕", "1");
    v.history
        .add("inbound", "V睡いくね", "V수면 갈게요", "[Chatbox] Momo");

    for lang in [Lang::Ko, Lang::En, Lang::Ja, Lang::Zh] {
        for popup in [false, true] {
            for screen in [
                Screen::Live,
                Screen::History,
                Screen::Captions,
                Screen::CaptionDisplaySettings,
                Screen::ChatboxReaderSettings,
                Screen::ReviewSettings,
                Screen::Audio,
                Screen::Microphones,
                Screen::Voice { page: 0 },
                Screen::Placement,
                Screen::Engines,
                Screen::Languages {
                    inbound: true,
                    page: 0,
                },
                Screen::Languages {
                    inbound: false,
                    page: 1,
                },
            ] {
                menu.screen = screen;
                let layout = dashboard::layout(&menu, &v, lang, popup);
                for part in &layout.parts {
                    if let Part::Surface {
                        rect: b,
                        stroke,
                        command: Some(cmd),
                        ..
                    } = part
                    {
                        assert!(
                            stroke.is_none(),
                            "zero-outline violated on {screen:?} {cmd:?}"
                        );
                        assert!(
                            b.x >= 0
                                && b.y >= 0
                                && b.x + b.w <= dashboard::WIDTH
                                && b.y + b.h <= dashboard::HEIGHT,
                            "out of bounds {b:?} on {screen:?} {cmd:?}"
                        );
                        assert_eq!(
                            layout.hit(
                                (b.x + b.w / 2) as f32 / dashboard::WIDTH as f32,
                                1. - (b.y + b.h / 2) as f32 / dashboard::HEIGHT as f32
                            ),
                            Some(cmd),
                            "center hit mismatch on {screen:?} {cmd:?}"
                        );
                        let mut pointer = dashboard::Pointer::default();
                        let x = (b.x + b.w / 2) as f32;
                        let y = (dashboard::HEIGHT - b.y - b.h / 2) as f32;
                        pointer.down(&layout, x, y);
                        assert_eq!(pointer.up(&layout, x, y).as_ref(), Some(cmd));
                    }
                    if let Part::Label(_, text, ..) = part {
                        assert!(
                            !text.contains("텍스트 모드 활성"),
                            "banned badge text found: {text}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn every_panel_label_draws_its_han_characters_with_one_font() {
    use crate::theme::Scripts;
    let menu = Menu::default();
    for (lang, target) in [
        (Lang::Zh, "zh-Hans"),
        (Lang::Ja, "ja"),
        (Lang::Ko, "zh-Hans"),
        (Lang::En, "ko"),
    ] {
        let mut cfg = Config::default();
        cfg.data["provider"] = "soniox".into();
        cfg.data["inbound"]["target_language"] = target.into();
        let painter = panel_ui::Renderer::pinned(Scripts::of(&cfg, lang));
        let view = View {
            cfg,
            running: true,
            routes: [None, None],
            outputs: vec![],
            cable: crate::setup::Cable::Ready,
            history: Arc::new(crate::history::TranslationHistory::open(
                std::env::temp_dir().join(format!(
                    "vrclt-han-test-{}-{:?}.sqlite3",
                    std::process::id(),
                    lang as u8
                )),
            )),
            review: None,
        };
        let mut labels = 0;
        for layout in [
            wrist::Layout::build(&menu, &view, lang),
            dashboard::layout(&menu, &view, lang, true),
            dashboard::layout(&menu, &view, lang, false),
        ] {
            for part in &layout.parts {
                if let panel_ui::Part::Label(_, text, _, bold, ..) = part {
                    labels += 1;
                    assert!(painter.han_fonts(text, *bold) <= 1, "{text:?}");
                }
            }
        }
        assert!(labels > 10, "{labels} labels");
    }
    // A Chinese name under another interface, before any Chinese is configured:
    // the bundled font draws all of it.
    let painter = panel_ui::Renderer::pinned(Scripts::default());
    for (text, bold) in [("简体中文", true), ("翻译语音", false), ("你好", true)] {
        assert_eq!(painter.han_fonts(text, bold), 1, "{text}");
    }
    assert_eq!(painter.han_fonts("日本語", true), 1);
}

#[test]
#[ignore = "writes localized release screenshots to VRCLT_PREVIEW_DIR"]
fn export_headset_previews() -> Result<()> {
    use crate::captions::{Row, TextRenderer};
    use image::{ColorType, save_buffer};

    let dir = std::path::PathBuf::from(
        std::env::var_os("VRCLT_PREVIEW_DIR").context("VRCLT_PREVIEW_DIR")?,
    );
    let menu = Menu::default();
    for (locale, lang, words) in [
        (
            "en",
            Lang::En,
            ["Hello! Can you hear me?", "Yes, loud and clear."],
        ),
        (
            "ko",
            Lang::Ko,
            ["안녕하세요. 잘 들리세요?", "네, 잘 들려요."],
        ),
        (
            "ja",
            Lang::Ja,
            ["こんにちは。聞こえますか？", "はい、よく聞こえます。"],
        ),
        ("zh", Lang::Zh, ["你好，听得见吗？", "听得很清楚。"]),
    ] {
        let mut cfg = Config::default();
        cfg.data["provider"] = "soniox".into();
        cfg.data["outbound"]["chatbox"] = true.into();
        cfg.data["inbound"]["target_language"] = locale.into();
        let scripts = crate::theme::Scripts::of(&cfg, lang);
        let renderer = panel_ui::Renderer::pinned(scripts);
        let text = TextRenderer::pinned(scripts, true);
        let history = Arc::new(crate::history::TranslationHistory::open(
            std::env::temp_dir().join(format!(
                "vrclt-preview-{}-{locale}.sqlite3",
                std::process::id()
            )),
        ));
        history.add("inbound", words[0], words[0], "1");
        history.add("outbound", words[1], words[1], "");
        let view = View {
            cfg,
            running: true,
            routes: [None, None],
            outputs: vec![],
            cable: crate::setup::Cable::Ready,
            history,
            review: None,
        };
        let watch = wrist::Layout::build(&menu, &view, lang);
        let popup = dashboard::layout(&menu, &view, lang, true);
        let dash = dashboard::layout(&menu, &view, lang, false);
        let mut placement_menu = Menu::default();
        placement_menu.screen = Screen::Placement;
        placement_menu.edit = Some(Panel::Console);
        let placement = dashboard::layout(&placement_menu, &view, lang, true);
        for (panel, layout, width, height) in [
            ("wrist", &watch, wrist::WIDTH, wrist::HEIGHT),
            (
                "vr-console-popup",
                &popup,
                dashboard::WIDTH,
                dashboard::HEIGHT,
            ),
            (
                "steamvr-dashboard",
                &dash,
                dashboard::WIDTH,
                dashboard::HEIGHT,
            ),
            (
                "vr-placement",
                &placement,
                dashboard::WIDTH,
                dashboard::HEIGHT,
            ),
        ] {
            save_buffer(
                dir.join(format!("native-{panel}-{locale}.png")),
                &renderer.render(layout, None, None),
                width as u32,
                height as u32,
                ColorType::Rgba8,
            )?;
        }
        let rows: Vec<_> = words
            .iter()
            .enumerate()
            .map(|(i, s)| {
                Row::new(
                    &Caption {
                        text: (*s).into(),
                        speaker: (i + 1).to_string(),
                        ..Default::default()
                    },
                    lang,
                    false,
                    false,
                    i == 1,
                )
            })
            .collect();
        let height = 160 * CAPTION_DENSITY;
        let bg = crate::theme::VR_CAPTION;
        let mut image = vec![bg; W * height];
        text.draw(&rows, W, height, 27. * CAPTION_DENSITY as f32, &mut image);
        let mut pixels: Vec<_> = image
            .into_iter()
            .flat_map(|p| caption_rgba(p, bg, bg.to_srgba_unmultiplied()))
            .collect();
        finish_glass_overlay(&mut pixels, W, height, false);
        save_buffer(
            dir.join(format!("native-subtitles-{locale}.png")),
            &pixels,
            W as u32,
            height as u32,
            ColorType::Rgba8,
        )?;
    }
    Ok(())
}

#[test]
#[ignore = "writes captions in scripts outside the bundled fonts to VRCLT_PREVIEW_DIR"]
fn export_world_script_captions() -> Result<()> {
    use crate::captions::{Row, TextRenderer};
    let dir = std::path::PathBuf::from(
        std::env::var_os("VRCLT_PREVIEW_DIR").context("VRCLT_PREVIEW_DIR")?,
    );
    let text = TextRenderer::pinned(Default::default(), true);
    let rows: Vec<_> = [
        ("สวัสดีครับ ยินดีที่ได้รู้จัก", "안녕하세요, 만나서 반갑습니다."),
        ("नमस्ते, आप कैसे हैं?", "안녕하세요, 어떻게 지내세요?"),
        (
            "Xin chào, rất vui được gặp bạn.",
            "안녕하세요, 만나서 반가워요.",
        ),
        (
            "Привет! Γειά σου! مرحبا שלום",
            "러시아어, 그리스어, 아랍어, 히브리어",
        ),
        ("မင်္ဂလာပါ ሰላም বাংলা தமிழ்", "버마어, 암하라어, 벵골어, 타밀어"),
    ]
    .iter()
    .enumerate()
    .map(|(i, (source, text))| {
        let caption = Caption {
            source: (*source).into(),
            text: (*text).into(),
            speaker: (i % 2 + 1).to_string(),
        };
        Row::new(&caption, Lang::Ko, true, false, false)
    })
    .collect();
    let height = 560 * CAPTION_DENSITY;
    let bg = crate::theme::VR_CAPTION;
    let mut image = vec![bg; W * height];
    text.draw(&rows, W, height, 27. * CAPTION_DENSITY as f32, &mut image);
    let pixels: Vec<_> = image
        .into_iter()
        .flat_map(|p| caption_rgba(p, bg, bg.to_srgba_unmultiplied()))
        .collect();
    let file = dir.join("world-scripts.png");
    image::save_buffer(
        file,
        &pixels,
        W as u32,
        height as u32,
        image::ColorType::Rgba8,
    )?;
    Ok(())
}
