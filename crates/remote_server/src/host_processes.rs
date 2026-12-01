//! Processes started here for the machine on the other end of the connection,
//! with their standard streams carried as messages: language servers and debug
//! adapters it talks to while its code is copied here.
//!
//! Whoever holds the connection can run any command here, read any file this
//! user can read and reach any port on this machine's loopback: pairing two
//! machines grants shell-level access, the same trust a terminal on this
//! machine already gives. The limits below keep a misbehaving peer from
//! exhausting this machine, not from using it.
//!
//! Each process lives no longer than the connection: [`HostProcesses::kill_all`]
//! ends every process in the table when the project server stops or its
//! connection closes, and dropping the table does the same. The tasks carrying
//! a process hold the table only weakly, so they cannot keep it alive.

use std::{
    collections::{HashMap, HashSet},
    path::{Component, Path, PathBuf},
    sync::{
        Arc, Weak,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};

use anyhow::{Context as _, Result};
use futures::{
    AsyncReadExt as _, AsyncWriteExt as _, FutureExt as _, StreamExt as _,
    channel::{mpsc, oneshot},
};
use gpui::{AsyncApp, BackgroundExecutor, Entity, Task};
use rpc::{AnyProtoClient, TypedEnvelope};
use util::ResultExt as _;

use crate::headless_project::HeadlessProject;

/// Larger reads are split, so no single message grows without bound.
const READ_CHUNK: usize = 64 * 1024;
/// How long output may keep arriving after a process exits: a child it left
/// behind can hold its pipes open, and must not keep its end from being told.
const OUTPUT_GRACE: Duration = Duration::from_secs(5);
/// How long a connection to a port here may take before it is given up on.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Processes and connections a session may have at once.
const MAX_LIVE_PROCESSES: usize = 64;
/// Input a process may leave unread before it is stopped: the other machine
/// is told nothing of how much this one has taken, so a process that never
/// reads would otherwise hold everything sent to it in memory.
const MAX_QUEUED_INPUT_BYTES: usize = 16 * 1024 * 1024;

struct HostProcess {
    /// Which run of this id the entry is, so a run that ended late never
    /// removes a newer one that reused the id.
    generation: u64,
    input: mpsc::UnboundedSender<Input>,
    queued_input_bytes: Arc<AtomicUsize>,
    /// The operating system's id of a process started here, for ending the
    /// processes it started in turn.
    system_id: Option<u32>,
    _kill: oneshot::Sender<()>,
}

enum Input {
    Data(Vec<u8>),
    Close,
}

#[derive(Default)]
pub(crate) struct HostProcesses {
    processes: parking_lot::Mutex<HashMap<u64, HostProcess>>,
    next_generation: AtomicU64,
}

type Reader = Box<dyn futures::AsyncRead + Unpin + Send>;
type Writer = Box<dyn futures::AsyncWrite + Unpin + Send>;

/// What a process or connection is made of, as [`HostProcesses::register`]
/// carries it.
struct Streams {
    stdin: Writer,
    /// Each with whether it is the error stream.
    readers: Vec<(Reader, bool)>,
    /// Resolves with the exit code, `None` when there is none.
    finished: futures::future::BoxFuture<'static, Option<i32>>,
    /// Ends what is carried early, before its handle is dropped.
    stop: Box<dyn FnOnce() + Send>,
    /// A connection is over when the other end closes it; a process when it exits.
    ends_with_output: bool,
    system_id: Option<u32>,
}

impl HostProcesses {
    pub(crate) async fn spawn(
        self: &Arc<Self>,
        request: proto::SpawnHostProcess,
        session: AnyProtoClient,
        executor: &BackgroundExecutor,
    ) -> Result<()> {
        let process_id = request.process_id;
        self.ensure_room(process_id)?;
        let mut command = util::command::new_command(&request.command);
        command
            .args(&request.args)
            .envs(&request.env)
            .stdin(util::command::Stdio::piped())
            .stdout(util::command::Stdio::piped())
            .stderr(util::command::Stdio::piped())
            .kill_on_drop(true);
        if !request.cwd.is_empty() {
            command.current_dir(PathBuf::from(&request.cwd));
        }
        // Starting a process can take a while, and must not hold up everything
        // else this server is doing.
        let mut child = executor
            .spawn(async move { command.spawn() })
            .await
            .with_context(|| format!("starting {}", request.command))?;
        let system_id = child.id();
        let stdin = child
            .stdin
            .take()
            .context("the process has standard input")?;
        let stdout = child
            .stdout
            .take()
            .context("the process has standard output")?;
        let stderr = child
            .stderr
            .take()
            .context("the process has standard error")?;
        self.register(
            process_id,
            Streams {
                stdin: Box::new(stdin),
                readers: vec![(Box::new(stdout), false), (Box::new(stderr), true)],
                finished: async move { child.status().await.ok().and_then(|status| status.code()) }
                    .boxed(),
                // The process itself is ended by dropping the child, which
                // `kill_on_drop` turns into a kill; what it started is not.
                stop: Box::new(move || kill_process_trees(&[system_id], false)),
                ends_with_output: false,
                system_id: Some(system_id),
            },
            session,
            executor,
        )
    }

    /// Connects to `port` on this machine's loopback for the other machine,
    /// carried the way a process's streams are.
    async fn connect_port(
        self: &Arc<Self>,
        request: proto::ConnectHostPort,
        session: AnyProtoClient,
        executor: &BackgroundExecutor,
    ) -> Result<()> {
        let process_id = request.process_id;
        self.ensure_room(process_id)?;
        let port = u16::try_from(request.port).context("not a port number")?;
        let stream = futures::select_biased! {
            stream = connect_to_loopback(port).fuse() => {
                stream.with_context(|| format!("connecting to port {port} here"))?
            }
            _ = executor.timer(CONNECT_TIMEOUT).fuse() => {
                anyhow::bail!("connecting to port {port} here took longer than {CONNECT_TIMEOUT:?}")
            }
        };
        let shutdown = stream.clone();
        self.register(
            process_id,
            Streams {
                stdin: Box::new(stream.clone()),
                readers: vec![(Box::new(stream), false)],
                finished: futures::future::pending().boxed(),
                stop: Box::new(move || {
                    shutdown.shutdown(std::net::Shutdown::Both).log_err();
                }),
                ends_with_output: true,
                system_id: None,
            },
            session,
            executor,
        )
    }

    /// Whether `process_id` could be taken now. Checked again when it is, since
    /// the answer can change while a process is being started.
    fn ensure_room(&self, process_id: u64) -> Result<()> {
        let processes = self.processes.lock();
        anyhow::ensure!(
            !processes.contains_key(&process_id),
            "process {process_id} is already running"
        );
        anyhow::ensure!(
            processes.len() < MAX_LIVE_PROCESSES,
            "{MAX_LIVE_PROCESSES} processes and connections are already running here"
        );
        Ok(())
    }

    /// Carries a process's or a connection's streams until it ends: `finished`
    /// resolves with its exit code, or, with `ends_with_output`, the end of its
    /// output ends it; `stop` ends it early. Its end is sent after everything it
    /// wrote, or after [`OUTPUT_GRACE`] when something keeps the output open.
    fn register(
        self: &Arc<Self>,
        process_id: u64,
        streams: Streams,
        session: AnyProtoClient,
        executor: &BackgroundExecutor,
    ) -> Result<()> {
        let Streams {
            mut stdin,
            readers,
            finished,
            stop,
            ends_with_output,
            system_id,
        } = streams;
        let (input, mut inputs) = mpsc::unbounded::<Input>();
        let (kill, killed) = oneshot::channel::<()>();
        let queued_input_bytes = Arc::new(AtomicUsize::new(0));
        let generation = self.next_generation.fetch_add(1, Ordering::Relaxed);
        {
            let mut processes = self.processes.lock();
            anyhow::ensure!(
                !processes.contains_key(&process_id),
                "process {process_id} is already running"
            );
            anyhow::ensure!(
                processes.len() < MAX_LIVE_PROCESSES,
                "{MAX_LIVE_PROCESSES} processes and connections are already running here"
            );
            processes.insert(
                process_id,
                HostProcess {
                    generation,
                    input,
                    queued_input_bytes: queued_input_bytes.clone(),
                    system_id,
                    _kill: kill,
                },
            );
        }

        executor
            .spawn(async move {
                while let Some(input) = inputs.next().await {
                    let written = match input {
                        Input::Data(data) => {
                            let written = stdin.write_all(&data).await.and(stdin.flush().await);
                            queued_input_bytes.fetch_sub(data.len(), Ordering::Relaxed);
                            written
                        }
                        Input::Close => break,
                    };
                    if written.is_err() {
                        break;
                    }
                }
                stdin.close().await.ok();
            })
            .detach();
        let (output_ended, outputs_ended) = mpsc::unbounded::<()>();
        let output_count = readers.len();
        // Held by the task below, so that ending the process ends them too.
        let output_tasks: Vec<Task<()>> = readers
            .into_iter()
            .map(|(reader, is_stderr)| {
                let session = session.clone();
                let output_ended = output_ended.clone();
                executor.spawn(async move {
                    forward_output(reader, is_stderr, process_id, session).await;
                    output_ended.unbounded_send(()).ok();
                })
            })
            .collect();
        drop(output_ended);
        let table = Arc::downgrade(self);
        let timers = executor.clone();
        executor
            .spawn(async move {
                let mut finished = finished.fuse();
                let mut killed = killed.fuse();
                let mut output_done = outputs_ended.take(output_count).collect::<Vec<_>>().fuse();
                let mut output_is_done = false;
                let code = loop {
                    futures::select_biased! {
                        code = finished => break code,
                        // Asked to stop, or the table that owns it is gone.
                        _ = killed => {
                            stop();
                            break None;
                        }
                        _ = output_done => {
                            output_is_done = true;
                            if ends_with_output {
                                break None;
                            }
                        }
                    }
                };
                // A process stopped early is killed now, by dropping it, so its
                // pipes close and the wait for its output below ends at once.
                drop(finished);
                if !output_is_done {
                    futures::select_biased! {
                        _ = output_done => {}
                        _ = timers.timer(OUTPUT_GRACE).fuse() => {}
                    }
                }
                // Whatever is still read after this is not wanted: its end is
                // about to be told, and output must not follow that.
                drop(output_tasks);
                remove_if_same(&table, process_id, generation);
                session
                    .send(proto::HostProcessExited {
                        project_id: proto::REMOTE_SERVER_PROJECT_ID,
                        process_id,
                        code,
                    })
                    .log_err();
            })
            .detach();
        Ok(())
    }

    fn input(&self, process_id: u64, input: Input) {
        let processes = self.processes.lock();
        let Some(process) = processes.get(&process_id) else {
            return;
        };
        if let Input::Data(data) = &input {
            let queued = process
                .queued_input_bytes
                .fetch_add(data.len(), Ordering::Relaxed)
                + data.len();
            if queued > MAX_QUEUED_INPUT_BYTES {
                drop(processes);
                log::warn!(
                    "process {process_id} has not read {queued} bytes sent to it. stopping it"
                );
                self.kill(process_id);
                return;
            }
        }
        process.input.unbounded_send(input).ok();
    }

    fn kill(&self, process_id: u64) {
        // Dropping the process's entry drops its kill switch.
        self.processes.lock().remove(&process_id);
    }

    /// Ends every process and connection now, with what each process started.
    /// Called when the server stops or the connection to the other machine
    /// closes: nothing of an old connection may keep a new one's ids taken. The
    /// other machine numbers a new connection's processes from ids no earlier
    /// one used, so what an ended process still says, queued for the next
    /// connection, names nothing there.
    pub(crate) fn kill_all(&self) {
        let entries: Vec<HostProcess> = self
            .processes
            .lock()
            .drain()
            .map(|(_, process)| process)
            .collect();
        let system_ids: Vec<u32> = entries
            .iter()
            .filter_map(|process| process.system_id)
            .collect();
        kill_process_trees(&system_ids, true);
    }
}

impl Drop for HostProcesses {
    fn drop(&mut self) {
        self.kill_all();
    }
}

/// Kills every process that descends from `roots`, which are processes this
/// server started; the roots too with `include_roots`. A group of processes
/// would be ended in one step, but a process started through
/// `util::command` cannot be put in one on every platform, so the tree is
/// walked instead: a process that already outlived its parent is out of reach.
fn kill_process_trees(roots: &[u32], include_roots: bool) {
    if roots.is_empty() {
        return;
    }
    let system = sysinfo::System::new_with_specifics(
        sysinfo::RefreshKind::nothing().with_processes(sysinfo::ProcessRefreshKind::nothing()),
    );
    let mut children: HashMap<sysinfo::Pid, Vec<sysinfo::Pid>> = HashMap::new();
    for (pid, process) in system.processes() {
        if let Some(parent) = process.parent() {
            children.entry(parent).or_default().push(*pid);
        }
    }
    let own = sysinfo::Pid::from_u32(std::process::id());
    let mut visited = HashSet::new();
    let mut doomed = Vec::new();
    let mut pending = Vec::new();
    for root in roots {
        let root = sysinfo::Pid::from_u32(*root);
        // An id that no longer names a child of this server was handed to
        // something else once its process was collected.
        let is_own_child = system
            .process(root)
            .is_some_and(|process| process.parent() == Some(own));
        if is_own_child {
            if include_roots {
                doomed.push(root);
            }
            pending.push(root);
        }
    }
    while let Some(pid) = pending.pop() {
        for child in children.get(&pid).into_iter().flatten() {
            if visited.insert(*child) {
                doomed.push(*child);
                pending.push(*child);
            }
        }
    }
    for pid in doomed {
        if let Some(process) = system.process(pid) {
            process.kill();
        }
    }
}

/// Only this machine's own loopback: the connection reaches servers the other
/// machine started here, never other hosts on this network. A server bound to
/// `localhost` listens on either family depending on the machine, so IPv6 is
/// tried when IPv4 is refused; the IPv4 error is the one reported, since it is
/// the one that says nothing listens there.
async fn connect_to_loopback(port: u16) -> std::io::Result<smol::net::TcpStream> {
    let ipv4 = std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, port));
    let ipv6 = std::net::SocketAddr::from((std::net::Ipv6Addr::LOCALHOST, port));
    match smol::net::TcpStream::connect(ipv4).await {
        Ok(stream) => Ok(stream),
        Err(error) => smol::net::TcpStream::connect(ipv6).await.map_err(|_| error),
    }
}

fn remove_if_same(table: &Weak<HostProcesses>, process_id: u64, generation: u64) {
    let Some(table) = table.upgrade() else {
        return;
    };
    let mut processes = table.processes.lock();
    if processes
        .get(&process_id)
        .is_some_and(|process| process.generation == generation)
    {
        processes.remove(&process_id);
    }
}

async fn forward_output(
    mut reader: Box<dyn futures::AsyncRead + Unpin + Send>,
    is_stderr: bool,
    process_id: u64,
    session: AnyProtoClient,
) {
    let mut buffer = vec![0; READ_CHUNK];
    loop {
        let read = match reader.read(&mut buffer).await {
            Ok(0) | Err(_) => return,
            Ok(read) => read,
        };
        let sent = session.send(proto::HostProcessOutput {
            project_id: proto::REMOTE_SERVER_PROJECT_ID,
            process_id,
            data: buffer[..read].to_vec(),
            stderr: is_stderr,
        });
        if sent.is_err() {
            return;
        }
    }
}

fn processes(
    this: &Entity<HeadlessProject>,
    cx: &AsyncApp,
) -> (Arc<HostProcesses>, AnyProtoClient) {
    this.read_with(cx, |this, _| {
        (this.host_processes.clone(), this.session.clone())
    })
}

pub(crate) async fn handle_spawn_host_process(
    this: Entity<HeadlessProject>,
    envelope: TypedEnvelope<proto::SpawnHostProcess>,
    cx: AsyncApp,
) -> Result<proto::Ack> {
    let (processes, session) = processes(&this, &cx);
    processes
        .spawn(envelope.payload, session, cx.background_executor())
        .await?;
    Ok(proto::Ack {})
}

pub(crate) async fn handle_host_process_input(
    this: Entity<HeadlessProject>,
    envelope: TypedEnvelope<proto::HostProcessInput>,
    cx: AsyncApp,
) -> Result<()> {
    let (processes, _) = processes(&this, &cx);
    let message = envelope.payload;
    if !message.data.is_empty() {
        processes.input(message.process_id, Input::Data(message.data));
    }
    if message.close {
        processes.input(message.process_id, Input::Close);
    }
    Ok(())
}

pub(crate) async fn handle_kill_host_process(
    this: Entity<HeadlessProject>,
    envelope: TypedEnvelope<proto::KillHostProcess>,
    cx: AsyncApp,
) -> Result<()> {
    let (processes, _) = processes(&this, &cx);
    processes.kill(envelope.payload.process_id);
    Ok(())
}

/// A file larger than this is not sent: it is no source a person reads.
const MAX_HOST_FILE_BYTES: u64 = 16 * 1024 * 1024;

pub(crate) async fn handle_read_host_file(
    this: Entity<HeadlessProject>,
    envelope: TypedEnvelope<proto::ReadHostFile>,
    cx: AsyncApp,
) -> Result<proto::ReadHostFileResponse> {
    let fs = this.read_with(&cx, |this, _| this.fs.clone());
    let path = PathBuf::from(&envelope.payload.path);
    anyhow::ensure!(
        is_local_absolute(&path),
        "not an absolute path on this machine: {}",
        path.display()
    );
    let metadata = fs
        .metadata(&path)
        .await?
        .with_context(|| format!("{} does not exist", path.display()))?;
    // Devices and pipes report no size and never end.
    anyhow::ensure!(
        metadata.is_regular_file && !metadata.is_dir && metadata.len <= MAX_HOST_FILE_BYTES,
        "{} is not a file small enough to send",
        path.display()
    );
    let reader = fs.open_sync(&path).await?;
    let content: Vec<u8> = cx
        .background_executor()
        .spawn(async move {
            let mut content = Vec::new();
            // A file that grew since it was measured is cut off rather than read whole.
            std::io::Read::read_to_end(
                &mut std::io::Read::take(reader, MAX_HOST_FILE_BYTES + 1),
                &mut content,
            )?;
            anyhow::Ok(content)
        })
        .await?;
    anyhow::ensure!(
        content.len() as u64 <= MAX_HOST_FILE_BYTES,
        "{} grew past the size that is sent",
        path.display()
    );
    Ok(proto::ReadHostFileResponse { content })
}

/// An absolute path to this machine's own disks: a network share would make
/// this machine connect out, with its credentials, to wherever it names.
fn is_local_absolute(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    match path.components().next() {
        Some(Component::Prefix(prefix)) => matches!(
            prefix.kind(),
            std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)
        ),
        _ => true,
    }
}

pub(crate) async fn handle_connect_host_port(
    this: Entity<HeadlessProject>,
    envelope: TypedEnvelope<proto::ConnectHostPort>,
    cx: AsyncApp,
) -> Result<proto::Ack> {
    let (processes, session) = processes(&this, &cx);
    processes
        .connect_port(envelope.payload, session, cx.background_executor())
        .await?;
    Ok(proto::Ack {})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_absolute_paths_on_this_machines_own_disks_are_read() {
        for refused in [
            "",
            "note.txt",
            "relative/note.txt",
            "./note.txt",
            "../note.txt",
        ] {
            assert!(!is_local_absolute(Path::new(refused)), "{refused:?}");
        }
        #[cfg(unix)]
        for kept in ["/", "/code/note.txt", "/etc/hosts"] {
            assert!(is_local_absolute(Path::new(kept)), "{kept:?}");
        }
        #[cfg(windows)]
        {
            for kept in [r"C:\code\note.txt", r"\\?\C:\code\note.txt"] {
                assert!(is_local_absolute(Path::new(kept)), "{kept:?}");
            }
            for refused in [
                r"\\server\share\note.txt",
                r"\\?\UNC\server\share\note.txt",
                r"\\.\pipe\name",
                r"\code\note.txt",
                r"C:note.txt",
            ] {
                assert!(!is_local_absolute(Path::new(refused)), "{refused:?}");
            }
        }
    }
}
