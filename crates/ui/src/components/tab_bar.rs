use gpui::{AnyElement, ScrollHandle};
use smallvec::SmallVec;

use crate::Tab;
use crate::design_metrics::tab as metrics;
use crate::prelude::*;

#[derive(IntoElement, RegisterComponent)]
pub struct TabBar {
    id: ElementId,
    start_children: SmallVec<[AnyElement; 2]>,
    children: SmallVec<[AnyElement; 2]>,
    end_children: SmallVec<[AnyElement; 2]>,
    scroll_handle: Option<ScrollHandle>,
    compact: bool,
}

impl TabBar {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            start_children: SmallVec::new(),
            children: SmallVec::new(),
            end_children: SmallVec::new(),
            scroll_handle: None,
            compact: false,
        }
    }

    /// The shorter bar of the floating window: 36 high with 26-high tabs, which
    /// are [`Tab::compact`] too.
    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    pub fn track_scroll(mut self, scroll_handle: &ScrollHandle) -> Self {
        self.scroll_handle = Some(scroll_handle.clone());
        self
    }

    pub fn start_children_mut(&mut self) -> &mut SmallVec<[AnyElement; 2]> {
        &mut self.start_children
    }

    pub fn start_child(mut self, start_child: impl IntoElement) -> Self
    where
        Self: Sized,
    {
        self.start_children_mut()
            .push(start_child.into_element().into_any());
        self
    }

    pub fn start_children(
        mut self,
        start_children: impl IntoIterator<Item = impl IntoElement>,
    ) -> Self
    where
        Self: Sized,
    {
        self.start_children_mut().extend(
            start_children
                .into_iter()
                .map(|child| child.into_any_element()),
        );
        self
    }

    pub fn end_children_mut(&mut self) -> &mut SmallVec<[AnyElement; 2]> {
        &mut self.end_children
    }

    pub fn end_child(mut self, end_child: impl IntoElement) -> Self
    where
        Self: Sized,
    {
        self.end_children_mut()
            .push(end_child.into_element().into_any());
        self
    }

    pub fn end_children(mut self, end_children: impl IntoIterator<Item = impl IntoElement>) -> Self
    where
        Self: Sized,
    {
        self.end_children_mut().extend(
            end_children
                .into_iter()
                .map(|child| child.into_any_element()),
        );
        self
    }
}

impl ParentElement for TabBar {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements)
    }
}

impl RenderOnce for TabBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        div()
            .id(self.id)
            .debug_selector(|| "TAB_BAR".to_string())
            .group("tab_bar")
            .flex()
            .flex_none()
            .w_full()
            .h(if self.compact {
                px(metrics::COMPACT_BAR_HEIGHT)
            } else {
                Tab::container_height(cx)
            })
            .bg(cx.theme().colors().tab_bar_background)
            .when(!self.start_children.is_empty(), |this| {
                this.child(
                    h_flex()
                        .flex_none()
                        .gap(DynamicSpacing::Base04.rems(cx))
                        .when(!self.compact, |this| {
                            this.px(DynamicSpacing::Base06.rems(cx))
                        })
                        .when(self.compact, |this| {
                            this.px(px(metrics::COMPACT_BAR_PADDING_X))
                        })
                        .border_b_1()
                        .border_color(cx.theme().colors().border)
                        .children(self.start_children),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .h_full()
                    .overflow_x_hidden()
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .border_b_1()
                            .border_color(cx.theme().colors().border),
                    )
                    .child(
                        h_flex()
                            .id("tabs")
                            .flex_grow()
                            .when(self.compact, |this| {
                                this.gap(px(metrics::COMPACT_GAP))
                                    .px(px(metrics::COMPACT_BAR_PADDING_X))
                            })
                            .overflow_x_scroll()
                            .when_some(self.scroll_handle, |cx, scroll_handle| {
                                cx.track_scroll(&scroll_handle)
                            })
                            .children(self.children),
                    ),
            )
            .when(!self.end_children.is_empty(), |this| {
                this.child(
                    h_flex()
                        .flex_none()
                        .gap(DynamicSpacing::Base04.rems(cx))
                        .when(!self.compact, |this| {
                            this.px(DynamicSpacing::Base06.rems(cx))
                        })
                        .when(self.compact, |this| {
                            this.px(px(metrics::COMPACT_BAR_PADDING_X))
                        })
                        .border_color(cx.theme().colors().border)
                        .border_b_1()
                        .children(self.end_children),
                )
            })
    }
}

impl Component for TabBar {
    fn scope() -> ComponentScope {
        ComponentScope::Navigation
    }

    fn name() -> &'static str {
        "TabBar"
    }

    fn description() -> Option<&'static str> {
        Some("A horizontal bar containing tabs for navigation between different views or sections.")
    }

    fn preview(_window: &mut Window, _cx: &mut App) -> Option<AnyElement> {
        Some(
            v_flex()
                .gap_6()
                .children(vec![
                    example_group_with_title(
                        "Basic Usage",
                        vec![
                            single_example(
                                "Empty TabBar",
                                TabBar::new("empty_tab_bar").into_any_element(),
                            ),
                            single_example(
                                "With Tabs",
                                TabBar::new("tab_bar_with_tabs")
                                    .child(Tab::new("tab1"))
                                    .child(Tab::new("tab2"))
                                    .child(Tab::new("tab3"))
                                    .into_any_element(),
                            ),
                        ],
                    ),
                    example_group_with_title(
                        "Compact",
                        vec![single_example(
                            "Floating window strip",
                            TabBar::new("compact_tab_bar")
                                .compact()
                                .child(
                                    Tab::new("compact_tab1")
                                        .compact()
                                        .toggle_state(true)
                                        .child("Terminal"),
                                )
                                .child(Tab::new("compact_tab2").compact().child("Logs"))
                                .into_any_element(),
                        )],
                    ),
                    example_group_with_title(
                        "With Start and End Children",
                        vec![single_example(
                            "Full TabBar",
                            TabBar::new("full_tab_bar")
                                .start_child(Button::new("start_button", "Start"))
                                .child(Tab::new("tab1"))
                                .child(Tab::new("tab2"))
                                .child(Tab::new("tab3"))
                                .end_child(Button::new("end_button", "End"))
                                .into_any_element(),
                        )],
                    ),
                ])
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::styles::test_support::use_appearance;
    use gpui::TestAppContext;

    struct Bar {
        compact: bool,
    }

    impl Render for Bar {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let compact = self.compact;
            let tab = |id: &'static str, label: &'static str| {
                Tab::new(id)
                    .toggle_state(id == "first")
                    .when(compact, |tab| tab.compact())
                    .child(label)
            };
            div().w(px(400.)).child(
                TabBar::new("bar")
                    .when(compact, |bar| bar.compact())
                    .child(tab("first", "Terminal"))
                    .child(tab("second", "Logs")),
            )
        }
    }

    fn heights(compact: bool, cx: &mut TestAppContext) -> (Pixels, Pixels) {
        cx.update(|cx| use_appearance(cx, theme::Appearance::Dark));
        let (_, cx) = cx.add_window_view(|_, _| Bar { compact });
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let bar = cx.debug_bounds("TAB_BAR").expect("the bar is drawn");
        let pill = cx
            .debug_bounds("TAB_ACTIVE_FILL")
            .expect("the tab is drawn");
        (bar.size.height, pill.size.height)
    }

    #[gpui::test]
    fn the_regular_bar_is_40_high_with_30_high_tabs(cx: &mut TestAppContext) {
        assert_eq!(heights(false, cx), (px(40.), px(30.)));
    }

    #[gpui::test]
    fn the_compact_bar_is_36_high_with_26_high_tabs(cx: &mut TestAppContext) {
        assert_eq!(heights(true, cx), (px(36.), px(26.)));
    }
}
