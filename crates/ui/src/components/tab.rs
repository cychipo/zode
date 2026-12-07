use std::cmp::Ordering;

use gpui::{AnyElement, Hsla, IntoElement, Stateful};
use smallvec::SmallVec;

use crate::IconButtonShape;
use crate::design_metrics::tab as metrics;
use crate::prelude::*;

const START_TAB_SLOT_SIZE: Pixels = px(12.);
const END_TAB_SLOT_SIZE: Pixels = px(14.);

/// The corner radius every tab in the app is drawn with, for any tab-like
/// surface outside [`Tab`] that has to match it.
pub const TAB_CORNER_RADIUS: Pixels = px(metrics::RADIUS);

/// The position of a [`Tab`] within a list of tabs.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum TabPosition {
    /// The tab is first in the list.
    First,

    /// The tab is in the middle of the list (i.e., it is not the first or last tab).
    ///
    /// The [`Ordering`] is where this tab is positioned with respect to the selected tab.
    Middle(Ordering),

    /// The tab is last in the list.
    Last,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum TabCloseSide {
    Start,
    End,
}

#[derive(IntoElement, RegisterComponent)]
pub struct Tab {
    div: Stateful<Div>,
    selected: bool,
    position: TabPosition,
    close_side: TabCloseSide,
    start_slot: Option<AnyElement>,
    end_slot: Option<AnyElement>,
    compact: bool,
    children: SmallVec<[AnyElement; 2]>,
}

impl Tab {
    pub fn new(id: impl Into<ElementId>) -> Self {
        let id = id.into();
        Self {
            div: div()
                .id(id.clone())
                .debug_selector(|| format!("TAB-{}", id)),
            selected: false,
            position: TabPosition::First,
            close_side: TabCloseSide::End,
            start_slot: None,
            end_slot: None,
            compact: false,
            children: SmallVec::new(),
        }
    }

    /// A 26-high pill for a [`TabBar::compact`](crate::TabBar::compact).
    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    pub fn position(mut self, position: TabPosition) -> Self {
        self.position = position;
        self
    }

    pub fn close_side(mut self, close_side: TabCloseSide) -> Self {
        self.close_side = close_side;
        self
    }

    pub fn start_slot<E: IntoElement>(mut self, element: impl Into<Option<E>>) -> Self {
        self.start_slot = element.into().map(IntoElement::into_any_element);
        self
    }

    pub fn end_slot<E: IntoElement>(mut self, element: impl Into<Option<E>>) -> Self {
        self.end_slot = element.into().map(IntoElement::into_any_element);
        self
    }

    /// The height inside the bar's bottom border.
    pub fn content_height(cx: &App) -> Pixels {
        Tab::container_height(cx) - px(1.)
    }

    /// The height of the tab bar, and of every panel header that lines up with it.
    pub fn container_height(cx: &App) -> Pixels {
        DynamicSpacing::Base40.px(cx)
    }
}

impl InteractiveElement for Tab {
    fn interactivity(&mut self) -> &mut gpui::Interactivity {
        self.div.interactivity()
    }
}

impl StatefulInteractiveElement for Tab {}

impl Toggleable for Tab {
    fn toggle_state(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
}

impl ParentElement for Tab {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements)
    }
}

/// What a tab draws in one state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TabColors {
    pub fill: Hsla,
    pub border: Hsla,
    pub text: Hsla,
    pub hover_fill: Hsla,
    pub hover_text: Hsla,
    /// The line along the top edge; only the active tab carries one.
    pub highlight: Option<Hsla>,
}

impl TabColors {
    pub(crate) fn resolve(selected: bool, cx: &App) -> Self {
        let colors = cx.theme().colors();
        if selected {
            Self {
                fill: colors.tab_active_background,
                border: colors.border_selected,
                text: colors.text,
                hover_fill: colors.tab_active_background,
                hover_text: colors.text,
                highlight: Some(crate::brand_raised_highlight(cx)),
            }
        } else {
            Self {
                fill: colors.tab_inactive_background,
                border: gpui::transparent_black(),
                text: colors.text_muted,
                hover_fill: colors.panel_background,
                hover_text: colors.text,
                highlight: None,
            }
        }
    }
}

impl RenderOnce for Tab {
    #[allow(refining_impl_trait)]
    fn render(self, _: &mut Window, cx: &mut App) -> Stateful<Div> {
        let colors = TabColors::resolve(self.selected, cx);
        let has_start_slot = self.start_slot.is_some();
        let has_end_slot = self.end_slot.is_some();

        let start_slot = has_start_slot.then(|| {
            h_flex()
                .size(START_TAB_SLOT_SIZE)
                .justify_center()
                .children(self.start_slot)
        });
        let end_slot = has_end_slot.then(|| {
            h_flex()
                .size(END_TAB_SLOT_SIZE)
                .justify_center()
                .children(self.end_slot)
        });
        let (leading_slot, trailing_slot) = match self.close_side {
            TabCloseSide::End => (start_slot, end_slot),
            TabCloseSide::Start => (end_slot, start_slot),
        };
        let leading_padding = if self.close_side == TabCloseSide::Start && has_end_slot {
            metrics::PADDING_WITH_CLOSE
        } else {
            metrics::PADDING
        };
        let trailing_padding = if self.close_side == TabCloseSide::End && has_end_slot {
            metrics::PADDING_WITH_CLOSE
        } else {
            metrics::PADDING
        };

        // Half the gap between tabs on each side, so neighbours sit `GAP` apart and
        // the first one still clears the bar's edge.
        let inset = px(metrics::GAP / 2.);
        let compact = self.compact;
        let (pill_height, pill_radius, pill_gap) = if compact {
            (
                px(metrics::COMPACT_HEIGHT),
                px(metrics::COMPACT_RADIUS),
                px(metrics::CONTENT_GAP),
            )
        } else {
            (px(metrics::HEIGHT), TAB_CORNER_RADIUS, px(metrics::GAP))
        };
        let (leading_padding, trailing_padding) = if compact {
            (
                px(metrics::COMPACT_PADDING),
                px(metrics::COMPACT_PADDING - if has_end_slot { 4. } else { 0. }),
            )
        } else {
            (px(leading_padding), px(trailing_padding))
        };
        self.div
            .h(if compact {
                px(metrics::COMPACT_BAR_HEIGHT)
            } else {
                Tab::container_height(cx)
            })
            .flex()
            .items_center()
            .flex_none()
            // A compact bar spaces its tabs itself.
            .when(!compact, |this| this.px(inset))
            .when(self.position == TabPosition::First && !compact, |this| {
                this.pl(inset * 2.)
            })
            .cursor_pointer()
            .child(
                h_flex()
                    .group("")
                    .relative()
                    .h(pill_height)
                    .pl(leading_padding)
                    .pr(trailing_padding)
                    .gap(pill_gap)
                    .rounded(pill_radius)
                    .when(compact, |content| {
                        content
                            .text_size(rems_from_px(metrics::COMPACT_TEXT_SIZE))
                            .font_weight(gpui::FontWeight::MEDIUM)
                    })
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.fill)
                    .text_color(colors.text)
                    .when(self.selected, |content| {
                        content
                            .debug_selector(|| "TAB_ACTIVE_FILL".into())
                            .font_weight(gpui::FontWeight::MEDIUM)
                    })
                    .when(!self.selected, |content| {
                        content
                            .debug_selector(|| "TAB_INACTIVE_OUTLINE".into())
                            .hover(|content| {
                                content.bg(colors.hover_fill).text_color(colors.hover_text)
                            })
                    })
                    .children(leading_slot)
                    .children(self.children)
                    .children(trailing_slot)
                    .when_some(colors.highlight, |content, highlight| {
                        content.child(crate::inset_top_highlight(highlight, pill_radius - px(1.)))
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;
    use theme::ActiveTheme;

    use super::*;
    use crate::styles::test_support::{APPEARANCES, use_appearance};

    #[gpui::test]
    fn the_active_tab_is_raised_with_a_control_border_and_a_top_highlight(cx: &mut TestAppContext) {
        for appearance in APPEARANCES {
            cx.update(|cx| {
                use_appearance(cx, appearance);
                let colors = cx.theme().colors().clone();
                let active = TabColors::resolve(true, cx);
                assert_eq!(active.fill, colors.tab_active_background, "{appearance:?}");
                assert_eq!(active.border, colors.border_selected, "{appearance:?}");
                assert_eq!(active.text, colors.text, "{appearance:?}");
                assert_eq!(
                    active.highlight,
                    Some(crate::brand_raised_highlight(cx)),
                    "{appearance:?}"
                );
            });
        }
    }

    #[gpui::test]
    fn an_inactive_tab_is_flat_muted_and_hovers_to_the_panel(cx: &mut TestAppContext) {
        for appearance in APPEARANCES {
            cx.update(|cx| {
                use_appearance(cx, appearance);
                let colors = cx.theme().colors().clone();
                let inactive = TabColors::resolve(false, cx);
                assert_eq!(
                    inactive.fill, colors.tab_inactive_background,
                    "{appearance:?}"
                );
                assert_eq!(
                    inactive.border.a, 0.,
                    "{appearance:?}: the rim is reserved, not drawn"
                );
                assert_eq!(inactive.text, colors.text_muted, "{appearance:?}");
                assert_eq!(
                    inactive.hover_fill, colors.panel_background,
                    "{appearance:?}"
                );
                assert_eq!(inactive.hover_text, colors.text, "{appearance:?}");
                assert_eq!(inactive.highlight, None, "{appearance:?}");
            });
        }
    }

    #[gpui::test]
    fn the_tab_bar_is_forty_pixels_high_and_a_tab_thirty(cx: &mut TestAppContext) {
        cx.update(|cx| {
            use_appearance(cx, theme::Appearance::Dark);
            assert_eq!(Tab::container_height(cx), px(40.));
            assert_eq!(Tab::content_height(cx), px(39.));
            assert_eq!(px(metrics::HEIGHT), px(30.));
        });
    }
}

impl Component for Tab {
    fn scope() -> ComponentScope {
        ComponentScope::Navigation
    }

    fn description() -> Option<&'static str> {
        Some(
            "A tab component that can be used in a tabbed interface, supporting different positions and states.",
        )
    }

    fn preview(_window: &mut Window, _cx: &mut App) -> Option<AnyElement> {
        Some(
            v_flex()
                .gap_6()
                .children(vec![example_group_with_title(
                    "Variations",
                    vec![
                        single_example(
                            "Default",
                            Tab::new("default").child("Default Tab").into_any_element(),
                        ),
                        single_example(
                            "Selected",
                            Tab::new("selected")
                                .toggle_state(true)
                                .child("Selected Tab")
                                .into_any_element(),
                        ),
                        single_example(
                            "Selected with close",
                            Tab::new("selected_close")
                                .toggle_state(true)
                                .end_slot(
                                    IconButton::new("close_selected", IconName::Close)
                                        .icon_size(IconSize::XSmall)
                                        .shape(IconButtonShape::Square),
                                )
                                .child("Selected Tab")
                                .into_any_element(),
                        ),
                        single_example(
                            "First",
                            Tab::new("first")
                                .position(TabPosition::First)
                                .child("First Tab")
                                .into_any_element(),
                        ),
                        single_example(
                            "Middle",
                            Tab::new("middle")
                                .position(TabPosition::Middle(Ordering::Equal))
                                .child("Middle Tab")
                                .into_any_element(),
                        ),
                        single_example(
                            "Last",
                            Tab::new("last")
                                .position(TabPosition::Last)
                                .child("Last Tab")
                                .into_any_element(),
                        ),
                    ],
                )])
                .into_any_element(),
        )
    }
}
