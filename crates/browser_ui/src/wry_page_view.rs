use crate::browser_downloads::DownloadNames;
use crate::page_view::{DevToolsLevel, PageEvent, PageEvents, PageView, PageViewFactory};
use anyhow::{Context as _, Result};
use gpui::{AnyWindowHandle, AppContext as _, AsyncApp, Bounds, Pixels};
use std::sync::Arc;
use util::ResultExt as _;
use wry::{
    NewWindowResponse, PageLoadEvent, PermissionResponse, Rect, WebContext, WebView,
    WebViewBuilder,
    dpi::{LogicalPosition, LogicalSize},
    raw_window_handle::{HasWindowHandle, WindowHandle},
};

const PAGE_CLICKED_MESSAGE: &str = "zode:page-clicked";
const URL_CHANGED_MESSAGE: &str = "zode:url-changed";
const CONTEXT_MENU_MESSAGE: &str = "zode:context-menu";

/// Tells the tab about the things a page does that the native callbacks miss: a
/// click into it (to move GPUI's focus) and an address changed by script
/// without a load (single-page apps). The page's own words are never used as
/// the address; the message only prompts the tab to ask the webview.
const PAGE_SCRIPT: &str = r#"
(() => {
  const post = (message) => window.ipc && window.ipc.postMessage(message);
  window.addEventListener('mousedown', () => post('zode:page-clicked'), true);
  window.addEventListener('contextmenu', () => post('zode:context-menu'), true);
  const report = () => post('zode:url-changed');
  for (const name of ['pushState', 'replaceState']) {
    const original = history[name];
    history[name] = function (...args) {
      const result = original.apply(this, args);
      report();
      return result;
    };
  }
  window.addEventListener('popstate', report);
  window.addEventListener('hashchange', report);
})();
"#;

pub(crate) struct WryPageViewFactory {
    data_directory: std::path::PathBuf,
    downloads_directory: std::path::PathBuf,
    download_names: Arc<DownloadNames>,
}

impl WryPageViewFactory {
    pub(crate) fn new() -> Self {
        Self {
            data_directory: paths::data_dir().join("browser"),
            downloads_directory: dirs::download_dir()
                .unwrap_or_else(|| paths::home_dir().join("Downloads")),
            download_names: Arc::default(),
        }
    }
}

impl PageViewFactory for WryPageViewFactory {
    fn create(
        &self,
        url: &str,
        bounds: Bounds<Pixels>,
        user_agent: Option<&str>,
        window: AnyWindowHandle,
        events: PageEvents,
        cx: &mut AsyncApp,
    ) -> Result<Box<dyn PageView>> {
        // One data directory for every tab of every project: cookies and storage
        // are shared, and on Windows every webview joins one browser process.
        // macOS ignores it and uses the app's default persistent store.
        let mut context = WebContext::new(Some(self.data_directory.clone()));
        let mut builder = WebViewBuilder::new_with_web_context(&mut context)
            .with_url(url)
            .with_bounds(to_rect(bounds))
            .with_devtools(true)
            .with_accept_first_mouse(true)
            .with_back_forward_navigation_gestures(true)
            .with_initialization_script(PAGE_SCRIPT)
            // Without a handler wry grants camera and microphone to every page
            // unasked; `Default` lets the webview ask, naming the origin.
            .with_permission_handler(|_kind| PermissionResponse::Default)
            .with_download_started_handler({
                let events = events.clone();
                let downloads_dir = self.downloads_directory.clone();
                let names = self.download_names.clone();
                move |url, destination| {
                    // The folder may have been deleted, or never made.
                    std::fs::create_dir_all(&downloads_dir).log_err();
                    *destination =
                        names.reserve(&downloads_dir, destination, &url, |path| path.exists());
                    events.send(PageEvent::DownloadStarted(destination.clone()));
                    true
                }
            })
            .with_download_completed_handler({
                let events = events.clone();
                move |_url, path, succeeded| {
                    events.send(PageEvent::DownloadFinished { path, succeeded })
                }
            })
            .with_document_title_changed_handler({
                let events = events.clone();
                move |title| events.send(PageEvent::TitleChanged(title))
            })
            .with_on_page_load_handler({
                let events = events.clone();
                move |event, url| {
                    events.send(PageEvent::UrlChanged(url));
                    events.send(match event {
                        PageLoadEvent::Started => PageEvent::LoadStarted,
                        PageLoadEvent::Finished => PageEvent::LoadFinished,
                    });
                }
            })
            .with_new_window_req_handler({
                let events = events.clone();
                move |url, _features| {
                    events.send(PageEvent::NewWindowRequested(url));
                    NewWindowResponse::Deny
                }
            })
            .with_ipc_handler(move |request| {
                // Any page can post here, so only these exact messages mean anything.
                let message = request.body();
                if message == PAGE_CLICKED_MESSAGE {
                    events.send(PageEvent::PageClicked);
                } else if message == CONTEXT_MENU_MESSAGE {
                    events.send(PageEvent::ContextMenuOpened);
                } else if message == URL_CHANGED_MESSAGE {
                    events.send(PageEvent::UrlMayHaveChanged);
                }
            });
        if let Some(user_agent) = user_agent {
            builder = builder.with_user_agent(user_agent);
        }
        let parent = cx
            .update_window(window, |_, window, _| {
                HasWindowHandle::window_handle(window).map(|handle| handle.as_raw())
            })
            .context("the browser's window closed")?
            .context("reading the browser window's native handle")?;
        // SAFETY: GPUI closes a native window from a later task, and none has
        // run since the handle was read, so it is still open. WebView2's
        // start-up loop runs tasks and may close it, but Windows checks the
        // handle on every call made with it.
        let parent = unsafe { WindowHandle::borrow_raw(parent) };
        let webview = builder
            .build_as_child(&parent)
            .context("creating the in-IDE browser's webview")?;
        Ok(Box::new(WryPageView {
            webview,
            bounds: std::cell::Cell::new(bounds),
            _context: context,
        }))
    }
}

fn to_rect(bounds: Bounds<Pixels>) -> Rect {
    Rect {
        position: LogicalPosition::new(f64::from(bounds.origin.x), f64::from(bounds.origin.y))
            .into(),
        size: LogicalSize::new(f64::from(bounds.size.width), f64::from(bounds.size.height)).into(),
    }
}

struct WryPageView {
    webview: WebView,
    /// The tab's bounds, put back after WebKit docks or undocks its inspector,
    /// which sizes the page to the whole window each time.
    bounds: std::cell::Cell<Bounds<Pixels>>,
    /// Kept for as long as its webview, which some platforms require.
    _context: WebContext,
}

impl WryPageView {
    fn run_script(&self, script: &str) {
        self.webview.evaluate_script(script).log_err();
    }

    /// The process WebView2's tools windows belong to; every webview made from
    /// one data directory shares it.
    #[cfg(target_os = "windows")]
    fn browser_process_id(&self) -> Option<u32> {
        use wry::WebViewExtWindows as _;
        let mut process_id = 0u32;
        // SAFETY: `process_id` outlives the call, which writes one `u32`.
        unsafe { self.webview.webview().BrowserProcessId(&mut process_id) }
            .log_err()
            .map(|()| process_id)
    }

    #[cfg(not(target_os = "windows"))]
    fn browser_process_id(&self) -> Option<u32> {
        None
    }

    /// AppKit makes the window its own first responder when the view holding
    /// the keyboard is hidden or removed, and GPUI's view never takes it back
    /// from a click, so nothing typed anywhere in the window arrives. The tab's
    /// blur hands the keyboard back, but a closed tab is gone before its blur
    /// runs, so the page hands it back itself.
    #[cfg(target_os = "macos")]
    fn give_keyboard_back(&self) {
        use objc::{
            class, msg_send,
            runtime::{BOOL, Object, YES},
            sel, sel_impl,
        };
        use wry::WebViewExtMacOS as _;

        let webview = self.webview.webview();
        let webview = std::ptr::from_ref(&*webview).cast::<Object>().cast_mut();
        // SAFETY: `webview` is a live WKWebView for the whole block, and these
        // are plain NSView and NSWindow queries.
        let holds_keyboard = unsafe {
            let window: *mut Object = msg_send![webview, window];
            if window.is_null() {
                return;
            }
            let responder: *mut Object = msg_send![window, firstResponder];
            if responder.is_null() {
                return;
            }
            let is_view: BOOL = msg_send![responder, isKindOfClass: class!(NSView)];
            let inside: BOOL = if is_view == YES {
                msg_send![responder, isDescendantOf: webview]
            } else {
                objc::runtime::NO
            };
            inside == YES
        };
        if holds_keyboard {
            self.webview.focus_parent().log_err();
        }
    }

    /// Windows hands the keyboard to the parent of a hidden or destroyed child
    /// window on its own, but WebView2's windows live in another process, so
    /// the hand-back is not left to that.
    #[cfg(target_os = "windows")]
    fn give_keyboard_back(&self) {
        use windows::Win32::{
            Foundation::HWND,
            UI::{
                Input::KeyboardAndMouse::GetFocus,
                WindowsAndMessaging::{GUITHREADINFO, GetGUIThreadInfo, IsChild},
            },
        };
        use wry::WebViewExtWindows as _;

        // wry and this crate link different versions of `windows`, so the
        // handle is read as the pointer both of their `HWND`s wrap.
        let mut container = std::ptr::null_mut::<std::ffi::c_void>();
        // SAFETY: the controller writes one window handle into `container`.
        let read = unsafe {
            self.webview
                .controller()
                .ParentWindow(std::ptr::from_mut(&mut container).cast())
        };
        if read.log_err().is_none() || container.is_null() {
            return;
        }
        let container = HWND(container);
        // GetFocus sees only this thread's input queue; the foreground
        // thread's focus also covers a page window that queue is not linked to.
        let mut foreground = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: plain window queries on handles that may already be gone,
        // which these calls answer without touching them; `foreground` outlives
        // the call that fills it.
        let holds_keyboard = unsafe {
            let inside = |focus: HWND| {
                !focus.is_invalid() && (focus == container || IsChild(container, focus).as_bool())
            };
            inside(GetFocus())
                || (GetGUIThreadInfo(0, &mut foreground).is_ok() && inside(foreground.hwndFocus))
        };
        if holds_keyboard {
            self.webview.focus_parent().log_err();
        }
    }
}

// Hands the keyboard back on drop, which moves focus and so runs WebView2's
// message loop: a page must be dropped outside any app update.
impl Drop for WryPageView {
    fn drop(&mut self) {
        self.give_keyboard_back();
    }
}

impl PageView for WryPageView {
    fn set_bounds(&self, bounds: Bounds<Pixels>) {
        self.bounds.set(bounds);
        self.webview.set_bounds(to_rect(bounds)).log_err();
    }

    fn set_visible(&self, visible: bool) {
        if !visible {
            self.give_keyboard_back();
        }
        self.webview.set_visible(visible).log_err();
    }

    fn load_url(&self, url: &str) {
        self.webview.load_url(url).log_err();
    }

    fn current_url(&self) -> Option<String> {
        self.webview.url().log_err()
    }

    fn reload(&self) {
        self.webview.reload().log_err();
    }

    fn stop(&self) {
        self.run_script("window.stop()");
    }

    fn go_back(&self) {
        self.run_script("history.back()");
    }

    fn go_forward(&self) {
        self.run_script("history.forward()");
    }

    fn focus(&self) {
        self.webview.focus().log_err();
    }

    fn focus_parent(&self) {
        self.webview.focus_parent().log_err();
    }

    fn set_devtools_level(&self, level: DevToolsLevel) {
        crate::devtools_window::set_level(level, self.browser_process_id());
    }

    fn toggle_devtools(&self) -> bool {
        if self.webview.is_devtools_open() {
            self.webview.close_devtools();
            false
        } else {
            self.webview.open_devtools();
            true
        }
    }

    #[cfg(target_os = "macos")]
    fn undock_devtools(&self) -> Option<bool> {
        use wry::WebViewExtMacOS as _;
        let webview = self.webview.webview();
        let webview = std::ptr::from_ref(&*webview).cast::<objc::runtime::Object>();
        let open = crate::devtools_window::undock(webview.cast_mut());
        if open {
            self.webview
                .set_bounds(to_rect(self.bounds.get()))
                .log_err();
        }
        Some(open)
    }

    /// WebView2's tools always open in a window of their own, and wry cannot
    /// tell whether they are open there.
    #[cfg(not(target_os = "macos"))]
    fn undock_devtools(&self) -> Option<bool> {
        None
    }

    fn set_zoom(&self, zoom: f64) {
        self.webview.zoom(zoom).log_err();
    }

    fn find(&self, query: &str, backwards: bool) {
        // `window.find` is supported by both WebKit and Chromium; the query is
        // passed as a JSON string so no page text can break out of the call.
        match serde_json::to_string(query) {
            Ok(query) => self.run_script(&format!(
                "window.find({query}, false, {backwards}, true, false, false, false)"
            )),
            Err(error) => log::error!("could not encode the find query: {error}"),
        }
    }

    fn print(&self) {
        self.webview.print().log_err();
    }

    fn clear_browsing_data(&self) {
        self.webview.clear_all_browsing_data().log_err();
    }
}
