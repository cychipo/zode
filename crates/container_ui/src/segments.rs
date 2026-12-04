//! A row of choices drawn as the design's segmented control: a recessed track
//! with the chosen segment raised. The count of segments is only known at run
//! time here (the kinds an engine lists, the tabs a row offers), so this builds
//! the track from the shared pieces in `ui` rather than from a fixed-size group.

use gpui::{App, ClickEvent, Window};
use ui::{prelude::*, segment_button, segmented_track_style};

pub(crate) struct Segment {
    pub id: ElementId,
    pub label: SharedString,
    pub selected: bool,
    /// Drawn in the disabled look and deaf to clicks.
    pub disabled: bool,
    pub on_click: Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>,
}

pub(crate) fn segmented_control(
    segments: Vec<Segment>,
    segment_height: f32,
    cx: &App,
) -> impl IntoElement {
    segmented_track_style(h_flex(), cx)
        .flex_none()
        .gap(px(ui::design_metrics::tab::SEGMENT_GAP))
        .children(segments.into_iter().map(|segment| {
            segment_button(
                segment.id,
                segment.label,
                None,
                segment.selected,
                LabelSize::Small,
            )
            .height(rems_from_px(segment_height).into())
            .disabled(segment.disabled)
            .on_click(segment.on_click)
        }))
}

/// The same choices drawn as separate outlined chips with no track behind
/// them, for a switch that sits on the content rather than in a header.
pub(crate) fn chip_switch(segments: Vec<Segment>, chip_height: f32, cx: &App) -> impl IntoElement {
    let idle_border = cx.theme().colors().border;
    h_flex()
        .flex_none()
        .gap(px(6.))
        .children(segments.into_iter().map(move |segment| {
            segment_button(
                segment.id,
                segment.label,
                None,
                segment.selected,
                LabelSize::Small,
            )
            .when(!segment.selected, |chip| {
                chip.style(ButtonStyle::OutlinedCustom(idle_border))
            })
            .height(rems_from_px(chip_height).into())
            .disabled(segment.disabled)
            .on_click(segment.on_click)
        }))
}
