use kit_ui::gpui::{App, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem},
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SetForegroundWindow, ShowWindow, SW_HIDE, SW_RESTORE,
};

pub fn install(window: &Window, cx: &App, ru: bool) -> Option<TrayIcon> {
    let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw()
    else {
        return None;
    };
    let hwnd = handle.hwnd.get();
    let menu = Menu::new();
    let show = MenuItem::new(
        if ru {
            "Открыть Lodestone"
        } else {
            "Show Lodestone"
        },
        true,
        None,
    );
    let exit = MenuItem::new(if ru { "Выход" } else { "Exit" }, true, None);
    menu.append_items(&[&show, &exit]).ok()?;
    let tray = TrayIconBuilder::new()
        .with_tooltip("Lodestone")
        .with_icon(Icon::from_resource(1, Some((32, 32))).ok()?)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
        .ok()?;
    window.on_window_should_close(cx, move |_, _| {
        if crate::engine::should_minimize_to_tray_on_close() {
            unsafe {
                ShowWindow(hwnd as _, SW_HIDE);
            }
            false
        } else {
            true
        }
    });
    let (tx, rx) = async_channel::unbounded();
    let quit = exit.id().clone();
    let clicks = tx.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let _ = tx.try_send(event.id == quit);
    }));
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if matches!(
            event,
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
        ) {
            let _ = clicks.try_send(false);
        }
    }));
    cx.spawn(async move |cx| {
        while let Ok(quit) = rx.recv().await {
            if quit {
                let _ = cx.update(|cx| cx.quit());
                break;
            }
            unsafe {
                ShowWindow(hwnd as _, SW_RESTORE);
                SetForegroundWindow(hwnd as _);
            }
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
