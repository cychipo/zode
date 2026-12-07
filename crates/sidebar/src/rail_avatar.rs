//! The square drawn on the rail: fill, border, logo/initials, and the
//! hibernated-opacity treatment. Split out of `rail_item.rs` so that file
//! keeps to the row -- the menu wrapper, the drag handlers, the click, the
//! tooltip -- and doesn't carry the square's own decisions on top of them.

use gpui::{
    AnyElement, Background, Context, Hsla, SharedString, linear_color_stop, linear_gradient,
};
use std::path::Path;
use std::sync::Arc;
use ui::prelude::*;
use workspace::project_avatar::{PROJECT_SQUARE_RADIUS, PROJECT_SQUARE_SIZE, ProjectAvatar};

use crate::Sidebar;

const TILE_RADIUS: f32 = PROJECT_SQUARE_RADIUS;

/// The colours a tile is drawn with. Decided in one place so the rules that
/// have logic in them -- selected versus resting, a colour someone picked --
/// can be tested without a window.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TileStyle {
    pub fill: Background,
    pub border: Hsla,
    pub initials: Hsla,
    /// The primary gradient's top-edge highlight, only on the gradient.
    pub highlight: Option<Hsla>,
}

/// The initials colour over a colour someone picked: the design's own token when
/// it reads on that colour, otherwise black or white, whichever does.
pub(crate) fn initials_on_colour(token: Hsla, colour: Hsla) -> Hsla {
    const READABLE: f32 = 3.0;
    if ui::utils::calculate_contrast_ratio(token, colour) >= READABLE {
        token
    } else {
        workspace::project_appearance::label_colour_for(colour)
    }
}

pub(crate) fn tile_style(is_active: bool, custom_colour: Option<Hsla>, cx: &App) -> TileStyle {
    let colors = cx.theme().colors();
    let border = if is_active {
        colors.border_focused
    } else {
        colors.border
    };
    if let Some(colour) = custom_colour {
        return TileStyle {
            fill: colour.into(),
            border,
            initials: initials_on_colour(ui::brand_tile_on_color(cx), colour),
            highlight: None,
        };
    }
    if is_active {
        return TileStyle {
            fill: linear_gradient(
                180.,
                linear_color_stop(ui::brand_solid(cx), 0.),
                linear_color_stop(ui::brand_solid_bottom(cx), 1.),
            ),
            border,
            initials: colors.text,
            highlight: Some(ui::brand_solid_highlight(cx)),
        };
    }
    TileStyle {
        fill: colors.panel_background.into(),
        border,
        initials: colors.text_muted,
        highlight: None,
    }
}

impl Sidebar {
    /// The square itself: fill and border, then logo or initials (through
    /// `ProjectAvatar`, which owns that split), plus the hibernated opacity. The
    /// active-project marker, the re-indexing dot, tooltip, click, and drag all
    /// stay in `render_rail_item` -- they are positional to the row, not to the
    /// square.
    pub(crate) fn render_rail_avatar(
        &self,
        ix: usize,
        initials: SharedString,
        custom_colour: Option<Hsla>,
        logo: Option<Arc<Path>>,
        is_active: bool,
        is_hibernated: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let style = tile_style(is_active, custom_colour, cx);
        let hover_border = cx.theme().colors().border_focused;
        let radius = px(TILE_RADIUS);

        div()
            .id(("project-rail-avatar", ix))
            .debug_selector(move || format!("project-rail-avatar:{ix}"))
            .relative()
            .size(PROJECT_SQUARE_SIZE)
            .flex_none()
            .rounded(radius)
            .border_1()
            .border_color(style.border)
            .bg(style.fill)
            .when(!is_active, |el| {
                el.hover(move |s| s.border_color(hover_border))
            })
            .when(is_hibernated && !is_active, |el| el.opacity(0.6))
            .when_some(style.highlight, |el, highlight| {
                el.child(ui::inset_top_highlight(highlight, radius - px(1.)))
            })
            .child(
                ProjectAvatar::new(initials, None, logo)
                    .size(PROJECT_SQUARE_SIZE - px(2.))
                    .corner_radius(radius - px(1.))
                    .initials_colour(style.initials)
                    .large_initials(true),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use crate::Sidebar;
    use crate::rail_avatar::{initials_on_colour, tile_style};
    use crate::sidebar_tests::init_test;
    use fs::FakeFs;
    use gpui::{AppContext as _, Background, TestAppContext, linear_color_stop, linear_gradient};
    use project::Project;
    use serde_json::json;
    use ui::prelude::*;
    use util::path;
    use workspace::MultiWorkspace;
    use workspace::project_avatar::{
        INITIALS_DEBUG_SELECTOR, LOGO_DEBUG_SELECTOR, PROJECT_SQUARE_SIZE,
    };

    /// One project, registered with a real `MultiWorkspace` and `Sidebar`,
    /// the same setup `rail_item.rs`'s own tests use.
    async fn one_project_on_a_rail(
        cx: &mut TestAppContext,
    ) -> (
        gpui::Entity<MultiWorkspace>,
        gpui::Entity<Sidebar>,
        &mut gpui::VisualTestContext,
    ) {
        init_test(cx);
        let fs = FakeFs::new(cx.executor());
        fs.insert_tree(path!("/root_a"), json!({ "a.txt": "" }))
            .await;
        let project = Project::test(fs, [path!("/root_a").as_ref()], cx).await;
        let (multi_workspace, cx) =
            cx.add_window_view(|window, cx| MultiWorkspace::test_new(project, window, cx));

        let sidebar = multi_workspace.update_in(cx, |mw, window, cx| {
            let mw_entity = cx.entity();
            let sidebar = cx.new(|cx| Sidebar::new(mw_entity, window, cx));
            mw.register_sidebar(sidebar.clone(), cx);
            sidebar
        });
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();

        (multi_workspace, sidebar, cx)
    }

    #[gpui::test]
    async fn a_project_without_a_logo_draws_its_initials(cx: &mut TestAppContext) {
        let (_multi_workspace, _sidebar, cx) = one_project_on_a_rail(cx).await;

        assert!(
            cx.debug_bounds(INITIALS_DEBUG_SELECTOR).is_some(),
            "with no logo set, the rail square must fall back to initials"
        );
        assert!(
            cx.debug_bounds(LOGO_DEBUG_SELECTOR).is_none(),
            "and must not draw a logo it doesn't have"
        );
    }

    /// Sets a real logo on the window's own project, through the same
    /// `set_project_logo` the "Add Logo…" menu entry calls, and waits for the
    /// copy + re-render to settle.
    async fn give_the_project_a_logo(
        multi_workspace: &gpui::Entity<MultiWorkspace>,
        cx: &mut gpui::VisualTestContext,
    ) {
        let key = multi_workspace.read_with(cx, |mw, cx| mw.project_groups(cx)[0].key.clone());
        multi_workspace
            .update(cx, |mw, cx| {
                mw.set_project_logo(
                    &key,
                    std::path::PathBuf::from(path!("/root_a/source_logo.png")),
                    cx,
                )
            })
            .await;
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }

    #[gpui::test]
    async fn a_project_with_a_logo_draws_the_image_instead(cx: &mut TestAppContext) {
        init_test(cx);
        let fs = FakeFs::new(cx.executor());
        fs.insert_tree(
            path!("/root_a"),
            json!({ "a.txt": "", "source_logo.png": "" }),
        )
        .await;
        let project = Project::test(fs, [path!("/root_a").as_ref()], cx).await;
        let (multi_workspace, cx) =
            cx.add_window_view(|window, cx| MultiWorkspace::test_new(project, window, cx));

        multi_workspace.update_in(cx, |mw, window, cx| {
            let mw_entity = cx.entity();
            let sidebar = cx.new(|cx| Sidebar::new(mw_entity, window, cx));
            mw.register_sidebar(sidebar, cx);
        });
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();

        give_the_project_a_logo(&multi_workspace, cx).await;

        // `ImgResourceLoader` reads the real disk (`img.rs:613`), so this
        // never decodes under `FakeFs` -- only the element's presence is
        // asserted, never its pixels.
        assert!(
            cx.debug_bounds(LOGO_DEBUG_SELECTOR).is_some(),
            "with a logo set, the rail square must draw the image element"
        );
    }

    #[gpui::test]
    async fn the_rails_decorations_survive_the_extraction(cx: &mut TestAppContext) {
        init_test(cx);
        let fs = FakeFs::new(cx.executor());
        fs.insert_tree(
            path!("/root_a"),
            json!({ "a.txt": "", "source_logo.png": "" }),
        )
        .await;
        let project = Project::test(fs, [path!("/root_a").as_ref()], cx).await;
        let (multi_workspace, cx) =
            cx.add_window_view(|window, cx| MultiWorkspace::test_new(project, window, cx));

        let sidebar = multi_workspace.update_in(cx, |mw, window, cx| {
            let mw_entity = cx.entity();
            let sidebar = cx.new(|cx| Sidebar::new(mw_entity, window, cx));
            mw.register_sidebar(sidebar.clone(), cx);
            sidebar
        });
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();

        give_the_project_a_logo(&multi_workspace, cx).await;

        // The window's own project is the only one open, so it is already the
        // active project (the pill) -- forcing `is_reindexing` directly is the
        // one piece this test still has to fake, since that flag otherwise
        // only turns on behind real stale-diagnostics/LSP plumbing this test
        // has no business standing up.
        sidebar.update(cx, |sidebar, cx| {
            sidebar.contents.rail_entries[0].is_reindexing = true;
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();

        assert!(
            cx.debug_bounds(LOGO_DEBUG_SELECTOR).is_some(),
            "the logo must still draw once the square moves into its own module"
        );
        assert!(
            cx.debug_bounds("project-rail-item-pill:0").is_some(),
            "the active-project pill must survive the extraction"
        );
        assert!(
            cx.debug_bounds("project-rail-item-reindex-dot:0").is_some(),
            "the re-indexing dot must survive the extraction"
        );

        let avatar = cx
            .debug_bounds("project-rail-item:0")
            .expect("the row must still draw");
        let rail = cx
            .debug_bounds("project-rail")
            .expect("the rail must be drawn");
        assert_eq!(
            avatar.size.width,
            rail.size.width - px(1.),
            "the row must still span the rail: {avatar:?} inside {rail:?}"
        );
        assert_eq!(
            avatar.origin.x, rail.origin.x,
            "and still start at its leading edge"
        );
    }

    /// The square is `workspace`'s `PROJECT_SQUARE_SIZE`, the same constant the
    /// drag ghost and the avatar's own default read, so the three cannot drift.
    #[gpui::test]
    async fn the_rail_square_is_the_shared_project_square(cx: &mut TestAppContext) {
        let (_multi_workspace, _sidebar, cx) = one_project_on_a_rail(cx).await;

        let square = cx
            .debug_bounds("project-rail-avatar:0")
            .expect("the square must be drawn");
        assert_eq!(square.size.width, PROJECT_SQUARE_SIZE);
        assert_eq!(square.size.height, PROJECT_SQUARE_SIZE);
    }

    fn in_a_themed_app(cx: &mut TestAppContext) {
        init_test(cx);
    }

    #[gpui::test]
    fn the_selected_tile_is_the_primary_gradient_with_the_strong_border(cx: &mut TestAppContext) {
        in_a_themed_app(cx);
        cx.update(|cx| {
            let style = tile_style(true, None, cx);
            let colors = cx.theme().colors();
            assert_eq!(
                style.fill,
                linear_gradient(
                    180.,
                    linear_color_stop(ui::brand_solid(cx), 0.),
                    linear_color_stop(ui::brand_solid_bottom(cx), 1.),
                )
            );
            assert_eq!(style.border, colors.border_focused);
            assert_eq!(style.initials, colors.text);
            assert_eq!(style.highlight, Some(ui::brand_solid_highlight(cx)));
        });
    }

    #[gpui::test]
    fn a_resting_tile_is_the_panel_fill_with_a_hairline_and_muted_initials(
        cx: &mut TestAppContext,
    ) {
        in_a_themed_app(cx);
        cx.update(|cx| {
            let style = tile_style(false, None, cx);
            let colors = cx.theme().colors();
            assert_eq!(style.fill, Background::from(colors.panel_background));
            assert_eq!(style.border, colors.border);
            assert_eq!(style.initials, colors.text_muted);
            assert_eq!(style.highlight, None);
        });
    }

    #[gpui::test]
    fn a_picked_colour_fills_the_tile_whether_or_not_it_is_selected(cx: &mut TestAppContext) {
        in_a_themed_app(cx);
        cx.update(|cx| {
            let colour = gpui::hsla(0.55, 0.5, 0.7, 1.);
            for is_active in [true, false] {
                let style = tile_style(is_active, Some(colour), cx);
                assert_eq!(style.fill, Background::from(colour), "active: {is_active}");
                assert_eq!(style.highlight, None, "a flat colour takes no highlight");
                let expected_border = if is_active {
                    cx.theme().colors().border_focused
                } else {
                    cx.theme().colors().border
                };
                assert_eq!(style.border, expected_border);
            }
        });
    }

    #[test]
    fn initials_over_a_picked_colour_use_the_token_unless_it_cannot_be_read() {
        let on_colour = gpui::hsla(0., 0., 0.05, 1.);
        let light = gpui::hsla(0.1, 0.6, 0.75, 1.);
        let dark = gpui::hsla(0.6, 0.6, 0.2, 1.);
        assert_eq!(initials_on_colour(on_colour, light), on_colour);
        assert_ne!(
            initials_on_colour(on_colour, dark),
            on_colour,
            "dark initials on a dark colour fall back to white"
        );
    }

    #[gpui::test]
    async fn the_tile_and_its_marker_have_the_design_sizes(cx: &mut TestAppContext) {
        let (_multi_workspace, _sidebar, cx) = one_project_on_a_rail(cx).await;
        assert_eq!(PROJECT_SQUARE_SIZE, gpui::px(36.));
        let pill = cx
            .debug_bounds("project-rail-item-pill:0")
            .expect("the only project is active, so it wears the marker");
        assert_eq!(pill.size.width, gpui::px(3.));
        assert_eq!(pill.size.height, gpui::px(18.));
        let rail = cx.debug_bounds("project-rail").expect("the rail is drawn");
        assert_eq!(rail.size.width, gpui::px(56.));
        assert_eq!(pill.origin.x, rail.origin.x);
    }
}
