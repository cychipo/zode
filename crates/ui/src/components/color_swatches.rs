use std::rc::Rc;

use gpui::{ElementId, Hsla, Rgba, rgb};

use crate::design_metrics::dialog;
use crate::prelude::*;

/// The palette the colour dialog offers before the free-form picker: sixteen
/// colours that read on the dark surfaces and on the light ones.
pub const COLOR_SWATCH_PRESETS: [u32; 16] = [
    0xE8A0A0, 0xE8B48A, 0xD9B86C, 0xB8C97A, 0x7FC8A0, 0x6FC2B8, 0x7FB8E8, 0x8AB4F8, 0xA9A2F0,
    0xC79BF2, 0xE0A0D0, 0xB8B8BE, 0x85858C, 0x45454B, 0x303034, 0xE8E8EA,
];

/// Which preset `color` is, if it is one. Colours are compared as 8-bit channels,
/// so one that went through HSL and back still matches the preset it came from.
pub fn preset_index(color: Hsla) -> Option<usize> {
    let wanted = channels(color.into());
    COLOR_SWATCH_PRESETS
        .iter()
        .position(|hex| channels(rgb(*hex)) == wanted)
}

fn channels(color: Rgba) -> [u8; 3] {
    [color.r, color.g, color.b].map(|channel| (channel * 255.).round() as u8)
}

/// A grid of preset colours, eight to a row, to pick one from with a click.
///
/// Meant to sit above a free-form picker: most people want "a blue", and the grid
/// gets them there without finding a point in a gradient. `selected` rings the
/// matching swatch; a colour that is not a preset rings none.
#[derive(IntoElement)]
pub struct ColorSwatches {
    id: ElementId,
    selected: Option<Hsla>,
    on_select: Option<Rc<dyn Fn(Hsla, &mut Window, &mut App)>>,
}

impl ColorSwatches {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            selected: None,
            on_select: None,
        }
    }

    pub fn selected(mut self, selected: Option<Hsla>) -> Self {
        self.selected = selected;
        self
    }

    pub fn on_select(mut self, handler: impl Fn(Hsla, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for ColorSwatches {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors();
        let ring = colors.text;
        let hover_ring = colors.border_focused;
        let resting_border = colors.border_selected;
        let selected = self.selected.and_then(preset_index);
        let radius = px(dialog::SWATCH_RADIUS);

        div()
            .id(self.id)
            .grid()
            .grid_cols(dialog::SWATCH_COLUMNS)
            .gap(px(dialog::SWATCH_GAP))
            .w_full()
            .children(COLOR_SWATCH_PRESETS.iter().enumerate().map(|(ix, hex)| {
                let color: Hsla = rgb(*hex).into();
                let group: SharedString = format!("color-swatch-{ix}").into();
                let is_selected = selected == Some(ix);
                div()
                    .id(("color-swatch", ix))
                    .debug_selector(|| format!("COLOR_SWATCH-{ix}"))
                    .group(group.clone())
                    .relative()
                    .aspect_square()
                    .rounded(radius)
                    .bg(color)
                    .border_1()
                    .border_color(resting_border)
                    .cursor_pointer()
                    .when_some(self.on_select.clone(), |swatch, on_select| {
                        swatch.on_click(move |_, window, cx| on_select(color, window, cx))
                    })
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(radius)
                            .border_2()
                            .border_color(if is_selected { ring } else { hover_ring })
                            .when(!is_selected, |overlay| overlay.visible_on_hover(group)),
                    )
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::styles::test_support::use_appearance;
    use gpui::{TestAppContext, hsla};

    #[test]
    fn there_are_sixteen_distinct_presets() {
        let mut sorted = COLOR_SWATCH_PRESETS.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), 16);
    }

    #[test]
    fn a_preset_is_found_again_after_a_round_trip_through_hsl() {
        for (ix, hex) in COLOR_SWATCH_PRESETS.iter().enumerate() {
            let color: Hsla = rgb(*hex).into();
            assert_eq!(preset_index(color), Some(ix), "{hex:06X}");
        }
    }

    #[test]
    fn a_colour_that_is_not_a_preset_matches_none() {
        assert_eq!(preset_index(hsla(0.3, 0.9, 0.4, 1.)), None);
    }

    struct Grid;

    impl Render for Grid {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().w(px(344.)).child(ColorSwatches::new("swatches"))
        }
    }

    #[gpui::test]
    fn the_grid_draws_sixteen_square_swatches_in_two_rows_of_eight(cx: &mut TestAppContext) {
        cx.update(|cx| use_appearance(cx, theme::Appearance::Dark));
        let (_, cx) = cx.add_window_view(|_, _| Grid);
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let swatches: Vec<_> = (0..16)
            .map(|ix| {
                let selector: &'static str =
                    Box::leak(format!("COLOR_SWATCH-{ix}").into_boxed_str());
                cx.debug_bounds(selector)
                    .unwrap_or_else(|| panic!("{selector} is drawn"))
            })
            .collect();
        for swatch in &swatches {
            assert_eq!(swatch.size.width, swatch.size.height, "square");
        }
        assert_eq!(
            swatches[0].origin.y, swatches[7].origin.y,
            "one row of eight"
        );
        assert!(
            swatches[8].origin.y > swatches[0].origin.y,
            "then the second"
        );
        assert_eq!(
            swatches[0].origin.x, swatches[8].origin.x,
            "lined up in columns"
        );
    }
}
