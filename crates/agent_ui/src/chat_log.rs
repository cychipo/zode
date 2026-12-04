//! The items a chat view shows, folded from transcript pieces.
//!
//! At most [`MAX_ITEMS`] are held. The rest are known only by where they start
//! in the transcript -- one offset per [`PAGE`] items -- and are read again
//! when the user scrolls to them, a page at a time. That window is what keeps
//! a session of tens of thousands of messages to the memory of five hundred.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use agent_sessions::{ChatPiece, ChatUsage, LineRead, ToolKind};
use gpui::SharedString;

use crate::transcript_tail::ReadLine;

/// The most items held in memory.
pub(crate) const MAX_ITEMS: usize = 500;

/// How many items are read again, or let go, at a time.
pub(crate) const PAGE: usize = 100;

/// The most calls one tool group lists. A turn that runs more is still
/// counted, but past this its calls are not kept one by one.
pub(crate) const MAX_CALLS_PER_GROUP: usize = 200;

/// How many items back a tool result looks for the call it answers. Results
/// arrive right after their calls; one that does not is drawn as pending.
const RESULT_LOOKBACK: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ChatItem {
    Prompt(SharedString),
    Reply(SharedString),
    Tools(ToolGroup),
    Duration(Duration),
    Recap(SharedString),
    Interrupted,
    Compacted,
}

/// Tool calls made one after another, drawn as one line until expanded.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ToolGroup {
    pub calls: Vec<ToolCallRow>,
    /// Calls past [`MAX_CALLS_PER_GROUP`], counted but not kept.
    pub more_calls: Vec<ToolKind>,
    pub expanded: bool,
}

impl ToolGroup {
    pub(crate) fn summary(&self) -> String {
        agent_sessions::tool_summary(
            self.calls
                .iter()
                .map(|call| call.tool)
                .chain(self.more_calls.iter().copied()),
        )
    }

    fn push(&mut self, call: ToolCallRow) {
        if self.calls.len() < MAX_CALLS_PER_GROUP {
            self.calls.push(call);
        } else {
            self.more_calls.push(call.tool);
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ToolCallRow {
    pub id: Option<Arc<str>>,
    pub tool: ToolKind,
    pub label: SharedString,
    pub outcome: ToolOutcome,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToolOutcome {
    Pending,
    Succeeded,
    Failed,
}

/// An item and the transcript offset of the line it started at.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ChatEntry {
    pub item: ChatItem,
    pub offset: u64,
}

/// A change to the shown items, for the list that draws them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Splice {
    pub range: Range<usize>,
    pub count: usize,
}

/// A stretch of the transcript to read again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PageRequest {
    pub range: Range<u64>,
    /// The index the page's first item takes.
    pub first: usize,
    pub newer: bool,
}

/// Turns pieces into items. Its only state is whether the last item is a
/// group a new call joins, which is why a stretch that starts at an item can
/// be folded again from scratch and come out the same.
#[derive(Debug, Default)]
struct ChatFold {
    last_is_tools: bool,
}

enum FoldStep {
    Push(ChatItem),
    AddCall(ToolCallRow),
    Result { id: String, failed: bool },
    Usage(ChatUsage),
}

impl ChatFold {
    fn fold(&mut self, piece: ChatPiece) -> FoldStep {
        let item = match piece {
            ChatPiece::ToolCall { id, tool, label } => {
                let call = ToolCallRow {
                    id: id.map(Arc::from),
                    tool,
                    label: label.into(),
                    outcome: ToolOutcome::Pending,
                };
                if self.last_is_tools {
                    return FoldStep::AddCall(call);
                }
                self.last_is_tools = true;
                let mut group = ToolGroup::default();
                group.push(call);
                return FoldStep::Push(ChatItem::Tools(group));
            }
            // A result answers a call; it does not end the run of calls.
            ChatPiece::ToolResult { id, failed } => return FoldStep::Result { id, failed },
            ChatPiece::Usage(usage) => return FoldStep::Usage(usage),
            ChatPiece::Prompt(text) => ChatItem::Prompt(text.into()),
            ChatPiece::Text(text) => ChatItem::Reply(text.into()),
            ChatPiece::TurnDuration(duration) => ChatItem::Duration(duration),
            ChatPiece::Interrupted => ChatItem::Interrupted,
            ChatPiece::Compacted => ChatItem::Compacted,
            ChatPiece::Recap(text) => ChatItem::Recap(text.into()),
        };
        self.last_is_tools = false;
        FoldStep::Push(item)
    }
}

/// Applies a step that changes an item already held: a call joining the last
/// group, or a result marking its call. Returns the index of the item changed.
fn amend(entries: &mut VecDeque<ChatEntry>, step: FoldStep) -> Option<usize> {
    match step {
        FoldStep::AddCall(call) => {
            let last = entries.len().checked_sub(1)?;
            let ChatItem::Tools(group) = &mut entries.get_mut(last)?.item else {
                return None;
            };
            group.push(call);
            Some(last)
        }
        FoldStep::Result { id, failed } => {
            let lookback = entries.len().saturating_sub(RESULT_LOOKBACK);
            (lookback..entries.len()).rev().find(|index| {
                let Some(ChatEntry {
                    item: ChatItem::Tools(group),
                    ..
                }) = entries.get_mut(*index)
                else {
                    return false;
                };
                let Some(call) = group
                    .calls
                    .iter_mut()
                    .find(|call| call.id.as_deref() == Some(id.as_str()))
                else {
                    return false;
                };
                call.outcome = if failed {
                    ToolOutcome::Failed
                } else {
                    ToolOutcome::Succeeded
                };
                true
            })
        }
        FoldStep::Push(_) | FoldStep::Usage(_) => None,
    }
}

/// Where a page of items starts: the offset of the line its first item came
/// from, and that item's index. A page starts only at a line's first item, so
/// reading it again from that offset makes exactly its items.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PageStart {
    offset: u64,
    index: usize,
}

#[derive(Debug, Default)]
pub(crate) struct ChatLog {
    entries: VecDeque<ChatEntry>,
    /// The index of `entries[0]` among every item the transcript has made.
    first: usize,
    /// Every item the transcript has made so far.
    total: usize,
    /// Where each page starts, about one per [`PAGE`] items. Sixteen bytes a
    /// page is all that is kept of the items let go.
    page_starts: Vec<PageStart>,
    /// Whether the shown items stop short of the newest.
    detached: bool,
    live: ChatFold,
    /// Where the live reading has got to.
    live_end: u64,
    usage: Option<ChatUsage>,
    splices: Vec<Splice>,
}

impl ChatLog {
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn get(&self, index: usize) -> Option<&ChatEntry> {
        self.entries.get(index)
    }

    pub(crate) fn get_mut(&mut self, index: usize) -> Option<&mut ChatEntry> {
        self.entries.get_mut(index)
    }

    /// The index among all items of the item shown at `index`.
    pub(crate) fn absolute_index(&self, index: usize) -> usize {
        self.first + index
    }

    #[cfg(test)]
    pub(crate) fn total(&self) -> usize {
        self.total
    }

    #[cfg(test)]
    pub(crate) fn is_detached(&self) -> bool {
        self.detached
    }

    pub(crate) fn usage(&self) -> Option<&ChatUsage> {
        self.usage.as_ref()
    }

    /// The changes since the last call, in order.
    pub(crate) fn take_splices(&mut self) -> Vec<Splice> {
        std::mem::take(&mut self.splices)
    }

    /// Forgets everything, for a transcript that started again.
    pub(crate) fn reset(&mut self) {
        let shown = self.entries.len();
        *self = Self::default();
        if shown > 0 {
            self.splices.push(Splice {
                range: 0..shown,
                count: 0,
            });
        }
    }

    /// Folds the lines the live reading found, which ends at `live_end`.
    pub(crate) fn apply_live(&mut self, lines: &[ReadLine], live_end: u64) {
        for line in lines {
            let LineRead::Pieces(pieces) = &line.read else {
                continue;
            };
            let mut starts_line = true;
            for piece in pieces {
                let step = self.live.fold(piece.clone());
                // A page may start only at an item its line starts with: read
                // again from that line, a call that joined the group before it
                // would make a group of its own and shift every index after.
                let ends_line_start = !matches!(step, FoldStep::Usage(_));
                match step {
                    FoldStep::Push(item) => self.push_live(item, line.offset, starts_line),
                    FoldStep::Usage(usage) => self.note_usage(usage),
                    // While detached the newest items are not held, and the
                    // page that holds them is folded afresh when it is read.
                    _ if self.detached => {}
                    step => {
                        if let Some(index) = amend(&mut self.entries, step) {
                            self.splices.push(Splice {
                                range: index..index + 1,
                                count: 1,
                            });
                        }
                    }
                }
                if ends_line_start {
                    starts_line = false;
                }
            }
        }
        self.live_end = live_end;
    }

    fn note_usage(&mut self, usage: ChatUsage) {
        let previous = self.usage.take().unwrap_or_default();
        self.usage = Some(ChatUsage {
            model: usage.model.or(previous.model),
            context_tokens: usage.context_tokens.or(previous.context_tokens),
        });
    }

    fn push_live(&mut self, item: ChatItem, offset: u64, starts_line: bool) {
        let index = self.total;
        if starts_line && index >= self.page_starts.len() * PAGE {
            self.page_starts.push(PageStart { offset, index });
        }
        self.total += 1;
        if self.detached {
            return;
        }
        let at = self.entries.len();
        self.entries.push_back(ChatEntry { item, offset });
        self.splices.push(Splice {
            range: at..at,
            count: 1,
        });
        self.let_go_of_oldest();
    }

    /// The page that starts at item `index`, by its position in `page_starts`.
    fn page_at(&self, index: usize) -> Option<usize> {
        self.page_starts
            .binary_search_by_key(&index, |start| start.index)
            .ok()
    }

    /// Lets go of whole pages from the front until no more than
    /// [`MAX_ITEMS`] are held.
    fn let_go_of_oldest(&mut self) {
        while self.entries.len() > MAX_ITEMS {
            let Some(next) = self
                .page_at(self.first)
                .and_then(|page| self.page_starts.get(page + 1))
                .filter(|next| next.index < self.first + self.entries.len())
            else {
                return;
            };
            let count = next.index - self.first;
            self.entries.drain(..count);
            self.first = next.index;
            self.splices.push(Splice {
                range: 0..count,
                count: 0,
            });
        }
    }

    /// Lets go of whole pages from the back until no more than [`MAX_ITEMS`]
    /// are held. The newest are then no longer shown.
    fn let_go_of_newest(&mut self) {
        while self.entries.len() > MAX_ITEMS {
            let end = self.first + self.entries.len();
            let Some(last) = self
                .page_starts
                .iter()
                .rev()
                .find(|start| start.index > self.first && start.index < end)
            else {
                return;
            };
            let kept = last.index - self.first;
            let shown = self.entries.len();
            self.entries.truncate(kept);
            self.splices.push(Splice {
                range: kept..shown,
                count: 0,
            });
        }
        self.detached = self.first + self.entries.len() < self.total;
    }

    /// The page before the shown items, if any was let go.
    pub(crate) fn older_page(&self) -> Option<PageRequest> {
        let page = self.page_at(self.first)?;
        let previous = self.page_starts.get(page.checked_sub(1)?)?;
        let current = self.page_starts.get(page)?;
        Some(PageRequest {
            range: previous.offset..current.offset,
            first: previous.index,
            newer: false,
        })
    }

    /// The page after the shown items, while they stop short of the newest.
    pub(crate) fn newer_page(&self) -> Option<PageRequest> {
        if !self.detached {
            return None;
        }
        let end = self.first + self.entries.len();
        let page = self.page_at(end)?;
        let start = self.page_starts.get(page)?;
        let range_end = self
            .page_starts
            .get(page + 1)
            .map_or(self.live_end, |next| next.offset);
        Some(PageRequest {
            range: start.offset..range_end,
            first: end,
            newer: true,
        })
    }

    /// Takes in a page read for `request`. A page that no longer fits where it
    /// was asked for -- the log was reset, or paged elsewhere meanwhile -- is
    /// dropped.
    pub(crate) fn insert_page(&mut self, request: &PageRequest, page: Vec<ChatEntry>) {
        let expected = if request.newer {
            self.newer_page()
        } else {
            self.older_page()
        };
        if expected.as_ref() != Some(request) || page.is_empty() {
            return;
        }
        let count = page.len();
        if request.newer {
            let at = self.entries.len();
            self.entries.extend(page);
            self.splices.push(Splice {
                range: at..at,
                count,
            });
            self.let_go_of_oldest();
            self.detached = self.first + self.entries.len() < self.total;
        } else {
            for entry in page.into_iter().rev() {
                self.entries.push_front(entry);
            }
            self.first = request.first;
            self.splices.push(Splice { range: 0..0, count });
            self.let_go_of_newest();
        }
    }
}

/// Folds a stretch read again into items, from scratch.
pub(crate) fn fold_page(lines: &[ReadLine]) -> Vec<ChatEntry> {
    let mut fold = ChatFold::default();
    let mut entries = VecDeque::new();
    for line in lines {
        let LineRead::Pieces(pieces) = &line.read else {
            continue;
        };
        for piece in pieces {
            match fold.fold(piece.clone()) {
                FoldStep::Push(item) => entries.push_back(ChatEntry {
                    item,
                    offset: line.offset,
                }),
                step => {
                    amend(&mut entries, step);
                }
            }
        }
    }
    entries.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_sessions::SkipKind;

    fn line(offset: u64, pieces: Vec<ChatPiece>) -> ReadLine {
        ReadLine {
            offset,
            read: LineRead::Pieces(pieces),
        }
    }

    fn call(id: &str, tool: ToolKind) -> ChatPiece {
        ChatPiece::ToolCall {
            id: Some(id.to_string()),
            tool,
            label: format!("label of {id}"),
        }
    }

    fn items(log: &ChatLog) -> Vec<ChatItem> {
        (0..log.len())
            .filter_map(|index| log.get(index))
            .map(|entry| entry.item.clone())
            .collect()
    }

    /// One prompt per line, ten bytes apart, so offsets are easy to predict.
    fn prompts(range: Range<usize>) -> Vec<ReadLine> {
        range
            .map(|index| {
                line(
                    index as u64 * 10,
                    vec![ChatPiece::Prompt(format!("message {index}"))],
                )
            })
            .collect()
    }

    #[test]
    fn calls_in_a_row_are_one_group_and_their_results_mark_them() {
        let mut log = ChatLog::default();
        log.apply_live(
            &[
                line(0, vec![ChatPiece::Prompt("go".into())]),
                line(10, vec![call("a", ToolKind::Shell)]),
                line(
                    20,
                    vec![ChatPiece::ToolResult {
                        id: "a".into(),
                        failed: false,
                    }],
                ),
                line(
                    30,
                    vec![call("b", ToolKind::Shell), call("c", ToolKind::Read)],
                ),
                line(
                    40,
                    vec![ChatPiece::ToolResult {
                        id: "c".into(),
                        failed: true,
                    }],
                ),
                line(50, vec![ChatPiece::Text("done".into())]),
                line(60, vec![call("d", ToolKind::Edit)]),
                line(70, vec![ChatPiece::TurnDuration(Duration::from_secs(56))]),
            ],
            80,
        );
        let shown = items(&log);
        assert_eq!(shown.len(), 5, "{shown:#?}");
        let ChatItem::Tools(group) = &shown[1] else {
            panic!("the calls are grouped: {shown:#?}");
        };
        assert_eq!(group.summary(), "Ran 2 shell commands, read 1 file");
        let outcomes: Vec<ToolOutcome> = group.calls.iter().map(|call| call.outcome).collect();
        assert_eq!(
            outcomes,
            [
                ToolOutcome::Succeeded,
                ToolOutcome::Pending,
                ToolOutcome::Failed
            ]
        );
        assert_eq!(shown[2], ChatItem::Reply("done".into()));
        assert!(matches!(&shown[3], ChatItem::Tools(group) if group.calls.len() == 1));
        assert_eq!(shown[4], ChatItem::Duration(Duration::from_secs(56)));
        assert_eq!(log.get(1).map(|entry| entry.offset), Some(10));
    }

    #[test]
    fn usage_and_skipped_lines_add_no_items() {
        let mut log = ChatLog::default();
        log.apply_live(
            &[
                line(
                    0,
                    vec![ChatPiece::Usage(ChatUsage {
                        model: Some("claude-opus-4-5".into()),
                        context_tokens: Some(12_000),
                    })],
                ),
                ReadLine {
                    offset: 10,
                    read: LineRead::Skipped {
                        kind: SkipKind::Unreadable,
                    },
                },
                line(
                    20,
                    vec![ChatPiece::Usage(ChatUsage {
                        model: None,
                        context_tokens: Some(13_000),
                    })],
                ),
            ],
            30,
        );
        assert_eq!(log.len(), 0);
        assert_eq!(
            log.usage(),
            Some(&ChatUsage {
                model: Some("claude-opus-4-5".into()),
                context_tokens: Some(13_000),
            }),
            "a request that names no model keeps the one already known"
        );
    }

    #[test]
    fn the_list_hears_of_every_change() {
        let mut log = ChatLog::default();
        log.apply_live(
            &[
                line(0, vec![call("a", ToolKind::Shell)]),
                line(10, vec![call("b", ToolKind::Shell)]),
            ],
            20,
        );
        assert_eq!(
            log.take_splices(),
            [
                Splice {
                    range: 0..0,
                    count: 1
                },
                Splice {
                    range: 0..1,
                    count: 1
                }
            ]
        );
        log.reset();
        assert_eq!(
            log.take_splices(),
            [Splice {
                range: 0..1,
                count: 0
            }]
        );
        assert_eq!(log.len(), 0);
    }

    #[test]
    fn no_more_than_the_cap_is_held_however_long_the_session() {
        let mut log = ChatLog::default();
        log.apply_live(&prompts(0..1000), 10_000);
        assert!(log.len() <= MAX_ITEMS, "{}", log.len());
        assert_eq!(log.total(), 1000);
        assert_eq!(
            log.get(log.len() - 1).map(|entry| entry.item.clone()),
            Some(ChatItem::Prompt("message 999".into())),
            "the newest are the ones kept"
        );
        assert_eq!(
            log.absolute_index(0) % PAGE,
            0,
            "items are let go a page at a time"
        );
        assert_eq!(
            log.page_starts.len(),
            10,
            "one offset per page is all that is kept of the rest"
        );
    }

    #[test]
    fn scrolling_back_reads_the_page_before_and_lets_the_newest_go() {
        let mut log = ChatLog::default();
        let lines = prompts(0..1000);
        log.apply_live(&lines, 10_000);
        let first_shown = log.absolute_index(0);
        log.take_splices();

        let request = log
            .older_page()
            .expect("there are items before the shown ones");
        assert_eq!(request.first, first_shown - PAGE);
        assert_eq!(
            request.range,
            (request.first as u64 * 10)..(first_shown as u64 * 10)
        );
        let page = fold_page(&lines[request.first..first_shown]);
        assert_eq!(page.len(), PAGE);
        log.insert_page(&request, page);

        assert_eq!(log.absolute_index(0), first_shown - PAGE);
        assert!(log.len() <= MAX_ITEMS);
        assert!(
            log.is_detached(),
            "the newest page was let go to stay under the cap"
        );
        assert_eq!(
            log.get(0).map(|entry| entry.item.clone()),
            Some(ChatItem::Prompt(
                format!("message {}", first_shown - PAGE).into()
            ))
        );
        assert_eq!(
            log.take_splices()[0],
            Splice {
                range: 0..0,
                count: PAGE
            }
        );

        // While detached, new items are counted but not drawn.
        log.apply_live(&prompts(1000..1001), 10_010);
        assert_eq!(log.total(), 1001);
        assert!(log.len() <= MAX_ITEMS);

        // Scrolling forward again comes back to the newest, live.
        while let Some(request) = log.newer_page() {
            let start = request.first;
            let end = (start + PAGE).min(1001);
            let all = prompts(0..1001);
            log.insert_page(&request, fold_page(&all[start..end]));
        }
        assert!(!log.is_detached());
        assert_eq!(
            log.get(log.len() - 1).map(|entry| entry.item.clone()),
            Some(ChatItem::Prompt("message 1000".into()))
        );
        assert!(log.len() <= MAX_ITEMS);
    }

    #[test]
    fn a_page_for_a_log_that_moved_on_is_dropped() {
        let mut log = ChatLog::default();
        log.apply_live(&prompts(0..1000), 10_000);
        let request = log.older_page().expect("a page to ask for");
        log.reset();
        log.insert_page(&request, fold_page(&prompts(0..PAGE)));
        assert_eq!(log.len(), 0);
    }

    /// Every page, read again from where it is recorded to start, folds into
    /// exactly the items it held: a page that came out one item longer would
    /// shift the index of every item after it.
    #[test]
    fn each_page_read_again_holds_exactly_its_items() {
        let mut lines = prompts(0..PAGE - 1);
        let at = |index: usize| index as u64 * 10;
        // The last item of the first page is a tool group, and the line after
        // it adds a call to that group before a reply: that reply is the
        // first item of the second page, but its line does not start with it.
        lines.push(line(at(PAGE - 1), vec![call("a", ToolKind::Shell)]));
        lines.push(line(
            at(PAGE),
            vec![call("b", ToolKind::Shell), ChatPiece::Text("reply".into())],
        ));
        lines.extend((PAGE + 1..1000).map(|index| {
            line(
                at(index),
                vec![ChatPiece::Prompt(format!("message {index}"))],
            )
        }));
        let mut log = ChatLog::default();
        log.apply_live(&lines, at(1000));
        let all = fold_page(&lines);
        assert_eq!(all.len(), log.total());

        let mut bounds: Vec<(u64, usize)> = log
            .page_starts
            .iter()
            .map(|start| (start.offset, start.index))
            .collect();
        bounds.push((at(1000), log.total()));
        let mut mismatches = Vec::new();
        for pair in bounds.windows(2) {
            let [(start_offset, start_index), (end_offset, end_index)] = pair else {
                continue;
            };
            let from = lines.partition_point(|line| line.offset < *start_offset);
            let to = lines.partition_point(|line| line.offset < *end_offset);
            let page: Vec<ChatItem> = fold_page(&lines[from..to])
                .into_iter()
                .map(|entry| entry.item)
                .collect();
            let held: Vec<ChatItem> = all[*start_index..*end_index]
                .iter()
                .map(|entry| entry.item.clone())
                .collect();
            if page != held {
                mismatches.push(format!(
                    "page at item {start_index}: {} items read back for {} held, first read back {:?}",
                    page.len(),
                    held.len(),
                    page.first()
                ));
            }
        }
        assert!(mismatches.is_empty(), "{mismatches:#?}");
    }

    #[test]
    fn a_group_never_lists_more_than_its_cap() {
        let mut log = ChatLog::default();
        let calls: Vec<ReadLine> = (0..MAX_CALLS_PER_GROUP + 50)
            .map(|index| {
                line(
                    index as u64,
                    vec![call(&index.to_string(), ToolKind::Shell)],
                )
            })
            .collect();
        log.apply_live(&calls, 1_000);
        let Some(ChatItem::Tools(group)) = log.get(0).map(|entry| entry.item.clone()) else {
            panic!("one group");
        };
        assert_eq!(group.calls.len(), MAX_CALLS_PER_GROUP);
        assert_eq!(
            group.summary(),
            format!("Ran {} shell commands", MAX_CALLS_PER_GROUP + 50)
        );
    }
}
