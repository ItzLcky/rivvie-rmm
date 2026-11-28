//! Ticket Markdown for email (docs/design/ticketing-revamp.md, T1).
//!
//! Event bodies are stored as written. A Markdown one (`data.format = "md"`: CommonMark with
//! tables and strikethrough) is turned into HTML here for the HTML part of outbound mail, and
//! inbound HTML-only mail is turned back into Markdown-ish text. Nothing a client wrote is ever
//! passed through as HTML:
//!
//! - raw HTML inside Markdown is shown as text, not rendered;
//! - links keep only `http`, `https`, `mailto` and `tel`;
//! - images only load from `cid:` parts of the same message: a Markdown image of one of the
//!   ticket's own attachments (`/api/tickets/<ticket>/attachments/<id>`) becomes `cid:att-<id>`
//!   and is attached inline; anything else is reduced to its alt text;
//! - whatever comes out goes through `ammonia` with an allowlist of tags, attributes and schemes.

use std::borrow::Cow;
use std::collections::HashSet;

use pulldown_cmark::{CowStr, Event, Options, Parser, Tag, TagEnd};
use uuid::Uuid;

/// Characters with a meaning in Markdown, escaped in values put into a template.
const MD_SPECIAL: &[char] = &['\\', '`', '*', '_', '{', '}', '[', ']', '<', '>', '(', ')', '#', '+', '-', '.', '!', '|', '~', '&', ':', '"', '\'', '='];

/// A value for a Markdown template: every punctuation character backslash-escaped (which also
/// works inside a link destination, so a URL variable can be a link target) and line breaks
/// folded, so a contact's name can't add a link, an image or a heading.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '\r' | '\n' => out.push(' '),
            c if c.is_control() => {}
            c if MD_SPECIAL.contains(&c) => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out
}

fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS
}

/// `/api/tickets/<ticket>/attachments/<id>` (with any query), for this ticket: the attachment id.
pub fn own_attachment(url: &str, ticket: Uuid) -> Option<Uuid> {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let rest = path.strip_prefix("/api/tickets/")?;
    let (t, rest) = rest.split_once('/')?;
    let id = rest.strip_prefix("attachments/")?;
    (Uuid::parse_str(t).ok()? == ticket).then_some(())?;
    Uuid::parse_str(id).ok()
}

fn safe_link(url: &str) -> bool {
    let u = url.trim().to_ascii_lowercase();
    u.starts_with("http://") || u.starts_with("https://") || u.starts_with("mailto:") || u.starts_with("tel:")
}

/// Rendered HTML and the ticket attachments it shows inline (as `cid:att-<id>`).
pub struct Html {
    pub html: String,
    pub inline: Vec<Uuid>,
}

/// Markdown → sanitised HTML for an email. `ticket` decides which attachment images may be
/// shown; `base` (the public URL) makes `/tickets/…` links absolute.
pub fn to_html(md: &str, ticket: Option<Uuid>, base: &str) -> Html {
    let mut inline: Vec<Uuid> = vec![];
    // Inside an image we drop: its alt text is emitted as plain text.
    let mut dropping = 0usize;
    let events = Parser::new_ext(md, options()).filter_map(|ev| match ev {
        // Raw HTML from the author is text.
        Event::Html(h) | Event::InlineHtml(h) => Some(Event::Text(h)),
        // A line break in the composer is a line break in the mail.
        Event::SoftBreak => Some(Event::HardBreak),
        Event::Start(Tag::Image { link_type, dest_url, title, id }) => {
            let cid = if dest_url.starts_with("cid:") {
                Some(dest_url.to_string())
            } else {
                ticket.and_then(|t| own_attachment(&dest_url, t)).map(|a| {
                    if !inline.contains(&a) {
                        inline.push(a);
                    }
                    format!("cid:att-{a}")
                })
            };
            match cid {
                Some(c) if dropping == 0 => Some(Event::Start(Tag::Image { link_type, dest_url: CowStr::from(c), title, id })),
                _ => {
                    dropping += 1;
                    None
                }
            }
        }
        Event::End(TagEnd::Image) if dropping > 0 => {
            dropping -= 1;
            None
        }
        Event::Start(Tag::Link { link_type, dest_url, title, id }) => {
            let dest = if dest_url.starts_with('/') && !dest_url.starts_with("//") {
                CowStr::from(format!("{}{}", base.trim_end_matches('/'), dest_url))
            } else {
                dest_url
            };
            Some(Event::Start(Tag::Link { link_type, dest_url: dest, title, id }))
        }
        other => Some(other),
    });
    let mut raw = String::with_capacity(md.len() * 2);
    pulldown_cmark::html::push_html(&mut raw, events);
    Html { html: sanitize(&raw), inline }
}

/// Plain text (an event written before Markdown, or inbound mail) as HTML: escaped, line breaks kept.
pub fn text_to_html(text: &str) -> String {
    let esc = ammonia::clean_text(text.trim_end());
    format!("<p style=\"white-space:pre-wrap\">{}</p>", esc.replace("&#10;", "<br>").replace('\n', "<br>"))
}

/// The allowlist every generated HTML fragment passes.
pub fn sanitize(html: &str) -> String {
    let tags: HashSet<&str> = [
        "a", "b", "blockquote", "br", "code", "del", "em", "h1", "h2", "h3", "h4", "h5", "h6", "hr", "i", "img", "input", "li", "ol", "p",
        "pre", "s", "strong", "table", "tbody", "td", "th", "thead", "tr", "ul", "span", "div",
    ]
    .into_iter()
    .collect();
    let schemes: HashSet<&str> = ["http", "https", "mailto", "tel", "cid"].into_iter().collect();
    let mut b = ammonia::Builder::default();
    b.tags(tags)
        .url_schemes(schemes)
        .url_relative(ammonia::UrlRelative::Deny)
        .link_rel(Some("noopener noreferrer"))
        .generic_attributes(HashSet::new())
        .tag_attributes(
            [
                ("a", ["href", "title"].into_iter().collect::<HashSet<_>>()),
                ("img", ["src", "alt", "title", "width", "height"].into_iter().collect()),
                ("input", ["type", "checked", "disabled"].into_iter().collect()),
                ("th", ["align"].into_iter().collect()),
                ("td", ["align"].into_iter().collect()),
                ("ol", ["start"].into_iter().collect()),
                ("p", ["style"].into_iter().collect()),
            ]
            .into_iter()
            .collect(),
        )
        .attribute_filter(|el, attr, value| match (el, attr) {
            // Images only from parts of the same message.
            ("img", "src") => value.starts_with("cid:").then_some(Cow::Borrowed(value)),
            ("a", "href") => safe_link(value).then_some(Cow::Borrowed(value)),
            ("input", "type") => (value == "checkbox").then_some(Cow::Borrowed(value)),
            // The one style we write ourselves.
            ("p", "style") => (value == "white-space:pre-wrap").then_some(Cow::Borrowed(value)),
            _ => Some(Cow::Borrowed(value)),
        });
    b.clean(html).to_string()
}

/// Markdown → readable plain text for the text part of an email: links as "text (url)",
/// list bullets, quotes with `>`, table cells with `|`, images as "[image: alt]".
pub fn to_text(md: &str) -> String {
    html_to_text(&to_html(md, None, "").html, false)
}

// ---------------------------------------------------------------------------
// HTML → text
// ---------------------------------------------------------------------------

/// Converts mail HTML to text, keeping structure: paragraphs, line breaks, lists, links, quotes,
/// tables and preformatted text. With `markdown`, the result is Markdown (text escaped, `**`,
/// `_`, `[text](url)`, `![alt](cid:…)`), as stored for inbound HTML-only mail; without, plain
/// text for the text part of our own mail. Never fails; anything it doesn't know is text.
pub fn html_to_text(html: &str, markdown: bool) -> String {
    let mut w = TextWriter { markdown, ..Default::default() };
    let bytes = html.as_bytes();
    let mut i = 0;
    let mut text_start = 0;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        w.text(&html[text_start..i]);
        if html[i..].starts_with("<!--") {
            i = html[i..].find("-->").map(|e| i + e + 3).unwrap_or(bytes.len());
            text_start = i;
            continue;
        }
        let Some(end) = tag_end(html, i) else {
            // A lone '<': text.
            w.text("<");
            i += 1;
            text_start = i;
            continue;
        };
        let tag = &html[i + 1..end];
        i = end + 1;
        text_start = i;
        let closing = tag.starts_with('/');
        let name: String = tag.trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
        if name.is_empty() {
            continue;
        }
        // Content never shown.
        if !closing && matches!(name.as_str(), "script" | "style" | "head" | "title" | "template") {
            let close = format!("</{name}");
            let lower = html[i..].to_ascii_lowercase();
            i = lower.find(&close).map(|e| i + e).unwrap_or(bytes.len());
            i = html[i..].find('>').map(|e| i + e + 1).unwrap_or(bytes.len());
            text_start = i;
            continue;
        }
        w.tag(&name, closing, tag);
    }
    w.text(&html[text_start..]);
    w.finish()
}

/// The `>` that ends the tag starting at `start`, skipping quoted attribute values.
fn tag_end(html: &str, start: usize) -> Option<usize> {
    let b = html.as_bytes();
    let next = *b.get(start + 1)?;
    if !(next.is_ascii_alphabetic() || next == b'/' || next == b'!') {
        return None;
    }
    let mut quote: Option<u8> = None;
    for (j, &c) in b.iter().enumerate().skip(start + 1) {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == b'"' || c == b'\'' => quote = Some(c),
            None if c == b'>' => return Some(j),
            None => {}
        }
    }
    None
}

/// An attribute's value from the inside of a tag (`a href="x"`), entities decoded.
fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(p) = lower[from..].find(name) {
        let at = from + p;
        from = at + name.len();
        let before_ok = at == 0 || lower.as_bytes()[at - 1].is_ascii_whitespace();
        let rest = lower[from..].trim_start();
        if !before_ok || !rest.starts_with('=') {
            continue;
        }
        let vstart = tag.len() - rest.len() + 1;
        let v = tag[vstart..].trim_start();
        let value = match v.chars().next() {
            Some(q @ ('"' | '\'')) => v[1..].split(q).next().unwrap_or_default(),
            _ => v.split(|c: char| c.is_whitespace() || c == '>').next().unwrap_or_default(),
        };
        return Some(decode_entities(value));
    }
    None
}

fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        rest = &rest[p..];
        let end = rest[1..].find(';').map(|e| e + 1).filter(|e| *e <= 10);
        let Some(end) = end else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..end];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            "ndash" => Some('–'),
            "mdash" => Some('—'),
            "hellip" => Some('…'),
            "rsquo" => Some('’'),
            "lsquo" => Some('‘'),
            "rdquo" => Some('”'),
            "ldquo" => Some('“'),
            "copy" => Some('©'),
            "bull" => Some('•'),
            e if e.starts_with("#x") || e.starts_with("#X") => u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32),
            e if e.starts_with('#') => e[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[derive(Default)]
struct TextWriter {
    markdown: bool,
    out: String,
    /// Line breaks owed before the next text (2 = a paragraph break).
    pending_break: usize,
    quote: usize,
    pre: usize,
    /// Open lists: Some(next number) for an ordered one.
    lists: Vec<Option<u32>>,
    /// An open link's href and where its text starts in `out`.
    links: Vec<(Option<String>, usize)>,
    /// Table rows so far in the open table, and cells in the open row.
    table_rows: Vec<usize>,
    cells: usize,
}

impl TextWriter {
    fn brk(&mut self, n: usize) {
        if !self.out.is_empty() {
            self.pending_break = self.pending_break.max(n);
        }
    }

    fn flush_break(&mut self) {
        if self.pending_break == 0 {
            return;
        }
        while self.out.ends_with(' ') {
            self.out.pop();
        }
        for _ in 0..self.pending_break {
            self.out.push('\n');
            for _ in 0..self.quote {
                self.out.push_str("> ");
            }
        }
        self.pending_break = 0;
    }

    fn push(&mut self, s: &str) {
        self.flush_break();
        self.out.push_str(s);
    }

    fn text(&mut self, raw: &str) {
        if raw.is_empty() {
            return;
        }
        let decoded = decode_entities(raw);
        if self.pre > 0 {
            for (n, line) in decoded.split('\n').enumerate() {
                if n > 0 {
                    self.pending_break = 1;
                }
                if !line.is_empty() {
                    self.push(line);
                }
            }
            return;
        }
        let collapsed: String = {
            let mut s = String::with_capacity(decoded.len());
            let mut space = false;
            for c in decoded.chars() {
                if c.is_whitespace() {
                    space = true;
                } else {
                    if space {
                        s.push(' ');
                    }
                    space = false;
                    s.push(c);
                }
            }
            if space {
                s.push(' ');
            }
            s
        };
        let at_line_start = self.out.is_empty() || self.out.ends_with('\n') || self.out.ends_with("> ") || self.pending_break > 0;
        let t = if at_line_start { collapsed.trim_start() } else { &collapsed[..] };
        if t.is_empty() {
            return;
        }
        let t = if self.markdown { escape_text(t) } else { t.to_string() };
        self.push(&t);
    }

    fn tag(&mut self, name: &str, closing: bool, raw: &str) {
        match (name, closing) {
            ("br", _) => {
                self.flush_break();
                self.pending_break = 1;
            }
            ("p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6", true) => self.brk(2),
            ("table", true) => {
                self.table_rows.pop();
                self.brk(2);
            }
            ("ul" | "ol", true) => {
                self.lists.pop();
                self.brk(if self.lists.is_empty() { 2 } else { 1 });
            }
            ("p", false) => self.brk(2),
            ("div" | "section" | "article" | "header" | "footer" | "center" | "address", _) => self.brk(1),
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", false) => {
                self.brk(2);
                if self.markdown {
                    let level = name[1..].parse::<usize>().unwrap_or(1);
                    self.push(&format!("{} ", "#".repeat(level)));
                }
            }
            ("hr", _) => {
                self.brk(2);
                self.push("---");
                self.brk(2);
            }
            ("blockquote", false) => {
                self.brk(2);
                self.flush_break();
                self.quote += 1;
                self.out.push_str("> ");
            }
            ("blockquote", true) => {
                self.quote = self.quote.saturating_sub(1);
                self.brk(2);
            }
            ("pre", false) => {
                self.brk(2);
                if self.markdown {
                    self.push("```");
                    self.pending_break = 1;
                }
                self.pre += 1;
            }
            ("pre", true) => {
                self.pre = self.pre.saturating_sub(1);
                if self.markdown {
                    self.pending_break = 1;
                    self.push("```");
                }
                self.brk(2);
            }
            ("ul", false) => {
                self.brk(1);
                self.lists.push(None);
            }
            ("ol", false) => {
                self.brk(1);
                let start = attr(raw, "start").and_then(|s| s.parse().ok()).unwrap_or(1);
                self.lists.push(Some(start));
            }
            ("li", false) => {
                self.brk(1);
                let depth = self.lists.len().saturating_sub(1);
                let bullet = match self.lists.last_mut() {
                    Some(Some(n)) => {
                        let b = format!("{n}. ");
                        *n += 1;
                        b
                    }
                    _ => "- ".into(),
                };
                self.push(&format!("{}{bullet}", "  ".repeat(depth)));
            }
            ("li", true) => {}
            ("table", false) => {
                self.brk(2);
                self.table_rows.push(0);
            }
            ("tr", false) => {
                self.brk(1);
                self.cells = 0;
            }
            ("tr", true) => {
                if self.cells > 0 {
                    self.push(" |");
                    let rows = self.table_rows.last_mut();
                    if let Some(r) = rows {
                        *r += 1;
                        if *r == 1 && self.markdown {
                            let sep = format!("\n{}|", "| --- ".repeat(self.cells));
                            self.out.push_str(&sep);
                        }
                    }
                }
                self.brk(1);
            }
            ("td" | "th", false) => {
                self.push(if self.cells == 0 { "| " } else { " | " });
                self.cells += 1;
            }
            ("strong" | "b", _) if self.markdown => self.push("**"),
            ("em" | "i", _) if self.markdown => self.push("_"),
            ("a", false) => {
                self.flush_break();
                let href = attr(raw, "href").filter(|h| safe_link(h));
                if self.markdown && href.is_some() {
                    self.out.push('[');
                }
                self.links.push((href, self.out.len()));
            }
            ("a", true) => {
                if let Some((href, start)) = self.links.pop() {
                    let Some(h) = href else { return };
                    let text = self.out[start.min(self.out.len())..].trim().to_string();
                    if self.markdown {
                        self.out.push_str(&format!("]({})", h.replace(' ', "%20").replace(')', "%29")));
                    } else if !text.is_empty() && text != h && !h.starts_with("mailto:") {
                        self.out.push_str(&format!(" ({h})"));
                    } else if text.is_empty() {
                        self.out.push_str(&h);
                    }
                }
            }
            ("img", _) => {
                let alt = attr(raw, "alt").unwrap_or_default();
                let src = attr(raw, "src").unwrap_or_default();
                if self.markdown && src.to_ascii_lowercase().starts_with("cid:") {
                    self.push(&format!("![{}]({})", escape_text(&alt), src.replace(' ', "%20")));
                } else if !alt.trim().is_empty() {
                    self.push(&format!("[image: {}]", alt.trim()));
                }
            }
            ("input", false) if attr(raw, "type").as_deref() == Some("checkbox") => {
                let checked = raw.to_ascii_lowercase().contains("checked");
                self.push(if checked { "[x] " } else { "[ ] " });
            }
            _ => {}
        }
    }

    fn finish(self) -> String {
        // At most one blank line (or bare quote marker line) in a row.
        let mut out = String::with_capacity(self.out.len());
        let mut prev_blank = false;
        for l in self.out.lines().map(str::trim_end) {
            let blank = l.trim_matches(['>', ' ']).is_empty();
            if blank && prev_blank {
                continue;
            }
            prev_blank = blank;
            out.push_str(l);
            out.push('\n');
        }
        out.trim().to_string()
    }
}

/// Markdown escaping for text from HTML: only what would otherwise start formatting.
fn escape_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '#' | '|' | '~' | '!') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The `cid:` references in converted Markdown, without the scheme.
pub fn cid_refs(md: &str) -> Vec<String> {
    let mut out = vec![];
    let mut rest = md;
    while let Some(p) = rest.find("](cid:") {
        let after = &rest[p + 6..];
        let id: String = after.chars().take_while(|c| *c != ')').collect();
        if !id.is_empty() && !out.contains(&id) {
            out.push(id.replace("%20", " "));
        }
        rest = after;
    }
    out
}

// ---------------------------------------------------------------------------
// Signatures and disclaimers
// ---------------------------------------------------------------------------

/// Drops an email signature and common disclaimer and "Sent from" lines from the end of a
/// message (the company setting `email_trim_signatures`). Keeps the original when trimming
/// would leave nothing.
pub fn trim_signature(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let mut cut = lines.len();
    for (i, l) in lines.iter().enumerate() {
        let t = l.trim_end();
        let lower = t.trim().to_ascii_lowercase();
        let disclaimer = [
            "this email and any attachments",
            "this e-mail and any attachments",
            "this message and any attachments",
            "confidentiality notice",
            "this email is confidential",
            "the information contained in this",
            "disclaimer:",
        ]
        .iter()
        .any(|d| lower.starts_with(d));
        let sent_from = lower.starts_with("sent from my ") || lower.starts_with("get outlook for ");
        if t == "-- " || t == "--" || t == "\\-\\-" || disclaimer || sent_from {
            cut = i;
            break;
        }
    }
    let kept = lines[..cut].join("\n").trim_end().to_string();
    if kept.trim().is_empty() { text.trim().to_string() } else { kept }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: &str = "7d2b1a40-6c1e-4f43-9d0a-1f2e3d4c5b6a";
    const A: &str = "0b7c9a2e-3d4f-4a5b-8c6d-7e8f9a0b1c2d";

    fn tid() -> Uuid {
        Uuid::parse_str(T).unwrap()
    }

    #[test]
    fn renders_markdown() {
        let h = to_html("**bold** _it_ ~~gone~~\n\n- one\n- two\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n> quoted\n\n`code`", None, "").html;
        for want in ["<strong>bold</strong>", "<em>it</em>", "<del>gone</del>", "<li>one</li>", "<table>", "<td>1</td>", "<blockquote>", "<code>code</code>"] {
            assert!(h.contains(want), "{want} in {h}");
        }
    }

    #[test]
    fn raw_html_and_scripts_are_text() {
        let h = to_html("<script>alert(1)</script> <img src=x onerror=alert(1)> <b onclick=x>hi</b>", None, "").html;
        assert!(!h.contains("<script") && !h.contains("<img") && !h.contains("<b "), "{h}");
        assert!(h.contains("&lt;script&gt;"), "{h}");
    }

    #[test]
    fn links_keep_safe_schemes_only() {
        let h = to_html("[a](javascript:alert(1)) [b](JaVaScRiPt:x) [c](data:text/html,x) [d](https://ok.example/x) [e](mailto:a@b.co) [f](/tickets/1)", None, "https://rmm.example").html;
        assert!(!h.to_ascii_lowercase().contains("javascript"), "{h}");
        assert!(!h.contains("data:"), "{h}");
        assert!(h.contains("href=\"https://ok.example/x\"") && h.contains("rel=\"noopener noreferrer\""), "{h}");
        assert!(h.contains("href=\"mailto:a@b.co\""), "{h}");
        assert!(h.contains("href=\"https://rmm.example/tickets/1\""), "relative links made absolute: {h}");
    }

    #[test]
    fn images_only_from_cid_and_own_attachments() {
        let md = format!(
            "![shot](/api/tickets/{T}/attachments/{A}?inline=1) ![other ticket](/api/tickets/{A}/attachments/{T}) ![ext](https://evil.example/p.png) ![part](cid:logo) ![data](data:image/png;base64,AAAA)"
        );
        let r = to_html(&md, Some(tid()), "");
        assert_eq!(r.inline, vec![Uuid::parse_str(A).unwrap()]);
        assert!(r.html.contains(&format!("src=\"cid:att-{A}\"")), "{}", r.html);
        assert!(r.html.contains("src=\"cid:logo\""), "{}", r.html);
        assert!(!r.html.contains("evil.example") && !r.html.contains("data:"), "{}", r.html);
        assert!(r.html.contains("ext") && r.html.contains("other ticket"), "alt text stays: {}", r.html);
        assert_eq!(r.html.matches("<img").count(), 2, "{}", r.html);
        // Without a ticket, no attachment is shown.
        assert!(to_html(&md, None, "").inline.is_empty());
    }

    #[test]
    fn sanitizer_strips_what_markdown_could_not_produce() {
        let s = sanitize("<p style=\"color:red\" onclick=\"x\">a</p><img src=\"https://x/y.png\"><a href=\"vbscript:x\">b</a><iframe src=x></iframe>");
        assert!(!s.contains("style") && !s.contains("onclick") && !s.contains("<img src") && !s.contains("vbscript") && !s.contains("iframe"), "{s}");
    }

    #[test]
    fn escapes_template_values() {
        let e = escape("Ann](javascript:x) ![i](https://e/x.png)\n# head");
        let h = to_html(&format!("Hello {e}"), None, "").html;
        assert!(!h.contains("<a") && !h.contains("<img") && !h.contains("<h1"), "{h}");
        assert!(h.contains("Ann](javascript:x)"), "shown literally: {h}");
        // Escaped URLs still work as link targets.
        let url = escape("https://rmm.example/approve?t=abc_def&x=(1)");
        let h = to_html(&format!("[Approve]({url})"), None, "").html;
        assert!(h.contains("href=\"https://rmm.example/approve?t=abc_def&amp;x=(1)\""), "{h}");
    }

    #[test]
    fn markdown_to_text() {
        let t = to_text("Hi **Ann**,\n\n- one\n- two\n\nSee [the guide](https://x.example/g).\n\n> quoted\n\n| a | b |\n|---|---|\n| 1 | 2 |");
        assert!(t.starts_with("Hi Ann,"), "{t}");
        assert!(t.contains("- one\n- two"), "{t}");
        assert!(t.contains("the guide (https://x.example/g)"), "{t}");
        assert!(t.contains("> quoted"), "{t}");
        assert!(t.contains("| a | b |") && t.contains("| 1 | 2 |"), "{t}");
    }

    #[test]
    fn html_mail_to_markdown() {
        let html = r#"<html><head><style>p{color:red}</style><title>x</title></head><body>
            <p>Hello&nbsp;team,</p><div>The <b>printer</b> is down. See <a href="https://kb.example/p?a=1&amp;b=2">this page</a>.</div>
            <ul><li>Floor 2</li><li>Floor 3<ol><li>first</li></ol></li></ul>
            <table><tr><th>Host</th><th>State</th></tr><tr><td>pr-1</td><td>off</td></tr></table>
            <blockquote>old text</blockquote><img src="cid:image001.png@01D" alt="screen"><script>alert(1)</script>
            <a href="javascript:alert(1)">bad</a> 2 &lt; 3 *not bold*</body></html>"#;
        let md = html_to_text(html, true);
        assert!(md.starts_with("Hello team,"), "{md}");
        assert!(md.contains("The **printer** is down"), "{md}");
        assert!(md.contains("[this page](https://kb.example/p?a=1&b=2)"), "{md}");
        assert!(md.contains("- Floor 2\n- Floor 3\n  1. first"), "{md}");
        assert!(md.contains("| Host | State |\n| --- | --- |\n| pr-1 | off |"), "{md}");
        assert!(md.contains("> old text"), "{md}");
        assert!(md.contains("![screen](cid:image001.png@01D)"), "{md}");
        assert!(!md.contains("alert") && !md.contains("color:red") && !md.contains("javascript"), "{md}");
        assert!(md.contains("bad") && md.contains("2 \\< 3 \\*not bold\\*"), "{md}");
        assert_eq!(cid_refs(&md), vec!["image001.png@01D".to_string()]);
        // And it renders back without surprises.
        let back = to_html(&md, None, "").html;
        assert!(back.contains("<strong>printer</strong>") && back.contains("<table>"), "{back}");
        let plain = html_to_text(html, false);
        assert!(plain.contains("this page (https://kb.example/p?a=1&b=2)") && plain.contains("[image: screen]") && !plain.contains("**"), "{plain}");
    }

    #[test]
    fn trims_signatures() {
        assert_eq!(trim_signature("Thanks!\n\n-- \nAnn\nAcme Ltd"), "Thanks!");
        assert_eq!(trim_signature("Done.\n\nSent from my iPhone"), "Done.");
        assert_eq!(trim_signature("See below.\n\nCONFIDENTIALITY NOTICE: this is secret."), "See below.");
        assert_eq!(trim_signature("-- \nonly a signature"), "-- \nonly a signature");
        assert_eq!(trim_signature("No signature here."), "No signature here.");
    }

    #[test]
    fn own_attachment_urls() {
        assert_eq!(own_attachment(&format!("/api/tickets/{T}/attachments/{A}?inline=1"), tid()), Some(Uuid::parse_str(A).unwrap()));
        assert_eq!(own_attachment(&format!("/api/tickets/{A}/attachments/{A}"), tid()), None);
        assert_eq!(own_attachment("https://evil/api/tickets/x/attachments/y", tid()), None);
    }
}
