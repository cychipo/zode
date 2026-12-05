use gpui::{App, Hsla};
use theme::ActiveTheme as _;

/// The colours of a data table, resolved once per render.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TableColors {
    pub header_fill: Hsla,
    pub header_text: Hsla,
    pub header_border: Hsla,
    pub row_hover: Hsla,
    pub stripe: Hsla,
    /// The hairline between two rows of a plain list.
    pub row_border: Hsla,
    /// The hairline around a cell of a table drawn with `cell_borders`.
    pub cell_border: Hsla,
}

impl TableColors {
    pub(crate) fn resolve(cx: &App) -> Self {
        let colors = cx.theme().colors();
        Self {
            header_fill: colors.panel_background,
            header_text: colors.text_muted,
            header_border: colors.border,
            row_hover: colors.ghost_element_hover,
            stripe: crate::brand_sunken(cx),
            row_border: colors.border_variant,
            cell_border: colors.element_background,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::styles::test_support::{APPEARANCES, use_appearance};
    use gpui::TestAppContext;

    #[gpui::test]
    fn a_table_reads_its_colours_from_the_theme_in_both_appearances(cx: &mut TestAppContext) {
        for appearance in APPEARANCES {
            cx.update(|cx| {
                use_appearance(cx, appearance);
                let colors = cx.theme().colors().clone();
                let table = TableColors::resolve(cx);
                assert_eq!(table.header_fill, colors.panel_background, "{appearance:?}");
                assert_eq!(table.header_text, colors.text_muted, "{appearance:?}");
                assert_eq!(table.header_border, colors.border, "{appearance:?}");
                assert_eq!(
                    table.row_hover, colors.ghost_element_hover,
                    "{appearance:?}"
                );
                assert_eq!(table.stripe, crate::brand_sunken(cx), "{appearance:?}");
                assert_eq!(table.row_border, colors.border_variant, "{appearance:?}");
                assert_eq!(
                    table.cell_border, colors.element_background,
                    "{appearance:?}"
                );
            });
        }
    }

    #[gpui::test]
    fn the_header_hover_stripe_and_row_fills_are_three_different_surfaces(cx: &mut TestAppContext) {
        for appearance in APPEARANCES {
            cx.update(|cx| {
                use_appearance(cx, appearance);
                let table = TableColors::resolve(cx);
                assert_ne!(table.header_fill, table.row_hover, "{appearance:?}");
                assert_ne!(table.row_hover, table.stripe, "{appearance:?}");
                assert_ne!(table.header_fill, table.stripe, "{appearance:?}");
            });
        }
    }
}
