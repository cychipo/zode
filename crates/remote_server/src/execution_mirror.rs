//! The copies of other machines' worktrees that this machine builds and runs.
//!
//! Each copy lives in a directory of its own under the data directory, named by
//! an identifier the other machine derives. The identifier is the only thing
//! the other machine sends: this side alone turns it into a path, so nothing it
//! asks for can land outside the copies. That keeps a peer's files out of the
//! rest of this machine; the peer itself can still run commands here (see
//! `host_processes`).

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use anyhow::{Context as _, Result};
use fs::Fs;
use gpui::{AsyncApp, Entity};
use rpc::TypedEnvelope;
use sha2::Digest as _;
use util::ResultExt as _;

use crate::headless_project::HeadlessProject;

const MIRROR_ID_LENGTHS: std::ops::RangeInclusive<usize> = 16..=64;

/// Copies one run of this server may open: any identifier of the right shape
/// makes a folder, so what a peer can create here is bounded by this. It counts
/// from the server's start, not per connection, because the folders outlive
/// the connections that made them.
const MAX_MIRRORS: usize = 64;

/// The directory a copy lives in, or an error for an identifier that is not
/// lowercase hex of a sensible length -- which rules out separators, `..`,
/// drive letters and everything else a path could be made of.
pub(crate) fn mirror_directory(mirrors_root: &Path, mirror_id: &str) -> Result<PathBuf> {
    anyhow::ensure!(
        MIRROR_ID_LENGTHS.contains(&mirror_id.len())
            && mirror_id
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
        "not an execution mirror identifier: {mirror_id:?}"
    );
    Ok(mirrors_root.join(mirror_id))
}

pub(crate) fn default_mirrors_root() -> PathBuf {
    paths::data_dir().join("execution-mirrors")
}

pub(crate) async fn handle_resolve_execution_mirror(
    this: Entity<HeadlessProject>,
    envelope: TypedEnvelope<proto::ResolveExecutionMirror>,
    cx: AsyncApp,
) -> Result<proto::ResolveExecutionMirrorResponse> {
    let (fs, root): (Arc<dyn Fs>, PathBuf) = this.read_with(&cx, |this, _| {
        (this.fs.clone(), this.execution_mirrors_root.clone())
    });
    let mirror_id = &envelope.payload.mirror_id;
    let directory = mirror_directory(&root, mirror_id)?;
    let manifests = this.read_with(&cx, |this, _| this.execution_mirrors.clone());
    let manifest = manifests.for_mirror(mirror_id)?;
    let is_new = !fs.is_dir(&directory).await;
    fs.create_dir(&directory)
        .await
        .with_context(|| format!("creating {}", directory.display()))?;
    if is_new {
        // A manifest left from a copy whose folder was deleted would claim
        // files that are no longer there, and they would never be sent again.
        *manifest.lock().await = Some(Manifest::new());
        fs.remove_file(
            &manifest_path(&root, mirror_id),
            fs::RemoveOptions {
                recursive: false,
                ignore_if_not_exists: true,
            },
        )
        .await?;
    }
    Ok(proto::ResolveExecutionMirrorResponse {
        path: directory.to_string_lossy().into_owned(),
    })
}

/// The files written into each copy, by path relative to the copy, with the
/// SHA-256 of what was written. Only these are ever deleted, so a build's own
/// output in the copy survives every sync.
type Manifest = std::collections::BTreeMap<String, String>;

/// Every copy's manifest, loaded once and then changed under its own lock:
/// several batches of one copy arrive at once, and each must see the others'
/// changes before writing the manifest back. An entry is never dropped, which
/// is what makes [`MAX_MIRRORS`] a bound on the copies opened since the server
/// started.
#[derive(Default)]
pub(crate) struct MirrorManifests {
    by_mirror: parking_lot::Mutex<HashMap<String, Arc<futures::lock::Mutex<Option<Manifest>>>>>,
}

impl MirrorManifests {
    fn for_mirror(&self, mirror_id: &str) -> Result<Arc<futures::lock::Mutex<Option<Manifest>>>> {
        let mut by_mirror = self.by_mirror.lock();
        anyhow::ensure!(
            by_mirror.contains_key(mirror_id) || by_mirror.len() < MAX_MIRRORS,
            "this machine has already opened {MAX_MIRRORS} copies since Zode started here; restart Zode on it to open others"
        );
        Ok(by_mirror.entry(mirror_id.to_string()).or_default().clone())
    }
}

fn manifest_path(mirrors_root: &Path, mirror_id: &str) -> PathBuf {
    mirrors_root.join(format!("{mirror_id}.manifest.json"))
}

async fn load_manifest(fs: &dyn Fs, path: &Path) -> Result<Manifest> {
    if !fs.is_file(path).await {
        return Ok(Manifest::new());
    }
    let text = fs.load(path).await?;
    // A damaged manifest only costs sending the files again.
    Ok(serde_json::from_str(&text).unwrap_or_else(|error| {
        log::warn!("ignoring the damaged manifest {}: {error}", path.display());
        Manifest::new()
    }))
}

async fn save_manifest(fs: &dyn Fs, path: &Path, manifest: &Manifest) -> Result<()> {
    fs.atomic_write(path.to_path_buf(), serde_json::to_string(manifest)?)
        .await
}

/// A path the other machine sent, as a path inside `mirror_directory`. Only
/// portable paths are accepted (see [`util::paths::is_portable_relative_path`]):
/// no `..`, `.`, empty parts, roots, drive letters, backslashes or NULs, so
/// nothing can name a place outside the copy on any platform, and none of the
/// names Windows would not keep as named, since the manifest would record a
/// file that is not there. Refused on every platform, so a copy behaves the
/// same wherever it lives; the other machine leaves such files out itself.
pub(crate) fn path_in_mirror(mirror_directory: &Path, relative: &str) -> Result<PathBuf> {
    anyhow::ensure!(
        util::paths::is_portable_relative_path(relative),
        "not a path inside a copy: {relative:?}"
    );
    Ok(relative
        .split('/')
        .fold(mirror_directory.to_path_buf(), |path, component| {
            path.join(component)
        }))
}

/// How many refused files a failure names; the rest are only counted.
const MAX_NAMED_REFUSALS: usize = 20;

/// The files of a batch that could not be handled, so one of them never keeps
/// the others from being: every file is tried, and the failure names the ones
/// that were refused and why.
#[derive(Default)]
struct Refusals {
    total: usize,
    named: Vec<String>,
}

impl Refusals {
    fn add(&mut self, path: &str, error: &anyhow::Error) {
        self.total += 1;
        if self.named.len() < MAX_NAMED_REFUSALS {
            self.named.push(format!("{path}: {error:#}"));
        }
    }

    fn into_result(self, what: &str) -> Result<()> {
        if self.total == 0 {
            return Ok(());
        }
        let mut message = format!("{} files could not be {what}:", self.total);
        for line in &self.named {
            message.push_str("\n  ");
            message.push_str(line);
        }
        if self.total > self.named.len() {
            message.push_str(&format!("\n  and {} more", self.total - self.named.len()));
        }
        Err(anyhow::anyhow!(message))
    }
}

/// Refuses a target whose way down from the copy's folder passes through a
/// link: a build may leave one pointing anywhere, and writing or deleting
/// through it would reach outside the copy.
async fn ensure_no_links(fs: &dyn Fs, mirror_directory: &Path, target: &Path) -> Result<()> {
    let relative = target
        .strip_prefix(mirror_directory)
        .context("the path is inside the copy")?;
    let mut current = mirror_directory.to_path_buf();
    let mut steps = vec![current.clone()];
    for component in relative.components() {
        current.push(component);
        steps.push(current.clone());
    }
    for step in steps {
        if let Some(metadata) = fs.metadata(&step).await?
            && metadata.is_symlink
        {
            anyhow::bail!(
                "{} is a link, which a copy's files are never written through",
                step.display()
            );
        }
    }
    Ok(())
}

/// The written paths by their lowercase spelling, to find in one lookup a path
/// that differs from another only in case.
fn lowercase_index(manifest: &Manifest) -> HashMap<String, String> {
    manifest
        .keys()
        .map(|path| (path.to_lowercase(), path.clone()))
        .collect()
}

/// Whether `path` names, on a filesystem that ignores case, a file already
/// written under another spelling -- which would silently overwrite it.
fn collides_ignoring_case(index: &HashMap<String, String>, path: &str) -> Option<String> {
    index
        .get(&path.to_lowercase())
        .filter(|existing| existing.as_str() != path)
        .cloned()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len() / 2)
        .filter_map(|index| u8::from_str_radix(text.get(index * 2..index * 2 + 2)?, 16).ok())
        .collect()
}

struct MirrorContext {
    fs: Arc<dyn Fs>,
    directory: PathBuf,
    /// Beside the copy, on the same disk, so a finished file moves into place
    /// in one step, and never among the copy's own files.
    temporary_directory: PathBuf,
    manifest_path: PathBuf,
    manifest: Arc<futures::lock::Mutex<Option<Manifest>>>,
}

fn mirror_context(
    this: &Entity<HeadlessProject>,
    mirror_id: &str,
    cx: &AsyncApp,
) -> Result<MirrorContext> {
    let (fs, manifests, root) = this.read_with(cx, |this, _| {
        (
            this.fs.clone(),
            this.execution_mirrors.clone(),
            this.execution_mirrors_root.clone(),
        )
    });
    let directory = mirror_directory(&root, mirror_id)?;
    Ok(MirrorContext {
        fs,
        directory,
        temporary_directory: root.join(format!("{mirror_id}.sync")),
        manifest_path: manifest_path(&root, mirror_id),
        manifest: manifests.for_mirror(mirror_id)?,
    })
}

pub(crate) async fn handle_get_mirror_manifest(
    this: Entity<HeadlessProject>,
    envelope: TypedEnvelope<proto::GetMirrorManifest>,
    cx: AsyncApp,
) -> Result<proto::GetMirrorManifestResponse> {
    let mirror = mirror_context(&this, &envelope.payload.mirror_id, &cx)?;
    let mut manifest = mirror.manifest.lock().await;
    let manifest = match &mut *manifest {
        Some(manifest) => manifest,
        empty => empty.insert(load_manifest(mirror.fs.as_ref(), &mirror.manifest_path).await?),
    };
    Ok(proto::GetMirrorManifestResponse {
        entries: manifest
            .iter()
            .map(|(path, sha256)| proto::MirrorManifestEntry {
                path: path.clone(),
                sha256: unhex(sha256),
            })
            .collect(),
    })
}

pub(crate) async fn handle_write_mirror_files(
    this: Entity<HeadlessProject>,
    envelope: TypedEnvelope<proto::WriteMirrorFiles>,
    cx: AsyncApp,
) -> Result<proto::Ack> {
    let mirror = mirror_context(&this, &envelope.payload.mirror_id, &cx)?;
    let case_sensitive = mirror.fs.is_case_sensitive().await;
    let mut manifest = mirror.manifest.lock().await;
    let manifest = match &mut *manifest {
        Some(manifest) => manifest,
        empty => empty.insert(load_manifest(mirror.fs.as_ref(), &mirror.manifest_path).await?),
    };
    let mut lowercase = (!case_sensitive).then(|| lowercase_index(manifest));
    let mut refusals = Refusals::default();
    for file in envelope.payload.files {
        let path = file.path.clone();
        if let Err(error) = write_one(&mirror, manifest, lowercase.as_mut(), file).await {
            refusals.add(&path, &error);
        }
    }
    // What was written stays recorded even when other files were not, so it is
    // never sent again; a failure to record it must not hide why files were refused.
    let saved = save_manifest(mirror.fs.as_ref(), &mirror.manifest_path, manifest).await;
    refusals.into_result("written")?;
    saved?;
    Ok(proto::Ack {})
}

async fn write_one(
    mirror: &MirrorContext,
    manifest: &mut Manifest,
    lowercase: Option<&mut HashMap<String, String>>,
    file: proto::MirrorFile,
) -> Result<()> {
    let target = path_in_mirror(&mirror.directory, &file.path)?;
    anyhow::ensure!(
        sha2::Sha256::digest(&file.content).as_slice() == file.sha256.as_slice(),
        "{} arrived damaged: its content does not match its hash",
        file.path
    );
    if let Some(lowercase) = &lowercase
        && let Some(existing) = collides_ignoring_case(lowercase, &file.path)
    {
        anyhow::bail!(
            "{} and {existing} differ only in case, which this machine's filesystem cannot keep apart",
            file.path
        );
    }
    ensure_no_links(mirror.fs.as_ref(), &mirror.directory, &target).await?;
    // Written aside and moved over the target, so a build never reads half a file.
    static NEXT_TEMPORARY: AtomicU64 = AtomicU64::new(0);
    let temporary = mirror.temporary_directory.join(format!(
        "{}-{}",
        std::process::id(),
        NEXT_TEMPORARY.fetch_add(1, Ordering::Relaxed)
    ));
    let moved = match mirror.fs.write(&temporary, &file.content).await {
        Ok(()) => {
            mirror
                .fs
                .rename(
                    &temporary,
                    &target,
                    fs::RenameOptions {
                        overwrite: true,
                        ignore_if_exists: false,
                        create_parents: true,
                    },
                )
                .await
        }
        Err(error) => Err(error),
    };
    if let Err(error) = moved {
        mirror
            .fs
            .remove_file(
                &temporary,
                fs::RemoveOptions {
                    recursive: false,
                    ignore_if_not_exists: true,
                },
            )
            .await
            .log_err();
        return Err(error);
    }
    if let Some(mode) = file.mode {
        apply_mode(&target, mode)
            .await
            .with_context(|| format!("setting the permissions of {}", file.path))?;
    }
    if let Some(lowercase) = lowercase {
        lowercase.insert(file.path.to_lowercase(), file.path.clone());
    }
    manifest.insert(file.path, hex(&file.sha256));
    Ok(())
}

/// Gives a written file the permissions it had on the machine it came from, so
/// scripts and tools stay runnable. Only the read, write and execute bits are
/// applied: a copy never holds a setuid, setgid or sticky file. Windows keeps
/// no such bits.
#[cfg(unix)]
async fn apply_mode(target: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;

    let target = target.to_path_buf();
    smol::unblock(move || {
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode & 0o777))
    })
    .await?;
    Ok(())
}

#[cfg(not(unix))]
async fn apply_mode(_target: &Path, _mode: u32) -> Result<()> {
    Ok(())
}

pub(crate) async fn handle_delete_mirror_paths(
    this: Entity<HeadlessProject>,
    envelope: TypedEnvelope<proto::DeleteMirrorPaths>,
    cx: AsyncApp,
) -> Result<proto::Ack> {
    let mirror = mirror_context(&this, &envelope.payload.mirror_id, &cx)?;
    let mut manifest = mirror.manifest.lock().await;
    let manifest = match &mut *manifest {
        Some(manifest) => manifest,
        empty => empty.insert(load_manifest(mirror.fs.as_ref(), &mirror.manifest_path).await?),
    };
    let mut refusals = Refusals::default();
    for path in envelope.payload.paths {
        if !manifest.contains_key(&path) {
            continue;
        }
        match delete_one(&mirror, &path).await {
            Ok(()) => {
                manifest.remove(&path);
            }
            Err(error) => refusals.add(&path, &error),
        }
    }
    // What was removed stays recorded as removed even when other files were not.
    let saved = save_manifest(mirror.fs.as_ref(), &mirror.manifest_path, manifest).await;
    refusals.into_result("removed")?;
    saved?;
    Ok(proto::Ack {})
}

/// Removes a file written by an earlier sync, and the folders that leaves
/// empty: a folder that stayed behind would keep a file of the same name, which
/// the other machine may now have, from being written.
async fn delete_one(mirror: &MirrorContext, path: &str) -> Result<()> {
    let target = path_in_mirror(&mirror.directory, path)?;
    ensure_no_links(mirror.fs.as_ref(), &mirror.directory, &target).await?;
    mirror
        .fs
        .remove_file(
            &target,
            fs::RemoveOptions {
                recursive: false,
                ignore_if_not_exists: true,
            },
        )
        .await?;
    let mut folder = target.parent();
    while let Some(current) = folder.filter(|current| *current != mirror.directory.as_path()) {
        // A folder that still holds something -- a build's output -- refuses.
        let removed = mirror
            .fs
            .remove_dir(
                current,
                fs::RemoveOptions {
                    recursive: false,
                    ignore_if_not_exists: true,
                },
            )
            .await;
        if removed.is_err() {
            break;
        }
        folder = current.parent();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_kept_inside_the_copy() {
        let root = Path::new("/mirrors/abc");
        assert_eq!(
            path_in_mirror(root, "src/main.rs").unwrap(),
            root.join("src").join("main.rs")
        );
        for hostile in [
            "", "..", "a/../b", "/abs", "a\\b", "C:x", "a//b", "./a", "a/", "\0",
        ] {
            assert!(path_in_mirror(root, hostile).is_err(), "{hostile:?}");
        }
    }

    #[test]
    fn two_spellings_of_one_name_collide_where_case_is_ignored() {
        let manifest = Manifest::from([("src/Main.rs".to_string(), String::new())]);
        let index = lowercase_index(&manifest);
        assert_eq!(
            collides_ignoring_case(&index, "src/main.rs").as_deref(),
            Some("src/Main.rs")
        );
        assert_eq!(collides_ignoring_case(&index, "src/Main.rs"), None);
        assert_eq!(collides_ignoring_case(&index, "src/other.rs"), None);
    }

    #[test]
    fn names_windows_would_not_keep_are_refused() {
        let root = Path::new("/mirrors/abc");
        for refused in [
            "NUL", "src/con", "aux.txt", "COM1", "lpt9.log", "notes.", "dir /x",
        ] {
            assert!(path_in_mirror(root, refused).is_err(), "{refused:?}");
        }
        for kept in [
            "console.rs",
            "COM10",
            "auxiliary.txt",
            ".gitignore",
            "a.b.c",
        ] {
            assert!(path_in_mirror(root, kept).is_ok(), "{kept:?}");
        }
    }

    #[test]
    fn hashes_survive_the_manifest() {
        let bytes = [0u8, 15, 16, 255];
        assert_eq!(unhex(&hex(&bytes)), bytes);
    }
}
