use super::*;
use crate::agent_view::{SessionIntent, SessionOrigin};
use fs::FakeFs;
use gpui::{
    AppContext as _, Bounds, Entity, Pixels, TestAppContext, VisualContext as _, VisualTestContext,
    px,
};
use project::{AgentId, Project};
use serde_json::json;
use settings::SettingsStore;
use std::sync::Arc;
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
    fs: Arc<FakeFs>,
    workspace: Entity<workspace::Workspace>,
}

impl Rig {
    fn terminal(&self, cx: &mut VisualTestContext) -> Entity<Terminal> {
        self.terminal_view
            .read_with(cx, |view, _| view.terminal().clone())
    }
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
            fs,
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
        plain_pane.bottom() - plain_last_row_bottom
            > px(ui::design_metrics::terminal::CONTENT_PADDING_Y),
        "a plain terminal leaves the part row under its last one"
    );

    let gap_below = agent_pane.bottom() - agent_last_row_bottom;
    assert!(
        (gap_below - px(ui::design_metrics::terminal::CONTENT_PADDING_Y)).abs() < px(0.01),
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
        (gap_below - px(ui::design_metrics::terminal::CONTENT_PADDING_Y)).abs() < px(0.01),
        "below the shell's last row is the inset and nothing else, got {gap_below:?}"
    );
    assert!(top > cells.top(), "the part row goes above the first row");
}

/// What a drop onto the tab typed, and the entries it was made from.
struct DropFixture {
    first: workspace::SelectedEntry,
    second: workspace::SelectedEntry,
}

/// Puts two files into the project, one in a folder, and finds their entries.
async fn project_entries_to_drop(rig: &Rig, cx: &mut VisualTestContext) -> DropFixture {
    rig.fs
        .insert_tree(
            path!("/w"),
            json!({ "src": { "main.rs": "" }, "notes.txt": "" }),
        )
        .await;
    cx.run_until_parked();
    let project = rig.view.read_with(cx, |view, _| view.project.clone());
    project.read_with(cx, |project, cx| {
        let worktree = project
            .visible_worktrees(cx)
            .next()
            .expect("the project has its worktree")
            .read(cx);
        let entry = |path: &str| workspace::SelectedEntry {
            worktree_id: worktree.id(),
            entry_id: worktree
                .entry_for_path(util::rel_path::RelPath::unix(path).expect("a relative path"))
                .expect("the file is in the worktree")
                .id,
        };
        DropFixture {
            first: entry("src/main.rs"),
            second: entry("notes.txt"),
        }
    })
}

fn dragged(fixture: &DropFixture) -> workspace::DraggedSelection {
    workspace::DraggedSelection {
        active_selection: fixture.first,
        marked_selections: Arc::from([fixture.first, fixture.second]),
    }
}

/// Hands `dropped` to the tab the way the pane does when a drag ends on it.
fn drop_on_the_tab(rig: &Rig, dropped: &dyn Any, cx: &mut VisualTestContext) -> bool {
    let pane = rig
        .workspace
        .read_with(cx, |workspace, _| workspace.active_pane().clone());
    cx.update(|window, cx| {
        pane.update(cx, |pane, cx| {
            let tab = pane.active_item().expect("the tab is in the pane");
            tab.handle_drop(pane, dropped, window, cx)
        })
    })
}

fn pty_writes(rig: &Rig, cx: &mut VisualTestContext) -> Vec<String> {
    rig.terminal(cx)
        .update(cx, |terminal, _| terminal.take_input_log())
        .into_iter()
        .map(|bytes| String::from_utf8(bytes).expect("a drop types text"))
        .collect()
}

/// Dragging from the project panel onto an agent tab types what a plain
/// terminal would, with the paths relative to the folder the agent runs in,
/// which is how it takes a file mention.
#[gpui::test]
async fn a_project_entry_dropped_on_the_tab_types_its_relative_path(cx: &mut TestAppContext) {
    let (rig, cx) = rig(cx).await;
    let fixture = project_entries_to_drop(&rig, cx).await;
    pty_writes(&rig, cx);

    assert!(drop_on_the_tab(&rig, &dragged(&fixture), cx));
    assert_eq!(
        pty_writes(&rig, cx),
        vec![terminal_view::dropped_paths_text(&[
            PathBuf::from("src").join("main.rs"),
            PathBuf::from("notes.txt"),
        ])]
    );

    assert!(drop_on_the_tab(&rig, &fixture.first.entry_id, cx));
    assert_eq!(
        pty_writes(&rig, cx),
        vec![terminal_view::dropped_paths_text(&[
            PathBuf::from("src").join("main.rs")
        ])]
    );
}

#[gpui::test]
async fn a_file_from_outside_the_project_types_its_full_path(cx: &mut TestAppContext) {
    let (rig, cx) = rig(cx).await;
    pty_writes(&rig, cx);

    let outside = PathBuf::from(path!("/elsewhere/screenshot.png"));
    let external = ExternalPaths(vec![outside.clone()].into());
    assert!(drop_on_the_tab(&rig, &external, cx));
    assert_eq!(
        pty_writes(&rig, cx),
        vec![terminal_view::dropped_paths_text(&[outside])]
    );
}

#[gpui::test]
async fn a_drop_the_tab_does_not_understand_is_left_to_the_pane(cx: &mut TestAppContext) {
    let (rig, cx) = rig(cx).await;
    pty_writes(&rig, cx);

    assert!(!drop_on_the_tab(&rig, &42_u32, cx));
    assert!(pty_writes(&rig, cx).is_empty());
}

/// A tab still starting has no terminal to type into, so the pane keeps the
/// drop and opens the file.
#[gpui::test]
async fn a_tab_without_a_terminal_leaves_a_drop_to_the_pane(cx: &mut TestAppContext) {
    let (rig, cx) = rig(cx).await;
    let fixture = project_entries_to_drop(&rig, cx).await;
    rig.view.update(cx, |view, _| view.state = State::Starting);
    pty_writes(&rig, cx);

    assert!(!drop_on_the_tab(&rig, &dragged(&fixture), cx));
    assert!(pty_writes(&rig, cx).is_empty());
}

#[test]
fn a_path_is_made_relative_only_below_its_base() {
    let base = PathBuf::from(path!("/w"));
    assert_eq!(
        relative_to(PathBuf::from(path!("/w/src/main.rs")), Some(&base)),
        PathBuf::from("src").join("main.rs")
    );
    assert_eq!(
        relative_to(PathBuf::from(path!("/elsewhere/a.txt")), Some(&base)),
        PathBuf::from(path!("/elsewhere/a.txt"))
    );
    assert_eq!(
        relative_to(base.clone(), Some(&base)),
        base,
        "the base itself stays a path rather than becoming empty"
    );
    assert_eq!(
        relative_to(PathBuf::from(path!("/w/a.txt")), None),
        PathBuf::from(path!("/w/a.txt"))
    );
}
