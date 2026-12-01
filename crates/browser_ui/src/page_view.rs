use anyhow::Result;
use futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use gpui::{App, Bounds, Global, Pixels, Window};
use std::rc::Rc;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// What a page tells its tab. Native callbacks only queue these; the tab reads
/// them on the foreground executor, so a callback can never reenter an entity
/// that is mid-update.
// Only webview pages send these, and Linux has no webview page yet.
#[cfg_attr(
    not(any(target_os = "macos", target_os = "windows", test)),
    allow(dead_code)
)]
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PageEvent {
    TitleChanged(String),
    /// A navigation the webview itself reported.
    UrlChanged(String),
    /// A page's script says its address changed. The script is the page's, so
    /// the message carries no address: the tab asks the webview for its own.
    UrlMayHaveChanged,
    LoadStarted,
    LoadFinished,
    NewWindowRequested(String),
    /// The person clicked into the page, which GPUI cannot see.
    PageClicked,
    /// The page's own context menu opened; one of its items opens the
    /// developer tools without asking GPUI.
    ContextMenuOpened,
    DownloadStarted(std::path::PathBuf),
    DownloadFinished {
        path: Option<std::path::PathBuf>,
        succeeded: bool,
    },
}

/// How high the developer tools' window sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DevToolsLevel {
    Normal,
    /// Above the editor's windows.
    OnTop,
    /// Above a floating browser window, which is itself above the editor's.
    AboveFloatingWindow,
}

/// The sending half of a page's events, shared with its callbacks. A page can
/// post the same message as fast as its script runs, so the kinds that only
/// say "look again" are queued once until the tab has looked.
#[cfg_attr(
    not(any(target_os = "macos", target_os = "windows", test)),
    allow(dead_code)
)]
#[derive(Clone)]
pub(crate) struct PageEvents {
    sender: UnboundedSender<PageEvent>,
    pending: Arc<PendingEvents>,
}

#[derive(Default)]
struct PendingEvents {
    url_check: AtomicBool,
    context_menu: AtomicBool,
}

impl PageEvents {
    pub(crate) fn channel() -> (Self, UnboundedReceiver<PageEvent>) {
        let (sender, receiver) = mpsc::unbounded();
        let events = Self {
            sender,
            pending: Arc::default(),
        };
        (events, receiver)
    }

    fn pending_flag(&self, event: &PageEvent) -> Option<&AtomicBool> {
        match event {
            PageEvent::UrlMayHaveChanged => Some(&self.pending.url_check),
            PageEvent::ContextMenuOpened => Some(&self.pending.context_menu),
            _ => None,
        }
    }

    #[cfg_attr(
        not(any(target_os = "macos", target_os = "windows", test)),
        allow(dead_code)
    )]
    pub(crate) fn send(&self, event: PageEvent) {
        if let Some(flag) = self.pending_flag(&event) {
            if flag.swap(true, Ordering::AcqRel) {
                return;
            }
        }
        // A closed channel only means the tab is gone, and its webview with it.
        self.sender.unbounded_send(event).ok();
    }

    /// The tab is about to act on `event`; a later one may be queued again.
    pub(crate) fn received(&self, event: &PageEvent) {
        if let Some(flag) = self.pending_flag(event) {
            flag.store(false, Ordering::Release);
        }
    }
}

/// One live page: a native webview owned by a browser tab.
pub(crate) trait PageView {
    fn set_bounds(&self, bounds: Bounds<Pixels>);
    fn set_visible(&self, visible: bool);
    fn load_url(&self, url: &str);
    /// The address the webview is showing, as the webview itself reports it.
    fn current_url(&self) -> Option<String>;
    fn reload(&self);
    fn stop(&self);
    fn go_back(&self);
    fn go_forward(&self);
    fn focus(&self);
    fn focus_parent(&self);
    /// Opens or closes the developer tools; true when it opened them.
    fn toggle_devtools(&self) -> bool;
    /// Moves developer tools docked into the page out to their own window,
    /// since docked they are laid out against the whole editor window.
    /// Returns whether they are open, or `None` where that cannot be known.
    fn undock_devtools(&self) -> Option<bool>;
    /// Puts the developer tools' window at `level`.
    fn set_devtools_level(&self, level: DevToolsLevel);
    fn set_zoom(&self, zoom: f64);
    fn find(&self, query: &str, backwards: bool);
    fn print(&self);
    fn clear_browsing_data(&self);
}

/// Makes pages. A global so tests can count what is created without a webview.
pub(crate) trait PageViewFactory {
    fn create(
        &self,
        url: &str,
        bounds: Bounds<Pixels>,
        user_agent: Option<&str>,
        window: &mut Window,
        events: PageEvents,
    ) -> Result<Box<dyn PageView>>;
}

#[derive(Clone)]
pub(crate) struct GlobalPageViewFactory(pub(crate) Rc<dyn PageViewFactory>);

impl Global for GlobalPageViewFactory {}

pub(crate) fn page_view_factory(cx: &App) -> Option<Rc<dyn PageViewFactory>> {
    cx.try_global::<GlobalPageViewFactory>()
        .map(|factory| factory.0.clone())
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) mod fake {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    pub(crate) struct FakePageLog {
        pub(crate) created: Vec<String>,
        pub(crate) loaded: Vec<String>,
        pub(crate) visible: Option<bool>,
        pub(crate) dropped: usize,
        pub(crate) focused: usize,
        pub(crate) zoom: Option<f64>,
        pub(crate) user_agents: Vec<Option<String>>,
        pub(crate) bounds: Option<Bounds<Pixels>>,
        pub(crate) finds: Vec<(String, bool)>,
        pub(crate) devtools_toggles: usize,
        pub(crate) devtools_levels: Vec<DevToolsLevel>,
        /// What `current_url` answers.
        pub(crate) current_url: Option<String>,
        /// What `undock_devtools` answers, and how often it was asked.
        pub(crate) devtools_open: Option<bool>,
        pub(crate) undocks: usize,
    }

    pub(crate) struct FakePageViewFactory {
        pub(crate) log: Rc<RefCell<FakePageLog>>,
        pub(crate) fail: bool,
    }

    struct FakePageView {
        log: Rc<RefCell<FakePageLog>>,
    }

    impl Drop for FakePageView {
        fn drop(&mut self) {
            self.log.borrow_mut().dropped += 1;
        }
    }

    impl PageViewFactory for FakePageViewFactory {
        fn create(
            &self,
            url: &str,
            bounds: Bounds<Pixels>,
            user_agent: Option<&str>,
            _window: &mut Window,
            _events: PageEvents,
        ) -> Result<Box<dyn PageView>> {
            if self.fail {
                anyhow::bail!("no webview runtime");
            }
            let mut log = self.log.borrow_mut();
            log.created.push(url.to_string());
            log.user_agents.push(user_agent.map(str::to_string));
            log.bounds = Some(bounds);
            drop(log);
            Ok(Box::new(FakePageView {
                log: self.log.clone(),
            }))
        }
    }

    impl PageView for FakePageView {
        fn set_bounds(&self, bounds: Bounds<Pixels>) {
            self.log.borrow_mut().bounds = Some(bounds);
        }
        fn set_visible(&self, visible: bool) {
            self.log.borrow_mut().visible = Some(visible);
        }
        fn load_url(&self, url: &str) {
            self.log.borrow_mut().loaded.push(url.to_string());
        }
        fn current_url(&self) -> Option<String> {
            self.log.borrow().current_url.clone()
        }
        fn reload(&self) {}
        fn stop(&self) {}
        fn go_back(&self) {}
        fn go_forward(&self) {}
        fn focus(&self) {
            self.log.borrow_mut().focused += 1;
        }
        fn focus_parent(&self) {}
        fn toggle_devtools(&self) -> bool {
            self.log.borrow_mut().devtools_toggles += 1;
            true
        }
        fn undock_devtools(&self) -> Option<bool> {
            let mut log = self.log.borrow_mut();
            log.undocks += 1;
            log.devtools_open
        }
        fn set_devtools_level(&self, level: DevToolsLevel) {
            self.log.borrow_mut().devtools_levels.push(level);
        }
        fn set_zoom(&self, zoom: f64) {
            self.log.borrow_mut().zoom = Some(zoom);
        }
        fn find(&self, query: &str, backwards: bool) {
            self.log
                .borrow_mut()
                .finds
                .push((query.to_string(), backwards));
        }
        fn print(&self) {}
        fn clear_browsing_data(&self) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queued(receiver: &mut UnboundedReceiver<PageEvent>) -> Vec<PageEvent> {
        std::iter::from_fn(|| receiver.try_recv().ok()).collect()
    }

    #[test]
    fn a_flood_of_look_again_messages_queues_one_of_each_kind() {
        let (events, mut receiver) = PageEvents::channel();
        for _ in 0..1000 {
            events.send(PageEvent::UrlMayHaveChanged);
            events.send(PageEvent::ContextMenuOpened);
        }
        assert_eq!(
            queued(&mut receiver),
            vec![PageEvent::UrlMayHaveChanged, PageEvent::ContextMenuOpened]
        );

        // Once the tab has looked, a later message is news again.
        events.received(&PageEvent::UrlMayHaveChanged);
        events.send(PageEvent::UrlMayHaveChanged);
        events.send(PageEvent::ContextMenuOpened);
        assert_eq!(queued(&mut receiver), vec![PageEvent::UrlMayHaveChanged]);
    }

    #[test]
    fn other_events_are_all_delivered_in_order() {
        let (events, mut receiver) = PageEvents::channel();
        events.send(PageEvent::LoadStarted);
        events.send(PageEvent::UrlChanged("https://a.test/".into()));
        events.send(PageEvent::UrlChanged("https://a.test/".into()));
        events.send(PageEvent::LoadFinished);
        assert_eq!(queued(&mut receiver).len(), 4);
    }

    #[test]
    fn sending_after_the_tab_is_gone_is_harmless() {
        let (events, receiver) = PageEvents::channel();
        drop(receiver);
        events.send(PageEvent::PageClicked);
    }
}
