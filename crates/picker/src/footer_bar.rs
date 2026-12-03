use gpui::{App, Div, Pixels, Styled, px};
use theme::ActiveTheme;
use ui::h_flex;

/// The bar under a modal picker's list: the editor's fill under a hairline, with
/// its bottom corners following the modal's, which sits one border outside it.
pub fn footer_bar(modal_corner_radius: Pixels, cx: &App) -> Div {
    let colors = cx.theme().colors();
    h_flex()
        .w_full()
        .bg(colors.editor_background)
        .border_t_1()
        .border_color(colors.border)
        .rounded_b((modal_corner_radius - px(1.)).max(px(0.)))
}
