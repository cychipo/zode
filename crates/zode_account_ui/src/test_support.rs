use gpui::{TestAppContext, UpdateGlobal as _};
use settings::SettingsStore;

/// The test settings store starts the UI font at 14; the design's pixels only
/// hold at 16.
pub(crate) fn use_design_ui_size(cx: &mut TestAppContext) {
    cx.update(|cx| {
        SettingsStore::update_global(cx, |store, cx| {
            store.update_user_settings(cx, |settings| {
                settings.theme.ui_font_size = Some(settings::FontSize(16.));
            });
        });
    });
}
