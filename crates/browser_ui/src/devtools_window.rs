//! Keeping the developer tools' own window above the editor's.
//!
//! Neither webview hands that window out, so it is found among the windows on
//! screen: on macOS WebKit's inspector is a window of this process, on Windows
//! WebView2's tools are a window of the webview's browser process. Every such
//! window is raised together, which matches the one switch that controls them
//! all.

use crate::page_view::DevToolsLevel;

/// Whether a window of this process is WebKit's detached inspector.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn is_inspector_window(class_name: &str, title: &str) -> bool {
    class_name.contains("Inspector") || title.starts_with("Web Inspector")
}

/// Whether a top-level window is the developer tools of our own webview: titled
/// like "DevTools - localhost:3000/" and owned by the browser process our
/// webview runs in. Another WebView2 app's tools, or Edge's, are owned by a
/// process of their own.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn is_own_devtools_window(
    title: &str,
    window_process_id: u32,
    browser_process_id: u32,
) -> bool {
    title.starts_with("DevTools") && window_process_id == browser_process_id
}

/// Puts the developer tools' windows at `level`. Windows not open yet are not
/// affected; call again once they have opened. `browser_process_id` is the
/// process of the webview whose tools are meant, which Windows needs to tell
/// them from other applications' tools.
pub(crate) fn set_level(level: DevToolsLevel, browser_process_id: Option<u32>) {
    platform::set_level(level, browser_process_id);
}

/// Moves WebKit's inspector out to its own window if it is docked into the
/// page's, and returns whether it is open. Docked, WebKit lays it out against
/// the whole editor window rather than the page.
#[cfg(target_os = "macos")]
pub(crate) fn undock(webview: *mut objc::runtime::Object) -> bool {
    platform::undock(webview)
}

#[cfg(target_os = "macos")]
mod platform {
    use super::DevToolsLevel;
    use objc::{
        class, msg_send,
        runtime::{BOOL, NO, Object, Sel},
        sel, sel_impl,
    };
    use std::ffi::CStr;

    /// `NSNormalWindowLevel` and `NSFloatingWindowLevel`, which is also the
    /// level of the floating browser window. Tools opened from that window
    /// need the level above it to be seen at all.
    const NORMAL_LEVEL: isize = 0;
    const FLOATING_LEVEL: isize = 3;
    const ABOVE_FLOATING_LEVEL: isize = FLOATING_LEVEL + 1;

    pub(super) fn set_level(level: DevToolsLevel, _browser_process_id: Option<u32>) {
        let level = match level {
            DevToolsLevel::Normal => NORMAL_LEVEL,
            DevToolsLevel::OnTop => FLOATING_LEVEL,
            DevToolsLevel::AboveFloatingWindow => ABOVE_FLOATING_LEVEL,
        };
        // SAFETY: called on the main thread, as every GPUI event handler is;
        // the windows array and its windows outlive the loop that uses them.
        unsafe {
            let app: *mut Object = msg_send![class!(NSApplication), sharedApplication];
            let windows: *mut Object = msg_send![app, windows];
            let count: usize = msg_send![windows, count];
            for index in 0..count {
                let window: *mut Object = msg_send![windows, objectAtIndex: index];
                if window.is_null() {
                    continue;
                }
                let class_name = CStr::from_ptr(object_class_name(window))
                    .to_string_lossy()
                    .into_owned();
                let title = window_title(window);
                if super::is_inspector_window(&class_name, &title) {
                    let () = msg_send![window, setLevel: level];
                }
            }
        }
    }

    pub(super) fn undock(webview: *mut Object) -> bool {
        if webview.is_null() {
            return false;
        }
        // SAFETY: `webview` is a live WKWebView and this runs on the main
        // thread; every object is checked for nil before it is messaged, and
        // each private selector is checked to exist first, since a macOS
        // update that removes one would otherwise raise an exception through
        // this frame.
        unsafe {
            if !responds_to(webview, sel!(_inspector)) {
                return false;
            }
            let inspector: *mut Object = msg_send![webview, _inspector];
            if inspector.is_null() || !responds_to(inspector, sel!(isVisible)) {
                return false;
            }
            let visible: BOOL = msg_send![inspector, isVisible];
            if visible == NO {
                return false;
            }
            if !responds_to(inspector, sel!(inspectorWebView))
                || !responds_to(inspector, sel!(detach))
            {
                return true;
            }
            let inspector_view: *mut Object = msg_send![inspector, inspectorWebView];
            if inspector_view.is_null() {
                return true;
            }
            // Docked, the inspector shares the page's window; detached it has
            // a window of its own.
            let inspector_window: *mut Object = msg_send![inspector_view, window];
            let page_window: *mut Object = msg_send![webview, window];
            if !inspector_window.is_null() && inspector_window == page_window {
                let () = msg_send![inspector, detach];
            }
            true
        }
    }

    unsafe fn responds_to(object: *mut Object, selector: Sel) -> bool {
        // SAFETY: `object` is a live, non-nil Objective-C object.
        let responds: BOOL = unsafe { msg_send![object, respondsToSelector: selector] };
        responds != NO
    }

    unsafe fn object_class_name(object: *mut Object) -> *const std::os::raw::c_char {
        unsafe extern "C" {
            fn object_getClassName(object: *mut Object) -> *const std::os::raw::c_char;
        }
        unsafe { object_getClassName(object) }
    }

    unsafe fn window_title(window: *mut Object) -> String {
        unsafe {
            let title: *mut Object = msg_send![window, title];
            if title.is_null() {
                return String::new();
            }
            let utf8: *const std::os::raw::c_char = msg_send![title, UTF8String];
            if utf8.is_null() {
                return String::new();
            }
            CStr::from_ptr(utf8).to_string_lossy().into_owned()
        }
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::DevToolsLevel;
    use util::ResultExt as _;
    use windows::{
        Win32::{
            Foundation::{HWND, LPARAM},
            UI::WindowsAndMessaging::{
                EnumWindows, GetWindowTextW, GetWindowThreadProcessId, HWND_NOTOPMOST,
                HWND_TOPMOST, IsWindowVisible, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE,
                SWP_NOSIZE, SetWindowPos,
            },
        },
        core::BOOL,
    };

    /// What the window enumeration collects into.
    struct Search {
        browser_process_id: u32,
        found: Vec<HWND>,
    }

    pub(super) fn set_level(level: DevToolsLevel, browser_process_id: Option<u32>) {
        // Without the webview's process there is no telling its tools from
        // another application's, so nothing is touched.
        let Some(browser_process_id) = browser_process_id else {
            return;
        };
        let mut search = Search {
            browser_process_id,
            found: Vec::new(),
        };
        // SAFETY: the callback only runs during this call, while `search` lives.
        unsafe {
            EnumWindows(
                Some(collect_devtools_window),
                LPARAM(&mut search as *mut Search as isize),
            )
            .log_err();
        }
        // A floating browser window is itself topmost here, so the tools have
        // to be topmost as well to be seen above it.
        let insert_after = match level {
            DevToolsLevel::Normal => HWND_NOTOPMOST,
            DevToolsLevel::OnTop | DevToolsLevel::AboveFloatingWindow => HWND_TOPMOST,
        };
        for window in search.found {
            // SAFETY: a window handle just enumerated; a window that closed
            // since only makes the call fail. Asynchronous, so a tools window
            // whose thread is busy cannot stall the editor.
            unsafe {
                SetWindowPos(
                    window,
                    Some(insert_after),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                )
                .log_err();
            }
        }
    }

    unsafe extern "system" fn collect_devtools_window(window: HWND, search: LPARAM) -> BOOL {
        // SAFETY: `search` is the `Search` `set_level` passed in.
        let search = unsafe { &mut *(search.0 as *mut Search) };
        unsafe {
            if IsWindowVisible(window).as_bool() {
                let mut title = [0u16; 128];
                let length = GetWindowTextW(window, &mut title);
                let title = String::from_utf16_lossy(&title[..length.max(0) as usize]);
                if title.starts_with("DevTools") {
                    let mut process_id = 0u32;
                    GetWindowThreadProcessId(window, Some(&mut process_id));
                    if super::is_own_devtools_window(&title, process_id, search.browser_process_id)
                    {
                        search.found.push(window);
                    }
                }
            }
        }
        BOOL::from(true)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod platform {
    use super::DevToolsLevel;

    pub(super) fn set_level(_level: DevToolsLevel, _browser_process_id: Option<u32>) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webkits_inspector_is_found_by_its_class_or_title() {
        assert!(is_inspector_window("WKInspectorWindow", ""));
        assert!(is_inspector_window("NSWindow", "Web Inspector — localhost"));
        assert!(!is_inspector_window("GPUIWindow", "app — Zode"));
    }

    #[test]
    fn only_the_webviews_own_devtools_window_is_found() {
        assert!(is_own_devtools_window(
            "DevTools - localhost:3000/",
            4120,
            4120
        ));
        // Another WebView2 application's tools, or Edge's own.
        assert!(!is_own_devtools_window(
            "DevTools - localhost:3000/",
            9001,
            4120
        ));
        assert!(!is_own_devtools_window("Print", 4120, 4120));
    }
}
