//! Versioned, read-only continuation of an already admitted goal. A nominal
//! follow-up is not evidence that the noun belongs to the project. Preserve
//! the root across the question, distinguish explicit binding from open
//! interpretations, and consume only the immediately preceding clarification.
use super::*;

const ACT: &str = "goal_pursuit_v1";
const DECLINED: &str = "goal_pursuit_declined_v1";

struct Inquiry {
    topic: String,
    named: Option<String>,
}

fn inquiry(text: &str, records: &[Record]) -> Option<Inquiry> {
    if !question_text(text)
        || speech_admission::admit(text, question_text(text)).is_some()
        || project_dialogue::plan(text, records).is_some()
    {
        return None;
    }
    let body = tidy(text);
    let prefix = re(r"(?i)^pour\s+([^,]+),\s*(.+)$").captures(body);
    let (named, body) = if let Some(ref p) = prefix {
        (Some(p[1].to_owned()), p.get(2)?.as_str())
    } else {
        (None, body)
    };
    if !normal(body).starts_with("et ") {
        return None;
    }
    let m = Memory::replay(records);
    // Keep existing scientific, factual, and known-subject consumers.
    if context_core::parse(&normal(body)).is_some()
        || relation(body, context_followup::active_focus(records).as_ref()).is_some()
        || science::route(body).is_some()
        || science::coupled(body, m.scenario.as_ref()).is_some()
        || research::make_request(text, records.last()?.digest.as_str()).is_some()
    {
        return None;
    }
    let topic = conversation_bridge::explicit_topic(body, &m)?;
    Some(Inquiry { topic, named })
}

fn root_stamp(root: &Value) -> Option<Value> {
    Some(json!({
        "root":root["digest"].as_str()?,
        "version":root["version"].as_str()?,
        "topic":root["topic"].as_str()?
    }))
}

pub(in super::super) fn plan(text: &str, records: &[Record]) -> Option<act_dispatch::Plan> {
    let state = snapshot(records)?;
    if speech_admission::admit(text, question_text(text)).is_some() {
        return None;
    }
    let mut pending = None;
    let mut confirmation = None;
    let mut inquiry = inquiry(text, records);
    if inquiry.is_none() {
        let yes = match normal(text).as_str() {
            "oui" | "exactement" => true,
            "non" => false,
            _ => return None,
        };
        let prior = records.last()?;
        let Event::Episode { input, act, .. } = &prior.body else {
            return None;
        };
        if act != ACT {
            return None;
        }
        let prefix = &records[..records.len() - 1];
        let earlier = snapshot(prefix)?;
        let (_, prior_text) = discourse::greeting_prefix(input);
        let q = self::inquiry(prior_text, prefix)?;
        // A named inquiry is already bound. A yes cannot choose among several
        // roots, or silently answer a different question after an interruption.
        if q.named.is_some() || earlier.roots.len() != 1 || state.roots.len() != 1 {
            return None;
        }
        if root_stamp(&earlier.roots[0])? != root_stamp(&state.roots[0])? {
            return None;
        }
        pending = Some(prior.digest.clone());
        confirmation = Some(yes);
        inquiry = Some(q);
    }
    let inquiry = inquiry?;
    let binding = binding::solve(&state.roots, inquiry.named.as_deref(), false)?;
    let mut receipt = json!({
        "schema":"goal-pursuit/1","prefix":records.last()?.digest,"anchor":state.anchor,
        "actor":"local_interlocutor","source":text,"byte_start":0,"byte_end":text.len(),
        "subtopic":inquiry.topic,"binding":binding.receipt,"answers":pending,
        "authority":false,"effect":"read_only","execution":"none"
    });
    let mut parts = Vec::new();
    let mut act = ACT;
    if let Some(i) = binding.index {
        let root = state.roots.get(i)?;
        let target = root["topic"].as_str()?;
        receipt["selected_root"] = root_stamp(root)?;
        receipt["root_proof"] = proof(root, records, text)?;
        if confirmation == Some(false) {
            receipt["status"] = json!("declined");
            act = DECLINED;
            parts.push(format!(
                "D’accord, je ne rattache pas « {} » à {target}.",
                inquiry.topic
            ));
        } else if inquiry.named.is_some() || confirmation == Some(true) {
            receipt["status"] = json!("open_subgoal");
            receipt["link"] = json!(if confirmation == Some(true) {
                "explicit_confirmation"
            } else {
                "explicit_named_reference"
            });
            parts.push(format!(
                "Pour {target}, il reste à décider « {} ».",
                inquiry.topic
            ));
            let criteria = root["constraints"].as_array()?;
            if !criteria.is_empty() {
                let actual = criteria
                    .iter()
                    .filter_map(|c| c["source"].as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                if actual.len() <= 280 {
                    parts.push(format!("On garde tes critères : {actual}."));
                } else {
                    parts.push(format!(
                        "On garde les {} critères déjà retenus.",
                        criteria.len()
                    ));
                }
            }
            parts.push("Quelles options as-tu déjà pour ce point ?".into());
        } else {
            // The root is proven available; the relation to the new nominal
            // subject is not. Neither reading is eligible as an established
            // interpretation. Ask a yes/no question without losing the root.
            receipt["status"] = json!("open_relation");
            receipt["interpretations"] = json!([
                {"kind":"subordinate_to_goal","verdict":"open"},
                {"kind":"independent_topic","verdict":"open"}
            ]);
            parts.push(format!(
                "Tu veux examiner « {} » pour {target} ?",
                inquiry.topic
            ));
        }
    } else {
        let mut roots = Vec::new();
        let mut topics = Vec::new();
        for root in &state.roots {
            roots.push(json!({"stamp":root_stamp(root)?,"proof":proof(root,records,text)?}));
            topics.push(root["topic"].as_str()?);
        }
        receipt["status"] = json!("open_reference");
        receipt["alternatives"] = json!(roots);
        let topics = topics.join(" ou ");
        if topics.len() <= 200 {
            parts.push(format!(
                "Pour quel projet veux-tu examiner « {} » : {} ?",
                inquiry.topic, topics
            ));
        } else {
            parts.push(format!(
                "À quel projet veux-tu rattacher « {} » ?",
                inquiry.topic
            ));
        }
    }
    // A pursuit only appends a verifiable Episode. It must not be used to
    // grant a tool, change a preference, write a fact or mutate a goal version.
    Some(act_dispatch::goal_transition(
        act,
        parts,
        json!({"pursuit":receipt}),
        vec![],
    ))
}

pub(in super::super) fn verify_episode(
    input: &str,
    output: &str,
    act: &str,
    focus: &Option<Prop>,
    before: &[Record],
) -> Result<()> {
    let (greeting, text) = discourse::greeting_prefix(input);
    let plan = plan(text, before).ok_or("poursuite non justifiée")?;
    if focus.is_some() || plan.act != act || !plan.directives.is_empty() {
        return Err("effet de poursuite divergent".into());
    }
    let parts = greeting.into_iter().chain(plan.parts).collect();
    if compose(act, parts)?["text"] != output {
        return Err("poursuite divergente".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn next(records: &mut Value, text: &str) -> Value {
        let response = turn(&json!({"text":text,"records":records})).unwrap();
        *records = response["records"].clone();
        response
    }

    fn assert_read_only(before: usize, response: &Value) {
        let records = response["records"].as_array().unwrap();
        assert_eq!(records.len(), before + 1);
        assert_eq!(records.last().unwrap()["body"]["kind"], "episode");
        assert!(response["tool_request"].is_null());
        assert_eq!(response["world"]["pursuit"]["authority"], false);
        assert_eq!(response["world"]["pursuit"]["effect"], "read_only");
    }

    #[test]
    fn nominal_pursuit_keeps_exact_goal_stamp_and_consumes_only_adjacent_answer() {
        let mut records = json!([]);
        next(&mut records, "Je veux fabriquer une table.");
        let before = records.as_array().unwrap().len();
        let follow = next(&mut records, "Et la finition ?");
        assert_eq!(follow["act"], ACT);
        assert_eq!(follow["world"]["pursuit"]["status"], "open_relation");
        assert_read_only(before, &follow);
        let stamp = follow["world"]["pursuit"]["selected_root"].clone();
        let pending = records.as_array().unwrap().last().unwrap()["digest"].clone();
        let before = records.as_array().unwrap().len();
        let confirmed = next(&mut records, "Oui.");
        assert_eq!(confirmed["act"], ACT);
        assert_eq!(confirmed["world"]["pursuit"]["status"], "open_subgoal");
        assert_eq!(confirmed["world"]["pursuit"]["selected_root"], stamp);
        assert_eq!(confirmed["world"]["pursuit"]["answers"], pending);
        assert_read_only(before, &confirmed);
        let recalled = next(&mut records, "Quel était mon projet ?");
        assert!(recalled["text"].as_str().unwrap().contains("une table"));
        let saved: Vec<Record> = serde_json::from_value(records.clone()).unwrap();
        assert!(plan("Oui.", &saved).is_none());
    }

    #[test]
    fn declining_a_relation_preserves_the_root_until_a_real_topic_shift() {
        let mut records = json!([]);
        next(
            &mut records,
            "Je veux fabriquer une table, budget maximum 40 euros.",
        );
        let inquiry = next(&mut records, "Et la finition ?");
        let stamp = inquiry["world"]["pursuit"]["selected_root"].clone();
        let before = records.as_array().unwrap().len();
        let declined = next(&mut records, "Non.");
        assert_eq!(declined["act"], DECLINED);
        assert_eq!(declined["world"]["pursuit"]["status"], "declined");
        assert_eq!(declined["world"]["pursuit"]["selected_root"], stamp);
        assert_read_only(before, &declined);
        let saved: Vec<Record> = serde_json::from_value(records.clone()).unwrap();
        assert!(plan("Oui.", &saved).is_none());
        let again = next(&mut records, "Et la stabilité ?");
        assert_eq!(again["act"], ACT);
        assert_eq!(again["world"]["pursuit"]["selected_root"], stamp);
        assert_eq!(again["world"]["pursuit"]["status"], "open_relation");
        let confirmed = next(&mut records, "Oui.");
        assert!(confirmed["text"].as_str().unwrap().contains("40 euros"));
        next(&mut records, "Changeons de sujet.");
        let saved: Vec<Record> = serde_json::from_value(records.clone()).unwrap();
        assert!(plan("Et la hauteur ?", &saved).is_none());
    }

    #[test]
    fn revision_invalidates_the_pending_answer_but_not_goal_identity() {
        let mut records = json!([]);
        next(
            &mut records,
            "Je veux fabriquer un tabouret, budget maximum 40 euros.",
        );
        let inquiry = next(&mut records, "Et la hauteur ?");
        assert_eq!(inquiry["act"], ACT);
        let previous = inquiry["world"]["pursuit"]["selected_root"].clone();
        let change = next(&mut records, "Finalement, budget maximum 32 euros.");
        assert_eq!(change["act"], "goal_revision");
        let saved: Vec<Record> = serde_json::from_value(records.clone()).unwrap();
        assert!(plan("Oui.", &saved).is_none());
        let again = next(&mut records, "Et la stabilité ?");
        assert_eq!(again["act"], ACT);
        let stamp = &again["world"]["pursuit"]["selected_root"];
        assert_eq!(stamp["root"], previous["root"]);
        assert_ne!(stamp["version"], previous["version"]);
        assert!(again["world"]["pursuit"]["answers"].is_null());
    }

    #[test]
    fn competing_roots_and_reported_nominal_do_not_invent_binding() {
        let mut records = json!([]);
        let initial = next(
            &mut records,
            "Je veux créer un abri. Je veux inventer un jeu. Pour l’abri, budget maximum 50 euros.",
        );
        assert_eq!(initial["act"], "multi_goal_dispatch");
        let before = records.as_array().unwrap().len();
        let follow = next(&mut records, "Et la forme ?");
        assert_eq!(follow["act"], ACT);
        assert_eq!(follow["world"]["pursuit"]["status"], "open_reference");
        assert!(follow["world"]["pursuit"]["selected_root"].is_null());
        assert_eq!(
            follow["world"]["pursuit"]["alternatives"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_read_only(before, &follow);
        let saved: Vec<Record> = serde_json::from_value(records.clone()).unwrap();
        assert!(plan("Oui.", &saved).is_none());
        let w = next(&mut records, "Pour l’abri, et le revêtement ?");
        assert_eq!(w["act"], ACT);
        assert_eq!(w["world"]["pursuit"]["status"], "open_subgoal");
        assert_eq!(w["world"]["pursuit"]["selected_root"]["topic"], "un abri");
        let saved: Vec<Record> = serde_json::from_value(records.clone()).unwrap();
        assert!(plan("Une amie dit que le revêtement est vert.", &saved).is_none());
        assert!(plan("« Et le revêtement ? »", &saved).is_none());
        assert!(plan("Changeons de sujet.", &saved).is_none());
    }
}
