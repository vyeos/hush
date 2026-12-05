//! The recordings list, docked at the left: search (names and what was said,
//! once transcribed), each recording's name, when and how long, and per
//! recording: rename, show in folder, move to the trash.

use std::time::SystemTime;

use gpui::{prelude::*, *};

use super::menu;
use super::widgets::{icon_button, label, mono_beside_text, path_tip, tip};
use crate::audio::{self, library};
use crate::theme::{self, MONO_FONT};
use crate::viewer::{Menu, Studio};

const WIDTH: f32 = 264.0;

impl Studio {
    pub(crate) fn render_library(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self.shown_entries();
        let now = SystemTime::now();
        let open_path = self.doc.as_ref().map(|d| d.path.clone());
        let recording_path = self.recording.as_ref().map(|t| t.path.clone());
        let folder = self.library_folder.clone();
        let searching = !self.query.trim().is_empty();
        let renaming = self.renaming.as_ref().map(|r| (r.path.clone(), r.input.clone()));
        let menu_open = self.menu;

        let rows = shown.iter().map(|&i| {
            let entry = &self.entries[i];
            let path = entry.path.clone();
            let current = open_path.as_ref() == Some(&entry.path) || recording_path.as_ref() == Some(&entry.path);
            let when = library::when(entry.modified, now);
            let length = entry.seconds.map(|s| audio::format_duration(s, 1)).unwrap_or_default();
            let ext = entry.path.extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_default();
            let editing = renaming.as_ref().filter(|(p, _)| *p == entry.path).map(|(_, input)| input.clone());
            let group = SharedString::from(format!("entry-{i}"));

            div()
                .id(("entry", i))
                .group(group.clone())
                .relative()
                .flex_none()
                .mx(px(4.))
                .px(px(10.))
                .py(px(7.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .rounded(px(3.))
                .border_l_2()
                .border_color(if current { theme::accent() } else { gpui::transparent_black() })
                .when(current, |d| d.bg(theme::accent_subtle()))
                .when(!current, |d| d.hover(|s| s.bg(theme::hover())))
                .cursor_pointer()
                .tooltip(path_tip(entry.path.to_string_lossy().into_owned()))
                .on_click(cx.listener({
                    let path = path.clone();
                    move |this, event: &ClickEvent, window, cx| {
                        if event.click_count() == 2 {
                            this.start_rename(path.clone(), window, cx);
                        } else {
                            this.open_checked(path.clone(), window, cx);
                        }
                    }
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_menu(Menu::Entry(i), cx);
                    }),
                )
                .child(match editing {
                    Some(input) => div().h(px(26.)).child(input).into_any_element(),
                    None => div()
                        .pr(px(26.))
                        .truncate()
                        .text_color(if current { theme::text() } else { theme::text_muted() })
                        .child(entry.name.clone())
                        .into_any_element(),
                })
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .font_family(MONO_FONT)
                        .text_size(px(11.))
                        .text_color(theme::text_faint())
                        .child(when)
                        .when(!length.is_empty(), |d| d.child(length))
                        .when(ext != "WAV", |d| d.child(ext)),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(4.))
                        .right(px(2.))
                        .invisible()
                        .group_hover(group, |s| s.visible())
                        .when(menu_open == Some(Menu::Entry(i)), |d| d.visible())
                        .child(
                            icon_button(("entry-more", i), "more", false, true)
                                .size(px(24.))
                                .tooltip(tip("More", None))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.toggle_menu(Menu::Entry(i), cx);
                                })),
                        ),
                )
                .when(menu_open == Some(Menu::Entry(i)), |d| {
                    d.child(menu::popover(Corner::BottomRight, Corner::TopRight, self.render_entry_menu(path, cx)))
                })
        });

        div()
            .w(px(WIDTH))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(theme::chrome())
            .border_r_1()
            .border_color(theme::border())
            .child(
                div()
                    .flex_none()
                    .px(px(12.))
                    .pt(px(12.))
                    .pb(px(10.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(label("Recordings").text_color(theme::text_faint()))
                            .child(
                                mono_beside_text(11.).text_color(theme::text_faint()).child(if searching {
                                    format!("{} of {}", shown.len(), self.entries.len())
                                } else {
                                    self.entries.len().to_string()
                                }),
                            ),
                    )
                    .child(
                        div()
                            .h(px(28.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(svg().flex_none().path("icons/search.svg").size(px(15.)).text_color(theme::text_faint()))
                            .child(div().flex_1().h_full().child(self.search.clone())),
                    ),
            )
            .child(
                div()
                    .id("library-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.list_scroll)
                    .pb(px(8.))
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .children(rows)
                    .when(shown.is_empty(), |d| {
                        d.child(
                            div()
                                .px(px(14.))
                                .py(px(10.))
                                .text_size(px(13.))
                                .line_height(px(18.))
                                .text_color(theme::text_faint())
                                .child(if searching {
                                    "Nothing matches. Transcribed recordings match what was said, too."
                                } else {
                                    "No recordings yet. Press R to record one."
                                }),
                        )
                    }),
            )
            .child(
                div()
                    .id("library-folder")
                    .flex_none()
                    .h(px(32.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .border_t_1()
                    .border_color(theme::border())
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::hover()))
                    .when_some(folder.clone(), |d, f| d.tooltip(path_tip(f.to_string_lossy().into_owned())))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(f) = folder.clone() {
                            let _ = std::fs::create_dir_all(&f);
                            cx.open_with_system(&f);
                        }
                        let _ = this;
                    }))
                    .child(svg().flex_none().path("icons/folder.svg").size(px(14.)).text_color(theme::text_faint()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(MONO_FONT)
                            .text_size(px(11.))
                            .text_color(theme::text_faint())
                            .child(
                                self.library_folder
                                    .as_ref()
                                    .map(|f| f.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| "No folder".into()),
                            ),
                    ),
            )
    }

    fn render_entry_menu(&self, path: std::path::PathBuf, cx: &mut Context<Self>) -> impl IntoElement {
        let (rename, show, trash) = (path.clone(), path.clone(), path);
        menu::panel("entry-menu")
            .min_w(px(200.))
            .child(menu::row("entry-rename", "Rename", false, true, Some("Double-click".into())).on_click(cx.listener(
                move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.start_rename(rename.clone(), window, cx);
                },
            )))
            .child(
                menu::row(
                    "entry-show",
                    if cfg!(target_os = "macos") { "Show in Finder" } else { "Show in folder" },
                    false,
                    true,
                    None,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.show_in_folder(&show, cx);
                })),
            )
            .child(menu::separator())
            .child(menu::row("entry-trash", "Move to the trash", false, true, None).on_click(cx.listener(
                move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.trash_entry(trash.clone(), cx);
                },
            )))
    }
}
