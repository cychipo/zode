use std::collections::HashMap;

use parking_lot::Mutex;

use crate::device_windows::{DeviceWindows, WindowAccess, WindowError, WindowFrame, WindowTarget};

#[derive(Clone, Debug, PartialEq)]
pub enum WindowCall {
    Hide(WindowTarget),
    Show(WindowTarget, Option<WindowFrame>),
    RequestAccess,
}

/// Device windows held in memory, recording every call so tests can assert
/// what a project switch did to them.
pub struct FakeDeviceWindows {
    state: Mutex<FakeState>,
}

struct FakeState {
    access: WindowAccess,
    windows: HashMap<WindowTarget, FakeWindow>,
    failures: HashMap<WindowTarget, WindowError>,
    calls: Vec<WindowCall>,
}

impl FakeState {
    /// As on macOS: without Accessibility only a whole process can be hidden,
    /// and every simulator shares one.
    fn refusal(&self, target: &WindowTarget) -> Option<WindowError> {
        if let Some(error) = self.failures.get(target) {
            return Some(error.clone());
        }
        let simulator = matches!(target, WindowTarget::Simulator { .. });
        match self.access {
            WindowAccess::Full => None,
            WindowAccess::ProcessOnly => simulator.then_some(WindowError::NeedsAccess),
            WindowAccess::Unsupported => Some(WindowError::NeedsAccess),
        }
    }
}

struct FakeWindow {
    frame: WindowFrame,
    hidden: bool,
}

impl FakeDeviceWindows {
    pub fn new(access: WindowAccess) -> Self {
        Self {
            state: Mutex::new(FakeState {
                access,
                windows: HashMap::new(),
                failures: HashMap::new(),
                calls: Vec::new(),
            }),
        }
    }

    pub fn add_window(&self, target: WindowTarget, frame: WindowFrame) {
        self.state.lock().windows.insert(
            target,
            FakeWindow {
                frame,
                hidden: false,
            },
        );
    }

    pub fn move_window(&self, target: &WindowTarget, frame: WindowFrame) {
        if let Some(window) = self.state.lock().windows.get_mut(target) {
            window.frame = frame;
        }
    }

    pub fn fail(&self, target: WindowTarget, error: WindowError) {
        self.state.lock().failures.insert(target, error);
    }

    pub fn set_access(&self, access: WindowAccess) {
        self.state.lock().access = access;
    }

    pub fn is_hidden(&self, target: &WindowTarget) -> bool {
        self.state
            .lock()
            .windows
            .get(target)
            .is_some_and(|window| window.hidden)
    }

    pub fn frame(&self, target: &WindowTarget) -> Option<WindowFrame> {
        self.state
            .lock()
            .windows
            .get(target)
            .map(|window| window.frame)
    }

    pub fn take_calls(&self) -> Vec<WindowCall> {
        std::mem::take(&mut self.state.lock().calls)
    }
}

impl DeviceWindows for FakeDeviceWindows {
    fn access(&self) -> WindowAccess {
        self.state.lock().access
    }

    fn request_access(&self) {
        self.state.lock().calls.push(WindowCall::RequestAccess);
    }

    fn hide(&self, target: &WindowTarget) -> Result<Option<WindowFrame>, WindowError> {
        let mut state = self.state.lock();
        state.calls.push(WindowCall::Hide(target.clone()));
        if let Some(error) = state.refusal(target) {
            return Err(error);
        }
        let window = state.windows.get_mut(target).ok_or(WindowError::NotFound)?;
        window.hidden = true;
        Ok(Some(window.frame))
    }

    fn show(&self, target: &WindowTarget, frame: Option<WindowFrame>) -> Result<(), WindowError> {
        let mut state = self.state.lock();
        state.calls.push(WindowCall::Show(target.clone(), frame));
        if let Some(error) = state.refusal(target) {
            return Err(error);
        }
        let window = state.windows.get_mut(target).ok_or(WindowError::NotFound)?;
        window.hidden = false;
        if let Some(frame) = frame {
            window.frame = frame;
        }
        Ok(())
    }
}
