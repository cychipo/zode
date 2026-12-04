//! Reading JSON values out of a child process as they arrive.
//!
//! Two engines stream in two shapes: `docker events --format '{{json .}}'`
//! prints one object per line, and `kubectl get --watch -o json` pretty-prints
//! each object over several. One reader handles both by parsing values out of a
//! growing buffer rather than by splitting on newlines.
//!
//! Not `serde_json::from_reader`: `clippy.toml` disallows it -- parsing straight
//! from a reader is much slower than reading into a buffer first. So the buffer
//! is explicit, and `StreamDeserializer::byte_offset` says how much of it has
//! been consumed.

use futures::AsyncReadExt as _;
use futures::channel::mpsc;
use futures::stream::{BoxStream, StreamExt as _};
use util::command::{Child, Command, Stdio};

/// A child process that dies with the stream reading it.
///
/// The whole reason this type exists rather than a bare `Child`: a `docker
/// events` process that outlives its panel is one leaked process per open, and
/// nothing later would notice. `Drop` is the only place that can be guaranteed
/// to run whether the stream ended, errored, or was simply dropped.
struct Reaped(Child);

impl Drop for Reaped {
    fn drop(&mut self) {
        // Best effort by nature: the process may already be gone, which is the
        // outcome being asked for anyway.
        //
        // Known limitation: this kills the single tracked PID (`libc::kill`),
        // not a process group. If the `docker`/`kubectl` CLI forks a helper
        // process, that grandchild is reparented to PID 1 and survives this
        // kill. Fixing that needs process-group semantics in `util::command`,
        // which is out of scope here.
        if let Err(error) = self.0.kill() {
            log::debug!("could not kill a finished event process: {error}");
        }
    }
}

/// Spawns `command` and streams the JSON values it prints.
///
/// Values that will not parse are skipped rather than ending the stream: one
/// malformed event must not stop the panel hearing about the next one. A value
/// cut off mid-way is not malformed -- it is incomplete, and waits for more.
pub(crate) fn json_values<T>(mut command: Command) -> Option<BoxStream<'static, T>>
where
    T: serde::de::DeserializeOwned + Send + 'static,
{
    command.stdout(Stdio::piped());
    command.stderr(Stdio::null());
    // Belt-and-braces: `Reaped` below already kills the child on drop, but that
    // guard only exists once `spawn` returns. Setting this here means even a
    // future refactor that moves work between `spawn` and the guard's
    // construction cannot reintroduce a silent leak.
    command.kill_on_drop(true);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            log::warn!("could not start an event stream: {error}");
            return None;
        }
    };
    let stdout = child.stdout.take()?;
    let reaped = Reaped(child);

    // A channel rather than `stream::unfold` so the reading future owns the
    // buffer and the `Reaped` guard outright; when the receiver is dropped the
    // send fails, the loop ends, and the guard runs.
    let (sender, receiver) = mpsc::unbounded::<T>();

    let pump = async move {
        // Held for the whole read so the process is killed when this future is
        // dropped, which is what happens when the receiver goes.
        let _reaped = reaped;
        let mut stdout = stdout;
        let mut buffer = String::new();
        let mut chunk = [0u8; 8192];
        loop {
            let read = match stdout.read(&mut chunk).await {
                Ok(0) => return,
                Ok(read) => read,
                Err(error) => {
                    log::debug!("event stream ended: {error}");
                    return;
                }
            };
            buffer.push_str(&String::from_utf8_lossy(&chunk[..read]));

            let mut consumed = 0;
            {
                let mut values = serde_json::Deserializer::from_str(&buffer).into_iter::<T>();
                while let Some(result) = values.next() {
                    match result {
                        Ok(value) => {
                            consumed = values.byte_offset();
                            if sender.unbounded_send(value).is_err() {
                                return;
                            }
                        }
                        // Cut off mid-value: not an error, just not all here yet.
                        Err(error) if error.is_eof() => break,
                        Err(error) => {
                            log::warn!("skipping an unreadable event: {error}");
                            // Everything up to here is unusable. Dropping the
                            // whole buffer risks eating a good value, but keeping
                            // it means re-reading the same bad bytes forever.
                            consumed = buffer.len();
                            break;
                        }
                    }
                }
            }
            buffer.drain(..consumed);
        }
    };

    // Driven by whoever polls the stream: the pump future is folded into it, so
    // no executor handle is needed here and nothing runs until somebody reads.
    let stream = futures::stream::select(
        receiver,
        futures::stream::once(pump).filter_map(|()| async { None }),
    );
    Some(stream.boxed())
}

/// The longest line kept whole. A process that prints without a newline would
/// otherwise grow the buffer for as long as it runs.
pub(crate) const MAX_LINE_BYTES: usize = 64 * 1024;

/// Takes every complete line out of `pending`, leaving the unfinished tail.
///
/// Decoded line by line rather than chunk by chunk, so a character the pipe
/// split across two reads arrives whole. A tail longer than `max_line_bytes`
/// with no newline is handed over as a line of its own.
pub(crate) fn take_complete_lines(pending: &mut Vec<u8>, max_line_bytes: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut start = 0;
    loop {
        let rest = &pending[start..];
        match rest.iter().position(|byte| *byte == b'\n') {
            Some(end) if end <= max_line_bytes => {
                let line = rest[..end].strip_suffix(b"\r").unwrap_or(&rest[..end]);
                lines.push(String::from_utf8_lossy(line).into_owned());
                start += end + 1;
            }
            _ if rest.len() > max_line_bytes => {
                let cut = character_boundary_at_or_before(rest, max_line_bytes);
                lines.push(String::from_utf8_lossy(&rest[..cut]).into_owned());
                start += cut;
            }
            _ => break,
        }
    }
    pending.drain(..start);
    lines
}

/// The largest cut point at or before `limit` that does not fall inside a
/// UTF-8 character, so a line cut at the cap does not end in a replacement
/// character and start the next one with another. `limit` itself when `bytes`
/// is not valid UTF-8 there, so a stream of garbage still moves forward.
/// `limit` is below `bytes.len()`.
fn character_boundary_at_or_before(bytes: &[u8], limit: usize) -> usize {
    let is_continuation = |byte: u8| byte & 0b1100_0000 == 0b1000_0000;
    // A character is at most four bytes, so at most three continuation bytes.
    let floor = limit.saturating_sub(3).max(1);
    let mut cut = limit;
    while cut > floor && is_continuation(bytes[cut]) {
        cut -= 1;
    }
    if is_continuation(bytes[cut]) {
        limit
    } else {
        cut
    }
}

/// How many lines may wait between the reader and whoever drains the stream.
/// Bounded, so a view that stops reading makes the process wait at its pipe
/// rather than this buffer grow.
const LINE_CHANNEL_CAPACITY: usize = 1024;

/// Spawns `command` and streams the lines it prints on stdout and stderr, in
/// the order they arrive. `docker logs` replays a container's stderr on its
/// own stderr, so reading only stdout would lose every error line.
///
/// The process dies when the stream is dropped, as with [`json_values`].
pub(crate) fn text_lines(mut command: Command) -> Option<BoxStream<'static, String>> {
    command.stdout(Stdio::piped());
    command.stderr(Stdio::piped());
    command.kill_on_drop(true);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            log::warn!("could not start a log stream: {error}");
            return None;
        }
    };
    let stdout = child.stdout.take()?;
    let stderr = child.stderr.take()?;
    let reaped = Reaped(child);
    let (sender, receiver) = mpsc::channel::<String>(LINE_CHANNEL_CAPACITY);

    let pump = async move {
        let _reaped = reaped;
        futures::future::join(
            pump_lines(stdout, sender.clone()),
            pump_lines(stderr, sender),
        )
        .await;
    };
    let stream = futures::stream::select(
        receiver,
        futures::stream::once(pump).filter_map(|()| async { None }),
    );
    Some(stream.boxed())
}

async fn pump_lines(mut reader: impl futures::AsyncRead + Unpin, mut sender: mpsc::Sender<String>) {
    use futures::SinkExt as _;
    let mut pending = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let read = match reader.read(&mut chunk).await {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) => {
                log::debug!("log stream ended: {error}");
                break;
            }
        };
        pending.extend_from_slice(&chunk[..read]);
        for line in take_complete_lines(&mut pending, MAX_LINE_BYTES) {
            if sender.send(line).await.is_err() {
                return;
            }
        }
    }
    if !pending.is_empty()
        && sender
            .send(String::from_utf8_lossy(&pending).into_owned())
            .await
            .is_err()
    {
        log::debug!("log stream closed before its last line");
    }
}
