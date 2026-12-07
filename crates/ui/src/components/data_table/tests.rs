use super::table_row::TableRow;
use crate::{RedistributableColumnsState, TableResizeBehavior};

fn is_almost_eq(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6)
}

fn cols_to_str(cols: &[f32], total_size: f32) -> String {
    cols.iter()
        .map(|f| "*".repeat(f32::round(f * total_size) as usize))
        .collect::<Vec<String>>()
        .join("|")
}

fn parse_resize_behavior(
    input: &str,
    total_size: f32,
    expected_cols: usize,
) -> Vec<TableResizeBehavior> {
    let mut resize_behavior = Vec::with_capacity(expected_cols);
    for col in input.split('|') {
        if col.starts_with('X') || col.is_empty() {
            resize_behavior.push(TableResizeBehavior::None);
        } else if col.starts_with('*') {
            resize_behavior.push(TableResizeBehavior::MinSize(col.len() as f32 / total_size));
        } else {
            panic!("invalid test input: unrecognized resize behavior: {}", col);
        }
    }

    if resize_behavior.len() != expected_cols {
        panic!(
            "invalid test input: expected {} columns, got {}",
            expected_cols,
            resize_behavior.len()
        );
    }
    resize_behavior
}

mod reset_column_size {
    use super::*;

    fn parse(input: &str) -> (Vec<f32>, f32, Option<usize>) {
        let mut widths = Vec::new();
        let mut column_index = None;
        for (index, col) in input.split('|').enumerate() {
            widths.push(col.len() as f32);
            if col.starts_with('X') {
                column_index = Some(index);
            }
        }

        for w in &widths {
            assert!(w.is_finite(), "incorrect number of columns");
        }
        let total = widths.iter().sum::<f32>();
        for width in &mut widths {
            *width /= total;
        }
        (widths, total, column_index)
    }

    #[track_caller]
    fn check_reset_size(initial_sizes: &str, widths: &str, expected: &str, resize_behavior: &str) {
        let (initial_sizes, total_1, None) = parse(initial_sizes) else {
            panic!("invalid test input: initial sizes should not be marked");
        };
        let (widths, total_2, Some(column_index)) = parse(widths) else {
            panic!("invalid test input: widths should be marked");
        };
        assert_eq!(
            total_1, total_2,
            "invalid test input: total width not the same {total_1}, {total_2}"
        );
        let (expected, total_3, None) = parse(expected) else {
            panic!("invalid test input: expected should not be marked: {expected:?}");
        };
        assert_eq!(
            total_2, total_3,
            "invalid test input: total width not the same"
        );
        let cols = initial_sizes.len();
        let resize_behavior_vec = parse_resize_behavior(resize_behavior, total_1, cols);
        let resize_behavior = TableRow::from_vec(resize_behavior_vec, cols);
        let result = RedistributableColumnsState::reset_to_initial_size(
            column_index,
            TableRow::from_vec(widths, cols),
            TableRow::from_vec(initial_sizes, cols),
            &resize_behavior,
        );
        let result_slice = result.as_slice();
        let is_eq = is_almost_eq(result_slice, &expected);
        if !is_eq {
            let result_str = cols_to_str(result_slice, total_1);
            let expected_str = cols_to_str(&expected, total_1);
            panic!(
                "resize failed\ncomputed: {result_str}\nexpected: {expected_str}\n\ncomputed values: {result_slice:?}\nexpected values: {expected:?}\n:minimum widths: {resize_behavior:?}"
            );
        }
    }

    macro_rules! check_reset_size {
        (columns: $cols:expr, starting: $initial:expr, snapshot: $current:expr, expected: $expected:expr, resizing: $resizing:expr $(,)?) => {
            check_reset_size($initial, $current, $expected, $resizing);
        };
        ($name:ident, columns: $cols:expr, starting: $initial:expr, snapshot: $current:expr, expected: $expected:expr, minimums: $resizing:expr $(,)?) => {
            #[test]
            fn $name() {
                check_reset_size($initial, $current, $expected, $resizing);
            }
        };
    }

    check_reset_size!(
        basic_right,
        columns: 5,
        starting: "**|**|**|**|**",
        snapshot: "**|**|X|***|**",
        expected: "**|**|**|**|**",
        minimums: "X|*|*|*|*",
    );

    check_reset_size!(
        basic_left,
        columns: 5,
        starting: "**|**|**|**|**",
        snapshot: "**|**|***|X|**",
        expected: "**|**|**|**|**",
        minimums: "X|*|*|*|**",
    );

    check_reset_size!(
        squashed_left_reset_col2,
        columns: 6,
        starting: "*|***|**|**|****|*",
        snapshot: "*|*|X|*|*|********",
        expected: "*|*|**|*|*|*******",
        minimums: "X|*|*|*|*|*",
    );

    check_reset_size!(
        grow_cascading_right,
        columns: 6,
        starting: "*|***|****|**|***|*",
        snapshot: "*|***|X|**|**|*****",
        expected: "*|***|****|*|*|****",
        minimums: "X|*|*|*|*|*",
    );

    check_reset_size!(
       squashed_right_reset_col4,
       columns: 6,
       starting: "*|***|**|**|****|*",
       snapshot: "*|********|*|*|X|*",
       expected: "*|*****|*|*|****|*",
       minimums: "X|*|*|*|*|*",
    );

    check_reset_size!(
        reset_col6_right,
        columns: 6,
        starting: "*|***|**|***|***|**",
        snapshot: "*|***|**|***|**|XXX",
        expected: "*|***|**|***|***|**",
        minimums: "X|*|*|*|*|*",
    );

    check_reset_size!(
        reset_col6_left,
        columns: 6,
        starting: "*|***|**|***|***|**",
        snapshot: "*|***|**|***|****|X",
        expected: "*|***|**|***|***|**",
        minimums: "X|*|*|*|*|*",
    );

    check_reset_size!(
        last_column_grow_cascading,
        columns: 6,
        starting: "*|***|**|**|**|***",
        snapshot: "*|*******|*|**|*|X",
        expected: "*|******|*|*|*|***",
        minimums: "X|*|*|*|*|*",
    );

    check_reset_size!(
        goes_left_when_left_has_extreme_diff,
        columns: 6,
        starting: "*|***|****|**|**|***",
        snapshot: "*|********|X|*|**|**",
        expected: "*|*****|****|*|**|**",
        minimums: "X|*|*|*|*|*",
    );

    check_reset_size!(
        basic_shrink_right,
        columns: 6,
        starting: "**|**|**|**|**|**",
        snapshot: "**|**|XXX|*|**|**",
        expected: "**|**|**|**|**|**",
        minimums: "X|*|*|*|*|*",
    );

    check_reset_size!(
        shrink_should_go_left,
        columns: 6,
        starting: "*|***|**|*|*|*",
        snapshot: "*|*|XXX|**|*|*",
        expected: "*|**|**|**|*|*",
        minimums: "X|*|*|*|*|*",
    );

    check_reset_size!(
        shrink_should_go_right,
        columns: 6,
        starting: "*|***|**|**|**|*",
        snapshot: "*|****|XXX|*|*|*",
        expected: "*|****|**|**|*|*",
        minimums: "X|*|*|*|*|*",
    );
}

mod drag_handle {
    use super::*;

    fn parse(input: &str) -> (Vec<f32>, f32, Option<usize>) {
        let mut widths = Vec::new();
        let column_index = input.replace("*", "").find("I");
        for col in input.replace("I", "|").split('|') {
            widths.push(col.len() as f32);
        }

        for w in &widths {
            assert!(w.is_finite(), "incorrect number of columns");
        }
        let total = widths.iter().sum::<f32>();
        for width in &mut widths {
            *width /= total;
        }
        (widths, total, column_index)
    }

    #[track_caller]
    fn check(distance: i32, widths: &str, expected: &str, resize_behavior: &str) {
        let (widths, total_1, Some(column_index)) = parse(widths) else {
            panic!("invalid test input: widths should be marked");
        };
        let (expected, total_2, None) = parse(expected) else {
            panic!("invalid test input: expected should not be marked: {expected:?}");
        };
        assert_eq!(
            total_1, total_2,
            "invalid test input: total width not the same"
        );
        let cols = widths.len();
        let resize_behavior_vec = parse_resize_behavior(resize_behavior, total_1, cols);
        let resize_behavior = TableRow::from_vec(resize_behavior_vec, cols);

        let distance = distance as f32 / total_1;

        let mut widths_table_row = TableRow::from_vec(widths, cols);
        RedistributableColumnsState::drag_column_handle(
            distance,
            column_index,
            &mut widths_table_row,
            &resize_behavior,
        );

        let result_widths = widths_table_row.as_slice();
        let is_eq = is_almost_eq(result_widths, &expected);
        if !is_eq {
            let result_str = cols_to_str(result_widths, total_1);
            let expected_str = cols_to_str(&expected, total_1);
            panic!(
                "resize failed\ncomputed: {result_str}\nexpected: {expected_str}\n\ncomputed values: {result_widths:?}\nexpected values: {expected:?}\n:minimum widths: {resize_behavior:?}"
            );
        }
    }

    macro_rules! check {
        (columns: $cols:expr, distance: $dist:expr, snapshot: $current:expr, expected: $expected:expr, resizing: $resizing:expr $(,)?) => {
            check($dist, $current, $expected, $resizing);
        };
        ($name:ident, columns: $cols:expr, distance: $dist:expr, snapshot: $current:expr, expected: $expected:expr, minimums: $resizing:expr $(,)?) => {
            #[test]
            fn $name() {
                check($dist, $current, $expected, $resizing);
            }
        };
    }

    check!(
        basic_right_drag,
        columns: 3,
        distance: 1,
        snapshot: "**|**I**",
        expected: "**|***|*",
        minimums: "X|*|*",
    );

    check!(
        drag_left_against_mins,
        columns: 5,
        distance: -1,
        snapshot: "*|*|*|*I*******",
        expected: "*|*|*|*|*******",
        minimums: "X|*|*|*|*",
    );

    check!(
        drag_left,
        columns: 5,
        distance: -2,
        snapshot: "*|*|*|*****I***",
        expected: "*|*|*|***|*****",
        minimums: "X|*|*|*|*",
    );
}

mod rendering {
    use gpui::{AnyElement, Entity, Modifiers, MouseButton, TestAppContext, point};

    use crate::{
        ColumnWidthConfig, ResizableColumnsState, ResizeDividerVisibility, Table,
        TableInteractionState, TableResizeBehavior, divider_fill,
        prelude::*,
        styles::test_support::{APPEARANCES, use_appearance},
    };

    const CELL_PADDING: f32 = 12.;

    struct Harness {
        columns: Entity<ResizableColumnsState>,
        interaction: Entity<TableInteractionState>,
        fill_last_column: bool,
    }

    fn cell(label: &'static str) -> AnyElement {
        div()
            .w_full()
            .debug_selector(move || format!("CELL-{label}"))
            .child(label)
            .into_any_element()
    }

    impl Render for Harness {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(600.))
                .h(px(200.))
                .debug_selector(|| "TABLE_BOX".to_string())
                .child(
                    Table::new(2)
                        .width_config(ColumnWidthConfig::Resizable(self.columns.clone()))
                        .interactable(&self.interaction)
                        .when(self.fill_last_column, |table| table.fill_last_column())
                        .header(vec!["A", "B"])
                        .row(vec![cell("a"), cell("b")]),
                )
        }
    }

    fn drawn_harness(
        fill_last_column: bool,
        cx: &mut TestAppContext,
    ) -> &mut gpui::VisualTestContext {
        cx.update(|cx| use_appearance(cx, theme::Appearance::Dark));
        let (_, cx) = cx.add_window_view(|_, cx| Harness {
            columns: cx.new(|_| {
                ResizableColumnsState::new(
                    2,
                    vec![px(100.), px(100.)],
                    vec![TableResizeBehavior::Resizable; 2],
                )
            }),
            interaction: cx.new(|cx| TableInteractionState::new(cx)),
            fill_last_column,
        });
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        cx
    }

    #[gpui::test]
    fn the_last_column_ends_where_the_columns_end_unless_asked_to_fill(cx: &mut TestAppContext) {
        let cx = drawn_harness(false, cx);
        let table = cx.debug_bounds("TABLE_BOX").expect("the table is drawn");
        let last = cx.debug_bounds("CELL-b").expect("the last cell is drawn");
        assert_eq!(
            last.right() + px(CELL_PADDING),
            table.left() + px(200.),
            "two 100px columns end 200px in"
        );
    }

    #[gpui::test]
    fn the_last_column_fills_the_room_the_columns_leave(cx: &mut TestAppContext) {
        let cx = drawn_harness(true, cx);
        let table = cx.debug_bounds("TABLE_BOX").expect("the table is drawn");
        let first = cx.debug_bounds("CELL-a").expect("the first cell is drawn");
        let last = cx.debug_bounds("CELL-b").expect("the last cell is drawn");
        assert_eq!(
            last.right() + px(CELL_PADDING),
            table.right(),
            "the last column reaches the container's right edge"
        );
        assert_eq!(
            first.size.width,
            px(100. - 2. * CELL_PADDING),
            "the others keep their width"
        );
    }

    #[gpui::test]
    fn a_resize_handle_reaches_up_over_the_header(cx: &mut TestAppContext) {
        let cx = drawn_harness(false, cx);
        let table = cx.debug_bounds("TABLE_BOX").expect("the table is drawn");
        let handle = cx
            .debug_bounds("COLUMN_RESIZE_HANDLE-0")
            .expect("the handle is drawn");
        assert_eq!(handle.top(), table.top(), "the handle starts at the header");
    }

    #[gpui::test]
    fn dragging_a_column_edge_in_the_header_resizes_the_column(cx: &mut TestAppContext) {
        let cx = drawn_harness(false, cx);
        let table = cx.debug_bounds("TABLE_BOX").expect("the table is drawn");
        let on_the_edge = point(table.left() + px(101.), table.top() + px(16.));
        cx.simulate_mouse_move(on_the_edge, None, Modifiers::default());
        cx.simulate_mouse_down(on_the_edge, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(
            point(on_the_edge.x + px(20.), on_the_edge.y),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.simulate_mouse_move(
            point(on_the_edge.x + px(50.), on_the_edge.y),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.simulate_mouse_up(
            point(on_the_edge.x + px(50.), on_the_edge.y),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let first = cx.debug_bounds("CELL-a").expect("the first cell is drawn");
        assert!(
            first.size.width > px(100. - 2. * CELL_PADDING + 40.),
            "the first column grew with the drag, now {:?}",
            first.size.width
        );
    }

    #[gpui::test]
    fn a_divider_is_drawn_on_hover_only_unless_the_table_keeps_its_lines(cx: &mut TestAppContext) {
        for appearance in APPEARANCES {
            cx.update(|cx| {
                use_appearance(cx, appearance);
                let colors = cx.theme().colors().clone();
                assert_eq!(
                    divider_fill(ResizeDividerVisibility::OnHover, false, cx).a,
                    0.,
                    "{appearance:?}: nothing to see until the pointer is on the handle"
                );
                assert_eq!(
                    divider_fill(ResizeDividerVisibility::OnHover, true, cx),
                    colors.border_focused,
                    "{appearance:?}"
                );
                assert_eq!(
                    divider_fill(ResizeDividerVisibility::Always, false, cx),
                    colors.border.opacity(0.8),
                    "{appearance:?}"
                );
                assert_eq!(
                    divider_fill(ResizeDividerVisibility::Always, true, cx),
                    colors.border_focused,
                    "{appearance:?}"
                );
            });
        }
    }
}
