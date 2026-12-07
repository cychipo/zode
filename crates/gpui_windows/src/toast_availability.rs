/// Whether toasts can still be shown in this process.
///
/// A toast that fails does so because Windows cannot tie the process to an installed
/// app (its AppUserModelID has no Start menu shortcut or registration behind it), and
/// that does not change while the process runs. So the first failure turns toasts off
/// for the session: callers asking [`Self::is_available`] stop scheduling desktop
/// notifications instead of each post failing and logging again.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ToastAvailability {
    turned_off: bool,
}

impl ToastAvailability {
    pub(crate) fn is_available(&self) -> bool {
        !self.turned_off
    }

    /// Turns toasts off. Returns `true` only for the call that turned them off, so the
    /// reason is logged once rather than on every post.
    pub(crate) fn turn_off(&mut self) -> bool {
        !std::mem::replace(&mut self.turned_off, true)
    }
}

/// The AppUserModelID to post toasts under: the one the process set for itself if any,
/// else the one the shell started it with from a shortcut. Blank ids count as none.
pub(crate) fn choose_app_user_model_id(
    explicit: Option<String>,
    launched_with: Option<String>,
) -> Option<String> {
    [explicit, launched_with]
        .into_iter()
        .flatten()
        .map(|id| id.trim().to_owned())
        .find(|id| !id.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toasts_start_out_available() {
        assert!(ToastAvailability::default().is_available());
    }

    #[test]
    fn the_first_failure_turns_toasts_off_and_is_the_only_one_reported() {
        let mut availability = ToastAvailability::default();
        assert!(availability.turn_off(), "the first failure must be logged");
        assert!(!availability.is_available());
        for _ in 0..3 {
            assert!(!availability.turn_off(), "later failures must stay quiet");
            assert!(!availability.is_available());
        }
    }

    #[test]
    fn an_id_the_process_set_for_itself_wins_over_the_launch_shortcut() {
        assert_eq!(
            choose_app_user_model_id(Some("Explicit.Id".into()), Some("Shortcut.Id".into())),
            Some("Explicit.Id".into())
        );
    }

    #[test]
    fn the_launch_shortcut_id_is_used_when_the_process_set_none() {
        assert_eq!(
            choose_app_user_model_id(None, Some("Shortcut.Id".into())),
            Some("Shortcut.Id".into())
        );
    }

    #[test]
    fn blank_ids_count_as_missing() {
        assert_eq!(
            choose_app_user_model_id(Some("  ".into()), Some("Shortcut.Id".into())),
            Some("Shortcut.Id".into())
        );
        assert_eq!(choose_app_user_model_id(Some(String::new()), None), None);
        assert_eq!(choose_app_user_model_id(None, None), None);
    }
}
