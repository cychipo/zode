use super::*;
use crate::agent_view::{AgentView, SessionIntent, SessionOrigin, State};
use fs::FakeFs;
use gpui::{
    AppContext as _, Bounds, Entity, Pixels, TestAppContext, VisualContext as _, VisualTestContext,
    px,
};
use project::{AgentId, Project};
use serde_json::json;
use settings::SettingsStore;
use terminal::Terminal;
use terminal::terminal_settings::{AlternateScroll, CursorShape};
use terminal_view::TerminalView;
use util::path;
use util::paths::PathStyle;
use workspace::MultiWorkspace;
use zode_actions::agent::AgentViewMode;

const SESSION_ID: &str = "4f0c8a52-1d3e-4b7a-9c61-2e8f5a0b7d93";

fn init(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let store = SettingsStore::test(cx);
        cx.set_global(store);
        cx.set_global(db::AppDatabase::test_new());
        theme_settings::init(theme::LoadThemes::JustBase, cx);
        editor::init(cx);
    });
}

struct Rig {
    view: Entity<AgentView>,
    terminal_view: Entity<TerminalView>,
    workspace: Entity<workspace::Workspace>,
}

/// A terminal with no process behind it.
fn display_only(cx: &mut gpui::Context<TerminalView>) -> Entity<Terminal> {
    cx.new(|cx| {
        terminal::TerminalBuilder::new_display_only(
            CursorShape::default(),
            AlternateScroll::On,
            None,
            0,
            cx.background_executor(),
            PathStyle::local(),
        )
        .expect("a display-only terminal needs nothing from the system")
        .subscribe(cx)
    })
}

/// A plain terminal tab's view, with no process behind it.
fn display_only_terminal(
    workspace: &Entity<workspace::Workspace>,
    project: &Entity<Project>,
    cx: &mut VisualTestContext,
) -> Entity<TerminalView> {
    cx.new_window_entity(|window, cx| {
        TerminalView::new(
            display_only(cx),
            workspace.downgrade(),
            None,
            project.downgrade(),
            window,
            cx,
        )
    })
}

/// A Claude tab over a display-only terminal, shown in the workspace's active
/// pane: the claims here are about the tab and what reaches the pty, and a
/// real CLI would be a process the scheduler cannot account for.
async fn rig(cx: &mut TestAppContext) -> (Rig, &mut VisualTestContext) {
    init(cx);
    let fs = FakeFs::new(cx.executor());
    fs.insert_tree(path!("/w"), json!({})).await;
    let project = Project::test(fs.clone(), [path!("/w").as_ref()], cx).await;
    let (multi_workspace, cx) =
        cx.add_window_view(|window, cx| MultiWorkspace::test_new(project.clone(), window, cx));
    let workspace = multi_workspace.read_with(cx, |multi, _| multi.workspace().clone());

    let terminal_view = cx.new_window_entity(|window, cx| {
        agent_terminal_view(
            display_only(cx),
            workspace.downgrade(),
            project.downgrade(),
            window,
            cx,
        )
    });

    let view = cx.new_window_entity({
        let terminal_view = terminal_view.clone();
        let workspace = workspace.clone();
        move |_window, cx| {
            let mut view = AgentView::test_new(
                AgentId::new(project::CLAUDE_CODE_AGENT_ID.to_string()),
                AgentViewMode::Terminal,
                project.clone(),
                workspace.downgrade(),
                SessionOrigin::new(SessionIntent::Tracked(SESSION_ID.into()), None),
                cx,
            );
            view.state = State::Terminal(terminal_view);
            // A display-only terminal runs no process; the CLI is taken to
            // be alive.
            view.cli_alive_for_tests = true;
            view
        }
    });
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.add_item_to_active_pane(Box::new(view.clone()), None, true, window, cx);
    });
    cx.run_until_parked();
    (
        Rig {
            view,
            terminal_view,
            workspace,
        },
        cx,
    )
}

/// The cells of the terminal pane in front, and the pane they are drawn in.
fn terminal_in_front(cx: &mut VisualTestContext) -> (Bounds<Pixels>, Bounds<Pixels>) {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let pane = cx
        .debug_bounds("terminal-view-container")
        .expect("a terminal is drawn");
    let cells = cx
        .debug_bounds("terminal-view-content")
        .expect("the terminal's cells are drawn");
    (pane, cells)
}

/// Where the rows of `view`'s terminal start, and where its last row ends.
fn rows_span(view: &Entity<TerminalView>, cx: &mut VisualTestContext) -> (Pixels, Pixels) {
    let rows = view.read_with(cx, |view, cx| {
        view.terminal().read(cx).last_content().terminal_bounds
    });
    let top = rows.bounds.top();
    (top, top + rows.line_height * rows.num_lines() as f32)
}

/// Resizes the window so the terminal in front has room for 0.6 of a row
/// past its last whole one, so it shows where that part row goes.
fn leave_a_part_row(view: &Entity<TerminalView>, cx: &mut VisualTestContext) {
    let (_, cells) = terminal_in_front(cx);
    let line_height = view.read_with(cx, |view, cx| {
        view.terminal()
            .read(cx)
            .last_content()
            .terminal_bounds
            .line_height
    });
    let rows = (cells.size.height / line_height).floor();
    let viewport = cx.update(|window, _| window.viewport_size());
    let resized = viewport.height + line_height * (rows + 0.6) - cells.size.height;
    cx.simulate_resize(gpui::size(viewport.width, resized));
    cx.run_until_parked();
}

/// The terminal is the tab's whole body, in the pane a plain terminal tab
/// gets, but its last row sits on the bottom inset: Claude Code keeps its
/// input on the last rows, and the part row a plain terminal leaves under
/// them goes above the first row instead.
#[gpui::test]
async fn the_agent_terminal_sits_its_last_row_on_the_bottom_inset(cx: &mut TestAppContext) {
    let (rig, cx) = rig(cx).await;
    let project = rig.view.read_with(cx, |view, _| view.project.clone());
    let plain = display_only_terminal(&rig.workspace, &project, cx);
    rig.workspace.update_in(cx, |workspace, window, cx| {
        workspace.add_item_to_active_pane(Box::new(plain.clone()), None, true, window, cx);
    });
    leave_a_part_row(&plain, cx);
    let (plain_pane, plain_cells) = terminal_in_front(cx);
    let (plain_top, plain_last_row_bottom) = rows_span(&plain, cx);

    rig.workspace.update_in(cx, |workspace, window, cx| {
        workspace.activate_item(&rig.view, true, true, window, cx);
    });
    let (agent_pane, agent_cells) = terminal_in_front(cx);
    let (agent_top, agent_last_row_bottom) = rows_span(&rig.terminal_view, cx);
    let tab = cx
        .debug_bounds("agent-view")
        .expect("the agent tab is drawn");

    assert_eq!(agent_pane, tab, "the terminal takes the whole tab");
    assert_eq!(agent_pane, plain_pane);
    assert_eq!(agent_cells, plain_cells);

    assert_eq!(
        plain_top,
        plain_cells.top(),
        "a plain terminal starts at the top"
    );
    assert!(
        plain_pane.bottom() - plain_last_row_bottom > px(16.),
        "a plain terminal leaves the part row under its last one"
    );

    let gap_below = agent_pane.bottom() - agent_last_row_bottom;
    assert!(
        (gap_below - px(16.)).abs() < px(0.01),
        "below the agent's last row is the inset and nothing else, got {gap_below:?}"
    );
    assert!(
        agent_top > agent_cells.top(),
        "the part row goes above the first row"
    );
}

/// The shell that takes over when the CLI is interrupted keeps the agent's
/// layout. A plain terminal view there would move every row up by the part
/// row the moment the CLI ends, inside the same tab.
///
/// A real shell, so a real pty reader thread: its wakeups come from outside
/// the test's thread, which is what `allow_parking` tolerates.
#[gpui::test]
#[cfg(unix)]
async fn the_shell_left_behind_keeps_its_last_row_on_the_bottom_inset(cx: &mut TestAppContext) {
    use std::os::unix::process::ExitStatusExt as _;
    use std::process::ExitStatus;

    cx.executor().allow_parking();
    let (rig, cx) = rig(cx).await;
    rig.view.update_in(cx, |view, window, cx| {
        // Raw wait status 2: killed by SIGINT, which is what Ctrl+C sends.
        view.watch_for_exit(gpui::Task::ready(Some(ExitStatus::from_raw(2))), window, cx);
    });
    cx.run_until_parked();
    let shell = rig.view.read_with(cx, |view, _| match &view.state {
        State::Shell(shell) => Some(shell.clone()),
        _ => None,
    });
    let shell = shell.expect("Ctrl+C leaves a shell in the tab");

    leave_a_part_row(&shell, cx);
    let (pane, cells) = terminal_in_front(cx);
    let (top, last_row_bottom) = rows_span(&shell, cx);

    let gap_below = pane.bottom() - last_row_bottom;
    assert!(
        (gap_below - px(16.)).abs() < px(0.01),
        "below the shell's last row is the inset and nothing else, got {gap_below:?}"
    );
    assert!(top > cells.top(), "the part row goes above the first row");
}
