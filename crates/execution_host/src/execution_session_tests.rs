use std::{cell::RefCell, path::Path, rc::Rc, sync::Arc, time::Duration};

use anyhow::Result;
use extension::ExtensionHostProxy;
use fs::{FakeFs, Fs as _};
use gpui::{App, AppContext as _, Entity, Task, TestAppContext};
use http_client::BlockedHttpClient;
use language::LanguageRegistry;
use node_runtime::NodeRuntime;
use project::Project;
use remote::{RelayConnectionOptions, RemoteClient};
use remote_relay_client::RelayHost;
use remote_server::{HeadlessAppState, HeadlessProject};
use serde_json::json;
use settings::SettingsStore;
use util::path;

use super::*;
use crate::{host_directory::HostDirectory, mirror_sync::SyncStatus};

const IDLE: Duration = Duration::from_secs(60);

fn host(name: &str, paired: bool, online: bool) -> RelayHost {
    RelayHost {
        device_id: format!("device-{name}"),
        name: name.to_string(),
        public_key: None,
        online,
        paired,
        key_changed: false,
    }
}

#[derive(Default)]
struct FakeDirectoryState {
    hosts: Vec<RelayHost>,
    client: Option<Entity<RemoteClient>>,
    connects: Vec<RelayConnectionOptions>,
}

#[derive(Clone, Default)]
struct FakeDirectory(Rc<RefCell<FakeDirectoryState>>);

impl HostDirectory for FakeDirectory {
    fn hosts(&self, _cx: &mut App) -> Task<Result<Vec<RelayHost>>> {
        Task::ready(Ok(self.0.borrow().hosts.clone()))
    }

    fn connect(
        &self,
        options: RelayConnectionOptions,
        _cx: &mut App,
    ) -> Task<Result<Entity<RemoteClient>>> {
        let mut state = self.0.borrow_mut();
        state.connects.push(options);
        Task::ready(
            state
                .client
                .clone()
                .ok_or_else(|| anyhow::anyhow!("nothing to connect to")),
        )
    }
}

struct Setup {
    directory: FakeDirectory,
    hosts: Entity<ExecutionHosts>,
    local_project: Entity<Project>,
    local_fs: Arc<FakeFs>,
    server_fs: Arc<FakeFs>,
    headless: Entity<HeadlessProject>,
}

async fn setup(cx: &mut TestAppContext, server_cx: &mut TestAppContext) -> Setup {
    let init = |cx: &mut App| {
        release_channel::init(semver::Version::new(0, 0, 0), cx);
        if !cx.has_global::<SettingsStore>() {
            let store = SettingsStore::test(cx);
            cx.set_global(store);
        }
    };
    cx.update(init);
    server_cx.update(init);
    let (options, server_session, _) = RemoteClient::fake_server(cx, server_cx);
    let server_fs = FakeFs::new(server_cx.executor());
    server_cx.update(HeadlessProject::init);
    let headless = server_cx.new(|cx| {
        HeadlessProject::new(
            HeadlessAppState {
                session: server_session,
                fs: server_fs.clone(),
                http_client: Arc::new(BlockedHttpClient),
                node_runtime: NodeRuntime::unavailable(),
                languages: Arc::new(LanguageRegistry::new(cx.background_executor().clone())),
                extension_host_proxy: Arc::new(ExtensionHostProxy::new()),
                startup_time: std::time::Instant::now(),
            },
            false,
            cx,
        )
    });
    let client = RemoteClient::connect_mock(options, cx).await;

    let local_fs = FakeFs::new(cx.executor());
    local_fs
        .insert_tree(
            path!("/code/app"),
            json!({
                ".git": {},
                ".gitignore": "target/\n",
                "main.rs": "fn main() {}",
                "src": { "lib.rs": "pub fn lib() {}" },
                "target": { "app.o": "built here" },
            }),
        )
        .await;
    let local_project = Project::test(local_fs.clone(), [Path::new(path!("/code/app"))], cx).await;

    let directory = FakeDirectory::default();
    directory.0.borrow_mut().client = Some(client);
    let hosts = cx.update(|cx| {
        ExecutionHosts::set_global(
            Rc::new(directory.clone()),
            Some("install-a".to_string()),
            IDLE,
            cx,
        )
    });
    Setup {
        directory,
        hosts,
        local_project,
        local_fs,
        server_fs,
        headless,
    }
}

fn ask(
    setup: &Setup,
    host_name: &str,
    cx: &mut TestAppContext,
) -> Task<Result<Entity<ExecutionSession>, HostError>> {
    setup.hosts.update(cx, |hosts, cx| {
        hosts.session(&setup.local_project, host_name, cx)
    })
}

#[test]
fn a_mirror_is_named_by_installation_and_worktree() {
    let root = Path::new("/code/app");
    assert_eq!(mirror_id("install-a", root), mirror_id("install-a", root));
    assert_ne!(mirror_id("install-a", root), mirror_id("install-b", root));
    assert_ne!(
        mirror_id("install-a", root),
        mirror_id("install-a", Path::new("/code/other"))
    );
    let id = mirror_id("install-a", root);
    assert_eq!(id.len(), 32);
    assert!(
        id.bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    );
}

#[gpui::test]
async fn a_session_opens_a_copy_of_each_worktree_on_the_host(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    setup.directory.0.borrow_mut().hosts = vec![host("win", true, true)];

    let session = ask(&setup, "win", cx);
    cx.run_until_parked();
    server_cx.run_until_parked();
    let session = session.await.unwrap();

    let expected_id = mirror_id("install-a", Path::new(path!("/code/app")));
    let (remote_root, worktree_root, local_root) = session.read_with(cx, |session, cx| {
        let mirror = &session.mirrors()[0];
        assert_eq!(session.mirrors().len(), 1);
        assert_eq!(mirror.mirror_id, expected_id);
        (
            mirror.remote_root.clone(),
            mirror.remote_worktree.read(cx).abs_path(),
            mirror.local_root.clone(),
        )
    });
    assert_eq!(local_root.as_ref(), Path::new(path!("/code/app")));
    assert!(remote_root.ends_with(Path::new("execution-mirrors").join(&expected_id)));
    assert_eq!(worktree_root.as_ref(), remote_root.as_path());
    assert!(setup.server_fs.is_dir(&remote_root).await);
    assert_eq!(
        setup.directory.0.borrow().connects,
        vec![RelayConnectionOptions {
            host_device_id: "device-win".to_string(),
            host_name: "win".to_string(),
        }]
    );
    session.read_with(cx, |session, _| {
        assert!(
            session
                .mirror_for(Path::new(path!("/code/app/src/main.rs")))
                .is_some()
        );
        assert!(
            session
                .mirror_for(Path::new(path!("/code/elsewhere")))
                .is_none()
        );
    });
}

#[gpui::test]
async fn a_host_that_cannot_be_used_says_why_without_connecting(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    setup.directory.0.borrow_mut().hosts =
        vec![host("unpaired", false, true), host("asleep", true, false)];

    for (name, expected) in [
        ("nobody", HostError::Unknown("nobody".to_string())),
        ("unpaired", HostError::NotPaired("unpaired".to_string())),
        ("asleep", HostError::Offline("asleep".to_string())),
    ] {
        let result = ask(&setup, name, cx);
        cx.run_until_parked();
        assert_eq!(result.await.unwrap_err(), expected);
    }
    assert!(setup.directory.0.borrow().connects.is_empty());
}

#[gpui::test]
async fn asking_twice_at_once_connects_once(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    setup.directory.0.borrow_mut().hosts = vec![host("win", true, true)];

    let first = ask(&setup, "win", cx);
    let second = ask(&setup, "win", cx);
    cx.run_until_parked();
    server_cx.run_until_parked();
    let (first, second) = (first.await.unwrap(), second.await.unwrap());

    assert_eq!(first.entity_id(), second.entity_id());
    assert_eq!(setup.directory.0.borrow().connects.len(), 1);
}

#[gpui::test]
async fn a_failed_attempt_is_forgotten(cx: &mut TestAppContext, server_cx: &mut TestAppContext) {
    let setup = setup(cx, server_cx).await;
    setup.directory.0.borrow_mut().hosts = vec![host("win", true, false)];
    let offline = ask(&setup, "win", cx);
    cx.run_until_parked();
    assert!(offline.await.is_err());
    assert!(!setup.hosts.read_with(cx, |hosts, _| {
        hosts.has_session(&setup.local_project, "win")
    }));

    setup.directory.0.borrow_mut().hosts = vec![host("win", true, true)];
    let online = ask(&setup, "win", cx);
    cx.run_until_parked();
    server_cx.run_until_parked();
    assert!(online.await.is_ok());
}

#[gpui::test]
async fn a_session_disconnects_once_nothing_has_used_it_for_a_while(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    setup.directory.0.borrow_mut().hosts = vec![host("win", true, true)];
    let session = ask(&setup, "win", cx);
    cx.run_until_parked();
    server_cx.run_until_parked();
    let session = session.await.unwrap();
    let is_open = |cx: &mut TestAppContext| {
        setup.hosts.read_with(cx, |hosts, _| {
            hosts.has_session(&setup.local_project, "win")
        })
    };

    let lease = session.update(cx, |session, _| session.lease());
    cx.executor().advance_clock(IDLE * 2);
    cx.run_until_parked();
    assert!(is_open(cx), "a leased session stays connected");

    drop(lease);
    cx.run_until_parked();
    cx.executor().advance_clock(IDLE / 2);
    cx.run_until_parked();
    assert!(is_open(cx), "not before the idle time");

    // A lease taken during the countdown cancels it.
    let lease = session.update(cx, |session, _| session.lease());
    cx.executor().advance_clock(IDLE);
    cx.run_until_parked();
    assert!(is_open(cx));

    drop(lease);
    cx.run_until_parked();
    cx.executor().advance_clock(IDLE);
    cx.run_until_parked();
    assert!(
        !is_open(cx),
        "the last lease gone, the idle time ends the session"
    );
}

#[gpui::test]
async fn a_session_nobody_leased_still_disconnects(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    setup.directory.0.borrow_mut().hosts = vec![host("win", true, true)];
    let session = ask(&setup, "win", cx);
    cx.run_until_parked();
    server_cx.run_until_parked();
    session.await.unwrap();

    cx.executor().advance_clock(IDLE);
    cx.run_until_parked();
    assert!(!setup.hosts.read_with(cx, |hosts, _| {
        hosts.has_session(&setup.local_project, "win")
    }));
}

#[gpui::test]
async fn closing_the_project_ends_its_sessions(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let Setup {
        directory,
        hosts,
        local_project,
        local_fs: _local_fs,
        server_fs: _server_fs,
        headless: _headless,
    } = setup(cx, server_cx).await;
    directory.0.borrow_mut().hosts = vec![host("win", true, true)];
    let session = hosts.update(cx, |hosts, cx| hosts.session(&local_project, "win", cx));
    cx.run_until_parked();
    server_cx.run_until_parked();
    let session = session.await.unwrap().downgrade();
    let _lease = session.update(cx, |session, _| session.lease()).unwrap();

    assert_eq!(
        hosts.read_with(cx, |hosts, _| hosts.watched_projects.len()),
        1
    );

    // Dropped inside an update, so the release is observed as it would be in the app.
    cx.update(|_| drop(local_project));
    cx.run_until_parked();
    assert_eq!(hosts.read_with(cx, |hosts, _| hosts.sessions.len()), 0);
    assert_eq!(
        hosts.read_with(cx, |hosts, _| hosts.watched_projects.len()),
        0
    );
}

async fn synced_session(
    setup: &Setup,
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) -> (Entity<ExecutionSession>, std::path::PathBuf) {
    setup.directory.0.borrow_mut().hosts = vec![host("win", true, true)];
    let session = ask(setup, "win", cx);
    cx.run_until_parked();
    server_cx.run_until_parked();
    let session = session.await.unwrap();
    sync(&session, cx, server_cx).await;
    let root = session.read_with(cx, |session, _| session.mirrors()[0].remote_root.clone());
    (session, root)
}

async fn sync(
    session: &Entity<ExecutionSession>,
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let synced = session.update(cx, |session, cx| session.ensure_synced(cx));
    for _ in 0..3 {
        cx.run_until_parked();
        server_cx.run_until_parked();
    }
    synced.await.unwrap();
}

async fn remote_text(setup: &Setup, root: &Path, path: &str) -> Option<String> {
    setup.server_fs.load(&root.join(path)).await.ok()
}

/// Opened in the project panel, an ignored directory's files join the
/// worktree; they still stay out of the copy.
async fn expand_ignored_target(setup: &Setup, cx: &mut TestAppContext) {
    let expanded = setup.local_project.update(cx, |project, cx| {
        let worktree = project.visible_worktrees(cx).next().unwrap();
        let (worktree_id, entry_id) = {
            let worktree = worktree.read(cx);
            let entry = worktree
                .entry_for_path(util::rel_path::rel_path("target"))
                .unwrap();
            (worktree.id(), entry.id)
        };
        project.expand_entry(worktree_id, entry_id, cx).unwrap()
    });
    cx.run_until_parked();
    expanded.await.unwrap();
}

#[gpui::test]
async fn the_copy_holds_what_git_tracks_and_nothing_it_ignores(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    expand_ignored_target(&setup, cx).await;
    let (_session, root) = synced_session(&setup, cx, server_cx).await;

    assert_eq!(
        remote_text(&setup, &root, "main.rs").await.as_deref(),
        Some("fn main() {}")
    );
    assert_eq!(
        remote_text(&setup, &root, "src/lib.rs").await.as_deref(),
        Some("pub fn lib() {}")
    );
    assert_eq!(
        remote_text(&setup, &root, ".gitignore").await.as_deref(),
        Some("target/\n")
    );
    assert_eq!(remote_text(&setup, &root, "target/app.o").await, None);
    assert!(!setup.server_fs.is_dir(&root.join(".git")).await);
}

#[gpui::test]
async fn a_file_saved_just_before_a_sync_is_in_the_copy(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    let (session, root) = synced_session(&setup, cx, server_cx).await;

    // No time for the file watcher: the sync itself has to notice.
    setup
        .local_fs
        .write(
            Path::new(path!("/code/app/main.rs")),
            b"fn main() { run() }",
        )
        .await
        .unwrap();
    sync(&session, cx, server_cx).await;
    assert_eq!(
        remote_text(&setup, &root, "main.rs").await.as_deref(),
        Some("fn main() { run() }")
    );
}

#[gpui::test]
async fn deleting_here_deletes_there_but_leaves_what_was_built_there(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    let (session, root) = synced_session(&setup, cx, server_cx).await;
    setup
        .server_fs
        .write(&root.join("target/debug/app.exe"), b"exe")
        .await
        .unwrap();

    setup
        .local_fs
        .remove_file(Path::new(path!("/code/app/src/lib.rs")), Default::default())
        .await
        .unwrap();
    cx.run_until_parked();
    sync(&session, cx, server_cx).await;

    assert_eq!(remote_text(&setup, &root, "src/lib.rs").await, None);
    assert_eq!(
        remote_text(&setup, &root, "target/debug/app.exe")
            .await
            .as_deref(),
        Some("exe")
    );
}

#[gpui::test]
async fn files_that_did_not_change_are_not_sent_again(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    let (session, root) = synced_session(&setup, cx, server_cx).await;
    // Rewritten on the other side behind the sync's back: a resend would undo it.
    setup
        .server_fs
        .write(&root.join("main.rs"), b"marker")
        .await
        .unwrap();

    sync(&session, cx, server_cx).await;
    assert_eq!(
        remote_text(&setup, &root, "main.rs").await.as_deref(),
        Some("marker")
    );
}

#[gpui::test]
async fn a_task_for_a_host_that_is_offline_fails_with_the_reason(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    setup.directory.0.borrow_mut().hosts = vec![host("win", true, false)];
    let spawned = cx.update(|cx| {
        crate::spawn_task_on_host(
            &setup.local_project,
            "win",
            task::SpawnInTerminal::default(),
            Box::new(|task, _, _| task.clone()),
            cx,
        )
    });
    cx.run_until_parked();
    let error = spawned.await.unwrap_err();
    assert_eq!(
        error.downcast_ref::<HostError>(),
        Some(&HostError::Offline("win".to_string()))
    );
}

#[gpui::test]
async fn menus_list_the_paired_hosts_by_name(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    setup.directory.0.borrow_mut().hosts = vec![
        host("win", true, false),
        host("stranger", false, true),
        host("box", true, true),
    ];
    setup
        .hosts
        .update(cx, |hosts, cx| hosts.refresh_paired_hosts(cx));
    cx.run_until_parked();
    let names = setup
        .hosts
        .read_with(cx, |hosts, _| hosts.paired_host_names().to_vec());
    assert_eq!(names, vec!["box".to_string(), "win".to_string()]);
}

#[cfg(unix)]
#[gpui::test]
async fn a_process_there_is_talked_to_through_its_streams(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    use futures::{AsyncReadExt as _, AsyncWriteExt as _};
    cx.executor().allow_parking();
    server_cx.executor().allow_parking();
    let setup = setup(cx, server_cx).await;
    let (session, _) = synced_session(&setup, cx, server_cx).await;

    let spawned = session.update(cx, |session, cx| {
        session.processes().update(cx, |processes, cx| {
            processes.spawn("cat".to_string(), Vec::new(), Default::default(), None, cx)
        })
    });
    cx.run_until_parked();
    server_cx.run_until_parked();
    let mut process = spawned.await.unwrap();

    process.stdin.write_all(b"hello\n").await.unwrap();
    let mut echoed = vec![0; 6];
    let read = async {
        process.stdout.read_exact(&mut echoed).await.unwrap();
    };
    pump_until(read, cx, server_cx).await;
    assert_eq!(echoed, b"hello\n");

    // Closing its input ends `cat`, and the exit reaches this side.
    process.stdin.close().await.unwrap();
    let exited = pump_until(process.exited, cx, server_cx).await.unwrap();
    assert_eq!(exited, Some(0));
    let mut rest = Vec::new();
    process.stdout.read_to_end(&mut rest).await.unwrap();
    assert!(rest.is_empty(), "the output stream ends with the process");
}

#[cfg(unix)]
#[gpui::test]
async fn dropping_a_process_input_stops_it_there(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    server_cx.executor().allow_parking();
    let setup = setup(cx, server_cx).await;
    let (session, _) = synced_session(&setup, cx, server_cx).await;
    let spawned = session.update(cx, |session, cx| {
        session.processes().update(cx, |processes, cx| {
            processes.spawn(
                "sleep".to_string(),
                vec!["30".to_string()],
                Default::default(),
                None,
                cx,
            )
        })
    });
    cx.run_until_parked();
    server_cx.run_until_parked();
    let process = spawned.await.unwrap();
    let crate::HostProcess { stdin, exited, .. } = process;

    drop(stdin);
    let exited = pump_until(exited, cx, server_cx).await;
    assert!(
        exited.is_ok(),
        "the process reports its end instead of running on"
    );
}

async fn pump_until<T>(
    future: impl std::future::Future<Output = T>,
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) -> T {
    use futures::FutureExt as _;
    let mut future = Box::pin(future.fuse());
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        server_cx.run_until_parked();
        if let Some(value) = (&mut future).now_or_never() {
            return value;
        }
        assert!(std::time::Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(unix)]
#[gpui::test]
async fn a_language_server_there_speaks_in_paths_here(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    use futures::{AsyncReadExt as _, AsyncWriteExt as _};
    cx.executor().allow_parking();
    server_cx.executor().allow_parking();
    let setup = setup(cx, server_cx).await;
    // The server is a real process, so the copy it runs in must be a real directory.
    let mirrors = tempfile::tempdir().unwrap();
    let mirrors_root = mirrors.path().to_path_buf();
    setup.headless.update(server_cx, |headless, _| {
        headless.set_execution_mirrors_root(mirrors_root.clone())
    });
    setup.directory.0.borrow_mut().hosts = vec![host("win", true, true)];
    setup
        .hosts
        .update(cx, |hosts, _| hosts.register_project(&setup.local_project));
    let expected_mirror = mirrors_root.join(mirror_id("install-a", Path::new(path!("/code/app"))));
    std::fs::create_dir_all(&expected_mirror).unwrap();
    setup
        .server_fs
        .insert_tree("/opt/lib", json!({ "dep.rs": "pub fn dep() {}" }))
        .await;

    // `cat` answers with what it was sent, so a URI comes back the way it left.
    let launched = cx.update(|cx| {
        crate::launch_language_server(
            lsp::LanguageServerName("echo".into()),
            Path::new(path!("/code/app")).into(),
            lsp::LanguageServerBinary {
                path: "cat".into(),
                arguments: Vec::new(),
                env: None,
            },
            "win".to_string(),
            cx,
        )
    });
    let mut streams = pump_until(launched, cx, server_cx).await.unwrap();

    let local_uri = url::Url::from_file_path(path!("/code/app/main.rs"))
        .unwrap()
        .to_string();
    let message = serde_json::json!({
        "jsonrpc": "2.0",
        "method": "textDocument/didOpen",
        "params": { "uri": local_uri, "other": "file:///opt/lib/dep.rs" }
    });
    let body = serde_json::to_vec(&message).unwrap();
    streams
        .stdin
        .write_all(&crate::lsp_uri_rewrite::frame(&body))
        .await
        .unwrap();

    let mut frames = crate::lsp_uri_rewrite::Frames::default();
    let mut buffer = vec![0; 4096];
    let reply = pump_until(
        async {
            loop {
                let read = streams.stdout.read(&mut buffer).await.unwrap();
                if let Some(body) = frames.push(&buffer[..read]).into_iter().next() {
                    return body;
                }
            }
        },
        cx,
        server_cx,
    )
    .await;
    let reply: serde_json::Value = serde_json::from_slice(&reply).unwrap();
    assert_eq!(reply["params"]["uri"], local_uri.as_str());

    let copied = reply["params"]["other"].as_str().unwrap().to_string();
    assert_ne!(
        copied, "file:///opt/lib/dep.rs",
        "a file only there points at a copy here"
    );
    let copied_path = url::Url::parse(&copied).unwrap().to_file_path().unwrap();
    assert_eq!(
        setup.local_fs.load(&copied_path).await.unwrap(),
        "pub fn dep() {}"
    );
}

#[gpui::test]
async fn a_server_there_is_reached_through_a_port_here(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    use std::io::{Read as _, Write as _};
    cx.executor().allow_parking();
    server_cx.executor().allow_parking();
    let setup = setup(cx, server_cx).await;
    let (session, _) = synced_session(&setup, cx, server_cx).await;

    // A dev server on the other machine, answering each line in capitals.
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let remote_port = server.local_addr().unwrap().port();
    std::thread::spawn(move || {
        if let Ok((mut connection, _)) = server.accept() {
            let mut request = [0; 5];
            connection.read_exact(&mut request).unwrap();
            connection.write_all(&request.to_ascii_uppercase()).unwrap();
        }
    });

    let forwarding = session.update(cx, |session, cx| session.forward_port(remote_port, cx));
    let local_port = pump_until(forwarding, cx, server_cx).await.unwrap();
    // The same number is taken here by the server itself, so another is used.
    assert_ne!(local_port, remote_port);
    let again = session.update(cx, |session, cx| session.forward_port(remote_port, cx));
    assert_eq!(pump_until(again, cx, server_cx).await.unwrap(), local_port);

    let answer = std::thread::spawn(move || {
        let mut client = std::net::TcpStream::connect(("127.0.0.1", local_port)).unwrap();
        client.write_all(b"hello").unwrap();
        let mut answer = [0; 5];
        client.read_exact(&mut answer).unwrap();
        answer
    });
    let answer = pump_until(
        async {
            loop {
                if answer.is_finished() {
                    return answer.join().unwrap();
                }
                futures::pending!();
            }
        },
        cx,
        server_cx,
    )
    .await;
    assert_eq!(&answer, b"HELLO");
}

#[cfg(unix)]
#[gpui::test]
async fn processes_there_end_when_the_project_server_goes(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    server_cx.executor().allow_parking();
    let Setup {
        directory,
        hosts,
        local_project,
        local_fs,
        server_fs,
        headless,
    } = setup(cx, server_cx).await;
    let setup = Setup {
        directory,
        hosts,
        local_project,
        local_fs,
        server_fs,
        headless: headless.clone(),
    };
    let (session, _) = synced_session(&setup, cx, server_cx).await;
    let pid_file = tempfile::NamedTempFile::new().unwrap();
    let script = format!("echo $$ > {}; exec sleep 30", pid_file.path().display());
    let spawned = session.update(cx, |session, cx| {
        session.processes().update(cx, |processes, cx| {
            processes.spawn(
                "sh".to_string(),
                vec!["-c".to_string(), script],
                Default::default(),
                None,
                cx,
            )
        })
    });
    let _process = pump_until(spawned, cx, server_cx).await.unwrap();
    let pid = pump_until(
        async {
            loop {
                if let Ok(text) = std::fs::read_to_string(pid_file.path())
                    && let Ok(pid) = text.trim().parse::<i32>()
                {
                    return pid;
                }
                futures::pending!();
            }
        },
        cx,
        server_cx,
    )
    .await;
    // Asked synchronously on purpose: the test waits on the answer either way.
    #[allow(clippy::disallowed_methods)]
    let alive = |pid: i32| {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .unwrap()
            .success()
    };
    assert!(alive(pid));

    // The project server goes, as when the connection to it ends.
    drop(setup);
    let weak_headless = headless.downgrade();
    server_cx.update(|_| drop(headless));
    server_cx.run_until_parked();
    assert!(weak_headless.upgrade().is_none());
    let ended = pump_until(
        async {
            loop {
                if !alive(pid) {
                    return true;
                }
                futures::pending!();
            }
        },
        cx,
        server_cx,
    )
    .await;
    assert!(ended);
}

#[gpui::test]
async fn a_file_replaced_by_a_folder_of_its_name_syncs(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    setup
        .local_fs
        .insert_file(path!("/code/app/notes"), b"a file".to_vec())
        .await;
    cx.run_until_parked();
    let (session, root) = synced_session(&setup, cx, server_cx).await;
    assert_eq!(
        remote_text(&setup, &root, "notes").await.as_deref(),
        Some("a file")
    );

    // The old file has to leave the copy before the folder can take its name.
    setup
        .local_fs
        .remove_file(Path::new(path!("/code/app/notes")), Default::default())
        .await
        .unwrap();
    setup
        .local_fs
        .insert_tree(
            path!("/code/app/notes"),
            json!({ "today.md": "a folder now" }),
        )
        .await;
    cx.run_until_parked();
    sync(&session, cx, server_cx).await;
    assert_eq!(
        remote_text(&setup, &root, "notes/today.md")
            .await
            .as_deref(),
        Some("a folder now")
    );
}

#[gpui::test]
async fn a_folder_added_to_the_project_later_gets_a_copy(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    let (session, _) = synced_session(&setup, cx, server_cx).await;
    setup
        .local_fs
        .insert_tree(
            path!("/code/lib"),
            json!({ "lib.rs": "pub fn shared() {}" }),
        )
        .await;

    let added = setup.local_project.update(cx, |project, cx| {
        project.find_or_create_worktree(path!("/code/lib"), true, cx)
    });
    cx.run_until_parked();
    added.await.unwrap();
    sync(&session, cx, server_cx).await;

    let lib_root = session
        .read_with(cx, |session, _| {
            session
                .mirror_for(Path::new(path!("/code/lib/lib.rs")))
                .map(|mirror| mirror.remote_root.clone())
        })
        .expect("the new folder has a copy");
    assert_eq!(
        remote_text(&setup, &lib_root, "lib.rs").await.as_deref(),
        Some("pub fn shared() {}")
    );
}

#[gpui::test]
async fn a_lost_connection_ends_its_session_even_while_in_use(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    let (session, _) = synced_session(&setup, cx, server_cx).await;
    let _lease = session.update(cx, |session, _| session.lease());

    let client = session.read_with(cx, |session, _| session.client().clone());
    client.update(cx, |_, cx| {
        cx.emit(remote::RemoteClientEvent::Disconnected {
            server_not_running: true,
        })
    });
    cx.run_until_parked();
    assert!(
        !setup.hosts.read_with(cx, |hosts, _| hosts
            .has_session(&setup.local_project, "win")),
        "the next use connects again instead of reusing a dead connection"
    );
}

async fn settle(cx: &mut TestAppContext, server_cx: &mut TestAppContext) {
    for _ in 0..4 {
        cx.run_until_parked();
        server_cx.run_until_parked();
    }
}

fn sync_status(session: &Entity<ExecutionSession>, cx: &mut TestAppContext) -> SyncStatus {
    session.read_with(cx, |session, cx| {
        session.mirrors()[0].sync.read(cx).status().clone()
    })
}

#[gpui::test]
async fn private_files_are_not_copied(cx: &mut TestAppContext, server_cx: &mut TestAppContext) {
    let setup = setup(cx, server_cx).await;
    setup
        .local_fs
        .insert_file(path!("/code/app/.env"), b"TOKEN=secret".to_vec())
        .await;
    setup
        .local_fs
        .insert_file(path!("/code/app/deploy.pem"), b"-----BEGIN-----".to_vec())
        .await;
    cx.run_until_parked();
    let (_session, root) = synced_session(&setup, cx, server_cx).await;

    assert_eq!(remote_text(&setup, &root, ".env").await, None);
    assert_eq!(remote_text(&setup, &root, "deploy.pem").await, None);
    assert_eq!(
        remote_text(&setup, &root, "main.rs").await.as_deref(),
        Some("fn main() {}")
    );
}

#[gpui::test]
async fn a_file_deleted_behind_the_editor_is_not_left_in_the_copy(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    let (session, root) = synced_session(&setup, cx, server_cx).await;

    // The watcher has not reported it yet, so the worktree still lists the file.
    setup.local_fs.pause_events();
    setup
        .local_fs
        .remove_file(Path::new(path!("/code/app/src/lib.rs")), Default::default())
        .await
        .unwrap();
    sync(&session, cx, server_cx).await;

    assert_eq!(remote_text(&setup, &root, "src/lib.rs").await, None);
    setup.local_fs.unpause_events_and_flush();
}

#[gpui::test]
async fn a_symlink_is_not_copied(cx: &mut TestAppContext, server_cx: &mut TestAppContext) {
    let setup = setup(cx, server_cx).await;
    setup
        .local_fs
        .insert_symlink(path!("/code/app/link.rs"), "main.rs".into())
        .await;
    cx.run_until_parked();
    let (_session, root) = synced_session(&setup, cx, server_cx).await;

    assert_eq!(remote_text(&setup, &root, "link.rs").await, None);
    assert!(remote_text(&setup, &root, "main.rs").await.is_some());
}

#[gpui::test]
async fn a_reconnect_resends_nothing_and_still_deletes_what_went_meanwhile(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    let (session, root) = synced_session(&setup, cx, server_cx).await;
    // A reconnect is a new sync that knows nothing but what the copy's
    // manifest says.
    let (mirror_id, client, worktree) = session.read_with(cx, |session, cx| {
        (
            session.mirrors()[0].mirror_id.clone(),
            session.client().read(cx).proto_client(),
            setup
                .local_project
                .read(cx)
                .visible_worktrees(cx)
                .next()
                .unwrap(),
        )
    });
    let fresh =
        cx.new(|cx| MirrorSync::new(mirror_id, worktree, setup.local_fs.clone(), client, cx));
    // Rewritten on the other side: only a resend would undo it.
    setup
        .server_fs
        .write(&root.join("main.rs"), b"marker")
        .await
        .unwrap();
    // Removed here while nothing was connected.
    setup
        .local_fs
        .remove_file(Path::new(path!("/code/app/src/lib.rs")), Default::default())
        .await
        .unwrap();
    cx.run_until_parked();

    let synced = fresh.update(cx, |sync, cx| sync.ensure_synced(cx));
    settle(cx, server_cx).await;
    synced.await.unwrap();

    assert_eq!(
        remote_text(&setup, &root, "main.rs").await.as_deref(),
        Some("marker"),
        "what the copy already held is learned from its manifest, not sent again"
    );
    assert_eq!(remote_text(&setup, &root, "src/lib.rs").await, None);
}

#[gpui::test]
async fn a_failed_sync_says_so_and_the_next_one_recovers(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    let (session, root) = synced_session(&setup, cx, server_cx).await;
    assert_eq!(sync_status(&session, cx), SyncStatus::Idle);

    // A file where the copy needs a folder: the other side cannot write there.
    setup
        .local_fs
        .insert_tree(path!("/code/app/docs"), json!({ "guide.md": "guide" }))
        .await;
    cx.run_until_parked();
    setup
        .server_fs
        .insert_file(root.join("docs"), b"in the way".to_vec())
        .await;
    let failed = session.update(cx, |session, cx| session.ensure_synced(cx));
    settle(cx, server_cx).await;
    assert!(failed.await.is_err());
    assert!(matches!(sync_status(&session, cx), SyncStatus::Failed(_)));

    setup
        .server_fs
        .remove_file(&root.join("docs"), Default::default())
        .await
        .unwrap();
    sync(&session, cx, server_cx).await;
    assert_eq!(sync_status(&session, cx), SyncStatus::Idle);
    assert_eq!(
        remote_text(&setup, &root, "docs/guide.md").await.as_deref(),
        Some("guide")
    );
}

#[gpui::test]
async fn removing_a_worktree_drops_its_copy(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    let (session, _) = synced_session(&setup, cx, server_cx).await;
    assert_eq!(
        session.read_with(cx, |session, _| session.mirrors().len()),
        1
    );

    let worktree_id = setup.local_project.read_with(cx, |project, cx| {
        project.visible_worktrees(cx).next().unwrap().read(cx).id()
    });
    setup
        .local_project
        .update(cx, |project, cx| project.remove_worktree(worktree_id, cx));
    cx.run_until_parked();

    assert_eq!(
        session.read_with(cx, |session, _| session.mirrors().len()),
        0
    );
}

#[gpui::test]
async fn worktrees_changed_before_the_session_listened_are_found(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    let (session, _) = synced_session(&setup, cx, server_cx).await;
    setup
        .local_fs
        .insert_tree(
            path!("/code/lib"),
            json!({ "lib.rs": "pub fn shared() {}" }),
        )
        .await;
    // What happens while a session is still opening: the project changes
    // before the session is listening to it.
    session.update(cx, |session, _| session._subscriptions.clear());
    let added = setup.local_project.update(cx, |project, cx| {
        project.find_or_create_worktree(path!("/code/lib"), true, cx)
    });
    cx.run_until_parked();
    added.await.unwrap();
    let app_id = setup.local_project.read_with(cx, |project, cx| {
        project
            .visible_worktrees(cx)
            .find(|worktree| worktree.read(cx).abs_path().as_ref() == Path::new(path!("/code/app")))
            .unwrap()
            .read(cx)
            .id()
    });
    setup
        .local_project
        .update(cx, |project, cx| project.remove_worktree(app_id, cx));
    cx.run_until_parked();
    assert_eq!(
        session.read_with(cx, |session, _| session.mirrors().len()),
        1
    );

    session.update(cx, |session, cx| {
        session.reconcile_worktrees(&setup.local_project, cx)
    });
    settle(cx, server_cx).await;
    sync(&session, cx, server_cx).await;

    session.read_with(cx, |session, _| {
        assert!(
            session
                .mirror_for(Path::new(path!("/code/lib/lib.rs")))
                .is_some()
        );
        assert!(
            session
                .mirror_for(Path::new(path!("/code/app/main.rs")))
                .is_none()
        );
        assert_eq!(session.mirrors().len(), 1);
    });
}

#[gpui::test]
async fn a_folder_that_cannot_be_copied_fails_the_sync_that_waits_for_it(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    let (session, _) = synced_session(&setup, cx, server_cx).await;
    setup
        .local_fs
        .insert_tree(
            path!("/code/lib"),
            json!({ "lib.rs": "pub fn shared() {}" }),
        )
        .await;
    // The other side is gone before the folder is added.
    server_cx.update(|_| drop(setup.headless.clone()));
    let headless = setup.headless.downgrade();
    drop(setup.headless);
    server_cx.run_until_parked();
    assert!(headless.upgrade().is_none(), "the server side is gone");

    let added = setup.local_project.update(cx, |project, cx| {
        project.find_or_create_worktree(path!("/code/lib"), true, cx)
    });
    cx.run_until_parked();
    added.await.unwrap();
    let synced = session.update(cx, |session, cx| session.ensure_synced(cx));
    settle(cx, server_cx).await;

    assert!(
        synced.await.is_err(),
        "a copy that could not be made is not reported as in sync"
    );
}

#[gpui::test]
async fn a_machine_that_cannot_name_this_installation_is_not_connected_to(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    setup.directory.0.borrow_mut().hosts = vec![host("win", true, true)];
    let hosts = cx
        .update(|cx| ExecutionHosts::set_global(Rc::new(setup.directory.clone()), None, IDLE, cx));

    let session = hosts.update(cx, |hosts, cx| {
        hosts.session(&setup.local_project, "win", cx)
    });
    settle(cx, server_cx).await;

    assert_eq!(session.await.unwrap_err(), HostError::NoInstallation);
    assert!(setup.directory.0.borrow().connects.is_empty());
}

#[gpui::test]
async fn a_change_while_a_sync_runs_does_not_cancel_it(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    let (session, root) = synced_session(&setup, cx, server_cx).await;
    let local_main = Path::new(path!("/code/app/main.rs"));
    // Holding the turn stands in for a sync that is slow.
    let turn = session.read_with(cx, |session, cx| session.mirrors()[0].sync.read(cx).turn());
    let held = turn.lock().await;

    setup.local_fs.write(local_main, b"one").await.unwrap();
    pump_watcher(cx);
    setup.local_fs.write(local_main, b"two").await.unwrap();
    cx.run_until_parked();
    drop(held);
    // No time passes: only a sync that was already under way can have run.
    settle(cx, server_cx).await;
    assert_eq!(
        remote_text(&setup, &root, "main.rs").await.as_deref(),
        Some("two"),
        "the sync that was under way ran to its end"
    );

    pump_watcher(cx);
    settle(cx, server_cx).await;
    assert_eq!(sync_status(&session, cx), SyncStatus::Idle);
    assert_eq!(
        remote_text(&setup, &root, "main.rs").await.as_deref(),
        Some("two")
    );
}

/// The file watcher reports after its own delay, then the sync waits out the
/// debounce.
fn pump_watcher(cx: &mut TestAppContext) {
    for _ in 0..2 {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
    }
}

fn count_sync_notifications(
    session: &Entity<ExecutionSession>,
    cx: &mut TestAppContext,
) -> (Rc<std::cell::Cell<usize>>, gpui::Subscription) {
    let sync = session.read_with(cx, |session, _| session.mirrors()[0].sync.clone());
    let count = Rc::new(std::cell::Cell::new(0));
    let subscription = cx.update(|cx| {
        let count = count.clone();
        cx.observe(&sync, move |_, _| count.set(count.get() + 1))
    });
    (count, subscription)
}

#[gpui::test]
async fn changes_to_files_the_copy_does_not_hold_start_no_sync(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    expand_ignored_target(&setup, cx).await;
    let (session, root) = synced_session(&setup, cx, server_cx).await;
    let (passes, _subscription) = count_sync_notifications(&session, cx);

    setup
        .local_fs
        .write(Path::new(path!("/code/app/target/new.o")), b"object")
        .await
        .unwrap();
    setup
        .local_fs
        .insert_file(path!("/code/app/.env.local"), b"TOKEN=1".to_vec())
        .await;
    pump_watcher(cx);
    settle(cx, server_cx).await;
    assert_eq!(
        passes.get(),
        0,
        "a build writing into an ignored folder must not make every change a full pass over the worktree"
    );

    setup
        .local_fs
        .write(Path::new(path!("/code/app/main.rs")), b"fn main() { go() }")
        .await
        .unwrap();
    pump_watcher(cx);
    settle(cx, server_cx).await;
    assert!(
        passes.get() > 0,
        "a saved file is still synced by the watcher"
    );
    assert_eq!(
        remote_text(&setup, &root, "main.rs").await.as_deref(),
        Some("fn main() { go() }")
    );
}

#[gpui::test]
async fn a_deletion_the_watcher_reports_is_synced_without_being_asked(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    let (_session, root) = synced_session(&setup, cx, server_cx).await;

    setup
        .local_fs
        .remove_file(Path::new(path!("/code/app/src/lib.rs")), Default::default())
        .await
        .unwrap();
    pump_watcher(cx);
    settle(cx, server_cx).await;

    assert_eq!(remote_text(&setup, &root, "src/lib.rs").await, None);
}

#[gpui::test]
async fn a_name_windows_cannot_keep_is_skipped_with_a_warning_and_the_sync_goes_on(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    setup
        .local_fs
        .insert_file(path!("/code/app/con.txt"), b"a device name".to_vec())
        .await;
    cx.run_until_parked();
    setup.directory.0.borrow_mut().hosts = vec![host("win", true, true)];
    let session = ask(&setup, "win", cx);
    settle(cx, server_cx).await;
    let session = session.await.unwrap();

    let synced = session.update(cx, |session, cx| session.ensure_synced(cx));
    settle(cx, server_cx).await;
    synced
        .await
        .expect("a file left out of the copy does not fail the sync");

    let root = session.read_with(cx, |session, _| session.mirrors()[0].remote_root.clone());
    assert_eq!(remote_text(&setup, &root, "con.txt").await, None);
    assert_eq!(
        remote_text(&setup, &root, "main.rs").await.as_deref(),
        Some("fn main() {}")
    );
    let skipped = session.read_with(cx, |session, cx| {
        session.mirrors()[0].sync.read(cx).skipped_files().to_vec()
    });
    assert_eq!(skipped.len(), 1);
    assert!(skipped[0].path.ends_with("con.txt"));
    assert_eq!(sync_status(&session, cx), SyncStatus::Idle);
}

#[gpui::test]
async fn a_refused_batch_does_not_keep_the_batches_after_it_from_being_sent(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    let (session, root) = synced_session(&setup, cx, server_cx).await;
    // Each is a batch of its own; the first is the one the other side refuses,
    // because a file is where it needs a folder.
    let names = [
        "docs/guide.md",
        "f1.bin",
        "f2.bin",
        "f3.bin",
        "f4.bin",
        "f5.bin",
        "f6.bin",
    ];
    let content = "x".repeat(700 * 1024);
    setup
        .local_fs
        .insert_tree(
            path!("/code/app"),
            json!({
                "docs": { "guide.md": content },
                "f1.bin": content,
                "f2.bin": content,
                "f3.bin": content,
                "f4.bin": content,
                "f5.bin": content,
                "f6.bin": content,
            }),
        )
        .await;
    cx.run_until_parked();
    setup
        .server_fs
        .insert_file(root.join("docs"), b"in the way".to_vec())
        .await;

    let synced = session.update(cx, |session, cx| session.ensure_synced(cx));
    settle(cx, server_cx).await;
    let error = synced.await.expect_err("a refusal fails the sync");

    assert!(format!("{error:#}").contains("docs/guide.md"), "{error:#}");
    assert!(
        matches!(sync_status(&session, cx), SyncStatus::Failed(message) if message.contains("docs/guide.md"))
    );
    for name in &names[1..] {
        assert!(
            remote_text(&setup, &root, name).await.is_some(),
            "{name} was held back by the refusal of another file"
        );
    }
}

#[gpui::test]
async fn a_refused_deletion_does_not_keep_the_new_files_from_being_sent(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    let (session, root) = synced_session(&setup, cx, server_cx).await;
    // A link where a folder was: the other side never deletes through one.
    setup
        .server_fs
        .remove_dir(
            &root.join("src"),
            fs::RemoveOptions {
                recursive: true,
                ignore_if_not_exists: false,
            },
        )
        .await
        .unwrap();
    setup
        .server_fs
        .insert_symlink(root.join("src"), "/elsewhere".into())
        .await;
    setup
        .local_fs
        .remove_file(Path::new(path!("/code/app/src/lib.rs")), Default::default())
        .await
        .unwrap();
    setup
        .local_fs
        .insert_file(path!("/code/app/new.txt"), b"new".to_vec())
        .await;
    cx.run_until_parked();

    let synced = session.update(cx, |session, cx| session.ensure_synced(cx));
    settle(cx, server_cx).await;
    let error = synced.await.expect_err("a refusal fails the sync");

    assert!(format!("{error:#}").contains("src/lib.rs"), "{error:#}");
    assert_eq!(
        remote_text(&setup, &root, "new.txt").await.as_deref(),
        Some("new"),
        "the files still to be copied are sent whatever happened to the deletion"
    );
}

#[gpui::test]
async fn a_copy_that_could_not_be_made_is_tried_again_by_the_next_sync(
    cx: &mut TestAppContext,
    server_cx: &mut TestAppContext,
) {
    let setup = setup(cx, server_cx).await;
    let (session, _) = synced_session(&setup, cx, server_cx).await;
    setup
        .local_fs
        .insert_tree(
            path!("/code/lib"),
            json!({ "lib.rs": "pub fn shared() {}" }),
        )
        .await;
    // Copies are made under a folder that is, for now, a file.
    let in_the_way = Path::new(path!("/blocked"));
    setup
        .server_fs
        .insert_file(in_the_way, b"in the way".to_vec())
        .await;
    setup.headless.update(server_cx, |headless, _| {
        headless.set_execution_mirrors_root(in_the_way.join("copies"))
    });
    let added = setup.local_project.update(cx, |project, cx| {
        project.find_or_create_worktree(path!("/code/lib"), true, cx)
    });
    cx.run_until_parked();
    added.await.unwrap();
    let failed = session.update(cx, |session, cx| session.ensure_synced(cx));
    settle(cx, server_cx).await;
    assert!(failed.await.is_err(), "the copy could not be made");

    setup
        .server_fs
        .remove_file(in_the_way, Default::default())
        .await
        .unwrap();
    let again = session.update(cx, |session, cx| session.ensure_synced(cx));
    settle(cx, server_cx).await;
    again
        .await
        .expect("what was in the way is gone, so the copy is made now");

    let lib_root = session
        .read_with(cx, |session, _| {
            session
                .mirror_for(Path::new(path!("/code/lib/lib.rs")))
                .map(|mirror| mirror.remote_root.clone())
        })
        .expect("the new folder has a copy");
    assert_eq!(
        remote_text(&setup, &lib_root, "lib.rs").await.as_deref(),
        Some("pub fn shared() {}")
    );
}
