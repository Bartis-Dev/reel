// No console window next to the player.
#![windows_subsystem = "windows"]

mod app;
mod assets;
mod browser;
mod controls;
mod cuts;
mod cutter;
mod help;
mod integration;
mod library;
mod menu;
mod player;
mod popup;
mod preview;
mod runtime;
mod settings;
mod save_dialog;
mod settings_page;
mod store;
mod text_input;
mod theme;
mod thumbs;
mod topbar;
mod tree;

use gpui::{App, Bounds, TitlebarOptions, Window, WindowBounds, WindowOptions, prelude::*, px, size};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};

pub(crate) fn hwnd(window: &Window) -> HWND {
    match HasWindowHandle::window_handle(window).expect("window handle").as_raw() {
        RawWindowHandle::Win32(h) => HWND(h.hwnd.get() as _),
        _ => unreachable!("Windows only"),
    }
}

fn main() {
    // Optional start path (folder or media file): `reel <path>`.
    let start_path = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    // Called by the uninstaller; must not touch libmpv (delay-loaded), so it runs first.
    if start_path.as_deref() == Some(std::path::Path::new("--unregister")) {
        std::process::exit(integration::unregister(integration::CLASSES).is_err() as i32);
    }
    let runtime = match runtime::prepare() {
        Ok(r) => r,
        Err(e) => {
            let text = windows::core::HSTRING::from(format!("reel cannot start:

{e:#}"));
            // SAFETY: modal box without owner; both strings outlive the call.
            unsafe { MessageBoxW(None, &text, windows::core::w!("reel"), MB_OK | MB_ICONERROR) };
            std::process::exit(1);
        }
    };
    // A newer build takes over the Explorer integration (Open with, default app) if it is set up.
    // Off the UI path: a few registry writes, failures only mean the old target stays.
    // Debug builds are rebuilt and started for tests all the time and must never take it over.
    std::thread::spawn(|| {
        if let Ok(exe) = std::env::current_exe()
            && !cfg!(debug_assertions)
        {
            let _ = integration::adopt(&exe, integration::CLASSES);
        }
    });
    gpui_platform::application().with_assets(assets::Assets).run(move |cx: &mut App| {
        app::bind_keys(cx);
        menu::bind_keys(cx);
        let bounds = Bounds::centered(None, size(px(1280.), px(760.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                // Below this the control bar cannot hold the transport and the window buttons.
                window_min_size: Some(size(px(640.), px(360.))),
                titlebar: Some(TitlebarOptions { title: Some("reel".into()), appears_transparent: true, ..Default::default() }),
                ..Default::default()
            },
            |window, cx| {
                let player = player::Player::new(hwnd(window)).expect("start mpv");
                cx.new(|cx| app::Reel::new(player, start_path, runtime.ffmpeg.clone(), window, cx))
            },
        )
        .unwrap();
        cx.activate(true);
    });
}
