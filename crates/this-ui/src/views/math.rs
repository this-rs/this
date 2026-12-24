//! Formulas in chat prose: LaTeX to MathML Core, which the browser draws and VoiceOver reads.
//!
//! The conversion comes from `math-core`, not a hand-written LaTeX parser. This module only
//! decides what is a formula ([`normalize`], [`is_formula`], [`is_math_fence`]) and what may
//! reach the page ([`mathml`]): no identifier, link or resource, and never a half-converted
//! formula. What cannot be converted stays as the source the model wrote.
//!
//! The three first ones are public so that a host which reads a message aloud finds the same
//! formulas as the page shows.

use math_core::{LatexToMathML, MathCoreConfig, MathDisplay, TaggingStrategy};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::borrow::Cow;
use std::ops::Range;

/// Longer than any formula of a message; bounds one conversion.
const MAX_BYTES: usize = 4096;
/// The converter recurses and a WebAssembly stack is 1 MiB: past it, the whole page stops,
/// and stops again each time the message is shown. Real formulas stay under fifteen.
const MAX_DEPTH: usize = 40;
/// Characters that fit the narrowest phone bubble; a longer inline formula scrolls in place.
const INLINE_WIDTH: usize = 28;

/// Commands that would define others: a formula of a message is read alone.
const DEFINITIONS: [&str; 7] = [
    "def",
    "gdef",
    "global",
    "let",
    "newcommand",
    "providecommand",
    "renewcommand",
];
/// Commands whose effect lasts until the end of the group: each one is a level more.
const SWITCHES: [&str; 17] = [
    "above",
    "atop",
    "bf",
    "brace",
    "brack",
    "cal",
    "choose",
    "color",
    "displaystyle",
    "frak",
    "it",
    "over",
    "rm",
    "scriptscriptstyle",
    "scriptstyle",
    "sf",
    "textstyle",
];
/// The MathML the converter may put in the page, and the few text styles inside `\text`.
const ELEMENTS: [&str; 30] = [
    "b",
    "code",
    "i",
    "math",
    "menclose",
    "mfrac",
    "mi",
    "mmultiscripts",
    "mn",
    "mo",
    "mover",
    "mpadded",
    "mphantom",
    "mprescripts",
    "mroot",
    "mrow",
    "mspace",
    "msqrt",
    "mstyle",
    "msub",
    "msubsup",
    "msup",
    "mtable",
    "mtd",
    "mtext",
    "mtr",
    "munder",
    "munderover",
    "none",
    "span",
];

thread_local! {
    static CONVERTER: Option<LatexToMathML> = {
        let config = MathCoreConfig {
            // Every message would start again at (1): only a number the author wrote is shown.
            tags: TaggingStrategy::None,
            ..Default::default()
        };
        let known = |name: &str, body: &str| (name.to_owned(), body.to_owned());
        LatexToMathML::new(
            config,
            vec![
                known("substack", r"\begin{subarray}{c}#1\end{subarray}"),
                known("mathds", r"\mathbb{#1}"),
                known("pmb", r"\boldsymbol{#1}"),
            ],
        )
        .ok()
    };
}

/// One formula, ready for the page. `None`: the caller shows the source.
pub(super) fn mathml(source: &str, block: bool) -> Option<String> {
    let source = source.trim();
    if source.is_empty() || source.len() > MAX_BYTES || !shallow(source) {
        return None;
    }
    let source = without_labels(source)
        .replace(r"\begin{split}", r"\begin{aligned}")
        .replace(r"\end{split}", r"\end{aligned}");
    let display = if block {
        MathDisplay::Block
    } else {
        MathDisplay::Inline
    };
    let mathml = CONVERTER.with(|converter| {
        converter
            .as_ref()?
            .convert_with_local_state(&source, display)
            .ok()
            .map(|converted| converted.mathml)
    })?;
    if !passive(&mathml) {
        return None;
    }
    Some(if block {
        format!("<span class=\"vw-markdown-math\">{mathml}</span>")
    } else if width(&mathml) > INLINE_WIDTH {
        format!("<span class=\"vw-markdown-math-wide\">{mathml}</span>")
    } else {
        mathml
    })
}

/// A label becomes an identifier of the page: two messages would share it, and nothing here
/// can point to it.
fn without_labels(source: &str) -> String {
    let mut output = String::with_capacity(source.len());
    let mut rest = source;
    while let Some((before, (_, after))) = rest
        .split_once(r"\label{")
        .and_then(|(before, label)| Some((before, label.split_once('}')?)))
    {
        output.push_str(before);
        rest = after;
    }
    output.push_str(rest);
    output
}

/// Is every level the converter would recurse into counted under [`MAX_DEPTH`]?
///
/// Conservative: a command and the group it takes count for two, and a run of commands counts
/// even when they are plain symbols.
fn shallow(source: &str) -> bool {
    // For each open group: the commands that led to it, then the switches it contains.
    let mut groups = vec![0usize];
    let mut run = 0usize;
    let mut chars = source.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        let mut open = false;
        match c {
            '\\' => {
                let mut end = start + 1;
                while let Some(&(at, letter)) = chars.peek() {
                    if !letter.is_ascii_alphabetic() {
                        break;
                    }
                    end = at + 1;
                    chars.next();
                }
                match &source[start + 1..end] {
                    "" => {
                        // An escaped character; `\\` starts the next cell.
                        if chars.next().is_some_and(|(_, c)| c == '\\') {
                            if let Some(group) = groups.last_mut() {
                                *group = 0;
                            }
                        }
                        run = 0;
                    }
                    name if DEFINITIONS.contains(&name) => return false,
                    "begin" | "left" => open = true,
                    "end" | "right" => {
                        groups.pop();
                        run = 0;
                    }
                    name if SWITCHES.contains(&name) => match groups.last_mut() {
                        Some(group) => *group += 1,
                        None => groups.push(1),
                    },
                    _ => run += 1,
                }
            }
            '{' => open = true,
            '}' => {
                groups.pop();
                run = 0;
            }
            '^' | '_' => run += 1,
            '&' => {
                if let Some(group) = groups.last_mut() {
                    *group = 0;
                }
                run = 0;
            }
            // The rest of the line is a comment: its braces do not count.
            '%' => while chars.next().is_some_and(|(_, c)| c != '\n') {},
            // An optional argument belongs to the command before it.
            '[' if run > 0 => {}
            c if c.is_whitespace() => {}
            _ => run = 0,
        }
        if open {
            groups.push(run);
            run = 0;
        }
        if groups.len() + groups.iter().sum::<usize>() + run > MAX_DEPTH {
            return false;
        }
    }
    true
}

/// The converter escapes text, so `<` only ever opens one of its own tags.
fn passive(mathml: &str) -> bool {
    mathml.split('<').skip(1).all(|tag| {
        let head = tag.split('>').next().unwrap_or("");
        let name = head
            .trim_start_matches('/')
            .split(|c: char| !c.is_ascii_alphanumeric())
            .next()
            .unwrap_or("");
        ELEMENTS.contains(&name)
            && [" id=", " href=", " src=", " on", "url("]
                .iter()
                .all(|refused| !head.contains(refused))
    })
}

/// What the eye reads, in characters: enough to know that a line will not hold it.
fn width(mathml: &str) -> usize {
    mathml
        .split('<')
        .filter_map(|tag| tag.split_once('>'))
        .map(|(_, text)| text.chars().count())
        .sum()
}

/// Bring the ways a formula is written to the one the parser reads.
///
/// - `$$` or `\[` alone on its line, up to its closing line, becomes a fenced `math` block:
///   a line that starts with `+` or `-` stays in the formula instead of opening a list.
/// - `\(…\)` and `\[…\]` become `$…$` and `$$…$$`.
/// - The dollar of a price or of a shell variable is escaped, and stays a dollar.
pub fn normalize(text: &str, options: Options) -> Cow<'_, str> {
    if !text.contains('$') && !text.contains(r"\(") && !text.contains(r"\[") {
        return Cow::Borrowed(text);
    }
    let mut text = Cow::Borrowed(text);
    for rewrite in [fence_blocks, dollar_delimiters, escape_plain_dollars] {
        if let Some(rewritten) = rewrite(&text, options) {
            text = Cow::Owned(rewritten);
        }
    }
    text
}

/// The first word of a fence that holds a formula, as GitHub and GitLab write it.
pub fn is_math_fence(kind: &CodeBlockKind<'_>) -> bool {
    matches!(kind, CodeBlockKind::Fenced(info) if info.split_whitespace().next() == Some("math"))
}

/// Does this span, delimiters included, hold a formula rather than two prices?
pub fn is_formula(text: &str, span: &Range<usize>) -> bool {
    let source = &text[span.clone()];
    let before = text[..span.start].chars().next_back();
    let after = text[span.end..].chars().next();
    let content = source.trim_matches('$');
    (source.starts_with("$$")
        || !before.is_some_and(char::is_alphanumeric)
            && !after.is_some_and(|c| c.is_ascii_digit() || c.is_ascii_uppercase()))
        && reads_as_math(content)
}

/// Prose between two dollars has words; a formula has an operator, or only short names.
fn reads_as_math(content: &str) -> bool {
    let mut words = content.split_whitespace().peekable();
    let Some(first) = words.next() else {
        return false;
    };
    content.contains(['\\', '^', '_', '=', '<', '>'])
        || words.peek().is_none()
        || std::iter::once(first).chain(words).all(short_name)
}

fn short_name(word: &str) -> bool {
    word.split(|c: char| !c.is_alphabetic())
        .all(|letters| letters.chars().count() <= 3)
}

type Edits = Vec<(Range<usize>, &'static str)>;

fn apply(text: &str, edits: Edits) -> Option<String> {
    if edits.is_empty() {
        return None;
    }
    let mut output = String::with_capacity(text.len() + 8 * edits.len());
    let mut from = 0;
    for (range, replacement) in edits {
        output.push_str(&text[from..range.start]);
        output.push_str(replacement);
        from = range.end;
    }
    output.push_str(&text[from..]);
    Some(output)
}

fn fence_blocks(text: &str, options: Options) -> Option<String> {
    let alone = |line: &str| matches!(line.trim(), "$$" | r"\[");
    if !text.lines().any(|line| alone(content_of(line).0)) {
        return None;
    }
    let code: Vec<Range<usize>> = Parser::new_ext(text, options)
        .into_offset_iter()
        .filter(|(event, _)| matches!(event, Event::Start(Tag::CodeBlock(_)) | Event::Code(_)))
        .map(|(_, range)| range)
        .collect();
    let mut edits = Edits::new();
    let mut opening: Option<(Range<usize>, &str)> = None;
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let (body, in_item) = content_of(line);
        let mark = body.trim();
        let at = start + (body.as_ptr() as usize - line.as_ptr() as usize);
        let span = at..at + body.trim_end().len();
        start += line.len();
        if mark.is_empty() || code.iter().any(|range| range.contains(&at)) {
            continue;
        }
        match &opening {
            Some((open, closing)) if mark == *closing && !in_item => {
                let content = &text[open.end..span.start];
                if reads_as_math(content) && !content.contains("```") {
                    edits.push((open.clone(), "```math"));
                    edits.push((span, "```"));
                }
                opening = None;
            }
            _ if mark == "$$" => opening = Some((span, "$$")),
            _ if mark == r"\[" => opening = Some((span, r"\]")),
            _ => {}
        }
    }
    let expected = edits.len() / 2;
    let rewritten = apply(text, edits)?;
    // Deeper than its container allows, a fence is text: keep what was written.
    let fences = Parser::new_ext(&rewritten, options)
        .filter(|event| matches!(event, Event::Start(Tag::CodeBlock(kind)) if is_math_fence(kind)))
        .count();
    let already = Parser::new_ext(text, options)
        .filter(|event| matches!(event, Event::Start(Tag::CodeBlock(kind)) if is_math_fence(kind)))
        .count();
    (fences == expected + already).then_some(rewritten)
}

/// A line without the marks of its containers (`>`, indentation, list marker), and whether a
/// list item starts on it.
fn content_of(line: &str) -> (&str, bool) {
    let mut rest = line;
    let mut in_item = false;
    loop {
        rest = rest.trim_start_matches([' ', '\t', '>']);
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let marker = match rest.as_bytes().get(digits) {
            Some(b'-' | b'*' | b'+') if digits == 0 => 1,
            Some(b'.' | b')') if (1..=9).contains(&digits) => digits + 1,
            _ => return (rest, in_item),
        };
        if !rest[marker..].starts_with([' ', '\t']) {
            return (rest, in_item);
        }
        rest = &rest[marker..];
        in_item = true;
    }
}

/// `\(` is an escaped parenthesis for Markdown: the parser says which ones are, outside code.
fn dollar_delimiters(text: &str, options: Options) -> Option<String> {
    if !text.contains(r"\(") && !text.contains(r"\[") {
        return None;
    }
    let bytes = text.as_bytes();
    let escaped = |at: usize| {
        bytes[..at]
            .iter()
            .rev()
            .take_while(|b| **b == b'\\')
            .count()
            % 2
            == 1
    };
    let mut edits = Edits::new();
    let mut opening: Option<(usize, u8)> = None;
    for (event, range) in Parser::new_ext(text, options).into_offset_iter() {
        match event {
            Event::Start(Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. })
            | Event::End(
                TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link,
            ) => {}
            // A formula does not cross a paragraph, a cell or an item.
            Event::Start(_) | Event::End(_) => opening = None,
            // The text of a code block starts with its line, never after an escape.
            Event::Text(_) if escaped(range.start) => {
                match (bytes[range.start], opening) {
                    (mark @ (b'(' | b'['), _) => opening = Some((range.start, mark)),
                    (b')', Some((open, b'('))) | (b']', Some((open, b'['))) => {
                        let content = &text[open + 1..range.start - 1];
                        let block = bytes[open] == b'[';
                        // `fichier\(s\)` is one word with its escaped parentheses.
                        let inside_a_word = text[..open - 1]
                            .chars()
                            .next_back()
                            .is_some_and(char::is_alphanumeric);
                        if !inside_a_word
                            && !has_plain_dollar(content)
                            && reads_as_delimited(content, block)
                        {
                            let inner = open + 1 + (content.len() - content.trim_start().len());
                            let end = open + 1 + content.trim_end().len();
                            let dollars = if block { "$$" } else { "$" };
                            edits.push((open - 1..inner, dollars));
                            edits.push((end..range.start + 1, dollars));
                        }
                        opening = None;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    apply(text, edits)
}

/// An escaped bracket is also how Markdown quotes `[1]`, `[PDF]` or `[sic]`: a formula set on
/// its own line has an operator.
fn reads_as_delimited(content: &str, block: bool) -> bool {
    if block {
        content.contains(['\\', '^', '_', '=', '<', '>', '+'])
    } else {
        !content.trim().is_empty()
            && (content.contains(['\\', '^', '_', '=', '<', '>'])
                || content.split_whitespace().all(short_name))
    }
}

fn has_plain_dollar(content: &str) -> bool {
    let mut escaped = false;
    content.chars().any(|c| {
        let plain = c == '$' && !escaped;
        escaped = c == '\\' && !escaped;
        plain
    })
}

/// Only the opening dollar is escaped, unless the closing one cannot open anything either.
fn escape_plain_dollars(text: &str, options: Options) -> Option<String> {
    if !text.contains('$') {
        return None;
    }
    let mut edits = Edits::new();
    for (event, span) in Parser::new_ext(text, options | Options::ENABLE_MATH).into_offset_iter() {
        if !matches!(event, Event::InlineMath(_) | Event::DisplayMath(_)) || is_formula(text, &span)
        {
            continue;
        }
        let block = text[span.clone()].starts_with("$$");
        let opening = span.start..span.start + if block { 2 } else { 1 };
        let closing = span.end - opening.len()..span.end;
        let escaped = if block { r"\$\$" } else { r"\$" };
        edits.push((opening, escaped));
        if text[..closing.start]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '$')
        {
            edits.push((closing, escaped));
        }
    }
    apply(text, edits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::markdown::markdown;

    fn formulas(output: &str) -> usize {
        output.matches("<math").count()
    }

    #[test]
    fn inline_and_display_formulas_become_mathml() {
        let output = markdown("L'énergie $E = mc^2$ au repos.");
        assert!(output.starts_with("<p>L'énergie <math>"), "{output}");
        assert!(output.contains("<msup><mi>c</mi><mn>2</mn></msup>"));
        assert!(output.ends_with("</math> au repos.</p>\n"), "{output}");
        for source in [
            "$$\\zeta(s) = \\sum_{n=1}^{\\infty} \\frac{1}{n^s}$$",
            "$$\n\\zeta(s) = \\sum_{n=1}^{\\infty} \\frac{1}{n^s}\n$$",
            "\\[\n\\zeta(s) = \\sum_{n=1}^{\\infty} \\frac{1}{n^s}\n\\]",
            "\\[ \\zeta(s) = \\sum_{n=1}^{\\infty} \\frac{1}{n^s} \\]",
            "```math\n\\zeta(s) = \\sum_{n=1}^{\\infty} \\frac{1}{n^s}\n```",
        ] {
            let output = markdown(source);
            assert!(
                output.contains("<span class=\"vw-markdown-math\"><math display=\"block\">"),
                "{source}: {output}"
            );
            assert_eq!(formulas(&output), 1, "{source}: {output}");
            assert!(
                !output.contains('$') && !output.contains("<pre>"),
                "{output}"
            );
        }
    }

    #[test]
    fn a_line_that_starts_with_a_sign_stays_in_its_formula() {
        for (open, close) in [("$$", "$$"), ("\\[", "\\]")] {
            for prefix in ["", "> ", "   "] {
                let lines = [open, "a = b", "+ c", "- d", "= e", close];
                let block = lines.map(|line| format!("{prefix}{line}")).join("\n");
                let source = if prefix == "   " {
                    format!("1. Le calcul :\n\n{block}\n2. La suite.")
                } else {
                    format!("{prefix}Le calcul :\n{block}\n")
                };
                let output = markdown(&source);
                assert_eq!(formulas(&output), 1, "{source}: {output}");
                assert!(
                    !output.contains("<ul>") && !output.contains(open),
                    "{output}"
                );
                assert_eq!(
                    output.matches("<li>").count(),
                    if prefix == "   " { 2 } else { 0 }
                );
            }
        }
    }

    #[test]
    fn parentheses_and_brackets_of_latex_are_read_outside_code() {
        let output = markdown("Où \\( n \\) est pair, \\(f(x)\\) et \\(a, b\\) sont réels.");
        assert_eq!(formulas(&output), 3, "{output}");
        assert!(!output.contains('\\'), "{output}");
        assert_eq!(
            formulas(&markdown("- **Cas** \\(x_1 \\le 2\\) ;\n- autre")),
            1
        );
        assert_eq!(formulas(&markdown("| a |\n|---|\n| \\(x^2\\) |")), 1);
        for literal in [
            "`\\(x\\)`",
            "```tex\n\\(x\\)\n\\[\nx = 1\n\\]\n$$\ny = 2\n$$\n```",
            "    \\(x\\)",
        ] {
            let output = markdown(literal);
            assert_eq!(formulas(&output), 0, "{output}");
            assert!(output.contains("\\(x\\)"), "{output}");
        }
        let output = markdown("```tex\n$$\ny = 2\n$$\n```\n\n$$\na\n+ b\n$$");
        assert_eq!(formulas(&output), 1, "{output}");
        assert!(output.contains("$$\ny = 2\n$$\n</code>"), "{output}");
    }

    #[test]
    fn escaped_prose_keeps_its_parentheses_and_brackets() {
        for (source, expected) in [
            ("Le fichier\\(s\\) joint\\(s\\)", "Le fichier(s) joint(s)"),
            (
                "Voir \\[1\\], \\[PDF\\] et \\[sic\\]",
                "Voir [1], [PDF] et [sic]",
            ),
            (
                "Il viendra \\(peut être demain\\)",
                "Il viendra (peut être demain)",
            ),
            ("\\(ouvert sans fin", "(ouvert sans fin"),
            ("\\(x\n\ny\\)", "(x</p>\n<p>y)"),
        ] {
            assert_eq!(markdown(source), format!("<p>{expected}</p>\n"), "{source}");
        }
    }

    #[test]
    fn prices_and_shell_variables_keep_their_dollars() {
        for prose in [
            "Entre 5$ et 10$ par mois.",
            "De $5 à $10.",
            "$20-$30",
            "$20-$30-$40",
            "5$/an ou 10$/an",
            "US$20/US$30/US$40",
            "5$/mois, 10$/an",
            "Il faut $20 par mois ou bien $240 par an, soit 20$ de moins.",
            "PATH=$HOME/bin:$PATH",
            "echo $$ puis kill $$",
            "Un restaurant $$$$, l'autre $$$$$$$$.",
        ] {
            let output = markdown(prose);
            assert_eq!(output, format!("<p>{prose}</p>\n"), "{prose}");
        }
        // A price does not hide the formula after it, nor the style between two prices.
        let output = markdown("De 5$/mois, **promo**, à 10$/an, avec $x^2$ et le $n$ième.");
        assert_eq!(formulas(&output), 2, "{output}");
        assert!(
            output.contains("5$/mois, <strong>promo</strong>, à 10$/an"),
            "{output}"
        );
    }

    #[test]
    fn a_formula_it_cannot_convert_stays_as_written() {
        for (source, shown) in [
            ("$\\inconnue{x}$", "<code>$\\inconnue{x}$</code>"),
            ("$\\frac{a}$", "<code>$\\frac{a}$</code>"),
            ("$\\frac{a$", "$\\frac{a$"),
            ("$$\\ce{H2O}$$", "<code>$$\\ce{H2O}$$</code>"),
            (
                "$\\def\\a{\\sqrt\\a}\\a$",
                "<code>$\\def\\a{\\sqrt\\a}\\a$</code>",
            ),
        ] {
            assert_eq!(markdown(source), format!("<p>{shown}</p>\n"));
        }
        let output = markdown("$$\n\\inconnue{<b>x</b>}\n+ y\n$$");
        assert!(
            output.contains("\\inconnue{&lt;b&gt;x&lt;/b&gt;}\n+ y\n</code></pre>"),
            "{output}"
        );
    }

    #[test]
    fn a_formula_never_carries_a_link_an_identifier_or_markup() {
        for source in [
            "$\\text{\\href{https://example.test}{x}}$",
            "$\\text{\\url{https://example.test}}$",
            "$\\eqref{eq:1}$",
        ] {
            let output = markdown(source);
            assert_eq!(formulas(&output), 0, "{output}");
            assert!(!output.contains("<a "), "{output}");
        }
        let output =
            markdown("$$\\begin{equation} x = 1 \\label{eq:\"onclick=1} \\end{equation}$$");
        assert_eq!(formulas(&output), 1, "{output}");
        assert!(
            !output.contains("eq:") && !output.contains("id="),
            "{output}"
        );
        let output = markdown("$\\text{<img src=x onerror=alert(1)>} < 1$");
        assert!(
            output.contains("&lt;img") && !output.contains("<img"),
            "{output}"
        );
        assert_eq!(formulas(&markdown("$\\color{red;position:fixed}{x}$")), 0);
        assert!(!passive("<math><a href=\"#x\">x</a></math>"));
        assert!(!passive("<math><mi id=\"x\">x</mi></math>"));
        assert!(!passive("<math><mi onclick=\"x\">x</mi></math>"));
        assert!(!passive(
            "<math><mi style=\"background:url(x)\">x</mi></math>"
        ));
        assert!(passive(
            "<math><mi style=\"color:red\">x</mi><mo>&lt;</mo></math>"
        ));
    }

    #[test]
    fn nesting_is_refused_before_the_converter_recurses() {
        let nested =
            |open: &str, close: &str, n: usize| format!("{}x{}", open.repeat(n), close.repeat(n));
        for (open, close) in [
            ("{", "}"),
            ("\\frac{", "}{y}"),
            ("\\sqrt[3]{", "}"),
            ("\\sqrt[", "]{y}"),
            ("\\left(", "\\right)"),
            ("x^{", "}"),
            ("\\hat ", ""),
            ("\\sqrt", ""),
            ("\\displaystyle ", ""),
            ("\\color{red}", ""),
            ("x \\over ", ""),
            ("\\begin{matrix}", "\\end{matrix}"),
            ("{%}\n", "}"),
        ] {
            assert!(shallow(&nested(open, close, 6)), "{open}");
            assert!(!shallow(&nested(open, close, 400)), "{open}");
            assert_eq!(mathml(&nested(open, close, 400), true), None, "{open}");
        }
        for name in DEFINITIONS {
            assert!(!shallow(&format!("\\{name}\\a{{x}}\\a")));
        }
        // Many cells are not many levels.
        let row = "\\displaystyle \\frac{a}{b} & ".repeat(45) + "\\displaystyle x \\\\";
        assert!(shallow(&row) && shallow(&"\\displaystyle x \\\\ ".repeat(45)));
        assert_eq!(mathml(&"x+".repeat(MAX_BYTES), false), None);
    }

    #[test]
    fn a_long_inline_formula_scrolls_and_a_short_one_keeps_the_baseline() {
        assert!(!markdown("$a^2 + b^2 = c^2$").contains("vw-markdown-math"));
        let output =
            markdown("$x_1 + x_2 + x_3 + x_4 + x_5 + x_6 + x_7 + x_8 = \\frac{n(n+1)}{2}$");
        assert!(
            output.contains("<span class=\"vw-markdown-math-wide\"><math>"),
            "{output}"
        );
    }

    #[test]
    fn everyday_mathematics_converts() {
        for source in [
            r"\xi(s) = \frac{1}{2} s(s-1) \pi^{-s/2} \Gamma\!\left(\frac{s}{2}\right) \zeta(s)",
            r"\sum_{\substack{p \le x \\ p \equiv a \pmod{q}}} 1 \sim \frac{\pi(x)}{\varphi(q)}",
            r"\Lambda(n) = \begin{cases} \log p & \text{si } n = p^k \\ 0 & \text{sinon} \end{cases}",
            r"\begin{equation} \begin{split} a &= b \\ &= c \end{split} \end{equation}",
            r"\begin{align} a &= b + c \\ &= d \nonumber \end{align}",
            r"A = \begin{pmatrix} 1 & 2 \\ 3 & 4 \end{pmatrix}, \quad \det A = -2",
            r"\left\{ x \in \mathbb{R} \;\middle|\; x > 0 \right\}",
            r"\cfrac{1}{1 + \cfrac{1}{1 + \cfrac{1}{1 + \ddots}}}",
            r"\mathds{1}_{A}(x), \quad \pmb{v}, \quad \bm{\alpha}",
            r"\boxed{x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}} \tag{1}",
            r"X \xrightarrow{f} Y, \quad \overline{AB} \parallel \overline{CD}, \quad \cancel{x}",
        ] {
            let mathml = mathml(source, true).unwrap_or_else(|| panic!("{source}"));
            assert!(
                !mathml.contains("(1)") || source.contains(r"\tag"),
                "{mathml}"
            );
        }
    }

    #[test]
    fn every_prefix_of_a_mathematical_answer_is_drawn_or_shown() {
        let source = "Pour \\(n \\ge 1\\), à 5$ l'unité :\n\n\\[\n\\sum_{k=1}^{n} k\n+ \\frac{1}{2}\n\\]\n\n> $$\n> x^2\n> $$\n\n| $a$ | b |\n|---|---|\n| $\\sqrt{2}$ | 1 |\n";
        for end in (0..=source.len()).filter(|&i| source.is_char_boundary(i)) {
            let output = markdown(&source[..end]);
            assert_eq!(
                output.matches("<math").count(),
                output.matches("</math>").count()
            );
            assert_eq!(
                output.matches("<span").count(),
                output.matches("</span>").count()
            );
            assert!(!output.contains("```"), "prefix {end}: {output}");
        }
        assert_eq!(formulas(&markdown(source)), 5);
    }
}
