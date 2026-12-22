mod popup;
#[cfg(test)]
pub(crate) use popup::test_menu;

use crate::app::Lodestone;
use kit_ui::gpui::{App, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SetForegroundWindow, ShowWindow, SW_HIDE, SW_RESTORE,
};

fn hwnd(window: &Window) -> Option<isize> {
    let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw()
    else {
        return None;
    };
    Some(handle.hwnd.get())
}

fn restore(handle: isize) {
    unsafe {
        ShowWindow(handle as _, SW_RESTORE);
        SetForegroundWindow(handle as _);
    }
}

pub fn install(window: &Window, cx: &App) -> Option<TrayIcon> {
    let handle = hwnd(window)?;
    let main = window.window_handle().downcast::<Lodestone>()?;
    let tray = TrayIconBuilder::new()
        .with_tooltip("Lodestone")
        .with_icon(Icon::from_resource(1, Some((32, 32))).ok()?)
        .with_menu_on_left_click(false)
        .build()
        .ok()?;
    window.on_window_should_close(cx, move |_, cx| {
        for window in cx.windows() {
            if let Some(menu) = window.downcast::<popup::Popup>() {
                popup::dismiss(menu, cx);
            }
        }
        if crate::engine::should_minimize_to_tray_on_close() {
            unsafe {
                ShowWindow(handle as _, SW_HIDE);
            }
            false
        } else {
            true
        }
    });
    let (tx, rx) = async_channel::unbounded();
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button,
            button_state: MouseButtonState::Up,
            position,
            ..
        } = event
        {
            let _ = tx.try_send((button, position.x as i32, position.y as i32));
        }
    }));
    cx.spawn(async move |cx| {
        let mut current = None;
        while let Ok((button, x, y)) = rx.recv().await {
            let _ = cx.update(|cx| match button {
                MouseButton::Left => restore(handle),
                MouseButton::Right => {
                    if let Some(previous) = current.take() {
                        popup::dismiss(previous, cx);
                    }
                    current = popup::open(main, handle, x, y, cx);
                    if current.is_none() {
                        restore(handle);
                    }
                }
                _ => {}
            });
        }
    })
    .detach();
    Some(tray)
}

pub fn set_window_icon(window: &Window) {
    use windows_sys::Win32::{
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            GetSystemMetrics, LoadImageW, SendMessageW, ICON_BIG, ICON_SMALL, IMAGE_ICON,
            LR_SHARED, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON, WM_SETICON,
        },
    };

    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    // The HWND belongs to GPUI and LR_SHARED leaves the icon lifetime with Windows.
    unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        if module.is_null() {
            return;
        }
        for (kind, width, height) in [
            (ICON_SMALL, SM_CXSMICON, SM_CYSMICON),
            (ICON_BIG, SM_CXICON, SM_CYICON),
        ] {
            let icon = LoadImageW(
                module,
                1usize as *const u16,
                IMAGE_ICON,
                GetSystemMetrics(width),
                GetSystemMetrics(height),
                LR_SHARED,
            );
            if !icon.is_null() {
                SendMessageW(
                    handle.hwnd.get() as _,
                    WM_SETICON,
                    kind as usize,
                    icon as isize,
                );
            }
        }
    }
}
