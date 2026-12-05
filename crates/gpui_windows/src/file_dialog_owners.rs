use std::collections::BTreeSet;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

/// The owner windows that have a file dialog open, so a second dialog for the same
/// owner waits until the first one closes.
///
/// A file dialog disables its owner while it is open and enables it again when it
/// closes, whatever state it found the owner in. Two dialogs open on one owner would
/// let the first to close hand the owner back to the user while the second still
/// expects it blocked.
pub(crate) struct DialogOwners<Owner> {
    open: Mutex<BTreeSet<Owner>>,
    closed: Condvar,
}

impl<Owner: Copy + Ord> DialogOwners<Owner> {
    pub(crate) const fn new() -> Self {
        Self {
            open: Mutex::new(BTreeSet::new()),
            closed: Condvar::new(),
        }
    }

    /// Blocks the calling thread until no other dialog is open on `owner`, then counts
    /// one open on it until the returned turn is dropped.
    pub(crate) fn wait_for_turn(&self, owner: Owner) -> DialogTurn<'_, Owner> {
        let mut open = self.lock();
        while open.contains(&owner) {
            open = self
                .closed
                .wait(open)
                .unwrap_or_else(PoisonError::into_inner);
        }
        open.insert(owner);
        DialogTurn {
            owners: self,
            owner,
        }
    }

    #[cfg(test)]
    fn has_open_dialog(&self, owner: Owner) -> bool {
        self.lock().contains(&owner)
    }

    // A dialog thread that panicked held the lock for an instant at most and left the
    // set consistent, so its poison is no reason to stop every later dialog.
    fn lock(&self) -> MutexGuard<'_, BTreeSet<Owner>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One dialog's hold on its owner, given up when dropped.
pub(crate) struct DialogTurn<'a, Owner: Copy + Ord> {
    owners: &'a DialogOwners<Owner>,
    owner: Owner,
}

impl<Owner: Copy + Ord> Drop for DialogTurn<'_, Owner> {
    fn drop(&mut self) {
        self.owners.lock().remove(&self.owner);
        self.owners.closed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    // Long enough for a waiting thread that wrongly went ahead to have said so.
    const WOULD_HAVE_GONE_AHEAD: Duration = Duration::from_millis(200);
    const SURELY_WOKEN: Duration = Duration::from_secs(10);

    static OWNERS: DialogOwners<usize> = DialogOwners::new();

    #[test]
    fn a_second_dialog_on_one_owner_waits_for_the_first_to_close() {
        let owner = 1;
        let first = OWNERS.wait_for_turn(owner);

        let (shown, shown_receiver) = mpsc::channel();
        let second = thread::spawn(move || {
            let _turn = OWNERS.wait_for_turn(owner);
            shown.send(()).ok();
        });

        assert_eq!(
            shown_receiver.recv_timeout(WOULD_HAVE_GONE_AHEAD),
            Err(mpsc::RecvTimeoutError::Timeout),
            "the second dialog opened while the first still held its owner"
        );
        drop(first);
        assert_eq!(shown_receiver.recv_timeout(SURELY_WOKEN), Ok(()));
        second.join().expect("the second dialog's thread panicked");
        assert!(!OWNERS.has_open_dialog(owner));
    }

    #[test]
    fn dialogs_on_different_owners_do_not_wait_for_each_other() {
        let _first = OWNERS.wait_for_turn(2);

        let (shown, shown_receiver) = mpsc::channel();
        let second = thread::spawn(move || {
            let _turn = OWNERS.wait_for_turn(3);
            shown.send(()).ok();
        });

        assert_eq!(shown_receiver.recv_timeout(SURELY_WOKEN), Ok(()));
        second.join().expect("the second dialog's thread panicked");
    }

    #[test]
    fn a_closed_dialog_leaves_nothing_behind() {
        let owners = DialogOwners::new();
        drop(owners.wait_for_turn(4));
        drop(owners.wait_for_turn(4));
        assert!(!owners.has_open_dialog(4));
        assert!(owners.lock().is_empty());
    }
}
