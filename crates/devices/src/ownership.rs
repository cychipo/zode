//! Which project a device window belongs to, so switching projects can hide
//! the windows of the project left and bring back those of the one entered.

use std::collections::{HashMap, HashSet};

use crate::DeviceKey;

/// Opaque id the UI layer hands out per project, so this crate stays free of
/// the UI framework.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OwnerId(pub u64);

/// What a project switch should do with device windows, each list sorted so
/// the work runs in the same order every time.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SwitchPlan {
    pub hide: Vec<DeviceKey>,
    pub show: Vec<DeviceKey>,
}

#[derive(Default)]
pub struct DeviceOwnership {
    owners: HashMap<DeviceKey, OwnerId>,
}

impl DeviceOwnership {
    /// The last project to boot, run or show a device owns it.
    pub fn record(&mut self, device: DeviceKey, owner: OwnerId) {
        self.owners.insert(device, owner);
    }

    pub fn owner_of(&self, device: &DeviceKey) -> Option<OwnerId> {
        self.owners.get(device).copied()
    }

    /// Drops a closed project's claims and returns the devices it held, which
    /// nobody owns from now on.
    pub fn release_owner(&mut self, owner: OwnerId) -> Vec<DeviceKey> {
        let mut released = Vec::new();
        self.owners.retain(|device, device_owner| {
            let keep = *device_owner != owner;
            if !keep {
                released.push(device.clone());
            }
            keep
        });
        released.sort();
        released
    }

    pub fn forget(&mut self, device: &DeviceKey) {
        self.owners.remove(device);
    }

    /// Devices owned by a project on screen in any window are shown; devices
    /// owned by any other project are hidden; unowned devices are left alone.
    pub fn plan_switch(&self, visible_owners: &HashSet<OwnerId>) -> SwitchPlan {
        let mut plan = SwitchPlan::default();
        for (device, owner) in &self.owners {
            if visible_owners.contains(owner) {
                plan.show.push(device.clone());
            } else {
                plan.hide.push(device.clone());
            }
        }
        plan.hide.sort();
        plan.show.sort();
        plan
    }
}
