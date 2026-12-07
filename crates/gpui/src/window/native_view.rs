use crate::{App, Bounds, ContentMask, Hitbox, HitboxBehavior, Pixels, Point, Window};
use collections::FxHashMap;
use std::{
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

/// Identifies a platform-native view (such as a webview) that an element
/// positions inside a GPUI window.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct NativeViewId(u64);

impl NativeViewId {
    /// Allocates an id that is unique for the lifetime of the process.
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

impl Default for NativeViewId {
    fn default() -> Self {
        Self::new()
    }
}

/// Where a native view should be and whether it may be shown, as decided once
/// a whole frame has been laid out.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct NativeViewState {
    /// The part of the view's bounds that is not clipped away, in window coordinates.
    pub bounds: Bounds<Pixels>,
    /// False when the view was not drawn this frame (its tab is hidden, its pane
    /// closed) or when it is clipped away entirely.
    pub visible: bool,
    /// True when something GPUI draws on top of the view (a menu, modal, toast,
    /// tooltip or a drag) overlaps it. Native views sit above GPUI's layer, so
    /// the owner has to hide the view to let that content be seen.
    pub occluded: bool,
}

impl NativeViewState {
    /// Whether the native view itself should be on screen.
    pub fn shows_native_view(&self) -> bool {
        self.visible && !self.occluded
    }
}

/// Called after a frame with the view's new state, only when it changed.
pub type NativeViewListener = Rc<dyn Fn(NativeViewState, &mut Window, &mut App)>;

#[derive(Clone)]
pub(crate) struct NativeViewRequest {
    pub(crate) id: NativeViewId,
    pub(crate) bounds: Bounds<Pixels>,
    pub(crate) content_mask: ContentMask<Pixels>,
    /// How many hitboxes the frame held when the view was inserted. Every
    /// hitbox after this one was drawn later, so it sits on top of the view.
    pub(crate) hitbox_index: usize,
    pub(crate) listener: NativeViewListener,
}

/// What, besides hitboxes, is drawn on top of everything else this frame.
pub(crate) struct FrameOverlays {
    pub(crate) tooltip: Option<Bounds<Pixels>>,
    pub(crate) drag_active: bool,
}

pub(crate) fn compute_native_view_state(
    request: &NativeViewRequest,
    hitboxes: &[Hitbox],
    overlays: &FrameOverlays,
) -> NativeViewState {
    let bounds = request.bounds.intersect(&request.content_mask.bounds);
    let visible = !bounds.is_empty();
    let covers = |other: Bounds<Pixels>| !other.intersect(&bounds).is_empty();
    let occluded = visible
        && (overlays.drag_active
            || overlays.tooltip.is_some_and(covers)
            || hitboxes
                .get(request.hitbox_index..)
                .unwrap_or_default()
                .iter()
                // Layers that let the mouse through (drop targets, drag
                // trackers spanning the workspace) draw nothing over the view;
                // menus, popovers and modals all block the mouse.
                .filter(|hitbox| hitbox.visible && hitbox.behavior != HitboxBehavior::Normal)
                .any(|hitbox| covers(hitbox.bounds.intersect(&hitbox.content_mask.bounds))));
    NativeViewState {
        bounds,
        visible,
        occluded,
    }
}

/// Moves a tooltip off the native views where it fits elsewhere in the window:
/// above the mouse, to its left, or both. Native views are drawn above GPUI,
/// so a tooltip over one would hide the whole view for as long as it shows.
/// Where no such place exists the tooltip keeps its place.
pub(crate) fn place_tooltip_off_native_views(
    tooltip: Bounds<Pixels>,
    mouse_position: Point<Pixels>,
    window: Bounds<Pixels>,
    native_views: impl Iterator<Item = Bounds<Pixels>> + Clone,
) -> Bounds<Pixels> {
    let covers_a_view = |candidate: &Bounds<Pixels>| {
        native_views
            .clone()
            .any(|view| !view.intersect(candidate).is_empty())
    };
    if !covers_a_view(&tooltip) {
        return tooltip;
    }
    let above = mouse_position.y - tooltip.size.height - Pixels(1.);
    let left = mouse_position.x - tooltip.size.width - Pixels(1.);
    let candidates = [
        Point::new(tooltip.origin.x, above),
        Point::new(left, tooltip.origin.y),
        Point::new(left, above),
    ];
    candidates
        .into_iter()
        .map(|origin| Bounds::new(origin, tooltip.size))
        .find(|candidate| {
            candidate.origin.x >= window.left()
                && candidate.origin.y >= window.top()
                && candidate.right() <= window.right()
                && candidate.bottom() <= window.bottom()
                && !covers_a_view(candidate)
        })
        .unwrap_or(tooltip)
}

#[derive(Default)]
pub(crate) struct NativeViewHost {
    states: FxHashMap<NativeViewId, (NativeViewState, NativeViewListener)>,
}

impl NativeViewHost {
    /// Records the states of this frame's views and returns the listener calls
    /// owed for every state that changed, including views no longer drawn.
    pub(crate) fn update(
        &mut self,
        requests: &[NativeViewRequest],
        hitboxes: &[Hitbox],
        overlays: &FrameOverlays,
    ) -> Vec<(NativeViewListener, NativeViewState)> {
        let mut changes = Vec::new();
        let mut next_states = FxHashMap::default();
        for request in requests {
            let state = compute_native_view_state(request, hitboxes, overlays);
            let changed = self
                .states
                .get(&request.id)
                .is_none_or(|(previous, _)| *previous != state);
            if changed {
                changes.push((request.listener.clone(), state));
            }
            next_states.insert(request.id, (state, request.listener.clone()));
        }
        for (id, (state, listener)) in self.states.drain() {
            if !next_states.contains_key(&id) && state.visible {
                changes.push((
                    listener,
                    NativeViewState {
                        visible: false,
                        occluded: false,
                        ..state
                    },
                ));
            }
        }
        self.states = next_states;
        changes
    }

    /// Whether the point is over a native view that is on screen. GPUI must not
    /// set the cursor there, or it would fight the view's own cursor.
    pub(crate) fn shows_native_view_at(&self, point: Point<Pixels>) -> bool {
        self.states
            .values()
            .any(|(state, _)| state.shows_native_view() && state.bounds.contains(&point))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
        StatefulInteractiveElement as _, Styled as _, TestAppContext, canvas, div, point,
        prelude::FluentBuilder as _, px, size,
    };
    use std::cell::RefCell;

    struct Host {
        id: NativeViewId,
        log: Rc<RefCell<Vec<NativeViewState>>>,
        show_view: bool,
        overlay: Option<Bounds<Pixels>>,
        yielding_overlay: bool,
        hidden_overlay: bool,
        passthrough_layer: bool,
        clip_away: bool,
        invisible: bool,
    }

    impl Render for Host {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let id = self.id;
            let log = self.log.clone();
            let listener: NativeViewListener =
                Rc::new(move |state, _window, _cx| log.borrow_mut().push(state));
            div()
                .size_full()
                .relative()
                .child(
                    div()
                        .id("content")
                        .absolute()
                        .left(px(10.))
                        .top(px(10.))
                        .size(px(100.))
                        .when(self.clip_away, |this| this.w(px(0.)))
                        .when(self.invisible, |this| this.invisible())
                        .overflow_hidden()
                        .when(self.show_view, |this| {
                            this.child(
                                canvas(
                                    move |bounds, window, _cx| {
                                        window.insert_native_view(id, bounds, listener)
                                    },
                                    |_, _, _, _| {},
                                )
                                .size(px(100.)),
                            )
                        }),
                )
                .when_some(self.overlay, |this, overlay| {
                    this.child(
                        div()
                            .id("overlay")
                            .absolute()
                            .left(overlay.origin.x)
                            .top(overlay.origin.y)
                            .size(overlay.size.width)
                            .h(overlay.size.height)
                            .occlude()
                            .when(self.yielding_overlay, |this| this.yield_to_native_views()),
                    )
                })
                .when(self.passthrough_layer, |this| {
                    this.child(
                        div()
                            .absolute()
                            .size_full()
                            .on_mouse_up(crate::MouseButton::Left, |_, _, _| {}),
                    )
                })
                .when(self.hidden_overlay, |this| {
                    this.child(
                        div()
                            .id("hidden-overlay")
                            .invisible()
                            .absolute()
                            .inset_0()
                            .on_click(|_, _, _| {})
                            .child(div().id("hidden-child").size_full().occlude()),
                    )
                })
        }
    }

    fn new_host(cx: &mut TestAppContext) -> (crate::Entity<Host>, &mut crate::VisualTestContext) {
        cx.add_window_view(|_, _| Host {
            id: NativeViewId::new(),
            log: Rc::default(),
            show_view: true,
            overlay: None,
            yielding_overlay: false,
            hidden_overlay: false,
            passthrough_layer: false,
            clip_away: false,
            invisible: false,
        })
    }

    fn last_state(
        host: &crate::Entity<Host>,
        cx: &mut crate::VisualTestContext,
    ) -> NativeViewState {
        host.read_with(cx, |host, _| {
            *host.log.borrow().last().expect("listener was never called")
        })
    }

    #[crate::test]
    fn a_drawn_view_is_visible_and_not_occluded(cx: &mut TestAppContext) {
        let (host, cx) = new_host(cx);
        cx.run_until_parked();
        let state = last_state(&host, cx);
        assert!(state.visible);
        assert!(!state.occluded);
        assert_eq!(state.bounds.size, size(px(100.), px(100.)));
    }

    #[crate::test]
    fn a_view_no_longer_drawn_becomes_invisible(cx: &mut TestAppContext) {
        let (host, cx) = new_host(cx);
        cx.run_until_parked();
        host.update(cx, |host, cx| {
            host.show_view = false;
            cx.notify();
        });
        cx.run_until_parked();
        assert!(!last_state(&host, cx).visible);
    }

    #[crate::test]
    fn a_later_hitbox_overlapping_the_view_occludes_it(cx: &mut TestAppContext) {
        let (host, cx) = new_host(cx);
        host.update(cx, |host, cx| {
            host.overlay = Some(Bounds::new(point(px(50.), px(50.)), size(px(20.), px(20.))));
            cx.notify();
        });
        cx.run_until_parked();
        let state = last_state(&host, cx);
        assert!(state.visible);
        assert!(state.occluded);
    }

    #[crate::test]
    fn an_element_that_yields_to_native_views_does_not_occlude_them(cx: &mut TestAppContext) {
        let (host, cx) = new_host(cx);
        host.update(cx, |host, cx| {
            host.overlay = Some(Bounds::new(point(px(50.), px(50.)), size(px(20.), px(20.))));
            host.yielding_overlay = true;
            cx.notify();
        });
        cx.run_until_parked();
        assert!(
            last_state(&host, cx).shows_native_view(),
            "a control that yields must not hide the view it overlaps"
        );
    }

    #[crate::test]
    fn an_invisible_element_over_the_view_does_not_occlude_it(cx: &mut TestAppContext) {
        let (host, cx) = new_host(cx);
        host.update(cx, |host, cx| {
            host.hidden_overlay = true;
            cx.notify();
        });
        cx.run_until_parked();
        assert!(last_state(&host, cx).shows_native_view());
    }

    #[crate::test]
    fn a_layer_that_lets_the_mouse_through_does_not_occlude(cx: &mut TestAppContext) {
        let (host, cx) = new_host(cx);
        host.update(cx, |host, cx| {
            host.passthrough_layer = true;
            cx.notify();
        });
        cx.run_until_parked();
        assert!(last_state(&host, cx).shows_native_view());
    }

    #[crate::test]
    fn a_later_hitbox_that_only_touches_the_edge_does_not_occlude(cx: &mut TestAppContext) {
        let (host, cx) = new_host(cx);
        host.update(cx, |host, cx| {
            host.overlay = Some(Bounds::new(
                point(px(110.), px(10.)),
                size(px(20.), px(20.)),
            ));
            cx.notify();
        });
        cx.run_until_parked();
        assert!(!last_state(&host, cx).occluded);
    }

    #[crate::test]
    fn closing_the_overlay_shows_the_view_again(cx: &mut TestAppContext) {
        let (host, cx) = new_host(cx);
        host.update(cx, |host, cx| {
            host.overlay = Some(Bounds::new(point(px(50.), px(50.)), size(px(20.), px(20.))));
            cx.notify();
        });
        cx.run_until_parked();
        host.update(cx, |host, cx| {
            host.overlay = None;
            cx.notify();
        });
        cx.run_until_parked();
        assert!(last_state(&host, cx).shows_native_view());
    }

    #[crate::test]
    fn a_view_clipped_away_is_invisible(cx: &mut TestAppContext) {
        let (host, cx) = new_host(cx);
        host.update(cx, |host, cx| {
            host.clip_away = true;
            cx.notify();
        });
        cx.run_until_parked();
        assert!(!last_state(&host, cx).visible);
    }

    #[crate::test]
    fn an_unchanged_state_is_not_reported_twice(cx: &mut TestAppContext) {
        let (host, cx) = new_host(cx);
        cx.run_until_parked();
        host.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        let calls = host.read_with(cx, |host, _| host.log.borrow().len());
        assert_eq!(calls, 1);
    }

    #[crate::test]
    fn a_drag_occludes_the_view(cx: &mut TestAppContext) {
        let (host, cx) = new_host(cx);
        cx.run_until_parked();
        cx.update(|window, cx| {
            cx.active_drag = Some(crate::AnyDrag {
                view: cx.new(|_| crate::EmptyView).into(),
                value: std::sync::Arc::new(()),
                cursor_offset: point(px(0.), px(0.)),
                cursor_style: None,
            });
            window.refresh();
        });
        cx.run_until_parked();
        assert!(last_state(&host, cx).occluded);
    }

    struct CachedParent {
        child: crate::Entity<Host>,
        extra_hitbox_before_child: bool,
    }

    impl Render for CachedParent {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .relative()
                .when(self.extra_hitbox_before_child, |this| {
                    this.child(
                        div()
                            .id("extra")
                            .absolute()
                            .left(px(50.))
                            .top(px(50.))
                            .size(px(20.))
                            .occlude(),
                    )
                })
                .child(
                    crate::AnyView::from(self.child.clone())
                        .cached(crate::StyleRefinement::default().size_full()),
                )
                .child(div().id("sibling").size(px(10.)))
        }
    }

    #[crate::test]
    fn a_view_inside_a_reused_cached_subtree_stays_visible(cx: &mut TestAppContext) {
        let (parent, cx) = cx.add_window_view(|_, cx| CachedParent {
            child: cx.new(|_| Host {
                id: NativeViewId::new(),
                log: Rc::default(),
                show_view: true,
                overlay: None,
                yielding_overlay: false,
                hidden_overlay: false,
                passthrough_layer: false,
                clip_away: false,
                invisible: false,
            }),
            extra_hitbox_before_child: false,
        });
        cx.run_until_parked();
        let child = parent.read_with(cx, |parent, _| parent.child.clone());
        parent.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        let log = child.read_with(cx, |host, _| host.log.borrow().clone());
        assert_eq!(
            log.len(),
            1,
            "reusing the cached subtree must not report a change"
        );
        assert!(log[0].visible);
    }

    #[crate::test]
    fn a_view_under_an_invisible_element_counts_as_not_drawn(cx: &mut TestAppContext) {
        let (host, cx) = new_host(cx);
        cx.run_until_parked();
        assert!(last_state(&host, cx).visible);
        host.update(cx, |host, cx| {
            host.invisible = true;
            cx.notify();
        });
        cx.run_until_parked();
        assert!(!last_state(&host, cx).visible);
    }

    #[crate::test]
    fn the_cursor_is_left_alone_over_a_shown_view_only(cx: &mut TestAppContext) {
        let (host, cx) = new_host(cx);
        cx.run_until_parked();
        let over_view = |cx: &mut crate::VisualTestContext, x: f32, y: f32| {
            cx.update(|window, _| {
                window
                    .native_view_host
                    .shows_native_view_at(point(px(x), px(y)))
            })
        };
        assert!(over_view(cx, 20., 20.), "an uncovered part of the view");
        assert!(!over_view(cx, 200., 200.), "outside the view");
        host.update(cx, |host, cx| {
            host.show_view = false;
            cx.notify();
        });
        cx.run_until_parked();
        assert!(!over_view(cx, 20., 20.), "a view no longer drawn");
    }

    #[crate::test]
    fn a_covered_view_does_not_claim_the_cursor(cx: &mut TestAppContext) {
        let (host, cx) = new_host(cx);
        host.update(cx, |host, cx| {
            host.overlay = Some(rect(0., 0., 300., 300.));
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.update(|window, _| {
            !window
                .native_view_host
                .shows_native_view_at(point(px(20.), px(20.)))
        }));
    }

    #[crate::test]
    fn a_hitbox_before_a_reused_subtree_does_not_occlude_its_view(cx: &mut TestAppContext) {
        let (parent, cx) = cx.add_window_view(|_, cx| CachedParent {
            child: cx.new(|_| Host {
                id: NativeViewId::new(),
                log: Rc::default(),
                show_view: true,
                overlay: None,
                yielding_overlay: false,
                hidden_overlay: false,
                passthrough_layer: false,
                clip_away: false,
                invisible: false,
            }),
            extra_hitbox_before_child: false,
        });
        cx.run_until_parked();
        let child = parent.read_with(cx, |parent, _| parent.child.clone());
        parent.update(cx, |parent, cx| {
            // The hitbox is drawn before the view, so it sits below it, and the
            // reused child's hitboxes now start one index later.
            parent.extra_hitbox_before_child = true;
            cx.notify();
        });
        cx.run_until_parked();
        let log = child.read_with(cx, |host, _| host.log.borrow().clone());
        assert!(
            log.iter().all(|state| !state.occluded),
            "a hitbox drawn before the view was taken for one drawn over it: {log:?}"
        );
    }

    struct FixedSizeTooltip;

    impl Render for FixedSizeTooltip {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().w(px(40.)).h(px(30.))
        }
    }

    struct TooltipHost;

    impl Render for TooltipHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let listener: NativeViewListener = Rc::new(|_, _, _| {});
            div()
                .size_full()
                .relative()
                .child(
                    div().absolute().left(px(0.)).top(px(100.)).child(
                        canvas(
                            move |bounds, window, _cx| {
                                window.insert_native_view(NativeViewId::new(), bounds, listener)
                            },
                            |_, _, _, _| {},
                        )
                        .size(px(300.)),
                    ),
                )
                .child(
                    div()
                        .id("button")
                        .absolute()
                        .left(px(100.))
                        .top(px(80.))
                        .w(px(20.))
                        .h(px(10.))
                        .tooltip(|_, cx| cx.new(|_| FixedSizeTooltip).into()),
                )
        }
    }

    #[crate::test]
    fn a_shown_tooltip_is_placed_off_the_native_view(cx: &mut TestAppContext) {
        let (_host, cx) = cx.add_window_view(|_, _| TooltipHost);
        cx.run_until_parked();
        cx.simulate_mouse_move(point(px(110.), px(85.)), None, crate::Modifiers::default());
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(500));
        cx.run_until_parked();
        let placed = cx
            .update(|window, _| window.tooltip_bounds.as_ref().map(|tooltip| tooltip.bounds))
            .expect("the tooltip never showed");
        // Below the mouse it would sit over the view; above it, it does not.
        assert_eq!(placed, rect(111., 54., 40., 30.));
    }

    fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    #[test]
    fn a_tooltip_clear_of_every_view_keeps_its_place() {
        let tooltip = rect(10., 21., 50., 20.);
        let placed = place_tooltip_off_native_views(
            tooltip,
            point(px(9.), px(20.)),
            rect(0., 0., 400., 400.),
            [rect(0., 100., 400., 300.)].into_iter(),
        );
        assert_eq!(placed, tooltip);
    }

    #[test]
    fn a_tooltip_below_a_toolbar_button_moves_above_it_off_the_page() {
        // A toolbar button just above the page: the tooltip would hang over it.
        let placed = place_tooltip_off_native_views(
            rect(301., 91., 120., 24.),
            point(px(300.), px(90.)),
            rect(0., 0., 600., 400.),
            [rect(0., 100., 600., 300.)].into_iter(),
        );
        assert_eq!(placed, rect(301., 65., 120., 24.));
    }

    #[test]
    fn a_tooltip_beside_a_view_moves_to_the_left_of_the_mouse() {
        // A button left of a page that starts at the top of the window.
        let placed = place_tooltip_off_native_views(
            rect(91., 11., 50., 20.),
            point(px(90.), px(10.)),
            rect(0., 0., 400., 400.),
            [rect(100., 0., 300., 400.)].into_iter(),
        );
        assert_eq!(placed, rect(39., 11., 50., 20.));
    }

    #[test]
    fn a_tooltip_with_nowhere_else_to_go_keeps_its_place() {
        let tooltip = rect(11., 11., 50., 20.);
        let placed = place_tooltip_off_native_views(
            tooltip,
            point(px(10.), px(10.)),
            rect(0., 0., 400., 400.),
            [rect(0., 0., 400., 400.)].into_iter(),
        );
        assert_eq!(placed, tooltip);
    }
}
