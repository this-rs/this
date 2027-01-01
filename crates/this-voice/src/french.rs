//! Optional, deterministic fr-FR text preparation before phonemization.
//! Preserve the display text and original precision. The returned offsets
//! refer to UTF-8 bytes, never to audio samples. No waveform or dictionary
//! of prerecorded tokens is involved.
use chrono::NaiveDate;
use num2words::{Lang, Num2Words};
use regex::Regex;
use std::{ops::Range, sync::LazyLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Number,
    Digits,
    Age,
    Date,
    Time,
    Amount,
    Percent,
    Measure,
    Ordinal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expansion {
    pub kind: Kind,
    pub source: Range<usize>,
    pub spoken: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    pub spoken: String,
    pub expansions: Vec<Expansion>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Issue {
    InvalidDate,
    InvalidTime,
    InvalidAmount,
    Ambiguous,
    Range,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Error {
    pub byte: usize,
    pub issue: Issue,
}

// Order is significant. A date/time is one token, before any cardinal.
// Inspect Unicode word boundaries separately (ASCII-only regex features).
static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?P<date>[0-9]{1,4}[-./][0-9]{1,2}[-./][0-9]{1,4})",
        r"|(?P<hour>[0-9]{1,2})[\x20\x{a0}\x{202f}]*[:hH][\x20\x{a0}\x{202f}]*(?P<minute>[0-9]+)",
        r"|(?:(?P<sign>[-+−])[\x20\x{a0}\x{202f}]*)?",
        r"(?P<integer>[0-9]{1,3}(?:[\x20\x{a0}\x{202f}][0-9]{3})+|[0-9]+)",
        r"(?:[.,](?P<fraction>[0-9]+))?"
    ))
    .unwrap()
});

const MONTHS: [&str; 12] = [
    "janvier",
    "février",
    "mars",
    "avril",
    "mai",
    "juin",
    "juillet",
    "août",
    "septembre",
    "octobre",
    "novembre",
    "décembre",
];

fn words(value: u64, feminine: bool) -> Result<String, Issue> {
    let n = Num2Words::new(value).lang(Lang::French);
    let n = if feminine { n.prefer("feminine") } else { n };
    n.to_words().map_err(|_| Issue::Range)
}

fn digits(s: &str) -> Result<String, Issue> {
    s.bytes()
        .map(|b| words(u64::from(b - b'0'), false))
        .collect::<Result<Vec<_>, _>>()
        .map(|v| v.join(" "))
}

fn date(s: &str) -> Result<String, Issue> {
    let sep = s
        .chars()
        .find(|c| !c.is_ascii_digit())
        .ok_or(Issue::InvalidDate)?;
    let fields: Vec<_> = s.split(sep).collect();
    let (year, month, day) = match fields.as_slice() {
        [y, m, d] if y.len() == 4 && sep == '-' && d.len() <= 2 => (y, m, d),
        [d, m, y] if d.len() <= 2 && y.len() == 4 => (y, m, d),
        _ => return Err(Issue::InvalidDate),
    };
    let number = |x: &str| x.parse::<u32>().map_err(|_| Issue::InvalidDate);
    let (y, m, d) = (number(year)?, number(month)?, number(day)?);
    if y == 0 || NaiveDate::from_ymd_opt(y as i32, m, d).is_none() {
        return Err(Issue::InvalidDate);
    }
    let day = if d == 1 {
        "premier".into()
    } else {
        words(d.into(), false)?
    };
    Ok(format!(
        "{} {} {}",
        day,
        MONTHS[m as usize - 1],
        words(y.into(), false)?
    ))
}

/// How to say an exact time. The conversational form keeps the
/// part of the day so that 09:15 and 21:15 remain distinguishable.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ClockStyle {
    #[default]
    Standard,
    Conversation,
    ExplicitMinutes,
}

fn clock(hour: u64, minute: &str, style: ClockStyle) -> Result<String, Issue> {
    let m = minute.parse::<u64>().map_err(|_| Issue::InvalidTime)?;
    if hour > 23 || minute.len() > 2 || m > 59 {
        return Err(Issue::InvalidTime);
    }
    let conversational = style == ClockStyle::Conversation;
    let display = if conversational && hour > 12 {
        hour - 12
    } else {
        hour
    };
    let mut t = match display {
        0 => "minuit".to_string(),
        12 => "midi".to_string(),
        h => format!("{} heure{}", words(h, true)?, plural(h)),
    };
    match (style, m) {
        (_, 0) => {}
        (ClockStyle::Conversation, 15) => t.push_str(" et quart"),
        (ClockStyle::Conversation, 30) => t.push_str(if matches!(hour, 0 | 12) {
            " et demi"
        } else {
            " et demie"
        }),
        _ => {
            t.push(' ');
            t.push_str(&words(m, true)?);
            if style == ClockStyle::ExplicitMinutes {
                t.push_str(if m == 1 { " minute" } else { " minutes" });
            }
        }
    }
    if conversational {
        t.push_str(match hour {
            1..=11 => " du matin",
            13..=17 => " de l’après-midi",
            18..=23 => " du soir",
            _ => "",
        });
    }
    Ok(t)
}

fn plural(n: u64) -> &'static str {
    if n >= 2 { "s" } else { "" }
}

fn amount(value: u64, decimal: Option<&str>, major: &str, minor: &str) -> Result<String, Issue> {
    let cents = match decimal {
        None => 0,
        Some(d) if d.len() <= 2 => {
            d.parse::<u64>().map_err(|_| Issue::InvalidAmount)? * if d.len() == 1 { 10 } else { 1 }
        }
        _ => return Err(Issue::InvalidAmount),
    };
    let mut parts = Vec::new();
    if value > 0 || cents == 0 {
        let join = if value > 0 && value.is_multiple_of(1_000_000) {
            if major == "euro" { " d’" } else { " de " }
        } else {
            " "
        };
        parts.push(format!(
            "{}{join}{major}{}",
            words(value, false)?,
            plural(value)
        ));
    }
    if cents > 0 {
        parts.push(format!("{} {minor}{}", words(cents, false)?, plural(cents)));
    }
    Ok(parts.join(" "))
}

fn cardinal(n: u64, frac: Option<&str>, feminine: bool) -> Result<String, Issue> {
    let mut text = words(n, feminine)?;
    if let Some(s) = frac {
        text.push_str(" virgule ");
        // Read precision explicitly, including leading and trailing zeros.
        if s.len() == 2 && !s.starts_with('0') && !s.ends_with('0') {
            text.push_str(&words(s.parse().map_err(|_| Issue::Range)?, false)?);
        } else {
            text.push_str(&digits(s)?);
        }
    }
    Ok(text)
}

fn boundary(s: &str) -> bool {
    !s.starts_with(|c: char| c.is_alphanumeric() || c == '_')
}

fn unit(s: &str) -> Option<(&'static str, &'static str, &'static str, bool)> {
    // The last field selects grammatical gender, including for "une".
    [
        ("km/h", "kilomètre par heure", "kilomètres par heure", false),
        ("m/s", "mètre par seconde", "mètres par seconde", false),
        ("°C", "degré Celsius", "degrés Celsius", false),
        ("°", "degré", "degrés", false),
        ("m²", "mètre carré", "mètres carrés", false),
        ("m³", "mètre cube", "mètres cubes", false),
        ("km", "kilomètre", "kilomètres", false),
        ("mm", "millimètre", "millimètres", false),
        ("cm", "centimètre", "centimètres", false),
        ("m", "mètre", "mètres", false),
        ("kg", "kilogramme", "kilogrammes", false),
        ("mg", "milligramme", "milligrammes", false),
        ("g", "gramme", "grammes", false),
        ("L", "litre", "litres", false),
        ("l", "litre", "litres", false),
        ("mL", "millilitre", "millilitres", false),
        ("min", "minute", "minutes", true),
        ("ms", "milliseconde", "millisecondes", true),
        ("s", "seconde", "secondes", true),
        ("h", "heure", "heures", true),
        ("Hz", "hertz", "hertz", false),
        ("kWh", "kilowattheure", "kilowattheures", false),
        ("%", "pour cent", "pour cent", false),
    ]
    .into_iter()
    .find(|(k, ..)| s.strip_prefix(k).is_some_and(boundary))
}

// Return the reading and the number of bytes consumed after the digits.
fn render(
    c: &regex::Captures<'_>,
    before: &str,
    after: &str,
    style: ClockStyle,
) -> Result<(Kind, String, usize), Issue> {
    if let Some(d) = c.name("date") {
        return Ok((Kind::Date, date(d.as_str())?, 0));
    }
    if let Some(h) = c.name("hour") {
        return Ok((
            Kind::Time,
            clock(
                h.as_str().parse().map_err(|_| Issue::InvalidTime)?,
                &c["minute"],
                style,
            )?,
            0,
        ));
    }
    let num = &c["integer"];
    let integer: String = num.chars().filter(char::is_ascii_digit).collect();
    let frac = c.name("fraction").map(|m| m.as_str());
    let sign = match c.name("sign").map(|m| m.as_str()) {
        Some("+") => "plus ",
        Some(_) => "moins ",
        None => "",
    };
    let suffix = after.trim_start_matches([' ', '\u{a0}', '\u{202f}']);
    let spaces = after.len() - suffix.len();
    let first_word = suffix
        .split(|ch: char| !ch.is_alphabetic())
        .next()
        .unwrap_or("");
    let mut previous = before
        .trim_end_matches([' ', '\u{a0}', '\u{202f}', ':'])
        .split_whitespace()
        .rev();
    let mut word = previous.next().unwrap_or("");
    if word.eq_ignore_ascii_case("est") {
        word = previous.next().unwrap_or("");
    }
    let code = word.eq_ignore_ascii_case("code");
    if integer.len() > 32 || frac.is_some_and(|d| d.len() > 16) {
        return Err(Issue::Range);
    }
    if sign.is_empty()
        && frac.is_none()
        && (code
            || (integer.len() > 1
                && integer.starts_with('0')
                && !MONTHS.contains(&first_word.to_lowercase().as_str())
                && !matches!(first_word, "an" | "ans")
                && unit(suffix).is_none()
                && !["€", "EUR", "$", "USD"]
                    .iter()
                    .any(|k| suffix.starts_with(k))))
    {
        if integer.len() != num.len() && !code {
            return Err(Issue::Ambiguous);
        }
        return Ok((Kind::Digits, digits(&integer)?, 0));
    }
    if integer.len() > 15 {
        return Err(Issue::Range);
    }
    let n = integer.parse::<u64>().map_err(|_| Issue::Range)?;
    let signed = |s: String| format!("{sign}{s}");
    for (symbol, major, minor) in [
        ("€", "euro", "centime"),
        ("EUR", "euro", "centime"),
        ("$", "dollar", "cent"),
        ("USD", "dollar", "cent"),
    ] {
        if let Some(rest) = suffix.strip_prefix(symbol) {
            let tail = rest.bytes().take_while(u8::is_ascii_digit).count();
            // A single compact digit after the symbol has ambiguous precision.
            if tail == 1 || (tail != 0 && frac.is_some()) {
                return Err(Issue::InvalidAmount);
            }
            let decimal = if tail > 0 { Some(&rest[..tail]) } else { frac };
            return Ok((
                Kind::Amount,
                signed(amount(n, decimal, major, minor)?),
                spaces + symbol.len() + tail,
            ));
        }
    }
    if matches!(first_word, "an" | "ans") {
        if !sign.is_empty() || frac.is_some() {
            return Err(Issue::Ambiguous);
        }
        return Ok((
            Kind::Age,
            format!("{} an{}", words(n, false)?, plural(n)),
            spaces + first_word.len(),
        ));
    }
    if let Some((symbol, singular, plural, feminine)) = unit(suffix) {
        let kind = if symbol == "%" {
            Kind::Percent
        } else {
            Kind::Measure
        };
        let noun = if n >= 2 { plural } else { singular };
        let join =
            if n != 0 && n.is_multiple_of(1_000_000) && frac.is_none() && kind == Kind::Measure {
                " de "
            } else {
                " "
            };
        return Ok((
            kind,
            signed(format!("{}{join}{noun}", cardinal(n, frac, feminine)?)),
            spaces + symbol.len(),
        ));
    }
    if n == 1 && sign.is_empty() && frac.is_none() {
        if spaces == 0 && matches!(first_word, "er" | "re" | "ère") {
            return Ok((
                Kind::Ordinal,
                if first_word == "er" {
                    "premier"
                } else {
                    "première"
                }
                .into(),
                first_word.len(),
            ));
        }
        if MONTHS.contains(&first_word.to_lowercase().as_str()) {
            return Ok((Kind::Date, "premier".into(), 0));
        }
    }
    let feminine = matches!(
        first_word,
        "heure" | "heures" | "minute" | "minutes" | "seconde" | "secondes" | "année" | "années"
    );
    Ok((Kind::Number, signed(cardinal(n, frac, feminine)?), 0))
}

/// Expand supported French values before sending a complete sentence to
/// the phonemizer. Unsupported adjacent identifiers and malformed dates
/// are returned to the caller, never silently truncated.
pub fn expand(text: &str) -> Result<Reading, Error> {
    expand_with_clock(text, ClockStyle::Standard)
}

/// Expand with an explicit time-reading policy, leaving dates,
/// quantities and measurements unchanged.
pub fn expand_with_clock(text: &str, style: ClockStyle) -> Result<Reading, Error> {
    let mut reading = Reading {
        spoken: String::new(),
        expansions: Vec::new(),
    };
    let mut end = 0;
    for c in TOKEN.captures_iter(text) {
        let m = c.get(0).unwrap();
        let start = m.start();
        // A compact minor amount (12€50) was consumed with the major unit.
        if m.end() <= end {
            continue;
        }
        let error = |issue| Error { byte: start, issue };
        if start < end
            || text[..start].ends_with(|ch: char| {
                ch.is_alphanumeric() || matches!(ch, '_' | '/' | '+' | '-' | '−' | '€' | '$')
            })
        {
            return Err(error(Issue::Ambiguous));
        }
        let (kind, spoken, extra) =
            render(&c, &text[..start], &text[m.end()..], style).map_err(error)?;
        let stop = m.end() + extra;
        let rest = &text[stop..];
        if rest.starts_with(['€', '$'])
            || !boundary(rest)
            || rest.starts_with(['/', ':', '-'])
            || rest
                .strip_prefix(['.', ','])
                .is_some_and(|s| s.starts_with(|x: char| x.is_ascii_digit()))
        {
            return Err(error(Issue::Ambiguous));
        }
        // Elide a preceding standalone preposition with the reading, retaining
        // both sides of the transformation in a single traceable range.
        let mut start = start;
        let mut spoken = spoken;
        if spoken.starts_with("un ")
            || spoken.starts_with("une ")
            || spoken == "un"
            || spoken == "une"
        {
            let prefix = text[end..start].trim_end_matches([' ', '\u{a0}', '\u{202f}']);
            if let Some((left, word)) = prefix.split_at_checked(prefix.len().saturating_sub(2))
                && matches!(word, "de" | "De")
                && !left.ends_with(char::is_alphanumeric)
            {
                start = end + left.len();
                spoken = format!("{}’{spoken}", &word[..1]);
            }
        }
        reading.spoken.push_str(&text[end..start]);
        let out = reading.spoken.len();
        reading.spoken.push_str(&spoken);
        reading.expansions.push(Expansion {
            kind,
            source: start..stop,
            spoken: out..reading.spoken.len(),
        });
        end = stop;
    }
    reading.spoken.push_str(&text[end..]);
    Ok(reading)
}
