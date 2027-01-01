//! Bounded compositional social act graph. Exact input spans, actor, goal and
//! dependency evidence are separate from the factual memory. No inferred mood
//! becomes a fact, and social acknowledgement never grants permissions.
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
enum Kind {
    UserPositive,
    UserNeutral,
    UserNegative,
    PersonaState,
    Gratitude,
    Acknowledge,
    Connective,
}
impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::UserPositive => "user_status_positive",
            Self::UserNeutral => "user_status_neutral",
            Self::UserNegative => "user_status_negative",
            Self::PersonaState => "persona_availability_question",
            Self::Gratitude => "gratitude",
            Self::Acknowledge => "acknowledgement",
            Self::Connective => "connective",
        }
    }
    fn user(self) -> bool {
        matches!(
            self,
            Self::UserPositive | Self::UserNeutral | Self::UserNegative
        )
    }
    fn actor(self) -> &'static str {
        if self == Self::PersonaState {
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
fn is_pos(w: &str) -> bool {
    [
        "bien",
        "super",
        "heureux",
        "heureuse",
        "content",
        "contente",
        "ravi",
        "ravie",
        "excellent",
        "mieux",
    ]
    .contains(&w)
}
fn is_neg(w: &str) -> bool {
    [
        "mal",
        "triste",
        "fatigue",
        "fatiguee",
        "stresse",
        "stressee",
        "inquiet",
        "inquiete",
        "terrible",
        "difficile",
    ]
    .contains(&w)
}
fn status(w: &[&str], allow_bare: bool) -> Option<Kind> {
    // Reuse the qualified direct self-report grammar, including its temporal
    // qualifiers. It supplies a reported valence, never an observation.
    if let Some((v, _)) = discourse::mood(&w.join(" ")) {
        return Some(if v == "positive" {
            Kind::UserPositive
        } else {
            Kind::UserNegative
        });
    }
    let (tail, explicit, neg_head) = if w.starts_with(&["ca", "ne", "va"]) {
        (&w[3..], true, true)
    } else if w.starts_with(&["ca", "va"]) {
        (&w[2..], true, false)
    } else if w.starts_with(&["je", "vais"]) || w.starts_with(&["je", "suis"]) {
        (&w[2..], true, false)
    } else if w.starts_with(&["je", "me", "sens"]) {
        (&w[3..], true, false)
    } else if w.starts_with(&["ca", "pourrait", "aller"]) {
        (&w[3..], true, false)
    } else {
        (w, false, false)
    };
    if !explicit && !allow_bare {
        return None;
    }
    if w == ["ca", "va"] {
        return Some(Kind::UserNeutral);
    }
    if w.starts_with(&["ca", "pourrait", "aller"]) && tail == ["mieux"] {
        return Some(Kind::UserNegative);
    }
    if neg_head
        && tail.first() == Some(&"pas")
        && tail[1..]
            .iter()
            .all(|x| ["trop", "bien", "fort", "vraiment"].contains(x))
    {
        return Some(Kind::UserNegative);
    }
    let mut t = tail;
    let neg = t.first() == Some(&"pas");
    if neg {
        t = &t[1..];
    }
    // Degree modifiers compose with a lexical affect report; no sentiment
    // inferred from a third-person sentence or an unsupported residual.
    while t
        .first()
        .is_some_and(|x| ["tres", "plutot", "assez", "vraiment", "un", "peu", "trop"].contains(x))
    {
        t = &t[1..]
    }
    if t.len() != 1 {
        return None;
    }
    if neg {
        return Some(if t[0] == "mal" {
            Kind::UserPositive
        } else if is_pos(t[0]) || t[0] == "terrible" {
            Kind::UserNegative
        } else {
            return None;
        });
    }
    if is_pos(t[0]) {
        Some(Kind::UserPositive)
    } else if is_neg(t[0]) {
        Some(Kind::UserNegative)
    } else if ["bof", "moyen", "moyenne", "correct"].contains(&t[0]) {
        Some(Kind::UserNeutral)
    } else {
        None
    }
}
fn question(w: &[&str]) -> Option<bool> {
    if matches!(w, ["toi"] | ["vous"] | ["et", "toi"] | ["et", "vous"]) {
        return Some(true);
    }
    let v = if w.starts_with(&["et", "toi"]) || w.starts_with(&["et", "vous"]) {
        &w[2..]
    } else {
        w
    };
    if v.is_empty()
        || v.iter().any(|x| {
            ![
                "comment", "vas", "va", "tu", "toi", "te", "sens", "sentez", "allez", "vous", "ca",
                "et", "roule", "marche", "bien", "alors", "donc",
            ]
            .contains(x)
        })
    {
        return None;
    }
    // Reuse the native state-inquiry grammar, but distinguish actor-directed
    // questions from the user's unpunctuated status response "ça va".
    let n = v.join(" ");
    if n != "ca va" && discourse::state_question(&n) {
        Some(false)
    } else {
        None
    }
}
fn social_anchor(records: &[Record]) -> Option<&Record> {
    for r in records.iter().rev() {
        match &r.body {
            Event::Episode {
                act, input, output, ..
            } => {
                let n = normal(output);
                let tokens = normal(input);
                let w: Vec<_> = tokens.split_whitespace().collect();
                // Prior actual utterance asks the interlocutor's state, or actual
                // self-report supplies the reciprocal subject. No stale focus.
                if ["greeting", "social", "mood", "social_exchange"].contains(&act.as_str())
                    && ([
                        "comment vas tu",
                        "comment tu vas",
                        "comment ca va",
                        "comment te sens tu",
                    ]
                    .iter()
                    .any(|q| n.contains(q))
                        || status(&w, false).is_some()
                        || (act == "mood"
                            && discourse::mood(discourse::greeting_prefix(input).1).is_some())
                        || act == "social_exchange")
                {
                    return Some(r);
                }
                return None;
            }
            Event::ResearchResult { .. }
            | Event::ResearchRequest { .. }
            | Event::ResearchFailure { .. } => return None,
            _ => {}
        }
    }
    None
}
fn clause(w: &[&str], a: bool) -> Vec<(Kind, bool)> {
    let mut out = Vec::new();
    if let Some(k) = status(w, a) {
        out.push((k, false));
    }
    if let Some(e) = question(w) {
        out.push((Kind::PersonaState, e));
    }
    if matches!(
        w,
        ["merci"] | ["merci", "beaucoup"] | ["je", "te", "remercie"]
    ) {
        out.push((Kind::Gratitude, false));
    }
    if a && matches!(w, ["oui"] | ["d", "accord"]) {
        out.push((Kind::Acknowledge, false));
    }
    if w == ["et"] {
        out.push((Kind::Connective, false));
    }
    out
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
pub(super) fn plan(text: &str, records: &[Record]) -> Option<Plan> {
    let ts = tokens(text);
    if ts.is_empty() || ts.len() > 40 {
        return None;
    }
    let w: Vec<_> = ts.iter().map(|t| t.word.as_str()).collect();
    if w == ["ca", "va"] && text.trim_end().ends_with('?') {
        return None;
    }
    let anchor = social_anchor(records);
    let bare = anchor.is_some();
    // A finite dynamic-programming frontier over token spans, not a fixed
    // count of clauses. Each path covers the entire utterance; unsupported
    // residuals are left to other native routes, never silently discharged.
    let mut paths = vec![Vec::<Vec<Node>>::new(); ts.len() + 1];
    paths[0].push(Vec::new());
    let mut visits = 0usize;
    for i in 0..ts.len() {
        for path in paths[i].clone() {
            for end in i + 1..=ts.len().min(i + 12) {
                for (kind, ellipsis) in
                    clause(&w[i..end], bare || path.iter().any(|n| n.kind.user()))
                {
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
    let mut complete = paths.pop()?;
    complete.retain(|p| {
        p.iter()
            .any(|n| n.kind.user() || n.kind == Kind::PersonaState)
    });
    let mut unique = BTreeMap::new();
    for p in complete {
        let p = canonical(p, text);
        unique.entry(semantic(&p)).or_insert(p);
    }
    if unique.len() != 1 {
        return None;
    }
    let (_, nodes) = unique.into_iter().next()?;
    let has_user = nodes.iter().any(|n| n.kind.user());
    let has_persona = nodes.iter().any(|n| n.kind == Kind::PersonaState);
    let ellipsis = nodes
        .iter()
        .any(|n| n.kind == Kind::PersonaState && n.ellipsis);
    // An isolated explicit legacy question is already covered. The new
    // planner handles composed turns and prior-question answers. Unanchored
    // reciprocal pronouns are repaired specifically, not treated as mood.
    if ellipsis && anchor.is_none() && !has_user {
        return Some(Plan {
            act: "social_repair",
            parts: vec!["Tu veux parler de mon état, ou me comparer au sujet précédent ?".into()],
            proof: json!({"social_exchange":{"status":"ambiguous_reciprocal_actor","authority":false,"fact_mutation":false,"nodes":[]}}),
        });
    }
    if !has_user && nodes.iter().filter(|n| n.kind != Kind::Connective).count() == 1 {
        return None;
    }
    if has_user && anchor.is_none() && !has_persona {
        return None;
    }
    let valences = nodes
        .iter()
        .filter(|n| n.kind.user())
        .map(|n| n.kind)
        .collect::<BTreeSet<_>>();
    if valences.len() > 1 {
        return Some(Plan{act:"social_repair",parts:vec!["J’entends plusieurs indications différentes sur ton état. Laquelle décrit ce que tu ressens maintenant ?".into()],proof:json!({"social_exchange":{"status":"conflicting_status","authority":false,"fact_mutation":false,"nodes":nodes.iter().filter(|n|n.kind!=Kind::Connective).map(|n|json!({"kind":n.kind.name(),"actor":n.kind.actor(),"byte_start":n.lo,"byte_end":n.hi,"source":&text[n.lo..n.hi]})).collect::<Vec<_>>()}})});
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
        if n.kind == Kind::PersonaState && n.ellipsis {
            if let Some(p) = prev {
                supports.push(p);
                deps.push("previous_social_episode");
            } else if let Some(p) = user_spans.first() {
                supports.push(*p);
                deps.push("current_user_status_span");
            } else {
                return None;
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
    let mut parts = Vec::new();
    if let Some(k) = valences.iter().next() {
        parts.push(match k {
            Kind::UserPositive => "Tant mieux !".into(),
            Kind::UserNeutral => {
                if nodes
                    .iter()
                    .any(|n| n.kind.user() && normal(&text[n.lo..n.hi]) == "ca va")
                {
                    "Tant mieux, alors !".into()
                } else {
                    "Je t’entends, merci de me le dire.".into()
                }
            }
            Kind::UserNegative => "Je t’entends. Merci de me l’avoir dit.".into(),
            _ => return None,
        });
    }
    if has_persona {
        parts.push("De mon côté, je suis là, prête à discuter avec toi.".into());
    }
    if nodes.iter().any(|n| n.kind == Kind::Gratitude) && !has_user {
        parts.insert(0, "Avec plaisir !".into());
    }
    if has_user && (!has_persona || valences.contains(&Kind::UserNegative)) {
        parts.push(if valences.contains(&Kind::UserNegative) {
            "Tu veux en parler, ou préfères-tu qu’on fasse autre chose ?".into()
        } else {
            "Tu veux reprendre un sujet ou me raconter ta journée ?".into()
        });
    }
    Some(Plan {
        act: "social_exchange",
        parts,
        proof: json!({"schema":"social-act-graph/1","social_exchange":{"status":"composed","prior_episode":origin,"nodes":receipts,"token_count":ts.len(),"candidate_visits":visits,"scope":"local discourse; reported state, not observed emotion","authority":false,"fact_mutation":false,"external_effects":false,"proof":proof}}),
    })
}
// A question about the previous utterance refers to an episode, not to
// a verified fact or the speaker's current emotional state.
pub(super) fn follow(text: &str, records: &[Record]) -> Option<Plan> {
    let prior = records.last()?;
    let Event::Episode { input, act, .. } = &prior.body else {
        return None;
    };
    if !matches!(act.as_str(), "social_exchange" | "social_continue" | "mood") {
        return None;
    }
    let (_, source) = discourse::greeting_prefix(input);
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
    let reciprocal = question(&w).is_some();
    let before = &records[..records.len() - 1];
    let last = plan(source, before);
    let previous_nodes = last
        .as_ref()
        .and_then(|p| p.proof["social_exchange"]["nodes"].as_array());
    let prior_user = previous_nodes.is_some_and(|nodes| {
        nodes.iter().any(|x| {
            x["kind"]
                .as_str()
                .is_some_and(|s| s.starts_with("user_status_"))
        })
    }) || discourse::mood(source).is_some();
    if !prior_user {
        return None;
    }
    let mut parts = Vec::new();
    let mut proof = json!({"schema":"social-continuity/1","prior_episode":prior.digest,"authority":false,"fact_mutation":false,"prior_acts":previous_nodes});
    let act = if recall {
        parts.push(format!("Tu viens de me dire « {} ».", tidy(input)));
        proof["actor"] = json!("interlocutor");
        "social_recall"
    } else if reciprocal {
        // The user has supplied their state. The reciprocal question does
        // not create a second obligation for them to supply it again.
        parts.push("Je suis disponible pour discuter avec toi.".into());
        proof["actor"] = json!("local_persona");
        "social_continue"
    } else {
        let p = plan(text, records)?;
        let nodes = p.proof["social_exchange"]["nodes"].as_array()?;
        let current = nodes.iter().find(|x| x["kind"] == "user_status_negative")?;
        let prior_negative = previous_nodes
            .is_some_and(|nodes| nodes.iter().any(|x| x["kind"] == "user_status_negative"));
        if !prior_negative {
            return None;
        }
        parts.push(format!(
            "Tu me dis « {} ». Je t’écoute.",
            current["source"].as_str()?
        ));
        if nodes
            .iter()
            .any(|x| x["kind"] == "persona_availability_question")
        {
            parts.push("De mon côté, je suis disponible.".into());
        }
        proof["current_acts"] = p.proof;
        "social_continue"
    };
    Some(Plan {
        act,
        parts,
        proof: json!({"social_continuity":proof}),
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
    let p = if matches!(act, "social_continue" | "social_recall") {
        follow(text, before)
    } else {
        plan(text, before)
    }
    .ok_or("actes sociaux non rejouables")?;
    if p.act != act {
        return Err("acte social divergent".into());
    }
    let mut parts = p.parts;
    if let Some(g) = greeting {
        parts.insert(0, g);
    }
    let o = compose(act, parts)?;
    if o["text"].as_str() != Some(output) {
        return Err("formulation sociale divergente".into());
    }
    Ok(())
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
