//! The one-letter git state at the end of a changed-file row.

use git::status::FileStatus;
use gpui::{App, Hsla};
use theme::ActiveTheme;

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
