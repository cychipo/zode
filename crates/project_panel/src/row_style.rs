//! What an Explorer row is drawn with: its fill and ring in each state, and the
//! colour of its name.

use gpui::{App, Hsla};
use theme::ActiveTheme;
use ui::{Color, brand_text_secondary};

pub(crate) struct ItemColors {
    pub default: Hsla,
    pub hover: Hsla,
    pub drag_over: Hsla,
    /// The fill of a row that is selected or marked.
    pub selected: Hsla,
    /// The one-pixel ring round a selected row.
    pub ring: Hsla,
    /// The ring while the panel has keyboard focus.
    pub focused: Hsla,
}

pub(crate) fn item_colors(is_sticky: bool, cx: &App) -> ItemColors {
    let colors = cx.theme().colors();

    ItemColors {
        default: if is_sticky {
            colors.panel_overlay_background
        } else {
            colors.panel_background
        },
        hover: if is_sticky {
            colors.panel_overlay_hover
        } else {
            colors.ghost_element_hover
        },
        selected: colors.ghost_element_selected,
        ring: colors.border_selected,
        focused: colors.panel_focused_border,
        drag_over: colors.drop_target_background,
    }
}

/// The colour a row's name is drawn in.
///
/// A git state, an ignored entry and a selected row keep what
/// `entry_git_aware_label_color` gave them. An entry with none of those is a
/// folder in the primary text colour or a file one step quieter, which is how
/// the design tells the two apart without an icon.
pub(crate) fn entry_name_color(git_aware: Color, is_dir: bool, cx: &App) -> Color {
    if git_aware != Color::Muted {
        git_aware
    } else if is_dir {
        Color::Default
    } else {
        Color::Custom(brand_text_secondary(cx))
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::project_panel_tests::init_test;

    #[gpui::test]
    fn a_selected_row_is_raised_with_a_control_ring_and_a_hovered_one_only_raised(
        cx: &mut TestAppContext,
    ) {
        init_test(cx);
        cx.update(|cx| {
            let theme_colors = cx.theme().colors().clone();
            let colors = item_colors(false, cx);
            assert_eq!(colors.selected, theme_colors.ghost_element_selected);
            assert_eq!(colors.ring, theme_colors.border_selected);
            assert_eq!(colors.hover, theme_colors.ghost_element_hover);
            assert_eq!(colors.default, theme_colors.panel_background);
            assert_ne!(
                colors.ring, colors.default,
                "the ring has to be visible on the panel"
            );
        });
    }

    #[gpui::test]
    fn a_sticky_row_hovers_on_the_overlay_fill(cx: &mut TestAppContext) {
        init_test(cx);
        cx.update(|cx| {
            let theme_colors = cx.theme().colors().clone();
            let colors = item_colors(true, cx);
            assert_eq!(colors.default, theme_colors.panel_overlay_background);
            assert_eq!(colors.hover, theme_colors.panel_overlay_hover);
        });
    }

    #[gpui::test]
    fn folders_are_primary_text_and_files_the_secondary_step(cx: &mut TestAppContext) {
        init_test(cx);
        cx.update(|cx| {
            assert_eq!(entry_name_color(Color::Muted, true, cx), Color::Default);
            assert_eq!(
                entry_name_color(Color::Muted, false, cx),
                Color::Custom(brand_text_secondary(cx))
            );
        });
    }

    #[gpui::test]
    fn a_git_state_a_selection_and_an_ignored_entry_keep_their_own_colour(cx: &mut TestAppContext) {
        init_test(cx);
        cx.update(|cx| {
            for color in [
                Color::Modified,
                Color::Created,
                Color::Deleted,
                Color::Conflict,
                Color::Ignored,
                Color::Default,
            ] {
                for is_dir in [true, false] {
                    assert_eq!(entry_name_color(color, is_dir, cx), color);
                }
            }
        });
    }
}
