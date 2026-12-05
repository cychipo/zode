use gpui::{AnyElement, AnyView, DefiniteLength, Hsla, Pixels};

use super::button_like::{ButtonCommon, ButtonLike, ButtonSize, ButtonStyle};
use crate::traits::animation_ext::CommonAnimationExt;
use crate::{
    ElevationIndex, Icon, IconWithIndicator, Indicator, SelectableButton, TintColor, prelude::*,
};
use crate::{IconName, IconSize};

/// The shape of an [`IconButton`].
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Clone, Copy)]
pub enum IconButtonShape {
    Square,
    Wide,
}

#[derive(IntoElement, RegisterComponent)]
pub struct IconButton {
    base: ButtonLike,
    shape: IconButtonShape,
    icon: IconName,
    icon_size: IconSize,
    icon_color: Color,
    selected_icon: Option<IconName>,
    selected_icon_color: Option<Color>,
    selected_style: Option<ButtonStyle>,
    indicator: Option<Indicator>,
    indicator_border_color: Option<Hsla>,
    alpha: Option<f32>,
    loading: bool,
    fixed_size: Option<(Pixels, Pixels)>,
    selected_marker: Option<Box<dyn FnOnce(&App) -> AnyElement>>,
}

impl IconButton {
    pub fn new(id: impl Into<ElementId>, icon: IconName) -> Self {
        let mut this = Self {
            base: ButtonLike::new(id),
            shape: IconButtonShape::Wide,
            icon,
            icon_size: IconSize::default(),
            icon_color: Color::Icon,
            selected_icon: None,
            selected_icon_color: None,
            selected_style: None,
            indicator: None,
            indicator_border_color: None,
            alpha: None,
            loading: false,
            fixed_size: None,
            selected_marker: None,
        };
        this.base.base = this.base.base.debug_selector(|| format!("ICON-{:?}", icon));
        this
    }

    pub fn shape(mut self, shape: IconButtonShape) -> Self {
        self.shape = shape;
        self
    }

    pub fn icon_size(mut self, icon_size: IconSize) -> Self {
        self.icon_size = icon_size;
        self
    }

    pub fn icon_color(mut self, icon_color: Color) -> Self {
        self.icon_color = icon_color;
        self
    }

    /// Replaces the icon with a spinner while some work the button started is still running.
    ///
    /// Same treatment [`super::Button`] already gives its own `loading` state, so the two read
    /// as one control in two shapes rather than two conventions. The button stays clickable:
    /// whether a second press is meaningful depends on the work, and that is the caller's
    /// judgment, not this component's.
    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    /// A square of exactly `edge` pixels with the given corner radius, whatever the
    /// UI font size. For a column of buttons whose width is itself fixed in pixels.
    pub fn fixed_size(mut self, edge: Pixels, radius: Pixels) -> Self {
        self.fixed_size = Some((edge, radius));
        self.base = self.base.radius(radius);
        self
    }

    /// An element drawn over the button, positioned by the caller against the
    /// button's own box, only while the button is selected. It takes no layout
    /// space, so it can mark an edge the button does not reach.
    pub fn selected_marker(mut self, marker: impl FnOnce(&App) -> AnyElement + 'static) -> Self {
        self.selected_marker = Some(Box::new(marker));
        self
    }

    pub fn alpha(mut self, alpha: f32) -> Self {
        self.alpha = Some(alpha);
        self
    }

    pub fn selected_icon(mut self, icon: impl Into<Option<IconName>>) -> Self {
        self.selected_icon = icon.into();
        self
    }

    pub fn on_right_click(
        mut self,
        handler: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.base = self.base.on_right_click(handler);
        self
    }

    /// Sets the icon color used when the button is in a selected state.
    pub fn selected_icon_color(mut self, color: impl Into<Option<Color>>) -> Self {
        self.selected_icon_color = color.into();
        self
    }

    pub fn indicator(mut self, indicator: Indicator) -> Self {
        self.indicator = Some(indicator);
        self
    }

    pub fn indicator_border_color(mut self, color: Option<Hsla>) -> Self {
        self.indicator_border_color = color;

        self
    }
}

impl Disableable for IconButton {
    fn disabled(mut self, disabled: bool) -> Self {
        self.base = self.base.disabled(disabled);
        self
    }
}

impl Toggleable for IconButton {
    fn toggle_state(mut self, selected: bool) -> Self {
        self.base = self.base.toggle_state(selected);
        self
    }
}

impl SelectableButton for IconButton {
    fn selected_style(mut self, style: ButtonStyle) -> Self {
        self.selected_style = Some(style);
        self.base = self.base.selected_style(style);
        self
    }
}

impl Clickable for IconButton {
    fn on_click(
        mut self,
        handler: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.base = self.base.on_click(handler);
        self
    }

    fn cursor_style(mut self, cursor_style: gpui::CursorStyle) -> Self {
        self.base = self.base.cursor_style(cursor_style);
        self
    }
}

impl FixedWidth for IconButton {
    fn width(mut self, width: impl Into<DefiniteLength>) -> Self {
        self.base = self.base.width(width);
        self
    }

    fn full_width(mut self) -> Self {
        self.base = self.base.full_width();
        self
    }
}

impl ButtonCommon for IconButton {
    fn id(&self) -> &ElementId {
        self.base.id()
    }

    fn style(mut self, style: ButtonStyle) -> Self {
        self.base = self.base.style(style);
        self
    }

    fn size(mut self, size: ButtonSize) -> Self {
        self.base = self.base.size(size);
        self
    }

    fn tooltip(mut self, tooltip: impl Fn(&mut Window, &mut App) -> AnyView + 'static) -> Self {
        self.base = self.base.tooltip(tooltip);
        self
    }

    fn tab_index(mut self, tab_index: impl Into<isize>) -> Self {
        self.base = self.base.tab_index(tab_index);
        self
    }

    fn layer(mut self, elevation: ElevationIndex) -> Self {
        self.base = self.base.layer(elevation);
        self
    }

    fn track_focus(mut self, focus_handle: &gpui::FocusHandle) -> Self {
        self.base = self.base.track_focus(focus_handle);
        self
    }
}

impl VisibleOnHover for IconButton {
    fn visible_on_hover(mut self, group_name: impl Into<SharedString>) -> Self {
        self.base = self.base.visible_on_hover(group_name);
        self
    }
}

impl RenderOnce for IconButton {
    #[allow(refining_impl_trait)]
    fn render(self, window: &mut Window, cx: &mut App) -> ButtonLike {
        let is_disabled = self.base.disabled;
        let is_selected = self.base.selected;

        let icon = self
            .selected_icon
            .filter(|_| is_selected)
            .unwrap_or(self.icon);

        // An icon on a style's own fill (primary, destructive) takes the colour that
        // style puts there, whether the fill is the button's own style or the one it
        // takes when selected.
        let effective_style = self
            .selected_style
            .filter(|_| is_selected)
            .unwrap_or(self.base.style);
        let style_foreground = effective_style.foreground(cx);

        let icon_color = if is_disabled {
            Color::Disabled
        } else if let Some(foreground) = style_foreground {
            Color::Custom(foreground)
        } else if let Some(selected_style) = self.selected_style.filter(|_| is_selected) {
            selected_style.into()
        } else if is_selected {
            self.selected_icon_color.unwrap_or(Color::Selected)
        } else {
            let base_color = self.icon_color.color(cx);
            Color::Custom(base_color.opacity(self.alpha.unwrap_or(1.0)))
        };

        let icon_element = Icon::new(if self.loading {
            IconName::LoadCircle
        } else {
            icon
        })
        .size(self.icon_size)
        .color(icon_color);

        let mut base = self.base;
        if is_selected && base.selected_style.is_none() {
            base.selected_style = Some(ButtonStyle::Selected);
        }
        // The design's icon button is a square as tall as its row (28, or 24 when
        // compact); the shape only decides whether that square follows the row's
        // height or the icon's.
        let row_height = base.size.rems();

        let marker = self
            .selected_marker
            .filter(|_| is_selected)
            .map(|marker| marker(cx));
        let fixed_size = self.fixed_size;

        base.map(|this| match (fixed_size, self.shape) {
            (Some((edge, _)), _) => this.width(edge).height(edge.into()),
            (None, IconButtonShape::Square) => {
                let size = self.icon_size.square(window, cx);
                this.width(size).height(size.into())
            }
            // A width the caller already set is theirs; only a button left to its
            // defaults is squared to the row.
            (None, IconButtonShape::Wide) if this.width.is_none() => this.width(row_height),
            (None, IconButtonShape::Wide) => this,
        })
        .children(marker)
        .child(match (self.indicator, self.loading) {
            (_, true) => icon_element.with_rotate_animation(2).into_any_element(),
            (Some(indicator), false) => IconWithIndicator::new(icon_element, Some(indicator))
                .indicator_border_color(self.indicator_border_color)
                .into_any_element(),
            (None, false) => icon_element.into_any_element(),
        })
    }
}

impl Component for IconButton {
    fn scope() -> ComponentScope {
        ComponentScope::Input
    }

    fn sort_name() -> &'static str {
        "ButtonB"
    }

    fn preview(_window: &mut Window, _cx: &mut App) -> Option<AnyElement> {
        Some(
            v_flex()
                .gap_6()
                .children(vec![
                    example_group_with_title(
                        "Icon Button Styles",
                        vec![
                            single_example(
                                "Default",
                                IconButton::new("default", IconName::Check)
                                    .layer(ElevationIndex::Background)
                                    .into_any_element(),
                            ),
                            single_example(
                                "Filled",
                                IconButton::new("filled", IconName::Check)
                                    .layer(ElevationIndex::Background)
                                    .style(ButtonStyle::Filled)
                                    .into_any_element(),
                            ),
                            single_example(
                                "Subtle",
                                IconButton::new("subtle", IconName::Check)
                                    .layer(ElevationIndex::Background)
                                    .style(ButtonStyle::Subtle)
                                    .into_any_element(),
                            ),
                            single_example(
                                "Tinted",
                                IconButton::new("tinted", IconName::Check)
                                    .layer(ElevationIndex::Background)
                                    .style(ButtonStyle::Tinted(TintColor::Accent))
                                    .into_any_element(),
                            ),
                            single_example(
                                "Transparent",
                                IconButton::new("transparent", IconName::Check)
                                    .layer(ElevationIndex::Background)
                                    .style(ButtonStyle::Transparent)
                                    .into_any_element(),
                            ),
                        ],
                    ),
                    example_group_with_title(
                        "Icon Button States",
                        vec![
                            single_example(
                                "Resting",
                                IconButton::new("state_resting", IconName::Check)
                                    .into_any_element(),
                            ),
                            single_example(
                                "Selected",
                                IconButton::new("state_selected", IconName::Check)
                                    .toggle_state(true)
                                    .into_any_element(),
                            ),
                            single_example(
                                "Disabled",
                                IconButton::new("state_disabled", IconName::Check)
                                    .disabled(true)
                                    .into_any_element(),
                            ),
                            single_example(
                                "Compact 24",
                                IconButton::new("state_compact", IconName::Check)
                                    .size(ButtonSize::Compact)
                                    .into_any_element(),
                            ),
                        ],
                    ),
                    example_group_with_title(
                        "Icon Button Shapes",
                        vec![
                            single_example(
                                "Square",
                                IconButton::new("square", IconName::Check)
                                    .shape(IconButtonShape::Square)
                                    .style(ButtonStyle::Filled)
                                    .layer(ElevationIndex::Background)
                                    .into_any_element(),
                            ),
                            single_example(
                                "Wide",
                                IconButton::new("wide", IconName::Check)
                                    .shape(IconButtonShape::Wide)
                                    .style(ButtonStyle::Filled)
                                    .layer(ElevationIndex::Background)
                                    .into_any_element(),
                            ),
                        ],
                    ),
                    example_group_with_title(
                        "Icon Button Sizes",
                        vec![
                            single_example(
                                "XSmall",
                                IconButton::new("xsmall", IconName::Check)
                                    .icon_size(IconSize::XSmall)
                                    .style(ButtonStyle::Filled)
                                    .layer(ElevationIndex::Background)
                                    .into_any_element(),
                            ),
                            single_example(
                                "Small",
                                IconButton::new("small", IconName::Check)
                                    .icon_size(IconSize::Small)
                                    .style(ButtonStyle::Filled)
                                    .layer(ElevationIndex::Background)
                                    .into_any_element(),
                            ),
                            single_example(
                                "Medium",
                                IconButton::new("medium", IconName::Check)
                                    .icon_size(IconSize::Medium)
                                    .style(ButtonStyle::Filled)
                                    .layer(ElevationIndex::Background)
                                    .into_any_element(),
                            ),
                            single_example(
                                "XLarge",
                                IconButton::new("xlarge", IconName::Check)
                                    .icon_size(IconSize::XLarge)
                                    .style(ButtonStyle::Filled)
                                    .layer(ElevationIndex::Background)
                                    .into_any_element(),
                            ),
                        ],
                    ),
                    example_group_with_title(
                        "Special States",
                        vec![
                            single_example(
                                "Disabled",
                                IconButton::new("disabled", IconName::Check)
                                    .disabled(true)
                                    .style(ButtonStyle::Filled)
                                    .layer(ElevationIndex::Background)
                                    .into_any_element(),
                            ),
                            single_example(
                                "Selected",
                                IconButton::new("selected", IconName::Check)
                                    .toggle_state(true)
                                    .style(ButtonStyle::Filled)
                                    .layer(ElevationIndex::Background)
                                    .into_any_element(),
                            ),
                            single_example(
                                "With Indicator",
                                IconButton::new("indicator", IconName::Check)
                                    .indicator(Indicator::dot().color(Color::Success))
                                    .style(ButtonStyle::Filled)
                                    .layer(ElevationIndex::Background)
                                    .into_any_element(),
                            ),
                        ],
                    ),
                    example_group_with_title(
                        "Custom Colors",
                        vec![
                            single_example(
                                "Custom Icon Color",
                                IconButton::new("custom_color", IconName::Check)
                                    .icon_color(Color::Accent)
                                    .style(ButtonStyle::Filled)
                                    .layer(ElevationIndex::Background)
                                    .into_any_element(),
                            ),
                            single_example(
                                "With Alpha",
                                IconButton::new("alpha", IconName::Check)
                                    .alpha(0.5)
                                    .style(ButtonStyle::Filled)
                                    .layer(ElevationIndex::Background)
                                    .into_any_element(),
                            ),
                        ],
                    ),
                ])
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::styles::test_support::use_appearance;

    struct Buttons;

    impl Render for Buttons {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            h_flex()
                .child(IconButton::new("asked", IconName::Check).width(px(20.)))
                .child(IconButton::new("resting", IconName::Close))
                .child(IconButton::new("compact", IconName::Plus).size(ButtonSize::Compact))
        }
    }

    fn drawn_widths(cx: &mut TestAppContext) -> Vec<Pixels> {
        cx.update(|cx| use_appearance(cx, theme::Appearance::Dark));
        let (_, cx) = cx.add_window_view(|_, _| Buttons);
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        ["ICON-Check", "ICON-Close", "ICON-Plus"]
            .into_iter()
            .map(|selector| {
                cx.debug_bounds(selector)
                    .unwrap_or_else(|| panic!("{selector} is drawn"))
                    .size
                    .width
            })
            .collect()
    }

    #[gpui::test]
    fn a_width_the_caller_asked_for_survives_the_wide_shape(cx: &mut TestAppContext) {
        let widths = drawn_widths(cx);
        assert_eq!(widths[0], px(20.), "an explicit width is kept");
    }

    #[gpui::test]
    fn a_wide_icon_button_with_no_width_is_a_square_as_tall_as_its_row(cx: &mut TestAppContext) {
        let widths = drawn_widths(cx);
        assert_eq!(widths[1], px(28.), "the default row is 28");
        assert_eq!(widths[2], px(24.), "a compact row is 24");
    }
}
