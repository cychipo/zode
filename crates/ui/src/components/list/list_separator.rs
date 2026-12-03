use crate::design_metrics::overlay;
use crate::prelude::*;

#[derive(IntoElement)]
pub struct ListSeparator;

impl RenderOnce for ListSeparator {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        div()
            .h_px()
            .w_auto()
            .mx(rems_from_px(overlay::MENU_SEPARATOR_MARGIN_X))
            .my(rems_from_px(overlay::MENU_SEPARATOR_MARGIN_Y))
            .bg(cx.theme().colors().border)
    }
}
