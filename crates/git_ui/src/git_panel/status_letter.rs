//! The one-letter git state that leads a changed-file row.

use git::status::FileStatus;
use gpui::{App, FontWeight, Hsla, IntoElement};
use theme::ActiveTheme;
use ui::prelude::*;

/// The letter and colour for a file's state. The order matches `GitStatusIcon`, so
/// a file that is both added and modified reads the same in the list and the graph.
pub(super) fn status_letter(status: FileStatus, cx: &App) -> (&'static str, Hsla) {
    let colors = cx.theme().colors();
    if status.is_conflicted() {
        ("!", colors.version_control_conflict)
    } else if status.is_deleted() {
        ("D", colors.version_control_deleted)
    } else if status.is_modified() {
        ("M", colors.version_control_modified)
    } else if status.is_untracked() {
        ("U", colors.version_control_added)
    } else {
        ("A", colors.version_control_added)
    }
}

/// The letter in a small bordered box, the way the design leads each row with its state.
pub(super) fn status_chip(letter: &'static str, color: Hsla) -> impl IntoElement {
    div()
        .flex_none()
        .size(px(16.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .border_1()
        .border_color(color.opacity(0.5))
        .child(
            Label::new(letter)
                .size(LabelSize::XSmall)
                .weight(FontWeight::SEMIBOLD)
                .color(Color::Custom(color)),
        )
}
