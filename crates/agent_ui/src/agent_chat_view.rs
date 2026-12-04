//! An agent's session drawn as a chat, from the transcript its CLI writes.
//!
//! The CLI keeps running in its terminal the whole time; this view reads what
//! it records and sends what the user types into the same terminal. It never
//! talks to the agent any other way.

use std::rc::Rc;

use editor::Editor;
use gpui::{Entity, FocusHandle, Focusable, ListAlignment, ListState, SharedString, Task, list};
use ui::prelude::*;
use util::ResultExt as _;

use crate::agent_chat_items::{MarkdownCache, format_tokens, render_item};
use crate::chat_log::{ChatItem, ChatLog, PageRequest, fold_page};
use crate::transcript_tail::{
    ReadBatch, SkipCounter, TailCursor, TailSink, TranscriptSource, follow, read_range,
};

/// Hands what the user typed to the agent's terminal. `Err` carries why it
/// was not sent, and the text stays in the box.
pub(crate) type SendToAgent = Rc<dyn Fn(&str, &mut Window, &mut App) -> Result<(), SharedString>>;

pub(crate) struct AgentChatView {
    log: ChatLog,
    cursor: TailCursor,
    skips: SkipCounter,
    source: Option<TranscriptSource>,
    list_state: ListState,
    markdown: MarkdownCache,
    input: Entity<Editor>,
    /// Why the last message was not sent.
    note: Option<SharedString>,
    /// The session has written no transcript yet.
    transcript_missing: bool,
    send: SendToAgent,
    /// Whether the tab wants the transcript followed. It may have no source
    /// yet, while the transcript is still being looked for.
    active: bool,
    /// Following the transcript. `None` while the tab shows its terminal,
    /// which is what makes this view cost nothing then.
    following: Option<Task<()>>,
    paging: Option<Task<()>>,
}

impl AgentChatView {
    pub(crate) fn new(
        agent_name: &str,
        send: SendToAgent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            let mut editor = Editor::auto_height(1, 8, window, cx);
            editor.set_placeholder_text(&format!("Message {agent_name}"), window, cx);
            editor
        });
        let list_state = ListState::new(0, ListAlignment::Bottom, px(800.));
        list_state.set_follow_mode(gpui::FollowMode::Tail);
        list_state.set_scroll_handler(cx.listener(|this, event: &gpui::ListScrollEvent, _, cx| {
            this.on_scroll(event.visible_range.clone(), cx);
        }));
        Self {
            log: ChatLog::default(),
            cursor: TailCursor::default(),
            skips: SkipCounter::default(),
            source: None,
            list_state,
            markdown: MarkdownCache::default(),
            input,
            note: None,
            transcript_missing: false,
            send,
            active: false,
            following: None,
            paging: None,
        }
    }

    /// Points the view at a session's transcript. A different file than before
    /// is a different conversation, so what was shown is dropped.
    pub(crate) fn set_source(&mut self, source: TranscriptSource, cx: &mut Context<Self>) {
        if self
            .source
            .as_ref()
            .is_some_and(|current| current.path == source.path)
        {
            return;
        }
        self.following = None;
        self.paging = None;
        self.log.reset();
        self.apply_splices();
        self.markdown.clear();
        self.cursor = TailCursor::default();
        self.transcript_missing = false;
        self.source = Some(source);
        if self.active {
            self.resume(cx);
        }
        cx.notify();
    }

    /// Starts following the transcript, from where it was left.
    pub(crate) fn resume(&mut self, cx: &mut Context<Self>) {
        self.active = true;
        if self.following.is_some() {
            return;
        }
        if let Some(source) = self.source.clone() {
            self.following = Some(follow(source, cx));
        }
    }

    /// Stops following: no watch and no read until [`Self::resume`].
    pub(crate) fn pause(&mut self) {
        self.active = false;
        self.following = None;
        self.paging = None;
    }

    pub(crate) fn has_source(&self) -> bool {
        self.source.is_some()
    }

    #[cfg(test)]
    pub(crate) fn is_following(&self) -> bool {
        self.following.is_some()
    }

    pub(crate) fn input_focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.focus_handle(cx)
    }

    #[cfg(test)]
    pub(crate) fn input(&self) -> &Entity<Editor> {
        &self.input
    }

    #[cfg(test)]
    pub(crate) fn log(&self) -> &ChatLog {
        &self.log
    }

    #[cfg(test)]
    pub(crate) fn markdown_parsed(&self) -> usize {
        self.markdown.len()
    }

    #[cfg(test)]
    pub(crate) fn note(&self) -> Option<&SharedString> {
        self.note.as_ref()
    }

    /// Sends the message in the box, exactly as typed.
    pub(crate) fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).text(cx);
        if text.trim().is_empty() {
            return;
        }
        match (self.send)(&text, window, cx) {
            Ok(()) => {
                self.note = None;
                self.input.update(cx, |input, cx| input.clear(window, cx));
                self.list_state.set_follow_mode(gpui::FollowMode::Tail);
            }
            Err(note) => self.note = Some(note),
        }
        cx.notify();
    }

    pub(crate) fn toggle_group(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(entry) = self.log.get_mut(index)
            && let ChatItem::Tools(group) = &mut entry.item
        {
            group.expanded = !group.expanded;
            self.list_state.splice(index..index + 1, 1);
            cx.notify();
        }
    }

    fn apply_splices(&mut self) {
        for splice in self.log.take_splices() {
            self.list_state.splice(splice.range, splice.count);
        }
    }

    /// Reads back a page that was let go when the user scrolls to the edge of
    /// what is held.
    fn on_scroll(&mut self, visible: std::ops::Range<usize>, cx: &mut Context<Self>) {
        if self.paging.is_some() {
            return;
        }
        let request = if visible.start == 0 {
            self.log.older_page()
        } else if visible.end >= self.log.len() {
            self.log.newer_page()
        } else {
            None
        };
        if let Some(request) = request {
            self.load_page(request, cx);
        }
    }

    fn load_page(&mut self, request: PageRequest, cx: &mut Context<Self>) {
        let Some(source) = self.source.clone() else {
            return;
        };
        self.paging = Some(cx.spawn(async move |this, cx| {
            let range = request.range.clone();
            let page = cx
                .background_spawn(async move {
                    read_range(&*source.file, &source.path, range, &*source.reader)
                        .map(|lines| fold_page(&lines))
                })
                .await;
            this.update(cx, |this, cx| {
                this.paging = None;
                if let Some(page) = page.log_err() {
                    this.log.insert_page(&request, page);
                    this.apply_splices();
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn render_status(&self, cx: &App) -> Option<impl IntoElement> {
        let usage = self.log.usage()?;
        let colors = cx.theme().colors();
        let model = usage.model.clone();
        let tokens = usage.context_tokens;
        if model.is_none() && tokens.is_none() {
            return None;
        }
        Some(
            h_flex()
                .gap_3()
                .mt_2()
                .text_color(colors.text_muted)
                .children(model.map(|model| div().text_color(colors.text).child(model)))
                .children(
                    tokens.map(|tokens| format!("{} tokens in context", format_tokens(tokens))),
                ),
        )
    }
}

impl TailSink for AgentChatView {
    fn cursor(&self) -> TailCursor {
        self.cursor.clone()
    }

    fn apply(&mut self, batch: ReadBatch, cx: &mut Context<Self>) {
        if batch.restarted {
            self.log.reset();
            self.markdown.clear();
        }
        for line in &batch.lines {
            if let agent_sessions::LineRead::Skipped { kind } = &line.read {
                self.skips.note(kind.label());
            }
        }
        for _ in 0..batch.oversized {
            self.skips.note("oversized");
        }
        self.transcript_missing = batch.missing;
        self.log.apply_live(&batch.lines, batch.cursor.offset());
        self.cursor = batch.cursor;
        self.apply_splices();
        cx.notify();
    }
}

impl Render for AgentChatView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors();
        let items = list(
            self.list_state.clone(),
            cx.processor(|this, index: usize, window, cx| {
                let Some(entry) = this.log.get(index) else {
                    return div().into_any_element();
                };
                let item = entry.item.clone();
                let absolute = this.log.absolute_index(index);
                let markdown = match &item {
                    ChatItem::Reply(source) => {
                        Some(this.markdown.get_or_parse(absolute, source, cx))
                    }
                    _ => None,
                };
                render_item(&item, index, markdown, window, cx)
            }),
        )
        .size_full();

        v_flex()
            .id("agent-chat-view")
            .debug_selector(|| "agent-chat-view".into())
            .size_full()
            .bg(colors.editor_background)
            .font_buffer(cx)
            .text_size(rems_from_px(12.))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px_7()
                    .pt_3p5()
                    .when(self.log.len() == 0 && self.transcript_missing, |this| {
                        this.text_color(colors.text_muted).child(
                            "Nothing yet. The conversation shows here once the agent writes it.",
                        )
                    })
                    .child(items),
            )
            .child(
                v_flex()
                    .flex_none()
                    .px_7()
                    .pt_3()
                    .pb_3p5()
                    .child(
                        h_flex()
                            .min_h(px(38.))
                            .px_3p5()
                            .py_2()
                            .gap_2p5()
                            .items_start()
                            .rounded_lg()
                            .bg(colors.panel_background)
                            .border_1()
                            .border_color(colors.border)
                            .on_action(cx.listener(|this, _: &menu::Confirm, window, cx| {
                                this.submit(window, cx);
                            }))
                            .child(div().text_color(colors.text).child("›"))
                            .child(div().flex_1().min_w_0().child(self.input.clone())),
                    )
                    .children(
                        self.note
                            .clone()
                            .map(|note| div().mt_1().text_color(colors.text_muted).child(note)),
                    )
                    .children(self.render_status(cx)),
            )
    }
}

#[cfg(test)]
#[path = "agent_chat_view_tests.rs"]
pub(crate) mod tests;
