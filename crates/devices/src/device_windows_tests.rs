use crate::device_windows::*;
use crate::{Device, DeviceKey, DeviceKind, DeviceState};

fn device(key: DeviceKey, name: &str, kind: DeviceKind, detail: Option<&str>) -> Device {
    Device {
        key,
        name: name.to_string(),
        kind,
        state: DeviceState::Running,
        detail: detail.map(str::to_string),
        family: None,
        serial: None,
        run_id: None,
        experimental: false,
    }
}

fn simulator_target(name: &str, detail: Option<&str>) -> WindowTarget {
    WindowTarget::Simulator {
        name: name.to_string(),
        detail: detail.map(str::to_string),
    }
}

fn emulator_target(avd_name: &str) -> WindowTarget {
    WindowTarget::Emulator {
        avd_name: avd_name.to_string(),
    }
}

#[test]
fn a_simulator_window_title_is_its_name_and_runtime() {
    let target = simulator_target("iPhone 17", Some("iOS 26.4"));

    assert!(title_matches(&target, "iPhone 17 – iOS 26.4"));
    assert!(!title_matches(&target, "iPhone 17e – iOS 26.4"));
    assert!(!title_matches(&target, "iPhone 17 Pro – iOS 26.4"));
    assert!(!title_matches(&target, "iPhone 17 – iOS 18.0"));
    assert!(!title_matches(&target, "iPhone 17"));
}

#[test]
fn a_simulator_without_a_known_runtime_matches_any_runtime_of_that_name() {
    let target = simulator_target("iPhone 17", None);

    assert!(title_matches(&target, "iPhone 17 – iOS 26.4"));
    assert!(title_matches(&target, "iPhone 17 – iOS 18.0"));
    assert!(!title_matches(&target, "iPhone 17 Pro – iOS 26.4"));
}

#[test]
fn an_emulator_window_title_carries_its_avd_and_port() {
    let target = emulator_target("Pixel_9");

    assert!(title_matches(&target, "Android Emulator - Pixel_9:5554"));
    assert!(title_matches(&target, "Android Emulator - Pixel_9:5556"));
    assert!(!title_matches(
        &target,
        "Android Emulator - Pixel_9_Pro:5554"
    ));
    assert!(!title_matches(&target, ""));
}

#[test]
fn only_simulators_and_emulators_have_windows_to_follow() {
    let simulator = device(
        DeviceKey::Simulator("udid".to_string()),
        "iPhone 17",
        DeviceKind::IosSimulator,
        Some("iOS 26.4"),
    );
    let emulator = device(
        DeviceKey::Avd("Pixel_9".to_string()),
        "Pixel 9",
        DeviceKind::AndroidEmulator,
        None,
    );
    let phone = device(
        DeviceKey::IosDevice("udid".to_string()),
        "My iPhone",
        DeviceKind::IosPhysical,
        None,
    );
    let usb = device(
        DeviceKey::AndroidSerial("serial".to_string()),
        "Pixel",
        DeviceKind::AndroidUsb,
        None,
    );

    assert_eq!(
        WindowTarget::for_device(&simulator),
        Some(simulator_target("iPhone 17", Some("iOS 26.4")))
    );
    assert_eq!(
        WindowTarget::for_device(&emulator),
        Some(emulator_target("Pixel_9"))
    );
    assert_eq!(WindowTarget::for_device(&phone), None);
    assert_eq!(WindowTarget::for_device(&usb), None);
}

#[test]
fn an_emulator_process_is_found_by_its_avd_argument() {
    let arguments = |list: &[&str]| {
        list.iter()
            .map(|value| value.to_string())
            .collect::<Vec<_>>()
    };

    assert!(is_emulator_for_avd(
        &arguments(&["qemu-system-aarch64", "-avd", "Pixel_9", "-no-snapshot"]),
        "Pixel_9"
    ));
    assert!(is_emulator_for_avd(
        &arguments(&["qemu-system-aarch64", "@Pixel_9"]),
        "Pixel_9"
    ));
    assert!(!is_emulator_for_avd(
        &arguments(&["qemu-system-aarch64", "-avd", "Pixel_9_Pro"]),
        "Pixel_9"
    ));
    assert!(!is_emulator_for_avd(
        &arguments(&["qemu-system-aarch64", "-avd"]),
        "Pixel_9"
    ));
}
