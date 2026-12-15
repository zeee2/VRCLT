use super::{
    menu::Command,
    panel_ui::Layout,
    placement::{Panel, Placement, Pose, Resize, Size, WristAngle},
};

#[derive(Clone, Copy)]
pub struct Frame {
    pub head: Pose,
    pub wrist: Option<Pose>,
    pub pointer: Pose,
    pub trigger: bool,
    pub grip: bool,
    pub stick: [f32; 2],
}
#[derive(Default)]
pub struct Feedback {
    pub click: Option<Command>,
    pub wrist_uv: Option<(f32, f32)>,
    pub console_uv: Option<(f32, f32)>,
    pub placed: Option<Placement>,
    pub beam: Option<(Pose, f32)>,
    pub cursor: Option<Pose>,
}
#[derive(Clone, Copy)]
enum Drag {
    Move { original: Placement, offset: Pose },
    Resize { original: Placement, resize: Resize },
}
impl Drag {
    fn original(self) -> Placement {
        match self {
            Self::Move { original, .. } | Self::Resize { original, .. } => original,
        }
    }
}
pub struct Hands {
    pub watch: Pose,
    pub watch_size: Size,
    pub console: Pose,
    pub console_size: Size,
    pub captions: Pose,
    pub size: Size,
    pub engaged: bool,
    drag: Option<Drag>,
    pressed: Option<(Panel, Command)>,
    trigger: bool,
    grip: bool,
}
impl Hands {
    pub fn new(
        watch: Pose,
        watch_size: Size,
        console: Pose,
        console_size: Size,
        captions: Pose,
        size: Size,
    ) -> Self {
        Self {
            watch,
            watch_size,
            console,
            console_size,
            captions,
            size,
            engaged: false,
            drag: None,
            pressed: None,
            trigger: true,
            grip: true,
        }
    }
    fn placement(&self, panel: Panel) -> Placement {
        match panel {
            Panel::Wrist => Placement {
                panel,
                pose: self.watch,
                size: Some(self.watch_size),
            },
            Panel::Console => Placement {
                panel,
                pose: self.console,
                size: Some(self.console_size),
            },
            Panel::Captions => Placement {
                panel,
                pose: self.captions,
                size: Some(self.size),
            },
        }
    }
    pub fn apply(&mut self, p: Placement) {
        match p.panel {
            Panel::Wrist => {
                self.watch = p.pose;
                if let Some(s) = p.size {
                    self.watch_size = Size::for_panel(Panel::Wrist, s.width, s.height);
                }
            }
            Panel::Console => {
                self.console = p.pose;
                if let Some(s) = p.size {
                    self.console_size = Size::for_panel(Panel::Console, s.width, s.height);
                }
            }
            Panel::Captions => {
                self.captions = p.pose;
                if let Some(s) = p.size {
                    self.size = Size::for_panel(Panel::Captions, s.width, s.height);
                }
            }
        }
    }
    pub fn cancel(&mut self) {
        if let Some(d) = self.drag.take() {
            self.apply(d.original());
        }
        self.pressed = None;
        self.trigger = true;
        self.grip = true;
        self.engaged = false;
    }
    pub fn pressed_for(&self, panel: Panel) -> Option<&Command> {
        self.pressed
            .as_ref()
            .and_then(|(p, cmd)| (*p == panel).then_some(cmd))
    }
    pub fn dragging(&self) -> Option<Panel> {
        self.drag.map(|d| d.original().panel)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn tick(
        &mut self,
        input: Option<Frame>,
        edit: Option<Panel>,
        console_open: bool,
        wrist_angle: WristAngle,
        wrist_layout: &Layout,
        console_layout: &Layout,
    ) -> Feedback {
        let mut out = Feedback::default();
        let Some(frame) = input else {
            self.cancel();
            return out;
        };
        let wrist = frame.wrist.map(|w| w.compose(self.watch));
        if let Some(d) = self.drag {
            if edit != Some(d.original().panel)
                || (d.original().panel == Panel::Wrist && wrist.is_none())
            {
                self.cancel();
            }
        }
        let was_engaged = self.engaged;
        let force_wrist = edit == Some(Panel::Wrist)
            || self
                .drag
                .is_some_and(|d| d.original().panel == Panel::Wrist);
        self.engaged = wrist
            .is_some_and(|w| force_wrist || frame.head.wrist_visible(w, self.engaged, wrist_angle));
        let console_visible = console_open || edit == Some(Panel::Console);
        let caption_edit = edit == Some(Panel::Captions);

        let watch_margin = if edit == Some(Panel::Wrist) {
            0.015
        } else {
            0.
        };
        let watch_hit = wrist
            .filter(|_| self.engaged)
            .and_then(|w| w.hit_dist(frame.pointer, 1.4))
            .filter(|&(p, _)| self.watch_size.contains(p, watch_margin));

        let console_world = frame.head.compose(self.console);
        let console_margin = if edit == Some(Panel::Console) {
            0.03
        } else {
            0.
        };
        let console_hit = console_visible
            .then(|| console_world.hit_dist(frame.pointer, 2.5))
            .flatten()
            .filter(|&(p, _)| self.console_size.contains(p, console_margin));

        let captions_world = frame.head.compose(self.captions);
        let caption_hit = caption_edit
            .then(|| captions_world.hit_dist(frame.pointer, 2.5))
            .flatten()
            .filter(|&(p, _)| self.size.contains(p, 0.04));

        // Pick closest ray intersection across active surfaces.
        let mut target: Option<(Panel, Pose, [f32; 2], f32)> = None;
        let mut consider = |panel: Panel, world: Pose, hit: Option<([f32; 2], f32)>| {
            if let Some((xy, dist)) = hit {
                if target.is_none_or(|(_, _, _, best)| dist < best) {
                    target = Some((panel, world, xy, dist));
                }
            }
        };
        if let Some(w) = wrist {
            consider(Panel::Wrist, w, watch_hit);
        }
        consider(Panel::Console, console_world, console_hit);
        consider(Panel::Captions, captions_world, caption_hit);

        if let Some((_, base, [x, y], _)) = target {
            out.cursor = Some(base.offset([x, y, 0.004]));
        }
        if self.engaged || console_visible || caption_edit {
            let length = out
                .cursor
                .map(|p| distance(frame.pointer.pos(), p.pos()))
                .unwrap_or(if console_visible || caption_edit {
                    1.2
                } else {
                    0.512
                })
                .clamp(0.03, 2.5);
            out.beam = Some((beam_pose(frame.pointer, frame.head, length), length));
        }

        let wrist_uv = target
            .filter(|(p, _, xy, _)| *p == Panel::Wrist && self.watch_size.contains(*xy, 0.))
            .map(|(_, _, [x, y], _)| {
                (
                    0.5 + x / self.watch_size.width,
                    0.5 + y / self.watch_size.height,
                )
            });
        let console_uv = target
            .filter(|(p, _, xy, _)| *p == Panel::Console && self.console_size.contains(*xy, 0.))
            .map(|(_, _, [x, y], _)| {
                (
                    0.5 + x / self.console_size.width,
                    0.5 + y / self.console_size.height,
                )
            });
        let hit_cmd = wrist_uv
            .and_then(|(u, v)| wrist_layout.hit(u, v).map(|c| (Panel::Wrist, c)))
            .or_else(|| {
                console_uv.and_then(|(u, v)| console_layout.hit(u, v).map(|c| (Panel::Console, c)))
            });

        let fresh_trigger = frame.trigger && !self.trigger;
        let fresh_grip = frame.grip && !self.grip;
        if self.drag.is_none() {
            if let Some((panel, world, xy, _)) = target.filter(|(p, _, _, _)| Some(*p) == edit) {
                let original = self.placement(panel);
                let panel_size = original.size.unwrap();
                if fresh_trigger {
                    self.drag = panel_size.corner_for(panel, xy).map(|side| Drag::Resize {
                        original,
                        resize: Resize::new(panel, original.pose, panel_size, side, xy),
                    });
                }
                if self.drag.is_none() && fresh_grip {
                    self.drag = Some(Drag::Move {
                        original,
                        offset: frame.pointer.inverse().compose(world),
                    });
                }
            }
        }
        match self.drag {
            Some(d) => {
                self.pressed = None;
                let original = d.original();
                let anchor = if original.panel == Panel::Wrist {
                    frame.wrist.unwrap()
                } else {
                    frame.head
                };
                let held = match d {
                    Drag::Move { offset, .. } if frame.grip => {
                        self.apply(Placement {
                            pose: anchor.inverse().compose(frame.pointer).compose(offset),
                            ..original
                        });
                        true
                    }
                    Drag::Resize { resize, .. } if frame.trigger => {
                        if let Some((pose, size)) =
                            resize.update(anchor.inverse().compose(frame.pointer))
                        {
                            self.apply(Placement {
                                panel: original.panel,
                                pose,
                                size: Some(size),
                            });
                        }
                        true
                    }
                    _ => false,
                };
                if !held {
                    out.placed = Some(self.placement(original.panel));
                    self.drag = None;
                }
            }
            None => {
                out.wrist_uv = wrist_uv;
                out.console_uv = console_uv;
                if !self.engaged && matches!(self.pressed, Some((Panel::Wrist, _))) {
                    self.pressed = None;
                }
                if !console_visible && matches!(self.pressed, Some((Panel::Console, _))) {
                    self.pressed = None;
                }
                if fresh_trigger {
                    if let Some((panel, cmd)) = hit_cmd {
                        if panel != Panel::Wrist || was_engaged {
                            self.pressed = Some((panel, cmd.clone()));
                        }
                    }
                }
                if !frame.trigger && self.trigger {
                    out.click = self
                        .pressed
                        .take()
                        .and_then(|(panel, cmd)| (hit_cmd == Some((panel, &cmd))).then_some(cmd));
                }
            }
        }
        self.trigger = frame.trigger;
        self.grip = frame.grip;
        out
    }
}
fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
// Face the beam's narrow strip toward the viewer even if the controller rolls.
fn beam_pose(pointer: Pose, head: Pose, length: f32) -> Pose {
    let center = pointer.offset([0., 0., -length / 2.]).pos();
    let y = pointer.0.map(|r| r[2]);
    let side = cross(y, std::array::from_fn(|i| head.0[i][3] - center[i]));
    let norm = distance(side, [0.; 3]);
    let x = if norm > 1e-5 {
        side.map(|v| v / norm)
    } else {
        pointer.0.map(|r| r[0])
    };
    let z = cross(x, y);
    Pose(std::array::from_fn(|r| [x[r], y[r], z[r], center[r]]))
}
