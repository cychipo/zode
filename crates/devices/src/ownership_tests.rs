use std::collections::HashSet;

use crate::DeviceKey;
use crate::ownership::*;

const A: OwnerId = OwnerId(1);
const B: OwnerId = OwnerId(2);
const C: OwnerId = OwnerId(3);

fn simulator(name: &str) -> DeviceKey {
    DeviceKey::Simulator(name.to_string())
}

fn avd(name: &str) -> DeviceKey {
    DeviceKey::Avd(name.to_string())
}

fn visible(owners: &[OwnerId]) -> HashSet<OwnerId> {
    owners.iter().copied().collect()
}

#[test]
fn no_devices_plan_nothing() {
    let ownership = DeviceOwnership::default();
    assert_eq!(ownership.plan_switch(&visible(&[A])), SwitchPlan::default());
}

#[test]
fn leaving_a_project_hides_its_devices_and_shows_the_new_ones() {
    let mut ownership = DeviceOwnership::default();
    ownership.record(simulator("one"), A);
    ownership.record(avd("two"), B);

    let plan = ownership.plan_switch(&visible(&[B]));

    assert_eq!(plan.hide, vec![simulator("one")]);
    assert_eq!(plan.show, vec![avd("two")]);
}

#[test]
fn a_shared_device_belongs_to_the_project_that_used_it_last() {
    let mut ownership = DeviceOwnership::default();
    ownership.record(simulator("shared"), A);
    ownership.record(simulator("shared"), B);

    assert_eq!(ownership.owner_of(&simulator("shared")), Some(B));
    let plan = ownership.plan_switch(&visible(&[B]));
    assert!(plan.hide.is_empty());
    assert_eq!(plan.show, vec![simulator("shared")]);

    let plan = ownership.plan_switch(&visible(&[A]));
    assert_eq!(plan.hide, vec![simulator("shared")]);
    assert!(plan.show.is_empty());
}

#[test]
fn every_visible_project_keeps_its_devices_on_screen() {
    let mut ownership = DeviceOwnership::default();
    ownership.record(simulator("one"), A);
    ownership.record(avd("two"), B);
    ownership.record(avd("three"), C);

    let plan = ownership.plan_switch(&visible(&[A, B]));

    assert_eq!(plan.hide, vec![avd("three")]);
    assert_eq!(plan.show, vec![simulator("one"), avd("two")]);
}

#[test]
fn a_closed_project_leaves_its_devices_alone() {
    let mut ownership = DeviceOwnership::default();
    ownership.record(simulator("one"), A);
    ownership.record(avd("two"), B);

    let released = ownership.release_owner(A);

    assert_eq!(released, vec![simulator("one")]);
    assert_eq!(ownership.owner_of(&simulator("one")), None);
    let plan = ownership.plan_switch(&visible(&[B]));
    assert!(plan.hide.is_empty());
    assert_eq!(plan.show, vec![avd("two")]);
}

#[test]
fn a_forgotten_device_is_neither_hidden_nor_shown() {
    let mut ownership = DeviceOwnership::default();
    ownership.record(simulator("one"), A);

    ownership.forget(&simulator("one"));

    assert_eq!(ownership.plan_switch(&visible(&[B])), SwitchPlan::default());
}
