//! What an agent tab does with its terminal beyond a plain terminal tab: the
//! rows sit on the bottom inset, and files dropped onto the tab are typed in
//! the way a plain terminal tab types them.

use std::any::Any;
use std::path::{Path, PathBuf};

use gpui::{App, Context, Entity, ExternalPaths, WeakEntity, Window};
use project::Project;
use terminal::Terminal;
use terminal_view::TerminalView;
use workspace::Workspace;

use super::{AgentView, State};

/// The view an agent CLI runs in. Its rows are aligned to the bottom: the CLI
/// keeps its input box on the last rows, and the part row a terminal leaves
/// under them would push that box up off the bottom inset. Its rows are spaced
/// by their own setting, as the CLI draws boxes that loose rows pull apart.
pub(super) fn agent_terminal_view(
    terminal: Entity<Terminal>,
    workspace: WeakEntity<Workspace>,
    project: WeakEntity<Project>,
    window: &mut Window,
    cx: &mut Context<TerminalView>,
) -> TerminalView {
    let mut view = TerminalView::new(terminal, workspace, None, project, window, cx);
    view.set_align_rows_to_bottom(true, cx);
    view.set_agent_line_height(true, cx);
    view
}

impl AgentView {
    /// Where `start` runs a session that has no transcript yet.
    fn launch_folder(&self, cx: &App) -> Option<PathBuf> {
        self.project
            .read(cx)
            .visible_worktrees(cx)
            .next()
            .map(|worktree| worktree.read(cx).abs_path().to_path_buf())
    }

    /// Takes files dropped onto the tab, from the project panel or from outside
    /// the window, and types them into the terminal the way a plain terminal
    /// does. Anything else is left to the pane.
    ///
    /// Entries from the project panel are made relative to the folder the agent
    /// runs in, which is the form it takes as a file mention. A file from
    /// outside the project keeps its full path.
    pub(super) fn take_dropped_paths(
        &self,
        dropped: &dyn Any,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let (State::Terminal(terminal) | State::Shell(terminal)) = &self.state else {
            return false;
        };
        let project = self.project.read(cx);
        let paths = if let Some(external) = dropped.downcast_ref::<ExternalPaths>() {
            // A path on this machine means nothing to a remote project.
            if !project.is_local() {
                return false;
            }
            external.paths().to_vec()
        } else if let Some(entries) = terminal_view::dropped_entry_paths(dropped, project, cx) {
            let base = terminal
                .read(cx)
                .terminal()
                .read(cx)
                .working_directory()
                .or_else(|| self.launch_folder(cx));
            entries
                .into_iter()
                .map(|path| relative_to(path, base.as_deref()))
                .collect()
        } else {
            return false;
        };
        if paths.is_empty() {
            return true;
        }
        terminal.update(cx, |terminal, cx| {
            terminal.add_paths_to_terminal(&paths, window, cx)
        });
        true
    }
}

/// `path` below `base`, or unchanged when it is not under it, or is `base` itself.
fn relative_to(path: PathBuf, base: Option<&Path>) -> PathBuf {
    base.and_then(|base| path.strip_prefix(base).ok())
        .filter(|relative| !relative.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or(path)
}

#[cfg(test)]
#[path = "terminal_tab_tests.rs"]
mod tests;
