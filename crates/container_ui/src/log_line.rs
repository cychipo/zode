//! One log line, cut into the columns the log view shows: the time, the level,
//! the `[context]` and the rest.
//!
//! The engine prefixes every line with its own RFC 3339 timestamp (`docker logs
//! -t`, `kubectl logs --timestamps`), so the time is always known. What follows
//! is whatever the application printed, and only a common shape is recognised:
//! an optional prefix of the app's own stamps and ids, a level word, an
//! optional `[context]`. A line that does not have that shape keeps all of its
//! text as the message.

use chrono::{DateTime, TimeZone};
use gpui::SharedString;
use ui::Color;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LogLevel {
    Fatal,
    Error,
    Warn,
    Info,
    Log,
    Debug,
    Trace,
    Verbose,
}

impl LogLevel {
    /// The word as it is shown, the same width-ish for every level.
    pub(crate) fn label(self) -> &'static str {
        match self {
            LogLevel::Fatal => "FATAL",
            LogLevel::Error => "ERROR",
            LogLevel::Warn => "WARN",
            LogLevel::Info => "INFO",
            LogLevel::Log => "LOG",
            LogLevel::Debug => "DEBUG",
            LogLevel::Trace => "TRACE",
            LogLevel::Verbose => "VERBOSE",
        }
    }

    pub(crate) fn color(self) -> Color {
        match self {
            LogLevel::Fatal | LogLevel::Error => Color::Error,
            LogLevel::Warn => Color::Warning,
            LogLevel::Info | LogLevel::Log => Color::Success,
            LogLevel::Debug | LogLevel::Trace | LogLevel::Verbose => Color::Muted,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LogLine {
    /// `HH:MM:SS.mmm` in the zone the line was parsed for.
    pub(crate) time: Option<SharedString>,
    pub(crate) level: Option<LogLevel>,
    pub(crate) context: Option<SharedString>,
    pub(crate) message: SharedString,
}

impl LogLine {
    /// The line as one piece of text, for the clipboard.
    pub(crate) fn plain_text(&self) -> String {
        let mut text = String::new();
        for part in [
            self.time.as_ref().map(|time| time.to_string()),
            self.level.map(|level| level.label().to_string()),
            self.context.as_ref().map(|context| format!("[{context}]")),
        ]
        .into_iter()
        .flatten()
        {
            text.push_str(&part);
            text.push(' ');
        }
        text.push_str(&self.message);
        text
    }
}

/// The most of a message a row keeps. The full line is the engine's, a click
/// away in a terminal; without a cap, a process that prints 64 KiB lines fills
/// the ring with hundreds of megabytes.
pub(crate) const MAX_MESSAGE_BYTES: usize = 4096;

/// `text` cut to [`MAX_MESSAGE_BYTES`] at a character boundary, with a trailing
/// `…` when anything was left out.
fn capped(text: &str) -> SharedString {
    if text.len() <= MAX_MESSAGE_BYTES {
        return text.to_string().into();
    }
    let cut = text.floor_char_boundary(MAX_MESSAGE_BYTES);
    format!("{}\u{2026}", &text[..cut]).into()
}

/// Cuts `raw` into columns, showing the engine's timestamp in `zone`.
pub(crate) fn parse_log_line<Zone: TimeZone>(raw: &str, zone: &Zone) -> LogLine
where
    Zone::Offset: std::fmt::Display,
{
    let plain = strip_ansi(raw);
    let (source, line) = split_source(&plain);
    let (stamp, after_stamp) = line.split_once(' ').unwrap_or((line, ""));
    let (time, rest) = match DateTime::parse_from_rfc3339(stamp) {
        Ok(stamp) => {
            let local = stamp.with_timezone(zone).format("%H:%M:%S%.3f");
            (Some(SharedString::from(local.to_string())), after_stamp)
        }
        Err(_) => (None, line),
    };
    let text = rest.trim();
    let (level, own_context, message) = match split_level(text) {
        Some((level, after)) => {
            let (context, message) = split_context(after);
            (Some(level), context, message)
        }
        None => (None, None, text),
    };
    let context = match (source, own_context) {
        (Some(name), Some(own)) => Some(format!("{name} \u{b7} {own}")),
        (Some(name), None) => Some(name.to_string()),
        (None, own) => own.map(str::to_string),
    };
    LogLine {
        time,
        level,
        context: context.map(|context| capped(&context)),
        message: capped(message),
    }
}

/// The container a line came from, when the engine prefixed it, and the line
/// without that prefix. Only a prefix followed by the engine's stamp counts, so
/// a line that merely contains a `|` is left alone.
///
/// Two shapes: `docker compose logs` prints `web-1  | <stamp> ...` with the
/// name padded to align the bars, and `podman pod logs` prints
/// `<name or id> <stamp> ...`.
fn split_source(line: &str) -> (Option<&str>, &str) {
    if starts_with_stamp(line) {
        return (None, line);
    }
    if let Some((name, after_bar)) = line.split_once('|') {
        let name = name.trim_end();
        let after_bar = after_bar.strip_prefix(' ').unwrap_or(after_bar);
        if !name.is_empty() && !name.contains(char::is_whitespace) && starts_with_stamp(after_bar) {
            return (Some(name), after_bar);
        }
    }
    if let Some((name, after_name)) = line.split_once(' ')
        && !name.is_empty()
        && starts_with_stamp(after_name)
    {
        return (Some(name), after_name);
    }
    (None, line)
}

fn starts_with_stamp(text: &str) -> bool {
    text.split(' ')
        .next()
        .is_some_and(|word| DateTime::parse_from_rfc3339(word).is_ok())
}

/// How far into a line a level word is looked for. Past this it is prose.
const LEVEL_SEARCH_WORDS: usize = 10;

/// Finds the level word and returns it with the text after it. Only the words
/// ahead of it that look like a logger's own prefix -- stamps, ids, a bracketed
/// name, a dash -- may come before it; any other word means this line is not
/// in the shape, and nothing is cut.
fn split_level(text: &str) -> Option<(LogLevel, &str)> {
    let mut rest = text;
    for _ in 0..LEVEL_SEARCH_WORDS {
        let rest_trimmed = rest.trim_start();
        if rest_trimmed.is_empty() {
            return None;
        }
        let end = rest_trimmed
            .find(char::is_whitespace)
            .unwrap_or(rest_trimmed.len());
        let (word, after) = rest_trimmed.split_at(end);
        if let Some(level) = level_of(word) {
            return Some((level, after.trim_start()));
        }
        if !looks_like_prefix(word) {
            return None;
        }
        rest = after;
    }
    None
}

fn level_of(word: &str) -> Option<LogLevel> {
    let (bare, any_case) = if let Some(value) = word
        .strip_prefix("level=")
        .or_else(|| word.strip_prefix("lvl="))
    {
        (value.trim_matches('"'), true)
    } else if let Some(inner) = word.strip_prefix('[').and_then(|w| w.strip_suffix(']')) {
        (inner, true)
    } else {
        (word.trim_end_matches(':'), false)
    };
    // A bare lowercase word is ordinary prose ("log in failed"); only a
    // shouted word, or one a logger marked as a level, is read as one.
    if !any_case && bare.chars().any(|character| character.is_lowercase()) {
        return None;
    }
    Some(match bare.to_ascii_uppercase().as_str() {
        "FATAL" | "CRIT" | "CRITICAL" | "PANIC" => LogLevel::Fatal,
        "ERROR" | "ERR" => LogLevel::Error,
        "WARN" | "WARNING" | "WRN" => LogLevel::Warn,
        "INFO" | "INF" | "NOTICE" => LogLevel::Info,
        "LOG" => LogLevel::Log,
        "DEBUG" | "DBG" => LogLevel::Debug,
        "TRACE" | "TRC" => LogLevel::Trace,
        "VERBOSE" => LogLevel::Verbose,
        _ => return None,
    })
}

fn looks_like_prefix(word: &str) -> bool {
    word == "-"
        || word.eq_ignore_ascii_case("am")
        || word.eq_ignore_ascii_case("pm")
        || (word.starts_with('[') && word.ends_with(']'))
        || word.chars().any(|character| character.is_ascii_digit())
}

/// A `[context]` right at the start, read to its closing bracket.
fn split_context(text: &str) -> (Option<&str>, &str) {
    let Some(inner) = text.strip_prefix('[') else {
        return (None, text);
    };
    match inner.find(']') {
        Some(end) if end > 0 => (Some(&inner[..end]), inner[end + 1..].trim_start()),
        _ => (None, text),
    }
}

/// Removes terminal escape sequences, which print as garbage outside a terminal,
/// and every other control character except the tab.
pub(crate) fn strip_ansi(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if character == '\u{1b}' {
            match characters.next() {
                // CSI: parameters, then one final byte in `@`..=`~`.
                Some('[') => {
                    for next in characters.by_ref() {
                        if ('@'..='~').contains(&next) {
                            break;
                        }
                    }
                }
                // OSC: up to BEL or ESC `\`.
                Some(']') => {
                    while let Some(next) = characters.next() {
                        if next == '\u{7}' {
                            break;
                        }
                        if next == '\u{1b}' {
                            if characters.peek() == Some(&'\\') {
                                characters.next();
                            }
                            break;
                        }
                    }
                }
                // Any other escape is two characters long.
                _ => {}
            }
        } else if character == '\t' || !character.is_control() {
            plain.push(character);
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn text(value: &Option<SharedString>) -> Option<&str> {
        value.as_ref().map(|value| value.as_ref())
    }

    fn parse(raw: &str) -> LogLine {
        parse_log_line(raw, &Utc)
    }

    #[test]
    fn a_full_line_is_cut_into_time_level_context_and_message() {
        let line = parse("2024-05-01T08:21:48.210123456Z INFO [RoutesResolver] Mapped {/api, GET}");
        assert_eq!(text(&line.time), Some("08:21:48.210"));
        assert_eq!(line.level, Some(LogLevel::Info));
        assert_eq!(text(&line.context), Some("RoutesResolver"));
        assert_eq!(line.message.as_ref(), "Mapped {/api, GET}");
    }

    #[test]
    fn the_time_is_shown_in_the_zone_asked_for() {
        let zone = chrono::FixedOffset::east_opt(7 * 3600).expect("a valid offset");
        let line = parse_log_line("2024-05-01T08:21:48.210Z hello", &zone);
        assert_eq!(text(&line.time), Some("15:21:48.210"));
        assert_eq!(line.message.as_ref(), "hello");
    }

    /// NestJS and most loggers print their own stamp and pid ahead of the level.
    #[test]
    fn the_apps_own_prefix_ahead_of_the_level_is_dropped() {
        let line = parse(
            "2024-05-01T08:21:48.210Z [Nest] 41  - 05/01/2024, 8:21:48 AM     LOG [NestFactory] Starting",
        );
        assert_eq!(line.level, Some(LogLevel::Log));
        assert_eq!(text(&line.context), Some("NestFactory"));
        assert_eq!(line.message.as_ref(), "Starting");
    }

    #[test]
    fn levels_are_read_in_their_common_spellings() {
        for (word, level) in [
            ("WARN", LogLevel::Warn),
            ("WARNING:", LogLevel::Warn),
            ("[error]", LogLevel::Error),
            ("level=debug", LogLevel::Debug),
            ("ERR", LogLevel::Error),
            ("FATAL", LogLevel::Fatal),
            ("TRACE", LogLevel::Trace),
            ("VERBOSE", LogLevel::Verbose),
        ] {
            let line = parse(&format!("2024-05-01T08:21:48Z {word} something"));
            assert_eq!(line.level, Some(level), "{word}");
            assert_eq!(line.message.as_ref(), "something", "{word}");
        }
    }

    /// A lowercase English word is not a level: "log in failed" stays a message.
    #[test]
    fn an_ordinary_word_is_not_taken_for_a_level() {
        let line = parse("2024-05-01T08:21:48Z log in failed for alice");
        assert_eq!(line.level, None);
        assert_eq!(line.message.as_ref(), "log in failed for alice");
    }

    #[test]
    fn a_line_without_the_shape_keeps_its_time_and_all_of_its_text() {
        let line = parse("2024-05-01T08:21:48.5Z listening on :8080 [ok]");
        assert_eq!(text(&line.time), Some("08:21:48.500"));
        assert_eq!(line.level, None);
        assert_eq!(line.context, None);
        assert_eq!(line.message.as_ref(), "listening on :8080 [ok]");
    }

    #[test]
    fn a_line_without_an_engine_stamp_is_all_message() {
        let line = parse("plain text");
        assert_eq!(line.time, None);
        assert_eq!(line.message.as_ref(), "plain text");
    }

    #[test]
    fn an_empty_line_stays_empty() {
        let line = parse("2024-05-01T08:21:48Z ");
        assert_eq!(text(&line.time), Some("08:21:48.000"));
        assert_eq!(line.message.as_ref(), "");
        assert_eq!(parse("").message.as_ref(), "");
    }

    #[test]
    fn colour_codes_are_removed_before_reading_the_level() {
        let line = parse(
            "2024-05-01T08:21:48Z \u{1b}[32mINFO\u{1b}[39m \u{1b}[33m[App]\u{1b}[39m ready\u{1b}]0;title\u{7}",
        );
        assert_eq!(line.level, Some(LogLevel::Info));
        assert_eq!(text(&line.context), Some("App"));
        assert_eq!(line.message.as_ref(), "ready");
    }

    #[test]
    fn control_characters_go_and_tabs_stay() {
        assert_eq!(strip_ansi("a\tb\u{8}c\u{1b}[1;31md\u{1b}[0m"), "a\tbcd");
    }

    #[test]
    fn a_context_with_spaces_is_read_to_its_closing_bracket() {
        let line = parse("2024-05-01T08:21:48Z ERROR [Routes Resolver] gone");
        assert_eq!(text(&line.context), Some("Routes Resolver"));
        assert_eq!(line.message.as_ref(), "gone");
    }

    #[test]
    fn the_copied_text_is_what_the_row_shows() {
        let line = parse("2024-05-01T08:21:48.210Z WARN [Db] slow");
        assert_eq!(line.plain_text(), "08:21:48.210 WARN [Db] slow");
    }

    #[test]
    fn a_compose_line_keeps_its_columns_and_names_its_service() {
        let line = parse("web-1  | 2024-05-01T08:21:48.210Z INFO [Boot] listening on :8080");
        assert_eq!(text(&line.time), Some("08:21:48.210"));
        assert_eq!(line.level, Some(LogLevel::Info));
        assert_eq!(text(&line.context), Some("web-1 \u{b7} Boot"));
        assert_eq!(line.message.as_ref(), "listening on :8080");
    }

    #[test]
    fn a_compose_line_without_a_context_shows_the_service_in_that_column() {
        let line = parse("db-1      | 2024-05-01T08:21:49.000Z ready to accept connections");
        assert_eq!(text(&line.time), Some("08:21:49.000"));
        assert_eq!(line.level, None);
        assert_eq!(text(&line.context), Some("db-1"));
        assert_eq!(line.message.as_ref(), "ready to accept connections");
    }

    #[test]
    fn a_compose_prefix_in_colour_is_read_too() {
        let line = parse("\u{1b}[36mweb-1  |\u{1b}[0m 2024-05-01T08:21:48Z WARN slow");
        assert_eq!(text(&line.context), Some("web-1"));
        assert_eq!(line.level, Some(LogLevel::Warn));
        assert_eq!(line.message.as_ref(), "slow");
    }

    #[test]
    fn a_podman_pod_line_is_prefixed_with_the_container_name_or_id() {
        let line = parse("3f9c1b2a7d4e 2024-05-01T08:21:48.210123456+00:00 ERROR [Db] refused");
        assert_eq!(text(&line.time), Some("08:21:48.210"));
        assert_eq!(line.level, Some(LogLevel::Error));
        assert_eq!(text(&line.context), Some("3f9c1b2a7d4e \u{b7} Db"));
        assert_eq!(line.message.as_ref(), "refused");

        let line = parse("web-pod-app 2024-05-01T08:21:48.000000000Z plain text");
        assert_eq!(text(&line.context), Some("web-pod-app"));
        assert_eq!(line.message.as_ref(), "plain text");
    }

    /// A bar that is not followed by the engine's stamp is application text,
    /// not a prefix.
    #[test]
    fn a_bar_without_a_stamp_after_it_is_not_a_prefix() {
        let line = parse("a | b");
        assert_eq!(line.context, None);
        assert_eq!(line.message.as_ref(), "a | b");
    }

    #[test]
    fn a_long_message_is_cut_at_the_cap_with_an_ellipsis() {
        let line = parse(&format!(
            "2024-05-01T08:21:48Z {}",
            "x".repeat(MAX_MESSAGE_BYTES * 4)
        ));
        assert_eq!(
            line.message.len(),
            MAX_MESSAGE_BYTES + '\u{2026}'.len_utf8()
        );
        assert!(line.message.ends_with('\u{2026}'));

        let exact = parse(&format!(
            "2024-05-01T08:21:48Z {}",
            "x".repeat(MAX_MESSAGE_BYTES)
        ));
        assert_eq!(
            exact.message.len(),
            MAX_MESSAGE_BYTES,
            "at the cap, nothing is cut"
        );
    }

    /// The cap falls inside a two-byte character: the cut steps back to the
    /// start of it rather than splitting it.
    #[test]
    fn the_cap_never_splits_a_multi_byte_character() {
        let message = format!("{}\u{e9}\u{e9}\u{e9}", "a".repeat(MAX_MESSAGE_BYTES - 1));
        let line = parse(&format!("2024-05-01T08:21:48Z {message}"));
        assert_eq!(
            line.message.as_ref(),
            format!("{}\u{2026}", "a".repeat(MAX_MESSAGE_BYTES - 1))
        );
    }
}
