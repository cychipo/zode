use gpui::{Pixels, Window, px};

use crate::design_metrics::overlay::TITLE_BAR_HEIGHT;

// Use pixels here instead of a rem-based size because the macOS traffic
// lights are a static size, and don't scale with the rest of the UI.
//
// Magic number: There is one extra pixel of padding on the left side due to
// the 1px border around the window on macOS apps.
#[cfg(macos_sdk_26)]
pub const TRAFFIC_LIGHT_PADDING: f32 = 78.;

#[cfg(not(macos_sdk_26))]
pub const TRAFFIC_LIGHT_PADDING: f32 = 71.;

/// Returns the platform-appropriate title bar height.
///
/// The design's title bar is 40px. On Windows this is fixed.
/// On other platforms it scales with the window's rem size (2.5x) and is never
/// shorter than 40px.
#[cfg(not(target_os = "windows"))]
pub fn platform_title_bar_height(window: &Window) -> Pixels {
    (2.5 * window.rem_size()).max(px(TITLE_BAR_HEIGHT))
}

#[cfg(target_os = "windows")]
pub fn platform_title_bar_height(_window: &Window) -> Pixels {
    // todo(windows) instead of hard coded size report the actual size to the Windows platform API
    px(TITLE_BAR_HEIGHT)
}

#[cfg(test)]
mod tests {
    use gpui::{TestAppContext, px};

    use super::*;

    #[gpui::test]
    fn the_title_bar_is_40_high_at_the_default_ui_size(cx: &mut TestAppContext) {
        let cx = cx.add_empty_window();
        cx.update(|window, _| {
            assert_eq!(window.rem_size(), px(16.));
            assert_eq!(platform_title_bar_height(window), px(40.));
        });
    }

    #[gpui::test]
    fn the_title_bar_grows_with_the_ui_size_but_never_below_40(cx: &mut TestAppContext) {
        let cx = cx.add_empty_window();
        cx.update(|window, _| {
            window.set_rem_size(px(12.));
            assert_eq!(platform_title_bar_height(window), px(40.));
        });
    }
}
