//! The text of a git operation's output tab and the colours it is read in.
//!
//! The tab is an ordinary read-only editor, so the header the design draws above the log is its
//! first line, and colour is a set of highlight ranges over the final text. Both are plain
//! functions of strings so they can be pinned without a window.

use std::{ops::Range, time::Duration};

use git::repository::RemoteCommandOutput;

/// What a span of the output is, in the terms the design colours it by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OutputTone {
    /// The command itself, brightest.
    Command,
    Muted,
    Success,
    Failure,
    Link,
    Hash,
    /// A ref git created or moved: `[new branch]`, `origin/main`.
    Ref,
}

/// How long a command ran, as a header would say it: `250ms`, `1.8s`, `1m 5s`.
pub fn format_duration(duration: Duration) -> String {
    let milliseconds = duration.as_millis();
    if milliseconds < 1_000 {
        return format!("{milliseconds}ms");
    }
    let tenths = (milliseconds + 50) / 100;
    if tenths < 600 {
        return format!("{}.{}s", tenths / 10, tenths % 10);
    }
    let seconds = (milliseconds + 500) / 1_000;
    format!("{}m {}s", seconds / 60, seconds % 60)
}

/// The first line of the tab: `git fetch · repository · exit 0 · 1.8s`. What the run did not
/// report (an older peer sends no exit status or duration) is left out rather than guessed.
pub fn output_header(
    operation: &str,
    repository: Option<&str>,
    output: &RemoteCommandOutput,
) -> String {
    let mut parts = vec![format!("git {operation}")];
    parts.extend(repository.map(str::to_string));
    parts.extend(output.exit_status.map(|status| format!("exit {status}")));
    parts.extend(output.duration.map(format_duration));
    parts.join(" · ")
}

/// Colour ranges, as byte offsets into `text`, for a document that starts with `output_header`.
pub fn output_highlights(text: &str) -> Vec<(Range<usize>, OutputTone)> {
    let mut highlights = Vec::new();
    let mut line_start = 0;
    for (line_index, line) in text.split_inclusive('\n').enumerate() {
        let content = line.trim_end_matches('\n');
        if line_index == 0 {
            highlight_header(content, line_start, &mut highlights);
        } else {
            highlight_log_line(content, line_start, &mut highlights);
        }
        line_start += line.len();
    }
    highlights
}

fn highlight_header(
    line: &str,
    line_start: usize,
    highlights: &mut Vec<(Range<usize>, OutputTone)>,
) {
    let mut offset = 0;
    for (index, part) in line.split(" · ").enumerate() {
        let tone = match index {
            0 => OutputTone::Command,
            _ if part
                .strip_prefix("exit ")
                .is_some_and(|status| status == "0") =>
            {
                OutputTone::Success
            }
            _ if part.starts_with("exit ") => OutputTone::Failure,
            _ => OutputTone::Muted,
        };
        if !part.is_empty() {
            highlights.push((line_start + offset..line_start + offset + part.len(), tone));
        }
        offset += part.len() + " · ".len();
    }
}

fn highlight_log_line(
    line: &str,
    line_start: usize,
    highlights: &mut Vec<(Range<usize>, OutputTone)>,
) {
    if matches!(line.trim_end(), "stdout:" | "stderr:") {
        highlights.push((
            line_start..line_start + line.trim_end().len(),
            OutputTone::Muted,
        ));
        return;
    }

    let marker = ["[new branch]", "[new tag]"]
        .into_iter()
        .find_map(|marker| line.find(marker).map(|start| start..start + marker.len()));
    if let Some(marker) = &marker {
        highlights.push((
            line_start + marker.start..line_start + marker.end,
            OutputTone::Ref,
        ));
    }

    let mut previous: Option<&str> = None;
    let mut after_arrow = false;
    for (token_offset, token) in tokens(line) {
        if marker
            .as_ref()
            .is_some_and(|marker| marker.contains(&token_offset))
        {
            continue;
        }
        let range = line_start + token_offset..line_start + token_offset + token.len();
        let tone = if token == "->" {
            after_arrow = true;
            Some(OutputTone::Muted)
        } else if is_url(token)
            || (matches!(previous, Some("From" | "To")) && token.contains([':', '/']))
        {
            Some(OutputTone::Link)
        } else if after_arrow {
            Some(OutputTone::Ref)
        } else if is_hash_range(token) {
            Some(OutputTone::Hash)
        } else {
            None
        };
        if let Some(tone) = tone {
            highlights.push((range, tone));
        }
        previous = Some(token);
    }
}

/// Whitespace-separated words with their byte offsets.
fn tokens(line: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut offset = 0;
    line.split(' ').filter_map(move |word| {
        let start = offset;
        offset += word.len() + 1;
        (!word.is_empty()).then_some((start, word))
    })
}

fn is_url(token: &str) -> bool {
    ["https://", "http://", "ssh://", "git@"]
        .iter()
        .any(|prefix| token.starts_with(prefix))
}

/// `abc1234`, `abc1234..def5678` or `abc1234...def5678`: at least seven hex digits at each end.
fn is_hash_range(token: &str) -> bool {
    let is_hash = |part: &str| part.len() >= 7 && part.chars().all(|c| c.is_ascii_hexdigit());
    match token.split_once("..") {
        Some((from, to)) => is_hash(from) && is_hash(to.trim_start_matches('.')),
        None => is_hash(token),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(exit_status: Option<i32>, duration: Option<Duration>) -> RemoteCommandOutput {
        RemoteCommandOutput {
            exit_status,
            duration,
            ..Default::default()
        }
    }

    #[test]
    fn a_duration_reads_in_the_unit_that_fits() {
        assert_eq!(format_duration(Duration::from_millis(250)), "250ms");
        assert_eq!(format_duration(Duration::from_millis(1_800)), "1.8s");
        assert_eq!(format_duration(Duration::from_millis(59_960)), "1m 0s");
        assert_eq!(format_duration(Duration::from_secs(65)), "1m 5s");
    }

    #[test]
    fn the_header_leaves_out_what_the_run_did_not_report() {
        assert_eq!(
            output_header(
                "fetch",
                Some("sclm"),
                &run(Some(0), Some(Duration::from_millis(1_800)))
            ),
            "git fetch · sclm · exit 0 · 1.8s"
        );
        assert_eq!(output_header("pull", None, &run(None, None)), "git pull");
        assert_eq!(
            output_header("push", Some("sclm"), &run(Some(1), None)),
            "git push · sclm · exit 1"
        );
    }

    fn painted(text: &str, highlights: &[(Range<usize>, OutputTone)]) -> Vec<(String, OutputTone)> {
        highlights
            .iter()
            .map(|(range, tone)| (text[range.clone()].to_string(), *tone))
            .collect()
    }

    const FETCH_LOG: &str = "git fetch · sclm · exit 0 · 1.8s\n\nstdout:\n\nstderr:\nFrom github.com:foo/bar\n * [new branch]      feature -> origin/feature\n   abc1234..def5678  main    -> origin/main\n";

    #[test]
    fn the_header_is_coloured_by_what_each_part_says() {
        let painted = painted(FETCH_LOG, &output_highlights(FETCH_LOG));

        assert!(
            painted.contains(&("git fetch".into(), OutputTone::Command)),
            "{painted:?}"
        );
        assert!(
            painted.contains(&("exit 0".into(), OutputTone::Success)),
            "{painted:?}"
        );
        assert!(
            painted.contains(&("1.8s".into(), OutputTone::Muted)),
            "{painted:?}"
        );
    }

    #[test]
    fn a_failed_exit_is_coloured_as_a_failure() {
        let text = "git push · exit 128\n\nstderr:\nfatal: nope\n";
        let painted = painted(text, &output_highlights(text));

        assert!(
            painted.contains(&("exit 128".into(), OutputTone::Failure)),
            "{painted:?}"
        );
    }

    #[test]
    fn the_log_marks_streams_hashes_refs_and_urls() {
        let text = "git fetch\n\nstdout:\n\nstderr:\nFrom https://example.com/foo/bar.git\n * [new branch]      feature -> origin/feature\n   abc1234..def5678  main    -> origin/main\n";
        let painted = painted(text, &output_highlights(text));

        for expected in [
            ("stderr:", OutputTone::Muted),
            ("https://example.com/foo/bar.git", OutputTone::Link),
            ("[new branch]", OutputTone::Ref),
            ("origin/feature", OutputTone::Ref),
            ("abc1234..def5678", OutputTone::Hash),
            ("origin/main", OutputTone::Ref),
            ("->", OutputTone::Muted),
        ] {
            assert!(
                painted.contains(&(expected.0.into(), expected.1)),
                "{expected:?} missing from {painted:?}"
            );
        }
    }

    #[test]
    fn every_range_is_in_bounds_and_on_character_boundaries() {
        let text = "git fetch · héllo · exit 0\n\nstderr:\nrémote: ✓ done 1234567 ->  naïve\n";
        for (range, _) in output_highlights(text) {
            assert!(
                range.start < range.end && range.end <= text.len(),
                "{range:?}"
            );
            assert!(
                text.is_char_boundary(range.start) && text.is_char_boundary(range.end),
                "{range:?} splits a character"
            );
        }
    }

    #[test]
    fn a_word_that_only_looks_like_a_hash_is_left_alone() {
        let text = "git fetch\n\nstderr:\nsomething deadbeefcafe-not-a-hash 12345 abcdef\n";
        let painted = painted(text, &output_highlights(text));

        assert!(
            !painted.iter().any(|(_, tone)| *tone == OutputTone::Hash),
            "{painted:?}"
        );
    }
}
