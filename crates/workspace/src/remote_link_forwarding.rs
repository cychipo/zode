//! Links to `localhost` printed by a remote project point at the remote machine.
//! Before such a link opens, its port is forwarded over the project's SSH
//! connection to a local port, and the link is rewritten to that port.
//!
//! A forward lives as long as the remote connection: the tunnel process is
//! killed when the connection's client is released.

use crate::InIdeBrowser;
use anyhow::{Context as _, Result};
use collections::{HashMap, HashSet};
use futures::{FutureExt as _, future::Shared};
use gpui::{App, AppContext as _, AsyncApp, Entity, EntityId, Global, SharedString, Task};
use remote::{RemoteClient, RemoteConnectionOptions};
use std::{
    net::{SocketAddr, TcpListener, TcpStream},
    time::Duration,
};
use url::{Host, Url};
use util::command::{Child, Stdio, new_command};

const READY_TIMEOUT: Duration = Duration::from_secs(5);
const READY_POLL_INTERVAL: Duration = Duration::from_millis(100);
const CONNECT_TIMEOUT: Duration = Duration::from_millis(500);

/// The port a link targets when its host is the loopback of the machine that
/// printed it, or `None` for any other link.
pub fn loopback_port(url: &str) -> Option<u16> {
    let url = Url::parse(url).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let is_loopback = match url.host()? {
        Host::Domain(domain) => domain.eq_ignore_ascii_case("localhost"),
        Host::Ipv4(address) => address.is_loopback() || address.is_unspecified(),
        Host::Ipv6(address) => address.is_loopback() || address.is_unspecified(),
    };
    if !is_loopback {
        return None;
    }
    url.port_or_known_default()
}

/// The remote port a link to forward names, or `None` when the link needs no
/// forward: it is not a loopback link, forwarding is switched off, or the
/// connection cannot forward (WSL shares the network; Docker and the relay have
/// no tunnel to build).
pub(crate) fn remote_port_to_forward(
    url: &str,
    remote_client: &RemoteClient,
    cx: &App,
) -> Option<u16> {
    let enabled = cx
        .try_global::<InIdeBrowser>()
        .copied()
        .unwrap_or_default()
        .forward_remote_localhost;
    if !enabled
        || !matches!(
            remote_client.connection_options(),
            RemoteConnectionOptions::Ssh(_)
        )
    {
        return None;
    }
    loopback_port(url)
}

/// The link with its authority replaced by `127.0.0.1:<local_port>`, keeping
/// the scheme, path, query and fragment.
pub fn rewrite_to_local_port(url: &str, local_port: u16) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let tail = &rest[authority_end..];
    Some(format!("{scheme}://127.0.0.1:{local_port}{tail}"))
}

/// A running tunnel process, or a stand-in for one.
pub(crate) trait Tunnel: 'static {
    fn is_running(&mut self) -> bool;
}

impl Tunnel for Child {
    fn is_running(&mut self) -> bool {
        matches!(self.try_status(), Ok(None))
    }
}

/// Resolves to the local port once the forward accepts connections, or to why
/// it never did. Shared so that every click on the same port awaits one start.
pub(crate) type ForwardTask = Shared<Task<Result<u16, SharedString>>>;

enum Forward {
    /// The task owns the tunnel until the listener is up.
    Starting(ForwardTask),
    Ready {
        local_port: u16,
        tunnel: Box<dyn Tunnel>,
    },
}

/// Forwards per remote client, keyed by the remote port. Only a forward whose
/// listener answered is ever `Ready`.
#[derive(Default)]
struct RemoteLinkForwards {
    by_client: HashMap<EntityId, HashMap<u16, Forward>>,
    watched_clients: HashSet<EntityId>,
}

impl Global for RemoteLinkForwards {}

impl RemoteLinkForwards {
    /// The forward to hand out for a port that already has an entry. A ready
    /// entry whose tunnel has exited is dropped instead.
    fn existing(&mut self, client_id: EntityId, remote_port: u16) -> Option<ForwardTask> {
        let ports = self.by_client.get_mut(&client_id)?;
        match ports.get_mut(&remote_port)? {
            Forward::Starting(task) => Some(task.clone()),
            Forward::Ready { local_port, tunnel } => {
                if tunnel.is_running() {
                    Some(Task::ready(Ok(*local_port)).shared())
                } else {
                    ports.remove(&remote_port);
                    None
                }
            }
        }
    }
}

/// Forwards `remote_port` of the remote machine to a local port, reusing a
/// forward that is up or still starting.
pub(crate) fn forward_remote_port(
    remote_client: &Entity<RemoteClient>,
    remote_port: u16,
    cx: &mut App,
) -> ForwardTask {
    let client_id = remote_client.entity_id();
    let forward = forward_port(
        client_id,
        remote_port,
        |cx| start_tunnel(remote_client, remote_port, cx),
        READY_TIMEOUT,
        cx,
    );
    if cx
        .default_global::<RemoteLinkForwards>()
        .watched_clients
        .insert(client_id)
    {
        cx.observe_release(remote_client, move |_, cx| {
            // Dropping the entries kills their tunnel processes.
            let forwards = cx.default_global::<RemoteLinkForwards>();
            forwards.by_client.remove(&client_id);
            forwards.watched_clients.remove(&client_id);
        })
        .detach();
    }
    forward
}

fn forward_port(
    client_id: EntityId,
    remote_port: u16,
    start: impl FnOnce(&App) -> Result<(u16, Box<dyn Tunnel>)>,
    ready_timeout: Duration,
    cx: &mut App,
) -> ForwardTask {
    if let Some(forward) = cx
        .default_global::<RemoteLinkForwards>()
        .existing(client_id, remote_port)
    {
        return forward;
    }
    let (local_port, mut tunnel) = match start(cx) {
        Ok(started) => started,
        Err(error) => return Task::ready(Err(format!("{error:#}").into())).shared(),
    };

    let forward = cx
        .spawn(async move |cx| {
            let ready = wait_until_listening(local_port, tunnel.as_mut(), ready_timeout, cx).await;
            cx.update(|cx| {
                // Released while the tunnel started: its ports went with it.
                let Some(ports) = cx
                    .default_global::<RemoteLinkForwards>()
                    .by_client
                    .get_mut(&client_id)
                else {
                    return Err("the remote connection closed".into());
                };
                let Err(reason) = ready else {
                    return match ports.get_mut(&remote_port) {
                        Some(slot @ Forward::Starting(_)) => {
                            *slot = Forward::Ready { local_port, tunnel };
                            Ok(local_port)
                        }
                        // The connection went away while the tunnel started.
                        _ => Err("the remote connection closed".into()),
                    };
                };
                ports.remove(&remote_port);
                Err(reason)
            })
        })
        .shared();
    cx.default_global::<RemoteLinkForwards>()
        .by_client
        .entry(client_id)
        .or_default()
        .insert(remote_port, Forward::Starting(forward.clone()));
    forward
}

/// `ssh -N -L` reports nothing when the listener is up, so poll for it. The
/// tunnel is checked on both sides of a successful connect: another local
/// process may own the port when ssh could not bind it.
async fn wait_until_listening(
    local_port: u16,
    tunnel: &mut dyn Tunnel,
    timeout: Duration,
    cx: &mut AsyncApp,
) -> Result<(), SharedString> {
    let attempts = (timeout.as_millis() / READY_POLL_INTERVAL.as_millis()).max(1);
    for _ in 0..attempts {
        if !tunnel.is_running() {
            return Err("the ssh process that forwards the port exited".into());
        }
        let listening = cx
            .background_spawn(async move {
                let address = SocketAddr::from(([127, 0, 0, 1], local_port));
                TcpStream::connect_timeout(&address, CONNECT_TIMEOUT).is_ok()
            })
            .await;
        if listening && tunnel.is_running() {
            return Ok(());
        }
        cx.background_executor().timer(READY_POLL_INTERVAL).await;
    }
    Err("the forward did not start; the server may not allow port forwarding".into())
}

fn start_tunnel(
    remote_client: &Entity<RemoteClient>,
    remote_port: u16,
    cx: &App,
) -> Result<(u16, Box<dyn Tunnel>)> {
    let local_port = free_local_port(remote_port)?;
    let template = remote_client.read(cx).build_forward_ports_command(vec![(
        local_port,
        "127.0.0.1".to_string(),
        remote_port,
    )])?;
    let mut command = new_command(&template.program);
    command
        .args(&template.args)
        .envs(&template.env)
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let tunnel = command
        .spawn()
        .with_context(|| format!("starting the forward of remote port {remote_port}"))?;
    Ok((local_port, Box::new(tunnel)))
}

/// The same port number when it is free locally, so the link reads the same;
/// otherwise any free port.
fn free_local_port(preferred: u16) -> Result<u16> {
    if TcpListener::bind(("127.0.0.1", preferred)).is_ok() {
        return Ok(preferred);
    }
    let listener = TcpListener::bind(("127.0.0.1", 0)).context("finding a free local port")?;
    Ok(listener.local_addr()?.port())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use std::{cell::Cell, rc::Rc};

    #[test]
    fn loopback_links_report_their_port() {
        assert_eq!(loopback_port("http://localhost:3000/app"), Some(3000));
        assert_eq!(loopback_port("http://127.0.0.1:8080"), Some(8080));
        assert_eq!(loopback_port("http://0.0.0.0:5173/?a=1"), Some(5173));
        assert_eq!(loopback_port("http://[::1]:4000/x"), Some(4000));
        assert_eq!(loopback_port("HTTP://LOCALHOST:9000"), Some(9000));
    }

    #[test]
    fn a_missing_port_means_the_scheme_default() {
        assert_eq!(loopback_port("http://localhost/"), Some(80));
        assert_eq!(loopback_port("https://localhost"), Some(443));
    }

    #[test]
    fn other_links_are_not_forwarded() {
        assert_eq!(loopback_port("https://example.com:3000"), None);
        assert_eq!(loopback_port("http://192.168.1.2:3000"), None);
        assert_eq!(loopback_port("http://localhost.example.com:3000"), None);
        assert_eq!(loopback_port("ftp://localhost:21"), None);
        assert_eq!(loopback_port("localhost:3000"), None);
        assert_eq!(loopback_port("http://localhost:notaport"), None);
    }

    #[test]
    fn a_user_info_prefix_cannot_disguise_the_host() {
        assert_eq!(loopback_port("http://localhost@evil.test:3000"), None);
        assert_eq!(loopback_port("http://user@localhost:3000"), Some(3000));
    }

    #[test]
    fn hosts_that_only_look_like_loopback_are_not_forwarded() {
        for url in [
            "http://127.evil.example:3000",
            "http://127.0.0.1.nip.io:3000",
            "http://127.0.0.1.evil.com/",
            "http://evil.com\\@localhost:3000",
            "http://localhost.evil.com:3000",
            "http://[::2]:3000",
        ] {
            assert_eq!(loopback_port(url), None, "{url}");
        }
    }

    #[test]
    fn every_loopback_address_is_forwarded() {
        assert_eq!(loopback_port("http://127.0.0.2:3000"), Some(3000));
        assert_eq!(loopback_port("http://127.1:3000"), Some(3000));
        assert_eq!(loopback_port("http://[::]:3000"), Some(3000));
    }

    #[test]
    fn rewriting_keeps_everything_but_the_authority() {
        assert_eq!(
            rewrite_to_local_port("http://localhost:3000/a/b?c=1#d", 49152),
            Some("http://127.0.0.1:49152/a/b?c=1#d".to_string())
        );
        assert_eq!(
            rewrite_to_local_port("https://[::1]:8443", 8443),
            Some("https://127.0.0.1:8443".to_string())
        );
        assert_eq!(
            rewrite_to_local_port("http://0.0.0.0:5173?x", 5173),
            Some("http://127.0.0.1:5173?x".to_string())
        );
    }

    struct FakeTunnel {
        running: Rc<Cell<bool>>,
        dropped: Rc<Cell<bool>>,
    }

    impl Tunnel for FakeTunnel {
        fn is_running(&mut self) -> bool {
            self.running.get()
        }
    }

    impl Drop for FakeTunnel {
        fn drop(&mut self) {
            self.dropped.set(true);
        }
    }

    struct Fake {
        running: Rc<Cell<bool>>,
        dropped: Rc<Cell<bool>>,
        starts: Rc<Cell<usize>>,
    }

    impl Fake {
        fn new() -> Self {
            Self {
                running: Rc::new(Cell::new(true)),
                dropped: Rc::default(),
                starts: Rc::default(),
            }
        }

        fn forward(&self, local_port: u16, client_id: EntityId, cx: &mut App) -> ForwardTask {
            let running = self.running.clone();
            let dropped = self.dropped.clone();
            let starts = self.starts.clone();
            forward_port(
                client_id,
                3000,
                move |_| {
                    starts.set(starts.get() + 1);
                    Ok((local_port, Box::new(FakeTunnel { running, dropped })))
                },
                Duration::from_millis(300),
                cx,
            )
        }
    }

    fn listening_port() -> (TcpListener, u16) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a free local port");
        let port = listener.local_addr().expect("a bound address").port();
        (listener, port)
    }

    fn silent_port() -> u16 {
        listening_port().1
    }

    fn client_id(cx: &mut TestAppContext) -> EntityId {
        cx.new(|_| ()).entity_id()
    }

    #[gpui::test]
    async fn a_forward_resolves_once_its_listener_answers(cx: &mut TestAppContext) {
        let (_listener, port) = listening_port();
        let fake = Fake::new();
        let client_id = client_id(cx);
        let forward = cx.update(|cx| fake.forward(port, client_id, cx));
        assert_eq!(forward.await, Ok(port));
    }

    #[gpui::test]
    async fn a_forward_that_is_up_is_reused(cx: &mut TestAppContext) {
        let (_listener, port) = listening_port();
        let fake = Fake::new();
        let client_id = client_id(cx);
        let first = cx.update(|cx| fake.forward(port, client_id, cx));
        assert_eq!(first.await, Ok(port));
        let second = cx.update(|cx| fake.forward(port, client_id, cx));
        assert_eq!(second.await, Ok(port));
        assert_eq!(fake.starts.get(), 1);
    }

    #[gpui::test]
    async fn clicks_while_a_forward_starts_share_one_tunnel(cx: &mut TestAppContext) {
        let (_listener, port) = listening_port();
        let fake = Fake::new();
        let client_id = client_id(cx);
        let (first, second) = cx.update(|cx| {
            (
                fake.forward(port, client_id, cx),
                fake.forward(port, client_id, cx),
            )
        });
        assert_eq!(first.await, Ok(port));
        assert_eq!(second.await, Ok(port));
        assert_eq!(fake.starts.get(), 1);
    }

    #[gpui::test]
    async fn a_forward_that_never_listens_is_dropped_and_not_cached(cx: &mut TestAppContext) {
        let fake = Fake::new();
        let client_id = client_id(cx);
        let port = silent_port();
        let forward = cx.update(|cx| fake.forward(port, client_id, cx));
        assert!(forward.await.is_err());
        assert!(fake.dropped.get(), "the tunnel process must be killed");

        let (_listener, port) = listening_port();
        let retried = cx.update(|cx| fake.forward(port, client_id, cx));
        assert_eq!(retried.await, Ok(port));
        assert_eq!(fake.starts.get(), 2, "the failure must not be reused");
    }

    #[gpui::test]
    async fn a_tunnel_that_exits_while_starting_fails_at_once(cx: &mut TestAppContext) {
        let (_listener, port) = listening_port();
        let fake = Fake::new();
        fake.running.set(false);
        let client_id = client_id(cx);
        let forward = cx.update(|cx| fake.forward(port, client_id, cx));
        assert!(forward.await.is_err());
        assert!(fake.dropped.get());
    }

    #[gpui::test]
    async fn a_tunnel_that_died_is_replaced_instead_of_reused(cx: &mut TestAppContext) {
        let (_listener, port) = listening_port();
        let fake = Fake::new();
        let client_id = client_id(cx);
        let first = cx.update(|cx| fake.forward(port, client_id, cx));
        assert_eq!(first.await, Ok(port));

        fake.running.set(false);
        let dead = cx.update(|cx| fake.forward(port, client_id, cx));
        assert!(dead.await.is_err(), "the replacement exits as well");
        assert_eq!(fake.starts.get(), 2);
    }

    #[gpui::test]
    async fn a_failed_start_is_reported_and_not_cached(cx: &mut TestAppContext) {
        let client_id = client_id(cx);
        let forward = cx.update(|cx| {
            forward_port(
                client_id,
                3000,
                |_| Err(anyhow::anyhow!("ssh is missing")),
                Duration::from_millis(300),
                cx,
            )
        });
        assert_eq!(forward.await, Err("ssh is missing".into()));
        let forwards = cx.update(|cx| cx.default_global::<RemoteLinkForwards>().by_client.len());
        assert_eq!(forwards, 0, "a failed start leaves no entry behind");
    }
}
