use crate::config::Config;
use std::array::from_fn;

/// Wrist-angle & gaze-cone auto-hide thresholds (degrees, with hysteresis).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WristAngle {
    pub auto_hide: bool,
    pub show_deg: f32,
    pub hide_deg: f32,
    pub gaze_deg: f32,
}
impl Default for WristAngle {
    fn default() -> Self {
        Self {
            auto_hide: true,
            show_deg: 40.,
            hide_deg: 55.,
            gaze_deg: 28.,
        }
    }
}
impl WristAngle {
    pub fn configured(cfg: &Config) -> Self {
        Self {
            auto_hide: cfg.wrist_auto_hide(),
            show_deg: cfg.wrist_show_angle_deg(),
            hide_deg: cfg.wrist_hide_angle_deg(),
            gaze_deg: cfg.wrist_gaze_angle_deg(),
        }
    }
}

/// OpenVR row-major rigid transform, in metres relative to its parent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose(pub [[f32; 4]; 3]);

impl Pose {
    pub const IDENTITY: Self = Self([[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]]);

    pub fn at(mut self, xyz: [f32; 3]) -> Self {
        for (row, x) in self.0.iter_mut().zip(xyz) {
            row[3] = x;
        }
        self
    }
    pub fn pos(self) -> [f32; 3] {
        self.0.map(|r| r[3])
    }
    /// Local +Z surface normal of this overlay transform in parent/world space.
    pub fn col2(self) -> [f32; 3] {
        self.0.map(|r| r[2])
    }
    pub fn pitch(deg: f32) -> Self {
        let (s, c) = deg.to_radians().sin_cos();
        Self([[1., 0., 0., 0.], [0., c, -s, 0.], [0., s, c, 0.]])
    }
    pub fn compose(self, child: Self) -> Self {
        Self(from_fn(|r| {
            from_fn(|c| {
                let base = if c == 3 { self.0[r][3] } else { 0. };
                base + (0..3).map(|i| self.0[r][i] * child.0[i][c]).sum::<f32>()
            })
        }))
    }
    pub fn inverse(self) -> Self {
        Self(from_fn(|r| {
            from_fn(|c| {
                if c == 3 {
                    -(0..3).map(|i| self.0[i][r] * self.0[i][3]).sum::<f32>()
                } else {
                    self.0[c][r]
                }
            })
        }))
    }
    pub fn offset(self, xyz: [f32; 3]) -> Self {
        self.compose(Self::IDENTITY.at(xyz))
    }

    /// Angle (in degrees) between the panel's +Z face normal and the vector from panel to head.
    pub fn wrist_angle_deg(self, panel_world: Self) -> Option<f32> {
        let hp = self.pos();
        let pp = panel_world.pos();
        let to_head = [hp[0] - pp[0], hp[1] - pp[1], hp[2] - pp[2]];
        let dist =
            (to_head[0] * to_head[0] + to_head[1] * to_head[1] + to_head[2] * to_head[2]).sqrt();
        if dist <= 1e-4 {
            return None;
        }
        let n = panel_world.col2();
        let n_len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if n_len <= 1e-4 {
            return None;
        }
        let dot = ((n[0] * to_head[0] + n[1] * to_head[1] + n[2] * to_head[2]) / (dist * n_len))
            .clamp(-1., 1.);
        Some(dot.acos().to_degrees())
    }

    /// True wrist-angle + gaze-cone + distance visibility with hysteresis.
    /// Show thresholds: wrist <= 40°, gaze <= 28°, distance < 0.85 m.
    /// Hide thresholds: wrist > 55°, gaze > 42°, distance >= 1.15 m.
    pub fn wrist_visible(self, panel_world: Self, engaged: bool, cfg: WristAngle) -> bool {
        if !cfg.auto_hide {
            return true;
        }
        let [x, y, z] = self.inverse().compose(panel_world).pos();
        let distance = (x * x + y * y + z * z).sqrt();
        let dist_limit = if engaged { 1.15 } else { 0.85 };
        if distance <= 1e-4 || distance >= dist_limit {
            return false;
        }
        let Some(wrist_deg) = self.wrist_angle_deg(panel_world) else {
            return false;
        };
        let wrist_limit = if engaged {
            cfg.hide_deg.max(cfg.show_deg)
        } else {
            cfg.show_deg
        };
        if wrist_deg > wrist_limit {
            return false;
        }
        let gaze_deg = (-z / distance).clamp(-1., 1.).acos().to_degrees();
        let gaze_limit = if engaged {
            (cfg.gaze_deg + 14.).min(80.)
        } else {
            cfg.gaze_deg
        };
        gaze_deg <= gaze_limit
    }

    #[cfg(test)]
    #[allow(dead_code)]
    pub fn looking_at(self, center: Self, engaged: bool) -> bool {
        self.wrist_visible(center, engaged, WristAngle::default())
    }

    /// Intersect the controller's -Z ray with this panel's (unbounded) XY plane,
    /// returning local `(x, y)` hit coordinates and ray distance `t`.
    pub fn hit_dist(self, pointer: Self, limit: f32) -> Option<([f32; 2], f32)> {
        let local = self.inverse().compose(pointer);
        let [x, y, z] = local.pos();
        let dz = local.0[2][2];
        if dz.abs() < 1e-5 {
            return None;
        }
        let t = z / dz;
        (0. ..=limit)
            .contains(&t)
            .then(|| ([x - t * local.0[0][2], y - t * local.0[1][2]], t))
    }

    // Intersect the controller's -Z ray with this panel's (unbounded) XY plane.
    pub fn hit(self, pointer: Self, limit: f32) -> Option<[f32; 2]> {
        self.hit_dist(pointer, limit).map(|(xy, _)| xy)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Wrist,
    Console,
    Captions,
}
impl Panel {
    pub fn section(self) -> &'static str {
        match self {
            Self::Wrist => "wrist_ui",
            Self::Console => "vr_console",
            Self::Captions => "overlay",
        }
    }
    pub fn configured(self, cfg: &Config) -> Pose {
        let section = self.section();
        let read = |v: &serde_json::Value| {
            let rows = v.as_array()?.get(..3)?;
            let row = |i: usize| serde_json::from_value::<[f32; 4]>(rows[i].clone()).ok();
            Some([row(0)?, row(1)?, row(2)?])
                .filter(|m| m.iter().flatten().all(|n| n.is_finite()))
                .map(Pose)
        };
        if let Some(pose) = read(&cfg.data[section]["transform"]) {
            return pose;
        }
        let filename = match self {
            Self::Wrist => Some("wrist_transform.json"),
            Self::Captions => Some("subtitle_transform.json"),
            Self::Console => None,
        };
        if let Some(pose) = filename
            .and_then(|name| std::fs::read(Config::path().with_file_name(name)).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .and_then(|v| read(&v))
        {
            return pose;
        }
        self.fallback(cfg)
    }
    pub fn fallback(self, cfg: &Config) -> Pose {
        match self {
            Self::Captions => Pose::pitch(cfg.n("/overlay/tilt_deg", -15.) as f32).at([
                0.,
                -cfg.n("/overlay/below_m", 0.35) as f32,
                -cfg.n("/overlay/distance_m", 1.2) as f32,
            ]),
            Self::Console => Pose::pitch(cfg.n("/vr_console/tilt_deg", -6.) as f32).at([
                0.,
                -cfg.n("/vr_console/below_m", 0.05) as f32,
                -cfg.n("/vr_console/distance_m", 0.85) as f32,
            ]),
            Self::Wrist => {
                let (s, c) = (cfg.n("/wrist_ui/roll_deg", 0.) as f32)
                    .to_radians()
                    .sin_cos();
                let roll = Pose([[c, -s, 0., 0.], [s, c, 0., 0.], [0., 0., 1., 0.]]);
                let offset = serde_json::from_value(cfg.data[self.section()]["offset"].clone())
                    .unwrap_or([0., 0.02, 0.12]);
                Pose::pitch(cfg.n("/wrist_ui/tilt_deg", 0.) as f32 - 90.)
                    .compose(roll)
                    .at(offset)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}
impl Size {
    pub const WRIST_ASPECT: f32 = super::wrist::HEIGHT as f32 / super::wrist::WIDTH as f32;
    pub const CONSOLE_ASPECT: f32 =
        super::dashboard::HEIGHT as f32 / super::dashboard::WIDTH as f32;

    pub fn new(width: f32, height: f32) -> Self {
        Self {
            width: width.clamp(0.45, 1.6),
            height: height.clamp(0.10, 0.60),
        }
    }
    pub fn for_panel(panel: Panel, width: f32, height: f32) -> Self {
        match panel {
            Panel::Captions => Self::new(width, height),
            Panel::Console => {
                let w = width.clamp(0.45, 0.90);
                Self {
                    width: w,
                    height: w * Self::CONSOLE_ASPECT,
                }
            }
            Panel::Wrist => {
                let w = width.clamp(0.10, 0.24);
                Self {
                    width: w,
                    height: w * Self::WRIST_ASPECT,
                }
            }
        }
    }
    pub fn configured(cfg: &Config) -> Self {
        Self::new(
            cfg.n("/overlay/width_m", 0.6) as f32,
            cfg.n("/overlay/height_m", 0.225) as f32,
        )
    }
    pub fn configured_for(panel: Panel, cfg: &Config) -> Self {
        match panel {
            Panel::Captions => Self::configured(cfg),
            Panel::Console => Self::for_panel(
                Panel::Console,
                cfg.n("/vr_console/width_m", 0.64) as f32,
                0.,
            ),
            Panel::Wrist => {
                Self::for_panel(Panel::Wrist, cfg.n("/wrist_ui/width_m", 0.14) as f32, 0.)
            }
        }
    }
    pub fn contains(self, [x, y]: [f32; 2], margin: f32) -> bool {
        x.abs() <= self.width / 2. + margin && y.abs() <= self.height / 2. + margin
    }
    pub fn corner(self, [x, y]: [f32; 2]) -> Option<f32> {
        if self.contains([x, y], 0.04)
            && y <= -self.height / 2. + (self.height * 0.275).max(0.055)
            && x.abs() >= self.width / 2. - (self.width * 0.125).max(0.12)
        {
            Some(x.signum())
        } else {
            None
        }
    }
    pub fn corner_for(self, panel: Panel, [x, y]: [f32; 2]) -> Option<f32> {
        match panel {
            Panel::Captions => self.corner([x, y]),
            Panel::Console => {
                if self.contains([x, y], 0.03)
                    && y <= -self.height / 2. + (self.height * 0.24).max(0.05)
                    && x.abs() >= self.width / 2. - (self.width * 0.18).max(0.08)
                {
                    Some(x.signum())
                } else {
                    None
                }
            }
            Panel::Wrist => {
                if self.contains([x, y], 0.015)
                    && y <= -self.height / 2. + (self.height * 0.28).max(0.022)
                    && x.abs() >= self.width / 2. - (self.width * 0.26).max(0.028)
                {
                    Some(x.signum())
                } else {
                    None
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Placement {
    pub panel: Panel,
    pub pose: Pose,
    pub size: Option<Size>,
}
impl Placement {
    pub fn save_to(self, cfg: &mut Config) {
        let section = &mut cfg.data[self.panel.section()];
        section["transform"] = serde_json::json!(self.pose.0);
        if let Some(size) = self.size {
            section["width_m"] = size.width.into();
            if self.panel != Panel::Wrist {
                section["height_m"] = size.height.into();
            }
        }
    }
}

#[derive(Clone, Copy)]
pub struct Resize {
    panel: Panel,
    base: Pose,
    size: Size,
    side: f32,
    start: [f32; 2],
}
impl Resize {
    pub fn new(panel: Panel, base: Pose, size: Size, side: f32, start: [f32; 2]) -> Self {
        Self {
            panel,
            base,
            size,
            side,
            start,
        }
    }
    pub fn update(self, pointer_in_anchor: Pose) -> Option<(Pose, Size)> {
        let limit = if self.panel == Panel::Wrist { 1.4 } else { 2.5 };
        let [x, y] = self.base.hit(pointer_in_anchor, limit)?;
        let size = match self.panel {
            Panel::Captions => Size::new(
                self.size.width + self.side * (x - self.start[0]),
                self.size.height - (y - self.start[1]),
            ),
            Panel::Console | Panel::Wrist => {
                let dw = self.side * (x - self.start[0]);
                let dh = -(y - self.start[1]);
                let rx = (self.size.width + dw) / self.size.width;
                let ry = (self.size.height + dh) / self.size.height;
                let scale = if (rx - 1.).abs() >= (ry - 1.).abs() {
                    rx
                } else {
                    ry
                };
                Size::for_panel(self.panel, self.size.width * scale, 0.)
            }
        };
        let pose = self.base.offset([
            self.side * (size.width - self.size.width) / 2.,
            -(size.height - self.size.height) / 2.,
            0.,
        ]);
        Some((pose, size))
    }
}
