//! Everything around the waveform: the on-screen message, the panels (help,
//! settings, input), menus, the full-screen bars that hide when the pointer
//! rests, and Escape.

use std::time::Duration;

use gpui::*;

use super::{Menu, Studio};

const CHROME_HIDE_AFTER: Duration = Duration::from_millis(2200);
const OSD_FOR: Duration = Duration::from_millis(1600);

impl Studio {
    /// Closes the topmost thing: a menu, a dialog or panel, silence mode,
    /// the selection, then full screen.
    pub(crate) fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.leaving.is_some() {
            self.answer_leave(super::LeaveAnswer::Cancel, window, cx);
            return;
        }
        if self.menu.is_some() {
            self.menu = None;
        } else if self.renaming.is_some() {
            self.cancel_rename(window, cx);
        } else if self.export_dialog.is_some() {
            self.export_dialog = None;
        } else if self.help {
            self.help = false;
        } else if self.settings_open {
            self.settings_open = false;
        } else if self.input_open {
            self.close_input_panel(cx);
        } else if self.silence.is_some() {
            self.silence = None;
        } else if self.selection.is_some() {
            self.selection = None;
        } else if window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        window.focus(&self.focus_handle);
        cx.notify();
    }

    fn close_panels(&mut self) {
        self.help = false;
        self.settings_open = false;
        self.input_open = false;
        self.menu = None;
    }

    pub(crate) fn toggle_help(&mut self, cx: &mut Context<Self>) {
        let open = !self.help;
        self.close_panels();
        self.help = open;
        self.release_input(cx);
        cx.notify();
    }

    pub(crate) fn toggle_settings(&mut self, cx: &mut Context<Self>) {
        let open = !self.settings_open;
        self.close_panels();
        self.settings_open = open;
        self.release_input(cx);
        cx.notify();
    }

    pub(crate) fn close_settings(&mut self, cx: &mut Context<Self>) {
        self.settings_open = false;
        cx.notify();
    }

    pub(crate) fn close_help(&mut self, cx: &mut Context<Self>) {
        self.help = false;
        cx.notify();
    }

    /// Ctrl I: the Input panel, which also tests the input (meter, monitor).
    pub(crate) fn toggle_input_panel(&mut self, cx: &mut Context<Self>) {
        if self.input_open {
            self.close_input_panel(cx);
            return;
        }
        self.close_panels();
        self.input_open = true;
        self.list_devices(cx);
        self.ensure_input(false, cx);
        cx.notify();
    }

    pub(crate) fn close_input_panel(&mut self, cx: &mut Context<Self>) {
        self.input_open = false;
        self.menu = None;
        self.release_input(cx);
        cx.notify();
    }

    pub(crate) fn toggle_menu(&mut self, menu: Menu, cx: &mut Context<Self>) {
        self.menu = if self.menu == Some(menu) { None } else { Some(menu) };
        cx.notify();
    }

    /// A short message in the corner of the stage.
    pub(crate) fn show_osd(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.osd = Some(text.into());
        self.osd_gen += 1;
        let generation = self.osd_gen;
        self.osd_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(OSD_FOR).await;
            this.update(cx, |studio, cx| {
                if studio.osd_gen == generation {
                    studio.osd = None;
                    cx.notify();
                }
            })
            .ok();
        }));
        cx.notify();
    }

    /// Full screen only: shows the bars and restarts the hide countdown.
    pub(crate) fn reveal_chrome(&mut self, cx: &mut Context<Self>) {
        if !self.fullscreen {
            return;
        }
        if !self.chrome_visible {
            self.chrome_visible = true;
            self.chrome_gen += 1;
            cx.notify();
        }
        self.hide_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CHROME_HIDE_AFTER).await;
            this.update(cx, |studio, cx| {
                let idle = studio.fullscreen
                    && !studio.controls_hovered
                    && !studio.help
                    && !studio.settings_open
                    && !studio.input_open
                    && studio.menu.is_none()
                    && studio.drag.is_none()
                    && studio.silence.is_none()
                    && studio.export_dialog.is_none()
                    && studio.leaving.is_none();
                if idle && studio.chrome_visible {
                    studio.chrome_visible = false;
                    studio.chrome_gen += 1;
                    cx.notify();
                }
            })
            .ok();
        }));
    }
}
