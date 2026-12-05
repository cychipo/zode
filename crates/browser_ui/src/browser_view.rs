use crate::browser_settings::BrowserSettings;
use crate::browser_url::{is_page_url, resolve_address_input};
use crate::browser_viewport::{ViewportPreset, viewport_bounds};
use crate::page_view::{DevToolsLevel, PageEvent, PageEvents, PageView, page_view_factory};
use editor::Editor;
use futures::StreamExt as _;
use gpui::{
    App, AppContext as _, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable,
    NativeViewId, NativeViewListener, NativeViewState, Pixels, SharedString, Task, Window,
};
use settings::Settings as _;
use std::{path::PathBuf, rc::Rc, time::Duration};
use workspace::Workspace;

pub(crate) const BLANK_URL: &str = "about:blank";
const ZOOM_STEP: f64 = 0.1;
const MIN_ZOOM: f64 = 0.3;
const MAX_ZOOM: f64 = 3.0;

pub enum BrowserViewEvent {
    TabChanged,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DownloadStatus {
    pub(crate) path: Option<PathBuf>,
    /// `None` while the download runs.
    pub(crate) succeeded: Option<bool>,
}

/// The page calls a newly made page still needs. Each runs WebView2's message
/// loop, so they are made once the update that decided on them is over.
struct PageCalls {
    load_url: Option<String>,
    focus: bool,
}

/// Lets one page be made at a time across every tab. WebView2's start-up runs a
/// message loop, which runs other tabs' tasks, and a second start-up begun from
/// inside it would nest in the first.
#[derive(Default)]
struct PageCreationTurn(Rc<futures::lock::Mutex<()>>);

impl gpui::Global for PageCreationTurn {}

/// Runs `call` on `page` from a task of its own, once the current update is
/// over. Loading, focusing, hiding, inspecting and closing a WebView2 page run
/// its message loop or move focus to GPUI's window, which calls back into
/// GPUI, and an app held by an update cannot answer.
fn call_page_outside_update(
    page: &Rc<dyn PageView>,
    cx: &App,
    call: impl FnOnce(&dyn PageView) + 'static,
) {
    let page = page.clone();
    cx.foreground_executor()
        .spawn(async move { call(page.as_ref()) })
        .detach();
}

/// Closes `page` the same way: its webview closes with the last handle to it.
fn close_page_outside_update(page: Rc<dyn PageView>, cx: &App) {
    cx.foreground_executor()
        .spawn(async move { drop(page) })
        .detach();
}

/// What a page is made with, read when it is made rather than when asked for.
struct PageRequest {
    url: String,
    bounds: Bounds<Pixels>,
    user_agent: Option<&'static str>,
    events: PageEvents,
}

/// A browser tab. Its webview exists only while the tab has been shown and not
/// since released: a restored or long-hidden tab is just a URL until it is seen.
pub struct BrowserView {
    pub(crate) focus_handle: FocusHandle,
    pub(crate) page_focus: FocusHandle,
    pub(crate) address_bar: Entity<Editor>,
    pub(crate) url: String,
    pub(crate) title: Option<String>,
    pub(crate) loading: bool,
    pub(crate) zoom: f64,
    pub(crate) error: Option<SharedString>,
    pub(crate) viewport: ViewportPreset,
    pub(crate) rotated: bool,
    pub(crate) find_bar: Option<Entity<Editor>>,
    pub(crate) download: Option<DownloadStatus>,
    page: Option<Rc<dyn PageView>>,
    native_view_id: NativeViewId,
    native_state: Option<NativeViewState>,
    events: PageEvents,
    _event_loop: Task<()>,
    create_page_task: Option<Task<()>>,
    release_page_task: Option<Task<()>>,
    devtools_watch: Option<Task<()>>,
    /// Whether `devtools_watch` was started by the page's context menu, which
    /// a page can open as often as it likes.
    watching_for_menu: bool,
    /// Set for the browser in a window of its own, which floats above the
    /// editor's windows and so hides developer tools opened at the usual level.
    pub(crate) in_floating_window: bool,
}

impl EventEmitter<BrowserViewEvent> for BrowserView {}

impl Focusable for BrowserView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        if self.url == BLANK_URL {
            self.address_bar.focus_handle(cx)
        } else {
            self.page_focus.clone()
        }
    }
}

impl BrowserView {
    pub fn new(url: String, zoom: f64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let address_bar = cx.new(|cx| {
            let mut editor = Editor::single_line(window, cx);
            editor.set_placeholder_text("Search or enter an address", window, cx);
            if url != BLANK_URL {
                editor.set_text(url.as_str(), window, cx);
            }
            editor
        });
        let page_focus = cx.focus_handle();
        cx.on_focus(&page_focus, window, |this, _window, cx| {
            if let Some(page) = &this.page {
                call_page_outside_update(page, cx, |page| page.focus());
            }
        })
        .detach();
        cx.on_blur(&page_focus, window, |this, _window, cx| {
            if let Some(page) = &this.page {
                call_page_outside_update(page, cx, |page| page.focus_parent());
            }
        })
        .detach();
        // A closed tab is released inside an update.
        cx.on_release(|this, cx| {
            if let Some(page) = this.page.take() {
                close_page_outside_update(page, cx);
            }
        })
        .detach();

        let (events, mut receiver) = PageEvents::channel();
        let event_loop = cx.spawn_in(window, {
            let events = events.clone();
            async move |this, cx| {
                while let Some(event) = receiver.next().await {
                    events.received(&event);
                    let updated = this.update_in(cx, |this, window, cx| {
                        this.handle_page_event(event, window, cx)
                    });
                    if updated.is_err() {
                        break;
                    }
                }
            }
        });

        Self {
            focus_handle: cx.focus_handle(),
            page_focus,
            address_bar,
            url,
            title: None,
            loading: false,
            zoom,
            error: None,
            viewport: ViewportPreset::Responsive,
            rotated: false,
            find_bar: None,
            download: None,
            page: None,
            native_view_id: NativeViewId::new(),
            native_state: None,
            events,
            _event_loop: event_loop,
            create_page_task: None,
            release_page_task: None,
            devtools_watch: None,
            watching_for_menu: false,
            in_floating_window: false,
        }
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn has_live_page(&self) -> bool {
        self.page.is_some()
    }

    pub(crate) fn native_view_id(&self) -> NativeViewId {
        self.native_view_id
    }

    pub(crate) fn native_view_listener(&self, cx: &Context<Self>) -> NativeViewListener {
        let this = cx.weak_entity();
        Rc::new(move |state, window, cx| {
            this.update(cx, |this, cx| this.native_state_changed(state, window, cx))
                .ok();
        })
    }

    pub fn shows_page(&self) -> bool {
        self.native_view_wanted()
            && self.page.is_some()
            && self
                .native_state
                .is_some_and(|state| state.shows_native_view())
    }

    /// A blank tab has nothing for the web view to show, and a web view in front
    /// of the new-tab page would hide it behind a white rectangle.
    fn native_view_wanted(&self) -> bool {
        self.url != BLANK_URL
    }

    fn sync_page_visibility(&self, cx: &App) {
        if let (Some(page), Some(state)) = (&self.page, self.native_state) {
            let visible = state.shows_native_view() && self.native_view_wanted();
            call_page_outside_update(page, cx, move |page| page.set_visible(visible));
        }
    }

    fn native_state_changed(
        &mut self,
        state: NativeViewState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was_showing = self.shows_page();
        self.native_state = Some(state);
        if state.visible {
            self.release_page_task = None;
            if self.page.is_none() && self.error.is_none() {
                self.create_page(window, cx);
            }
        } else if self.page.is_some() && self.release_page_task.is_none() {
            self.schedule_page_release(cx);
        }
        if let Some(page) = &self.page {
            page.set_bounds(self.page_bounds(state));
        }
        self.sync_page_visibility(cx);
        if was_showing != self.shows_page() {
            cx.notify();
        }
    }

    /// Makes the page from a task of its own, outside any update: WebView2
    /// runs a message loop while it starts, which runs GPUI's tasks and window
    /// callbacks, and those cannot reach an app that is being updated.
    fn create_page(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.create_page_task.is_some() {
            return;
        }
        let Some(factory) = page_view_factory(cx) else {
            self.error = Some("The in-IDE browser is not available on this system.".into());
            cx.notify();
            return;
        };
        let turn = cx.default_global::<PageCreationTurn>().0.clone();
        self.create_page_task = Some(cx.spawn_in(window, async move |this, cx| {
            // Taken before the request is read, so the request is what the tab
            // wants once its page can actually be made.
            let creating = turn.lock().await;
            let request = this
                .update(cx, |this, _| this.page_request())
                .ok()
                .flatten();
            let Some(request) = request else {
                this.update(cx, |this, _| this.create_page_task = None).ok();
                return;
            };
            let window = cx.window_handle();
            let page = factory.create(
                &request.url,
                request.bounds,
                request.user_agent,
                window,
                request.events.clone(),
                cx,
            );
            drop(creating);
            let page: Rc<dyn PageView> = match page {
                Ok(page) => Rc::from(page),
                Err(error) => {
                    this.update(cx, |this, cx| this.page_failed(error, cx)).ok();
                    return;
                }
            };
            let calls = this
                .update_in(cx, |this, window, cx| {
                    this.page_created(&page, request, window, cx)
                })
                .ok()
                .flatten();
            if let Some(calls) = calls {
                if let Some(url) = calls.load_url {
                    page.load_url(&url);
                }
                if calls.focus {
                    page.focus();
                }
            }
            // A page the tab did not keep, because it closed meanwhile or now
            // wants another, closes here, outside any update.
        }));
    }

    /// What a page made now needs, or `None` when the tab no longer wants one.
    fn page_request(&self) -> Option<PageRequest> {
        if self.page.is_some() || self.error.is_some() {
            return None;
        }
        let state = self.native_state.filter(|state| state.visible)?;
        Some(PageRequest {
            url: self.url.clone(),
            bounds: self.page_bounds(state),
            user_agent: self.viewport.user_agent(),
            events: self.events.clone(),
        })
    }

    fn page_failed(&mut self, error: anyhow::Error, cx: &mut Context<Self>) {
        self.create_page_task = None;
        log::error!("failed to create the in-IDE browser page: {error:#}");
        crate::mark_unavailable(cx);
        self.error = Some(format!("Could not start the browser: {error}").into());
        cx.notify();
    }

    /// The tab may have moved on while the page was being made: it may now
    /// show another address, need another user agent, or be hidden. Returns
    /// the calls the kept page still needs, or `None` when it is not kept.
    fn page_created(
        &mut self,
        page: &Rc<dyn PageView>,
        request: PageRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<PageCalls> {
        self.create_page_task = None;
        if request.user_agent != self.viewport.user_agent() {
            self.create_page(window, cx);
            return None;
        }
        let calls = PageCalls {
            load_url: (request.url != self.url).then(|| self.url.clone()),
            focus: self.page_focus.is_focused(window),
        };
        if (self.zoom - 1.0).abs() > f64::EPSILON {
            page.set_zoom(self.zoom);
        }
        self.page = Some(page.clone());
        match self.native_state {
            Some(state) if state.visible => {
                if let Some(page) = &self.page {
                    page.set_bounds(self.page_bounds(state));
                }
            }
            _ => {
                if self.release_page_task.is_none() {
                    self.schedule_page_release(cx);
                }
            }
        }
        self.sync_page_visibility(cx);
        cx.notify();
        Some(calls)
    }

    /// Releasing a hidden page frees its web process; the URL stays, and the
    /// page loads again when the tab is next shown.
    fn schedule_page_release(&mut self, cx: &mut Context<Self>) {
        let minutes = BrowserSettings::get_global(cx).unload_hidden_tabs_after_minutes;
        if minutes == 0 {
            return;
        }
        let delay = Duration::from_secs(minutes.min(MAX_UNLOAD_MINUTES).saturating_mul(60));
        self.release_page_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            this.update(cx, |this, cx| this.release_page(cx)).ok();
        }));
    }

    pub(crate) fn release_page(&mut self, cx: &mut Context<Self>) {
        self.release_page_task = None;
        if self.page.is_none() {
            return;
        }
        // Dropping the page would cancel the download, so wait for it.
        if self.download_in_flight() {
            self.schedule_page_release(cx);
            return;
        }
        self.drop_page(cx);
        cx.notify();
    }

    fn download_in_flight(&self) -> bool {
        self.download
            .as_ref()
            .is_some_and(|download| download.succeeded.is_none())
    }

    /// Drops the page, and with it a download it was still running, which
    /// would otherwise stay "in progress" forever.
    fn drop_page(&mut self, cx: &App) -> bool {
        let Some(page) = self.page.take() else {
            return false;
        };
        close_page_outside_update(page, cx);
        self.loading = false;
        if self.download_in_flight() {
            self.download = None;
        }
        true
    }

    pub(crate) fn handle_page_event(
        &mut self,
        event: PageEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            PageEvent::TitleChanged(title) => {
                let title = (!title.trim().is_empty()).then_some(title);
                if title != self.title {
                    self.title = title;
                    cx.emit(BrowserViewEvent::TabChanged);
                }
            }
            PageEvent::UrlChanged(url) => self.page_url_changed(url, window, cx),
            PageEvent::UrlMayHaveChanged => {
                let url = self.page.as_ref().and_then(|page| page.current_url());
                if let Some(url) = url {
                    self.page_url_changed(url, window, cx);
                }
            }
            PageEvent::LoadStarted => self.loading = true,
            PageEvent::LoadFinished => self.loading = false,
            PageEvent::NewWindowRequested(url) => self.open_requested_window(url, window, cx),
            PageEvent::PageClicked => window.focus(&self.page_focus, cx),
            // The menu stays open while the person chooses, so the tools may
            // open well after it does.
            PageEvent::ContextMenuOpened => {
                if !self.watching_for_menu {
                    self.watch_devtools(DEVTOOLS_MENU_CHECKS, true, cx);
                }
            }
            PageEvent::DownloadStarted(path) => {
                self.download = Some(DownloadStatus {
                    path: Some(path),
                    succeeded: None,
                });
            }
            PageEvent::DownloadFinished { path, succeeded } => {
                // macOS never reports the path on completion; keep the one chosen at the start.
                let path = path.or_else(|| {
                    self.download
                        .as_ref()
                        .and_then(|download| download.path.clone())
                });
                self.download = Some(DownloadStatus {
                    path,
                    succeeded: Some(succeeded),
                });
            }
        }
        cx.notify();
    }

    /// The address a page reports being at. Only the web and a blank page are
    /// shown, saved or offered to the system browser; anything else a page
    /// reports is ignored.
    fn page_url_changed(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        if !is_page_url(&url) || url == self.url {
            return;
        }
        self.url = url;
        self.sync_page_visibility(cx);
        if !self.address_bar.focus_handle(cx).is_focused(window) {
            self.show_url_in_address_bar(window, cx);
        }
        cx.emit(BrowserViewEvent::TabChanged);
    }

    /// A page asked for a window of its own. In an editor window the link
    /// becomes a tab; a window with no workspace, such as the floating browser,
    /// follows it in place. Only web addresses are followed either way.
    fn open_requested_window(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        if !is_page_url(&url) {
            log::warn!("ignored a page's request to open a non-web address: {url}");
            return;
        }
        if Workspace::for_window(window, cx).is_none() {
            self.navigate(url, window, cx);
            return;
        }
        // Deferred: opening the tab changes the active item, which tells this
        // view, and it is being updated now.
        window.defer(cx, move |window, cx| {
            if let Some(workspace) = Workspace::for_window(window, cx) {
                workspace.update(cx, |workspace, cx| {
                    crate::open_tab(workspace, url, window, cx)
                });
            }
        });
    }

    fn show_url_in_address_bar(&self, window: &mut Window, cx: &mut Context<Self>) {
        let text = if self.url == BLANK_URL {
            String::new()
        } else {
            self.url.clone()
        };
        self.address_bar
            .update(cx, |editor, cx| editor.set_text(text, window, cx));
    }

    pub fn navigate(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        self.url = url;
        self.error = None;
        self.sync_page_visibility(cx);
        self.show_url_in_address_bar(window, cx);
        if let Some(page) = &self.page {
            let url = self.url.clone();
            call_page_outside_update(page, cx, move |page| page.load_url(&url));
        } else if self.native_state.is_some_and(|state| state.visible) {
            self.create_page(window, cx);
        }
        window.focus(&self.page_focus, cx);
        cx.emit(BrowserViewEvent::TabChanged);
        cx.notify();
    }

    pub(crate) fn confirm_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.address_bar.read(cx).text(cx);
        let search_url = BrowserSettings::get_global(cx).search_url.clone();
        if let Some(url) = resolve_address_input(&input, &search_url) {
            self.navigate(url, window, cx);
        }
    }

    /// Where the developer tools' window belongs. The switch is one for every
    /// tab, since their windows are raised together; the floating browser's
    /// tools always go above it, or they would open out of sight.
    pub(crate) fn devtools_level(&self, cx: &App) -> DevToolsLevel {
        if self.in_floating_window {
            DevToolsLevel::AboveFloatingWindow
        } else if self.devtools_on_top(cx) {
            DevToolsLevel::OnTop
        } else {
            DevToolsLevel::Normal
        }
    }

    /// Whether the developer tools' window is kept above the editor.
    pub(crate) fn devtools_on_top(&self, cx: &App) -> bool {
        cx.try_global::<DevToolsOnTop>()
            .is_some_and(|on_top| on_top.0)
    }

    pub(crate) fn toggle_devtools_on_top(&mut self, cx: &mut Context<Self>) {
        let on_top = !self.devtools_on_top(cx);
        cx.set_global(DevToolsOnTop(on_top));
        let level = self.devtools_level(cx);
        self.with_page(|page| page.set_devtools_level(level));
        cx.notify();
    }

    pub(crate) fn toggle_devtools(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.page.clone() else {
            return;
        };
        // Opening or closing the tools runs WebView2's message loop, so it is
        // done once this update is over.
        cx.spawn(async move |this, cx| {
            if page.toggle_devtools() {
                this.update(cx, |this, cx| {
                    this.watch_devtools(DEVTOOLS_OPEN_CHECKS, false, cx)
                })
                .ok();
            }
        })
        .detach();
    }

    /// The tools' window is made a moment after it is asked for, docked or
    /// not as WebKit last left it, and no webview says when it exists. So it
    /// is looked for a few times: undocked once found, and raised whenever its
    /// level is not the normal one.
    fn watch_devtools(&mut self, checks: usize, from_menu: bool, cx: &mut Context<Self>) {
        self.watching_for_menu = from_menu;
        self.devtools_watch = Some(cx.spawn(async move |this, cx| {
            let mut checks_since_open = 0;
            for _ in 0..checks {
                cx.background_executor()
                    .timer(DEVTOOLS_CHECK_INTERVAL)
                    .await;
                let checked = this.update(cx, |this, cx| {
                    let level = this.devtools_level(cx);
                    let page = this.page.as_ref()?;
                    let open = page.undock_devtools();
                    if level != DevToolsLevel::Normal {
                        page.set_devtools_level(level);
                    }
                    Some((open, level != DevToolsLevel::Normal))
                });
                let Ok(Some((open, raised))) = checked else {
                    break;
                };
                match open {
                    // A window may still be on its way after the tools report
                    // open, so it is raised a few more times.
                    Some(true) => {
                        checks_since_open += 1;
                        if checks_since_open > DEVTOOLS_CHECKS_AFTER_OPEN {
                            break;
                        }
                    }
                    Some(false) => {}
                    None if !raised => break,
                    None => {}
                }
            }
            if from_menu {
                this.update(cx, |this, _| this.watching_for_menu = false)
                    .ok();
            }
        }));
    }

    pub(crate) fn with_page(&self, f: impl FnOnce(&dyn PageView)) {
        if let Some(page) = &self.page {
            f(page.as_ref());
        }
    }

    pub(crate) fn change_zoom(&mut self, zoom: f64, cx: &mut Context<Self>) {
        let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let changed = (zoom - self.zoom).abs() > f64::EPSILON;
        self.zoom = zoom;
        self.with_page(|page| page.set_zoom(self.zoom));
        if changed {
            // The zoom is saved with the tab, which saves when it changes.
            cx.emit(BrowserViewEvent::TabChanged);
        }
        cx.notify();
    }

    pub(crate) fn zoom_in(&mut self, cx: &mut Context<Self>) {
        self.change_zoom(self.zoom + ZOOM_STEP, cx);
    }

    pub(crate) fn zoom_out(&mut self, cx: &mut Context<Self>) {
        self.change_zoom(self.zoom - ZOOM_STEP, cx);
    }

    fn page_bounds(&self, state: NativeViewState) -> gpui::Bounds<gpui::Pixels> {
        viewport_bounds(state.bounds, self.viewport, self.rotated)
    }

    fn relayout_page(&self) {
        if let (Some(page), Some(state)) = (&self.page, self.native_state) {
            page.set_bounds(self.page_bounds(state));
        }
    }

    /// A preset with a different user agent needs a new page: a webview's user
    /// agent is fixed when it is made.
    pub(crate) fn set_viewport(
        &mut self,
        preset: ViewportPreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let user_agent_changed = preset.user_agent() != self.viewport.user_agent();
        self.viewport = preset;
        self.rotated = false;
        if user_agent_changed && self.drop_page(cx) {
            if self.native_state.is_some_and(|state| state.visible) {
                self.create_page(window, cx);
            }
        } else {
            self.relayout_page();
        }
        cx.notify();
    }

    pub(crate) fn rotate_viewport(&mut self, cx: &mut Context<Self>) {
        if self.viewport != ViewportPreset::Responsive {
            self.rotated = !self.rotated;
            self.relayout_page();
            cx.notify();
        }
    }

    pub(crate) fn open_find_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let find_bar = self
            .find_bar
            .get_or_insert_with(|| {
                cx.new(|cx| {
                    let mut editor = Editor::single_line(window, cx);
                    editor.set_placeholder_text("Find in page", window, cx);
                    editor
                })
            })
            .clone();
        window.focus(&find_bar.focus_handle(cx), cx);
        find_bar.update(cx, |editor, cx| {
            editor.select_all(&Default::default(), window, cx)
        });
        cx.notify();
    }

    pub(crate) fn close_find_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find_bar.take().is_some() {
            window.focus(&self.page_focus, cx);
            cx.notify();
        }
    }

    pub(crate) fn find(&self, backwards: bool, cx: &App) {
        let Some(find_bar) = &self.find_bar else {
            return;
        };
        let query = find_bar.read(cx).text(cx);
        if !query.is_empty() {
            self.with_page(|page| page.find(&query, backwards));
        }
    }

    pub(crate) fn dismiss_download(&mut self, cx: &mut Context<Self>) {
        self.download = None;
        cx.notify();
    }

    pub(crate) fn tab_label(&self) -> SharedString {
        if let Some(title) = &self.title {
            return title.clone().into();
        }
        if self.url == BLANK_URL {
            return "New Tab".into();
        }
        self.url
            .split_once("://")
            .map_or(self.url.as_str(), |(_, rest)| rest)
            .trim_end_matches('/')
            .to_string()
            .into()
    }
}

/// The switch that keeps the developer tools above the editor, for this run of
/// the app.
struct DevToolsOnTop(bool);

impl gpui::Global for DevToolsOnTop {}

/// A year. A timer further out than the clock can count to panics, and a
/// setting this large means "never" anyway.
const MAX_UNLOAD_MINUTES: u64 = 365 * 24 * 60;
const DEVTOOLS_CHECK_INTERVAL: Duration = Duration::from_millis(250);
/// About three seconds after the toolbar opens the tools.
const DEVTOOLS_OPEN_CHECKS: usize = 12;
/// About fifteen seconds after the page's context menu opens.
const DEVTOOLS_MENU_CHECKS: usize = 60;
const DEVTOOLS_CHECKS_AFTER_OPEN: usize = 4;
