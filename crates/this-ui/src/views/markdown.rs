//! Passive chat prose: CommonMark and selected GFM extensions, never a module runtime.
//!
//! Syntax comes from `pulldown-cmark`, not a second hand-written Markdown parser. Tables,
//! strikethrough, task lists and formulas are enabled; bare HTTP(S) URLs are found by
//! `linkify`, and [`super::math`] turns a formula into MathML or leaves its source visible.
//! Raw HTML is rendered as text, Markdown images have a visible non-loading fallback,
//! and only absolute HTTP(S) URLs or same-document fragments become links. Module pages,
//! assets and executable code belong to the typed view/presentation contract instead.
//!
//! Headings retain the chat hierarchy (`#` becomes `h2`, with a ceiling of `h6`). Fenced
//! code retains its language and has an inert copy button: hosts of the view renderer wire
//! it to [`super::markdown_interaction::markdown_click`], never to model-supplied script.
//!
//! The function is pure. A streaming caller can render every UTF-8 prefix independently;
//! no incomplete tag, URL or fence from an earlier chunk is trusted or kept as state.
//!
//! ```
//! use this_ui::views::markdown::markdown;
//! assert_eq!(markdown("**fort**"), "<p><strong>fort</strong></p>\n");
//! ```

use super::math;
use linkify::{LinkFinder, LinkKind};
use pulldown_cmark::{
    Alignment, CodeBlockKind, CowStr, Event, HeadingLevel, Options, Parser, Tag, TagEnd,
    TextMergeStream, html,
};

/// Render one message as passive HTML. Never fetches, executes or calls a host action.
pub fn markdown(text: &str) -> String {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let text = &*math::normalize(text, options);
    let options = options | Options::ENABLE_MATH;
    let parser = TextMergeStream::new(lossless_tables(text, options).into_iter());
    let mut events = Vec::new();
    let mut finder = LinkFinder::new();
    finder.kinds(&[LinkKind::Url]);
    let mut links = Vec::new();
    let mut image_depth = 0usize;
    let mut in_code = false;
    let mut formula: Option<(CodeBlockKind<'_>, String)> = None;
    let mut alignments = Vec::new();
    let mut table_head = false;
    let mut cell = 0;

    for event in parser {
        // Image destinations are never handed to the HTML writer, including relative,
        // data and same-origin URLs. Only an asset-aware typed view may load an image.
        if image_depth > 0 {
            match event {
                Event::Start(Tag::Image { .. }) => image_depth += 1,
                Event::End(TagEnd::Image) => {
                    image_depth -= 1;
                    if image_depth == 0 {
                        events.push(Event::InlineHtml("</span>".into()));
                    }
                }
                Event::Text(text)
                | Event::Code(text)
                | Event::Html(text)
                | Event::InlineHtml(text)
                | Event::InlineMath(text)
                | Event::DisplayMath(text) => {
                    events.push(Event::Text(text));
                }
                Event::SoftBreak | Event::HardBreak => events.push(Event::Text(" ".into())),
                _ => {}
            }
            continue;
        }
        if let Some((kind, mut source)) = formula.take() {
            match event {
                Event::Text(text) => {
                    source.push_str(&text);
                    formula = Some((kind, source));
                }
                _ => match math::mathml(&source, true) {
                    Some(drawn) => events.push(Event::Html(format!("<p>{drawn}</p>\n").into())),
                    None => {
                        events.push(Event::Html(code_open(&kind).into()));
                        events.push(Event::Text(source.into()));
                        events.push(Event::Html(CODE_CLOSE.into()));
                    }
                },
            }
            continue;
        }
        match event {
            Event::Html(text) | Event::InlineHtml(text) => events.push(Event::Text(text)),
            Event::InlineMath(source) => events.push(match math::mathml(&source, false) {
                Some(drawn) => Event::InlineHtml(drawn.into()),
                None => Event::Code(format!("${source}$").into()),
            }),
            Event::DisplayMath(source) => events.push(match math::mathml(&source, true) {
                Some(drawn) => Event::InlineHtml(drawn.into()),
                None => Event::Code(format!("$${source}$$").into()),
            }),
            Event::Start(Tag::HtmlBlock) => events.push(Event::Start(Tag::Paragraph)),
            Event::End(TagEnd::HtmlBlock) => events.push(Event::End(TagEnd::Paragraph)),
            Event::Start(Tag::Heading { level, .. }) => events.push(Event::Start(Tag::Heading {
                level: heading_level(level),
                id: None,
                classes: Vec::new(),
                attrs: Vec::new(),
            })),
            Event::End(TagEnd::Heading(level)) => {
                events.push(Event::End(TagEnd::Heading(heading_level(level))));
            }
            Event::Start(Tag::Link {
                dest_url, title, ..
            }) => {
                let opening = link_open(&dest_url, &title);
                links.push(opening.is_some());
                if let Some(opening) = opening {
                    events.push(Event::InlineHtml(opening.into()));
                }
            }
            Event::End(TagEnd::Link) => {
                if links.pop().unwrap_or(false) {
                    events.push(Event::InlineHtml("</a>".into()));
                }
            }
            Event::Start(Tag::Image { .. }) => {
                image_depth = 1;
                events.push(Event::InlineHtml(
                    "<span class=\"vw-markdown-image\" role=\"note\">Image non chargée — ".into(),
                ));
            }
            Event::Start(Tag::CodeBlock(kind)) if math::is_math_fence(&kind) => {
                formula = Some((kind, String::new()));
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                in_code = true;
                events.push(Event::Html(code_open(&kind).into()));
            }
            Event::End(TagEnd::CodeBlock) => {
                in_code = false;
                events.push(Event::Html(CODE_CLOSE.into()));
            }
            Event::Start(Tag::Table(ref columns)) => {
                alignments = columns.clone();
                events.push(event);
            }
            Event::Start(Tag::TableHead) => {
                table_head = true;
                cell = 0;
                events.push(event);
            }
            Event::End(TagEnd::TableHead) => {
                table_head = false;
                events.push(event);
            }
            Event::Start(Tag::TableRow) => {
                cell = 0;
                events.push(event);
            }
            Event::Start(Tag::TableCell) => {
                let tag = if table_head { "th" } else { "td" };
                let class = match alignments.get(cell) {
                    Some(Alignment::Left) => " class=\"vw-markdown-align-left\"",
                    Some(Alignment::Center) => " class=\"vw-markdown-align-center\"",
                    Some(Alignment::Right) => " class=\"vw-markdown-align-right\"",
                    _ => "",
                };
                events.push(Event::InlineHtml(format!("<{tag}{class}>").into()));
            }
            Event::End(TagEnd::TableCell) => {
                cell += 1;
                events.push(Event::InlineHtml(
                    if table_head { "</th>" } else { "</td>" }.into(),
                ));
            }
            Event::Text(text) if !in_code && links.is_empty() => {
                autolink_text(text, &finder, &mut events);
            }
            _ => events.push(event),
        }
    }
    let mut output = String::with_capacity(text.len());
    html::push_html(&mut output, events.into_iter());
    output
}

const CODE_CLOSE: &str = "</code></pre></div>\n";

/// GFM deliberately ignores cells beyond the header width. In chat those cells may be
/// evidence or a command, so display the WHOLE table source rather than silently dropping
/// content. Detection uses the parser's source ranges, not another cell/pipe parser.
fn lossless_tables(text: &str, options: Options) -> Vec<Event<'_>> {
    let mut output = Vec::new();
    let mut table = None;
    let mut row_end = 0;
    let mut cell_end = 0;
    let mut overflow = false;
    for (event, range) in Parser::new_ext(text, options).into_offset_iter() {
        match &event {
            Event::Start(Tag::Table(_)) => {
                table = Some((output.len(), range.clone()));
                overflow = false;
            }
            Event::Start(Tag::TableRow) => {
                row_end = range.end;
                cell_end = range.start;
            }
            Event::End(TagEnd::TableCell) => cell_end = cell_end.max(range.end),
            Event::End(TagEnd::TableRow) => {
                // A normal last cell leaves only its closing border and whitespace.
                overflow |= !text[cell_end..row_end]
                    .trim_matches(|c: char| c.is_whitespace() || c == '|')
                    .is_empty();
            }
            Event::End(TagEnd::Table) => {
                if let Some((start, source)) = table.take().filter(|_| overflow) {
                    output.truncate(start);
                    output.push(Event::Start(Tag::Paragraph));
                    output.push(Event::Text(
                        "Tableau conservé en texte : colonnes supplémentaires.".into(),
                    ));
                    output.push(Event::End(TagEnd::Paragraph));
                    output.push(Event::Start(Tag::CodeBlock(CodeBlockKind::Indented)));
                    output.push(Event::Text(text[source].into()));
                    output.push(Event::End(TagEnd::CodeBlock));
                    continue;
                }
            }
            // Escaping one dollar can pair the next one: what is left is text.
            Event::InlineMath(_) | Event::DisplayMath(_) if !math::is_formula(text, &range) => {
                output.push(Event::Text(text[range].into()));
                continue;
            }
            _ => {}
        }
        output.push(event);
    }
    output
}

fn heading_level(level: HeadingLevel) -> HeadingLevel {
    match level {
        HeadingLevel::H1 => HeadingLevel::H2,
        HeadingLevel::H2 => HeadingLevel::H3,
        HeadingLevel::H3 => HeadingLevel::H4,
        HeadingLevel::H4 => HeadingLevel::H5,
        HeadingLevel::H5 | HeadingLevel::H6 => HeadingLevel::H6,
    }
}

/// Escape a value used in one of OUR generated attributes, never model-authored HTML.
fn escape_attribute(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn forbidden_character(c: char) -> bool {
    c.is_control()
        || c.is_whitespace()
        || matches!(c, '\\' | '\u{00ad}' | '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{feff}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}')
}

fn encoded_control(text: &str) -> bool {
    text.as_bytes().windows(3).any(|bytes| {
        bytes[0] == b'%'
            && (bytes[1] as char)
                .to_digit(16)
                .zip((bytes[2] as char).to_digit(16))
                .is_some_and(|(hi, lo)| matches!(hi * 16 + lo, 0..=31 | 92 | 127))
    })
}

/// The allowlist is applied AFTER Markdown entity/backslash decoding and BEFORE HTML
/// escaping. URL parsing alone would silently strip controls or normalize backslashes.
pub(super) fn safe_url(destination: &str) -> Option<(String, bool)> {
    if destination.chars().any(forbidden_character) || encoded_control(destination) {
        return None;
    }
    if destination.starts_with('#') {
        return Some((destination.to_owned(), false));
    }
    let lower = destination.to_ascii_lowercase();
    if !lower.starts_with("https://") && !lower.starts_with("http://") {
        return None;
    }
    let url = url::Url::parse(destination).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    Some((url.into(), true))
}

fn link_open(destination: &str, title: &str) -> Option<String> {
    let (url, external) = safe_url(destination)?;
    let mut opening = format!("<a href=\"{}\"", escape_attribute(&url));
    if external {
        opening.push_str(
            " target=\"_blank\" rel=\"noopener noreferrer\" referrerpolicy=\"no-referrer\"",
        );
    }
    if !title.is_empty() {
        opening.push_str(&format!(" title=\"{}\"", escape_attribute(title)));
    }
    opening.push('>');
    Some(opening)
}

fn autolink_text<'a>(text: CowStr<'a>, finder: &LinkFinder, events: &mut Vec<Event<'a>>) {
    let mut start = 0;
    for link in finder.links(&text) {
        if let Some(opening) = link_open(link.as_str(), "") {
            events.push(Event::Text(text[start..link.start()].to_owned().into()));
            events.push(Event::InlineHtml(opening.into()));
            events.push(Event::Text(link.as_str().to_owned().into()));
            events.push(Event::InlineHtml("</a>".into()));
            start = link.end();
        }
    }
    if start == 0 {
        events.push(Event::Text(text));
    } else {
        events.push(Event::Text(text[start..].to_owned().into()));
    }
}

fn code_open(kind: &CodeBlockKind<'_>) -> String {
    let language = match kind {
        CodeBlockKind::Fenced(info) => info.split_whitespace().next().unwrap_or(""),
        CodeBlockKind::Indented => "",
    };
    // The info string is NOT an attribute/program. A short language slug is enough
    // for a human-readable label (and for a future, explicitly bounded highlighter).
    let language = if language.len() <= 32
        && language
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '_' | '.' | '#'))
    {
        language
    } else {
        ""
    };
    let label = if language.is_empty() {
        "Code"
    } else {
        language
    };
    let class = if language.is_empty() {
        String::new()
    } else {
        format!(" class=\"language-{}\"", escape_attribute(language))
    };
    format!(
        "<div class=\"vw-markdown-code\"><div class=\"vw-markdown-code-head\"><span>{}</span>\
         <button type=\"button\" class=\"vw-markdown-copy\" aria-label=\"Copier le bloc de code\">Copier</button>\
         </div><pre><code{class}>",
        escape_attribute(label)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraphs_soft_and_hard_breaks_follow_commonmark() {
        assert_eq!(
            markdown("un\ndeux\n\ntrois  \nquatre"),
            "<p>un\ndeux</p>\n<p>trois<br />\nquatre</p>\n"
        );
        assert_eq!(markdown(""), "");
    }

    #[test]
    fn inline_styles_and_entities_follow_commonmark() {
        assert_eq!(
            markdown("*em* _em_ **fort** __fort__ ~~barré~~ &amp;"),
            "<p><em>em</em> <em>em</em> <strong>fort</strong> <strong>fort</strong> <del>barré</del> &amp;</p>\n"
        );
        assert_eq!(markdown(r"\*\*pas gras\*\*"), "<p>**pas gras**</p>\n");
    }

    #[test]
    fn headings_keep_the_chat_hierarchy_and_commonmark_delimiters() {
        for (marker, tag) in [
            ("#", "h2"),
            ("##", "h3"),
            ("###", "h4"),
            ("####", "h5"),
            ("#####", "h6"),
            ("######", "h6"),
        ] {
            assert_eq!(
                markdown(&format!("   {marker} Titre ###")),
                format!("<{tag}>Titre</{tag}>\n")
            );
            assert_eq!(markdown(marker), format!("<{tag}></{tag}>\n"));
        }
        assert_eq!(markdown("## C# ##"), "<h3>C#</h3>\n");
        assert_eq!(markdown("##\tIntroduction"), "<h3>Introduction</h3>\n");
        assert_eq!(markdown("Titre\n====="), "<h2>Titre</h2>\n");
        for source in [
            "####### Titre",
            "##Introduction",
            "#hashtag",
            "##\u{a0}Titre",
        ] {
            assert!(markdown(source).starts_with("<p>"), "{source}");
        }
    }

    #[test]
    fn ordered_nested_and_task_lists_quotes_and_rules_render() {
        let output =
            markdown("3. parent\n   - enfant\n\n- [x] prêt\n- [ ] à faire\n\n> cité\n\n---");
        for fragment in [
            "<ol start=\"3\">",
            "<ul>",
            "<li>enfant</li>",
            "<input disabled=\"\" type=\"checkbox\" checked=\"\"/>",
            "<blockquote>",
            "<p>cité</p>",
            "<hr />",
        ] {
            assert!(output.contains(fragment), "{fragment}: {output}");
        }
        assert!(output.find("<ol").unwrap() < output.find("<ul>").unwrap());
    }

    #[test]
    fn http_links_references_and_autolinks_are_isolated() {
        for source in [
            "[doc](https://example.test/a?x=1&y=2)",
            "[doc][id]\n\n[id]: https://example.test/a?x=1&y=2",
            "<https://example.test/a?x=1&y=2>",
            "Voir https://example.test/a?x=1&y=2.",
        ] {
            let output = markdown(source);
            assert!(
                output.contains("href=\"https://example.test/a?x=1&amp;y=2\""),
                "{output}"
            );
            assert!(
                output.contains(
                    "target=\"_blank\" rel=\"noopener noreferrer\" referrerpolicy=\"no-referrer\""
                ),
                "{output}"
            );
            assert_eq!(output.matches("<a ").count(), 1, "{output}");
        }
        assert_eq!(
            markdown("[section](#section)"),
            "<p><a href=\"#section\">section</a></p>\n"
        );
    }

    #[test]
    fn autolinks_do_not_nest_or_reinterpret_code() {
        let output = markdown(
            "[https://example.test](https://other.test) `https://example.test`\n\n```text\nhttps://example.test\n```",
        );
        assert_eq!(output.matches("<a ").count(), 1, "{output}");
        assert!(output.contains("<code>https://example.test</code>"));
    }

    #[test]
    fn dangerous_schemes_relative_urls_and_encoded_controls_are_not_links() {
        for destination in [
            "javascript:alert(1)",
            "JaVaScRiPt:alert(1)",
            "data:text/html;base64,abc",
            "file:///etc/passwd",
            "command:run",
            "mailto:a@example.test",
            "//example.test",
            "/local",
            "../local",
            "javascript%3aalert(1)",
            "%6Aavascript:alert(1)",
            "https://example.test/%0aevil",
            "https://example.test/%00evil",
            "https://example.test/%5Cevil",
            "https://good.test@evil.test",
            "https://example.test\\@evil.test",
            "https://example.test/\u{202e}evil",
        ] {
            assert!(safe_url(destination).is_none(), "{destination}");
            let output = markdown(&format!("[visible](<{destination}>)"));
            assert!(!output.contains("<a "), "{destination}: {output}");
        }
        for source in [
            "[visible](javascript&colon;alert%281%29)",
            "[visible](java&#x09;script:alert%281%29)",
            "[visible](java&#x0a;script:alert%281%29)",
        ] {
            assert!(!markdown(source).contains("<a "), "{source}");
        }
    }

    #[test]
    fn attributes_and_link_titles_cannot_inject_markup() {
        let output = link_open(
            "https://example.test/\"x'",
            "\" onmouseover=\"alert(1)<img>",
        )
        .unwrap();
        assert!(output.contains("%22x"), "{output}");
        assert!(
            output.contains("title=\"&quot; onmouseover=&quot;alert(1)&lt;img&gt;\""),
            "{output}"
        );
        assert!(!output.contains("<img"));
        let anchor = link_open("#\"onclick='x'", "").unwrap();
        assert!(
            anchor.contains("href=\"#&quot;onclick=&#39;x&#39;\""),
            "{anchor}"
        );
    }

    #[test]
    fn raw_html_svg_script_and_custom_elements_remain_text() {
        for source in [
            "<script>alert(1)</script>",
            "<img src=x onerror=alert(1)>",
            "<iframe src='https://example.test'></iframe>",
            "<svg onload='x()'></svg>",
            "<div style='color:red'>x</div>",
            "a <custom-element onclick='x'>b</custom-element>",
        ] {
            let output = markdown(source);
            assert!(output.contains("&lt;"), "{output}");
            for forbidden in ["<script", "<img", "<iframe", "<svg", "<custom-element"] {
                assert!(!output.contains(forbidden), "{output}");
            }
        }
    }

    #[test]
    fn images_have_a_visible_non_loading_fallback_including_nested_links() {
        for source in [
            "![Plan](https://example.test/track.png)",
            "![Plan](/assets/plan.png)",
            "![Plan](data:image/svg+xml,abc)",
            "[![Plan](https://example.test/track.png)](https://example.test)",
            "![*Plan*](https://example.test/track.png)",
        ] {
            let output = markdown(source);
            assert!(output.contains("Image non chargée — Plan"), "{output}");
            assert!(!output.contains("<img"), "{output}");
            assert!(!output.contains("src="), "{output}");
            assert!(!output.contains("track.png"), "{output}");
        }
    }

    #[test]
    fn strict_tables_do_not_swallow_prose_and_keep_paths_and_alignments() {
        assert_eq!(
            markdown("si A | B\nalors C | D"),
            "<p>si A | B\nalors C | D</p>\n"
        );
        let output =
            markdown("g | c | d\n:--- | :---: | ---:\nC:\\temp\\test | `a \\| b` | c \\| d");
        for expected in [
            "<table>",
            "vw-markdown-align-left",
            "vw-markdown-align-center",
            "vw-markdown-align-right",
            "C:\\temp\\test",
            "<code>a | b</code>",
            "c | d",
        ] {
            assert!(output.contains(expected), "{expected}: {output}");
        }
    }

    #[test]
    fn extra_table_cells_fall_back_to_the_whole_source_without_losing_evidence() {
        for source in [
            "a | b\n--- | ---\n1 | 2 | troisième donnée",
            "| a | b |\n|---|---|\n| 1 | 2 | <script>preuve</script> |\n",
            "> a | b\n> --- | ---\n> 1 | 2 | preuve",
        ] {
            let output = markdown(source);
            assert!(output.contains("Tableau conservé en texte"), "{output}");
            assert!(!output.contains("<table>"), "{output}");
            assert!(!output.contains("<script>"), "{output}");
            assert!(output.contains("troisième donnée") || output.contains("preuve"));
        }
        // A short row is padded by the parser, not treated as loss; empty extra borders
        // are syntax, while an escaped literal pipe beyond the width is still evidence.
        assert!(markdown("a | b\n--- | ---\n1").contains("<td>1</td><td></td>"));
        assert!(markdown("a | b\n--- | ---\n1 | 2 | \\|").contains("Tableau conservé en texte"));
    }

    #[test]
    fn code_delimiters_language_content_and_literal_backslashes_are_preserved() {
        assert_eq!(markdown("``a ` b``"), "<p><code>a ` b</code></p>\n");
        for fence in ["```", "~~~"] {
            let output = markdown(&format!(
                "{fence}rust\nlet p = r\"C:\\temp\\test\";\n<script>\n{fence}"
            ));
            assert!(output.contains("class=\"language-rust\""), "{output}");
            assert!(
                output.contains("let p = r\"C:\\temp\\test\";\n&lt;script&gt;\n"),
                "{output}"
            );
            assert!(output.contains("class=\"vw-markdown-copy\""), "{output}");
        }
        let output = markdown("````html\n```\n<script>\n````");
        assert!(output.contains("```\n&lt;script&gt;\n</code>"), "{output}");
        assert!(markdown("    C:\\temp\\test").contains("C:\\temp\\test</code>"));
    }

    #[test]
    fn fenced_language_is_only_a_short_slug_not_an_attribute() {
        let output = markdown("```rust\"onclick=\"bad\nx\n```");
        assert!(!output.contains("onclick"), "{output}");
        assert!(!output.contains("language-"), "{output}");
        assert!(markdown("```c++\nx\n```").contains("language-c++"));
    }

    #[test]
    fn every_utf8_streaming_prefix_is_safe_balanced_and_deterministic() {
        let source = "## État\n\n[doc](https://example.test/a?x=1&y=2)\n\n![Plan](https://example.test/a.png)\n\n<script>x</script>\n\n```rust\nlet p = r\"C:\\temp\";\n```\n\n| a | b |\n|---|---|\n| **un** | `deux` |\n";
        for end in (0..=source.len()).filter(|&i| source.is_char_boundary(i)) {
            let output = markdown(&source[..end]);
            assert_eq!(output, markdown(&source[..end]));
            for tag in [
                "a", "p", "h3", "div", "pre", "code", "table", "thead", "tbody", "tr", "th", "td",
                "span", "strong",
            ] {
                let starts = output
                    .match_indices(&format!("<{tag}"))
                    .filter(|(i, _)| {
                        output
                            .as_bytes()
                            .get(i + tag.len() + 1)
                            .is_some_and(|b| matches!(b, b'>' | b' '))
                    })
                    .count();
                assert_eq!(
                    starts,
                    output.matches(&format!("</{tag}>")).count(),
                    "{tag}, prefix {end}: {output}"
                );
            }
            for forbidden in ["<script", "<img", "<iframe", "href=\"javascript:", "src="] {
                assert!(!output.contains(forbidden), "prefix {end}: {output}");
            }
        }
    }
}
