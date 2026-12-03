//! The style of a markdown document read on its own, as the preview tab does:
//! body text a little under the UI size at a looser line height, headings that
//! carry the page, code set apart on the chrome fill, and links that are
//! underlined rather than coloured.

use gpui::{
    AbsoluteLength, App, BorderStyle, CornersRefinement, DefiniteLength, EdgesRefinement, Hsla,
    Pixels, StyleRefinement, TextStyleRefinement, UnderlineStyle, Window, px, relative,
};
use settings::Settings as _;
use theme::ActiveTheme as _;
use theme_settings::ThemeSettings;
use ui::design_metrics::markdown as metrics;
use ui::{brand_text_prose, brand_text_secondary, rems_from_px};

use crate::{HeadingLevelStyles, MarkdownFont, MarkdownStyle};

/// The colours a document draws, kept apart from the style they end up in so a
/// test can read them for both appearances.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct DocumentColors {
    pub body: Hsla,
    pub heading: Hsla,
    pub link: Hsla,
    pub link_underline: Hsla,
    pub inline_code_fill: Hsla,
    pub code_block_fill: Hsla,
    pub code_block_border: Hsla,
    pub code_block_text: Hsla,
    pub rule: Hsla,
}

impl DocumentColors {
    pub(crate) fn resolve(cx: &App) -> Self {
        let colors = cx.theme().colors();
        Self {
            body: brand_text_prose(cx),
            heading: colors.text,
            link: brand_text_secondary(cx),
            link_underline: colors.border_focused,
            inline_code_fill: colors.element_background,
            code_block_fill: colors.background,
            code_block_border: colors.border,
            code_block_text: brand_text_secondary(cx),
            rule: colors.border,
        }
    }
}

/// The buffer font size in `assets/settings/default.json`: the size the design's
/// markdown is drawn at, so the default renders exactly the design's sizes and any
/// other buffer font size, by setting or by zooming, scales them in proportion.
pub(crate) const DESIGN_BUFFER_FONT_SIZE: f32 = 13.;

/// How far the buffer font is from the size the design is drawn at.
fn buffer_font_scale(cx: &App) -> f32 {
    ThemeSettings::get_global(cx).buffer_font_size(cx).as_f32() / DESIGN_BUFFER_FONT_SIZE
}

impl MarkdownStyle {
    /// The height of one line of body text in a document: what a scroll by one
    /// line moves.
    pub fn document_line_height(window: &Window, cx: &App) -> Pixels {
        let body = rems_from_px(metrics::BODY_SIZE * buffer_font_scale(cx));
        body.to_pixels(window.rem_size()) * metrics::BODY_LINE_HEIGHT
    }

    pub fn document(window: &Window, cx: &App) -> Self {
        let colors = DocumentColors::resolve(cx);
        let scale = buffer_font_scale(cx);
        let sized = |size: f32| rems_from_px(size * scale);
        let mut style = Self::themed(MarkdownFont::Editor, window, cx);

        style.base_text_style.font_size = sized(metrics::BODY_SIZE).into();
        style.base_text_style.line_height = relative(metrics::BODY_LINE_HEIGHT);
        style.base_text_style.color = colors.body;

        let heading = |size: f32| TextStyleRefinement {
            font_size: Some(sized(size).into()),
            font_weight: Some(gpui::FontWeight::SEMIBOLD),
            color: Some(colors.heading),
            ..Default::default()
        };
        style.heading_level_styles = Some(HeadingLevelStyles {
            h1: Some(heading(metrics::H1_SIZE)),
            h2: Some(heading(metrics::H2_SIZE)),
            ..Default::default()
        });
        style.heading_two_rule = true;
        style.rule_color = colors.rule;

        style.code_block = code_block(&style.code_block, colors, scale);
        style.inline_code.font_size =
            Some(sized(metrics::BODY_SIZE * metrics::INLINE_CODE_SCALE).into());
        style.inline_code.background_color = Some(colors.inline_code_fill);

        style.link = TextStyleRefinement {
            color: Some(colors.link),
            underline: Some(UnderlineStyle {
                color: Some(colors.link_underline),
                thickness: px(1.),
                ..Default::default()
            }),
            ..Default::default()
        };
        style
    }
}

fn code_block(themed: &StyleRefinement, colors: DocumentColors, scale: f32) -> StyleRefinement {
    let padding = |pixels: f32| Some(DefiniteLength::Absolute(AbsoluteLength::Pixels(px(pixels))));
    let mut refinement = themed.clone();
    refinement.background = Some(colors.code_block_fill.into());
    refinement.border_color = Some(colors.code_block_border);
    refinement.border_style = Some(BorderStyle::Solid);
    refinement.corner_radii = CornersRefinement {
        top_left: Some(px(metrics::CODE_RADIUS).into()),
        top_right: Some(px(metrics::CODE_RADIUS).into()),
        bottom_right: Some(px(metrics::CODE_RADIUS).into()),
        bottom_left: Some(px(metrics::CODE_RADIUS).into()),
    };
    refinement.padding = EdgesRefinement {
        top: padding(metrics::CODE_PADDING_Y),
        bottom: padding(metrics::CODE_PADDING_Y),
        left: padding(metrics::CODE_PADDING_X),
        right: padding(metrics::CODE_PADDING_X),
    };
    refinement.text.font_size = Some(rems_from_px(metrics::CODE_SIZE * scale).into());
    refinement.text.line_height = Some(relative(metrics::CODE_LINE_HEIGHT));
    refinement.text.color = Some(colors.code_block_text);
    refinement
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, UpdateGlobal as _, relative};
    use std::sync::Arc;
    use theme::{DEFAULT_DARK_THEME, DEFAULT_LIGHT_THEME, GlobalTheme, ThemeRegistry};

    fn use_theme(name: &str, cx: &mut App) {
        let theme = ThemeRegistry::global(cx)
            .get(name)
            .expect("the base themes are registered");
        GlobalTheme::update_theme(cx, Arc::new((*theme).clone()));
    }

    fn init(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let store = settings::SettingsStore::test(cx);
            cx.set_global(store);
            theme_settings::init(theme::LoadThemes::JustBase, cx);
            settings::SettingsStore::update_global(cx, |store, cx| {
                store.update_user_settings(cx, |settings| {
                    settings.theme.ui_font_size = Some(settings::FontSize(16.));
                    settings.theme.buffer_font_size =
                        Some(settings::FontSize(DESIGN_BUFFER_FONT_SIZE));
                });
            });
        });
    }

    #[gpui::test]
    fn a_document_takes_its_colours_from_the_theme_in_both_appearances(cx: &mut TestAppContext) {
        init(cx);
        for name in [DEFAULT_DARK_THEME, DEFAULT_LIGHT_THEME] {
            cx.update(|cx| {
                use_theme(name, cx);
                let colors = cx.theme().colors().clone();
                let document = DocumentColors::resolve(cx);
                assert_eq!(document.body, brand_text_prose(cx), "{name}");
                assert_eq!(document.heading, colors.text, "{name}");
                assert_eq!(document.link, brand_text_secondary(cx), "{name}");
                assert_eq!(document.link_underline, colors.border_focused, "{name}");
                assert_eq!(
                    document.inline_code_fill, colors.element_background,
                    "{name}"
                );
                assert_eq!(document.code_block_fill, colors.background, "{name}");
                assert_eq!(document.code_block_border, colors.border, "{name}");
                assert_eq!(document.rule, colors.border, "{name}");
                assert_ne!(document.link, document.link_underline, "{name}");
            });
        }
    }

    #[gpui::test]
    fn the_document_style_sets_the_sizes_rule_and_code_block_of_the_design(
        cx: &mut TestAppContext,
    ) {
        init(cx);
        let cx = cx.add_empty_window();
        for name in [DEFAULT_DARK_THEME, DEFAULT_LIGHT_THEME] {
            cx.update(|window, cx| {
                use_theme(name, cx);
                let colors = DocumentColors::resolve(cx);
                let style = MarkdownStyle::document(window, cx);

                assert_eq!(style.base_text_style.color, colors.body, "{name}");
                assert_eq!(
                    style.base_text_style.font_size,
                    rems_from_px(metrics::BODY_SIZE).into(),
                    "{name}"
                );
                assert_eq!(
                    style.base_text_style.line_height,
                    relative(metrics::BODY_LINE_HEIGHT),
                    "{name}"
                );

                let headings = style.heading_level_styles.as_ref().expect("headings set");
                let h1 = headings.h1.as_ref().expect("h1 set");
                let h2 = headings.h2.as_ref().expect("h2 set");
                assert_eq!(
                    h1.font_size,
                    Some(rems_from_px(metrics::H1_SIZE).into()),
                    "{name}"
                );
                assert_eq!(
                    h2.font_size,
                    Some(rems_from_px(metrics::H2_SIZE).into()),
                    "{name}"
                );
                assert_eq!(h1.color, Some(colors.heading), "{name}");
                assert!(style.heading_two_rule, "{name}");
                assert_eq!(style.rule_color, colors.rule, "{name}");

                assert_eq!(style.link.color, Some(colors.link), "{name}");
                let underline = style.link.underline.as_ref().expect("links are underlined");
                assert_eq!(underline.color, Some(colors.link_underline), "{name}");
                assert_eq!(underline.thickness, px(1.), "{name}");

                assert_eq!(
                    style.inline_code.background_color,
                    Some(colors.inline_code_fill),
                    "{name}"
                );
                assert_eq!(
                    style.code_block.border_color,
                    Some(colors.code_block_border),
                    "{name}"
                );
                assert_eq!(
                    style.code_block.text.color,
                    Some(colors.code_block_text),
                    "{name}"
                );
                assert_eq!(
                    style.code_block.text.font_size,
                    Some(rems_from_px(metrics::CODE_SIZE).into()),
                    "{name}"
                );
            });
        }
    }

    fn set_buffer_font_size_in(size: f32, cx: &mut App) {
        settings::SettingsStore::update_global(cx, |store, cx| {
            store.update_user_settings(cx, |settings| {
                settings.theme.buffer_font_size = Some(settings::FontSize(size));
            });
        });
    }

    fn set_buffer_font_size(size: f32, cx: &mut TestAppContext) {
        cx.update(|cx| set_buffer_font_size_in(size, cx));
    }

    /// The test store overrides a few settings, so this reads the shipped defaults.
    #[gpui::test]
    fn the_sizes_of_the_design_are_set_at_the_default_buffer_font_size(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let store = settings::SettingsStore::new(cx, &settings::default_settings());
            cx.set_global(store);
            theme_settings::init(theme::LoadThemes::JustBase, cx);
            assert_eq!(
                ThemeSettings::get_global(cx).buffer_font_size_settings(),
                px(DESIGN_BUFFER_FONT_SIZE)
            );
        });
    }

    #[gpui::test]
    fn a_bigger_buffer_font_scales_every_size_of_the_document(cx: &mut TestAppContext) {
        init(cx);
        set_buffer_font_size(2. * DESIGN_BUFFER_FONT_SIZE, cx);
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            let style = MarkdownStyle::document(window, cx);

            assert_eq!(
                style.base_text_style.font_size,
                rems_from_px(metrics::BODY_SIZE * 2.).into()
            );
            assert_eq!(
                style.base_text_style.line_height,
                relative(metrics::BODY_LINE_HEIGHT),
                "the line height is a ratio, so it follows the size"
            );
            let headings = style.heading_level_styles.as_ref().expect("headings set");
            assert_eq!(
                headings.h1.as_ref().and_then(|heading| heading.font_size),
                Some(rems_from_px(metrics::H1_SIZE * 2.).into())
            );
            assert_eq!(
                headings.h2.as_ref().and_then(|heading| heading.font_size),
                Some(rems_from_px(metrics::H2_SIZE * 2.).into())
            );
            assert_eq!(
                style.code_block.text.font_size,
                Some(rems_from_px(metrics::CODE_SIZE * 2.).into())
            );
            assert_eq!(
                style.inline_code.font_size,
                Some(rems_from_px(metrics::BODY_SIZE * metrics::INLINE_CODE_SCALE * 2.).into())
            );
        });
    }

    #[gpui::test]
    fn a_line_scroll_steps_by_one_line_of_the_documents_body_text(cx: &mut TestAppContext) {
        init(cx);
        let cx = cx.add_empty_window();
        for scale in [1., 2.] {
            cx.update(|_, cx| set_buffer_font_size_in(scale * DESIGN_BUFFER_FONT_SIZE, cx));
            cx.update(|window, cx| {
                let body = rems_from_px(metrics::BODY_SIZE * scale).to_pixels(window.rem_size());
                assert_eq!(
                    MarkdownStyle::document_line_height(window, cx),
                    body * metrics::BODY_LINE_HEIGHT,
                    "at {scale}x the design's buffer font"
                );
            });
        }
    }

    #[gpui::test]
    fn only_the_document_style_draws_the_rule_under_a_second_level_heading(
        cx: &mut TestAppContext,
    ) {
        init(cx);
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            let themed = MarkdownStyle::themed(MarkdownFont::Editor, window, cx);
            assert!(!themed.heading_two_rule);
        });
    }
}
