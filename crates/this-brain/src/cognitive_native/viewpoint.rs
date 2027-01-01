//! Only project fields supplied by the interlocutor, before composition.
//! The journal, solver bindings and directive digests keep their original
//! spelling. Old outputs are recomposed by their original producer.
use super::*;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(super) enum Rendering {
    #[serde(rename = "speaker_v2")]
    SpeakerV2,
}

// Do not shift a name, reported speech, an imperative or quoted material.
// A capitalized determiner is admitted only at the start of a subject.
fn project(text: &str, subject: bool) -> String {
    let det = re(r"(^|\s)([Mm]on|[Mm]a|[Mm]es)(\s+\p{Ll})");
    if !det.is_match(text)
        || text.contains([':', ';', '\n'])
        || text.contains("-moi")
        || speech_admission::admit(text, false).is_some()
    {
        return text.into();
    }
    det.replace_all(text, |c: &regex::Captures<'_>| {
        if c[2].starts_with('M') && !(subject && c[1].is_empty()) {
            return c[0].to_owned();
        }
        let article = match &c[2] {
            "mon" | "Mon" => "ton",
            "ma" | "Ma" => "ta",
            _ => "tes",
        };
        format!("{}{article}{}", &c[1], &c[3])
    })
    .into_owned()
}

pub(super) fn topic(text: &str) -> String {
    project(text, false)
}

pub(super) fn subject(text: &str) -> String {
    project(text, true)
}

// A surface-only restatement. Never call this when building a fact ID,
// a graph label or the verifier of an earlier typed reading.
pub(super) fn observation(prop: &Prop, truth: bool) -> String {
    let mut display = prop.clone();
    display.subject = subject(&prop.subject);
    if grounding::field(&prop.predicate) != "name" {
        display.object = topic(&prop.object);
    }
    display.phrase(truth)
}

// Resolve only admitted topic fields in the planner's fresh proof. No field
// is taken from a stored answer. A revision names its directive by digest.
fn topics<'a>(world: &'a Value, before: &'a [Record]) -> Vec<&'a str> {
    if let Some(subject) = world["project"].as_str() {
        return std::iter::once(subject)
            .chain(world["addition"].as_str())
            .collect();
    }
    if let Some(subject) = world["goal_graph"]["goal"]["topic"].as_str() {
        return vec![subject];
    }
    if let Some(roots) = world["act_dispatch"]["roots"].as_array() {
        return roots.iter().filter_map(|r| r["topic"].as_str()).collect();
    }
    let Some(binding) = world
        .get("continuation")
        .or_else(|| world.get("goal_revision"))
        .or_else(|| world.get("goal_spec_query"))
    else {
        return Vec::new();
    };
    let interest = |r: &'a Record| match &r.body {
        Event::Directive { directive } if directive.kind == "interest" => {
            Some(directive.value.as_str())
        }
        _ => None,
    };
    if let Some(id) = binding["root"]
        .as_str()
        .or_else(|| binding["scope"].as_str())
    {
        return before
            .iter()
            .rev()
            .find(|r| r.digest == id)
            .and_then(interest)
            .into_iter()
            .collect();
    }
    // A clarification can name all alternatives without choosing one. Its
    // anchor is the exact opening episode, following that turn's directives.
    let Some(anchor) = binding["anchor"]
        .as_str()
        .and_then(|id| before.iter().rposition(|r| r.digest == id))
    else {
        return Vec::new();
    };
    before[..anchor]
        .iter()
        .rev()
        .take_while(|r| matches!(r.body, Event::Directive { .. }))
        .filter_map(interest)
        .collect()
}

pub(super) fn prepare(parts: &mut [String], world: &Value, before: &[Record]) -> Option<Rendering> {
    let mut changed = false;
    let mut fields = topics(world, before);
    // A project may be a prefix of another. Never partially project one.
    fields.sort_unstable_by_key(|s| std::cmp::Reverse(s.len()));
    for field in fields {
        let reply = topic(field);
        if reply == field {
            continue;
        }
        for part in &mut *parts {
            // Generated plans can also quote the user's literal wording.
            // Keep those quotations verbatim, even for an identical topic.
            let mut end = 0;
            let mut revised = String::new();
            for (at, _) in part.match_indices(field) {
                let left = &part[..at];
                let right = &part[at + field.len()..];
                if left.ends_with(char::is_alphanumeric)
                    || right.starts_with(char::is_alphanumeric)
                    || left.rfind('«') > left.rfind('»')
                {
                    continue;
                }
                revised.push_str(&part[end..at]);
                revised.push_str(&reply);
                end = at + field.len();
            }
            if end != 0 {
                revised.push_str(&part[end..]);
                *part = revised;
                changed = true;
            }
        }
    }
    changed.then_some(Rendering::SpeakerV2)
}

pub(super) fn replay(
    rendering: Option<Rendering>,
    parts: &mut [String],
    world: &Value,
    before: &[Record],
) -> Result<()> {
    if rendering.is_some() && prepare(parts, world, before) != rendering {
        return Err("rendu sans liaison du locuteur".into());
    }
    Ok(())
}

// Both the classic verifier and the long archive must reject a marker
// outside its producer. No retry with a different version on mismatch.
pub(super) fn verify_goal_episode(
    input: &str,
    output: &str,
    act: &str,
    focus: &Option<Prop>,
    rendering: Option<Rendering>,
    before: &[Record],
) -> Result<()> {
    match act {
        "project_plan" | "project_memory" | "project_followup" => {
            project_dialogue::verify_episode(input, output, act, focus, rendering, before)
        }
        "goal_change" | "goal_ask" | "goal_continue" | "goal_simulate" => {
            goal_revision::continuation::verify_episode(
                input, output, act, focus, rendering, before,
            )
        }
        "goal_spec_query" => {
            goal_reasoning::verify_episode(input, output, focus, rendering, before)
        }
        "goal_revision"
        | "goal_revision_read"
        | "goal_revision_repair"
        | "goal_revision_proposal" => {
            goal_revision::verify_episode(input, output, act, focus, rendering, before)
        }
        "multi_goal_dispatch" | "multi_goal_repair" | "multi_goal_memory" | "source_comparison" => {
            act_dispatch::verify_episode(input, output, act, focus, rendering, before)
        }
        "composite_goal" | "composite_goal_repair" | "composite_goal_memory" => {
            goal_graph::verify_episode(input, output, act, focus, rendering, before)
        }
        _ if rendering.is_some() => Err("rendu sans producteur".into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests;
