//! The part of a project switch that talks to other processes: hiding and
//! showing device windows, and pausing or resuming emulators. Runs off the
//! main thread; every step may wait on a process that hangs.

use std::sync::atomic::{AtomicU64, Ordering};

use devices::{
    DeviceKey, DeviceWindows, HostSystem, ToolRunner, WindowAccess, WindowError, WindowFrame,
    WindowTarget,
};
use util::ResultExt as _;

pub(crate) struct HideStep {
    pub key: DeviceKey,
    pub target: WindowTarget,
    /// The serial of an emulator to pause once its window is hidden.
    pub pause: Option<String>,
}

pub(crate) struct ShowStep {
    pub key: DeviceKey,
    pub target: WindowTarget,
    pub frame: Option<WindowFrame>,
    /// The serial of a paused emulator, resumed before its window shows.
    pub resume: Option<String>,
}

#[derive(Default)]
pub(crate) struct Work {
    pub hide: Vec<HideStep>,
    pub show: Vec<ShowStep>,
}

impl Work {
    pub(crate) fn is_empty(&self) -> bool {
        self.hide.is_empty() && self.show.is_empty()
    }
}

pub(crate) enum Outcome {
    Hidden {
        key: DeviceKey,
        result: Result<Option<WindowFrame>, WindowError>,
        paused: bool,
    },
    Shown {
        key: DeviceKey,
        result: Result<(), WindowError>,
        /// False when a paused emulator could not be resumed.
        resumed: bool,
    },
}

impl Outcome {
    pub(crate) fn key(&self) -> &DeviceKey {
        match self {
            Self::Hidden { key, .. } | Self::Shown { key, .. } => key,
        }
    }
}

/// Stops before the next device once a newer switch is asked for: that one
/// starts from fresh state, and what is done here is still reported. The
/// permission is read here too: the system can take tens of milliseconds to
/// answer, which the main thread cannot spare.
pub(crate) async fn run_work(
    work: Work,
    windows: &dyn DeviceWindows,
    host: &dyn HostSystem,
    runner: &dyn ToolRunner,
    counter: &AtomicU64,
    generation: u64,
) -> (WindowAccess, Vec<Outcome>) {
    let access = windows.access();
    let mut outcomes = Vec::new();
    if access == WindowAccess::Unsupported {
        return (access, outcomes);
    }
    let stale = || counter.load(Ordering::SeqCst) != generation;
    for step in work.hide {
        if stale() {
            return (access, outcomes);
        }
        let result = windows.hide(&step.target);
        let mut paused = false;
        if let (Ok(_), Some(serial)) = (&result, &step.pause) {
            paused = set_paused(host, runner, serial, true).await;
        }
        outcomes.push(Outcome::Hidden {
            key: step.key,
            result,
            paused,
        });
    }
    for step in work.show {
        if stale() {
            return (access, outcomes);
        }
        let resumed = match &step.resume {
            Some(serial) => set_paused(host, runner, serial, false).await,
            None => true,
        };
        outcomes.push(Outcome::Shown {
            key: step.key,
            result: windows.show(&step.target, step.frame),
            resumed,
        });
    }
    (access, outcomes)
}

async fn set_paused(
    host: &dyn HostSystem,
    runner: &dyn ToolRunner,
    serial: &str,
    paused: bool,
) -> bool {
    let Some(sdk) = devices::locate_android_sdk(host) else {
        return false;
    };
    devices::set_emulator_paused(runner, &sdk, serial, paused)
        .await
        .log_err()
        .is_some()
}
