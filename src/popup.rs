use gpui::{
    App, AppContext, Bounds, Context, Pixels, Point, Render, Size, Window, WindowBounds, WindowHandle, WindowKind,
    WindowOptions, px,
};
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::WindowsAndMessaging::{
    GWLP_HWNDPARENT, GetWindowRect, HWND_NOTOPMOST, SWP_NOACTIVATE, SWP_NOSIZE, SetWindowLongPtrW, SetWindowPos,
};

use crate::hwnd;

/// Opens a borderless popup window directly below `anchor` (owner window coordinates), or above
/// it when it would hang out of the bottom of the owner window (e.g. from the control bar).
/// Shifted left if it would hang out on the right.
/// It is a real window so it renders above the mpv child window. It closes on focus loss;
/// Esc handling is up to the content view.
pub fn open<V: Render>(
    cx: &mut App,
    owner: &Window,
    anchor: Bounds<Pixels>,
    size: Size<Pixels>,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
) -> Option<WindowHandle<V>> {
    // GPUI's placement of a frameless popup is off by its invisible frame, so this is only the
    // initial guess (it picks the display); the exact position is set via Win32 below.
    let viewport = owner.viewport_size();
    let fits_below = anchor.bottom() + size.height <= viewport.height;
    let top = if fits_below || anchor.top() < size.height { anchor.bottom() } else { anchor.top() - size.height };
    let left = anchor.left().min(viewport.width - size.width).max(px(0.));
    let origin = owner.bounds().origin + Point::new(left, top);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds { origin, size })),
        titlebar: None,
        focus: true,
        show: true,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        display_id: owner.display(cx).map(|d| d.id()),
        ..Default::default()
    };
    let owner_hwnd = hwnd(owner);
    let scale = owner.scale_factor();
    let device = |v: Pixels| (f32::from(v) * scale).round() as i32;
    let mut target = POINT { x: device(left), y: device(top) };
    unsafe {
        let _ = ClientToScreen(owner_hwnd, &mut target);
    }
    let handle = cx
        .open_window(options, |window, cx| {
            cx.new(|cx| {
                cx.observe_window_activation(window, |_, window, _| {
                    if !window.is_window_active() {
                        window.remove_window();
                    }
                })
                .detach();
                build(window, cx)
            })
        })
        .ok()?;
    let _ = handle.update(cx, |_, window, _| {
        let popup = hwnd(window);
        unsafe {
            // Owned instead of topmost: stays above the main window only, and Windows destroys
            // it together with the owner, so no popup is left behind when the main window closes.
            SetWindowLongPtrW(popup, GWLP_HWNDPARENT, owner_hwnd.0 as isize);
            // Place the popup's client area (not its window rect) exactly at the target pixel.
            let mut frame = RECT::default();
            let mut client = POINT::default();
            let _ = GetWindowRect(popup, &mut frame);
            let _ = ClientToScreen(popup, &mut client);
            let (x, y) = (target.x - (client.x - frame.left), target.y - (client.y - frame.top));
            let _ = SetWindowPos(popup, Some(HWND_NOTOPMOST), x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
        }
    });
    Some(handle)
}
