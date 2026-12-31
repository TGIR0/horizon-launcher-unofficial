//! Offline profile setup and local Prism Launcher folder dialog for Horizon Launcher (Unofficial).

use super::*;
use horizon_launcher::offline::{self, LocalSource};
use std::path::{Path, PathBuf};

pub(crate) struct OfflineDialog {
    pub(crate) name_input: line_edit::LineEdit,
    pub(crate) name_focus: FocusHandle,
    pub(crate) error: Option<String>,
    cached_source_key: Option<PathBuf>,
    pub(crate) cached_source: Option<LocalSource>,
    pub(crate) cached_java_ok: Option<bool>,
    cached_java_major: i64,
    cached_mc_version: Option<String>,
    cached_version_ok: Option<bool>,
    needs_probe: bool,
    probe_gen: u64,
}

impl OfflineDialog {
    pub(crate) fn new(cx: &mut Context<Launcher>) -> Self {
        Self {
            name_input: line_edit::LineEdit::new(String::new(), 16, 24),
            name_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            error: None,
            cached_source_key: None,
            cached_source: None,
            cached_java_ok: None,
            cached_java_major: 25,
            cached_mc_version: None,
            cached_version_ok: None,
            needs_probe: false,
            probe_gen: 0,
        }
    }

    pub(crate) fn source_for(&mut self, configured: Option<&Path>) -> Option<&LocalSource> {
        let key = configured.map(Path::to_path_buf);
        if self.cached_source_key != key {
            self.cached_source_key = key.clone();
            self.cached_source = key.as_deref().and_then(offline::classify_local_source);
        }
        self.cached_source.as_ref()
    }
}

impl Launcher {
    fn selected_java_major(&self) -> i64 {
        self.selected()
            .map(|tag| offline::java_major_for(&backend::version_dir(tag)))
            .unwrap_or(25)
    }

    fn selected_mc_version(&self) -> Option<String> {
        self.selected()
            .and_then(|tag| offline::minecraft_version_for(&backend::version_dir(tag)))
    }

    pub(crate) fn open_offline_dialog(&mut self) {
        self.offline_dialog.error = None;
        self.offline_dialog.cached_java_major = self.selected_java_major();
        self.offline_dialog.cached_mc_version = self.selected_mc_version();
        self.offline_dialog.cached_java_ok = None;
        self.offline_dialog.cached_version_ok = None;
        self.offline_dialog.needs_probe = true;
        self.owner_screen_open = true;
    }

    pub(crate) fn on_local_folder_updated(&mut self, cx: &mut Context<Self>) {
        self.offline_dialog.cached_source_key = None;
        self.offline_dialog.cached_source = None;
        self.offline_dialog.cached_version_ok = None;
        self.start_local_probe(cx);
    }

    fn start_local_probe(&mut self, cx: &mut Context<Self>) {
        let configured = self.settings.minecraft_dir.clone();
        let major = self.selected_java_major();
        let mc_version = self.selected_mc_version();
        self.offline_dialog.cached_java_major = major;
        self.offline_dialog.cached_mc_version = mc_version.clone();
        self.offline_dialog.cached_java_ok = None;
        self.offline_dialog.cached_version_ok = None;
        self.offline_dialog.needs_probe = false;
        self.offline_dialog.probe_gen = self.offline_dialog.probe_gen.wrapping_add(1);
        let gen = self.offline_dialog.probe_gen;
        let configured_for_key = configured.clone();

        let task = cx.background_executor().spawn(async move {
            let source = offline::auto_detect_sources(configured.as_deref())
                .into_iter()
                .next();
            let version_ok = match (&source, &mc_version) {
                (Some(src), Some(ver)) => Some(offline::has_minecraft_version(src, ver)),
                _ => None,
            };
            let mut search = Vec::new();
            if let Some(src) = &source {
                search.push(src.path.clone());
            }
            if let Some(dir) = configured {
                search.push(dir);
            }
            let has_java = offline::collect_local_java_homes(&search)
                .into_iter()
                .any(|home| {
                    horizon_launcher::java::release_version(&home)
                        .is_some_and(|(_, m)| i64::from(m) == major)
                });
            (source, has_java, version_ok)
        });

        cx.spawn(async move |this, cx| {
            let (source, has_java, version_ok) = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.offline_dialog.probe_gen != gen {
                    return;
                }
                this.offline_dialog.cached_source_key = configured_for_key;
                this.offline_dialog.cached_source = source;
                this.offline_dialog.cached_java_ok = Some(has_java);
                this.offline_dialog.cached_version_ok = version_ok;
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn submit_offline_profile(&mut self) {
        let typed = self.offline_dialog.name_input.text().to_owned();
        match offline::add_profile(&typed) {
            Ok(account) => {
                self.offline_dialog.error = None;
                self.offline_dialog.name_input.set(String::new());
                self.accounts = Accounts::load();
                self.auth_status
                    .insert(account.uuid.clone(), offline::offline_status());
                self.load_profile_heads();
                self.owner = Some(true);
                self.owner_screen_open = false;
                self.client_error = None;
                if !self.settings.owner_notice_seen {
                    self.settings.owner_notice_seen = true;
                    self.save_settings();
                }
            }
            Err(err) => {
                self.offline_dialog.error = Some(err);
            }
        }
    }

    pub(crate) fn owner_escape(&mut self) -> bool {
        if self.owner_screen_open || self.asking_owner() {
            self.close_owner_screen();
            true
        } else {
            false
        }
    }

    fn offline_name_field(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme;
        let glass = crate::glass_ui::on();
        let focused = self.offline_dialog.name_focus.is_focused(window);
        let focus = self.offline_dialog.name_focus.clone();
        let to_focus = focus.clone();
        let (box_bg, border_col, text_col): (Hsla, Hsla, Hsla) = (
            if glass {
                crate::glass_ui::white(0.06)
            } else {
                gpui::rgb(t.night.card).into()
            },
            if focused {
                gpui::rgb(t.night.accent_hi).into()
            } else if glass {
                crate::glass_ui::white(0.16)
            } else {
                gpui::rgb(t.night.stroke).into()
            },
            if glass {
                crate::glass_ui::white(horizon_theme::glass::ink::FULL)
            } else {
                gpui::rgb(t.night.ink).into()
            },
        );
        let el = div()
            .id("offline-username-input")
            .track_focus(&focus)
            .flex()
            .items_center()
            .h(px(40.))
            .px(px(12.))
            .rounded(px(8.))
            .border_1()
            .border_color(border_col)
            .bg(box_bg)
            .font_family(theme::MONO)
            .text_size(px(14.))
            .text_color(text_col)
            .cursor_text()
            .child(line_edit::content(
                &self.offline_dialog.name_input,
                &t,
                focused,
                false,
                false,
                "Player name (e.g. Steve)",
            ))
            .on_click(cx.listener(move |_, _: &ClickEvent, window, cx| {
                window.focus(&to_focus, cx);
                cx.notify();
            }))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                match line_edit::handle(&mut this.offline_dialog.name_input, ev, cx) {
                    line_edit::Key::Pass => return,
                    line_edit::Key::Escape => {
                        window.blur(cx);
                        this.close_owner_screen();
                    }
                    line_edit::Key::Enter => {
                        this.submit_offline_profile();
                    }
                    line_edit::Key::Edited => {
                        this.offline_dialog.error = None;
                    }
                    _ => {}
                }
                cx.stop_propagation();
                cx.notify();
            }));
        line_edit::mouse(el, cx, |this| &mut this.offline_dialog.name_input)
    }

    pub(crate) fn offline_profile_screen(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        if self.offline_dialog.needs_probe {
            self.start_local_probe(cx);
        }
        let t = self.theme;
        let glass = crate::glass_ui::on();
        let (text_col, muted_col, body_col, warn_col, err_col): (Hsla, Hsla, Hsla, Hsla, Hsla) =
            if glass {
            (
                crate::glass_ui::white(horizon_theme::glass::ink::FULL),
                crate::glass_ui::white(horizon_theme::glass::ink::QUIET),
                crate::glass_ui::white(horizon_theme::glass::ink::BODY),
                gpui::rgb(0xe8b95b).into(),
                gpui::rgb(0xf07a68).into(),
            )
        } else {
            (
                gpui::rgb(t.night.ink).into(),
                gpui::rgb(t.night.muted).into(),
                gpui::rgb(t.night.ink).into(),
                gpui::rgb(0xe8b95b).into(),
                gpui::rgb(0xf07a68).into(),
            )
        };

        let status_line = if let Some(err) = self.offline_dialog.error.clone() {
            div().text_size(px(13.)).text_color(err_col).child(err)
        } else {
            let typed = self.offline_dialog.name_input.text();
            if typed.trim().is_empty() {
                div()
                    .text_size(px(13.))
                    .text_color(muted_col)
                    .child(tr("3 to 16 characters: English letters, numbers, or underscores."))
            } else {
                match offline::validate_username(typed) {
                    Ok(valid) => {
                        let uuid = offline::profile::format_uuid(&offline::offline_uuid(&valid));
                        div()
                            .font_family(theme::MONO)
                            .text_size(px(12.))
                            .text_color(muted_col)
                            .child(trf("Offline UUID: {uuid}", &[("uuid", &uuid)]))
                    }
                    Err(err) => div().text_size(px(13.)).text_color(err_col).child(err),
                }
            }
        };

        let major_s = self.offline_dialog.cached_java_major.to_string();
        let (src_text, src_col) = match (
            &self.offline_dialog.cached_source,
            self.offline_dialog.cached_version_ok,
            &self.offline_dialog.cached_mc_version,
        ) {
            (Some(src), Some(false), Some(ver)) => (
                trf(
                    "{kind} found, but Minecraft {version} is missing there: {path}",
                    &[
                        ("kind", tr(src.kind_label())),
                        ("version", ver),
                        ("path", &src.path.display().to_string()),
                    ],
                ),
                warn_col,
            ),
            (Some(src), _, _) => (
                trf(
                    "{kind}: {path}",
                    &[
                        ("kind", tr(src.kind_label())),
                        ("path", &src.path.display().to_string()),
                    ],
                ),
                text_col,
            ),
            (None, _, _) => (
                tr("No Prism Launcher or .minecraft folder detected yet. Choose your local folder before playing.")
                    .to_string(),
                warn_col,
            ),
        };
        let java_note = match self.offline_dialog.cached_java_ok {
            Some(true) => trf(
                "Local Java {major} detected for resource preparation.",
                &[("major", &major_s)],
            ),
            Some(false) => trf(
                "Local Java {major} not detected yet (checked Prism java/ and system paths).",
                &[("major", &major_s)],
            ),
            None => trf("Checking local Java {major}…", &[("major", &major_s)]),
        };

        let field = self.offline_name_field(window, cx);
        let panel_bg: Hsla = if glass {
            crate::glass_ui::white(0.045)
        } else {
            gpui::rgb(t.night.card_hi).into()
        };
        let folder_panel = div()
            .p(px(14.))
            .rounded(px(if glass {
                horizon_theme::glass::radius::POPOVER
            } else {
                8.
            }))
            .bg(panel_bg)
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(text_col)
                            .child(tr("Local game files (zero Mojang downloads)")),
                    )
                    .child(
                        button("offline-choose-folder", tr("Choose folder…"), Kind::Secondary, &t)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.choose_folder(cx);
                            })),
                    ),
            )
            .child(
                div()
                    .font_family(theme::MONO)
                    .text_size(px(12.))
                    .text_color(src_col)
                    .child(src_text),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(muted_col)
                    .child(java_note),
            );

        let body = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(muted_col)
                            .child(tr("Horizon Launcher (Unofficial)")),
                    )
                    .child(
                        div()
                            .text_size(px(26.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(text_col)
                            .child(tr(if self.accounts.accounts.is_empty() {
                                "Create offline profile"
                            } else {
                                "Add offline profile"
                            })),
                    ),
            )
            .child(
                div()
                    .text_size(px(14.))
                    .text_color(body_col)
                    .child(tr(
                        "Play offline using your own local Prism Launcher or Minecraft files. Nothing is downloaded from Mojang.",
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(text_col)
                            .child(tr("Player name")),
                    )
                    .child(field)
                    .child(status_line),
            )
            .child(folder_panel)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        button("offline-create-profile", tr("Add profile"), Kind::Primary, &t)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.submit_offline_profile();
                                cx.notify();
                            })),
                    )
                    .child(
                        button("offline-not-now", tr("Not now"), Kind::Ghost, &t).on_click(
                            cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.close_owner_screen();
                                cx.notify();
                            }),
                        ),
                    ),
            );

        if glass {
            let card = crate::glass_ui::dialog_plate(horizon_theme::glass::radius::MODAL)
                .id("owner-card")
                .occlude()
                .w(px(560.))
                .max_w_full()
                .p(px(28.))
                .child(body);
            return div()
                .id("owner-gate")
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .p(px(24.))
                .occlude()
                .child(crate::glass_ui::scrim_backdrop())
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(crate::glass_ui::scrim()),
                )
                .child(card);
        }

        let card = div()
            .id("owner-card")
            .occlude()
            .w(px(560.))
            .max_w_full()
            .p(px(28.))
            .rounded(px(12.))
            .border_1()
            .border_color(gpui::rgb(t.night.stroke))
            .bg(gpui::rgb(t.night.card))
            .child(body);
        div()
            .id("owner-gate")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .p(px(16.))
            .occlude()
            .bg(gpui::rgba(0x00000099))
            .child(card)
    }
}
