//! Bounded compositional social act graph. Exact input spans, actor, goal and
//! dependency evidence are separate from the factual memory. No inferred mood
//! becomes a fact, and social acknowledgement never grants permissions.
use super::*;
mod context;
mod cues;
use context::Context;
mod response;
mod situated;
mod story;
use story::Scene;
pub(super) fn situated(text: &str, records: &[Record]) -> Option<Plan> {
    situated::plan(text, records)
}
use cues::{clause, status};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
enum Kind {
    UserPositive,
    UserNeutral,
    UserNegative,
    PersonaState,
    Available,
    Experience,
    Taste,
    Residence,
    PersonaName,
    Informal,
    Formal,
    Brief,
    NoQuestions,
    Invite,
    Decline,
    Farewell,
    Courtesy,
    Situation,
    Greeting,
    Gratitude,
    Acknowledge,
    Connective,
    Scene(Scene),
}
impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::UserPositive => "user_status_positive",
            Self::UserNeutral => "user_status_neutral",
            Self::UserNegative => "user_status_negative",
            Self::PersonaState => "persona_availability_question",
            Self::Available => "contact_request",
            Self::Experience => "persona_experience_question",
            Self::Taste => "persona_taste_question",
            Self::Residence => "persona_home_question",
            Self::PersonaName => "persona_name_question",
            Self::Informal => "informal_address",
            Self::Formal => "formal_address",
            Self::Brief => "brief_replies",
            Self::NoQuestions => "no_followup",
            Self::Invite => "conversation_request",
            Self::Decline => "decline_invitation",
            Self::Farewell => "farewell",
            Self::Courtesy => "courtesy",
            Self::Situation => "user_situation",
            Self::Greeting => "greeting",
            Self::Gratitude => "gratitude",
            Self::Acknowledge => "acknowledgement",
            Self::Connective => "connective",
            Self::Scene(s) => s.name(),
        }
    }
    fn user(self) -> bool {
        matches!(
            self,
            Self::UserPositive | Self::UserNeutral | Self::UserNegative
        )
    }
    fn actor(self) -> &'static str {
        if matches!(
            self,
            Self::PersonaState
                | Self::Available
                | Self::Experience
                | Self::Taste
                | Self::Residence
                | Self::PersonaName
                | Self::Scene(Scene::Reciprocal | Scene::Persona)
        ) {
            "local_persona"
        } else {
            "interlocutor"
        }
    }
}
#[derive(Clone)]
struct Token {
    word: String,
    lo: usize,
    hi: usize,
}
fn tokens(s: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut lo = None;
    for (i, c) in s.char_indices() {
        if c.is_alphanumeric() || is_combining_mark(c) {
            if lo.is_none() {
                lo = Some(i)
            }
        } else if let Some(j) = lo.take() {
            out.push(Token {
                word: normal(&s[j..i]),
                lo: j,
                hi: i,
            })
        }
    }
    if let Some(j) = lo {
        out.push(Token {
            word: normal(&s[j..]),
            lo: j,
            hi: s.len(),
        })
    }
    out
}
#[derive(Clone, Debug)]
struct Node {
    kind: Kind,
    lo: usize,
    hi: usize,
    ellipsis: bool,
}
#[derive(Clone)]
pub(super) struct Plan {
    pub parts: Vec<String>,
    pub proof: Value,
    pub act: &'static str,
}
fn canonical(nodes: Vec<Node>, text: &str) -> Vec<Node> {
    let mut out: Vec<Node> = Vec::new();
    for n in nodes.into_iter().filter(|n| n.kind != Kind::Connective) {
        if let Some(last) = out.last_mut() {
            if last.kind.user()
                && n.kind.user()
                && text[last.hi..n.lo].chars().all(char::is_whitespace)
            {
                let joined = normal(&text[last.lo..n.hi]);
                let words: Vec<_> = joined.split_whitespace().collect();
                if let Some(k) = status(&words, true) {
                    last.kind = k;
                    last.hi = n.hi;
                    continue;
                }
            }
            if last.kind == Kind::PersonaState
                && last.ellipsis
                && matches!(
                    n.kind,
                    Kind::Available
                        | Kind::Experience
                        | Kind::Taste
                        | Kind::Residence
                        | Kind::PersonaName
                )
            {
                last.kind = n.kind;
                last.hi = n.hi;
                last.ellipsis = false;
                continue;
            }
            if last.kind == Kind::PersonaState && n.kind == Kind::PersonaState {
                // An explicit restatement resolves the reciprocal ellipsis;
                // retain the exact combined source span and one obligation.
                last.hi = n.hi;
                last.ellipsis &= n.ellipsis;
                continue;
            }
        }
        out.push(n);
    }
    out
}
fn semantic(nodes: &[Node]) -> Vec<(Kind, bool)> {
    nodes
        .iter()
        .filter(|n| n.kind != Kind::Connective)
        .map(|n| (n.kind, n.ellipsis))
        .collect()
}
pub(super) fn formal(records: &[Record]) -> bool {
    context::Style::read(records).address.unwrap_or(false)
}

pub(super) fn register_request(text: &str) -> bool {
    context::might_style(text)
        && lattice(text, true, true).is_some_and(|p| {
            p.nodes
                .iter()
                .any(|n| context::preference_kind(n.kind).is_some())
        })
}

#[cfg(any(test, feature = "lab-durable-context", feature = "lab-archive-worker"))]
pub(super) fn preference(record: &Record) -> bool {
    !context::preferences(record).is_empty()
}

struct Analysis {
    nodes: Vec<Node>,
    token_count: usize,
    visits: usize,
}

fn analyse(text: &str, bare: bool) -> Option<Analysis> {
    lattice(text, bare, false)
}

// The same segmentation and exact-cover frontier serves both the historical
// social vocabulary and the extended vocabulary. Older receipts must remain
// independently replayable after the addition of new edges.
fn lattice(text: &str, bare: bool, extended: bool) -> Option<Analysis> {
    let ts = tokens(text);
    if ts.is_empty() || ts.len() > if extended { 56 } else { 40 } {
        return None;
    }
    let w: Vec<_> = ts.iter().map(|t| t.word.as_str()).collect();
    // A finite dynamic-programming frontier over token spans, not a fixed
    // count of clauses. Each path covers the entire utterance; unsupported
    // residuals are left to other native routes, never silently discharged.
    let mut paths = vec![Vec::<Vec<Node>>::new(); ts.len() + 1];
    paths[0].push(Vec::new());
    let mut visits = 0usize;
    for i in 0..ts.len() {
        for path in paths[i].clone() {
            for end in i + 1..=ts.len().min(i + if extended { 24 } else { 12 }) {
                let hi = ts[end - 1].hi;
                let next = ts.get(end).map_or(text.len(), |t| t.lo);
                let direct_question = text[hi..next].contains('?');
                if text[ts[i].lo..hi].contains(['?', '!', ';', '.']) {
                    break;
                }
                let mut readings = if end - i <= 12 {
                    clause(
                        &w[i..end],
                        bare || path.iter().any(|n| n.kind.user()),
                        direct_question,
                    )
                } else {
                    vec![]
                };
                if extended && readings.is_empty() {
                    let boundary = end == ts.len()
                        || text[hi..next].contains([',', ';', ':', '.', '!', '?', '–', '—', '\n'])
                        || matches!(
                            w.get(end),
                            Some(&"et" | &"mais" | &"merci" | &"puis" | &"parce" | &"car")
                        );
                    if let Some(scene) = story::edge(&w[i..end], boundary, direct_question) {
                        readings.push((Kind::Scene(scene), false));
                    }
                }
                for (kind, ellipsis) in readings {
                    visits += 1;
                    if visits > 1024 {
                        return None;
                    }
                    if kind == Kind::Connective
                        && (i == 0
                            || end == ts.len()
                            || w.get(end).is_some_and(|x| ["toi", "vous"].contains(x)))
                    {
                        continue;
                    }
                    if path.last().is_some_and(|n| n.kind == Kind::Connective)
                        && kind == Kind::Connective
                    {
                        continue;
                    }
                    let mut p = path.clone();
                    p.push(Node {
                        kind,
                        lo: ts[i].lo,
                        hi: ts[end - 1].hi,
                        ellipsis,
                    });
                    if paths[end].len() >= 64 {
                        return None;
                    }
                    paths[end].push(p);
                }
            }
        }
    }
    let complete = paths.pop()?;
    let mut unique = BTreeMap::new();
    for p in complete {
        let p = canonical(p, text);
        unique.entry(semantic(&p)).or_insert(p);
    }
    if extended && unique.len() > 1 {
        // Preserve the more specific closed grammar when an open nominal
        // tail could have swallowed its last act. A reported state with its
        // own causal adjunct is also more specific than one broad account.
        if unique
            .values()
            .any(|ns| ns.iter().all(|n| !matches!(n.kind, Kind::Scene(_))))
        {
            unique.retain(|_, ns| ns.iter().all(|n| !matches!(n.kind, Kind::Scene(_))));
        } else if unique.values().any(|ns| {
            ns.iter().any(|n| n.kind.user())
                && ns.iter().any(|n| n.kind == Kind::Scene(Scene::Reason))
        }) {
            unique.retain(|_, ns| {
                ns.iter().any(|n| n.kind.user())
                    && ns.iter().any(|n| n.kind == Kind::Scene(Scene::Reason))
            });
        }
    }
    if unique.len() != 1 {
        return None;
    }
    let (_, nodes) = unique.into_iter().next()?;
    Some(Analysis {
        nodes,
        token_count: ts.len(),
        visits,
    })
}

pub(super) fn plan(text: &str, records: &[Record]) -> Option<Plan> {
    let Analysis {
        mut nodes,
        token_count,
        visits,
    } = analyse(text, true)?;
    let ctx = Context::read(records);
    let mut anchor = ctx.anchor();
    let mut personal = None;
    if anchor.is_none() && !nodes.iter().any(|n| n.kind.user()) && nodes.iter().any(|n| n.ellipsis)
    {
        if let Some((episode, observation, kind)) = context::reciprocal(records) {
            for n in nodes.iter_mut().filter(|n| n.ellipsis) {
                n.kind = kind;
            }
            anchor = Some(episode);
            personal = Some(observation);
        }
    }
    let has = |kind| nodes.iter().any(|n| n.kind == kind);
    let has_user = nodes.iter().any(|n| n.kind.user());
    if anchor.is_none()
        && !has(Kind::Greeting)
        && !has(Kind::PersonaState)
        && !has(Kind::Experience)
        && !has(Kind::Taste)
        && !(ctx.turns.first().is_some_and(|t| t.output.ends_with('?'))
            && (has(Kind::Decline) || has(Kind::Acknowledge)))
        && analyse(text, false).is_none()
    {
        return None;
    }
    if has(Kind::Situation) && !has_user && ctx.report().is_none() {
        return None;
    }
    let mut cold_mood = false;
    if nodes.len() == 1 {
        cold_mood = has_user && ctx.turns.is_empty() && discourse::mood(text).is_some();
        let n = normal(text);
        // Keep the native cold greeting, simple gratitude and legacy acts.
        if has(Kind::PersonaName) && !nodes[0].ellipsis {
            return None;
        }
        if (has(Kind::Greeting)
            && ctx.turns.is_empty()
            && ctx.style.address.is_none()
            && !ctx.style.no_questions
            && matches!(n.as_str(), "salut" | "bonjour" | "bonsoir" | "coucou"))
            || has(Kind::Gratitude)
            || (ctx.turns.is_empty()
                && ctx.style.address.is_none()
                && !ctx.style.no_questions
                && ((has(Kind::PersonaState)
                    && !nodes[0].ellipsis
                    && discourse::state_question(&n)
                    && !n.contains("vous"))
                    || (has_user && n == "ca va")))
        {
            return None;
        }
    }

    let ellipsis = nodes
        .iter()
        .any(|n| n.kind == Kind::PersonaState && n.ellipsis);
    // An isolated explicit legacy question is already covered. The new
    // planner handles composed turns and prior-question answers. Unanchored
    // reciprocal pronouns are repaired specifically, not treated as mood.
    if ellipsis && anchor.is_none() && !has_user {
        return Some(Plan {
            act: "social_repair",
            parts: vec![
                if ctx.style.address == Some(true) {
                    "Vous voulez savoir comment je vais ou reprendre le sujet précédent ?"
                } else {
                    "Tu veux savoir comment je vais ou reprendre le sujet précédent ?"
                }
                .into(),
            ],
            proof: json!({"social_exchange":{"status":"ambiguous_reciprocal_actor","authority":false,"fact_mutation":false,"nodes":[]}}),
        });
    }
    if has(Kind::Formal) && has(Kind::Informal) {
        return Some(Plan {
            act: "social_repair",
            parts: vec![
                "Quel registre choisir pour la suite, le tutoiement ou le vouvoiement ?".into(),
            ],
            proof: json!({"social_exchange":{"status":"conflicting_address","authority":false,"fact_mutation":false}}),
        });
    }
    let valences = nodes
        .iter()
        .filter(|n| n.kind.user())
        .map(|n| n.kind)
        .collect::<BTreeSet<_>>();
    if valences.len() > 1 && !normal(text).split_whitespace().any(|t| t == "mais") {
        return Some(Plan{act:"social_repair",parts:vec!["Je ne sais pas comment relier ces deux réponses. Laquelle décrit le mieux le moment présent ?".into()],proof:json!({"social_exchange":{"status":"conflicting_status","authority":false,"fact_mutation":false,"nodes":nodes.iter().filter(|n|n.kind!=Kind::Connective).map(|n|json!({"kind":n.kind.name(),"actor":n.kind.actor(),"byte_start":n.lo,"byte_end":n.hi,"source":&text[n.lo..n.hi]})).collect::<Vec<_>>()}})});
    }
    // Native proof of each conversational obligation, not the truth of the
    // person's private emotional state. The reciprocal ellipsis has explicit
    // dependency on the admitted previous question or current self-report.
    let mut theory = Theory::new();
    let mut why = Vec::new();
    let mut user_spans = Vec::new();
    let origin = anchor.map(|r| r.digest.as_str());
    let prev = if let Some(d) = origin {
        let l = theory.claim(&format!("prior_social_{}", &d[..16])).ok()?;
        theory.known(l).ok()?;
        Some(l)
    } else {
        None
    };
    let mut signatures = Vec::new();
    for (i, n) in nodes.iter().enumerate() {
        if n.kind == Kind::Connective {
            continue;
        }
        let h = hash(&(text, n.lo, n.hi, n.kind.name())).ok()?;
        let lit = theory.claim(&format!("span_{}", &h[..24])).ok()?;
        theory.known(lit).ok()?;
        if n.kind.user() {
            user_spans.push(lit);
        }
        signatures.push((i, n, lit));
    }
    let mut receipts = Vec::new();
    for (i, n, lit) in signatures {
        let target = theory
            .claim(&format!("obligation_{i}_{}", n.kind.name()))
            .ok()?;
        let mut supports = vec![lit];
        let mut deps = Vec::new();
        if n.ellipsis || n.kind == Kind::Situation {
            if let Some(p) = user_spans.last() {
                supports.push(*p);
                deps.push("current_user_status_span");
            } else {
                supports.push(prev?);
                if let Some(r) = personal {
                    let claim = theory
                        .claim(&format!("prior_report_{}", &r.digest[..16]))
                        .ok()?;
                    theory.known(claim).ok()?;
                    supports.push(claim);
                    deps.push("previous_personal_declaration");
                } else {
                    deps.push("previous_social_episode");
                }
            }
        }
        theory
            .rule(resolve::Rule::when(supports).then([target]))
            .ok()?;
        why.push(target);
        receipts.push(json!({"id":i,"kind":n.kind.name(),"actor":n.kind.actor(),"byte_start":n.lo,"byte_end":n.hi,"source":&text[n.lo..n.hi],"depends_on":deps,"goal":"resolve conversational obligation","authority":false}));
    }
    let r = theory.resolve(
        &Query {
            why,
            ..Query::default()
        },
        resolve::Limits::DEFAULT,
    );
    let proof = r.json(&theory);
    if !r.known_holds()
        || !r.matches_theory(&theory)
        || proof["why"]
            .as_array()?
            .iter()
            .any(|x| x["verdict"] != "follows")
    {
        return None;
    }
    let (parts, choice) = response::solve(text, &nodes, &ctx, records)?;
    let mut world = json!({"schema":"social-act-graph/1","social_exchange":{"status":"composed","prior_episode":origin,"nodes":receipts,"token_count":token_count,"candidate_visits":visits,"scope":"local discourse; reported state, not observed emotion","authority":false,"fact_mutation":false,"external_effects":false,"proof":proof,"strategy":choice}});
    if let Some(r) = personal {
        world["social_exchange"]["prior_observation"] = json!(r.digest);
    }
    let mut act = if cold_mood { "mood" } else { "social_exchange" };
    if let Some(prior) = ctx.report() {
        if (nodes.len() == 1 && has(Kind::PersonaState))
            || has(Kind::Situation)
            || (has(Kind::UserNegative) && prior.report()?.kind == Kind::UserNegative)
        {
            act = "social_continue";
            world["social_continuity"] = json!({"schema":"social-continuity/1","prior_episode":prior.record.digest,"authority":false,"fact_mutation":false,"actor":if has_user || has(Kind::Situation) {"interlocutor"}else{"local_persona"}});
        }
    }
    Some(Plan {
        act,
        parts,
        proof: world,
    })
}
// A question about the previous utterance refers to an episode, not to
// a verified fact or the speaker's current emotional state.
pub(super) fn follow(text: &str, records: &[Record]) -> Option<Plan> {
    let n = normal(text);
    let w = n.split_whitespace().collect::<Vec<_>>();
    let recall = w
        .iter()
        .any(|a| matches!(*a, "souviens" | "rappelles" | "dit" | "disais"))
        && w.iter().any(|a| {
            matches!(
                *a,
                "viens" | "juste" | "instant" | "dire" | "dit" | "disais"
            )
        })
        && w.iter().any(|a| matches!(*a, "j" | "je" | "moi"))
        && w.iter().all(|a| {
            matches!(
                *a,
                "ce" | "que"
                    | "qu"
                    | "est"
                    | "ai"
                    | "je"
                    | "j"
                    | "te"
                    | "tu"
                    | "viens"
                    | "de"
                    | "dire"
                    | "dit"
                    | "disais"
                    | "souviens"
                    | "rappelles"
                    | "toi"
                    | "moi"
                    | "l"
                    | "a"
                    | "instant"
                    | "juste"
                    | "quoi"
            )
        });
    let mood = matches!(
        w.as_slice(),
        ["comment", "je", "me", "sentais"]
            | ["comment", "je", "me", "sens"]
            | ["comment", "j", "allais"]
            | ["tu", "te", "souviens", "de", "mon", "humeur"]
            | ["rappelle", "moi", "comment", "je", "me", "sentais"]
            | ["comment", "est", "ce", "que", "je", "me", "sentais"]
    );
    if !recall && !mood {
        return None;
    }
    let ctx = Context::read(records);
    let prior = if mood {
        ctx.report()?
    } else {
        ctx.turns.first()?
    };
    let report = prior.report()?;
    let Event::Episode { input, .. } = &prior.record.body else {
        return None;
    };
    let quote = if mood {
        &prior.source[report.lo..report.hi]
    } else {
        tidy(input)
    };
    if quote.len() > 280 {
        return None;
    }
    let verb = match (ctx.style.address.unwrap_or(false), mood) {
        (true, true) => "Vous m’avez dit",
        (false, true) => "Tu m’as dit",
        (true, false) => "Vous venez de me dire",
        (false, false) => "Tu viens de me dire",
    };
    let mut parts = vec![format!("{verb} « {quote} ».")];
    if mood && w.contains(&"sens") {
        parts.push("Je ne sais pas si c’est encore le cas.".into());
    }
    Some(Plan {
        act: "social_recall",
        parts,
        proof: json!({"social_continuity":{"schema":"social-continuity/1","actor":"interlocutor","prior_episode":prior.record.digest,"reported":quote,"authority":false,"fact_mutation":false,"prior_acts":prior.nodes.iter().map(|n|json!({"kind":n.kind.name(),"source":&prior.source[n.lo..n.hi]})).collect::<Vec<_>>()}}),
    })
}

pub(super) fn verify_episode(
    input: &str,
    output: &str,
    act: &str,
    focus: &Option<Prop>,
    before: &[Record],
) -> Result<()> {
    if focus.is_some() {
        return Err("échange social devenu fait".into());
    }
    let (greeting, text) = discourse::greeting_prefix(input);
    if let Some(p) = situated(text, before).filter(|p| p.act == act) {
        let mut parts = p.parts;
        if let Some(g) = greeting.clone() {
            parts.insert(0, g);
        }
        if compose(act, parts)?["text"].as_str() == Some(output) {
            return Ok(());
        }
    }
    let p = if act == "social_recall" {
        follow(text, before)
    } else {
        plan(text, before)
    }
    .ok_or("actes sociaux non rejouables")?;
    // Before #710, adjacent reports of negative states were recorded as
    // social_exchange. Only allow the older act on the proven transition
    // and only with the exact legacy composition. Never substitute the new
    // continuation's wording under the old act.
    let old_pair = act == "social_exchange" && p.act == "social_continue"
        && p.proof["social_exchange"]["nodes"].as_array().is_some_and(|nodes|
            nodes.iter().any(|n|n["kind"] == Kind::UserNegative.name()))
        && before.last().is_some_and(|r|{
            matches!(&r.body,Event::Episode {act,..} if matches!(act.as_str(),"social_exchange"|"mood"))
            && p.proof["social_exchange"]["prior_episode"]==r.digest
            && p.proof["social_exchange"]["strategy"]["prior_report"]==r.digest
        });
    if p.act != act && !old_pair {
        return Err("acte social divergent".into());
    }
    let matches_output = |mut parts: Vec<String>| -> Result<bool> {
        if let Some(g) = greeting.clone() {
            parts.insert(0, g);
        }
        Ok(compose(act, parts)?["text"].as_str() == Some(output))
    };
    if p.act == act && matches_output(p.parts)? {
        return Ok(());
    }
    if let Some(parts) = response::historical(act, &p.proof) {
        if matches_output(parts)? {
            return Ok(());
        }
    }
    Err("formulation sociale divergente".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn next(s: &mut Value, text: &str, mode: &str) -> Value {
        let a=turn(&json!({"op":"turn","text":text,"input_mode":mode,"records":s["records"],"actual_graph":s["graph"],"require_graph":true,"allow_public_research":true})).unwrap();
        *s = a.clone();
        a
    }
    fn empty() -> Value {
        turn(&json!({"op":"inspect","records":[]})).unwrap()
    }
    #[test]
    fn pre_continuation_record_needs_the_original_negative_exchange() {
        let mut s = empty();
        next(&mut s, "Bonjour !", "text");
        let initial: Vec<Record> = serde_json::from_value(s["records"].clone()).unwrap();
        next(&mut s, "Pas très bien, et toi ?", "text");
        let before: Vec<Record> = serde_json::from_value(s["records"].clone()).unwrap();
        let historical = "Je t’entends. Merci de me l’avoir dit. Tu veux en parler, ou préfères-tu qu’on fasse autre chose ?";
        let verify = |text: &str, output: &str| {
            verify_episode(text, output, "social_exchange", &None, &before)
        };
        assert!(verify("Je suis stressé.", historical).is_ok());
        assert!(verify("Je vais bien.", historical).is_err());
        assert!(verify("Je suis stressé.", &format!("{historical} !")).is_err());
        let today = next(&mut s, "Je suis stressé.", "text");
        assert_eq!(today["act"], "social_continue");
        assert!(verify("Je suis stressé.", today["text"].as_str().unwrap()).is_err());
        assert!(
            verify_episode(
                "Je suis stressé.",
                historical,
                "social_continue",
                &None,
                &initial
            )
            .is_err()
        );
    }

    #[test]
    fn historical_exchange_replays_only_with_the_matching_obligations() {
        let mut s = empty();
        next(&mut s, "Salut", "text");
        let before: Vec<Record> = serde_json::from_value(s["records"].clone()).unwrap();
        let historical = "Tant mieux, alors ! De mon côté, je suis là, prête à discuter avec toi.";
        assert!(
            verify_episode(
                "Ça va et toi ?",
                historical,
                "social_exchange",
                &None,
                &before
            )
            .is_ok()
        );
        assert!(
            verify_episode(
                "Je suis triste et toi ?",
                historical,
                "social_exchange",
                &None,
                &before
            )
            .is_err()
        );
    }
    #[test]
    fn exact_two_turn_user_regression_native_text_and_speech() {
        for mode in ["text", "local_speech"] {
            let mut s = empty();
            next(&mut s, "salut", mode);
            let a = next(&mut s, "ça va et toi ?", mode);
            assert_eq!(a["act"], "social_exchange", "{a}");
            assert!(a["text"].as_str().unwrap().contains("prête à discuter"));
            assert_eq!(
                a["world"]["social_exchange"]["nodes"]
                    .as_array()
                    .unwrap()
                    .len(),
                2
            );
            assert!(a["tool_request"].is_null());
            assert!(
                a["records"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|r| r["body"]["kind"] == "episode")
            );
        }
    }
    #[test]
    fn compositional_three_four_act_spans_and_ambiguity() {
        let mut s = empty();
        next(&mut s, "Bonsoir", "text");
        let a = next(&mut s, "Oui, plutôt bien, merci, et toi ?", "text");
        assert_eq!(a["act"], "social_exchange", "{a}");
        let nodes = a["world"]["social_exchange"]["nodes"].as_array().unwrap();
        assert_eq!(nodes.len(), 4);
        for n in nodes {
            let lo = n["byte_start"].as_u64().unwrap() as usize;
            let hi = n["byte_end"].as_u64().unwrap() as usize;
            assert_eq!(n["source"], &"Oui, plutôt bien, merci, et toi ?"[lo..hi]);
        }
        assert_eq!(
            a["world"]["social_exchange"]["proof"]["why"]
                .as_array()
                .unwrap()
                .len(),
            4
        );
        let b = next(&mut s, "Bien, mal, et toi ?", "text");
        assert_eq!(b["act"], "social_repair", "{b}");
        assert_eq!(
            b["world"]["social_exchange"]["status"],
            "conflicting_status"
        );
    }
    #[test]
    fn stale_actor_scope_and_unsupported_residual_not_swallowed() {
        let mut s = empty();
        next(&mut s, "Salut", "text");
        next(&mut s, "Le cube de Savel est jaune.", "text");
        let a = next(&mut s, "Et toi ?", "text");
        assert_eq!(a["act"], "social_repair", "{a}");
        let mut s = empty();
        next(&mut s, "Salut", "text");
        let b = next(
            &mut s,
            "Ça va et toi tu peux m’aider à créer un jardin ?",
            "text",
        );
        assert_ne!(b["act"], "social_exchange");
        let c = next(&mut s, "Elle dit « ça va et toi ? »", "text");
        assert_eq!(c["act"], "scope_mention");
        assert!(c["tool_request"].is_null());
    }
}

#[cfg(test)]
mod situated_tests;
