use std::time::Duration;

/// How many times opening the clipboard is tried before a copy or paste gives up.
pub(crate) const CLIPBOARD_OPEN_ATTEMPTS: usize = 5;

/// The pause between two attempts. Together with [`CLIPBOARD_OPEN_ATTEMPTS`] it caps
/// the wait at 80 ms, because the retry sleeps on whichever thread asked, which is
/// usually the one drawing the UI.
pub(crate) const CLIPBOARD_OPEN_RETRY_DELAY: Duration = Duration::from_millis(20);

/// Runs `attempt` until it succeeds, fails with an error `is_transient` rejects, or has
/// run `attempts` times, and returns the last outcome. `sleep` gets `delay` between two
/// tries, never after the last one.
///
/// Opening the clipboard fails while another process holds it open, which clipboard
/// managers, Office and remote desktop all do for a few milliseconds at a time.
pub(crate) fn retry_transient_failure<T, E>(
    attempts: usize,
    delay: Duration,
    is_transient: impl Fn(&E) -> bool,
    mut sleep: impl FnMut(Duration),
    mut attempt: impl FnMut() -> Result<T, E>,
) -> Result<T, E> {
    let mut attempts_left = attempts.max(1);
    loop {
        match attempt() {
            Ok(value) => return Ok(value),
            Err(error) => {
                attempts_left -= 1;
                if attempts_left == 0 || !is_transient(&error) {
                    return Err(error);
                }
                sleep(delay);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Debug, PartialEq)]
    enum OpenError {
        Busy,
        Broken,
    }

    fn is_busy(error: &OpenError) -> bool {
        *error == OpenError::Busy
    }

    /// Plays `outcomes` back one per attempt and records every sleep.
    fn run(
        outcomes: Vec<Result<u32, OpenError>>,
    ) -> (Result<u32, OpenError>, usize, Vec<Duration>) {
        let outcomes = RefCell::new(outcomes.into_iter());
        let attempts = RefCell::new(0);
        let sleeps = RefCell::new(Vec::new());
        let result = retry_transient_failure(
            CLIPBOARD_OPEN_ATTEMPTS,
            CLIPBOARD_OPEN_RETRY_DELAY,
            is_busy,
            |delay| sleeps.borrow_mut().push(delay),
            || {
                *attempts.borrow_mut() += 1;
                outcomes
                    .borrow_mut()
                    .next()
                    .expect("the opener was called more often than the test allows")
            },
        );
        (result, attempts.into_inner(), sleeps.into_inner())
    }

    #[test]
    fn an_open_that_succeeds_at_once_never_waits() {
        let (result, attempts, sleeps) = run(vec![Ok(7)]);
        assert_eq!(result, Ok(7));
        assert_eq!(attempts, 1);
        assert!(sleeps.is_empty());
    }

    #[test]
    fn a_clipboard_held_by_another_process_is_tried_again_until_it_opens() {
        let (result, attempts, sleeps) =
            run(vec![Err(OpenError::Busy), Err(OpenError::Busy), Ok(7)]);
        assert_eq!(result, Ok(7));
        assert_eq!(attempts, 3);
        assert_eq!(sleeps, vec![CLIPBOARD_OPEN_RETRY_DELAY; 2]);
    }

    #[test]
    fn a_clipboard_that_stays_busy_gives_up_after_the_last_attempt_without_a_final_wait() {
        let outcomes = (0..CLIPBOARD_OPEN_ATTEMPTS)
            .map(|_| Err(OpenError::Busy))
            .collect();
        let (result, attempts, sleeps) = run(outcomes);
        assert_eq!(result, Err(OpenError::Busy));
        assert_eq!(attempts, CLIPBOARD_OPEN_ATTEMPTS);
        assert_eq!(sleeps.len(), CLIPBOARD_OPEN_ATTEMPTS - 1);
    }

    #[test]
    fn an_error_that_waiting_cannot_fix_is_returned_at_once() {
        let (result, attempts, sleeps) = run(vec![Err(OpenError::Broken)]);
        assert_eq!(result, Err(OpenError::Broken));
        assert_eq!(attempts, 1);
        assert!(sleeps.is_empty());
    }

    #[test]
    fn the_whole_retry_stays_within_a_tenth_of_a_second() {
        let total_wait = CLIPBOARD_OPEN_RETRY_DELAY * (CLIPBOARD_OPEN_ATTEMPTS as u32 - 1);
        assert!(total_wait <= Duration::from_millis(100), "{total_wait:?}");
    }

    #[test]
    fn zero_attempts_still_tries_once() {
        let outcomes = RefCell::new(vec![Err(OpenError::Busy)].into_iter());
        let result = retry_transient_failure(
            0,
            CLIPBOARD_OPEN_RETRY_DELAY,
            is_busy,
            |_| panic!("nothing should be waited for"),
            || outcomes.borrow_mut().next().expect("tried more than once"),
        );
        assert_eq!(result, Err::<u32, _>(OpenError::Busy));
    }
}
