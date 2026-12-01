//! Rewrites the file URIs in a language server's messages between this machine
//! and the other: the editor speaks of `file:///Users/a/app/src/main.rs`, the
//! server on Windows of `file:///C:/…/execution-mirrors/<id>/src/main.rs`.
//!
//! Messages are rewritten as JSON, every string and object key that is a file
//! URI, so the rewrite covers every request and notification without knowing
//! any of them; anything that is not a file URI passes through unchanged.

use std::{
    collections::{HashMap, HashSet},
    path::{Component, Path, PathBuf},
};

use parking_lot::Mutex;
use percent_encoding::{AsciiSet, CONTROLS, percent_decode_str, utf8_percent_encode};
use serde_json::Value;
use url::Url;

use crate::PathMapping;

/// What a path may keep unescaped in a file URI.
const PATH_ESCAPES: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}');

/// The fields of a message that carry the text of a document or an edit.
const TEXT_FIELDS: [&str; 3] = ["text", "newText", "insertText"];

/// The most files copied from the other machine into one cache.
const MAX_CACHED_FILES: usize = 2000;
const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// From the editor here to the server there.
    ToHost,
    /// From the server there to the editor here.
    FromHost,
}

pub struct UriRewriter {
    mappings: Vec<PathMapping>,
    cache: Option<HostFileCache>,
}

/// Where files that exist only on the other machine are copied to here, so a
/// server's answer that points into a library there opens something.
///
/// A file is known here only once its copy is made: until then it is wanted,
/// and asked for again whenever an answer names it, so a copy that failed is
/// retried.
pub struct HostFileCache {
    root: PathBuf,
    state: Mutex<CacheState>,
}

#[derive(Default)]
struct CacheState {
    local_by_remote: HashMap<String, PathBuf>,
    remote_by_local: HashMap<PathBuf, String>,
    /// Named by an answer, copy not yet finished.
    wanted: HashSet<String>,
    to_fetch: Vec<(String, PathBuf)>,
}

impl HostFileCache {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            state: Mutex::default(),
        }
    }

    fn local_for(&self, remote: &str) -> Option<PathBuf> {
        let mut state = self.state.lock();
        if let Some(local) = state.local_by_remote.get(remote) {
            return Some(local.clone());
        }
        let mut local = self.root.clone();
        for part in remote.split(['/', '\\']).filter(|part| !part.is_empty()) {
            let part = part.trim_end_matches(':');
            // Anything that is not one plain name -- `..`, or `C:x`, which on
            // Windows would replace the whole path -- stays out of the cache.
            let mut components = Path::new(part).components();
            if !matches!(
                (components.next(), components.next()),
                (Some(Component::Normal(_)), None)
            ) {
                return None;
            }
            local.push(part);
        }
        if !matches!(local.components().next_back(), Some(Component::Normal(_))) {
            return None;
        }
        if state.wanted.contains(remote) {
            return Some(local);
        }
        if state.local_by_remote.len() + state.wanted.len() >= MAX_CACHED_FILES {
            return None;
        }
        state.wanted.insert(remote.to_string());
        state.to_fetch.push((remote.to_string(), local.clone()));
        Some(local)
    }

    fn remote_for(&self, local: &Path) -> Option<String> {
        self.state.lock().remote_by_local.get(local).cloned()
    }

    fn take_files_to_fetch(&self) -> Vec<(String, PathBuf)> {
        std::mem::take(&mut self.state.lock().to_fetch)
    }

    fn finish_fetch(&self, remote: &str, local: &Path, succeeded: bool) {
        let mut state = self.state.lock();
        state.wanted.remove(remote);
        if succeeded {
            state
                .local_by_remote
                .insert(remote.to_string(), local.to_path_buf());
            state
                .remote_by_local
                .insert(local.to_path_buf(), remote.to_string());
        }
    }
}

impl UriRewriter {
    pub fn new(mappings: Vec<PathMapping>, cache: Option<HostFileCache>) -> Self {
        Self { mappings, cache }
    }

    /// Files that answers pointed at since the last call, to copy here before
    /// the answer reaches the editor: the path there, and where it goes here.
    pub fn take_files_to_fetch(&self) -> Vec<(String, PathBuf)> {
        self.cache
            .as_ref()
            .map(HostFileCache::take_files_to_fetch)
            .unwrap_or_default()
    }

    /// Records how copying a file taken from [`Self::take_files_to_fetch`]
    /// went: a failed one is asked for again the next time an answer names it.
    pub fn finish_fetch(&self, remote: &str, local: &Path, succeeded: bool) {
        if let Some(cache) = &self.cache {
            cache.finish_fetch(remote, local, succeeded);
        }
    }

    fn remote_is_windows(&self) -> bool {
        self.mappings
            .first()
            .is_some_and(|mapping| mapping.remote_style.is_windows())
    }

    /// One file URI, translated; `None` leaves it as it is.
    pub fn rewrite_uri(&self, uri: &str, direction: Direction) -> Option<String> {
        match direction {
            Direction::ToHost => {
                let local = Url::parse(uri).ok()?.to_file_path().ok()?;
                self.mappings
                    .iter()
                    .find_map(|mapping| {
                        let remote = mapping.to_remote(&local)?;
                        Some(remote_path_to_uri(
                            &remote,
                            mapping.remote_style.is_windows(),
                        ))
                    })
                    .or_else(|| {
                        let remote = self.cache.as_ref()?.remote_for(&local)?;
                        Some(remote_path_to_uri(&remote, self.remote_is_windows()))
                    })
            }
            Direction::FromHost => {
                let remote = remote_uri_to_path(uri)?;
                let local = self
                    .mappings
                    .iter()
                    .find_map(|mapping| mapping.to_local(&remote))
                    .or_else(|| self.cache.as_ref()?.local_for(&remote))?;
                Some(Url::from_file_path(local).ok()?.to_string())
            }
        }
    }

    /// A message body, rewritten; bodies that are not JSON pass unchanged.
    pub fn rewrite_body(&self, body: &[u8], direction: Direction) -> Vec<u8> {
        let Ok(mut message) = serde_json::from_slice::<Value>(body) else {
            return body.to_vec();
        };
        if !self.rewrite_value(&mut message, direction) {
            return body.to_vec();
        }
        serde_json::to_vec(&message).unwrap_or_else(|_| body.to_vec())
    }

    /// Whether anything in `value` changed.
    fn rewrite_value(&self, value: &mut Value, direction: Direction) -> bool {
        match value {
            Value::String(text) if text.starts_with("file:") => {
                match self.rewrite_uri(text, direction) {
                    Some(rewritten) => {
                        *text = rewritten;
                        true
                    }
                    None => false,
                }
            }
            Value::Array(items) => items.iter_mut().fold(false, |changed, item| {
                self.rewrite_value(item, direction) | changed
            }),
            Value::Object(fields) => {
                let mut changed = false;
                // A `WorkspaceEdit` keys its changes by URI.
                if fields.keys().any(|key| key.starts_with("file:")) {
                    let old = std::mem::take(fields);
                    for (key, field) in old {
                        let key = if key.starts_with("file:") {
                            match self.rewrite_uri(&key, direction) {
                                Some(rewritten) => {
                                    changed = true;
                                    rewritten
                                }
                                None => key,
                            }
                        } else {
                            key
                        };
                        fields.insert(key, field);
                    }
                }
                for (key, field) in fields.iter_mut() {
                    // What a person typed or an edit inserts is text, even
                    // when it happens to read like a URI.
                    if TEXT_FIELDS.contains(&key.as_str()) && field.is_string() {
                        continue;
                    }
                    if key == "rootPath"
                        && let Value::String(path) = field
                        && let Some(rewritten) = self.rewrite_root_path(path, direction)
                    {
                        *path = rewritten;
                        changed = true;
                        continue;
                    }
                    changed |= self.rewrite_value(field, direction);
                }
                changed
            }
            _ => false,
        }
    }

    /// `initialize` still carries the root as a plain path for old servers.
    fn rewrite_root_path(&self, path: &str, direction: Direction) -> Option<String> {
        match direction {
            Direction::ToHost => self
                .mappings
                .iter()
                .find_map(|mapping| mapping.to_remote(&PathBuf::from(path))),
            Direction::FromHost => self
                .mappings
                .iter()
                .find_map(|mapping| mapping.to_local(path))
                .map(|local| local.to_string_lossy().into_owned()),
        }
    }
}

fn remote_path_to_uri(path: &str, windows: bool) -> String {
    if windows {
        let forward = path.replace('\\', "/");
        format!("file:///{}", utf8_percent_encode(&forward, PATH_ESCAPES))
    } else {
        format!("file://{}", utf8_percent_encode(path, PATH_ESCAPES))
    }
}

/// The path a file URI from the other machine names, written as that machine
/// writes it: `file:///C:/x%20y/a.rs` is `C:/x y/a.rs`.
fn remote_uri_to_path(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("file://")?;
    // A host part is not something this side can open.
    let path = rest.strip_prefix('/').map(|path| format!("/{path}"))?;
    let decoded = percent_decode_str(&path).decode_utf8().ok()?.into_owned();
    let bytes = decoded.as_bytes();
    let is_drive =
        bytes.len() >= 3 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() && bytes[2] == b':';
    Some(if is_drive {
        decoded[1..].to_string()
    } else {
        decoded
    })
}

/// Splits a byte stream into the bodies of `Content-Length` framed messages,
/// keeping what is left of an incomplete one for the next chunk.
///
/// What a server writes is not trusted to be well formed: a header or a body
/// past its limit ends the stream, which then yields nothing more and says why
/// through [`Frames::failure`].
#[derive(Default)]
pub struct Frames {
    pending: Vec<u8>,
    /// Where the next search for the end of a header resumes: what is before
    /// it was already searched.
    searched: usize,
    failure: Option<String>,
}

impl Frames {
    /// Why the stream ended, once it has.
    pub fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    /// Bytes held for a message that has not fully arrived.
    pub fn buffered(&self) -> usize {
        self.pending.len()
    }

    fn fail(&mut self, reason: String) {
        self.failure = Some(reason);
        self.pending = Vec::new();
        self.searched = 0;
    }

    pub fn push(&mut self, chunk: &[u8]) -> Vec<Vec<u8>> {
        if self.failure.is_some() {
            return Vec::new();
        }
        self.pending.extend_from_slice(chunk);
        let mut bodies = Vec::new();
        loop {
            let Some(header_end) = find_from(&self.pending, b"\r\n\r\n", self.searched) else {
                self.searched = self.pending.len().saturating_sub(3);
                if self.pending.len() > MAX_HEADER_BYTES {
                    self.fail(format!("no end of header within {MAX_HEADER_BYTES} bytes"));
                }
                break;
            };
            if header_end > MAX_HEADER_BYTES {
                self.fail(format!("a header over {MAX_HEADER_BYTES} bytes"));
                break;
            }
            let header = String::from_utf8_lossy(&self.pending[..header_end]);
            let length = header.lines().find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.trim()
                    .eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse::<usize>().ok())?
            });
            let body_start = header_end + 4;
            let Some(length) = length else {
                // Not a header of a message: whatever it is, it is not one,
                // and wrapping it as one would shift every message after it.
                log::warn!(
                    "dropping {} bytes of language server output that carry no message",
                    body_start
                );
                self.pending.drain(..body_start);
                self.searched = 0;
                continue;
            };
            let Some(end) = body_start
                .checked_add(length)
                .filter(|_| length <= MAX_BODY_BYTES)
            else {
                self.fail(format!(
                    "a message of {length} bytes, over the {MAX_BODY_BYTES} allowed"
                ));
                break;
            };
            if self.pending.len() < end {
                break;
            }
            bodies.push(self.pending[body_start..end].to_vec());
            self.pending.drain(..end);
            self.searched = 0;
        }
        bodies
    }
}

pub fn frame(body: &[u8]) -> Vec<u8> {
    let mut framed = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    framed.extend_from_slice(body);
    framed
}

fn find_from(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    haystack
        .get(from..)?
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|position| position + from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use util::paths::PathStyle;

    /// The project here, written as this machine writes paths.
    fn local_root() -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(r"D:\Users\a\my app")
        } else {
            PathBuf::from("/Users/a/my app")
        }
    }

    fn cache_root() -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(r"D:\tmp\hosts\win")
        } else {
            PathBuf::from("/tmp/hosts/win")
        }
    }

    fn under(root: PathBuf, relative: &str) -> PathBuf {
        relative.split('/').fold(root, |path, name| path.join(name))
    }

    fn local_uri(relative: &str) -> String {
        Url::from_file_path(under(local_root(), relative))
            .unwrap()
            .to_string()
    }

    fn mapping() -> PathMapping {
        PathMapping::new(
            local_root(),
            Path::new(r"C:\Users\b\mirrors\abc"),
            PathStyle::Windows,
        )
    }

    fn rewriter() -> UriRewriter {
        UriRewriter::new(vec![mapping()], None)
    }

    #[test]
    fn a_file_only_there_is_copied_here_and_named_back_there() {
        let rewriter = UriRewriter::new(vec![mapping()], Some(HostFileCache::new(cache_root())));
        let remote = "file:///C:/Users/b/.cargo/registry/serde/src/lib.rs";
        let copy = under(cache_root(), "C/Users/b/.cargo/registry/serde/src/lib.rs");
        let local = rewriter.rewrite_uri(remote, Direction::FromHost).unwrap();
        assert_eq!(local, Url::from_file_path(&copy).unwrap().to_string());
        assert_eq!(
            rewriter.take_files_to_fetch(),
            vec![(
                "C:/Users/b/.cargo/registry/serde/src/lib.rs".to_string(),
                copy.clone(),
            )]
        );
        rewriter.finish_fetch("C:/Users/b/.cargo/registry/serde/src/lib.rs", &copy, true);
        // Asked for again, it is not fetched twice.
        rewriter.rewrite_uri(remote, Direction::FromHost).unwrap();
        assert!(rewriter.take_files_to_fetch().is_empty());

        // The editor opening the copy names the original to the server.
        assert_eq!(
            rewriter.rewrite_uri(&local, Direction::ToHost).as_deref(),
            Some(remote)
        );
        // A path that climbs out is not given a place here.
        assert_eq!(
            rewriter.rewrite_uri("file:///C:/a/../../etc/passwd", Direction::FromHost),
            None
        );
    }

    #[test]
    fn uris_cross_to_the_host_and_back() {
        let rewriter = rewriter();
        let local = local_uri("src/main.rs");
        let local = local.as_str();
        let remote = rewriter.rewrite_uri(local, Direction::ToHost).unwrap();
        assert_eq!(remote, "file:///C:/Users/b/mirrors/abc/src/main.rs");
        assert_eq!(
            rewriter
                .rewrite_uri(&remote, Direction::FromHost)
                .as_deref(),
            Some(local)
        );
        // Servers on Windows also write the drive escaped and in lower case.
        assert_eq!(
            rewriter
                .rewrite_uri(
                    "file:///c%3A/Users/b/mirrors/abc/src/main.rs",
                    Direction::FromHost
                )
                .as_deref(),
            Some(local)
        );
    }

    #[test]
    fn uris_outside_the_project_are_left_alone() {
        let rewriter = rewriter();
        assert_eq!(
            rewriter.rewrite_uri("file:///Users/a/other/x.rs", Direction::ToHost),
            None
        );
        assert_eq!(
            rewriter.rewrite_uri(
                "file:///C:/Users/b/.cargo/registry/x.rs",
                Direction::FromHost
            ),
            None
        );
        assert_eq!(
            rewriter.rewrite_uri("https://example.com", Direction::ToHost),
            None
        );
    }

    #[test]
    fn every_uri_in_a_message_is_rewritten_including_keys() {
        let rewriter = rewriter();
        let body = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": {
                "changes": {
                    "file:///C:/Users/b/mirrors/abc/src/a.rs": [{ "newText": "file:///C:/elsewhere" }]
                },
                "locations": [{ "uri": "file:///C:/Users/b/mirrors/abc/src/b.rs" }],
                "rootPath": r"C:\Users\b\mirrors\abc"
            }
        });
        let rewritten: Value = serde_json::from_slice(
            &rewriter.rewrite_body(&serde_json::to_vec(&body).unwrap(), Direction::FromHost),
        )
        .unwrap();
        assert_eq!(
            rewritten,
            serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "result": {
                    "changes": {
                        (local_uri("src/a.rs")): [{ "newText": "file:///C:/elsewhere" }]
                    },
                    "locations": [{ "uri": local_uri("src/b.rs") }],
                    "rootPath": local_root().to_string_lossy()
                }
            })
        );
    }

    #[test]
    fn a_body_with_nothing_to_rewrite_is_passed_byte_for_byte() {
        let body = br#"{"jsonrpc":"2.0",  "method":"exit"}"#;
        assert_eq!(rewriter().rewrite_body(body, Direction::ToHost), body);
        assert_eq!(
            rewriter().rewrite_body(b"not json", Direction::ToHost),
            b"not json"
        );
    }

    #[test]
    fn frames_are_found_however_the_bytes_arrive() {
        let first = frame(br#"{"a":1}"#);
        let second = frame(br#"{"b":2}"#);
        let mut stream = first;
        stream.extend_from_slice(&second);

        let mut frames = Frames::default();
        let mut bodies = Vec::new();
        for byte in &stream {
            bodies.extend(frames.push(std::slice::from_ref(byte)));
        }
        assert_eq!(bodies, vec![br#"{"a":1}"#.to_vec(), br#"{"b":2}"#.to_vec()]);

        let mut frames = Frames::default();
        assert_eq!(frames.push(&stream).len(), 2);

        let mut frames = Frames::default();
        let with_type = b"Content-Type: application/vscode-jsonrpc\r\ncontent-length: 2\r\n\r\n{}";
        assert_eq!(frames.push(with_type), vec![b"{}".to_vec()]);
    }

    fn cached_rewriter() -> UriRewriter {
        UriRewriter::new(vec![mapping()], Some(HostFileCache::new(cache_root())))
    }

    #[test]
    fn a_file_that_could_not_be_copied_is_asked_for_again() {
        let rewriter = cached_rewriter();
        let remote = "file:///C:/lib/a.rs";
        let local = rewriter.rewrite_uri(remote, Direction::FromHost).unwrap();
        let wanted = rewriter.take_files_to_fetch();
        assert_eq!(wanted.len(), 1);
        rewriter.finish_fetch(&wanted[0].0, &wanted[0].1, false);

        rewriter.rewrite_uri(remote, Direction::FromHost).unwrap();
        assert_eq!(rewriter.take_files_to_fetch(), wanted);
        // A copy that was never made names nothing there.
        assert_eq!(rewriter.rewrite_uri(&local, Direction::ToHost), None);
    }

    #[test]
    fn a_file_asked_for_twice_before_it_arrives_is_fetched_once() {
        let rewriter = cached_rewriter();
        rewriter
            .rewrite_uri("file:///C:/lib/a.rs", Direction::FromHost)
            .unwrap();
        rewriter
            .rewrite_uri("file:///C:/lib/a.rs", Direction::FromHost)
            .unwrap();
        assert_eq!(rewriter.take_files_to_fetch().len(), 1);
    }

    #[test]
    fn the_cache_takes_a_bounded_number_of_files() {
        let rewriter = cached_rewriter();
        for index in 0..MAX_CACHED_FILES {
            let remote = format!("file:///C:/lib/{index}.rs");
            assert!(rewriter.rewrite_uri(&remote, Direction::FromHost).is_some());
            for (remote, local) in rewriter.take_files_to_fetch() {
                rewriter.finish_fetch(&remote, &local, true);
            }
        }
        assert_eq!(
            rewriter.rewrite_uri("file:///C:/lib/one-too-many.rs", Direction::FromHost),
            None
        );
        // What is already there stays reachable.
        assert!(
            rewriter
                .rewrite_uri("file:///C:/lib/0.rs", Direction::FromHost)
                .is_some()
        );
    }

    #[test]
    fn text_a_person_wrote_is_never_taken_for_a_uri() {
        let rewriter = rewriter();
        let body = serde_json::json!({
            "method": "textDocument/didChange",
            "params": {
                "textDocument": { "uri": local_uri("src/main.rs"), "text": local_uri("src/other.rs") },
                "contentChanges": [{ "text": local_uri("src/other.rs") }],
                "edit": { "newText": local_uri("src/other.rs") }
            }
        });
        let rewritten: Value = serde_json::from_slice(
            &rewriter.rewrite_body(&serde_json::to_vec(&body).unwrap(), Direction::ToHost),
        )
        .unwrap();
        assert_eq!(
            rewritten["params"]["textDocument"]["uri"],
            "file:///C:/Users/b/mirrors/abc/src/main.rs"
        );
        for text in [
            &rewritten["params"]["textDocument"]["text"],
            &rewritten["params"]["contentChanges"][0]["text"],
            &rewritten["params"]["edit"]["newText"],
        ] {
            assert_eq!(text, &Value::String(local_uri("src/other.rs")));
        }
    }

    #[test]
    fn a_length_too_large_to_add_does_not_panic() {
        let mut frames = Frames::default();
        let header = format!("Content-Length: {}\r\n\r\n", usize::MAX);
        assert!(frames.push(header.as_bytes()).is_empty());
        assert!(frames.failure().is_some());
        // Once failed, nothing more comes out of the stream.
        assert!(frames.push(&frame(b"{}")).is_empty());
    }

    #[test]
    fn a_body_over_the_limit_ends_the_stream() {
        let mut frames = Frames::default();
        let header = format!("Content-Length: {}\r\n\r\n", MAX_BODY_BYTES + 1);
        assert!(frames.push(header.as_bytes()).is_empty());
        assert!(frames.failure().is_some());
    }

    #[test]
    fn output_with_no_header_end_is_not_buffered_forever() {
        let mut frames = Frames::default();
        let noise = vec![b'x'; 4096];
        for _ in 0..(MAX_HEADER_BYTES / noise.len() + 2) {
            frames.push(&noise);
        }
        assert!(frames.failure().is_some());
    }

    #[test]
    fn a_header_end_split_across_chunks_is_still_found() {
        let mut frames = Frames::default();
        assert!(frames.push(b"Content-Length: 2\r\n\r").is_empty());
        assert_eq!(frames.push(b"\n{}"), vec![b"{}".to_vec()]);
        assert!(frames.failure().is_none());
    }

    #[test]
    fn a_header_block_without_a_length_is_skipped_not_framed() {
        let mut frames = Frames::default();
        let mut stream = b"stray log line\r\n\r\n".to_vec();
        stream.extend_from_slice(&frame(br#"{"a":1}"#));
        assert_eq!(frames.push(&stream), vec![br#"{"a":1}"#.to_vec()]);
        assert!(frames.failure().is_none());
    }
}
