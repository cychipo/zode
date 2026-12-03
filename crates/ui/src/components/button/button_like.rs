use documented::Documented;
use gpui::{
    AnyElement, AnyView, Background, ClickEvent, CursorStyle, DefiniteLength, FocusHandle, Hsla,
    MouseButton, MouseClickEvent, MouseDownEvent, MouseUpEvent, Pixels, Rems, StyleRefinement,
    linear_color_stop, linear_gradient, px, relative, transparent_black,
};
use smallvec::SmallVec;

use crate::design_metrics::button as metrics;
use crate::{DynamicSpacing, ElevationIndex, inset_top_highlight, prelude::*};

/// A trait for buttons that can be Selected. Enables setting the [`ButtonStyle`] of a button when it is selected.
pub trait SelectableButton: Toggleable {
    fn selected_style(self, style: ButtonStyle) -> Self;
}

/// A common set of traits all buttons must implement.
pub trait ButtonCommon: Clickable + Disableable {
    /// A unique element ID to identify the button.
    fn id(&self) -> &ElementId;

    /// The visual style of the button.
    ///
    /// Most commonly will be [`ButtonStyle::Subtle`], or [`ButtonStyle::Filled`]
    /// for an emphasized button.
    fn style(self, style: ButtonStyle) -> Self;

    /// The size of the button.
    ///
    /// Most buttons will use the default size.
    ///
    /// [`ButtonSize`] can also be used to help build non-button elements
    /// that are consistently sized with buttons.
    fn size(self, size: ButtonSize) -> Self;

    /// The tooltip that shows when a user hovers over the button.
    ///
    /// Nearly all interactable elements should have a tooltip. Some example
    /// exceptions might a scroll bar, or a slider.
    fn tooltip(self, tooltip: impl Fn(&mut Window, &mut App) -> AnyView + 'static) -> Self;

    fn tab_index(self, tab_index: impl Into<isize>) -> Self;

    fn layer(self, elevation: ElevationIndex) -> Self;

    fn track_focus(self, focus_handle: &FocusHandle) -> Self;
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Clone, Copy, Default)]
pub enum IconPosition {
    #[default]
    Start,
    End,
}

#[derive(Default, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Clone, Copy)]
pub enum KeybindingPosition {
    Start,
    #[default]
    End,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Clone, Copy, Default)]
pub enum TintColor {
    /// The primary button: the brand's grey gradient.
    #[default]
    Accent,
    /// The destructive confirm button.
    Error,
    Warning,
    Success,
}

impl TintColor {
    fn button_like_style(self, cx: &mut App) -> ButtonLikeStyles {
        match self {
            TintColor::Accent => ButtonStyle::primary(cx),
            TintColor::Error => ButtonLikeStyles::flat(
                crate::brand_danger_background(cx),
                crate::brand_danger_border(cx),
                crate::brand_danger_text(cx),
            ),
            // The alphas mirror what the theme itself uses for a status tint --
            // `warning_background` is `warning` at 0x1a and `warning_border` is
            // `warning` at 0x66 -- so only the colour source moves here.
            TintColor::Warning => ButtonLikeStyles::flat(
                cx.theme().status().warning_background,
                cx.theme().status().warning_border,
                cx.theme().colors().text,
            ),
            TintColor::Success => ButtonLikeStyles::flat(
                cx.theme().status().success_background,
                cx.theme().status().success_border,
                cx.theme().colors().text,
            ),
        }
    }
}

impl From<TintColor> for Color {
    fn from(tint: TintColor) -> Self {
        match tint {
            // The tint is the primary fill, whose glyph colour differs per
            // appearance (white on Light would vanish); `OnBrand` resolves it
            // against the active theme.
            TintColor::Accent => Color::OnBrand,
            TintColor::Error => Color::Error,
            TintColor::Warning => Color::Warning,
            TintColor::Success => Color::Success,
        }
    }
}

// Used to go from ButtonStyle -> Color through tint colors.
impl From<ButtonStyle> for Color {
    fn from(style: ButtonStyle) -> Self {
        match style {
            ButtonStyle::Tinted(tint) => tint.into(),
            _ => Color::Default,
        }
    }
}

/// The visual appearance of a button.
///
/// Against the design: `Brand` and `Tinted(Accent)` are the primary button,
/// `Filled` and `Outlined` the secondary one, `Subtle` the ghost and icon button,
/// `Tinted(Error)` the destructive confirm button.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Clone, Copy, Default)]
pub enum ButtonStyle {
    /// A filled button with a solid background color. Provides emphasis versus
    /// the more common subtle button.
    Filled,

    /// Used to emphasize a button in some way, like a selected state, or a semantic
    /// coloring like an error or success button.
    Tinted(TintColor),

    /// Usually used as a secondary action that should have more emphasis than
    /// a fully transparent button.
    Outlined,

    /// A more de-emphasized version of the outlined button.
    OutlinedGhost,

    /// Like [`ButtonStyle::Outlined`], but with a caller-provided border color.
    OutlinedCustom(Hsla),

    /// The default button style, used for most buttons. Has a transparent background,
    /// but has a background color to indicate states like hover and active.
    #[default]
    Subtle,

    /// Used for buttons that only change foreground color on hover and active states.
    ///
    /// TODO: Better docs for this.
    Transparent,

    /// A solid fill in the app's own brand colour, marking *the* primary action
    /// of a surface. Two of these on one screen means one of them is wrong.
    ///
    /// Not usable with [`ButtonLike::selected_style`]: that path converts a style
    /// into a [`Color`] through `From<ButtonStyle>`, which receives no `App` and
    /// so cannot resolve the light/dark pair this style depends on. `Brand` falls
    /// through to `Color::Default` there -- it compiles, and it is wrong.
    Brand,

    /// The chosen one of a set of buttons or toggles, such as an active toolbar
    /// toggle: a raised fill with the control border. This is what a button
    /// becomes when it is selected and names no selected style of its own.
    Selected,

    /// The chosen entry of a segmented control: the active fill with the strong
    /// border.
    Segment,
}

/// Rounding for a button that may have straight edges.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Clone, Copy)]
pub(crate) struct ButtonLikeRounding {
    /// Top-left corner rounding
    pub top_left: bool,
    /// Top-right corner rounding
    pub top_right: bool,
    /// Bottom-right corner rounding
    pub bottom_right: bool,
    /// Bottom-left corner rounding
    pub bottom_left: bool,
}

impl ButtonLikeRounding {
    pub const ALL: Self = Self {
        top_left: true,
        top_right: true,
        bottom_right: true,
        bottom_left: true,
    };
    pub const LEFT: Self = Self {
        top_left: true,
        top_right: false,
        bottom_right: false,
        bottom_left: true,
    };
    pub const RIGHT: Self = Self {
        top_left: false,
        top_right: true,
        bottom_right: true,
        bottom_left: false,
    };
}

/// What a button draws in one state.
#[derive(Debug, Clone)]
pub(crate) struct ButtonLikeStyles {
    pub background: Hsla,
    /// When set, the fill is a top-to-bottom gradient from `background` to this.
    pub background_bottom: Option<Hsla>,
    pub border_color: Hsla,
    /// The one-pixel line along the top edge, inside the border.
    pub highlight: Option<Hsla>,
    #[allow(unused)]
    pub label_color: Hsla,
    #[allow(unused)]
    pub icon_color: Hsla,
}

impl ButtonLikeStyles {
    fn flat(background: Hsla, border_color: Hsla, foreground: Hsla) -> Self {
        Self {
            background,
            background_bottom: None,
            border_color,
            highlight: None,
            label_color: foreground,
            icon_color: foreground,
        }
    }

    fn gradient(mut self, bottom: Hsla, highlight: Option<Hsla>) -> Self {
        self.background_bottom = Some(bottom);
        self.highlight = highlight;
        self
    }

    /// The fill to paint: the gradient when there is one, else the flat colour.
    pub(crate) fn fill(&self) -> Background {
        match self.background_bottom {
            Some(bottom) => linear_gradient(
                180.,
                linear_color_stop(self.background, 0.),
                linear_color_stop(bottom, 1.),
            ),
            None => self.background.into(),
        }
    }
}

impl ButtonStyle {
    /// Whether this style draws a rim. A transparent border still takes its pixel
    /// so a button does not change size when it gains one.
    pub(crate) fn has_border(self) -> bool {
        !matches!(self, ButtonStyle::Subtle | ButtonStyle::Transparent)
    }

    /// The label and icon colour this style puts on its own fill, when that is not
    /// the default text colour.
    pub(crate) fn foreground(self, cx: &App) -> Option<Hsla> {
        match self {
            ButtonStyle::Brand | ButtonStyle::Tinted(TintColor::Accent) => {
                Some(crate::brand_on_solid(cx))
            }
            ButtonStyle::Tinted(TintColor::Error) => Some(crate::brand_danger_text(cx)),
            _ => None,
        }
    }

    fn primary(cx: &App) -> ButtonLikeStyles {
        ButtonLikeStyles::flat(
            crate::brand_solid(cx),
            crate::brand_solid_border(cx),
            crate::brand_on_solid(cx),
        )
        .gradient(
            crate::brand_solid_bottom(cx),
            Some(crate::brand_solid_highlight(cx)),
        )
    }

    fn primary_hovered(cx: &App) -> ButtonLikeStyles {
        let mut styles = Self::primary(cx);
        styles.background = crate::brand_solid_hovered(cx);
        styles.background_bottom = Some(crate::brand_solid_bottom_hovered(cx));
        styles.border_color = crate::brand_solid_border_hovered(cx);
        styles
    }

    fn primary_active(cx: &App) -> ButtonLikeStyles {
        let mut styles = Self::primary(cx);
        styles.background = crate::brand_solid_active(cx);
        styles.background_bottom = Some(crate::brand_solid_active(cx));
        styles
    }

    /// Every style with no fill of its own, disabled: the flat raised fill, the
    /// plain border and the faint text of design section 9.1.
    fn disabled_raised(cx: &App) -> ButtonLikeStyles {
        ButtonLikeStyles::flat(
            cx.theme().colors().element_disabled,
            cx.theme().colors().border_disabled,
            Color::Disabled.color(cx),
        )
    }

    pub(crate) fn enabled(
        self,
        _elevation: Option<ElevationIndex>,
        cx: &mut App,
    ) -> ButtonLikeStyles {
        let colors = cx.theme().colors();
        let text = colors.text;
        match self {
            // The design draws one secondary fill on every surface, so the layer a
            // button sits on no longer changes it.
            ButtonStyle::Filled | ButtonStyle::Outlined => {
                ButtonLikeStyles::flat(colors.element_background, colors.border_selected, text)
            }
            ButtonStyle::Brand => Self::primary(cx),
            ButtonStyle::Tinted(tint) => tint.button_like_style(cx),
            ButtonStyle::OutlinedGhost => {
                ButtonLikeStyles::flat(transparent_black(), colors.border_selected, text)
            }
            ButtonStyle::OutlinedCustom(border_color) => {
                ButtonLikeStyles::flat(transparent_black(), border_color, text)
            }
            ButtonStyle::Subtle => {
                ButtonLikeStyles::flat(colors.ghost_element_background, transparent_black(), text)
            }
            ButtonStyle::Transparent => {
                ButtonLikeStyles::flat(transparent_black(), transparent_black(), text)
            }
            ButtonStyle::Selected => {
                ButtonLikeStyles::flat(colors.ghost_element_selected, colors.border_selected, text)
            }
            ButtonStyle::Segment => {
                ButtonLikeStyles::flat(colors.element_selected, colors.border_focused, text)
            }
        }
    }

    pub(crate) fn hovered(
        self,
        _elevation: Option<ElevationIndex>,
        cx: &mut App,
    ) -> ButtonLikeStyles {
        let colors = cx.theme().colors();
        let text = colors.text;
        match self {
            ButtonStyle::Filled | ButtonStyle::Outlined => {
                ButtonLikeStyles::flat(colors.element_hover, crate::brand_border_hover(cx), text)
            }
            ButtonStyle::Brand | ButtonStyle::Tinted(TintColor::Accent) => {
                Self::primary_hovered(cx)
            }
            ButtonStyle::Tinted(TintColor::Error) => {
                let mut styles = TintColor::Error.button_like_style(cx);
                styles.background = styles
                    .background
                    .blend(crate::brand_danger_text(cx).opacity(0.1));
                styles
            }
            ButtonStyle::Tinted(tint) => {
                let mut styles = tint.button_like_style(cx);
                styles.background = cx.theme().darken(styles.background, 0.05, 0.2);
                styles
            }
            ButtonStyle::OutlinedGhost | ButtonStyle::OutlinedCustom(_) => {
                let border_color = match self {
                    ButtonStyle::OutlinedCustom(border_color) => border_color,
                    _ => crate::brand_border_hover(cx),
                };
                ButtonLikeStyles::flat(colors.ghost_element_hover, border_color, text)
            }
            ButtonStyle::Subtle => {
                ButtonLikeStyles::flat(colors.ghost_element_hover, transparent_black(), text)
            }
            ButtonStyle::Transparent => {
                ButtonLikeStyles::flat(transparent_black(), transparent_black(), colors.text_muted)
            }
            ButtonStyle::Selected => ButtonLikeStyles::flat(
                colors.ghost_element_selected,
                crate::brand_border_hover(cx),
                text,
            ),
            ButtonStyle::Segment => {
                ButtonLikeStyles::flat(colors.element_selected, colors.border_focused, text)
            }
        }
    }

    pub(crate) fn active(self, cx: &mut App) -> ButtonLikeStyles {
        let colors = cx.theme().colors();
        let text = colors.text;
        match self {
            ButtonStyle::Filled | ButtonStyle::Outlined => {
                ButtonLikeStyles::flat(colors.element_active, crate::brand_border_hover(cx), text)
            }
            ButtonStyle::Brand | ButtonStyle::Tinted(TintColor::Accent) => Self::primary_active(cx),
            ButtonStyle::Tinted(TintColor::Error) => {
                let mut styles = TintColor::Error.button_like_style(cx);
                styles.background = styles
                    .background
                    .blend(crate::brand_danger_text(cx).opacity(0.16));
                styles
            }
            ButtonStyle::Tinted(tint) => tint.button_like_style(cx),
            ButtonStyle::Subtle | ButtonStyle::Selected => ButtonLikeStyles::flat(
                colors.ghost_element_active,
                if self == ButtonStyle::Selected {
                    colors.border_selected
                } else {
                    transparent_black()
                },
                text,
            ),
            ButtonStyle::OutlinedGhost | ButtonStyle::OutlinedCustom(_) => {
                let border_color = match self {
                    ButtonStyle::OutlinedCustom(border_color) => border_color,
                    _ => colors.border_selected,
                };
                ButtonLikeStyles::flat(colors.ghost_element_active, border_color, text)
            }
            ButtonStyle::Transparent => {
                ButtonLikeStyles::flat(transparent_black(), transparent_black(), colors.text_muted)
            }
            ButtonStyle::Segment => {
                ButtonLikeStyles::flat(colors.element_selected, colors.border_focused, text)
            }
        }
    }

    #[allow(unused)]
    pub(crate) fn focused(self, window: &mut Window, cx: &mut App) -> ButtonLikeStyles {
        let mut styles = self.enabled(None, cx);
        styles.border_color = cx.theme().colors().border_focused;
        styles
    }

    pub(crate) fn disabled(self, cx: &mut App) -> ButtonLikeStyles {
        match self {
            // The theme's disabled surface reads as disabled, which is the whole
            // job of this state; a washed-out brand fill still reads as pressable.
            ButtonStyle::Filled
            | ButtonStyle::Outlined
            | ButtonStyle::Brand
            | ButtonStyle::Tinted(TintColor::Accent)
            | ButtonStyle::OutlinedCustom(_)
            | ButtonStyle::Segment
            | ButtonStyle::Selected => Self::disabled_raised(cx),
            ButtonStyle::Tinted(tint) => tint.button_like_style(cx),
            ButtonStyle::Subtle => ButtonLikeStyles::flat(
                cx.theme().colors().ghost_element_disabled,
                transparent_black(),
                Color::Disabled.color(cx),
            ),
            ButtonStyle::OutlinedGhost => ButtonLikeStyles::flat(
                transparent_black(),
                cx.theme().colors().border_disabled,
                Color::Disabled.color(cx),
            ),
            ButtonStyle::Transparent => ButtonLikeStyles::flat(
                transparent_black(),
                transparent_black(),
                Color::Disabled.color(cx),
            ),
        }
    }
}

/// The height of a button.
///
/// Can also be used to size non-button elements to align with [`Button`]s.
#[derive(Default, PartialEq, Clone, Copy)]
pub enum ButtonSize {
    /// 36px: the large primary action.
    Large,
    /// 32px: a modal's buttons.
    Medium,
    /// 28px: a toolbar's buttons.
    #[default]
    Default,
    /// 24px: an inline or dense control.
    Compact,
    None,
}

impl ButtonSize {
    pub fn rems(self) -> Rems {
        rems_from_px(self.height_in_pixels())
    }

    fn height_in_pixels(self) -> f32 {
        match self {
            ButtonSize::Large => metrics::LARGE_HEIGHT,
            ButtonSize::Medium => metrics::MEDIUM_HEIGHT,
            ButtonSize::Default => metrics::DEFAULT_HEIGHT,
            ButtonSize::Compact => metrics::COMPACT_HEIGHT,
            ButtonSize::None => metrics::NONE_HEIGHT,
        }
    }

    /// The corner radius paired with this height.
    pub(crate) fn radius(self) -> Pixels {
        px(match self {
            ButtonSize::Large => metrics::LARGE_RADIUS,
            ButtonSize::Medium => metrics::MEDIUM_RADIUS,
            ButtonSize::Default => metrics::DEFAULT_RADIUS,
            ButtonSize::Compact => metrics::COMPACT_RADIUS,
            ButtonSize::None => metrics::NONE_RADIUS,
        })
    }

    /// The size a label takes in a button of this height: 13px in the 32 and 36
    /// high buttons, 12px below.
    pub(crate) fn label_size(self) -> LabelSize {
        match self {
            ButtonSize::Large | ButtonSize::Medium => LabelSize::Default,
            ButtonSize::Default | ButtonSize::Compact | ButtonSize::None => LabelSize::Small,
        }
    }
}

/// A button-like element that can be used to create a custom button when
/// prebuilt buttons are not sufficient. Use this sparingly, as it is
/// unconstrained and may make the UI feel less consistent.
///
/// This is also used to build the prebuilt buttons.
#[derive(IntoElement, Documented, RegisterComponent)]
pub struct ButtonLike {
    pub(super) base: Div,
    id: ElementId,
    pub(super) style: ButtonStyle,
    pub(super) disabled: bool,
    pub(super) selected: bool,
    pub(super) selected_style: Option<ButtonStyle>,
    pub(super) width: Option<DefiniteLength>,
    pub(super) height: Option<DefiniteLength>,
    pub(super) layer: Option<ElevationIndex>,
    tab_index: Option<isize>,
    pub(super) size: ButtonSize,
    rounding: Option<ButtonLikeRounding>,
    radius: Option<Pixels>,
    tooltip: Option<Box<dyn Fn(&mut Window, &mut App) -> AnyView>>,
    hoverable_tooltip: Option<Box<dyn Fn(&mut Window, &mut App) -> AnyView>>,
    cursor_style: CursorStyle,
    on_click: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
    on_right_click: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
    children: SmallVec<[AnyElement; 2]>,
    focus_handle: Option<FocusHandle>,
}

impl ButtonLike {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            base: div(),
            id: id.into(),
            style: ButtonStyle::default(),
            disabled: false,
            selected: false,
            selected_style: None,
            width: None,
            height: None,
            size: ButtonSize::Default,
            rounding: Some(ButtonLikeRounding::ALL),
            radius: None,
            tooltip: None,
            hoverable_tooltip: None,
            children: SmallVec::new(),
            cursor_style: CursorStyle::PointingHand,
            on_click: None,
            on_right_click: None,
            layer: None,
            tab_index: None,
            focus_handle: None,
        }
    }

    pub fn new_rounded_left(id: impl Into<ElementId>) -> Self {
        Self::new(id).rounding(ButtonLikeRounding::LEFT)
    }

    pub fn new_rounded_right(id: impl Into<ElementId>) -> Self {
        Self::new(id).rounding(ButtonLikeRounding::RIGHT)
    }

    pub fn new_rounded_all(id: impl Into<ElementId>) -> Self {
        Self::new(id).rounding(ButtonLikeRounding::ALL)
    }

    pub fn opacity(mut self, opacity: f32) -> Self {
        self.base = self.base.opacity(opacity);
        self
    }

    pub fn height(mut self, height: DefiniteLength) -> Self {
        self.height = Some(height);
        self
    }

    /// The settings "select" look: wide enough for a value, with the label at one
    /// end and the chevron at the other.
    pub(crate) fn select_trigger(mut self) -> Self {
        self.base = self
            .base
            .min_w(px(crate::design_metrics::select::MIN_WIDTH))
            .justify_between();
        self
    }

    /// Overrides the corner radius that the button's size would give it.
    pub(crate) fn radius(mut self, radius: Pixels) -> Self {
        self.radius = Some(radius);
        self
    }

    pub(crate) fn rounding(mut self, rounding: impl Into<Option<ButtonLikeRounding>>) -> Self {
        self.rounding = rounding.into();
        self
    }

    pub fn on_right_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_right_click = Some(Box::new(handler));
        self
    }

    pub fn hoverable_tooltip(
        mut self,
        tooltip: impl Fn(&mut Window, &mut App) -> AnyView + 'static,
    ) -> Self {
        self.hoverable_tooltip = Some(Box::new(tooltip));
        self
    }
}

impl Disableable for ButtonLike {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl Toggleable for ButtonLike {
    fn toggle_state(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
}

impl SelectableButton for ButtonLike {
    fn selected_style(mut self, style: ButtonStyle) -> Self {
        self.selected_style = Some(style);
        self
    }
}

impl Clickable for ButtonLike {
    fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }

    fn cursor_style(mut self, cursor_style: CursorStyle) -> Self {
        self.cursor_style = cursor_style;
        self
    }
}

impl FixedWidth for ButtonLike {
    fn width(mut self, width: impl Into<DefiniteLength>) -> Self {
        self.width = Some(width.into());
        self
    }

    fn full_width(mut self) -> Self {
        self.width = Some(relative(1.));
        self
    }
}

impl ButtonCommon for ButtonLike {
    fn id(&self) -> &ElementId {
        &self.id
    }

    fn style(mut self, style: ButtonStyle) -> Self {
        self.style = style;
        self
    }

    fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    fn tooltip(mut self, tooltip: impl Fn(&mut Window, &mut App) -> AnyView + 'static) -> Self {
        self.tooltip = Some(Box::new(tooltip));
        self
    }

    fn tab_index(mut self, tab_index: impl Into<isize>) -> Self {
        self.tab_index = Some(tab_index.into());
        self
    }

    fn layer(mut self, elevation: ElevationIndex) -> Self {
        self.layer = Some(elevation);
        self
    }

    fn track_focus(mut self, focus_handle: &gpui::FocusHandle) -> Self {
        self.focus_handle = Some(focus_handle.clone());
        self
    }
}

impl VisibleOnHover for ButtonLike {
    fn visible_on_hover(mut self, group_name: impl Into<SharedString>) -> Self {
        self.base = self.base.visible_on_hover(group_name);
        self
    }
}

impl ParentElement for ButtonLike {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements)
    }
}

impl RenderOnce for ButtonLike {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let style = self
            .selected_style
            .filter(|_| self.selected)
            .unwrap_or(self.style);

        // The rim is reserved for every style that can show one, so a button that
        // gains a border when selected does not change size.
        let has_border = self.style.has_border()
            || self
                .selected_style
                .is_some_and(|selected_style| selected_style.has_border());

        let styles = if self.disabled {
            style.disabled(cx)
        } else {
            style.enabled(self.layer, cx)
        };
        let radius = self.radius.unwrap_or_else(|| self.size.radius());
        let rounding = self.rounding;
        let horizontal_padding = match self.size {
            ButtonSize::Large | ButtonSize::Medium => px(14.),
            ButtonSize::Default => px(10.),
            ButtonSize::Compact => px(8.),
            ButtonSize::None => px(1.),
        };

        let mut base = self.base;
        if let Some(rounding) = rounding {
            let corners = &mut base.style().corner_radii;
            corners.top_left = rounding.top_left.then_some(radius.into());
            corners.top_right = rounding.top_right.then_some(radius.into());
            corners.bottom_right = rounding.bottom_right.then_some(radius.into());
            corners.bottom_left = rounding.bottom_left.then_some(radius.into());
        }

        base.h_flex()
            .id(self.id.clone())
            .when_some(self.tab_index, |this, tab_index| this.tab_index(tab_index))
            .when_some(self.focus_handle, |this, focus_handle| {
                this.track_focus(&focus_handle)
            })
            .font_ui(cx)
            .group("")
            .relative()
            .flex_none()
            .h(self.height.unwrap_or(self.size.rems().into()))
            .when_some(self.width, |this, width| {
                this.w(width).justify_center().text_center()
            })
            .when(has_border, |this| this.border_1())
            .gap(DynamicSpacing::Base04.rems(cx))
            .when(self.width.is_none(), |this| this.px(horizontal_padding))
            .border_color(styles.border_color)
            .bg(styles.fill())
            .when_some(styles.highlight, |this, highlight| {
                this.child(inset_top_highlight(highlight, radius - px(1.)))
            })
            .when(self.disabled, |this| {
                if self.cursor_style == CursorStyle::PointingHand {
                    this.cursor_not_allowed()
                } else {
                    this.cursor(self.cursor_style)
                }
            })
            .when(!self.disabled, |this| {
                let hovered_style = style.hovered(self.layer, cx);
                let active_style = style.active(cx);
                let hovered_fill = hovered_style.fill();
                let hovered_border = hovered_style.border_color;
                let hover_refinement = move |refinement: StyleRefinement| {
                    refinement.bg(hovered_fill).border_color(hovered_border)
                };

                this.cursor(self.cursor_style)
                    .hover(hover_refinement)
                    .map(|this| {
                        if has_border {
                            this.focus_visible(|s| {
                                s.border_color(cx.theme().colors().border_focused)
                            })
                        } else {
                            this.focus_visible(hover_refinement)
                        }
                    })
                    .active(move |active| {
                        active
                            .bg(active_style.fill())
                            .border_color(active_style.border_color)
                    })
            })
            .when_some(
                self.on_right_click.filter(|_| !self.disabled),
                |this, on_right_click| {
                    this.on_mouse_down(MouseButton::Right, |_event, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                    })
                    .on_mouse_up(
                        MouseButton::Right,
                        move |event, window, cx| {
                            cx.stop_propagation();
                            let click_event = ClickEvent::Mouse(MouseClickEvent {
                                down: MouseDownEvent {
                                    button: MouseButton::Right,
                                    position: event.position,
                                    modifiers: event.modifiers,
                                    click_count: 1,
                                    first_mouse: false,
                                },
                                up: MouseUpEvent {
                                    button: MouseButton::Right,
                                    position: event.position,
                                    modifiers: event.modifiers,
                                    click_count: 1,
                                },
                            });
                            (on_right_click)(&click_event, window, cx)
                        },
                    )
                },
            )
            .when_some(
                self.on_click.filter(|_| !self.disabled),
                |this, on_click| {
                    this.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .on_click(move |event, window, cx| {
                            cx.stop_propagation();
                            (on_click)(event, window, cx)
                        })
                },
            )
            .when_some(self.tooltip, |this, tooltip| {
                this.tooltip(move |window, cx| tooltip(window, cx))
            })
            .when_some(self.hoverable_tooltip, |this, tooltip| {
                this.hoverable_tooltip(move |window, cx| tooltip(window, cx))
            })
            .children(self.children)
    }
}

impl Component for ButtonLike {
    fn scope() -> ComponentScope {
        ComponentScope::Input
    }

    fn sort_name() -> &'static str {
        // ButtonLike should be at the bottom of the button list
        "ButtonZ"
    }

    fn description() -> Option<&'static str> {
        Some(ButtonLike::DOCS)
    }

    fn preview(_window: &mut Window, _cx: &mut App) -> Option<AnyElement> {
        Some(
            v_flex()
                .gap_6()
                .children(vec![
                    example_group(vec![
                        single_example(
                            "Default",
                            ButtonLike::new("default")
                                .child(Label::new("Default"))
                                .into_any_element(),
                        ),
                        single_example(
                            "Filled",
                            ButtonLike::new("filled")
                                .style(ButtonStyle::Filled)
                                .child(Label::new("Filled"))
                                .into_any_element(),
                        ),
                        single_example(
                            "Subtle",
                            ButtonLike::new("outline")
                                .style(ButtonStyle::Subtle)
                                .child(Label::new("Subtle"))
                                .into_any_element(),
                        ),
                        single_example(
                            "Tinted",
                            ButtonLike::new("tinted_accent_style")
                                .style(ButtonStyle::Tinted(TintColor::Accent))
                                .child(Label::new("Accent"))
                                .into_any_element(),
                        ),
                        single_example(
                            "Transparent",
                            ButtonLike::new("transparent")
                                .style(ButtonStyle::Transparent)
                                .child(Label::new("Transparent"))
                                .into_any_element(),
                        ),
                    ]),
                    example_group_with_title(
                        "Button Group Constructors",
                        vec![
                            single_example(
                                "Left Rounded",
                                ButtonLike::new_rounded_left("left_rounded")
                                    .child(Label::new("Left Rounded"))
                                    .style(ButtonStyle::Filled)
                                    .into_any_element(),
                            ),
                            single_example(
                                "Right Rounded",
                                ButtonLike::new_rounded_right("right_rounded")
                                    .child(Label::new("Right Rounded"))
                                    .style(ButtonStyle::Filled)
                                    .into_any_element(),
                            ),
                            single_example(
                                "Button Group",
                                h_flex()
                                    .gap_px()
                                    .child(
                                        ButtonLike::new_rounded_left("bg_left")
                                            .child(Label::new("Left"))
                                            .style(ButtonStyle::Filled),
                                    )
                                    .child(
                                        ButtonLike::new_rounded_right("bg_right")
                                            .child(Label::new("Right"))
                                            .style(ButtonStyle::Filled),
                                    )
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
    use theme::ActiveTheme;

    use super::*;

    fn each_appearance(cx: &mut TestAppContext, check: impl Fn(&mut App, &str)) {
        for appearance in crate::styles::test_support::APPEARANCES {
            cx.update(|cx| {
                crate::styles::test_support::use_appearance(cx, appearance);
                check(cx, &format!("{appearance:?}"));
            });
        }
    }

    #[gpui::test]
    fn a_primary_button_wears_the_brand_gradient_and_rim(cx: &mut TestAppContext) {
        each_appearance(cx, |cx, name| {
            let enabled = ButtonStyle::Brand.enabled(None, cx);
            assert_eq!(enabled.background, crate::brand_solid(cx), "{name} fill");
            assert_eq!(
                enabled.border_color,
                crate::brand_solid_border(cx),
                "{name} border"
            );
            let hovered = ButtonStyle::Brand.hovered(None, cx);
            assert_eq!(
                hovered.border_color,
                crate::brand_solid_border_hovered(cx),
                "{name} hovered border"
            );
        });
    }

    #[gpui::test]
    fn a_secondary_button_is_raised_with_a_control_border(cx: &mut TestAppContext) {
        each_appearance(cx, |cx, name| {
            let colors = cx.theme().colors().clone();
            let enabled = ButtonStyle::Filled.enabled(None, cx);
            assert_eq!(enabled.background, colors.element_background, "{name} fill");
            assert_eq!(
                enabled.border_color, colors.border_selected,
                "{name} border"
            );

            let hovered = ButtonStyle::Filled.hovered(None, cx);
            assert_eq!(
                hovered.background, colors.element_hover,
                "{name} hover fill"
            );
            assert_eq!(
                hovered.border_color,
                crate::brand_border_hover(cx),
                "{name} hover border"
            );
        });
    }

    #[gpui::test]
    fn buttons_have_the_designs_heights(cx: &mut TestAppContext) {
        each_appearance(cx, |_, name| {
            for (size, pixels) in [
                (ButtonSize::Large, 36.),
                (ButtonSize::Medium, 32.),
                (ButtonSize::Default, 28.),
                (ButtonSize::Compact, 24.),
            ] {
                assert_eq!(size.rems(), rems_from_px(pixels), "{name} {pixels}px");
            }
        });
    }

    #[gpui::test]
    fn the_primary_fill_is_a_gradient_that_settles_flat_when_pressed(cx: &mut TestAppContext) {
        each_appearance(cx, |cx, name| {
            let enabled = ButtonStyle::Brand.enabled(None, cx);
            assert_eq!(
                enabled.background_bottom,
                Some(crate::brand_solid_bottom(cx)),
                "{name} gradient bottom"
            );
            assert_eq!(
                enabled.highlight,
                Some(crate::brand_solid_highlight(cx)),
                "{name} top highlight"
            );
            let hovered = ButtonStyle::Tinted(TintColor::Accent).hovered(None, cx);
            assert_eq!(hovered.background, crate::brand_solid_hovered(cx), "{name}");
            assert_eq!(
                hovered.background_bottom,
                Some(crate::brand_solid_bottom_hovered(cx)),
                "{name} hovered bottom"
            );
            let pressed = ButtonStyle::Brand.active(cx);
            assert_eq!(
                pressed.background_bottom,
                Some(pressed.background),
                "{name}"
            );
        });
    }

    /// Design section 9.1: a disabled button is the flat raised fill with the plain
    /// border and the faint text, whichever style it had.
    #[gpui::test]
    fn a_disabled_button_is_flat_raised_with_faint_text(cx: &mut TestAppContext) {
        each_appearance(cx, |cx, name| {
            let colors = cx.theme().colors().clone();
            for style in [
                ButtonStyle::Brand,
                ButtonStyle::Tinted(TintColor::Accent),
                ButtonStyle::Filled,
                ButtonStyle::Outlined,
            ] {
                let disabled = style.disabled(cx);
                assert_eq!(
                    disabled.background, colors.element_disabled,
                    "{name} {style:?}"
                );
                assert_eq!(disabled.background_bottom, None, "{name} {style:?}");
                assert_eq!(
                    disabled.border_color, colors.border_disabled,
                    "{name} {style:?}"
                );
                assert_eq!(
                    disabled.label_color, colors.text_disabled,
                    "{name} {style:?}"
                );
                assert_eq!(disabled.highlight, None, "{name} {style:?}");
            }
        });
    }

    #[gpui::test]
    fn a_selected_button_is_raised_and_a_selected_segment_is_active(cx: &mut TestAppContext) {
        each_appearance(cx, |cx, name| {
            let colors = cx.theme().colors().clone();
            let selected = ButtonStyle::Selected.enabled(None, cx);
            assert_eq!(selected.background, colors.ghost_element_selected, "{name}");
            assert_eq!(selected.border_color, colors.border_selected, "{name}");
            let segment = ButtonStyle::Segment.enabled(None, cx);
            assert_eq!(segment.background, colors.element_selected, "{name}");
            assert_eq!(segment.border_color, colors.border_focused, "{name}");
        });
    }

    #[gpui::test]
    fn a_destructive_button_uses_the_danger_tokens(cx: &mut TestAppContext) {
        each_appearance(cx, |cx, name| {
            let enabled = ButtonStyle::Tinted(TintColor::Error).enabled(None, cx);
            assert_eq!(
                enabled.background,
                crate::brand_danger_background(cx),
                "{name}"
            );
            assert_eq!(
                enabled.border_color,
                crate::brand_danger_border(cx),
                "{name}"
            );
            assert_eq!(
                ButtonStyle::Tinted(TintColor::Error).foreground(cx),
                Some(crate::brand_danger_text(cx)),
                "{name}"
            );
        });
    }

    /// A ghost button reserves no rim (so it keeps its width); every style that
    /// can show a border reserves it up front.
    #[test]
    fn only_the_rimless_styles_skip_the_border() {
        assert!(!ButtonStyle::Subtle.has_border());
        assert!(!ButtonStyle::Transparent.has_border());
        for style in [
            ButtonStyle::Filled,
            ButtonStyle::Brand,
            ButtonStyle::Outlined,
            ButtonStyle::Selected,
            ButtonStyle::Segment,
            ButtonStyle::Tinted(TintColor::Error),
        ] {
            assert!(style.has_border(), "{style:?}");
        }
    }

    #[test]
    fn labels_are_thirteen_pixels_in_tall_buttons_and_twelve_below() {
        assert!(matches!(ButtonSize::Large.label_size(), LabelSize::Default));
        assert!(matches!(
            ButtonSize::Medium.label_size(),
            LabelSize::Default
        ));
        assert!(matches!(ButtonSize::Default.label_size(), LabelSize::Small));
        assert!(matches!(ButtonSize::Compact.label_size(), LabelSize::Small));
    }

    #[test]
    fn radii_follow_the_designs_heights() {
        assert_eq!(ButtonSize::Large.radius(), px(9.));
        assert_eq!(ButtonSize::Medium.radius(), px(8.));
        assert_eq!(ButtonSize::Default.radius(), px(7.));
        assert_eq!(ButtonSize::Compact.radius(), px(6.));
    }

    /// A selected accent button is the brand's solid fill, so pressing it has to
    /// darken that fill the way pressing a `Brand` button does; the tint's own
    /// pressed colour is a different, lighter orange.
    #[gpui::test]
    fn a_pressed_accent_button_darkens_the_brand_fill(cx: &mut TestAppContext) {
        cx.update(|cx| {
            theme::init(theme::LoadThemes::JustBase, cx);
            let pressed = ButtonStyle::Tinted(TintColor::Accent).active(cx);
            assert_eq!(pressed.background, crate::brand_solid_active(cx));
            assert_eq!(pressed.label_color, crate::brand_on_solid(cx));
        });
    }
}
