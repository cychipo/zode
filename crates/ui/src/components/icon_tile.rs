use gpui::{Div, Pixels};

use crate::prelude::*;

/// The rounded square an empty state or a new-tab page puts its icon in: the
/// panel fill, a one-pixel border and a muted glyph, centred.
pub fn icon_tile(icon: IconName, tile: Pixels, radius: Pixels, icon_size: f32, cx: &App) -> Div {
    let colors = cx.theme().colors();
    h_flex()
        .size(tile)
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(radius)
        .bg(colors.panel_background)
        .border_1()
        .border_color(colors.border)
        .child(
            Icon::new(icon)
                .size(IconSize::Custom(rems_from_px(icon_size)))
                .color(Color::Muted),
        )
}

/// The tile a dialog's header opens with when the dialog is about the account or
/// the app itself: the primary button's gradient and rim round a glyph in the
/// primary text colour.
pub fn brand_tile(icon: IconName, tile: Pixels, radius: Pixels, icon_size: f32, cx: &App) -> Div {
    h_flex()
        .size(tile)
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(radius)
        .bg(crate::brand_primary_gradient(cx))
        .border_1()
        .border_color(crate::brand_solid_border(cx))
        .child(
            Icon::new(icon)
                .size(IconSize::Custom(rems_from_px(icon_size)))
                .color(Color::Custom(crate::brand_on_solid(cx))),
        )
}
