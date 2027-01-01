//! Project direct speaker noun phrases for a reply. This projection never
//! changes a fact, a project directive, a graph label or its provenance.
use super::*;

// Unlike the general pronoun shift, leave "moi" (including clitics)
// and capitalized names alone. Only project a determiner before a noun.
fn project(text: &str, sentence_subject: bool) -> String {
    let det = re(r"(^|\s)([Mm]on|[Mm]a|[Mm]es)(\s+\p{Ll})");
    if !det.is_match(text)
        || text.contains([':', ';', '\n'])
        || text.contains("-moi")
        || speech_admission::admit(text, false).is_some()
    {
        return text.to_owned();
    }
    det.replace_all(text, |c: &regex::Captures<'_>| {
        // Only a sentence subject naturally begins with a capital.
        if c[2].starts_with('M') && !(sentence_subject && c[1].is_empty()) {
            return c[0].to_owned();
        }
        let word = match &c[2] {
            "mon" | "Mon" => "ton",
            "ma" | "Ma" => "ta",
            _ => "tes",
        };
        format!("{}{word}{}", &c[1], &c[3])
    })
    .into_owned()
}

pub(super) fn possessives(text: &str) -> String {
    project(text, false)
}

pub(super) fn subject(s: &str) -> String {
    project(s, true)
}

pub(super) fn observation(p: &Prop, truth: bool) -> String {
    let mut display = p.clone();
    display.subject = subject(&p.subject);
    if grounding::field(&p.predicate) != "name" {
        display.object = possessives(&p.object);
        if !p.object.contains(['«', '»', '"'])
            && speech_admission::admit(&p.object, false).is_none()
        {
            display.object = re(r"(?i)\bj['’]étais\b")
                .replace_all(&display.object, "tu étais")
                .into_owned();
        }
    }
    display.phrase(truth)
}

// Do not insert a storage announcement into a personal story.
// Quantitative declarations keep the original receipt wording.
pub(super) fn acknowledge(p: &Prop, truth: bool, archive: bool) -> Vec<String> {
    let phrase = observation(p, truth);
    if truth
        && matches!(p.predicate.as_str(), "a" | "est")
        && !p.object.contains(char::is_numeric)
        && (re(r"(?i)^\p{L}+é(?:e|s|es)?\b").is_match(&p.object)
            || possessives(&p.object) != p.object
            || subject(&p.subject) != p.subject)
    {
        return vec![phrase];
    }
    if archive {
        vec![format!("Observation déclarée : {phrase}")]
    } else {
        vec![
            "Je conserve ton observation, avec sa provenance.".into(),
            phrase,
        ]
    }
}

#[cfg(test)]
mod tests;
