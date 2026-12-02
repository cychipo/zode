//! Translating paths between a worktree here and its copy on the other machine,
//! which may write paths another way: a Mac's `/Users/a/app/src/main.rs` is
//! `C:\Users\b\AppData\Local\Zode\execution-mirrors\<id>\src\main.rs` on Windows.

use std::path::{Component, Path, PathBuf};

use util::paths::PathStyle;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathMapping {
    pub local_root: PathBuf,
    /// The copy's root as the other machine writes it.
    pub remote_root: String,
    pub remote_style: PathStyle,
}

impl PathMapping {
    pub fn new(local_root: PathBuf, remote_root: &Path, remote_style: PathStyle) -> Self {
        Self {
            local_root,
            remote_root: trim_separators(&remote_root.to_string_lossy(), remote_style.is_windows())
                .to_string(),
            remote_style,
        }
    }

    fn separator(&self) -> char {
        if self.remote_style.is_windows() {
            '\\'
        } else {
            '/'
        }
    }

    /// The path in the copy for a path inside the local worktree.
    pub fn to_remote(&self, local: &Path) -> Option<String> {
        let relative = local.strip_prefix(&self.local_root).ok()?;
        let mut remote = self.remote_root.clone();
        for component in relative.components() {
            let Component::Normal(name) = component else {
                return None;
            };
            remote.push(self.separator());
            remote.push_str(&name.to_string_lossy());
        }
        Some(remote)
    }

    /// The local path for a path the other machine printed, if it is inside the
    /// copy. Windows paths are matched without regard to case or to which
    /// slash separates them, as Windows itself does.
    pub fn to_local(&self, remote: &str) -> Option<PathBuf> {
        let windows = self.remote_style.is_windows();
        let root_length = self.remote_root.len();
        let head = remote.get(..root_length)?;
        let same_root = if windows {
            normalize_windows(head) == normalize_windows(&self.remote_root)
        } else {
            head == self.remote_root
        };
        if !same_root {
            return None;
        }
        let rest = &remote[root_length..];
        let is_separator = |character: char| character == '/' || (windows && character == '\\');
        if !rest.is_empty() && !rest.starts_with(is_separator) {
            // `.../mirror-abc` is not inside `.../mirror-ab`.
            return None;
        }
        let mut local = self.local_root.clone();
        for name in rest.split(is_separator).filter(|name| !name.is_empty()) {
            // `:` and `\` would be a drive or a separator on a Windows worktree,
            // where pushing such a name replaces the path or leaves the copy.
            if name.contains([':', '\\']) || !is_plain_name(name) {
                return None;
            }
            local.push(name);
        }
        Some(local)
    }

    /// `text` with every path inside the local worktree pointing at the copy,
    /// for commands and arguments that name files by absolute path. Only whole
    /// paths match -- `/a/app` does not match inside `/a/application` -- and
    /// the rest of each path takes the copy's separators. A Windows worktree
    /// matches without regard to case or to which slash separates its parts.
    pub fn rewrite_text(&self, text: &str) -> String {
        let local_root = self.local_root.to_string_lossy();
        let windows_local = is_windows_path(&local_root);
        let local_root = trim_separators(&local_root, windows_local);
        if local_root.is_empty() {
            return text.to_string();
        }
        let ends_path = |character: char| {
            character.is_whitespace() || matches!(character, '"' | '\'' | ',' | ';' | '=' | ')')
        };
        let mut rewritten = String::with_capacity(text.len());
        let mut rest = text;
        while let Some((start, end)) = find_root(rest, local_root, windows_local) {
            let after = &rest[end..];
            let at_boundary = after.chars().next().is_none_or(|next| {
                next == '/' || (windows_local && next == '\\') || ends_path(next)
            });
            if !at_boundary {
                rewritten.push_str(&rest[..end]);
                rest = after;
                continue;
            }
            let tail_length = after.find(ends_path).unwrap_or(after.len());
            let tail = &after[..tail_length];
            rewritten.push_str(&rest[..start]);
            rewritten.push_str(&self.remote_root);
            if self.remote_style.is_windows() {
                rewritten.push_str(&tail.replace('/', "\\"));
            } else if windows_local {
                rewritten.push_str(&tail.replace('\\', "/"));
            } else {
                rewritten.push_str(tail);
            }
            rest = &after[tail_length..];
        }
        rewritten.push_str(rest);
        rewritten
    }
}

fn is_plain_name(name: &str) -> bool {
    let mut components = Path::new(name).components();
    matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(_)), None)
    )
}

fn is_windows_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        || path.starts_with("\\\\")
}

/// Where `root` first occurs in `text`, as byte offsets into `text`.
fn find_root(text: &str, root: &str, windows: bool) -> Option<(usize, usize)> {
    if !windows {
        let start = text.find(root)?;
        return Some((start, start + root.len()));
    }
    text.char_indices().find_map(|(start, _)| {
        let mut remaining = text[start..].chars();
        for expected in root.chars() {
            let actual = remaining.next()?;
            let same = (is_either_slash(actual) && is_either_slash(expected))
                || actual.to_lowercase().eq(expected.to_lowercase());
            if !same {
                return None;
            }
        }
        Some((start, text.len() - remaining.as_str().len()))
    })
}

fn is_either_slash(character: char) -> bool {
    character == '/' || character == '\\'
}

fn trim_separators(path: &str, windows: bool) -> &str {
    let trimmed =
        path.trim_end_matches(|character| character == '/' || (windows && character == '\\'));
    if trimmed.is_empty() { path } else { trimmed }
}

fn normalize_windows(path: &str) -> String {
    path.replace('/', "\\").to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mac_to_windows() -> PathMapping {
        PathMapping::new(
            PathBuf::from("/Users/a/app"),
            Path::new(r"C:\Users\b\AppData\Local\Zode\execution-mirrors\abc\"),
            PathStyle::Windows,
        )
    }

    fn mac_to_linux() -> PathMapping {
        PathMapping::new(
            PathBuf::from("/Users/a/app"),
            Path::new("/home/b/.local/share/zode/execution-mirrors/abc"),
            PathStyle::Posix,
        )
    }

    #[test]
    fn local_paths_land_in_the_copy_with_its_separators() {
        let mapping = mac_to_windows();
        assert_eq!(
            mapping
                .to_remote(Path::new("/Users/a/app/src/main.rs"))
                .as_deref(),
            Some(r"C:\Users\b\AppData\Local\Zode\execution-mirrors\abc\src\main.rs")
        );
        assert_eq!(
            mapping.to_remote(Path::new("/Users/a/app")).as_deref(),
            Some(r"C:\Users\b\AppData\Local\Zode\execution-mirrors\abc")
        );
        assert_eq!(
            mac_to_linux()
                .to_remote(Path::new("/Users/a/app/src/main.rs"))
                .as_deref(),
            Some("/home/b/.local/share/zode/execution-mirrors/abc/src/main.rs")
        );
        assert_eq!(mapping.to_remote(Path::new("/Users/a/other/x.rs")), None);
        assert_eq!(mapping.to_remote(Path::new("/Users/a/app/../escape")), None);
    }

    #[test]
    fn paths_printed_there_come_back_here() {
        let mapping = mac_to_windows();
        let expected = Some(PathBuf::from("/Users/a/app/src/main.rs"));
        assert_eq!(
            mapping.to_local(r"C:\Users\b\AppData\Local\Zode\execution-mirrors\abc\src\main.rs"),
            expected
        );
        // Windows tools print either slash, in any case.
        assert_eq!(
            mapping.to_local("c:/users/B/AppData/Local/Zode/execution-mirrors/abc/src/main.rs"),
            expected
        );
        assert_eq!(
            mac_to_linux().to_local("/home/b/.local/share/zode/execution-mirrors/abc/src/main.rs"),
            expected
        );
    }

    #[test]
    fn paths_outside_the_copy_are_not_translated() {
        let mapping = mac_to_windows();
        assert_eq!(mapping.to_local(r"C:\Windows\System32\x.dll"), None);
        assert_eq!(
            mapping.to_local(r"C:\Users\b\AppData\Local\Zode\execution-mirrors\abcd\x.rs"),
            None
        );
        assert_eq!(
            mapping.to_local(r"C:\Users\b\AppData\Local\Zode\execution-mirrors\abc\..\x.rs"),
            None
        );
        // Linux is case-sensitive.
        assert_eq!(
            mac_to_linux().to_local("/HOME/b/.local/share/zode/execution-mirrors/abc/x.rs"),
            None
        );
        assert_eq!(mapping.to_local("src/main.rs"), None);
    }

    fn windows_to_linux() -> PathMapping {
        PathMapping::new(
            PathBuf::from(r"C:\code\app"),
            Path::new("/home/b/.local/share/zode/execution-mirrors/abc"),
            PathStyle::Posix,
        )
    }

    fn windows_to_windows() -> PathMapping {
        PathMapping::new(
            PathBuf::from(r"C:\code\app"),
            Path::new(r"D:\mirrors\abc"),
            PathStyle::Windows,
        )
    }

    #[test]
    fn a_windows_worktree_named_in_a_command_names_the_copy() {
        let copy = "/home/b/.local/share/zode/execution-mirrors/abc";
        let mapping = windows_to_linux();
        assert_eq!(
            mapping.rewrite_text(r"cargo build --manifest-path C:\code\app\crates\core\Cargo.toml"),
            format!("cargo build --manifest-path {copy}/crates/core/Cargo.toml")
        );
        assert_eq!(
            mapping.rewrite_text(r"ls C:\code\app"),
            format!("ls {copy}")
        );
        // Windows tools print either slash, in any case.
        assert_eq!(
            mapping.rewrite_text("ls c:/CODE/app/src --x"),
            format!("ls {copy}/src --x")
        );
        assert_eq!(
            mapping.rewrite_text(r"--out=C:\code\app\target\x"),
            format!("--out={copy}/target/x")
        );
        // Whole paths only.
        assert_eq!(
            mapping.rewrite_text(r"ls C:\code\application C:\code\app\src"),
            format!(r"ls C:\code\application {copy}/src")
        );
        assert_eq!(mapping.rewrite_text("cargo build"), "cargo build");
        assert_eq!(
            windows_to_windows().rewrite_text(r"type C:\code\app\src/main.rs"),
            r"type D:\mirrors\abc\src\main.rs"
        );
    }

    #[test]
    fn a_posix_worktree_is_matched_exactly() {
        // `/Users/a/App` is another directory than `/Users/a/app`.
        assert_eq!(
            mac_to_linux().rewrite_text("ls /USERS/a/app"),
            "ls /USERS/a/app"
        );
    }

    #[test]
    fn a_name_that_could_leave_the_copy_is_not_translated() {
        // On a Windows worktree `C:` would replace the whole path.
        let linux = windows_to_linux();
        let copy = "/home/b/.local/share/zode/execution-mirrors/abc";
        assert_eq!(linux.to_local(&format!("{copy}/C:/x.rs")), None);
        assert_eq!(linux.to_local(&format!("{copy}/dir\\x.rs")), None);
        assert_eq!(linux.to_local(&format!("{copy}/a:b")), None);
        assert_eq!(
            linux.to_local(&format!("{copy}/src/x.rs")),
            Some(PathBuf::from(r"C:\code\app").join("src").join("x.rs"))
        );
        assert_eq!(
            mac_to_windows().to_local(r"C:\Users\b\AppData\Local\Zode\execution-mirrors\abc\a:b"),
            None
        );
    }

    #[test]
    fn commands_naming_the_worktree_name_the_copy() {
        let mapping = mac_to_linux();
        assert_eq!(
            mapping.rewrite_text("cargo build --manifest-path /Users/a/app/Cargo.toml"),
            "cargo build --manifest-path /home/b/.local/share/zode/execution-mirrors/abc/Cargo.toml"
        );
        assert_eq!(mapping.rewrite_text("cargo build"), "cargo build");
        assert_eq!(
            mapping.rewrite_text("ls /Users/a/application /Users/a/app"),
            "ls /Users/a/application /home/b/.local/share/zode/execution-mirrors/abc"
        );
        assert_eq!(
            mac_to_windows()
                .rewrite_text("--manifest-path=/Users/a/app/crates/core/Cargo.toml --x"),
            r"--manifest-path=C:\Users\b\AppData\Local\Zode\execution-mirrors\abc\crates\core\Cargo.toml --x"
        );
    }
}
