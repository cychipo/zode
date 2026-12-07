use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{TestAppContext, UpdateGlobal as _};
use settings::{Settings as _, SettingsStore};

use crate::{
    FocusLengths, FocusPhase, FocusState, ReminderEvent, ReminderKind, Reminders,
    RemindersSettings, Schedule, ScheduleEvent,
};

const MINUTE: Duration = Duration::from_secs(60);

fn lengths() -> FocusLengths {
    FocusLengths {
        focus: 25 * MINUTE,
        short_break: 5 * MINUTE,
        long_break: 15 * MINUTE,
        rounds_before_long_break: 2,
    }
}

/// Turns reminders on and starts every one that is on, at `now`.
fn set_and_start(schedule: &mut Schedule, intervals: [Option<Duration>; 3], now: Instant) {
    schedule.set_intervals(intervals, now);
    for kind in ReminderKind::ALL {
        schedule.start_reminder(kind, now);
    }
}

/// Ticks a schedule every second from `start` for `total`, user present.
fn run(schedule: &mut Schedule, start: Instant, total: Duration) -> Vec<(Duration, ScheduleEvent)> {
    let mut events = Vec::new();
    let mut elapsed = Duration::ZERO;
    while elapsed < total {
        elapsed += Duration::from_secs(1);
        for event in schedule.tick(start + elapsed, Duration::ZERO, 5 * MINUTE) {
            events.push((elapsed, event));
        }
    }
    events
}

#[test]
fn each_reminder_fires_at_its_own_interval() {
    let start = Instant::now();
    let mut schedule = Schedule::new(lengths(), start);
    set_and_start(
        &mut schedule,
        [Some(10 * MINUTE), Some(3 * MINUTE), None],
        start,
    );

    let events = run(&mut schedule, start, 10 * MINUTE);
    let water: Vec<_> = events
        .iter()
        .filter(|(_, event)| *event == ScheduleEvent::Due(ReminderKind::Water))
        .map(|(at, _)| *at)
        .collect();
    let eyes: Vec<_> = events
        .iter()
        .filter(|(_, event)| *event == ScheduleEvent::Due(ReminderKind::EyeBreak))
        .map(|(at, _)| *at)
        .collect();
    assert_eq!(water, [10 * MINUTE]);
    assert_eq!(eyes, [3 * MINUTE, 6 * MINUTE, 9 * MINUTE]);
    assert!(
        !events
            .iter()
            .any(|(_, event)| *event == ScheduleEvent::Due(ReminderKind::StandUp)),
        "an interval of None is off"
    );
}

#[test]
fn changing_one_interval_restarts_only_that_reminder() {
    let start = Instant::now();
    let mut schedule = Schedule::new(lengths(), start);
    set_and_start(
        &mut schedule,
        [Some(10 * MINUTE), Some(20 * MINUTE), None],
        start,
    );
    let later = start + 4 * MINUTE;
    schedule.set_intervals([Some(10 * MINUTE), Some(30 * MINUTE), None], later);

    assert_eq!(
        schedule.next_due(ReminderKind::Water),
        Some(start + 10 * MINUTE)
    );
    assert_eq!(
        schedule.next_due(ReminderKind::EyeBreak),
        Some(later + 30 * MINUTE)
    );
}

#[test]
fn a_reminder_due_while_away_waits_for_the_user() {
    let start = Instant::now();
    let mut schedule = Schedule::new(lengths(), start);
    set_and_start(&mut schedule, [Some(MINUTE), None, None], start);

    let due = start + MINUTE;
    assert!(schedule.tick(due, 10 * MINUTE, 5 * MINUTE).is_empty());
    assert!(
        schedule
            .tick(due + Duration::from_secs(1), 10 * MINUTE, 5 * MINUTE)
            .is_empty()
    );
    assert_eq!(
        schedule.tick(due + Duration::from_secs(2), Duration::ZERO, 5 * MINUTE),
        [ScheduleEvent::Due(ReminderKind::Water)],
        "it fires once the user is back"
    );
}

#[test]
fn a_clock_jump_reschedules_instead_of_firing_a_backlog() {
    let start = Instant::now();
    let mut schedule = Schedule::new(lengths(), start);
    set_and_start(
        &mut schedule,
        [Some(10 * MINUTE), Some(20 * MINUTE), None],
        start,
    );
    schedule.start_focus(start);

    let woke = start + 120 * MINUTE;
    assert!(schedule.tick(woke, Duration::ZERO, 5 * MINUTE).is_empty());
    assert_eq!(
        schedule.next_due(ReminderKind::Water),
        Some(woke + 10 * MINUTE)
    );
    assert_eq!(
        schedule.next_due(ReminderKind::EyeBreak),
        Some(woke + 20 * MINUTE)
    );
}

#[test]
fn paused_reminders_do_not_fire_until_the_pause_ends() {
    let start = Instant::now();
    let mut schedule = Schedule::new(lengths(), start);
    set_and_start(&mut schedule, [Some(MINUTE), None, None], start);
    schedule.pause_reminders(Some(start + 3 * MINUTE));

    let events = run(&mut schedule, start, 4 * MINUTE);
    assert_eq!(
        events,
        [
            (3 * MINUTE, ScheduleEvent::Due(ReminderKind::Water)),
            (4 * MINUTE, ScheduleEvent::Due(ReminderKind::Water)),
        ],
        "held while paused, fired as the pause ends, then on interval again"
    );
}

#[test]
fn snooze_moves_the_due_time_by_the_snooze_length() {
    let start = Instant::now();
    let mut schedule = Schedule::new(lengths(), start);
    set_and_start(&mut schedule, [Some(45 * MINUTE), None, None], start);
    let now = start + 45 * MINUTE;
    schedule.snooze(ReminderKind::Water, 5 * MINUTE, now);
    assert_eq!(
        schedule.next_due(ReminderKind::Water),
        Some(now + 5 * MINUTE)
    );
}

#[test]
fn focus_cycles_and_takes_a_long_break_after_the_set_rounds() {
    let start = Instant::now();
    let mut schedule = Schedule::new(lengths(), start);
    schedule.start_focus(start);

    let phases: Vec<_> = run(&mut schedule, start, 110 * MINUTE)
        .into_iter()
        .map(|(at, event)| (at / 60, event))
        .collect();
    let minute = |minutes: u64| Duration::from_secs(minutes);
    assert_eq!(
        phases,
        [
            (
                minute(25),
                ScheduleEvent::FocusPhaseChanged(FocusPhase::ShortBreak)
            ),
            (
                minute(30),
                ScheduleEvent::FocusPhaseChanged(FocusPhase::Focus)
            ),
            (
                minute(55),
                ScheduleEvent::FocusPhaseChanged(FocusPhase::LongBreak)
            ),
            (
                minute(70),
                ScheduleEvent::FocusPhaseChanged(FocusPhase::Focus)
            ),
            (
                minute(95),
                ScheduleEvent::FocusPhaseChanged(FocusPhase::ShortBreak)
            ),
            (
                minute(100),
                ScheduleEvent::FocusPhaseChanged(FocusPhase::Focus)
            ),
        ]
    );
}

#[test]
fn a_paused_focus_round_keeps_its_remaining_time() {
    let start = Instant::now();
    let mut schedule = Schedule::new(lengths(), start);
    schedule.start_focus(start);
    schedule.pause_focus(start + 10 * MINUTE);

    let resumed = start + 60 * MINUTE;
    assert!(
        schedule
            .tick(resumed, Duration::ZERO, 5 * MINUTE)
            .is_empty()
    );
    schedule.resume_focus(resumed);
    assert_eq!(
        schedule.focus().map(|timer| timer.remaining(resumed)),
        Some(15 * MINUTE)
    );
}

#[test]
fn settings_outside_the_allowed_range_use_the_defaults() {
    let mut content = settings::SettingsContent::default();
    content.reminders = Some(settings::RemindersContent {
        enabled: Some(true),
        style: Some(settings::ReminderStyle::Bubble),
        idle_pause_minutes: Some(0),
        snooze_minutes: Some(5),
        water: Some(settings::ReminderContent {
            enabled: Some(true),
            interval_minutes: Some(10_000),
        }),
        eye_break: Some(settings::ReminderContent {
            enabled: Some(false),
            interval_minutes: Some(20),
        }),
        stand_up: Some(settings::ReminderContent {
            enabled: Some(true),
            interval_minutes: Some(90),
        }),
        focus: Some(settings::FocusTimerContent {
            focus_minutes: Some(50),
            short_break_minutes: Some(10),
            long_break_minutes: Some(30),
            rounds_before_long_break: Some(0),
        }),
    });
    let settings = RemindersSettings::from_settings(&content);
    assert_eq!(settings.idle_pause, 5 * MINUTE);
    assert_eq!(
        settings.intervals,
        [Some(45 * MINUTE), None, Some(90 * MINUTE)]
    );
    assert_eq!(settings.focus.focus, 50 * MINUTE);
    assert_eq!(settings.focus.rounds_before_long_break, 4);
}

fn init(cx: &mut TestAppContext) -> gpui::Entity<Reminders> {
    cx.update(|cx| {
        // A database of its own, so what one test keeps never reaches another.
        cx.set_global(db::AppDatabase::test_new());
        let store = SettingsStore::test(cx);
        cx.set_global(store);
        RemindersSettings::register(cx);
        crate::init(cx);
        Reminders::global(cx).unwrap()
    })
}

fn update_reminders(cx: &mut TestAppContext, f: impl FnOnce(&mut settings::RemindersContent)) {
    cx.update(|cx| {
        SettingsStore::update_global(cx, |store, cx| {
            store.update_user_settings(cx, |content| f(content.reminders.get_or_insert_default()));
        });
    });
}

fn record(
    reminders: &gpui::Entity<Reminders>,
    cx: &mut TestAppContext,
) -> (Rc<RefCell<Vec<ReminderEvent>>>, gpui::Subscription) {
    let events = Rc::new(RefCell::new(Vec::new()));
    let subscription = cx.update(|cx| {
        let events = events.clone();
        cx.subscribe(reminders, move |_, event: &ReminderEvent, _| {
            if *event != ReminderEvent::Tick {
                events.borrow_mut().push(*event);
            }
        })
    });
    (events, subscription)
}

#[gpui::test]
async fn reminders_stay_silent_while_switched_off(cx: &mut TestAppContext) {
    let reminders = init(cx);
    let (events, _subscription) = record(&reminders, cx);
    cx.set_system_idle_time(Some(Duration::ZERO));

    cx.executor().advance_clock(120 * MINUTE);
    cx.run_until_parked();
    assert!(events.borrow().is_empty());
}

#[gpui::test]
async fn a_user_set_interval_drives_the_reminder(cx: &mut TestAppContext) {
    let reminders = init(cx);
    let (events, _subscription) = record(&reminders, cx);
    cx.set_system_idle_time(Some(Duration::ZERO));
    update_reminders(cx, |content| {
        content.enabled = Some(true);
        content.water.get_or_insert_default().interval_minutes = Some(2);
        content.eye_break.get_or_insert_default().enabled = Some(false);
        content.stand_up.get_or_insert_default().enabled = Some(false);
    });
    reminders.update(cx, |reminders, cx| {
        reminders.start_reminder(ReminderKind::Water, cx)
    });

    for _ in 0..(4 * 60) {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
    }
    assert_eq!(
        *events.borrow(),
        [
            ReminderEvent::Due(ReminderKind::Water),
            ReminderEvent::Due(ReminderKind::Water)
        ]
    );
}

#[gpui::test]
async fn system_idle_time_holds_a_due_reminder(cx: &mut TestAppContext) {
    let reminders = init(cx);
    let (events, _subscription) = record(&reminders, cx);
    cx.set_system_idle_time(Some(30 * MINUTE));
    update_reminders(cx, |content| {
        content.enabled = Some(true);
        content.water.get_or_insert_default().interval_minutes = Some(1);
        content.eye_break.get_or_insert_default().enabled = Some(false);
        content.stand_up.get_or_insert_default().enabled = Some(false);
    });
    reminders.update(cx, |reminders, cx| {
        reminders.start_reminder(ReminderKind::Water, cx)
    });

    for _ in 0..(3 * 60) {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
    }
    assert!(events.borrow().is_empty());

    // A held reminder looks for the user every `HELD_POLL`, not every second.
    cx.set_system_idle_time(Some(Duration::ZERO));
    cx.executor().advance_clock(crate::HELD_POLL);
    cx.run_until_parked();
    assert_eq!(*events.borrow(), [ReminderEvent::Due(ReminderKind::Water)]);
}

#[gpui::test]
async fn switching_off_stops_the_focus_timer(cx: &mut TestAppContext) {
    let reminders = init(cx);
    update_reminders(cx, |content| content.enabled = Some(true));
    reminders.update(cx, |reminders, cx| reminders.start_focus(cx));
    assert!(reminders.read_with(cx, |reminders, _| reminders.schedule().focus().is_some()));

    update_reminders(cx, |content| content.enabled = Some(false));
    assert!(reminders.read_with(cx, |reminders, _| reminders.schedule().focus().is_none()));
}

#[test]
fn a_reminder_that_is_on_waits_for_start() {
    let start = Instant::now();
    let mut schedule = Schedule::new(lengths(), start);
    schedule.set_intervals([Some(MINUTE), None, None], start);

    assert!(run(&mut schedule, start, 10 * MINUTE).is_empty());
    assert_eq!(schedule.next_due(ReminderKind::Water), None);

    let started = start + 10 * MINUTE;
    schedule.start_reminder(ReminderKind::Water, started);
    assert_eq!(
        schedule.next_due(ReminderKind::Water),
        Some(started + MINUTE)
    );
    assert_eq!(
        run(&mut schedule, started, MINUTE),
        [(MINUTE, ScheduleEvent::Due(ReminderKind::Water))]
    );

    schedule.stop_reminder(ReminderKind::Water);
    assert_eq!(schedule.next_due(ReminderKind::Water), None);
    assert!(run(&mut schedule, started + MINUTE, 5 * MINUTE).is_empty());
}

fn count_ticks(
    reminders: &gpui::Entity<Reminders>,
    cx: &mut TestAppContext,
) -> (Rc<RefCell<usize>>, gpui::Subscription) {
    let ticks = Rc::new(RefCell::new(0));
    let subscription = cx.update(|cx| {
        let ticks = ticks.clone();
        cx.subscribe(reminders, move |_, event: &ReminderEvent, _| {
            if *event == ReminderEvent::Tick {
                *ticks.borrow_mut() += 1;
            }
        })
    });
    (ticks, subscription)
}

fn advance_seconds(cx: &mut TestAppContext, seconds: u64) {
    for _ in 0..seconds {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
    }
}

/// Switched on with nothing started, there is nothing to count down, so Zode
/// is not woken at all.
#[gpui::test]
async fn nothing_started_means_no_wakeups(cx: &mut TestAppContext) {
    let reminders = init(cx);
    cx.set_system_idle_time(Some(Duration::ZERO));
    update_reminders(cx, |content| content.enabled = Some(true));
    let (ticks, _subscription) = count_ticks(&reminders, cx);

    advance_seconds(cx, 30);
    assert_eq!(*ticks.borrow(), 0);
}

/// A running reminder needs the clock read only when it comes due; the wait is
/// capped below `CLOCK_JUMP` so a slept-through gap is still told apart.
#[gpui::test]
async fn a_running_reminder_wakes_zode_about_once_a_minute(cx: &mut TestAppContext) {
    let reminders = init(cx);
    cx.set_system_idle_time(Some(Duration::ZERO));
    let (events, _events) = record(&reminders, cx);
    update_reminders(cx, |content| {
        content.enabled = Some(true);
        content.water.get_or_insert_default().interval_minutes = Some(10);
        content.eye_break.get_or_insert_default().enabled = Some(false);
        content.stand_up.get_or_insert_default().enabled = Some(false);
    });
    reminders.update(cx, |reminders, cx| {
        reminders.start_reminder(ReminderKind::Water, cx)
    });
    let (ticks, _ticks) = count_ticks(&reminders, cx);

    advance_seconds(cx, 10 * 60);
    assert!(
        *ticks.borrow() <= 11,
        "{} wakeups in ten minutes",
        ticks.borrow()
    );
    assert_eq!(*events.borrow(), [ReminderEvent::Due(ReminderKind::Water)]);
}

/// The focus countdown on the status bar moves every second, so a running
/// focus timer still ticks every second.
#[gpui::test]
async fn a_running_focus_timer_ticks_every_second(cx: &mut TestAppContext) {
    let reminders = init(cx);
    update_reminders(cx, |content| content.enabled = Some(true));
    reminders.update(cx, |reminders, cx| reminders.start_focus(cx));
    let (ticks, _subscription) = count_ticks(&reminders, cx);

    advance_seconds(cx, 10);
    assert_eq!(*ticks.borrow(), 10);

    reminders.update(cx, |reminders, cx| reminders.pause_focus(cx));
    advance_seconds(cx, 10);
    assert_eq!(*ticks.borrow(), 10, "a paused timer has nothing to count");
}

/// Where the system cannot say how long the user has been away, Zode cannot
/// either -- a user working in another application never presses a key in
/// Zode -- so nothing is held for being idle.
#[gpui::test]
async fn without_a_system_idle_time_nothing_is_held(cx: &mut TestAppContext) {
    let reminders = init(cx);
    cx.set_system_idle_time(None);
    let (events, _subscription) = record(&reminders, cx);
    update_reminders(cx, |content| {
        content.enabled = Some(true);
        content.water.get_or_insert_default().interval_minutes = Some(10);
        content.eye_break.get_or_insert_default().enabled = Some(false);
        content.stand_up.get_or_insert_default().enabled = Some(false);
    });
    reminders.update(cx, |reminders, cx| {
        reminders.start_reminder(ReminderKind::Water, cx)
    });

    advance_seconds(cx, 10 * 60);
    assert_eq!(*events.borrow(), [ReminderEvent::Due(ReminderKind::Water)]);
}

#[test]
fn the_next_tick_waits_for_what_comes_due_first() {
    let start = Instant::now();
    let mut schedule = Schedule::new(lengths(), start);
    assert_eq!(schedule.next_tick_in(start), None, "nothing is on");

    schedule.set_intervals([Some(45 * MINUTE), Some(2 * MINUTE), None], start);
    assert_eq!(schedule.next_tick_in(start), None, "on, but not started");

    schedule.start_reminder(ReminderKind::EyeBreak, start);
    assert_eq!(schedule.next_tick_in(start), Some(crate::MAX_WAIT));
    let almost = start + 2 * MINUTE - Duration::from_secs(10);
    assert_eq!(schedule.next_tick_in(almost), Some(Duration::from_secs(10)));

    let overdue = start + 3 * MINUTE;
    assert_eq!(
        schedule.next_tick_in(overdue),
        Some(crate::HELD_POLL),
        "held for an absent user"
    );
    schedule.pause_reminders(Some(overdue + 20 * Duration::from_secs(1)));
    assert_eq!(
        schedule.next_tick_in(overdue),
        Some(Duration::from_secs(20)),
        "held until the pause ends"
    );

    schedule.start_focus(overdue);
    assert_eq!(schedule.next_tick_in(overdue), Some(crate::TICK));
    schedule.pause_focus(overdue);
    schedule.stop_reminder(ReminderKind::EyeBreak);
    assert_eq!(
        schedule.next_tick_in(overdue),
        None,
        "a paused focus timer counts nothing"
    );
}

/// Changes made less than a minute apart -- someone adjusting the panel --
/// must not keep pushing the next tick back: a gap that outgrows `CLOCK_JUMP`
/// would read as a slept-through machine and swallow the reminder due then.
#[gpui::test]
async fn frequent_changes_do_not_pass_for_a_clock_jump(cx: &mut TestAppContext) {
    let reminders = init(cx);
    cx.set_system_idle_time(Some(Duration::ZERO));
    let (events, _subscription) = record(&reminders, cx);
    update_reminders(cx, |content| {
        content.enabled = Some(true);
        content.water.get_or_insert_default().interval_minutes = Some(3);
        content.eye_break.get_or_insert_default().enabled = Some(false);
        content.stand_up.get_or_insert_default().enabled = Some(false);
    });
    reminders.update(cx, |reminders, cx| {
        reminders.start_reminder(ReminderKind::Water, cx)
    });

    for _ in 0..6 {
        advance_seconds(cx, 30);
        reminders.update(cx, |reminders, cx| reminders.pause_reminders(None, cx));
    }
    assert_eq!(*events.borrow(), [ReminderEvent::Due(ReminderKind::Water)]);
}

mod across_a_restart {
    use std::time::SystemTime;

    use gpui::AppContext as _;

    use super::*;

    const WATER: Duration = Duration::from_secs(45 * 60);

    /// Kept in whole milliseconds, so a due time comes back up to one early.
    fn assert_due_at(schedule: &Schedule, expected: Instant) {
        let due = schedule
            .next_due(ReminderKind::Water)
            .expect("water is running");
        assert!(
            due <= expected && expected - due < Duration::from_millis(1),
            "due {due:?}, expected {expected:?}"
        );
    }

    /// A schedule with water on and started at `before`, and the next run's,
    /// on a monotonic clock of its own that has nothing to do with the first.
    fn two_runs() -> (Schedule, Schedule, Instant, Instant, SystemTime) {
        let before = Instant::now();
        let mut old = Schedule::new(lengths(), before);
        old.set_intervals([Some(WATER), None, None], before);
        old.start_reminder(ReminderKind::Water, before);
        let wall = SystemTime::now();
        let after = before + Duration::from_secs(3600);
        let mut new = Schedule::new(lengths(), after);
        new.set_intervals([Some(WATER), None, None], after);
        (old, new, before, after, wall)
    }

    #[test]
    fn a_reminder_counts_through_the_time_the_app_was_closed() {
        let (old, mut new, before, after, wall) = two_runs();
        let ten_minutes_later = before + 10 * MINUTE;
        let snapshot = old.snapshot(ten_minutes_later, wall);

        // Closed for five minutes: 35 - 5 = 30 minutes left.
        new.restore(&snapshot, after, wall + 5 * MINUTE);

        assert_due_at(&new, after + 30 * MINUTE);
    }

    /// Coming due the moment the app opens would greet every start with a
    /// reminder; one missed while closed starts over, as after a sleep.
    #[test]
    fn a_reminder_due_while_closed_starts_a_fresh_interval() {
        let (old, mut new, before, after, wall) = two_runs();
        let snapshot = old.snapshot(before, wall);

        new.restore(&snapshot, after, wall + 3 * WATER);

        assert_eq!(new.next_due(ReminderKind::Water), Some(after + WATER));
        assert!(new.tick(after, Duration::ZERO, 5 * MINUTE).is_empty());
    }

    #[test]
    fn a_shortened_interval_caps_the_wait() {
        let (old, _, before, after, wall) = two_runs();
        let snapshot = old.snapshot(before, wall);
        let mut new = Schedule::new(lengths(), after);
        new.set_intervals([Some(10 * MINUTE), None, None], after);

        new.restore(&snapshot, after, wall);

        assert_eq!(new.next_due(ReminderKind::Water), Some(after + 10 * MINUTE));
    }

    #[test]
    fn a_reminder_turned_off_or_started_since_is_left_alone() {
        let (old, _, before, after, wall) = two_runs();
        let snapshot = old.snapshot(before + 10 * MINUTE, wall);

        let mut off = Schedule::new(lengths(), after);
        off.restore(&snapshot, after, wall);
        assert_eq!(off.next_due(ReminderKind::Water), None);

        let mut started = Schedule::new(lengths(), after);
        started.set_intervals([Some(WATER), None, None], after);
        started.start_reminder(ReminderKind::Water, after);
        started.restore(&snapshot, after, wall);
        assert_eq!(started.next_due(ReminderKind::Water), Some(after + WATER));
    }

    #[test]
    fn a_running_focus_round_comes_back_paused_with_its_time_left() {
        let before = Instant::now();
        let mut old = Schedule::new(lengths(), before);
        old.start_focus(before);
        let wall = SystemTime::now();
        let snapshot = old.snapshot(before + 10 * MINUTE, wall);

        let after = before + Duration::from_secs(3600);
        let mut new = Schedule::new(lengths(), after);
        new.restore(&snapshot, after, wall + 30 * MINUTE);

        let timer = new.focus().expect("the round comes back");
        assert_eq!(timer.phase, FocusPhase::Focus);
        assert_eq!(
            timer.state,
            FocusState::Paused {
                remaining: 15 * MINUTE
            }
        );
    }

    #[test]
    fn resetting_focus_starts_the_first_round_over_and_keeps_it_running() {
        let start = Instant::now();
        let mut schedule = Schedule::new(lengths(), start);
        schedule.start_focus(start);
        schedule.skip_focus_phase(start);
        schedule.skip_focus_phase(start);
        let later = start + 3 * MINUTE;

        schedule.reset_focus(later);

        let timer = schedule.focus().unwrap();
        assert_eq!((timer.phase, timer.rounds), (FocusPhase::Focus, 0));
        assert_eq!(timer.remaining(later), 25 * MINUTE);
        assert!(matches!(timer.state, FocusState::Running { .. }));

        schedule.pause_focus(later);
        schedule.reset_focus(later + MINUTE);
        assert_eq!(
            schedule.focus().unwrap().state,
            FocusState::Paused {
                remaining: 25 * MINUTE
            }
        );
    }

    /// The bug: every reminder stopped and the focus timer gone after a
    /// restart. A second `Reminders` on the same database is the next run.
    #[gpui::test]
    async fn the_next_run_picks_up_where_this_one_left_off(cx: &mut TestAppContext) {
        let reminders = init(cx);
        update_reminders(cx, |content| content.enabled = Some(true));
        cx.run_until_parked();
        reminders.update(cx, |reminders, cx| {
            reminders.start_reminder(ReminderKind::Water, cx);
            reminders.start_focus(cx);
        });
        cx.run_until_parked();

        let next_run = cx.update(|cx| cx.new(Reminders::new));
        cx.run_until_parked();

        next_run.read_with(cx, |next_run, _| {
            assert!(next_run.schedule().is_running(ReminderKind::Water));
            assert!(!next_run.schedule().is_running(ReminderKind::EyeBreak));
            assert!(matches!(
                next_run.schedule().focus().map(|timer| timer.state),
                Some(FocusState::Paused { .. })
            ));
        });
    }

    /// A stop is kept too, or the next run would bring a stopped reminder back.
    #[gpui::test]
    async fn a_reminder_stopped_stays_stopped_in_the_next_run(cx: &mut TestAppContext) {
        let reminders = init(cx);
        update_reminders(cx, |content| content.enabled = Some(true));
        cx.run_until_parked();
        reminders.update(cx, |reminders, cx| {
            reminders.start_reminder(ReminderKind::Water, cx);
            reminders.stop_reminder(ReminderKind::Water, cx);
        });
        cx.run_until_parked();

        let next_run = cx.update(|cx| cx.new(Reminders::new));
        cx.run_until_parked();

        next_run.read_with(cx, |next_run, _| {
            assert!(!next_run.schedule().is_running(ReminderKind::Water));
        });
    }

    #[test]
    fn a_stored_due_time_too_large_for_the_clock_is_skipped() {
        let before = Instant::now();
        let after = before + Duration::from_secs(3600);
        let mut new = Schedule::new(lengths(), after);
        new.set_intervals([Some(WATER), None, None], after);
        let snapshot = crate::ScheduleSnapshot {
            due_at_ms: [Some(u64::MAX), None, None],
            focus: None,
        };

        new.restore(&snapshot, after, SystemTime::now());

        // Where SystemTime cannot hold the sum the slot is skipped; where it
        // can, the interval is capped. Either way restoring must not panic.
        assert!(
            new.next_due(ReminderKind::Water)
                .is_none_or(|due| due <= after + WATER)
        );
    }

    async fn stored_row(cx: &mut TestAppContext) -> Option<String> {
        cx.update(|cx| db::kvp::KeyValueStore::global(cx).read_kvp(crate::SNAPSHOT_KEY))
            .unwrap()
    }

    async fn store_row(cx: &mut TestAppContext, row: &str) {
        let kvp = cx.update(|cx| db::kvp::KeyValueStore::global(cx));
        kvp.write_kvp(crate::SNAPSHOT_KEY.to_string(), row.to_string())
            .await
            .unwrap();
    }

    /// The bug: with reminders off, a launch restored the paused round and then
    /// wrote an empty schedule over the stored one, so it was gone after one run.
    #[gpui::test]
    async fn a_launch_with_reminders_off_leaves_the_stored_schedule_alone(cx: &mut TestAppContext) {
        let _global = init(cx);
        cx.run_until_parked();
        let saved = crate::ScheduleSnapshot {
            due_at_ms: [None; 3],
            focus: Some(crate::FocusSnapshot {
                phase: FocusPhase::Focus,
                rounds: 1,
                remaining_ms: 60_000,
            }),
        };
        let row = serde_json::to_string(&saved).unwrap();
        store_row(cx, &row).await;

        let next_run = cx.update(|cx| cx.new(Reminders::new));
        cx.run_until_parked();

        next_run.read_with(cx, |next_run, _| {
            assert!(next_run.schedule().focus().is_none());
        });
        assert_eq!(stored_row(cx).await, Some(row));
    }

    async fn row_under(cx: &mut TestAppContext, key: &str) -> Option<String> {
        cx.update(|cx| db::kvp::KeyValueStore::global(cx).read_kvp(key))
            .unwrap()
    }

    #[gpui::test]
    async fn a_row_that_does_not_parse_is_kept_aside_and_the_session_saves(
        cx: &mut TestAppContext,
    ) {
        let _global = init(cx);
        update_reminders(cx, |content| content.enabled = Some(true));
        cx.run_until_parked();
        store_row(cx, "{not json").await;

        let next_run = cx.update(|cx| cx.new(Reminders::new));
        cx.run_until_parked();
        next_run.update(cx, |reminders, cx| {
            reminders.start_reminder(ReminderKind::Water, cx)
        });
        cx.run_until_parked();

        assert_eq!(
            row_under(cx, crate::UNREADABLE_KEY).await.as_deref(),
            Some("{not json")
        );
        let saved = stored_row(cx).await.unwrap();
        assert!(serde_json::from_str::<crate::ScheduleSnapshot>(&saved).is_ok());
    }

    /// The bug: turning reminders on after a launch with them off saved a fresh
    /// default over the stored round instead of restoring it.
    #[gpui::test]
    async fn turning_reminders_on_restores_what_a_held_back_launch_kept(cx: &mut TestAppContext) {
        let global = init(cx);
        cx.run_until_parked();
        // Only the instance under test may react to the settings change.
        cx.update(|cx| {
            cx.remove_global::<crate::GlobalReminders>();
        });
        drop(global);
        let saved = crate::ScheduleSnapshot {
            due_at_ms: [None; 3],
            focus: Some(crate::FocusSnapshot {
                phase: FocusPhase::Focus,
                rounds: 1,
                remaining_ms: 60_000,
            }),
        };
        store_row(cx, &serde_json::to_string(&saved).unwrap()).await;

        let next_run = cx.update(|cx| cx.new(Reminders::new));
        cx.run_until_parked();
        update_reminders(cx, |content| content.enabled = Some(true));
        cx.run_until_parked();

        next_run.read_with(cx, |next_run, _| {
            assert!(matches!(
                next_run.schedule().focus().map(|timer| timer.state),
                Some(FocusState::Paused { .. })
            ));
        });
        let kept = stored_row(cx).await.unwrap();
        let kept: crate::ScheduleSnapshot = serde_json::from_str(&kept).unwrap();
        assert!(kept.focus.is_some());
    }

    /// Nothing about the reminders changed, so nothing is written.
    #[gpui::test]
    async fn an_unrelated_settings_change_does_not_save(cx: &mut TestAppContext) {
        let _global = init(cx);
        update_reminders(cx, |content| content.enabled = Some(true));
        cx.run_until_parked();
        store_row(cx, "sentinel").await;

        cx.update(|cx| {
            SettingsStore::update_global(cx, |store, cx| {
                store.update_user_settings(cx, |content| {
                    content.theme.ui_font_size = Some(17.0.into())
                });
            });
        });
        cx.run_until_parked();

        assert_eq!(stored_row(cx).await.as_deref(), Some("sentinel"));
    }
}
