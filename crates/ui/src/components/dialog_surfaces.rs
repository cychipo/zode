use gpui::Div;

use super::callout::SeverityColors;
use crate::Severity;
use crate::design_metrics::dialog as metrics;
use crate::prelude::*;

/// A message in a dialog's body: the severity's fill and border round the text,
/// with the icon or words the caller adds inside.
///
/// Error is the design's error banner (`error.banner.bg` and `.border`); the
/// caller sets the text colour, which for an error is the error colour and for a
/// link inside it the banner link colour.
pub fn dialog_banner(severity: Severity, cx: &App) -> Div {
    let colors = SeverityColors::resolve(severity, cx);
    h_flex()
        .w_full()
        .items_start()
        .gap(px(metrics::BANNER_GAP))
        .px(px(metrics::BANNER_PADDING_X))
        .py(px(metrics::BANNER_PADDING_Y))
        .rounded(px(metrics::CARD_RADIUS))
        .border_1()
        .border_color(colors.border)
        .bg(colors.background)
}

/// A card set into a dialog's body, in the editor fill: rows of a list, the
/// three transfers of the sync dialog.
pub fn dialog_card(cx: &App) -> Div {
    let colors = cx.theme().colors();
    v_flex()
        .w_full()
        .overflow_hidden()
        .rounded(px(metrics::CARD_RADIUS))
        .border_1()
        .border_color(colors.border)
        .bg(colors.editor_background)
}

/// A well set into a dialog's body, in the chrome fill: the recovery key, the
/// pairing code.
pub fn dialog_well(cx: &App) -> Div {
    let colors = cx.theme().colors();
    v_flex()
        .w_full()
        .rounded(px(metrics::CARD_RADIUS))
        .border_1()
        .border_color(colors.border)
        .bg(colors.background)
}

/// A code read aloud between two screens, one box to a character: the chrome
/// fill, the selected border and the buffer font.
pub fn code_boxes(code: &str, cx: &App) -> Div {
    let colors = cx.theme().colors();
    h_flex()
        .debug_selector(|| "code-boxes".into())
        .gap(px(metrics::CODE_BOX_GAP))
        .children(code.chars().map(|character| {
            div()
                .w(px(metrics::CODE_BOX_WIDTH))
                .h(px(metrics::CODE_BOX_HEIGHT))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(metrics::CODE_BOX_RADIUS))
                .border_1()
                .border_color(colors.border_selected)
                .bg(colors.background)
                .font_buffer(cx)
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_size(px(metrics::CODE_BOX_FONT))
                .text_color(colors.text)
                .child(character.to_string())
        }))
}

/// The tile at the head of a project-appearance dialog: a rounded square with
/// bold letters, whose fill and letter colour the caller sets.
pub fn preview_tile(text: impl Into<SharedString>, cx: &App) -> Div {
    h_flex()
        .size(px(metrics::PREVIEW_TILE))
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(metrics::PREVIEW_TILE_RADIUS))
        .border_1()
        .border_color(crate::brand_solid_border(cx))
        .text_size(px(metrics::PREVIEW_TILE_FONT))
        .font_weight(gpui::FontWeight::BOLD)
        .child(text.into())
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::styles::test_support::{APPEARANCES, use_appearance};

    #[gpui::test]
    fn an_error_banner_takes_the_status_pair_in_both_appearances(cx: &mut TestAppContext) {
        for appearance in APPEARANCES {
            cx.update(|cx| {
                use_appearance(cx, appearance);
                let status = cx.theme().status().clone();
                let colors = SeverityColors::resolve(Severity::Error, cx);
                assert_eq!(colors.background, status.error_background, "{appearance:?}");
                assert_eq!(colors.border, status.error_border, "{appearance:?}");
                let mut banner = dialog_banner(Severity::Error, cx);
                let style = gpui::Styled::style(&mut banner);
                assert_eq!(
                    style
                        .background
                        .as_ref()
                        .and_then(|fill| fill.color().and_then(|background| background.as_solid())),
                    Some(status.error_background),
                    "{appearance:?}"
                );
                assert_eq!(
                    style.border_color,
                    Some(status.error_border),
                    "{appearance:?}"
                );
            });
        }
    }

    #[gpui::test]
    fn a_card_is_the_editor_fill_and_a_well_is_the_chrome_fill(cx: &mut TestAppContext) {
        for appearance in APPEARANCES {
            cx.update(|cx| {
                use_appearance(cx, appearance);
                let colors = cx.theme().colors().clone();
                let mut card = dialog_card(cx);
                let mut well = dialog_well(cx);
                let fill = |element: &mut Div| {
                    gpui::Styled::style(element)
                        .background
                        .as_ref()
                        .and_then(|fill| fill.color().and_then(|background| background.as_solid()))
                };
                assert_eq!(
                    fill(&mut card),
                    Some(colors.editor_background),
                    "{appearance:?}"
                );
                assert_eq!(fill(&mut well), Some(colors.background), "{appearance:?}");
                assert_ne!(colors.editor_background, colors.background);
            });
        }
    }
}
