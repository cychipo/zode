//! Provides constructs for the Zode app version and release channel.

#![deny(missing_docs)]

use std::{env, str::FromStr, sync::LazyLock};

use gpui::{App, Global, SharedString};
use semver::Version;

/// stable | dev | nightly | preview
pub static RELEASE_CHANNEL_NAME: LazyLock<String> = LazyLock::new(|| {
    if cfg!(debug_assertions) {
        env::var("ZODE_RELEASE_CHANNEL").unwrap_or_else(|_| {
            include_str!("../../zode/RELEASE_CHANNEL")
                .trim()
                .to_string()
        })
    } else {
        include_str!("../../zode/RELEASE_CHANNEL")
            .trim()
            .to_string()
    }
});

#[doc(hidden)]
pub static RELEASE_CHANNEL: LazyLock<ReleaseChannel> =
    LazyLock::new(|| match ReleaseChannel::from_str(&RELEASE_CHANNEL_NAME) {
        Ok(channel) => channel,
        _ => panic!("invalid release channel {}", *RELEASE_CHANNEL_NAME),
    });

/// The GitHub repository this build's releases are published to.
///
/// One spelling, because more than one thing now downloads from it: the
/// in-app updater fetches the app, and the database panel fetches driver
/// sidecars, which are published as assets of the very same release. Two
/// copies of this string would be two things to change and one to forget.
pub const RELEASE_REPO: &str = "tgiap04/zode";

/// The AppUserModelID of the current release channel, Windows only. See
/// [`ReleaseChannel::app_user_model_id`].
#[cfg(target_os = "windows")]
pub fn app_user_model_id() -> &'static str {
    RELEASE_CHANNEL.app_user_model_id()
}

/// The app identifier for the current release channel, Windows only.
#[cfg(target_os = "windows")]
pub fn app_identifier() -> &'static str {
    match *RELEASE_CHANNEL {
        ReleaseChannel::Dev => "Zode-Editor-Dev",
        ReleaseChannel::Nightly => "Zode-Editor-Nightly",
        ReleaseChannel::Preview => "Zode-Editor-Preview",
        ReleaseChannel::Stable => "Zode-Editor-Stable",
    }
}

/// The Git commit SHA that Zode was built at.
#[derive(Clone, Eq, Debug, PartialEq)]
pub struct AppCommitSha(String);

struct GlobalAppCommitSha(AppCommitSha);

impl Global for GlobalAppCommitSha {}

impl AppCommitSha {
    /// Creates a new [`AppCommitSha`].
    pub fn new(sha: String) -> Self {
        AppCommitSha(sha)
    }

    /// Returns the global [`AppCommitSha`], if one is set.
    pub fn try_global(cx: &App) -> Option<AppCommitSha> {
        cx.try_global::<GlobalAppCommitSha>()
            .map(|sha| sha.0.clone())
    }

    /// Sets the global [`AppCommitSha`].
    pub fn set_global(sha: AppCommitSha, cx: &mut App) {
        cx.set_global(GlobalAppCommitSha(sha))
    }

    /// Returns the full commit SHA.
    pub fn full(&self) -> String {
        self.0.to_string()
    }

    /// Returns the short (7 character) commit SHA.
    pub fn short(&self) -> String {
        self.0.chars().take(7).collect()
    }
}

struct GlobalAppVersion(Version);

impl Global for GlobalAppVersion {}

/// The version of Zode.
pub struct AppVersion;

impl AppVersion {
    /// Load the app version from env.
    pub fn load(
        pkg_version: &str,
        build_id: Option<&str>,
        commit_sha: Option<AppCommitSha>,
    ) -> Version {
        let mut version: Version = if let Ok(from_env) = env::var("ZODE_APP_VERSION") {
            from_env.parse().expect("invalid ZODE_APP_VERSION")
        } else {
            pkg_version.parse().expect("invalid version in Cargo.toml")
        };
        let mut pre = String::from(RELEASE_CHANNEL.dev_name());

        if let Some(build_id) = build_id {
            pre.push('.');
            pre.push_str(&build_id);
        }

        if let Some(sha) = commit_sha {
            pre.push('.');
            pre.push_str(&sha.0);
        }
        if let Ok(build) = semver::BuildMetadata::new(&pre) {
            version.build = build;
        }

        version
    }

    /// Returns the global version number.
    pub fn global(cx: &App) -> Version {
        if cx.has_global::<GlobalAppVersion>() {
            cx.global::<GlobalAppVersion>().0.clone()
        } else {
            Version::new(0, 0, 0)
        }
    }

    /// The version as people read it: `0.1.5`, or `0.1.5-beta.1` for a
    /// prerelease.
    ///
    /// The build metadata `load` attaches -- channel, build number, commit --
    /// is dropped. Every surface that shows a version names the channel and the
    /// commit separately or not at all, and a `+stable.42.<sha>` suffix beside
    /// them reads as noise. The About window's "Version" line keeps the full
    /// form, because that one is for bug reports.
    pub fn display(cx: &App) -> SharedString {
        without_build_metadata(Self::global(cx)).to_string().into()
    }
}

fn without_build_metadata(mut version: Version) -> Version {
    version.build = semver::BuildMetadata::EMPTY;
    version
}

/// A Zode release channel.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Default)]
pub enum ReleaseChannel {
    /// The development release channel.
    ///
    /// Used for local debug builds of Zode.
    #[default]
    Dev,

    /// The Nightly release channel.
    Nightly,

    /// The Preview release channel.
    Preview,

    /// The Stable release channel.
    Stable,
}

struct GlobalReleaseChannel(ReleaseChannel);

impl Global for GlobalReleaseChannel {}

/// Initializes the release channel.
pub fn init(app_version: Version, cx: &mut App) {
    cx.set_global(GlobalAppVersion(app_version));
    cx.set_global(GlobalReleaseChannel(*RELEASE_CHANNEL))
}

/// Initializes the release channel for tests that rely on fake release channel.
pub fn init_test(app_version: Version, release_channel: ReleaseChannel, cx: &mut App) {
    cx.set_global(GlobalAppVersion(app_version));
    cx.set_global(GlobalReleaseChannel(release_channel))
}

impl ReleaseChannel {
    /// All release channels.
    pub const ALL: [ReleaseChannel; 4] = [
        ReleaseChannel::Dev,
        ReleaseChannel::Nightly,
        ReleaseChannel::Preview,
        ReleaseChannel::Stable,
    ];

    /// Returns the global [`ReleaseChannel`].
    pub fn global(cx: &App) -> Self {
        cx.global::<GlobalReleaseChannel>().0
    }

    /// Returns the global [`ReleaseChannel`], if one is set.
    pub fn try_global(cx: &App) -> Option<Self> {
        cx.try_global::<GlobalReleaseChannel>()
            .map(|channel| channel.0)
    }

    /// Returns whether we want to poll for updates for this [`ReleaseChannel`]
    pub fn poll_for_updates(&self) -> bool {
        !matches!(self, ReleaseChannel::Dev)
    }

    /// Returns the display name for this [`ReleaseChannel`].
    pub fn display_name(&self) -> &'static str {
        match self {
            ReleaseChannel::Dev => "Zode",
            ReleaseChannel::Nightly => "Zode Nightly",
            ReleaseChannel::Preview => "Zode Preview",
            ReleaseChannel::Stable => "Zode",
        }
    }

    /// Returns the programmatic name for this [`ReleaseChannel`].
    pub fn dev_name(&self) -> &'static str {
        match self {
            ReleaseChannel::Dev => "dev",
            ReleaseChannel::Nightly => "nightly",
            ReleaseChannel::Preview => "preview",
            ReleaseChannel::Stable => "stable",
        }
    }

    /// Returns the application ID that's used by Wayland as application ID
    /// and WM_CLASS on X11.
    /// This also has to match the bundle identifier for Zode on macOS.
    pub fn app_id(&self) -> &'static str {
        match self {
            ReleaseChannel::Dev => "io.github.tgiap04.zode.dev",
            ReleaseChannel::Nightly => "io.github.tgiap04.zode.nightly",
            ReleaseChannel::Preview => "io.github.tgiap04.zode.preview",
            ReleaseChannel::Stable => "io.github.tgiap04.zode",
        }
    }

    /// Returns the AppUserModelID Windows groups this channel's windows and
    /// toasts under: the installer gives it to the Start menu shortcut, and
    /// toasts posted under an ID that no shortcut carries are refused. Must
    /// match `$appUserId` in `script/bundle-windows.ps1`.
    pub fn app_user_model_id(&self) -> &'static str {
        self.app_id()
    }

    /// Returns the query parameter for this [`ReleaseChannel`].
    pub fn release_query_param(&self) -> Option<&'static str> {
        match self {
            Self::Dev => None,
            Self::Nightly => Some("nightly=1"),
            Self::Preview => Some("preview=1"),
            Self::Stable => None,
        }
    }
}

/// Error indicating that release channel string does not match any known release channel names.
#[derive(Copy, Clone, Debug, Hash, PartialEq)]
pub struct InvalidReleaseChannel;

impl FromStr for ReleaseChannel {
    type Err = InvalidReleaseChannel;

    fn from_str(channel: &str) -> Result<Self, Self::Err> {
        Ok(match channel {
            "dev" => ReleaseChannel::Dev,
            "nightly" => ReleaseChannel::Nightly,
            "preview" => ReleaseChannel::Preview,
            "stable" => ReleaseChannel::Stable,
            _ => return Err(InvalidReleaseChannel),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The installer and the running app must claim the same ID, or the
    /// shortcut and the process group apart and toasts are refused.
    #[test]
    fn each_channel_claims_the_app_user_model_id_the_installer_gives_it() {
        let script = include_str!("../../../script/bundle-windows.ps1");
        let installer = script
            .split_once("function BuildInstaller")
            .map(|(_, installer)| installer)
            .expect("bundle-windows.ps1 builds the installer");

        let mut channel = None;
        let mut found = Vec::new();
        for line in installer.lines().map(str::trim) {
            if let Some(name) = line
                .strip_suffix(" {")
                .and_then(|name| name.strip_prefix('"'))
                .and_then(|name| name.strip_suffix('"'))
            {
                channel = ReleaseChannel::from_str(name).ok();
            } else if let Some(id) = line
                .strip_prefix("$appUserId = \"")
                .and_then(|id| id.strip_suffix('"'))
            {
                let channel = channel.expect("$appUserId is set inside a channel's block");
                found.push((channel, id));
            }
        }

        found.sort_by_key(|(channel, _)| channel.dev_name());
        let mut expected = ReleaseChannel::ALL
            .iter()
            .map(|channel| (*channel, channel.app_user_model_id()))
            .collect::<Vec<_>>();
        expected.sort_by_key(|(channel, _)| channel.dev_name());
        assert_eq!(found, expected);
    }

    /// Sharing upstream Zed's ID merges Zode into an installed Zed's taskbar
    /// button and brands Zode's toasts as Zed's.
    #[test]
    fn no_channel_claims_upstream_zeds_app_user_model_id() {
        for channel in ReleaseChannel::ALL {
            let id = channel.app_user_model_id();
            assert!(!id.starts_with("ZedIndustries."), "{channel:?} claims {id}");
            assert!(
                id.len() <= 128 && !id.contains(char::is_whitespace),
                "{channel:?} claims {id:?}, which Windows does not accept"
            );
        }
    }

    #[test]
    fn build_metadata_is_dropped() {
        let version: Version = "0.1.5+stable.42.abcdef0".parse().unwrap();
        assert_eq!(without_build_metadata(version).to_string(), "0.1.5");
    }

    /// A prerelease must still read as one: a beta that displayed as plain
    /// `0.1.5` would claim to be the release it precedes.
    #[test]
    fn a_prerelease_keeps_its_suffix() {
        let version: Version = "0.1.5-beta.1+preview.7".parse().unwrap();
        assert_eq!(without_build_metadata(version).to_string(), "0.1.5-beta.1");
    }
}
