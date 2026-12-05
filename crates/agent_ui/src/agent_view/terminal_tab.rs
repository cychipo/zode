//! What an agent tab does with its terminal beyond a plain terminal tab: the
//! rows sit on the bottom inset.

use gpui::{Context, Entity, WeakEntity, Window};
use project::Project;
use terminal::Terminal;
use terminal_view::TerminalView;
use workspace::Workspace;

/// The view an agent CLI runs in. Its rows are aligned to the bottom: the CLI
/// keeps its input box on the last rows, and the part row a terminal leaves
/// under them would push that box up off the bottom inset.
pub(super) fn agent_terminal_view(
    terminal: Entity<Terminal>,
    workspace: WeakEntity<Workspace>,
    project: WeakEntity<Project>,
    window: &mut Window,
    cx: &mut Context<TerminalView>,
) -> TerminalView {
    let mut view = TerminalView::new(terminal, workspace, None, project, window, cx);
    view.set_align_rows_to_bottom(true, cx);
    view
}

#[cfg(test)]
#[path = "terminal_tab_tests.rs"]
mod tests;
