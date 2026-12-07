//! How a diff is dressed: the fill behind an added or deleted line, and the chip
//! that names a file's state in a multi-file diff's header.

use buffer_diff::{DiffHunkStatus, DiffHunkStatusKind};
use git::status::FileStatus;
use gpui::{App, Hsla, IntoElement, ParentElement as _, Pixels, Styled as _, div, px};
use theme::ActiveTheme as _;
use ui::{design_metrics::diff as metrics, rems_from_px};

/// The word and colour a file's state is shown with.
pub(crate) fn file_status_chip_parts(status: FileStatus, cx: &App) -> (&'static str, Hsla) {
    let colors = cx.theme().colors();
    if status.is_conflicted() {
        ("Conflict", colors.version_control_conflict)
    } else if status.is_deleted() {
        ("Deleted", colors.version_control_deleted)
    } else if status.is_modified() {
        ("Modified", colors.version_control_modified)
    } else if status.is_untracked() {
        ("Untracked", colors.version_control_added)
    } else {
        ("Added", colors.version_control_added)
    }
}

/// The small outlined tag after a file's name: the state in its own colour on a
/// control-coloured hairline.
pub(crate) fn render_file_status_chip(status: FileStatus, cx: &App) -> impl IntoElement {
    let (label, color) = file_status_chip_parts(status, cx);
    div()
        .flex_shrink_0()
        .px(px(metrics::FILE_HEADER_CHIP_PADDING_X))
        .py(px(1.))
        .rounded(px(metrics::FILE_HEADER_CHIP_RADIUS))
        .border_1()
        .border_color(cx.theme().colors().border_selected)
        .text_size(rems_from_px(metrics::FILE_HEADER_CHIP_SIZE))
        .text_color(color)
        .child(label)
}

/// The width a changed line's bar is painted at, inside a gutter strip of `strip_width`: the
/// design's 3 px, or the strip itself when that is narrower. The strip's own width is what the
/// click target for staging a hunk is sized from, so only the paint is narrowed.
pub(crate) fn changed_line_bar_width(strip_width: Pixels) -> Pixels {
    strip_width.min(px(metrics::BAR_WIDTH))
}

/// The fill behind the lines of a hunk that were added, or deleted.
pub(crate) fn changed_line_fill(added: bool, cx: &App) -> Hsla {
    let status = cx.theme().status();
    if added {
        status.created_background
    } else {
        status.deleted_background
    }
}

/// A line number takes its line's colour when the line was added or deleted, so
/// the number column reads as part of the change.
pub(crate) fn changed_line_number_color(
    status: Option<DiffHunkStatus>,
    otherwise: Hsla,
    cx: &App,
) -> Hsla {
    let colors = cx.theme().colors();
    match status.map(|status| status.kind) {
        Some(DiffHunkStatusKind::Added) => colors.version_control_added,
        Some(DiffHunkStatusKind::Deleted) => colors.version_control_deleted,
        _ => otherwise,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use theme::{DEFAULT_DARK_THEME, DEFAULT_LIGHT_THEME, GlobalTheme, ThemeRegistry};

    use git::status::{StatusCode, TrackedStatus, UnmergedStatus, UnmergedStatusCode};

    fn tracked(index_status: StatusCode, worktree_status: StatusCode) -> FileStatus {
        FileStatus::Tracked(TrackedStatus {
            index_status,
            worktree_status,
        })
    }

    #[gpui::test]
    fn each_state_gets_its_own_word_and_colour_in_both_appearances(cx: &mut TestAppContext) {
        crate::editor_tests::init_test(cx, |_| {});
        cx.update(|cx| {
            for name in [DEFAULT_DARK_THEME, DEFAULT_LIGHT_THEME] {
                let theme = ThemeRegistry::global(cx)
                    .get(name)
                    .expect("the base themes are registered");
                GlobalTheme::update_theme(cx, std::sync::Arc::new((*theme).clone()));
                let colors = cx.theme().colors().clone();

                let conflicted = FileStatus::Unmerged(UnmergedStatus {
                    first_head: UnmergedStatusCode::Updated,
                    second_head: UnmergedStatusCode::Updated,
                });
                let cases = [
                    (conflicted, "Conflict", colors.version_control_conflict),
                    (
                        tracked(StatusCode::Unmodified, StatusCode::Deleted),
                        "Deleted",
                        colors.version_control_deleted,
                    ),
                    (
                        tracked(StatusCode::Unmodified, StatusCode::Modified),
                        "Modified",
                        colors.version_control_modified,
                    ),
                    (
                        FileStatus::Untracked,
                        "Untracked",
                        colors.version_control_added,
                    ),
                    (
                        tracked(StatusCode::Added, StatusCode::Unmodified),
                        "Added",
                        colors.version_control_added,
                    ),
                ];
                for (status, label, color) in cases {
                    assert_eq!(
                        file_status_chip_parts(status, cx),
                        (label, color),
                        "{name}: {label}"
                    );
                }
            }
        });
    }

    #[gpui::test]
    fn line_numbers_of_changed_lines_take_the_change_colour(cx: &mut TestAppContext) {
        crate::editor_tests::init_test(cx, |_| {});
        cx.update(|cx| {
            for name in [DEFAULT_DARK_THEME, DEFAULT_LIGHT_THEME] {
                let theme = ThemeRegistry::global(cx)
                    .get(name)
                    .expect("the base themes are registered");
                GlobalTheme::update_theme(cx, std::sync::Arc::new((*theme).clone()));
                let colors = cx.theme().colors().clone();
                let context = colors.editor_line_number;
                assert_eq!(
                    changed_line_number_color(Some(DiffHunkStatus::added_none()), context, cx),
                    colors.version_control_added,
                    "{name}"
                );
                assert_eq!(
                    changed_line_number_color(Some(DiffHunkStatus::deleted_none()), context, cx),
                    colors.version_control_deleted,
                    "{name}"
                );
                assert_eq!(
                    changed_line_number_color(None, context, cx),
                    context,
                    "{name}: a context line keeps the plain number colour"
                );
            }
        });
    }

    #[test]
    fn a_changed_lines_bar_is_three_pixels_wide_and_never_wider_than_its_strip() {
        assert_eq!(changed_line_bar_width(px(6.)), px(3.));
        assert_eq!(changed_line_bar_width(px(3.)), px(3.));
        assert_eq!(changed_line_bar_width(px(2.)), px(2.));
    }

    #[gpui::test]
    fn changed_lines_are_filled_from_the_status_backgrounds(cx: &mut TestAppContext) {
        crate::editor_tests::init_test(cx, |_| {});
        cx.update(|cx| {
            for name in [DEFAULT_DARK_THEME, DEFAULT_LIGHT_THEME] {
                let theme = ThemeRegistry::global(cx)
                    .get(name)
                    .expect("the base themes are registered");
                GlobalTheme::update_theme(cx, std::sync::Arc::new((*theme).clone()));
                let status = cx.theme().status().clone();
                assert_eq!(
                    changed_line_fill(true, cx),
                    status.created_background,
                    "{name}"
                );
                assert_eq!(
                    changed_line_fill(false, cx),
                    status.deleted_background,
                    "{name}"
                );
                assert_ne!(
                    changed_line_fill(true, cx),
                    changed_line_fill(false, cx),
                    "{name}: an added line and a deleted one must not share a fill"
                );
            }
        });
    }

    /// The merge-conflict stripes are drawn from their own theme keys, not from the diff fills,
    /// so painting added and deleted lines lighter must not let them blur together.
    #[test]
    fn conflict_markers_stay_stronger_than_the_diff_fills_in_the_zode_themes() {
        let themes: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/themes/zode/zode.json"
        )))
        .expect("the Zode theme file is valid JSON");
        let alpha = |style: &serde_json::Value, key: &str| -> (String, u8) {
            let value = style[key].as_str().expect(key);
            let hex = value.trim_start_matches('#');
            (
                hex[..6].to_string(),
                u8::from_str_radix(&hex[6..8], 16).expect("an alpha byte"),
            )
        };
        let themes = themes["themes"].as_array().expect("a list of themes");
        assert_eq!(themes.len(), 2, "Zode Dark and Zode Light");
        for theme in themes {
            let name = theme["name"].as_str().expect("a theme name");
            let style = &theme["style"];
            let (ours_rgb, ours_alpha) = alpha(style, "version_control.conflict_marker.ours");
            let (theirs_rgb, theirs_alpha) = alpha(style, "version_control.conflict_marker.theirs");
            let (created_rgb, created_alpha) = alpha(style, "created.background");
            let (deleted_rgb, deleted_alpha) = alpha(style, "deleted.background");
            assert_eq!(
                ours_rgb, created_rgb,
                "{name}: ours reads as the added side"
            );
            assert_eq!(
                theirs_rgb, deleted_rgb,
                "{name}: theirs reads as the deleted side"
            );
            assert_ne!(ours_rgb, theirs_rgb, "{name}: the two sides differ in hue");
            assert!(
                ours_alpha > created_alpha,
                "{name}: ours is stronger than an added line"
            );
            assert!(
                theirs_alpha > deleted_alpha,
                "{name}: theirs is stronger than a deleted line"
            );
        }
    }
}
