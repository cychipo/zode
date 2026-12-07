use crate::design_metrics::overlay;
use crate::{IconButtonShape, TintColor, prelude::*};
use component::{Component, ComponentScope, example_group, single_example};

use gpui::{prelude::FluentBuilder, *};
use smallvec::SmallVec;
use theme::ActiveTheme;

/// The modal title's size, in the design's pixels.
const MODAL_TITLE_SIZE: f32 = 15.;

#[derive(IntoElement, RegisterComponent)]
pub struct Modal {
    id: ElementId,
    header: ModalHeader,
    children: SmallVec<[AnyElement; 2]>,
    footer: Option<ModalFooter>,
    container_id: ElementId,
    container_scroll_handler: Option<ScrollHandle>,
}

impl Modal {
    pub fn new(id: impl Into<SharedString>, scroll_handle: Option<ScrollHandle>) -> Self {
        let id = id.into();

        let container_id = ElementId::Name(format!("{}_container", id).into());
        Self {
            id: ElementId::Name(id),
            header: ModalHeader::new(),
            children: SmallVec::new(),
            footer: None,
            container_id,
            container_scroll_handler: scroll_handle,
        }
    }

    pub fn header(mut self, header: ModalHeader) -> Self {
        self.header = header;
        self
    }

    pub fn section(mut self, section: Section) -> Self {
        self.children.push(section.into_any_element());
        self
    }

    pub fn footer(mut self, footer: ModalFooter) -> Self {
        self.footer = Some(footer);
        self
    }

    pub fn show_dismiss(mut self, show: bool) -> Self {
        self.header.show_dismiss_button = show;
        self
    }

    pub fn show_back(mut self, show: bool) -> Self {
        self.header.show_back_button = show;
        self
    }
}

impl ParentElement for Modal {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements)
    }
}

impl RenderOnce for Modal {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        v_flex()
            .id(self.id.clone())
            .size_full()
            .flex_1()
            .overflow_hidden()
            .child(self.header)
            .child(
                v_flex()
                    .id(self.container_id.clone())
                    .w_full()
                    .flex_1()
                    .py(rems_from_px(overlay::MODAL_BODY_PADDING_Y))
                    .gap(DynamicSpacing::Base08.rems(cx))
                    .when_some(
                        self.container_scroll_handler,
                        |this, container_scroll_handle| {
                            this.overflow_y_scroll()
                                .track_scroll(&container_scroll_handle)
                        },
                    )
                    .children(self.children),
            )
            .children(self.footer)
    }
}

impl Component for Modal {
    fn scope() -> ComponentScope {
        ComponentScope::Notification
    }

    fn description() -> Option<&'static str> {
        Some(
            "A header with a title and subtitle, a body, and a footer bar under a hairline with the actions right aligned.",
        )
    }

    fn preview(_window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        let modal = Modal::new("modal-preview", None)
            .header(
                ModalHeader::new()
                    .headline("Discard changes")
                    .description("The open files will be reverted to their last saved state.")
                    .show_dismiss_button(true),
            )
            .section(Section::new().child(Label::new("This cannot be undone.")))
            .footer(
                ModalFooter::new()
                    .start_slot(Button::new("modal-preview-help", "Learn more"))
                    .end_slot(
                        h_flex()
                            .gap_2()
                            .child(Button::new("modal-preview-cancel", "Cancel"))
                            .child(
                                Button::new("modal-preview-confirm", "Discard")
                                    .style(ButtonStyle::Tinted(TintColor::Error)),
                            ),
                    ),
            );

        Some(
            example_group(vec![single_example(
                "Header, body, footer",
                v_flex()
                    .w(px(460.))
                    .elevation_3(cx)
                    .overflow_hidden()
                    .child(modal)
                    .into_any_element(),
            )])
            .into_any_element(),
        )
    }
}

#[derive(IntoElement)]
pub struct ModalHeader {
    icon: Option<Icon>,
    tile: Option<AnyElement>,
    headline: Option<SharedString>,
    description: Option<SharedString>,
    children: SmallVec<[AnyElement; 2]>,
    show_dismiss_button: bool,
    show_back_button: bool,
}

impl Default for ModalHeader {
    fn default() -> Self {
        Self::new()
    }
}

impl ModalHeader {
    pub fn new() -> Self {
        Self {
            icon: None,
            tile: None,
            headline: None,
            description: None,
            children: SmallVec::new(),
            show_dismiss_button: false,
            show_back_button: false,
        }
    }

    /// A tile at the header's leading edge, as tall as the title and its
    /// description together.
    pub fn tile(mut self, tile: impl IntoElement) -> Self {
        self.tile = Some(tile.into_any_element());
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Set the headline of the modal.
    ///
    /// This will insert the headline as the first item
    /// of `children` if it is not already present.
    pub fn headline(mut self, headline: impl Into<SharedString>) -> Self {
        self.headline = Some(headline.into());
        self
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn show_dismiss_button(mut self, show: bool) -> Self {
        self.show_dismiss_button = show;
        self
    }

    pub fn show_back_button(mut self, show: bool) -> Self {
        self.show_back_button = show;
        self
    }
}

impl ParentElement for ModalHeader {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements)
    }
}

/// Space a modal leaves free at the right of its top row, where the workspace
/// floats a close button over modals that draw none of their own.
pub const MODAL_CLOSE_BUTTON_GUTTER: Pixels = px(40.);

impl RenderOnce for ModalHeader {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut children = self.children;
        let has_description = self.description.is_some();

        if let Some(headline) = self.headline {
            children.insert(
                0,
                Label::new(headline)
                    .size(LabelSize::Custom(rems_from_px(MODAL_TITLE_SIZE)))
                    .weight(FontWeight::SEMIBOLD)
                    .into_any_element(),
            );
        }

        h_flex()
            .min_w_0()
            .flex_none()
            .justify_between()
            .w_full()
            .px(rems_from_px(overlay::MODAL_HEADER_PADDING_X))
            // A header without its own dismiss button is a modal's top row, under
            // the close button the workspace floats there.
            .when(!self.show_dismiss_button, |this| {
                this.pr(rems_from_px(MODAL_CLOSE_BUTTON_GUTTER.as_f32()))
            })
            .pt(rems_from_px(overlay::MODAL_HEADER_PADDING_TOP))
            .pb(DynamicSpacing::Base04.rems(cx))
            .gap(DynamicSpacing::Base08.rems(cx))
            .when_some(self.tile, |this, tile| {
                // A title alone sits level with the tile's middle; with a
                // description under it the two stack against the tile's height.
                this.when(has_description, |this| this.items_start())
                    .when(!has_description, |this| this.items_center())
                    .gap(rems_from_px(overlay::MODAL_HEADER_TILE_GAP))
                    .child(tile)
            })
            .when(self.show_back_button, |this| {
                this.child(
                    IconButton::new("back", IconName::ArrowLeft)
                        .shape(IconButtonShape::Square)
                        .on_click(|_, window, cx| {
                            window.dispatch_action(menu::Cancel.boxed_clone(), cx);
                        }),
                )
            })
            .child(
                v_flex()
                    .min_w_0()
                    .flex_1()
                    .child(
                        h_flex()
                            .w_full()
                            .gap_1()
                            .justify_between()
                            .child(
                                h_flex()
                                    .gap_1()
                                    .when_some(self.icon, |this, icon| this.child(icon))
                                    .children(children),
                            )
                            .when(self.show_dismiss_button, |this| {
                                this.child(
                                    IconButton::new("dismiss", IconName::Close)
                                        .icon_size(IconSize::Small)
                                        .on_click(|_, window, cx| {
                                            window.dispatch_action(menu::Cancel.boxed_clone(), cx);
                                        }),
                                )
                            }),
                    )
                    .when_some(self.description, |this, description| {
                        this.child(
                            Label::new(description)
                                .size(LabelSize::Small)
                                .color(Color::Muted)
                                .mb_2()
                                .flex_1(),
                        )
                    }),
            )
    }
}

#[derive(IntoElement)]
pub struct ModalRow {
    children: SmallVec<[AnyElement; 2]>,
}

impl Default for ModalRow {
    fn default() -> Self {
        Self::new()
    }
}

impl ModalRow {
    pub fn new() -> Self {
        Self {
            children: SmallVec::new(),
        }
    }
}

impl ParentElement for ModalRow {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements)
    }
}

impl RenderOnce for ModalRow {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        h_flex().w_full().py_1().children(self.children)
    }
}

#[derive(IntoElement)]
pub struct ModalFooter {
    start_slot: Option<AnyElement>,
    end_slot: Option<AnyElement>,
}

impl Default for ModalFooter {
    fn default() -> Self {
        Self::new()
    }
}

impl ModalFooter {
    pub fn new() -> Self {
        Self {
            start_slot: None,
            end_slot: None,
        }
    }

    pub fn start_slot<E: IntoElement>(mut self, start_slot: impl Into<Option<E>>) -> Self {
        self.start_slot = start_slot.into().map(IntoElement::into_any_element);
        self
    }

    pub fn end_slot<E: IntoElement>(mut self, end_slot: impl Into<Option<E>>) -> Self {
        self.end_slot = end_slot.into().map(IntoElement::into_any_element);
        self
    }
}

impl RenderOnce for ModalFooter {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = ModalFooterColors::resolve(cx);
        h_flex()
            .w_full()
            .px(rems_from_px(overlay::MODAL_FOOTER_PADDING_X))
            .py(rems_from_px(overlay::MODAL_FOOTER_PADDING_Y))
            .flex_none()
            .justify_between()
            .gap(rems_from_px(overlay::MODAL_FOOTER_GAP))
            .bg(colors.background)
            .border_t_1()
            .border_color(colors.border)
            // The shell is drawn one border inside the modal's own corners.
            .rounded_b(px(overlay::MODAL_RADIUS - 1.))
            .child(
                h_flex()
                    .gap(rems_from_px(overlay::MODAL_FOOTER_GAP))
                    .when_some(self.start_slot, |this, start_slot| this.child(start_slot)),
            )
            .child(
                h_flex()
                    .gap(rems_from_px(overlay::MODAL_FOOTER_GAP))
                    .when_some(self.end_slot, |this, end_slot| this.child(end_slot)),
            )
    }
}

/// The footer bar: the editor's fill, so it reads as a step below the modal body,
/// under a hairline.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ModalFooterColors {
    background: Hsla,
    border: Hsla,
}

impl ModalFooterColors {
    fn resolve(cx: &App) -> Self {
        let colors = cx.theme().colors();
        Self {
            background: colors.editor_background,
            border: colors.border,
        }
    }
}

#[derive(IntoElement)]
pub struct Section {
    contained: bool,
    padded: bool,
    header: Option<SectionHeader>,
    meta: Option<SharedString>,
    children: SmallVec<[AnyElement; 2]>,
}

impl Default for Section {
    fn default() -> Self {
        Self::new()
    }
}

impl Section {
    pub fn new() -> Self {
        Self {
            contained: false,
            padded: true,
            header: None,
            meta: None,
            children: SmallVec::new(),
        }
    }

    pub fn new_contained() -> Self {
        Self {
            contained: true,
            padded: true,
            header: None,
            meta: None,
            children: SmallVec::new(),
        }
    }

    pub fn contained(mut self, contained: bool) -> Self {
        self.contained = contained;
        self
    }

    pub fn header(mut self, header: SectionHeader) -> Self {
        self.header = Some(header);
        self
    }

    pub fn meta(mut self, meta: impl Into<SharedString>) -> Self {
        self.meta = Some(meta.into());
        self
    }
    pub fn padded(mut self, padded: bool) -> Self {
        self.padded = padded;
        self
    }
}

impl ParentElement for Section {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements)
    }
}

impl RenderOnce for Section {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut section_bg = cx.theme().colors().text;
        section_bg.fade_out(0.96);

        let children = if self.contained {
            v_flex()
                .flex_1()
                .when(self.padded, |this| {
                    this.px(rems_from_px(overlay::MODAL_BODY_PADDING_X))
                })
                .child(
                    v_flex()
                        .w_full()
                        .rounded_sm()
                        .border_1()
                        .border_color(cx.theme().colors().border)
                        .bg(section_bg)
                        .child(
                            div()
                                .flex()
                                .flex_1()
                                .pb_2()
                                .size_full()
                                .children(self.children),
                        ),
                )
        } else {
            v_flex()
                .w_full()
                .flex_1()
                .gap_y(DynamicSpacing::Base04.rems(cx))
                .pb_2()
                .when(self.padded, |this| {
                    this.px(rems_from_px(overlay::MODAL_BODY_PADDING_X))
                })
                .children(self.children)
        };

        v_flex()
            .size_full()
            .flex_1()
            .child(
                v_flex()
                    .flex_none()
                    .px(rems_from_px(overlay::MODAL_BODY_PADDING_X))
                    .children(self.header)
                    .when_some(self.meta, |this, meta| {
                        this.child(Label::new(meta).size(LabelSize::Small).color(Color::Muted))
                    }),
            )
            .child(children)
            // fill any leftover space
            .child(div().flex().flex_1())
    }
}

#[derive(IntoElement)]
pub struct SectionHeader {
    /// The label of the header.
    label: SharedString,
    /// A slot for content that appears after the label, usually on the other side of the header.
    /// This might be a button, a disclosure arrow, a face pile, etc.
    end_slot: Option<AnyElement>,
}

impl SectionHeader {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            end_slot: None,
        }
    }

    pub fn end_slot<E: IntoElement>(mut self, end_slot: impl Into<Option<E>>) -> Self {
        self.end_slot = end_slot.into().map(IntoElement::into_any_element);
        self
    }
}

impl RenderOnce for SectionHeader {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        h_flex()
            .id(self.label.clone())
            .w_full()
            .px(DynamicSpacing::Base08.rems(cx))
            .child(
                div()
                    .h_7()
                    .flex()
                    .items_center()
                    .justify_between()
                    .w_full()
                    .gap(DynamicSpacing::Base04.rems(cx))
                    .child(
                        div().flex_1().child(
                            Label::new(self.label.clone())
                                .size(LabelSize::Small)
                                .into_element(),
                        ),
                    )
                    .child(h_flex().children(self.end_slot)),
            )
    }
}

impl From<SharedString> for SectionHeader {
    fn from(val: SharedString) -> Self {
        SectionHeader::new(val)
    }
}

impl From<&'static str> for SectionHeader {
    fn from(val: &'static str) -> Self {
        let label: SharedString = val.into();
        SectionHeader::new(label)
    }
}

#[cfg(test)]
mod tests {
    use gpui::{AbsoluteLength, TestAppContext};

    use super::ModalFooterColors;
    use crate::prelude::*;
    use crate::styles::test_support::{APPEARANCES, use_appearance};
    use crate::{ElevationIndex, OverlayShadow};

    #[gpui::test]
    fn the_footer_bar_is_the_editor_fill_under_a_hairline(cx: &mut TestAppContext) {
        for appearance in APPEARANCES {
            cx.update(|cx| {
                use_appearance(cx, appearance);
                let colors = cx.theme().colors().clone();
                let footer = ModalFooterColors::resolve(cx);
                assert_eq!(
                    footer.background, colors.editor_background,
                    "{appearance:?}"
                );
                assert_eq!(footer.border, colors.border, "{appearance:?}");
                assert_ne!(footer.background, colors.elevated_surface_background);
            });
        }
    }

    #[gpui::test]
    fn a_modal_shell_is_14_round_outlined_with_the_control_border(cx: &mut TestAppContext) {
        for appearance in APPEARANCES {
            cx.update(|cx| {
                use_appearance(cx, appearance);
                assert_eq!(ElevationIndex::ModalSurface.corner_radius(), px(14.));
                let mut shell = div().elevation_3(cx);
                let style = shell.style();
                assert_eq!(
                    style.border_color,
                    Some(cx.theme().colors().border_selected),
                    "{appearance:?}"
                );
                assert_eq!(
                    style.background,
                    Some(cx.theme().colors().elevated_surface_background.into()),
                    "{appearance:?}"
                );
                assert_eq!(
                    style.corner_radii.top_left,
                    Some(AbsoluteLength::Pixels(px(14.))),
                    "{appearance:?}"
                );
                assert_eq!(
                    style.box_shadow,
                    Some(OverlayShadow::Modal.shadows(cx)),
                    "{appearance:?}"
                );
            });
        }
    }
}
