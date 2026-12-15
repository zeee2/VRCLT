use super::*;
use crate::update::Status;

impl Studio {
    pub(super) fn update_dialog(&mut self, ctx: &Context) {
        if !self.updates_open {
            return;
        }
        let l = self.lang;
        let mut open = true;
        Window::new(l.t("업데이트", "Updates", "アップデート", "更新"))
            .id(Id::new("vrclt-updates"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(400.)
            .show(ctx, |ui| {
                group_card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(bold(concat!("VRCLT ", env!("CARGO_PKG_VERSION")), 19.));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if matches!(self.updates.status, Status::Current) {
                                badge(
                                    ui,
                                    l.t("최신 버전", "Up to date", "最新", "最新"),
                                    Color32::from_rgba_unmultiplied(48, 209, 88, 36),
                                    GREEN,
                                );
                            }
                        });
                    });
                    ui.add_space(4.);
                    let mut auto = self.cfg.b("/ui/auto_update");
                    let auto_label = l.t("자동 업데이트", "Automatic updates", "自動更新", "自动更新");
                    let mut toggled = false;
                    setting_row(ui, auto_label, |ui| {
                        toggled = switch(ui, auto, BLUE, auto_label).clicked();
                    });
                    if toggled {
                        auto = !auto;
                        let mut cfg = self.cfg.clone();
                        cfg.data["ui"]["auto_update"] = auto.into();
                        if self.save(cfg) {
                            self.draft.data["ui"]["auto_update"] = auto.into();
                            if !auto {
                                self.updates.cancel();
                            }
                        }
                    }
                    ui.add_space(4.);
                    hint(
                        ui,
                        l.t(
                            "새 버전을 미리 내려받고 VRCLT를 종료할 때 설치합니다. 트레이에 두는 동안에는 통역을 계속합니다.",
                            "Downloads new versions and installs them when you quit VRCLT. Translation continues in the system tray.",
                            "新しいバージョンをダウンロードし、VRCLT の終了時にインストールします。トレイでは通訳を続けます。",
                            "提前下载新版本，在退出 VRCLT 时安装。最小化到托盘时翻译会继续。",
                        ),
                    );
                });
                ui.add_space(8.);
                match &self.updates.status {
                    Status::Idle => (),
                    Status::Checking => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            hint(
                                ui,
                                l.t(
                                    "새 버전 확인 중…",
                                    "Checking for updates…",
                                    "更新を確認中…",
                                    "正在检查更新…",
                                ),
                            );
                        });
                    }
                    Status::Current => {
                        hint(
                            ui,
                            l.t(
                                "최신 버전입니다.",
                                "You're up to date.",
                                "最新バージョンです。",
                                "已是最新版本。",
                            ),
                        );
                    }
                    Status::Downloading(percent) => {
                        let label = l.t(
                            "업데이트 준비 중",
                            "Preparing update",
                            "更新を準備中",
                            "正在准备更新",
                        );
                        ui.add(
                            ProgressBar::new(*percent as f32 / 100.)
                                .corner_radius(6)
                                .text(format!("{label}  {percent}%")),
                        );
                    }
                    Status::Ready(version, _) => {
                        ui.label(bold(
                            &format!(
                                "v{version}  {}",
                                l.t(
                                    "설치 준비 완료",
                                    "ready to install",
                                    "インストールできます",
                                    "可安装",
                                )
                            ),
                            15.,
                        ));
                        let label = if self.running {
                            l.t(
                                "통역을 종료하고 지금 재시작",
                                "End session and restart now",
                                "通訳を終了して今すぐ再起動",
                                "结束翻译并立即重启",
                            )
                        } else {
                            l.t(
                                "지금 설치하고 재시작",
                                "Install and restart now",
                                "今すぐ更新して再起動",
                                "立即安装并重启",
                            )
                        };
                        if primary(ui, label).clicked() && self.updates.install(true) {
                            self.exiting = true;
                            ctx.send_viewport_cmd(ViewportCommand::Close);
                        }
                    }
                    Status::Error(error) => {
                        ui.colored_label(
                            RED,
                            l.t(
                                "업데이트를 완료하지 못했습니다.",
                                "Couldn't complete the update.",
                                "更新を完了できませんでした。",
                                "未能完成更新。",
                            ),
                        );
                        hint(ui, error);
                        ui.hyperlink_to(
                            l.t(
                                "공식 다운로드",
                                "Official download",
                                "公式ダウンロード",
                                "官方下载",
                            ),
                            "https://github.com/VRCLT/VRCLT/releases/latest",
                        );
                    }
                }
                if matches!(
                    self.updates.status,
                    Status::Idle | Status::Current | Status::Error(_)
                ) {
                    ui.add_space(6.);
                    if primary(
                        ui,
                        l.t(
                            "업데이트 확인 및 다운로드",
                            "Check and download",
                            "更新を確認してダウンロード",
                            "检查并下载更新",
                        ),
                    )
                    .clicked()
                    {
                        self.updates.check(ctx);
                    }
                }
            });
        self.updates_open = open;
    }
}
