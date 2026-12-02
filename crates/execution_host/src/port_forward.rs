//! Reaching a server that runs on the other machine -- a dev server, a debug
//! adapter listening for its client -- at a port of this machine's loopback.

use std::{
    collections::HashMap,
    net::{Ipv6Addr, SocketAddr},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use anyhow::{Context as _, Result};
use futures::{AsyncReadExt as _, AsyncWriteExt as _, FutureExt as _, io};
use gpui::{AppContext as _, AsyncApp, Context, Entity, Task};

use crate::{HostProcess, HostProcesses};

/// How many connections one forward carries at a time: each one is a
/// connection and a task on the other machine, and anything on this one that
/// can reach the loopback can open them.
const MAX_CONNECTIONS: usize = 64;
/// How long a forward with no connection waits for the next before it closes.
const IDLE_CLOSE: Duration = Duration::from_secs(10 * 60);

/// The ports of one session forwarded here: the port there to the port here.
pub struct PortForwards {
    processes: Entity<HostProcesses>,
    forwards: HashMap<u16, (u16, Task<()>)>,
}

impl PortForwards {
    pub fn new(processes: Entity<HostProcesses>) -> Self {
        Self {
            processes,
            forwards: HashMap::default(),
        }
    }

    /// The port here that reaches `remote_port` there: the same number when
    /// nothing here is using it, another the system picks when something is.
    /// Dropping `PortForwards` closes every forward; one that nobody connects
    /// to for a while closes itself.
    pub fn forward(&mut self, remote_port: u16, cx: &mut Context<Self>) -> Task<Result<u16>> {
        if let Some((local_port, _)) = self.forwards.get(&remote_port) {
            return Task::ready(Ok(*local_port));
        }
        let (listener, local_port) = match bind_loopback(remote_port) {
            Ok(bound) => bound,
            Err(error) => return Task::ready(Err(error)),
        };
        let processes = self.processes.clone();
        let connections = Arc::new(AtomicUsize::new(0));
        let accepting = cx.spawn(async move |this, cx| {
            loop {
                let accepted = futures::select_biased! {
                    accepted = listener.accept().fuse() => accepted,
                    _ = cx.background_executor().timer(IDLE_CLOSE).fuse() => {
                        if connections.load(Ordering::Relaxed) == 0 {
                            break;
                        }
                        continue;
                    }
                };
                let connection = match accepted {
                    Ok((connection, _)) => connection,
                    Err(error) => {
                        log::warn!("accepting for port {remote_port} failed: {error}");
                        break;
                    }
                };
                if connections.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
                    log::warn!(
                        "port {remote_port} already has {MAX_CONNECTIONS} connections; refusing another"
                    );
                    continue;
                }
                let live = Live::new(connections.clone());
                let opening =
                    processes.update(cx, |processes, cx| processes.connect_port(remote_port, cx));
                cx.spawn(async move |cx| {
                    let _live = live;
                    if let Err(error) = carry(connection, opening, cx).await {
                        log::warn!("forwarding port {remote_port} failed: {error:#}");
                    }
                })
                .detach();
            }
            // A forward that ended is no longer one to hand out.
            this.update(cx, |this, _| this.forwards.remove(&remote_port))
                .ok();
        });
        self.forwards.insert(remote_port, (local_port, accepting));
        Task::ready(Ok(local_port))
    }
}

/// One connection being carried, counted until it is dropped.
struct Live(Arc<AtomicUsize>);

impl Live {
    fn new(count: Arc<AtomicUsize>) -> Self {
        count.fetch_add(1, Ordering::Relaxed);
        Self(count)
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

fn bind_loopback(preferred: u16) -> Result<(smol::net::TcpListener, u16)> {
    // Only this machine's loopback: nothing else on its network can use a forward.
    let loopback =
        |port: u16| std::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port)));
    let listener = if is_served_here(preferred) {
        loopback(0)
    } else {
        loopback(preferred).or_else(|_| loopback(0))
    }
    .context("opening a port on this machine")?;
    let port = listener.local_addr()?.port();
    Ok((smol::net::TcpListener::try_from(listener)?, port))
}

/// Whether something here already listens on `port` on an address other than
/// the one a forward binds. A server on every address does: binding the
/// loopback address of the same port would win over it for everything on this
/// machine that connects to `localhost`, so the number is not ours to take even
/// though the system lets us. Found by trying to bind rather than by
/// connecting, which would spend a one-connection server's only client.
fn is_served_here(port: u16) -> bool {
    [
        SocketAddr::from(([0, 0, 0, 0], port)),
        SocketAddr::from((Ipv6Addr::UNSPECIFIED, port)),
        SocketAddr::from((Ipv6Addr::LOCALHOST, port)),
    ]
    .iter()
    .any(|address| {
        std::net::TcpListener::bind(address)
            .is_err_and(|error| error.kind() == std::io::ErrorKind::AddrInUse)
    })
}

async fn carry(
    connection: smol::net::TcpStream,
    opening: Task<Result<HostProcess>>,
    cx: &mut AsyncApp,
) -> Result<()> {
    let process = opening.await?;
    let (mut from_here, mut to_here) = (connection.clone(), connection);
    let HostProcess {
        mut stdin,
        stdout: mut from_there,
        ..
    } = process;
    let outgoing = cx.background_spawn(async move {
        io::copy(&mut from_here, &mut stdin).await.ok();
        stdin.close().await.ok();
        stdin
    });
    let incoming = cx.background_spawn(async move {
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let read = match from_there.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(read) => read,
            };
            if to_here.write_all(&buffer[..read]).await.is_err() {
                break;
            }
        }
        to_here.close().await.ok();
    });
    let (mut outgoing, mut incoming) = (outgoing.fuse(), incoming.fuse());
    // A client that is done sending may still be waiting for the answer: the
    // input stays until the answer has been delivered. When the server hangs
    // up first, there is nothing left to send to, and the copy is cancelled.
    let input = futures::select_biased! {
        _ = incoming => None,
        stdin = outgoing => Some(stdin),
    };
    if input.is_some() {
        incoming.await;
    }
    Ok(())
}

#[cfg(test)]
#[path = "port_forward_tests.rs"]
mod tests;
