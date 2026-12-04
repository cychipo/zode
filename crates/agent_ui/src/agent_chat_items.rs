//! How each item of an agent's chat view is drawn, and the markdown kept for
//! the replies on screen.

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use gpui::{AnyElement, Entity, SharedString};
use markdown::{
    DataImages, Markdown, MarkdownElement, MarkdownFont, MarkdownOptions, MarkdownStyle,
};
use ui::{Disclosure, prelude::*};

use crate::agent_chat_view::AgentChatView;
use crate::chat_log::{ChatItem, ToolGroup, ToolOutcome};

/// How many replies keep their parsed markdown. Only replies on screen are
/// parsed at all; this is how many survive scrolling past them.
const MARKDOWN_KEPT: usize = 48;

/// Parsed markdown for the replies drawn recently, by item index, with the
/// text each was parsed from.
#[derive(Default)]
pub(crate) struct MarkdownCache {
    entries: HashMap<usize, (SharedString, Entity<Markdown>)>,
    order: VecDeque<usize>,
}

impl MarkdownCache {
    pub(crate) fn get_or_parse(
        &mut self,
        index: usize,
        source: &SharedString,
        cx: &mut App,
    ) -> Entity<Markdown> {
        // The text is compared as well as the index: a transcript rewritten in
        // place can put another reply at an index already parsed.
        if let Some((parsed, markdown)) = self.entries.get(&index)
            && Self::same_text(parsed, source)
        {
            return markdown.clone();
        }
        let markdown = cx.new(|cx| {
            Markdown::new_with_options(
                source.clone(),
                None,
                None,
                // Written by a model from text anyone could have put in front
                // of it: no HTML, and no image is fetched or decoded. Links are
                // drawn and open only when clicked.
                MarkdownOptions {
                    data_images: DataImages::Off,
                    ..MarkdownOptions::default()
                },
                cx,
            )
        });
        if self
            .entries
            .insert(index, (source.clone(), markdown.clone()))
            .is_some()
        {
            return markdown;
        }
        self.order.push_back(index);
        while self.order.len() > MARKDOWN_KEPT {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            }
        }
        markdown
    }

    /// Both sides are usually clones of one `Arc<str>`, so the pointer settles
    /// it without reading every byte of a long reply each frame.
    fn same_text(parsed: &SharedString, source: &SharedString) -> bool {
        (parsed.as_ptr() == source.as_ptr() && parsed.len() == source.len()) || parsed == source
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

/// Whether a link in a reply may be opened when clicked. A reply is written by
/// a model from text anyone could have put in front of it, and a link's text
/// hides where it goes, so only web pages and mail are opened: never a local
/// file, a script, or another application's URL handler.
pub(crate) fn opens_from_chat(url: &str) -> bool {
    let Some((scheme, _)) = url.split_once(':') else {
        return false;
    };
    ["http", "https", "mailto"]
        .iter()
        .any(|allowed| scheme.eq_ignore_ascii_case(allowed))
}

/// "56s", "1m 27s", "1h 4m".
pub(crate) fn format_duration(duration: Duration) -> String {
    let seconds = duration.as_secs();
    match (seconds / 3600, seconds % 3600 / 60, seconds % 60) {
        (0, 0, seconds) => format!("{seconds}s"),
        (0, minutes, seconds) => format!("{minutes}m {seconds}s"),
        (hours, minutes, _) => format!("{hours}h {minutes}m"),
    }
}

/// "19.2k", "1.1M": a token count short enough for a status line.
pub(crate) fn format_tokens(tokens: u64) -> String {
    match tokens {
        0..1_000 => tokens.to_string(),
        1_000..1_000_000 => format!("{:.1}k", tokens as f64 / 1_000.),
        _ => format!("{:.1}M", tokens as f64 / 1_000_000.),
    }
}

pub(crate) fn render_item(
    item: &ChatItem,
    index: usize,
    markdown: Option<Entity<Markdown>>,
    window: &mut Window,
    cx: &mut Context<AgentChatView>,
) -> AnyElement {
    let colors = cx.theme().colors();
    let muted = colors.text_muted;
    let body = match item {
        ChatItem::Prompt(text) => h_flex()
            .items_start()
            .gap_2()
            .px_3()
            .py_2()
            .rounded_lg()
            .bg(colors.element_background)
            .border_1()
            .border_color(colors.border)
            .text_color(colors.text)
            .child("›")
            .child(div().flex_1().min_w_0().child(text.clone()))
            .into_any_element(),
        ChatItem::Reply(_) => {
            let success = cx.theme().status().success;
            let mut style = MarkdownStyle::themed(MarkdownFont::Editor, window, cx);
            style.base_text_style.color = colors.text;
            h_flex()
                .items_start()
                .gap_2()
                .child(div().text_color(success).child("●"))
                .child(div().flex_1().min_w_0().children(markdown.map(|markdown| {
                    MarkdownElement::new(markdown, style).on_url_click(|url, _window, cx| {
                        if opens_from_chat(&url) {
                            cx.open_url(&url);
                        }
                    })
                })))
                .into_any_element()
        }
        ChatItem::Tools(group) => render_tools(group, index, cx),
        ChatItem::Duration(duration) => div()
            .text_color(muted)
            .child(format!("✻ Worked for {}", format_duration(*duration)))
            .into_any_element(),
        ChatItem::Recap(text) => div()
            .text_color(muted)
            .italic()
            .child(format!("※ recap: {text}"))
            .into_any_element(),
        ChatItem::Interrupted => div()
            .text_color(muted)
            .child("Interrupted")
            .into_any_element(),
        ChatItem::Compacted => div()
            .text_color(muted)
            .child("Conversation compacted")
            .into_any_element(),
    };
    div().pb_2().child(body).into_any_element()
}

fn render_tools(group: &ToolGroup, index: usize, cx: &mut Context<AgentChatView>) -> AnyElement {
    let colors = cx.theme().colors();
    let status = cx.theme().status();
    let (success, error, muted) = (status.success, status.error, colors.text_muted);
    v_flex()
        .gap_1()
        .child(
            h_flex()
                .id(("agent-chat-tools", index))
                .gap_1()
                .cursor_pointer()
                .text_color(muted)
                .child(Disclosure::new(
                    ("agent-chat-tools-disclosure", index),
                    group.expanded,
                ))
                .child(group.summary())
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_group(index, cx))),
        )
        .when(group.expanded, |this| {
            this.children(group.calls.iter().map(|call| {
                let (mark, color) = match call.outcome {
                    ToolOutcome::Succeeded => ("✓", success),
                    ToolOutcome::Failed => ("✗", error),
                    ToolOutcome::Pending => ("·", muted),
                };
                h_flex()
                    .pl_5()
                    .gap_2()
                    .text_color(muted)
                    .child(div().text_color(color).child(mark))
                    .child(div().min_w_0().truncate().child(call.label.clone()))
            }))
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_read_the_way_the_cli_writes_them() {
        assert_eq!(format_duration(Duration::from_secs(56)), "56s");
        assert_eq!(format_duration(Duration::from_secs(87)), "1m 27s");
        assert_eq!(format_duration(Duration::from_secs(3840)), "1h 4m");
    }

    #[test]
    fn only_web_and_mail_links_open_from_a_reply() {
        for url in [
            "https://example.com/issues/1",
            "http://example.com",
            "HTTPS://EXAMPLE.COM",
            "mailto:someone@example.com",
            "MailTo:someone@example.com",
        ] {
            assert!(opens_from_chat(url), "{url}");
        }
        for url in [
            "file:///Volumes/x/evil.app",
            "vscode://file/etc/passwd",
            "javascript:alert(1)",
            "x-custom:run",
            "zed://settings",
            "example.com/no-scheme",
            "/etc/passwd",
            ":nothing-before",
            "",
            " https://leading-space.example.com",
        ] {
            assert!(!opens_from_chat(url), "{url}");
        }
    }

    /// The cache is keyed by an item's index; an index that now holds another
    /// reply must never draw the text it held before.
    #[gpui::test]
    fn a_cached_reply_is_parsed_again_when_its_text_differs(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let mut cache = MarkdownCache::default();
            let first = cache.get_or_parse(5, &"first reply".into(), cx);
            let again = cache.get_or_parse(5, &"first reply".into(), cx);
            assert_eq!(
                first.entity_id(),
                again.entity_id(),
                "the same text is kept"
            );
            let other = cache.get_or_parse(5, &"another reply".into(), cx);
            assert_eq!(other.read(cx).source(), "another reply");
            assert_eq!(cache.len(), 1);
        });
    }

    #[test]
    fn token_counts_are_short() {
        assert_eq!(format_tokens(950), "950");
        assert_eq!(format_tokens(19_206), "19.2k");
        assert_eq!(format_tokens(1_100_000), "1.1M");
    }
}
