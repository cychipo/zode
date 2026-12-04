use super::*;

#[test]
fn insertion_index_on_an_empty_slice_is_zero() {
    assert_eq!(insertion_index(&[], 7), 0);
}

#[test]
fn insertion_index_after_every_lower_rank() {
    assert_eq!(insertion_index(&[0, 1, 2], 7), 3);
}

#[test]
fn insertion_index_between_a_lower_and_a_higher_rank() {
    assert_eq!(insertion_index(&[0, 9], 7), 1);
}

#[test]
fn insertion_index_of_a_duplicate_rank_precedes_the_existing_entry() {
    // A duplicate rank must not silently swap places with what is already
    // there: it always resolves to the same side (before), never an
    // arbitrary one that would depend on call order.
    assert_eq!(insertion_index(&[7], 7), 0);
}

#[test]
fn insertion_index_replays_shuffled_removal_and_reinsertion_in_sorted_order() {
    // Property: for any subset of 0..15, feeding its members through
    // `insertion_index` in any order reproduces the sorted subset with a
    // strictly increasing rank sequence. This is the guarantee the whole
    // rank-preserving scheme in `StatusBar` depends on -- an item removed
    // and later reinserted at its original rank must land back in the same
    // slot no matter what else was toggled in between.
    let shuffles: [&[usize]; 5] = [
        &[3, 1, 4, 0, 2],
        &[14, 0, 7, 13, 1, 6],
        &[5, 12, 2, 9],
        &[10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0],
        &[0, 14, 1, 13, 2, 12, 3, 11],
    ];

    for shuffle in shuffles {
        let mut ranks: Vec<usize> = Vec::new();
        for &rank in shuffle {
            let index = insertion_index(&ranks, rank);
            ranks.insert(index, rank);
        }

        let mut expected = shuffle.to_vec();
        expected.sort_unstable();
        assert_eq!(ranks, expected);

        for pair in ranks.windows(2) {
            assert!(
                pair[0] < pair[1],
                "rank sequence must stay strictly increasing, got {ranks:?}"
            );
        }
    }
}

#[gpui::test]
async fn the_status_bar_is_28_high(cx: &mut gpui::TestAppContext) {
    use gpui::UpdateGlobal as _;

    crate::tests::init_test(cx);
    let fs = fs::FakeFs::new(cx.executor());
    let project = project::Project::test(fs, [], cx).await;
    let (_workspace, cx) =
        cx.add_window_view(|window, cx| crate::Workspace::test_new(project, window, cx));
    // The design's pixel sizes are written for the app's 16px UI size; the test
    // settings store starts at 14.
    cx.update(|_, cx| {
        settings::SettingsStore::update_global(cx, |store, cx| {
            store.update_user_settings(cx, |settings| {
                settings.theme.ui_font_size = Some(16.0.into());
            });
        })
    });
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();

    let bar = cx
        .debug_bounds("status-bar")
        .expect("the workspace draws its status bar");
    assert_eq!(bar.size.height, gpui::px(28.));
}

struct FixedStatusItem(&'static str);

impl Render for FixedStatusItem {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let selector = self.0;
        div()
            .debug_selector(move || selector.into())
            .w(gpui::px(20.))
            .h(gpui::px(16.))
    }
}

impl crate::StatusItemView for FixedStatusItem {
    fn set_active_pane_item(
        &mut self,
        _active_pane_item: Option<&dyn crate::ItemHandle>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
    }
}

/// Neighbouring items sit 8 apart, in either group.
#[gpui::test]
async fn status_bar_items_sit_eight_apart(cx: &mut gpui::TestAppContext) {
    use gpui::UpdateGlobal as _;

    crate::tests::init_test(cx);
    let fs = fs::FakeFs::new(cx.executor());
    let project = project::Project::test(fs, [], cx).await;
    let (workspace, cx) =
        cx.add_window_view(|window, cx| crate::Workspace::test_new(project, window, cx));
    // Pixel sizes are written for the app's 16px UI size; the test store starts at 14.
    cx.update(|_, cx| {
        settings::SettingsStore::update_global(cx, |store, cx| {
            store.update_user_settings(cx, |settings| {
                settings.theme.ui_font_size = Some(16.0.into());
            });
        })
    });
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.status_bar().update(cx, |status_bar, cx| {
            status_bar.add_left_item(cx.new(|_| FixedStatusItem("left-one")), window, cx);
            status_bar.add_left_item(cx.new(|_| FixedStatusItem("left-two")), window, cx);
        });
    });
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();

    let one = cx
        .debug_bounds("left-one")
        .expect("the first item is drawn");
    let two = cx
        .debug_bounds("left-two")
        .expect("the second item is drawn");
    assert_eq!(two.left() - one.right(), gpui::px(8.));
}

struct StatusButtonRow;

impl Render for StatusButtonRow {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let label = "Ln 1, Col 1";
        h_flex()
            .child(
                div()
                    .debug_selector(|| "status-button-slot".into())
                    .child(crate::status_bar_button("status-button", label)),
            )
            .child(
                div()
                    .debug_selector(|| "bare-label-slot".into())
                    .child(Label::new(label).size(LabelSize::Caption)),
            )
    }
}

#[gpui::test]
async fn a_status_bar_button_is_16_high_and_carries_no_horizontal_padding(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::px;

    crate::tests::init_test(cx);
    let (_view, cx) = cx.add_window_view(|_, _| StatusButtonRow);
    cx.run_until_parked();

    let button = cx
        .debug_bounds("status-button-slot")
        .expect("the button is drawn");
    let bare = cx
        .debug_bounds("bare-label-slot")
        .expect("the label is drawn");
    assert_eq!(button.size.height, px(16.));
    assert!(
        button.size.width <= bare.size.width + px(4.),
        "a status bar button must not add more than a hairline of padding, got {:?} for text {:?}",
        button.size.width,
        bare.size.width
    );
}
