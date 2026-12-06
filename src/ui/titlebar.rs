//! The title bar: the recordings list toggle, brand mark, name and details,
//! the update button when there is one, Open, Input, Help and Settings, and the window controls where the
//! system doesn't draw them.

use gpui::{prelude::*, *};

use super::menu;
use super::widgets::{brand_mark, icon_button, tip};
use crate::family;
use crate::theme::{self, MONO_FONT};
use crate::viewer::{Menu, Studio};
use crate::viewer::keys::{INPUT_KEYS, LIBRARY_KEYS, Quit, SETTINGS_KEYS};

impl Studio {
    pub(crate) fn render_titlebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Who draws the window controls:
        // - Windows: we do, as hit-test areas the OS treats as native caption buttons.
        // - macOS: the system, as traffic lights over our bar (leave room on the left).
        // - Linux: the window manager when it can; otherwise (GNOME on Wayland) we
        //   draw the buttons and start window moves ourselves.
        let mac = cfg!(target_os = "macos");
        let own_buttons = cfg!(windows)
            || (cfg!(target_os = "linux") && matches!(window.window_decorations(), Decorations::Client { .. }));
        let manual_controls = !cfg!(windows) && own_buttons;

        let caption = |id: &'static str, icon: &'static str, area: WindowControlArea, close: bool| {
            div()
                .id(id)
                .group(id)
                .flex()
                .items_center()
                .justify_center()
                .w(px(46.))
                .h_full()
                .occlude()
                .window_control_area(area)
                .hover(move |s| if close { s.bg(theme::danger()) } else { s.bg(theme::hover()) })
                .when(manual_controls, |d| {
                    d.on_click(move |_, window, cx| match area {
                        WindowControlArea::Min => window.minimize_window(),
                        WindowControlArea::Max => window.zoom_window(),
                        // Through Quit, so unsaved edits are asked about first.
                        WindowControlArea::Close => window.dispatch_action(Box::new(Quit), cx),
                        WindowControlArea::Drag => {}
                    })
                })
                .child(
                    svg()
                        .path(format!("icons/{icon}.svg"))
                        .size(px(16.))
                        .text_color(theme::text_muted())
                        .group_hover(id, move |s| s.text_color(if close { gpui::white() } else { theme::text() })),
                )
        };

        div()
            .id("titlebar")
            .flex_none()
            .h(px(if mac { 38. } else { 34. }))
            .flex()
            .items_center()
            .bg(theme::chrome())
            .border_b_1()
            .border_color(theme::border())
            .window_control_area(WindowControlArea::Drag)
            .when(mac, |d| {
                d.on_click(|event, window, _| {
                    if event.click_count() == 2 {
                        window.titlebar_double_click();
                    }
                })
            })
            .when(manual_controls, |d| {
                d.on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
                    .on_mouse_down(MouseButton::Right, |event, window, _| window.show_window_menu(event.position))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .pl(px(if mac { 76. } else { 4. }))
                    .min_w_0()
                    .flex_1()
                    .child(
                        icon_button("tb-library", "sidebar", self.prefs.read(cx).library_open, true)
                            .occlude()
                            .tooltip(tip("Recordings", Some(LIBRARY_KEYS)))
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_library(cx))),
                    )
                    .child(brand_mark())
                    .child(self.render_name(cx)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .pr(px(8.))
                    .when_some(family::panel::update_button(&self.settings, cx), |d, button| {
                        d.child(div().mr(px(6.)).child(button))
                    })
                    .child(
                        icon_button("tb-input", "mic", self.input_open, true)
                            .occlude()
                            .tooltip(tip("Input and level", Some(INPUT_KEYS)))
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_input_panel(cx))),
                    )
                    .child(
                        icon_button("tb-help", "keyboard", self.help, true)
                            .occlude()
                            .tooltip(tip("Keyboard shortcuts", Some("?")))
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_help(cx))),
                    )
                    .child(
                        icon_button("tb-settings", "settings", self.settings_open, true)
                            .occlude()
                            .tooltip(tip("Settings", Some(SETTINGS_KEYS)))
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_settings(cx))),
                    ),
            )
            .when(own_buttons, |d| {
                d.child(
                    div()
                        .flex()
                        .h_full()
                        .child(caption("cap-min", "win-min", WindowControlArea::Min, false))
                        .child(caption(
                            "cap-max",
                            if window.is_maximized() { "win-restore" } else { "win-max" },
                            WindowControlArea::Max,
                            false,
                        ))
                        .child(caption("cap-close", "win-close", WindowControlArea::Close, true)),
                )
            })
    }

    /// The name in the title bar. With a file open it is a button: a click
    /// opens the file's info (path, details, Copy path, Show in folder).
    pub(crate) fn render_name(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let path = match &self.recording {
            Some(take) => Some(take.path.clone()),
            None => self.doc.as_ref().map(|d| d.path.clone()),
        };
        let open = self.menu == Some(Menu::Info);
        let name = if self.title.is_empty() { SharedString::from("Nothing open") } else { self.title.clone() };

        div()
            .relative()
            .min_w_0()
            .flex_shrink()
            .child(
                div()
                    .id("file-name")
                    .occlude()
                    .h(px(26.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .min_w_0()
                    .rounded(px(3.))
                    .when(path.is_some(), |d| {
                        d.cursor_pointer()
                            .hover(|s| s.bg(theme::hover()))
                            .when(open, |d| d.bg(theme::active()))
                            .tooltip(tip("File info", None))
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.toggle_menu(Menu::Info, cx);
                            }))
                    })
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(if self.title.is_empty() { theme::text_faint() } else { theme::text() })
                            .child(name),
                    )
                    .when(path.is_some(), |d| {
                        d.child(svg().flex_none().path("icons/down.svg").size(px(14.)).text_color(theme::text_faint()))
                    }),
            )
            .when_some(path.filter(|_| open), |d, path| {
                d.child(menu::popover(Corner::BottomLeft, Corner::TopLeft, self.render_file_info(path, cx)))
            })
    }

    fn render_file_info(&self, path: std::path::PathBuf, cx: &mut Context<Self>) -> impl IntoElement {
        let full = path.to_string_lossy().into_owned();
        let show = path.clone();
        menu::panel("file-info")
            .w(px(300.))
            .child(menu::heading("File"))
            .child(
                div()
                    .px(px(10.))
                    .pb(px(4.))
                    .font_family(MONO_FONT)
                    .text_size(px(11.5))
                    .line_height(px(17.))
                    .text_color(theme::text())
                    .child(full.clone()),
            )
            .when_some(self.details(), |d, details| {
                d.child(
                    div()
                        .px(px(10.))
                        .pb(px(6.))
                        .font_family(MONO_FONT)
                        .text_size(px(11.5))
                        .line_height(px(17.))
                        .text_color(theme::text_faint())
                        .child(details),
                )
            })
            .child(menu::separator())
            .child(info_row("info-copy", "Copy path").on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                cx.write_to_clipboard(ClipboardItem::new_string(full.clone()));
                this.menu = None;
                cx.notify();
            })))
            .child(
                info_row("info-show", if cfg!(target_os = "macos") { "Show in Finder" } else { "Show in folder" })
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.show_in_folder(&show, cx);
                })),
            )
    }
}

/// An action row in the file-info panel: no check column, so the label lines
/// up with the path above it.
fn info_row(id: &'static str, text: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .mx(px(4.))
        .h(px(28.))
        .px(px(6.))
        .flex()
        .items_center()
        .rounded(px(2.))
        .cursor_pointer()
        .text_color(theme::text_muted())
        .hover(|s| s.bg(theme::hover()).text_color(theme::text()))
        .active(|s| s.bg(theme::active()))
        .child(text)
}
