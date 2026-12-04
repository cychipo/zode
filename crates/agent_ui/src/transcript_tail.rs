//! Following an agent's transcript while its CLI appends to it.
//!
//! The file is read forward from a byte offset and never from its start again,
//! unless it shrinks below that offset: then it was truncated or replaced, and
//! the only honest reading is a fresh one. A line the CLI has not finished
//! writing waits for the read that completes it.
//!
//! The follower runs only while a chat view wants it. It owns the file watch,
//! so dropping its task is what stops all of it: no watch, no timer, no read.

use std::collections::HashMap;
use std::io::{self, Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use agent_sessions::{LineRead, TranscriptReader};
use fs::{Fs, PathEvent, PathEventKind};
use futures::StreamExt as _;
use gpui::{AppContext as _, Context, Task};

/// The most one read takes from the file. A transcript met for the first time
/// can be tens of megabytes; reading it in slices keeps each background job
/// short and lets the view draw while the rest is still being read.
pub(crate) const CHUNK_BYTES: usize = 1 << 20;

/// The longest line kept. A tool result can carry a whole file, but a line
/// past this is dropped and counted rather than held in memory.
pub(crate) const MAX_LINE_BYTES: usize = 32 << 20;

/// How long file events are gathered before the transcript is read again: the
/// CLI writes a reply as several lines in quick succession, and one read for
/// the lot is cheaper than one per line.
const WATCH_LATENCY: Duration = Duration::from_millis(100);

/// The most kinds of skipped line counted separately.
const MAX_SKIP_KINDS: usize = 32;

/// Reads a transcript from an offset.
pub(crate) trait TranscriptFile: Send + Sync {
    /// Up to `limit` bytes of `path` starting at `offset`, with the file's
    /// current length; `None` when there is no file there yet.
    fn read_from(&self, path: &Path, offset: u64, limit: usize) -> io::Result<Option<FileSlice>>;
}

#[derive(Debug, Default)]
pub(crate) struct FileSlice {
    pub length: u64,
    pub bytes: Vec<u8>,
}

/// The transcript on this machine's disk, read with a seek so that nothing
/// before the offset is touched.
pub(crate) struct LocalTranscriptFile;

impl TranscriptFile for LocalTranscriptFile {
    fn read_from(&self, path: &Path, offset: u64, limit: usize) -> io::Result<Option<FileSlice>> {
        let mut file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let length = file.metadata()?.len();
        if offset >= length {
            return Ok(Some(FileSlice {
                length,
                bytes: Vec::new(),
            }));
        }
        file.seek(SeekFrom::Start(offset))?;
        let wanted = (length - offset).min(limit as u64);
        let mut bytes = Vec::with_capacity(wanted as usize);
        file.take(wanted).read_to_end(&mut bytes)?;
        Ok(Some(FileSlice { length, bytes }))
    }
}

/// How far the transcript has been read.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TailCursor {
    /// Where the line not yet complete starts. Every line before it is read.
    offset: u64,
    /// The start of that line, as far as it has been read.
    partial: Vec<u8>,
    /// The bytes read past `offset`, which is `partial`'s length except while
    /// a line too long to keep is being skipped.
    pending: u64,
    /// Inside a line longer than [`MAX_LINE_BYTES`], dropped up to its end.
    oversized: bool,
}

/// Complete lines out of one read, each with the offset it starts at.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Fed {
    pub lines: Vec<(u64, String)>,
    pub oversized: usize,
}

impl TailCursor {
    /// Where the line not yet complete starts.
    pub(crate) fn offset(&self) -> u64 {
        self.offset
    }

    /// Where the next read continues.
    pub(crate) fn read_position(&self) -> u64 {
        self.offset + self.pending
    }

    /// Takes bytes that continue the file at [`Self::read_position`].
    pub(crate) fn feed(&mut self, bytes: &[u8]) -> Fed {
        let mut fed = Fed::default();
        let mut rest = bytes;
        while let Some(end) = rest.iter().position(|byte| *byte == b'\n') {
            let (head, tail) = rest.split_at(end);
            let next_line = self.read_position() + end as u64 + 1;
            if self.oversized || self.partial.len() + head.len() > MAX_LINE_BYTES {
                fed.oversized += 1;
            } else {
                self.partial.extend_from_slice(head);
                if let Some(line) = complete_line(std::mem::take(&mut self.partial)) {
                    fed.lines.push((self.offset, line));
                }
            }
            // A fresh buffer, so one long line does not leave its capacity
            // behind for the rest of the session.
            self.partial = Vec::new();
            self.offset = next_line;
            self.pending = 0;
            self.oversized = false;
            rest = &tail[1..];
        }
        if !rest.is_empty() {
            if !self.oversized && self.partial.len() + rest.len() > MAX_LINE_BYTES {
                self.oversized = true;
                self.partial = Vec::new();
            }
            if !self.oversized {
                self.partial.extend_from_slice(rest);
            }
            self.pending += rest.len() as u64;
        }
        fed
    }
}

/// A line's text without its line ending, or `None` for a blank line.
fn complete_line(mut bytes: Vec<u8>) -> Option<String> {
    if bytes.last() == Some(&b'\r') {
        bytes.pop();
    }
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return None;
    }
    Some(match String::from_utf8(bytes) {
        Ok(line) => line,
        Err(error) => String::from_utf8_lossy(error.as_bytes()).into_owned(),
    })
}

/// One line read, at the offset it starts.
#[derive(Debug, PartialEq)]
pub(crate) struct ReadLine {
    pub offset: u64,
    pub read: LineRead,
}

/// What one read of the transcript found.
#[derive(Debug, Default)]
pub(crate) struct ReadBatch {
    /// The cursor after this read. Committed by whoever applies the batch, so
    /// a read that is dropped before it is applied is simply read again.
    pub cursor: TailCursor,
    pub lines: Vec<ReadLine>,
    pub oversized: usize,
    /// The file was shorter than what had been read: everything shown so far
    /// belongs to a file that is gone, and this batch starts from the top.
    pub restarted: bool,
    /// There is more to read right away.
    pub more: bool,
    /// There is no file yet.
    pub missing: bool,
}

/// Reads what was appended after `cursor`, at most [`CHUNK_BYTES`] of it.
pub(crate) fn read_batch(
    file: &dyn TranscriptFile,
    path: &Path,
    mut cursor: TailCursor,
    reader: &dyn TranscriptReader,
) -> io::Result<ReadBatch> {
    let mut restarted = false;
    let mut slice = file.read_from(path, cursor.read_position(), CHUNK_BYTES)?;
    if let Some(found) = &slice
        && found.length < cursor.read_position()
    {
        cursor = TailCursor::default();
        restarted = true;
        slice = file.read_from(path, 0, CHUNK_BYTES)?;
    }
    let Some(slice) = slice else {
        return Ok(ReadBatch {
            cursor,
            restarted,
            missing: true,
            ..ReadBatch::default()
        });
    };
    let fed = cursor.feed(&slice.bytes);
    let more = !slice.bytes.is_empty() && cursor.read_position() < slice.length;
    let lines = fed
        .lines
        .into_iter()
        .map(|(offset, line)| ReadLine {
            offset,
            read: reader.read_line(&line),
        })
        .collect();
    Ok(ReadBatch {
        cursor,
        lines,
        oversized: fed.oversized,
        restarted,
        more,
        missing: false,
    })
}

/// Reads the complete lines between two offsets, for a stretch read again
/// after it was dropped from memory. `range.start` must start a line.
pub(crate) fn read_range(
    file: &dyn TranscriptFile,
    path: &Path,
    range: std::ops::Range<u64>,
    reader: &dyn TranscriptReader,
) -> io::Result<Vec<ReadLine>> {
    let mut cursor = TailCursor {
        offset: range.start,
        ..TailCursor::default()
    };
    let mut lines = Vec::new();
    while cursor.read_position() < range.end {
        let limit = (range.end - cursor.read_position()).min(CHUNK_BYTES as u64) as usize;
        let Some(slice) = file.read_from(path, cursor.read_position(), limit)? else {
            break;
        };
        if slice.bytes.is_empty() {
            break;
        }
        let fed = cursor.feed(&slice.bytes);
        lines.extend(
            fed.lines
                .into_iter()
                .filter(|(offset, _)| *offset < range.end)
                .map(|(offset, line)| ReadLine {
                    offset,
                    read: reader.read_line(&line),
                }),
        );
    }
    Ok(lines)
}

/// Counts the lines a reader could not use, and says so in the log once per
/// kind. Only the kind is ever logged, never what the line said.
#[derive(Debug, Default)]
pub(crate) struct SkipCounter {
    counts: HashMap<String, u64>,
}

impl SkipCounter {
    pub(crate) fn note(&mut self, kind: &str) {
        let key = if self.counts.contains_key(kind) || self.counts.len() < MAX_SKIP_KINDS {
            kind
        } else {
            "other"
        };
        let count = self.counts.entry(key.to_string()).or_default();
        if *count == 0 {
            log::debug!(
                "skipping transcript lines of kind {key}; the chat view does not draw them"
            );
        }
        *count += 1;
    }

    #[cfg(test)]
    pub(crate) fn count(&self, kind: &str) -> u64 {
        self.counts.get(kind).copied().unwrap_or(0)
    }
}

/// An entity that a transcript is followed into.
pub(crate) trait TailSink: 'static + Sized {
    /// Where the next read starts.
    fn cursor(&self) -> TailCursor;
    /// Takes a read in, cursor included.
    fn apply(&mut self, batch: ReadBatch, cx: &mut Context<Self>);
}

/// What the follower needs to read one session's transcript.
#[derive(Clone)]
pub(crate) struct TranscriptSource {
    /// The session's own transcript, and the only file ever read. Nothing
    /// found inside it is ever opened.
    pub path: PathBuf,
    pub fs: Arc<dyn Fs>,
    pub file: Arc<dyn TranscriptFile>,
    pub reader: Arc<dyn TranscriptReader>,
}

/// Follows `source` into `cx`'s entity for as long as the returned task is
/// held: it reads what is there, then waits on file events and reads again.
pub(crate) fn follow<T: TailSink>(source: TranscriptSource, cx: &mut Context<T>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        let mut watch = None;
        loop {
            loop {
                let Ok(cursor) = this.read_with(cx, |sink, _| sink.cursor()) else {
                    return;
                };
                let job = cx.background_spawn({
                    let source = source.clone();
                    async move { read_batch(&*source.file, &source.path, cursor, &*source.reader) }
                });
                let batch = match job.await {
                    Ok(batch) => batch,
                    Err(error) => {
                        log::warn!("reading an agent transcript failed: {error}");
                        break;
                    }
                };
                let more = batch.more;
                if this.update(cx, |sink, cx| sink.apply(batch, cx)).is_err() {
                    return;
                }
                if !more {
                    break;
                }
            }

            let target = watch_target(&*source.fs, &source.path).await;
            let watching = matches!(&watch, Some((watched, _, _)) if *watched == target);
            if !watching {
                let (events, watcher) = source.fs.watch(&target, WATCH_LATENCY).await;
                watch = Some((target, events, watcher));
            }
            let Some((_, events, _)) = watch.as_mut() else {
                return;
            };
            loop {
                let Some(events) = events.next().await else {
                    return;
                };
                if events
                    .iter()
                    .any(|event| concerns_transcript(event, &source.path))
                {
                    break;
                }
            }
        }
    })
}

/// The directory holding the transcript, or the nearest one above it that
/// exists. A directory rather than the file, because a file that is replaced
/// takes a watch on its old self with it.
async fn watch_target(fs: &dyn Fs, path: &Path) -> PathBuf {
    for ancestor in path.ancestors().skip(1) {
        if fs.is_dir(ancestor).await {
            return ancestor.to_path_buf();
        }
    }
    path.to_path_buf()
}

/// Whether a file event can have changed the transcript: the file itself, a
/// directory on the way to it appearing, or a watcher asking for a rescan.
/// Other sessions writing beside it are not.
fn concerns_transcript(event: &PathEvent, transcript: &Path) -> bool {
    event.kind == Some(PathEventKind::Rescan)
        || event.path == transcript
        || transcript.starts_with(&event.path)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use agent_sessions::{ChatPiece, SkipKind};
    use std::sync::Mutex;

    /// Reads a line back as a prompt holding its text, so tests can see which
    /// lines were read, in which order, from where.
    struct EchoReader;

    impl TranscriptReader for EchoReader {
        fn read_line(&self, line: &str) -> LineRead {
            if line.starts_with('{') {
                LineRead::Pieces(vec![ChatPiece::Prompt(line.to_string())])
            } else {
                LineRead::Skipped {
                    kind: SkipKind::Unreadable,
                }
            }
        }
    }

    /// A file in memory, with a log of every read so a test can prove nothing
    /// was read twice.
    #[derive(Default)]
    struct MemoryFile {
        contents: Mutex<Option<Vec<u8>>>,
        reads: Mutex<Vec<(u64, usize)>>,
    }

    impl MemoryFile {
        fn set(&self, contents: &str) {
            *self.contents.lock().unwrap() = Some(contents.as_bytes().to_vec());
        }

        fn append(&self, more: &str) {
            let mut contents = self.contents.lock().unwrap();
            contents
                .get_or_insert_with(Vec::new)
                .extend_from_slice(more.as_bytes());
        }

        fn reads(&self) -> Vec<(u64, usize)> {
            self.reads.lock().unwrap().clone()
        }
    }

    impl TranscriptFile for MemoryFile {
        fn read_from(&self, _: &Path, offset: u64, limit: usize) -> io::Result<Option<FileSlice>> {
            let contents = self.contents.lock().unwrap();
            let Some(contents) = contents.as_ref() else {
                return Ok(None);
            };
            let start = (offset as usize).min(contents.len());
            let end = start.saturating_add(limit).min(contents.len());
            self.reads.lock().unwrap().push((offset, end - start));
            Ok(Some(FileSlice {
                length: contents.len() as u64,
                bytes: contents[start..end].to_vec(),
            }))
        }
    }

    fn texts(batch: &ReadBatch) -> Vec<(u64, String)> {
        batch
            .lines
            .iter()
            .filter_map(|line| match &line.read {
                LineRead::Pieces(pieces) => match pieces.as_slice() {
                    [ChatPiece::Prompt(text)] => Some((line.offset, text.clone())),
                    _ => None,
                },
                LineRead::Skipped { .. } => None,
            })
            .collect()
    }

    fn read(file: &MemoryFile, cursor: TailCursor) -> ReadBatch {
        read_batch(file, Path::new("/t.jsonl"), cursor, &EchoReader).unwrap()
    }

    #[test]
    fn appended_lines_are_read_from_where_the_last_read_stopped() {
        let file = MemoryFile::default();
        file.set("{\"a\":1}\n{\"b\":2}\n");
        let first = read(&file, TailCursor::default());
        assert_eq!(
            texts(&first),
            vec![(0, "{\"a\":1}".to_string()), (8, "{\"b\":2}".to_string())]
        );
        assert_eq!(first.cursor.offset(), 16);

        file.append("{\"c\":3}\n");
        let second = read(&file, first.cursor);
        assert_eq!(texts(&second), vec![(16, "{\"c\":3}".to_string())]);
        assert_eq!(
            file.reads(),
            vec![(0, 16), (16, 8)],
            "the second read starts at the end of the first, never at the top"
        );
    }

    #[test]
    fn a_line_still_being_written_waits_for_the_read_that_ends_it() {
        let file = MemoryFile::default();
        file.set("{\"a\":1}\n{\"b\":");
        let first = read(&file, TailCursor::default());
        assert_eq!(texts(&first), vec![(0, "{\"a\":1}".to_string())]);
        assert_eq!(first.cursor.offset(), 8, "the half line is not consumed");
        assert_eq!(first.cursor.read_position(), 13);

        file.append("2}\n");
        let second = read(&file, first.cursor);
        assert_eq!(texts(&second), vec![(8, "{\"b\":2}".to_string())]);
        assert_eq!(
            file.reads().last(),
            Some(&(13, 3)),
            "only the new bytes are read"
        );
    }

    #[test]
    fn a_file_shorter_than_what_was_read_is_read_again_from_the_top() {
        let file = MemoryFile::default();
        file.set("{\"a\":1}\n{\"b\":2}\n");
        let first = read(&file, TailCursor::default());

        file.set("{\"z\":0}\n");
        let second = read(&file, first.cursor);
        assert!(second.restarted);
        assert_eq!(texts(&second), vec![(0, "{\"z\":0}".to_string())]);
        assert_eq!(second.cursor.offset(), 8);
    }

    #[test]
    fn unreadable_lines_are_handed_on_as_skipped_and_reading_goes_on() {
        let file = MemoryFile::default();
        file.set("garbage\n{\"a\":1}\n\u{0}\u{1}\n");
        let batch = read(&file, TailCursor::default());
        let skipped = batch
            .lines
            .iter()
            .filter(|line| matches!(line.read, LineRead::Skipped { .. }))
            .count();
        assert_eq!(skipped, 2);
        assert_eq!(texts(&batch), vec![(8, "{\"a\":1}".to_string())]);
    }

    #[test]
    fn a_file_that_does_not_exist_yet_is_missing_rather_than_an_error() {
        let file = MemoryFile::default();
        let batch = read(&file, TailCursor::default());
        assert!(batch.missing);
        assert!(batch.lines.is_empty());

        file.set("{\"a\":1}\n");
        let batch = read(&file, batch.cursor);
        assert!(!batch.missing);
        assert_eq!(texts(&batch), vec![(0, "{\"a\":1}".to_string())]);
    }

    #[test]
    fn a_large_transcript_is_read_in_slices() {
        let file = MemoryFile::default();
        let line = format!("{{\"pad\":\"{}\"}}\n", "x".repeat(1000));
        file.set(&line.repeat(2000));
        let mut cursor = TailCursor::default();
        let mut lines = 0;
        let mut reads = 0;
        loop {
            let batch = read(&file, cursor);
            reads += 1;
            lines += batch.lines.len();
            cursor = batch.cursor;
            if !batch.more {
                break;
            }
        }
        assert_eq!(lines, 2000);
        assert!(reads > 1, "a transcript over one slice takes several reads");
        assert!(
            file.reads()
                .iter()
                .all(|(_, length)| *length <= CHUNK_BYTES)
        );
    }

    #[test]
    fn a_line_too_long_to_keep_is_dropped_and_counted() {
        let mut cursor = TailCursor::default();
        let long = vec![b'x'; MAX_LINE_BYTES + 10];
        let fed = cursor.feed(&long);
        assert!(fed.lines.is_empty());
        let fed = cursor.feed(b"tail\n{\"a\":1}\n");
        assert_eq!(fed.oversized, 1);
        assert_eq!(
            fed.lines,
            vec![(MAX_LINE_BYTES as u64 + 15, "{\"a\":1}".to_string())]
        );
        assert!(
            cursor.partial.capacity() < MAX_LINE_BYTES,
            "the long line's memory is let go"
        );
    }

    #[test]
    fn a_stretch_is_read_again_between_two_offsets() {
        let file = MemoryFile::default();
        file.set("{\"a\":1}\n{\"b\":2}\n{\"c\":3}\n");
        let lines = read_range(&file, Path::new("/t.jsonl"), 8..16, &EchoReader).unwrap();
        assert_eq!(
            lines,
            vec![ReadLine {
                offset: 8,
                read: LineRead::Pieces(vec![ChatPiece::Prompt("{\"b\":2}".to_string())]),
            }]
        );
    }

    #[test]
    fn the_local_file_is_read_from_an_offset() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("t.jsonl");
        assert!(
            LocalTranscriptFile
                .read_from(&path, 0, 10)
                .unwrap()
                .is_none()
        );
        std::fs::write(&path, "0123456789").unwrap();
        let slice = LocalTranscriptFile.read_from(&path, 4, 3).unwrap().unwrap();
        assert_eq!(slice.length, 10);
        assert_eq!(slice.bytes, b"456");
        let past = LocalTranscriptFile
            .read_from(&path, 20, 3)
            .unwrap()
            .unwrap();
        assert!(past.bytes.is_empty());
    }

    #[test]
    fn skipped_kinds_are_counted_within_a_bound() {
        let mut skips = SkipCounter::default();
        skips.note("attachment");
        skips.note("attachment");
        for index in 0..100 {
            skips.note(&format!("kind-{index}"));
        }
        assert_eq!(skips.count("attachment"), 2);
        assert!(skips.counts.len() <= MAX_SKIP_KINDS + 1);
        assert!(skips.count("other") > 0);
    }

    /// Reads `FakeFs`, so a test drives the follower with the same file
    /// events the real one waits on.
    pub(crate) struct FakeTranscriptFile(pub Arc<fs::FakeFs>);

    impl TranscriptFile for FakeTranscriptFile {
        fn read_from(
            &self,
            path: &Path,
            offset: u64,
            limit: usize,
        ) -> io::Result<Option<FileSlice>> {
            let Ok(contents) = self.0.read_file_sync(path) else {
                return Ok(None);
            };
            let start = (offset as usize).min(contents.len());
            let end = start.saturating_add(limit).min(contents.len());
            Ok(Some(FileSlice {
                length: contents.len() as u64,
                bytes: contents[start..end].to_vec(),
            }))
        }
    }

    #[derive(Default)]
    struct Collected {
        cursor: TailCursor,
        lines: Vec<String>,
        restarts: usize,
    }

    impl TailSink for Collected {
        fn cursor(&self) -> TailCursor {
            self.cursor.clone()
        }

        fn apply(&mut self, batch: ReadBatch, _: &mut Context<Self>) {
            if batch.restarted {
                self.restarts += 1;
                self.lines.clear();
            }
            self.lines
                .extend(texts(&batch).into_iter().map(|(_, text)| text));
            self.cursor = batch.cursor;
        }
    }

    const TRANSCRIPT: &str = "/home/u/.claude/projects/-w/session.jsonl";

    /// Writes the transcript, making its directory first as the CLI does.
    async fn write_transcript(fs: &fs::FakeFs, contents: &[u8]) {
        if let Some(directory) = Path::new(TRANSCRIPT).parent() {
            fs.create_dir(directory)
                .await
                .expect("the fake file system takes any directory");
        }
        fs.insert_file(TRANSCRIPT, contents.to_vec()).await;
    }

    fn source(fs: &Arc<fs::FakeFs>) -> TranscriptSource {
        TranscriptSource {
            path: PathBuf::from(TRANSCRIPT),
            fs: fs.clone(),
            file: Arc::new(FakeTranscriptFile(fs.clone())),
            reader: Arc::new(EchoReader),
        }
    }

    #[gpui::test]
    async fn the_follower_reads_what_is_there_then_what_is_appended(cx: &mut gpui::TestAppContext) {
        let fs = fs::FakeFs::new(cx.executor());
        write_transcript(&fs, b"{\"a\":1}\n").await;
        let sink = cx.new(|_| Collected::default());
        let _task = sink.update(cx, |_, cx| follow(source(&fs), cx));
        cx.run_until_parked();
        sink.read_with(cx, |sink, _| assert_eq!(sink.lines, ["{\"a\":1}"]));

        write_transcript(&fs, b"{\"a\":1}\n{\"b\":2}\n").await;
        cx.run_until_parked();
        sink.read_with(cx, |sink, _| {
            assert_eq!(sink.lines, ["{\"a\":1}", "{\"b\":2}"]);
            assert_eq!(sink.restarts, 0);
        });
    }

    #[gpui::test]
    async fn a_transcript_created_after_the_follower_started_is_read(
        cx: &mut gpui::TestAppContext,
    ) {
        let fs = fs::FakeFs::new(cx.executor());
        fs.insert_tree("/home/u/.claude/projects", serde_json::json!({}))
            .await;
        let sink = cx.new(|_| Collected::default());
        let _task = sink.update(cx, |_, cx| follow(source(&fs), cx));
        cx.run_until_parked();
        sink.read_with(cx, |sink, _| assert!(sink.lines.is_empty()));

        write_transcript(&fs, b"{\"first\":1}\n").await;
        cx.run_until_parked();
        sink.read_with(cx, |sink, _| assert_eq!(sink.lines, ["{\"first\":1}"]));
    }

    #[gpui::test]
    async fn dropping_the_follower_stops_its_watch(cx: &mut gpui::TestAppContext) {
        let fs = fs::FakeFs::new(cx.executor());
        write_transcript(&fs, b"{\"a\":1}\n").await;
        let sink = cx.new(|_| Collected::default());
        let task = sink.update(cx, |_, cx| follow(source(&fs), cx));
        cx.run_until_parked();
        assert!(
            !fs.watched_paths().is_empty(),
            "a follower watches the transcript while it runs"
        );

        drop(task);
        cx.run_until_parked();
        assert!(
            fs.watched_paths().is_empty(),
            "nothing is watched once the follower is dropped: {:?}",
            fs.watched_paths()
        );
        write_transcript(&fs, b"{\"a\":1}\n{\"b\":2}\n").await;
        cx.run_until_parked();
        sink.read_with(cx, |sink, _| {
            assert_eq!(sink.lines, ["{\"a\":1}"], "and nothing is read")
        });
    }

    fn pieces_of(batch: &ReadBatch) -> Vec<ChatPiece> {
        batch
            .lines
            .iter()
            .flat_map(|line| match &line.read {
                LineRead::Pieces(pieces) => pieces.clone(),
                LineRead::Skipped { .. } => Vec::new(),
            })
            .collect()
    }

    /// Every agent's transcript, written to the file a few bytes at a time
    /// -- so that lines are cut in the middle, as the CLI's own writes can
    /// leave them -- reads into the same pieces as the finished file, and a
    /// file that is replaced or arrives late reads from its top.
    #[test]
    fn each_agents_transcript_reads_the_same_appended_as_whole() {
        use agent_sessions::{AgentKind, test_fixtures};
        for (kind, fixture) in [
            (AgentKind::Claude, test_fixtures::CLAUDE_CHAT_TRANSCRIPT),
            (AgentKind::Codex, test_fixtures::CODEX_CHAT_TRANSCRIPT),
            (AgentKind::Copilot, test_fixtures::COPILOT_CHAT_TRANSCRIPT),
        ] {
            let reader = agent_sessions::transcript_reader_for(kind).expect("a reader");
            let path = Path::new("/t.jsonl");

            let whole = MemoryFile::default();
            whole.set(fixture);
            let expected =
                pieces_of(&read_batch(&whole, path, TailCursor::default(), &*reader).unwrap());
            assert!(
                expected.len() > 10,
                "{kind:?}: the fixture holds a conversation"
            );

            for step in [7usize, 64, 1000] {
                let file = MemoryFile::default();
                let mut cursor = TailCursor::default();
                let mut got = Vec::new();
                let mut written = 0;
                while written < fixture.len() {
                    let mut end = (written + step).min(fixture.len());
                    while !fixture.is_char_boundary(end) {
                        end += 1;
                    }
                    file.append(&fixture[written..end]);
                    written = end;
                    let batch = read_batch(&file, path, cursor, &*reader).unwrap();
                    got.extend(pieces_of(&batch));
                    cursor = batch.cursor;
                }
                assert_eq!(got, expected, "{kind:?} appended {step} bytes at a time");
            }

            let file = MemoryFile::default();
            let missing = read_batch(&file, path, TailCursor::default(), &*reader).unwrap();
            assert!(missing.missing, "{kind:?}: no file yet is not an error");
            file.set(fixture);
            let first = read_batch(&file, path, missing.cursor, &*reader).unwrap();
            assert_eq!(pieces_of(&first), expected);
            file.set(fixture.lines().next().unwrap_or_default());
            let replaced = read_batch(&file, path, first.cursor, &*reader).unwrap();
            assert!(replaced.restarted, "{kind:?}: a shorter file starts over");
        }
    }

    #[test]
    fn only_events_about_the_transcript_wake_the_follower() {
        let transcript = Path::new("/p/session.jsonl");
        let event = |path: &str, kind| PathEvent {
            path: PathBuf::from(path),
            kind,
        };
        assert!(concerns_transcript(
            &event("/p/session.jsonl", Some(PathEventKind::Changed)),
            transcript
        ));
        assert!(concerns_transcript(
            &event("/p", Some(PathEventKind::Created)),
            transcript
        ));
        assert!(concerns_transcript(
            &event("/x", Some(PathEventKind::Rescan)),
            transcript
        ));
        assert!(!concerns_transcript(
            &event("/p/other.jsonl", Some(PathEventKind::Changed)),
            transcript
        ));
    }
}
