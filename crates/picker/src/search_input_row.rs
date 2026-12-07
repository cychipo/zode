use std::sync::Arc;

use gpui::{App, Div, Pixels, Window};
use theme::ActiveTheme;
use ui::{Icon, IconName, IconSize, Label, LabelSize, prelude::*};
use ui_input::ErasedEditor;

/// How a modal picker draws the row that holds its query editor.
pub struct SearchInputRow {
    /// Height at the design's 16px UI font; the row grows with the UI font.
    pub height: Pixels,
    /// Space between the row's edge and its icon or chip.
    pub side_padding: Pixels,
    pub icon_size: Pixels,
    /// Whether to show the `Esc` hint at the right.
    pub escape_hint: bool,
}

impl SearchInputRow {
    pub fn render(&self, editor: &Arc<dyn ErasedEditor>, window: &mut Window, cx: &App) -> Div {
        let border = cx.theme().colors().border;

        h_flex()
            .overflow_hidden()
            .flex_none()
            .items_center()
            .gap(rems_from_px(10.))
            .debug_selector(|| "picker-editor-row".into())
            .h(rems_from_px(self.height.as_f32()))
            .pl(rems_from_px(self.side_padding.as_f32()))
            .pr(rems_from_px(workspace::MODAL_CLOSE_BUTTON_GUTTER.as_f32()))
            .child(
                div().debug_selector(|| "picker-search-icon".into()).child(
                    Icon::new(IconName::MagnifyingGlass)
                        .size(IconSize::Custom(rems_from_px(self.icon_size.as_f32())))
                        .color(Color::Muted),
                ),
            )
            .child(div().flex_1().min_w_0().child(editor.render(window, cx)))
            .when(self.escape_hint, |row| {
                row.child(
                    div()
                        .debug_selector(|| "picker-escape-hint".into())
                        .flex_none()
                        .px(rems_from_px(6.))
                        .py(rems_from_px(1.))
                        .rounded(rems_from_px(5.))
                        .border_1()
                        .border_color(border)
                        .child(
                            Label::new("Esc")
                                .size(LabelSize::XSmall)
                                .color(Color::Muted),
                        ),
                )
            })
    }
}
