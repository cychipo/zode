//! The chat view's own tests, and the measurements its cost is held to: the
//! memory of a long session, the work per transcript line, and what is parsed
//! for drawing. The numbers are printed; run with `--nocapture` to read them.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use agent_sessions::AgentKind;
use fs::{FakeFs, Fs as _};
use gpui::{TestAppContext, point, size};
use serde_json::json;
use settings::SettingsStore;

use super::*;
use crate::chat_log::MAX_ITEMS;
use crate::transcript_tail::tests::FakeTranscriptFile;
use crate::transcript_tail::{LocalTranscriptFile, read_batch};

/// Counts the bytes this thread holds, so a test can weigh what it built. The
/// GPUI test dispatcher runs background work on the test's own thread, so the
/// reads are counted too.
struct CountingAllocator;

thread_local! {
    static HELD: Cell<isize> = const { Cell::new(0) };
}

fn note_held(change: isize) {
    // `try_with`: the allocator is called while thread-locals are torn down.
    HELD.try_with(|held| held.set(held.get() + change)).ok();
}

fn held_bytes() -> isize {
    HELD.with(Cell::get)
}

// SAFETY: every call is forwarded to `System` unchanged; only a counter of
// this thread's is touched beside it.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: forwarded as given.
        let pointer = unsafe { System.alloc(layout) };
        if !pointer.is_null() {
            note_held(layout.size() as isize);
        }
        pointer
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: forwarded as given.
        unsafe { System.dealloc(pointer, layout) };
        note_held(-(layout.size() as isize));
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: forwarded as given.
        let moved = unsafe { System.realloc(pointer, layout, new_size) };
        if !moved.is_null() {
            note_held(new_size as isize - layout.size() as isize);
        }
        moved
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// A Claude transcript of `exchanges` prompts and replies, each turn running
/// a shell command with a few kilobytes of output, shaped like the CLI's own.
pub(crate) fn long_transcript(exchanges: usize) -> String {
    let reply = "Here is what changed:\n\n- the parser now keeps **partial lines** until \
                 they end\n- a truncated file is read again from the top\n\n```rust\nfn \
                 example() -> usize {\n    42\n}\n```\n\nSee [the docs](https://example.com/docs) \
                 for more. "
        .repeat(3);
    let output = "test widgets::renders ... ok\n".repeat(150);
    let mut lines = String::new();
    for index in 0..exchanges {
        let tool_id = format!("toolu_{index}");
        let entries = [
            json!({"type": "user", "isSidechain": false,
                "message": {"role": "user", "content": format!("Please look at item {index} and fix it")}}),
            json!({"type": "assistant", "isSidechain": false,
                "message": {"model": "claude-opus-4-5", "role": "assistant",
                    "content": [{"type": "tool_use", "id": tool_id, "name": "Bash",
                        "input": {"command": "cargo test -p widgets", "description": "Run the tests"}}],
                    "usage": {"input_tokens": 6, "cache_creation_input_tokens": 1200, "cache_read_input_tokens": 18000}}}),
            json!({"type": "user", "isSidechain": false,
                "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": tool_id, "content": output}]}}),
            json!({"type": "assistant", "isSidechain": false,
                "message": {"model": "claude-opus-4-5", "role": "assistant",
                    "content": [{"type": "text", "text": format!("{reply}({index})")}],
                    "usage": {"input_tokens": 6, "cache_creation_input_tokens": 1300, "cache_read_input_tokens": 19000}}}),
            json!({"type": "system", "subtype": "turn_duration", "durationMs": 56000}),
        ];
        for entry in entries {
            lines.push_str(&entry.to_string());
            lines.push('\n');
        }
    }
    lines
}

/// A Codex rollout of `exchanges` turns, each with the bookkeeping Codex
/// writes around a turn (settings, context, reasoning, token records), a
/// code-mode tool call with a 4.5 KB result and a markdown reply.
pub(crate) fn long_codex_transcript(exchanges: usize) -> String {
    let reply = "Here is what changed:\n\n- the parser keeps **partial lines**\n\n```rust\nfn \
                 example() -> usize {\n    42\n}\n```\n\nSee [the docs](https://example.com). "
        .repeat(3);
    let output = "test widgets::renders ... ok\n".repeat(150);
    let settings = "x".repeat(2800);
    let context = "y".repeat(3700);
    let encrypted = "z".repeat(2200);
    let mut lines = String::new();
    for index in 0..exchanges {
        let call = format!("call_{index}");
        let entries = [
            json!({"type": "event_msg", "payload": {"type": "task_started", "turn_id": "t"}}),
            json!({"type": "turn_context", "payload": {"turn_id": "t", "model": "gpt-test-1", "pad": context}}),
            json!({"type": "event_msg", "payload": {"type": "thread_settings_applied", "pad": settings}}),
            json!({"type": "response_item", "payload": {"type": "message", "role": "user",
                "content": [{"type": "input_text", "text": format!("Please look at item {index} and fix it")}]}}),
            json!({"type": "event_msg", "payload": {"type": "item_completed", "item": {"type": "UserMessage"}}}),
            json!({"type": "response_item", "payload": {"type": "reasoning", "summary": [], "encrypted_content": encrypted}}),
            json!({"type": "response_item", "payload": {"type": "custom_tool_call", "call_id": call, "name": "exec",
                "input": "const r = await tools.exec_command({cmd:\"cargo test -p widgets\"});\ntext(r.output);"}}),
            json!({"type": "response_item", "payload": {"type": "custom_tool_call_output", "call_id": call,
                "output": [{"type": "input_text", "text": "Script completed\nOutput:\n"}, {"type": "input_text", "text": output}]}}),
            json!({"type": "response_item", "payload": {"type": "message", "role": "assistant",
                "content": [{"type": "output_text", "text": format!("{reply}({index})")}]}}),
            json!({"type": "event_msg", "payload": {"type": "item_completed", "item": {"type": "AgentMessage"}}}),
            json!({"type": "event_msg", "payload": {"type": "token_count", "info": {
                "last_token_usage": {"input_tokens": 13316, "total_tokens": 13434}, "model_context_window": 258400}}}),
            json!({"type": "token_usage_record", "payload": {"thread_id": "t", "usage": {"input_tokens": 13316}}}),
            json!({"type": "event_msg", "payload": {"type": "task_complete", "duration_ms": 56000}}),
        ];
        for entry in entries {
            lines.push_str(&entry.to_string());
            lines.push('\n');
        }
    }
    lines
}

/// A Copilot `events.jsonl` of `exchanges` turns: the prompt with the context
/// the CLI wraps it in, a reply carrying the encrypted reasoning, a shell call
/// with a 4.5 KB result and a markdown reply.
pub(crate) fn long_copilot_transcript(exchanges: usize) -> String {
    let reply = "Here is what changed:\n\n- the parser keeps **partial lines**\n\n```rust\nfn \
                 example() -> usize {\n    42\n}\n```\n\nSee [the docs](https://example.com). "
        .repeat(3);
    let output = "test widgets::renders ... ok\n".repeat(150);
    let wrapped = "w".repeat(1000);
    let encrypted = "z".repeat(3000);
    let mut lines = String::new();
    for index in 0..exchanges {
        let call = format!("tc_{index}");
        let entries = [
            json!({"type": "user.message", "data": {"content": format!("Please look at item {index} and fix it"),
                "transformedContent": wrapped}}),
            json!({"type": "assistant.turn_start", "data": {"turnId": "0"}}),
            json!({"type": "assistant.message", "data": {"messageId": "m", "content": "",
                "toolRequests": [{"toolCallId": call, "name": "bash"}], "encryptedContent": encrypted}}),
            json!({"type": "tool.execution_start", "data": {"toolCallId": call, "toolName": "bash",
                "arguments": {"command": "cargo test -p widgets"}}}),
            json!({"type": "tool.execution_complete", "data": {"toolCallId": call, "success": true,
                "result": {"content": output, "detailedContent": output}}}),
            json!({"type": "assistant.usage", "data": {"model": "gpt-test-1", "inputTokens": 13316}}),
            json!({"type": "assistant.message", "data": {"messageId": "m2", "content": format!("{reply}({index})"),
                "toolRequests": [], "encryptedContent": encrypted}}),
            json!({"type": "assistant.turn_end", "data": {"turnId": "0"}}),
        ];
        for entry in entries {
            lines.push_str(&entry.to_string());
            lines.push('\n');
        }
    }
    lines
}

const TRANSCRIPT: &str = "/home/u/.claude/projects/-w/session.jsonl";

fn init(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let store = SettingsStore::test(cx);
        cx.set_global(store);
        theme_settings::init(theme::LoadThemes::JustBase, cx);
        editor::init(cx);
    });
}

fn never_sent() -> SendToAgent {
    Rc::new(|_, _, _| Err("not in this test".into()))
}

/// A thousand messages -- five hundred prompts and five hundred replies, with
/// a shell command and its output in every turn -- drawn in a window, against
/// a tab showing its terminal, which builds none of this at all.
async fn memory_for_a_thousand_messages(
    kind: AgentKind,
    transcript: String,
    cx: &mut TestAppContext,
) {
    init(cx);
    let fs = FakeFs::new(cx.executor());
    fs.create_dir(std::path::Path::new("/home/u/.claude/projects/-w"))
        .await
        .expect("the fake file system takes any directory");
    fs.insert_file(TRANSCRIPT, transcript.clone().into_bytes())
        .await;
    let cx = cx.add_empty_window();
    cx.run_until_parked();

    let before = held_bytes();
    let chat = cx.new_window_entity(|window, cx| {
        AgentChatView::new("Claude Code", never_sent(), window, cx)
    });
    chat.update(cx, |chat, cx| {
        chat.set_source(
            TranscriptSource {
                path: PathBuf::from(TRANSCRIPT),
                fs: fs.clone(),
                file: Arc::new(FakeTranscriptFile(fs.clone())),
                reader: agent_sessions::transcript_reader_for(kind)
                    .expect("the agent has a transcript reader"),
            },
            cx,
        );
        chat.resume(cx);
    });
    cx.run_until_parked();
    for _ in 0..3 {
        cx.draw(point(px(0.), px(0.)), size(px(1000.), px(800.)), |_, _| {
            chat.clone().into_any_element()
        });
        cx.run_until_parked();
    }
    let held = held_bytes() - before;

    let (shown, total, parsed) = chat.read_with(cx, |chat, _| {
        (chat.log().len(), chat.log().total(), chat.markdown_parsed())
    });
    println!(
        "{kind:?} chat view for {total} items ({} transcript bytes): {held} bytes held, {shown} items in memory, {parsed} replies parsed",
        transcript.len()
    );
    assert!(total >= 1000, "{total}");
    assert!(shown <= MAX_ITEMS);
    assert!(parsed > 0, "the replies on screen are drawn as markdown");
    assert!(parsed < 48, "only replies on screen are parsed: {parsed}");
    assert!(
        held < 20 << 20,
        "the chat view must stay within 20 MB of the terminal alone: {held} bytes"
    );
}

#[gpui::test]
async fn perf_memory_for_a_thousand_messages(cx: &mut TestAppContext) {
    memory_for_a_thousand_messages(AgentKind::Claude, long_transcript(500), cx).await;
}

#[gpui::test]
async fn perf_memory_for_a_thousand_codex_messages(cx: &mut TestAppContext) {
    memory_for_a_thousand_messages(AgentKind::Codex, long_codex_transcript(500), cx).await;
}

#[gpui::test]
async fn perf_memory_for_a_thousand_copilot_messages(cx: &mut TestAppContext) {
    memory_for_a_thousand_messages(AgentKind::Copilot, long_copilot_transcript(500), cx).await;
}

/// What one line costs from the file to the item list: the read, the parse,
/// and the fold. Measured in whatever profile the tests are built in, so a
/// debug build's number is an upper bound.
fn measure_tail_cost(kind: AgentKind, transcript: String, one_more: serde_json::Value) {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let path = directory.path().join("session.jsonl");
    std::fs::write(&path, &transcript).expect("the transcript is written");
    let line_count = transcript.lines().count();
    let reader =
        agent_sessions::transcript_reader_for(kind).expect("the agent has a transcript reader");

    let started = Instant::now();
    let mut cursor = TailCursor::default();
    let mut log = crate::chat_log::ChatLog::default();
    let mut read = 0;
    loop {
        let batch = read_batch(&LocalTranscriptFile, &path, cursor, &*reader)
            .expect("the transcript is readable");
        read += batch.lines.len();
        log.apply_live(&batch.lines, batch.cursor.offset());
        cursor = batch.cursor;
        if !batch.more {
            break;
        }
    }
    let elapsed = started.elapsed();
    let per_line = elapsed / line_count as u32;
    println!(
        "{kind:?} tail + parse + fold: {line_count} lines, {} bytes in {elapsed:?}, {per_line:?} per line",
        transcript.len()
    );
    assert_eq!(read, line_count);
    assert!(
        per_line < Duration::from_micros(500),
        "{kind:?}: {per_line:?} per line is over the budget"
    );

    // One line appended to a long transcript reads only that line.
    let mut appended = transcript;
    appended.push_str(&one_more.to_string());
    appended.push('\n');
    std::fs::write(&path, &appended).expect("the transcript is appended to");
    let started = Instant::now();
    let batch = read_batch(&LocalTranscriptFile, &path, cursor, &*reader)
        .expect("the transcript is readable");
    log.apply_live(&batch.lines, batch.cursor.offset());
    let one_line = started.elapsed();
    println!(
        "{kind:?} one appended line on a {} byte transcript: {one_line:?}",
        appended.len()
    );
    assert_eq!(batch.lines.len(), 1);
    assert!(
        one_line < Duration::from_millis(20),
        "{kind:?}: {one_line:?} for one appended line is over the budget"
    );
}

#[gpui::test]
async fn perf_cost_per_appended_line(_cx: &mut TestAppContext) {
    measure_tail_cost(
        AgentKind::Claude,
        long_transcript(500),
        json!({"type": "user", "message": {"role": "user", "content": "one more"}}),
    );
}

#[gpui::test]
async fn perf_cost_per_appended_codex_line(_cx: &mut TestAppContext) {
    measure_tail_cost(
        AgentKind::Codex,
        long_codex_transcript(500),
        json!({"type": "response_item", "payload": {"type": "message", "role": "user",
            "content": [{"type": "input_text", "text": "one more"}]}}),
    );
}

#[gpui::test]
async fn perf_cost_per_appended_copilot_line(_cx: &mut TestAppContext) {
    measure_tail_cost(
        AgentKind::Copilot,
        long_copilot_transcript(500),
        json!({"type": "user.message", "data": {"content": "one more"}}),
    );
}

#[gpui::test]
async fn a_message_is_sent_once_and_the_box_cleared(cx: &mut TestAppContext) {
    init(cx);
    let sent = Rc::new(std::cell::RefCell::new(Vec::new()));
    let send: SendToAgent = Rc::new({
        let sent = sent.clone();
        move |text, _, _| {
            sent.borrow_mut().push(text.to_string());
            Ok(())
        }
    });
    let cx = cx.add_empty_window();
    let chat =
        cx.new_window_entity(|window, cx| AgentChatView::new("Claude Code", send, window, cx));
    chat.update_in(cx, |chat, window, cx| {
        chat.submit(window, cx);
        chat.input()
            .update(cx, |input, cx| input.set_text("  ", window, cx));
        chat.submit(window, cx);
        chat.input()
            .update(cx, |input, cx| input.set_text("fix it", window, cx));
        chat.submit(window, cx);
    });
    assert_eq!(*sent.borrow(), ["fix it"], "blank messages are not sent");
    chat.read_with(cx, |chat, cx| {
        assert_eq!(chat.input().read(cx).text(cx), "");
        assert!(chat.note().is_none());
    });
}

#[gpui::test]
async fn a_message_that_was_not_sent_stays_in_the_box(cx: &mut TestAppContext) {
    init(cx);
    let send: SendToAgent = Rc::new(|_, _, _| Err("Not sent: one line at a time".into()));
    let cx = cx.add_empty_window();
    let chat =
        cx.new_window_entity(|window, cx| AgentChatView::new("Claude Code", send, window, cx));
    chat.update_in(cx, |chat, window, cx| {
        chat.input()
            .update(cx, |input, cx| input.set_text("one\ntwo", window, cx));
        chat.submit(window, cx);
    });
    chat.read_with(cx, |chat, cx| {
        assert_eq!(chat.input().read(cx).text(cx), "one\ntwo");
        assert_eq!(
            chat.note().map(|note| note.to_string()),
            Some("Not sent: one line at a time".to_string())
        );
    });
}
