use std::{collections::VecDeque, sync::Arc, time::Instant};

use anyhow::{Result, anyhow};
use futures::{AsyncReadExt as _, AsyncWriteExt as _, FutureExt as _, future::BoxFuture};
use gpui::{AppContext as _, Entity, Task, TestAppContext};
use parking_lot::Mutex;
use proto::EnvelopedMessage;
use rpc::{AnyProtoClient, ProtoClient, ProtoMessageHandlerSet, TypedEnvelope};

use super::*;

/// What this side sent to the other machine.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Sent {
    Input {
        process_id: u64,
        data: Vec<u8>,
        close: bool,
    },
    Kill(u64),
}

/// The other machine, played by the test: it answers requests with whatever
/// was queued, and records what was sent to it.
#[derive(Default)]
pub(crate) struct FakeHost {
    sent: Mutex<Vec<Sent>>,
    requests: Mutex<Vec<&'static str>>,
    answers: Mutex<VecDeque<BoxFuture<'static, Result<proto::Envelope>>>>,
    handlers: Mutex<ProtoMessageHandlerSet>,
}

impl FakeHost {
    pub(crate) fn client(self: &Arc<Self>) -> AnyProtoClient {
        AnyProtoClient::new(self.clone())
    }

    pub(crate) fn answer(&self, answer: BoxFuture<'static, Result<proto::Envelope>>) {
        self.answers.lock().push_back(answer);
    }

    pub(crate) fn answer_ok(&self) {
        self.answer(futures::future::ready(Ok(proto::Ack {}.into_envelope(0, None, None))).boxed());
    }

    pub(crate) fn answer_err(&self, message: &'static str) {
        self.answer(futures::future::ready(Err(anyhow!(message))).boxed());
    }

    pub(crate) fn answer_never(&self) {
        self.answer(futures::future::pending().boxed());
    }

    pub(crate) fn sent(&self) -> parking_lot::MutexGuard<'_, Vec<Sent>> {
        self.sent.lock()
    }

    pub(crate) fn kills(&self) -> Vec<u64> {
        self.sent
            .lock()
            .iter()
            .filter_map(|sent| match sent {
                Sent::Kill(process_id) => Some(*process_id),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn request_count(&self) -> usize {
        self.requests.lock().len()
    }

    /// A message from the other machine arriving here.
    pub(crate) async fn deliver<T: EnvelopedMessage>(
        self: &Arc<Self>,
        message: T,
        cx: &TestAppContext,
    ) {
        let envelope = TypedEnvelope {
            sender_id: proto::REMOTE_SERVER_PEER_ID,
            original_sender_id: None,
            message_id: 0,
            payload: message,
            received_at: Instant::now(),
        };
        let handling = ProtoMessageHandlerSet::handle_message(
            &self.handlers,
            Box::new(envelope),
            self.client(),
            cx.to_async(),
        );
        if let Some(handling) = handling {
            handling.await.unwrap();
        }
    }
}

impl ProtoClient for FakeHost {
    fn request(
        &self,
        _envelope: proto::Envelope,
        request_type: &'static str,
    ) -> BoxFuture<'static, Result<proto::Envelope>> {
        self.requests.lock().push(request_type);
        self.answers.lock().pop_front().unwrap_or_else(|| {
            futures::future::ready(Err(anyhow!("nothing to answer with"))).boxed()
        })
    }

    fn send(&self, envelope: proto::Envelope, _message_type: &'static str) -> Result<()> {
        if let Some(kill) = proto::KillHostProcess::from_envelope(envelope.clone()) {
            self.sent.lock().push(Sent::Kill(kill.process_id));
        } else if let Some(input) = proto::HostProcessInput::from_envelope(envelope) {
            self.sent.lock().push(Sent::Input {
                process_id: input.process_id,
                data: input.data,
                close: input.close,
            });
        }
        Ok(())
    }

    fn send_response(&self, _envelope: proto::Envelope, _message_type: &'static str) -> Result<()> {
        Ok(())
    }

    fn message_handler_set(&self) -> &Mutex<ProtoMessageHandlerSet> {
        &self.handlers
    }

    fn is_via_collab(&self) -> bool {
        false
    }

    fn has_wsl_interop(&self) -> bool {
        false
    }
}

pub(crate) fn setup(cx: &mut TestAppContext) -> (Arc<FakeHost>, Entity<HostProcesses>) {
    let host = Arc::new(FakeHost::default());
    let client = host.client();
    // Numbered from 0 so that the tests can name the processes they start.
    let processes = cx.new(|cx| HostProcesses::starting_at(client, 0, cx));
    (host, processes)
}

fn spawn(processes: &Entity<HostProcesses>, cx: &mut TestAppContext) -> Task<Result<HostProcess>> {
    processes.update(cx, |processes, cx| {
        processes.spawn(
            "server".to_string(),
            Vec::new(),
            Default::default(),
            None,
            cx,
        )
    })
}

fn running_count(processes: &Entity<HostProcesses>, cx: &TestAppContext) -> usize {
    processes.read_with(cx, |processes, _| processes.running.lock().len())
}

fn output(process_id: u64, data: &[u8], stderr: bool) -> proto::HostProcessOutput {
    proto::HostProcessOutput {
        project_id: proto::REMOTE_SERVER_PROJECT_ID,
        process_id,
        data: data.to_vec(),
        stderr,
    }
}

fn exited(process_id: u64, code: Option<i32>) -> proto::HostProcessExited {
    proto::HostProcessExited {
        project_id: proto::REMOTE_SERVER_PROJECT_ID,
        process_id,
        code,
    }
}

#[gpui::test]
async fn output_then_exit_reaches_both_streams_and_the_exit_code(cx: &mut TestAppContext) {
    let (host, processes) = setup(cx);
    host.answer_ok();
    let spawned = spawn(&processes, cx);
    cx.run_until_parked();
    let mut process = spawned.await.unwrap();

    host.deliver(output(0, b"out", false), cx).await;
    host.deliver(output(0, b"err", true), cx).await;
    host.deliver(exited(0, Some(3)), cx).await;

    let mut stdout = Vec::new();
    process.stdout.read_to_end(&mut stdout).await.unwrap();
    assert_eq!(stdout, b"out");
    let mut stderr = Vec::new();
    process.stderr.read_to_end(&mut stderr).await.unwrap();
    assert_eq!(stderr, b"err");
    assert_eq!(process.exited.await.unwrap(), Some(3));
    assert_eq!(running_count(&processes, cx), 0);
}

#[gpui::test]
async fn an_exit_with_no_output_ends_the_streams_empty(cx: &mut TestAppContext) {
    let (host, processes) = setup(cx);
    host.answer_ok();
    let spawned = spawn(&processes, cx);
    cx.run_until_parked();
    let mut process = spawned.await.unwrap();

    host.deliver(exited(0, None), cx).await;

    let mut rest = Vec::new();
    process.stdout.read_to_end(&mut rest).await.unwrap();
    process.stderr.read_to_end(&mut rest).await.unwrap();
    assert!(rest.is_empty());
    assert_eq!(process.exited.await.unwrap(), None);
    assert_eq!(running_count(&processes, cx), 0);
}

#[gpui::test]
async fn a_failed_spawn_leaves_no_entry_behind(cx: &mut TestAppContext) {
    let (host, processes) = setup(cx);
    host.answer_err("no such command");
    let spawned = spawn(&processes, cx);
    cx.run_until_parked();
    assert!(spawned.await.is_err());
    assert_eq!(running_count(&processes, cx), 0);
}

#[gpui::test]
async fn cancelling_a_spawn_kills_what_it_started_and_forgets_it(cx: &mut TestAppContext) {
    let (host, processes) = setup(cx);
    host.answer_never();
    let spawned = spawn(&processes, cx);
    cx.run_until_parked();
    assert_eq!(host.request_count(), 1);
    assert_eq!(running_count(&processes, cx), 1);

    drop(spawned);
    cx.run_until_parked();
    assert_eq!(host.kills(), vec![0]);
    assert_eq!(running_count(&processes, cx), 0);
}

#[gpui::test]
async fn dropping_the_input_kills_the_process_unless_it_was_closed(cx: &mut TestAppContext) {
    let (host, processes) = setup(cx);
    host.answer_ok();
    host.answer_ok();
    let first = spawn(&processes, cx);
    let second = spawn(&processes, cx);
    cx.run_until_parked();
    let (mut closed, open) = (first.await.unwrap(), second.await.unwrap());

    closed.stdin.close().await.unwrap();
    drop(closed.stdin);
    assert!(
        host.kills().is_empty(),
        "a closed input is the process's cue to finish, not to be killed"
    );
    assert_eq!(
        *host.sent(),
        vec![Sent::Input {
            process_id: 0,
            data: Vec::new(),
            close: true
        }]
    );

    drop(open.stdin);
    assert_eq!(host.kills(), vec![1]);
}

#[gpui::test]
async fn output_nobody_reads_is_capped(cx: &mut TestAppContext) {
    let (host, processes) = setup(cx);
    host.answer_ok();
    let spawned = spawn(&processes, cx);
    cx.run_until_parked();
    let mut process = spawned.await.unwrap();

    let chunk = vec![b'x'; 512 * 1024];
    for _ in 0..40 {
        host.deliver(output(0, &chunk, false), cx).await;
    }
    assert_eq!(host.kills(), vec![0], "a flood is stopped at its source");
    assert_eq!(running_count(&processes, cx), 0);

    let mut read = Vec::new();
    let ended = process.stdout.read_to_end(&mut read).await;
    assert!(ended.is_err(), "the stream says it was cut off");
    assert!(read.len() < 40 * chunk.len());
}

#[gpui::test]
async fn a_late_message_about_an_earlier_sessions_process_does_not_reach_a_later_one(
    cx: &mut TestAppContext,
) {
    // The other machine queues its messages while nothing is connected, so what
    // it said about a process of a session that ended reaches the next one.
    let earlier = Arc::new(FakeHost::default());
    let earlier_processes = cx.new(|cx| HostProcesses::new(earlier.client(), cx));
    let earlier_id = earlier_processes.read_with(cx, |processes, _| processes.next_id);
    let later = Arc::new(FakeHost::default());
    let later_processes = cx.new(|cx| HostProcesses::new(later.client(), cx));
    let later_id = later_processes.read_with(cx, |processes, _| processes.next_id);
    later.answer_ok();
    let spawned = spawn(&later_processes, cx);
    cx.run_until_parked();
    let mut process = spawned.await.unwrap();

    later.deliver(output(earlier_id, b"stale", false), cx).await;
    later.deliver(exited(earlier_id, Some(1)), cx).await;
    assert_eq!(
        running_count(&later_processes, cx),
        1,
        "a stale exit ended a process of the later session"
    );

    later.deliver(output(later_id, b"fresh", false), cx).await;
    later.deliver(exited(later_id, Some(0)), cx).await;
    let mut stdout = Vec::new();
    process.stdout.read_to_end(&mut stdout).await.unwrap();
    assert_eq!(stdout, b"fresh");
    assert_eq!(process.exited.await.unwrap(), Some(0));
}
