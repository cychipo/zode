//! The `Unified | Split` control that switches how a diff is laid out.

use fs::Fs;
use gpui::{Action as _, App, Entity};
use settings::{DiffViewStyle, Settings, update_settings_file};
use ui::{
    PlatformStyle, TextSize, ToggleButtonGroup, ToggleButtonGroupStyle, ToggleButtonSimple,
    Tooltip, prelude::*, render_modifiers,
};
use zode_actions::OpenSettingsAt;

use crate::{EditorSettings, SplittableEditor, ToggleSplitDiff};

/// The segmented control for one diff. A diff view hosts it in its own toolbar and tells the editor
/// so with `host_view_style_toggle`; every other diff gets it from the buffer search bar.
pub fn diff_view_style_toggle(
    splittable_editor: &Entity<SplittableEditor>,
    cx: &App,
) -> ToggleButtonGroup<ToggleButtonSimple, 2> {
    let editor_ref = splittable_editor.read(cx);
    let diff_view_style = editor_ref.diff_view_style();
    let is_split_set = diff_view_style == DiffViewStyle::Split;
    let is_split_active = editor_ref.is_split();
    let min_columns = EditorSettings::get_global(cx).minimum_split_diff_width as u32;

    ToggleButtonGroup::single_row(
        "diff-view-style",
        [
            ToggleButtonSimple::new("Unified", {
                let splittable_editor = splittable_editor.downgrade();
                move |_, window, cx| {
                    update_settings_file(<dyn Fs>::global(cx), cx, |settings, _| {
                        settings.editor.diff_view_style = Some(DiffViewStyle::Unified);
                    });
                    if diff_view_style == DiffViewStyle::Split {
                        splittable_editor
                            .update(cx, |editor, cx| {
                                editor.toggle_split(&ToggleSplitDiff, window, cx);
                            })
                            .ok();
                    }
                }
            }),
            ToggleButtonSimple::new("Split", {
                let splittable_editor = splittable_editor.downgrade();
                move |_, window, cx| {
                    if window.modifiers().secondary() {
                        window.dispatch_action(
                            OpenSettingsAt {
                                path: "minimum_split_diff_width".to_string(),
                            }
                            .boxed_clone(),
                            cx,
                        );
                    } else {
                        update_settings_file(<dyn Fs>::global(cx), cx, |settings, _| {
                            settings.editor.diff_view_style = Some(DiffViewStyle::Split);
                        });
                        if diff_view_style == DiffViewStyle::Unified {
                            splittable_editor
                                .update(cx, |editor, cx| {
                                    editor.toggle_split(&ToggleSplitDiff, window, cx);
                                })
                                .ok();
                        }
                    }
                }
            })
            .tooltip(Tooltip::element(move |_, cx| {
                let message = if is_split_set && !is_split_active {
                    format!("Split when wider than {} columns", min_columns).into()
                } else {
                    SharedString::from("Split")
                };

                v_flex()
                    .child(message)
                    .child(
                        h_flex()
                            .gap_0p5()
                            .text_ui_sm(cx)
                            .text_color(Color::Muted.color(cx))
                            .children(render_modifiers(
                                &gpui::Modifiers::secondary_key(),
                                PlatformStyle::platform(),
                                None,
                                Some(TextSize::Small.rems(cx).into()),
                                false,
                            ))
                            .child("click to change min width"),
                    )
                    .into_any()
            })),
        ],
    )
    .style(ToggleButtonGroupStyle::Outlined)
    .label_size(LabelSize::Small)
    .auto_width()
    .selected_index(match diff_view_style {
        DiffViewStyle::Unified => 0,
        DiffViewStyle::Split => 1,
    })
}
