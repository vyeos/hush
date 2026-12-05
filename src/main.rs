//! Hush: a minimal, fast voice recorder.
//!
//! - [`audio`]: recording, playback, edits, silence detection, clean-up,
//!   export and transcription (no UI)
//! - [`viewer`]: what is open, recording or playing, and how it is shown
//! - [`ui`]: drawing the window, one file per region, plus shared widgets
//! - [`prefs`]: Hush's own settings (folder, naming, format…)
//! - [`theme`]: colors and fonts, from the theme in use
//! - [`family`]: what Hush shares with Still, Reel and Leaf: themes, updates, the Settings panel
//! - [`platform`]: app id, macOS menu bar and Dock icon, "Open with" paths
//! - [`assets`]: embedded icons and fonts

// Release builds on Windows are GUI apps: no console window.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod assets;
mod audio;
mod family;
mod platform;
mod prefs;
mod theme;
mod ui;
mod viewer;

use std::path::PathBuf;

use gpui::{
    App, AppContext, Application, Bounds, TitlebarOptions, WindowBounds, WindowDecorations, WindowOptions, point, px,
    size,
};

use crate::assets::Assets;
use crate::viewer::Studio;

/// Hush as the shared code ([`family`]) knows it.
pub static APP: family::AppInfo =
    family::AppInfo { name: "Hush", slug: "hush", repo: "vyeos/hush", accent: theme::ACCENT };

fn main() {
    let initial = std::env::args_os().nth(1).map(PathBuf::from);

    let app = Application::new().with_assets(Assets);

    // On macOS, "Open with Hush" and double-clicking a recording arrive as an
    // event, not as an argument. Queue them until the window is there.
    let (open_tx, open_rx) = flume::unbounded::<Vec<String>>();
    app.on_open_urls(move |urls| {
        let _ = open_tx.send(urls);
    });

    app.run(move |cx: &mut App| {
        if let Err(err) =
            cx.text_system().add_fonts(assets::FONTS.iter().map(|bytes| std::borrow::Cow::Borrowed(*bytes)).collect())
        {
            eprintln!("hush: could not load the bundled fonts: {err}");
        }
        viewer::bind_keys(cx);
        ui::input::bind_input_keys(cx);
        platform::init(cx);
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1180.), px(740.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Hush".into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(13.), px(13.))),
            }),
            window_min_size: Some(size(px(640.), px(400.))),
            app_id: Some(platform::APP_ID.into()),
            // Linux: let the window manager draw the frame where it can; the
            // title bar falls back to its own buttons where it can't.
            window_decorations: Some(WindowDecorations::Server),
            ..Default::default()
        };

        let window = cx
            .open_window(options, |window, cx| {
                let view = cx.new(|cx| Studio::new(initial, window, cx));
                let focus = view.read(cx).focus_handle.clone();
                window.focus(&focus);
                // The close button and Alt F4 finish a take and ask about unsaved edits first.
                let studio = view.downgrade();
                window.on_window_should_close(cx, move |window, cx| {
                    studio.update(cx, |studio, cx| studio.should_close(window, cx)).unwrap_or(true)
                });
                view
            })
            .expect("failed to open window");
        cx.activate(true);

        cx.spawn(async move |cx| {
            while let Ok(urls) = open_rx.recv_async().await {
                let Some(path) = urls.iter().find_map(|url| platform::file_url_to_path(url)) else {
                    continue;
                };
                let _ = window.update(cx, |studio, window, cx| studio.open_checked(path, window, cx));
            }
        })
        .detach();
    });
}

