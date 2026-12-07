use std::fmt::{self, Display, Formatter};

use gpui::{App, BoxShadow, Hsla, Pixels, px};
use theme::ActiveTheme;

use super::OverlayShadow;
use crate::design_metrics::overlay;

/// Today, elevation is primarily used to add shadows to elements, and set the correct background for elements like buttons.
///
/// Elevation can be thought of as the physical closeness of an element to the
/// user. Elements with lower elevations are physically further away on the
/// z-axis and appear to be underneath elements with higher elevations.
///
/// In the future, a more complete approach to elevation may be added.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElevationIndex {
    /// On the layer of the app background. This is under panels, panes, and
    /// other surfaces.
    Background,
    /// The primary surface – Contains panels, panes, containers, etc.
    Surface,
    /// The same elevation as the primary surface, but used for the editable areas, like buffers
    EditorSurface,
    /// A surface that is elevated above the primary surface. but below washes, models, and dragged elements.
    ElevatedSurface,
    /// A surface above the [ElevationIndex::ElevatedSurface] that is used for dialogs, alerts, modals, etc.
    ModalSurface,
}

impl Display for ElevationIndex {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        match self {
            ElevationIndex::Background => write!(f, "Background"),
            ElevationIndex::Surface => write!(f, "Surface"),
            ElevationIndex::EditorSurface => write!(f, "Editor Surface"),
            ElevationIndex::ElevatedSurface => write!(f, "Elevated Surface"),
            ElevationIndex::ModalSurface => write!(f, "Modal Surface"),
        }
    }
}

impl ElevationIndex {
    /// Returns an appropriate shadow for the given elevation index.
    pub fn shadow(self, cx: &App) -> Vec<BoxShadow> {
        match self {
            ElevationIndex::ElevatedSurface => OverlayShadow::Popover.shadows(cx),
            ElevationIndex::ModalSurface => OverlayShadow::Modal.shadows(cx),
            ElevationIndex::Background
            | ElevationIndex::Surface
            | ElevationIndex::EditorSurface => vec![],
        }
    }

    /// The corner radius of a surface at this elevation: a menu or popover is a
    /// little rounder than a control, a modal a little rounder again.
    pub fn corner_radius(self) -> Pixels {
        match self {
            ElevationIndex::ModalSurface => px(overlay::MODAL_RADIUS),
            ElevationIndex::ElevatedSurface => px(overlay::MENU_RADIUS),
            ElevationIndex::Background
            | ElevationIndex::Surface
            | ElevationIndex::EditorSurface => px(overlay::SURFACE_RADIUS),
        }
    }

    /// Returns the background color for the given elevation index.
    pub fn bg(&self, cx: &mut App) -> Hsla {
        match self {
            ElevationIndex::Background => cx.theme().colors().background,
            ElevationIndex::Surface => cx.theme().colors().surface_background,
            ElevationIndex::EditorSurface => cx.theme().colors().editor_background,
            ElevationIndex::ElevatedSurface => cx.theme().colors().elevated_surface_background,
            ElevationIndex::ModalSurface => cx.theme().colors().elevated_surface_background,
        }
    }

    /// Returns a color that is appropriate a filled element on this elevation
    pub fn on_elevation_bg(&self, cx: &App) -> Hsla {
        match self {
            ElevationIndex::Background => cx.theme().colors().surface_background,
            ElevationIndex::Surface => cx.theme().colors().background,
            ElevationIndex::EditorSurface => cx.theme().colors().surface_background,
            ElevationIndex::ElevatedSurface => cx.theme().colors().background,
            ElevationIndex::ModalSurface => cx.theme().colors().background,
        }
    }

    /// Attempts to return a darker background color than the current elevation index's background.
    ///
    /// If the current background color is already dark, it will return a lighter color instead.
    pub fn darker_bg(&self, cx: &App) -> Hsla {
        match self {
            ElevationIndex::Background => cx.theme().colors().surface_background,
            ElevationIndex::Surface => cx.theme().colors().editor_background,
            ElevationIndex::EditorSurface => cx.theme().colors().surface_background,
            ElevationIndex::ElevatedSurface => cx.theme().colors().editor_background,
            ElevationIndex::ModalSurface => cx.theme().colors().editor_background,
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::{TestAppContext, point, px};
    use theme::Appearance;

    use super::*;
    use crate::styles::test_support::{APPEARANCES, use_appearance};

    #[gpui::test]
    fn a_modal_casts_the_one_design_shadow_in_both_appearances(cx: &mut TestAppContext) {
        for appearance in APPEARANCES {
            cx.update(|cx| {
                use_appearance(cx, appearance);
                let shadows = ElevationIndex::ModalSurface.shadow(cx);
                assert_eq!(shadows.len(), 1, "{appearance:?}");
                assert_eq!(shadows[0].offset, point(px(0.), px(24.)), "{appearance:?}");
                assert_eq!(shadows[0].blur_radius, px(60.), "{appearance:?}");
                let alpha = match appearance {
                    Appearance::Dark => 0.6,
                    Appearance::Light => 0.15,
                };
                assert_eq!(shadows[0].color.a, alpha, "{appearance:?}");
            });
        }
    }

    #[gpui::test]
    fn a_popover_casts_a_smaller_shadow_than_a_modal(cx: &mut TestAppContext) {
        cx.update(|cx| {
            use_appearance(cx, Appearance::Dark);
            let shadows = ElevationIndex::ElevatedSurface.shadow(cx);
            assert_eq!(shadows.len(), 1);
            assert_eq!(shadows[0].offset, point(px(0.), px(20.)));
            assert_eq!(shadows[0].blur_radius, px(50.));
        });
    }
}
