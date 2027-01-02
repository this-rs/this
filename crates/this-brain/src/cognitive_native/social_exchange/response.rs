//! Constrained choice over discourse moves. The native optimizer sees the
//! alternatives and dependencies, never the French strings as candidate acts.
//! Realization is deterministic given the selected moves and admitted spans.
use super::{context::Context, *};
use crate::descent::{Limits, Question};
use Kind::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
enum Slot {
    Opening,
    Address,
    Pace,
    Report,
    Identity,
    Preferences,
    Home,
    Persona,
    Close,
    Invitation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Move {
    Welcome,
    AcceptThanks,
    WelcomeContact,
    TakeNote,
    SetAddress,
    Pace,
    AffirmReport,
    Quote,
    GoodNews,
    Improvement,
    Fatigue,
    DifficultDay,
    Mixed,
    RecognizeSituation,
    Revisit,
    AvailableNow,
    Listen,
    Continue,
    Honest,
    NoPersonalTaste,
    NoResidence,
    Identify,
    AskTaste,
    End,
    AcceptPause,
    Rest,
    AskState,
    AskDay,
    AskTopic,
    AskHighlight,
    AskBurden,
    AskSituation,
    AskRelief,
    AskChange,
    LeaveSpace,
    Stop,
}
use Move::*;

struct Frame<'a> {
    text: &'a str,
    nodes: &'a [Node],
    formal: bool,
    report: Option<&'a Node>,
    prior: Option<&'a str>,
    persona_name: Option<String>,
    topic: Option<&'a str>,
    situation: Option<&'a Node>,
}

impl Frame<'_> {
    fn source(&self, n: &Node) -> &str {
        &self.text[n.lo..n.hi]
    }
    fn has(&self, k: Kind) -> bool {
        self.nodes.iter().any(|n| n.kind == k)
    }
    fn fragment(&self, k: Kind) -> Option<&str> {
        self.nodes
            .iter()
            .find(|n| n.kind == k)
            .map(|n| self.source(n))
    }
    fn reporting(&self) -> Option<&str> {
        self.report.map(|n| self.source(n))
    }
    fn address<'a>(&self, tu: &'a str, vous: &'a str) -> &'a str {
        if self.formal { vous } else { tu }
    }

    fn say(&self, m: Move) -> Option<String> {
        let v = |tu, vous| self.address(tu, vous);
        let line = match m {
            Welcome => match normal(self.fragment(Greeting)?).as_str() {
                "bonsoir" => "Bonsoir !",
                "bonjour" => "Bonjour !",
                _ if self.formal => "Bonjour !",
                _ => "Salut !",
            },
            AcceptThanks => "Avec plaisir !",
            WelcomeContact => v(
                "Bienvenue ! Je suis là pour discuter avec toi.",
                "Bienvenue ! Je suis là pour discuter avec vous.",
            ),
            TakeNote => "D’accord.",
            SetAddress => v("D’accord, je te tutoie.", "Bien sûr, je vous vouvoie."),
            Pace => {
                if self.has(NoQuestions) {
                    v("Je te laisse la parole.", "Je vous laisse la parole.")
                } else {
                    "Je ferai court."
                }
            }
            AffirmReport => {
                if self.has(UserNegative) {
                    "Merci de m’en parler."
                } else {
                    "Merci de me le dire."
                }
            }
            Quote => {
                return Some(format!(
                    "{} « {} ».",
                    v("Tu me dis", "Vous me dites"),
                    self.reporting()?
                ));
            }
            GoodNews => "Tant mieux !",
            Improvement => v(
                "C’est bon de savoir que tu vas mieux.",
                "C’est bon de savoir que vous allez mieux.",
            ),
            Fatigue => v(
                "Avec cette fatigue, on peut y aller à ton rythme.",
                "Avec cette fatigue, on peut y aller à votre rythme.",
            ),
            DifficultDay => v(
                "Ta journée n’a pas l’air d’avoir été facile.",
                "Votre journée n’a pas l’air d’avoir été facile.",
            ),
            Mixed => {
                return Some(format!(
                    "{} « {} » et aussi « {} ».",
                    v("Tu me dis", "Vous me dites"),
                    self.source(self.nodes.iter().find(|n| n.kind.user())?),
                    self.reporting()?
                ));
            }
            RecognizeSituation => {
                return Some(format!(
                    "{} « {} ».",
                    v("Tu précises", "Vous précisez"),
                    self.source(self.situation?)
                ));
            }
            Revisit => {
                return Some(format!(
                    "{} « {} ». {} « {} ».",
                    v("Tu m’avais dit", "Vous m’aviez dit"),
                    self.prior?,
                    v("Là, tu me dis", "Là, vous me dites"),
                    self.reporting()?
                ));
            }
            AvailableNow => {
                if self.has(Available) {
                    "Oui, je suis là."
                } else {
                    v(
                        "De mon côté, je suis là, prête à discuter avec toi.",
                        "De mon côté, je suis là, prête à discuter avec vous.",
                    )
                }
            }
            Listen => v("Je suis là, je t’écoute.", "Je suis là, je vous écoute."),
            Continue => v(
                "Je suis disponible pour discuter avec toi.",
                "Je suis disponible pour discuter avec vous.",
            ),
            NoPersonalTaste => "Je n’ai pas de goûts personnels.",
            NoResidence => "Je n’ai pas de domicile physique.",
            Identify => return Some(format!("Je m’appelle {}.", self.persona_name.as_ref()?)),
            AskTaste => {
                return Some(format!(
                    "{}, {}, {} ?",
                    v("Et toi", "Et vous"),
                    self.topic?,
                    v("ça t’intéresse", "ça vous intéresse")
                ));
            }
            Honest => {
                if normal(self.text)
                    .split_whitespace()
                    .any(|t| matches!(t, "journee" | "fait"))
                {
                    "Je n’ai pas de journée personnelle à raconter. Je suis là pour notre échange."
                } else {
                    "Je n’ai pas de ressenti personnel à décrire. Je suis disponible pour discuter."
                }
            }
            End => match normal(self.fragment(Farewell)?).as_str() {
                "bonne nuit" => "Bonne nuit !",
                "bonne journee" => v(
                    "Bonne journée à toi aussi !",
                    "Bonne journée à vous aussi !",
                ),
                "bonne soiree" => v("Bonne soirée à toi aussi !", "Bonne soirée à vous aussi !"),
                "a demain" => "À demain !",
                _ => "À bientôt !",
            },
            AcceptPause => "D’accord, on peut en rester là.",
            Rest => v("Prends ton temps.", "Prenez votre temps."),
            AskState => v("Et toi, comment vas-tu ?", "Et vous, comment allez-vous ?"),
            AskDay => v(
                "Comment se passe ta journée ?",
                "Comment se passe votre journée ?",
            ),
            AskTopic => v(
                "De quoi as-tu envie de parler ?",
                "De quoi avez-vous envie de parler ?",
            ),
            AskHighlight => v(
                "Qu’est-ce qui t’a fait du bien ?",
                "Qu’est-ce qui vous a fait du bien ?",
            ),
            AskBurden => v(
                "Qu’est-ce qui te pèse le plus en ce moment ?",
                "Qu’est-ce qui vous pèse le plus en ce moment ?",
            ),
            AskSituation => {
                let circumstance = self.source(self.situation?);
                let n = normal(circumstance);
                if n.contains("journee") {
                    let topic = if n.contains("travail") {
                        "de cette journée de travail"
                    } else {
                        "de cette journée"
                    };
                    return Some(format!(
                        "Qu’est-ce que {} {} ?",
                        v("tu retiens", "vous retenez"),
                        topic
                    ));
                }
                if n.starts_with("au ") || n.starts_with("a la ") || n.starts_with("a l ") {
                    return Some(format!(
                        "{} ce qui se passe {} ?",
                        v("Tu veux me raconter", "Vous voulez me raconter"),
                        circumstance
                    ));
                }
                v(
                    "Tu veux me raconter ce qui s’est passé ?",
                    "Vous voulez me raconter ce qui s’est passé ?",
                )
            }
            AskRelief => v(
                "Qu’est-ce qui te ferait du bien maintenant ?",
                "Qu’est-ce qui vous ferait du bien maintenant ?",
            ),
            AskChange => v(
                "Qu’est-ce qui a changé pour toi ?",
                "Qu’est-ce qui a changé pour vous ?",
            ),
            LeaveSpace => v(
                "Si tu veux en parler, je t’écoute.",
                "Si vous voulez en parler, je vous écoute.",
            ),
            Stop => return None,
        };
        Some(line.to_owned())
    }
}

struct Candidate {
    slot: Slot,
    action: Move,
    worth: i64,
    reason: &'static str,
}

pub(super) fn solve(
    text: &str,
    nodes: &[Node],
    ctx: &Context<'_>,
    records: &[Record],
) -> Option<(Vec<String>, Value)> {
    let report = nodes.iter().rev().find(|n| n.kind.user());
    let situation = nodes.iter().find(|n| n.kind == Situation);
    let prior = ctx.report();
    let last_report = prior.and_then(|t| Some((t, t.report()?)));
    let explicit = nodes.iter().find(|n| matches!(n.kind, Formal | Informal));
    let formal = explicit
        .map(|n| n.kind == Formal)
        .or(ctx.style.address)
        .unwrap_or_else(|| normal(text).split_whitespace().any(|w| w == "vous"));
    let topic = nodes
        .iter()
        .find(|n| n.kind == Taste && !n.ellipsis)
        .and_then(|n| {
            let span = &text[n.lo..n.hi];
            let ts = tokens(span);
            let first = ts.iter().find(|t| {
                matches!(
                    t.word.as_str(),
                    "le" | "la" | "les" | "un" | "une" | "l" | "des" | "du"
                )
            })?;
            let topic = &span[first.lo..];
            (topic.len() < 150).then_some(topic)
        });
    let frame = Frame {
        topic,
        persona_name: nodes
            .iter()
            .any(|n| n.kind == PersonaName)
            .then(|| discourse::name(&Memory::replay(records))),
        text,
        nodes,
        report,
        situation,
        formal,
        prior: last_report.map(|(t, n)| &t.source[n.lo..n.hi]),
    };
    let has = |k| frame.has(k);
    let brief = has(Brief) || ctx.style.brief;
    let no_questions = has(NoQuestions) || ctx.style.no_questions;
    let answered = report.is_some() || prior.is_some();
    let persona = has(PersonaState) || has(Available) || has(Experience) || has(Invite);
    let negative = has(UserNegative);
    let mixed = nodes
        .iter()
        .any(|n| n.kind.user() && Some(n.kind) != report.map(|r| r.kind));
    let improving =
        !mixed && has(UserPositive) && last_report.is_some_and(|(_, n)| n.kind == UserNegative);
    let previous_prompt = ctx.turns.first().is_some_and(|t| t.output.ends_with('?'));
    let mut candidates = Vec::new();
    let mut offer = |slot, action, worth, reason| {
        candidates.push(Candidate {
            slot,
            action,
            worth,
            reason,
        })
    };
    if has(Greeting) {
        offer(Slot::Opening, Welcome, 7, "greeting");
    } else if has(Gratitude) && !has(Decline) && report.is_none() {
        offer(Slot::Opening, AcceptThanks, 7, "gratitude");
    } else if has(Courtesy)
        && !persona
        && report.is_none()
        && explicit.is_none()
        && !has(Farewell)
        && !has(Brief)
        && !has(NoQuestions)
    {
        offer(Slot::Opening, WelcomeContact, 6, "courtesy");
    }
    if explicit.is_some() {
        offer(Slot::Address, SetAddress, 8, "explicit_address");
    }
    if has(Brief) || has(NoQuestions) {
        offer(Slot::Pace, Pace, 8, "explicit_style");
    }
    if let Some(n) = report {
        let fragment = normal(frame.source(n));
        let words = fragment.split_whitespace().collect::<Vec<_>>();
        let has_word = |group: &[&str]| words.iter().any(|w| group.contains(w));
        offer(
            Slot::Report,
            AffirmReport,
            if brief { 14 } else { 5 },
            "reported_state",
        );
        if n.hi - n.lo <= 140 {
            offer(
                Slot::Report,
                Quote,
                if negative { 8 } else { 4 },
                "verbatim_report",
            );
        }
        if !mixed && (has(UserPositive) || fragment == "ca va") {
            offer(Slot::Report, GoodNews, 9, "positive_or_ok");
        }
        if improving && words.contains(&"mieux") {
            offer(Slot::Report, Improvement, 13, "explicit_improvement");
        }
        if negative
            && has_word(&[
                "fatigue", "fatiguee", "creve", "crevee", "epuise", "epuisee",
            ])
        {
            offer(Slot::Report, Fatigue, 12, "reported_fatigue");
        }
        if negative && words.contains(&"journee") && !mixed {
            offer(Slot::Report, DifficultDay, 12, "reported_difficult_day");
        }
        if mixed {
            offer(Slot::Report, Mixed, 18, "contrasting_reports");
        }
        if frame
            .prior
            .is_some_and(|s| s.len() + n.hi - n.lo < 230 && normal(s) != fragment)
            && !mixed
        {
            offer(
                Slot::Report,
                Revisit,
                if negative || improving { 10 } else { 3 },
                "prior_and_current_reports",
            );
        }
    }
    if situation.is_some() {
        offer(
            Slot::Report,
            RecognizeSituation,
            if report.is_some() { 7 } else { 11 },
            "situational_detail",
        );
    }
    if has(Taste) {
        offer(Slot::Preferences, NoPersonalTaste, 12, "no_personal_taste");
    }
    if has(PersonaName) {
        offer(Slot::Identity, Identify, 12, "declared_name");
    }
    if has(Residence) {
        offer(Slot::Home, NoResidence, 12, "no_physical_home");
    }
    if has(Experience) {
        offer(Slot::Persona, Honest, 15, "no_personal_experience");
    } else if persona {
        offer(
            Slot::Persona,
            AvailableNow,
            if has(Available) { 13 } else { 9 },
            "local_availability",
        );
        offer(
            Slot::Persona,
            Continue,
            if prior.is_some() { 10 } else { 6 },
            "reciprocal_contact",
        );
        offer(
            Slot::Persona,
            Listen,
            if has(Invite) || negative { 12 } else { 4 },
            "listening_request_or_distress",
        );
    }
    if has(Farewell) {
        offer(Slot::Close, End, 12, "explicit_closing");
    } else if has(Decline) {
        offer(Slot::Close, AcceptPause, 11, "declined_invitation");
    } else if nodes.iter().all(|n| n.kind == Acknowledge) {
        if has(Acknowledge) && previous_prompt && prior.is_some() {
            offer(Slot::Persona, Listen, 8, "accepted_invitation");
        } else {
            offer(Slot::Opening, TakeNote, 3, "acknowledgement");
        }
    }
    // A turn may end without a prompt. Repeated questions and invitations
    // have a cost, a refusal or a request for brevity is a hard boundary.
    let stop = if (answered && persona && !negative) || previous_prompt && prior.is_some() {
        11
    } else {
        4
    };
    offer(Slot::Invitation, Stop, stop, "yield_turn");
    if !brief && !no_questions && !has(Farewell) && !has(Decline) {
        if topic.is_some() && context::reciprocal(records).is_none() {
            offer(Slot::Invitation, AskTaste, 9, "direct_preference_question");
        }
        if (has(Greeting) || has(PersonaState) || has(Experience)) && !answered {
            offer(Slot::Invitation, AskState, 9, "state_not_given");
            offer(Slot::Invitation, AskDay, 7, "day_not_given");
        }
        if has(Invite) || has(Available) || has(UserNeutral) || has(Greeting) {
            offer(
                Slot::Invitation,
                AskTopic,
                if has(Invite) { 12 } else { 6 },
                "open_conversation",
            );
        }
        if negative {
            offer(Slot::Invitation, AskBurden, 8, "reported_difficulty");
            offer(Slot::Invitation, AskRelief, 9, "support");
            offer(Slot::Invitation, LeaveSpace, 10, "optional_support");
            offer(Slot::Invitation, Rest, 7, "pause");
        }
        if has(UserPositive) && !mixed {
            offer(Slot::Invitation, AskHighlight, 8, "positive_report");
        }
        if improving {
            offer(Slot::Invitation, AskChange, 10, "changed_valence");
        }
        if situation.is_some() {
            offer(Slot::Invitation, AskSituation, 14, "explicit_situation");
        }
    }
    choose(candidates, &frame, ctx)
}

fn choose(
    candidates: Vec<Candidate>,
    frame: &Frame<'_>,
    ctx: &Context<'_>,
) -> Option<(Vec<String>, Value)> {
    let mut q = Question::default();
    let mut slots = BTreeMap::<Slot, Vec<u32>>::new();
    let mut trace = vec![];
    for (i, c) in candidates.iter().enumerate() {
        let repeated = frame
            .say(c.action)
            .and_then(|line| ctx.turns.iter().position(|t| t.output.contains(&line)));
        let penalty = match repeated {
            Some(0) => 9,
            Some(1..=2) => 6,
            Some(_) => 3,
            None => 0,
        };
        q.worth.push((c.worth - penalty).max(0));
        trace.push(
            json!({"rank":i,"move":format!("{:?}",c.action),"slot":format!("{:?}",c.slot),
            "support":c.reason,"worth":c.worth,"repeat_cost":penalty,
            "repeated_episode":repeated.map(|i|&ctx.turns[i].record.digest)}),
        );
        let group = slots.entry(c.slot).or_default();
        q.apart.extend(group.iter().map(|rank| [*rank, i as u32]));
        group.push(i as u32);
    }
    q.one_of = slots.values().cloned().collect();
    for (i, c) in candidates.iter().enumerate() {
        if matches!(
            c.action,
            AskBurden | AskRelief | AskChange | AskHighlight | AskSituation | LeaveSpace
        ) {
            q.needs.push((i as u32, slots.get(&Slot::Report)?.clone()));
        }
        for (j, other) in candidates.iter().enumerate() {
            if (c.action == LeaveSpace && matches!(other.action, Listen | AffirmReport))
                || (c.action == AskSituation
                    && other.action == RecognizeSituation
                    && frame.report.is_some())
            {
                q.apart.push([i as u32, j as u32]);
            }
        }
    }
    let choice = q.choose(0, Limits::default().each).ok()?;
    if !choice.proved || !q.allows(&choice.taken) {
        return None;
    }
    let mut parts = vec![];
    for &rank in &choice.taken {
        if let Some(line) = frame.say(candidates[rank as usize].action) {
            if line.len() > 330 {
                return None;
            }
            parts.push(line);
        }
    }
    if parts.len() > 6 || parts.is_empty() {
        return None;
    }
    Some((
        parts,
        json!({"engine":"descent::Question","formal":frame.formal,"preferences":ctx.style.evidence,
        "candidates":trace,"worth":q.worth,"one_of":q.one_of,"apart":q.apart,"needs":q.needs,
        "selected":choice.taken,"best":choice.worth,"proved":choice.proved,"steps":choice.steps,
        "prior_report":ctx.report().map(|t|&t.record.digest)}),
    ))
}

// Read-only compatibility for records written before discourse move choice.
// Only the already verified actor graph may license an old wording. This
// function neither examines an unparsed input nor participates in planning.
pub(super) fn historical(act: &str, world: &Value) -> Option<Vec<String>> {
    let graph = &world["social_exchange"];
    if act == "social_repair" {
        return match graph["status"].as_str()? {
            "ambiguous_reciprocal_actor"=>Some(vec!["Tu veux parler de mon état, ou me comparer au sujet précédent ?".into()]),
            "conflicting_status"=>Some(vec!["J’entends plusieurs indications différentes sur ton état. Laquelle décrit ce que tu ressens maintenant ?".into()]),
            _=>None,
        };
    }
    if graph["status"] != "composed"
        || graph["strategy"]["formal"] != false
        || !graph["strategy"]["preferences"].as_array()?.is_empty()
    {
        return None;
    }
    let nodes = graph["nodes"].as_array()?;
    if nodes.iter().any(|n| {
        ![
            UserNegative,
            UserPositive,
            UserNeutral,
            PersonaState,
            Gratitude,
            Acknowledge,
        ]
        .iter()
        .any(|k| k.name() == n["kind"])
    }) {
        return None;
    }
    let has = |k: Kind| nodes.iter().any(|n| n["kind"] == k.name());
    let mut states = [UserNegative, UserPositive, UserNeutral]
        .into_iter()
        .filter(|k| has(*k));
    let state = states.next();
    if states.next().is_some() {
        return None;
    }
    let mut parts = vec![];
    if act == "social_continue" {
        if state == Some(UserNegative) {
            let source =
                nodes.iter().find(|n| n["kind"] == UserNegative.name())?["source"].as_str()?;
            parts.push(format!("Tu me dis « {source} ». Je t’écoute."));
            if has(PersonaState) {
                parts.push("De mon côté, je suis disponible.".into());
            }
        } else if has(PersonaState) && nodes.len() == 1 {
            parts.push("Je suis disponible pour discuter avec toi.".into());
        } else {
            return None;
        }
    } else if act == "social_exchange" {
        if state.is_none() && (!has(PersonaState) || nodes.len() < 2) {
            return None;
        }
        if !has(PersonaState) && graph["prior_episode"].is_null() {
            return None;
        }
        match state {
            Some(UserNegative) => parts.push("Je t’entends. Merci de me l’avoir dit.".into()),
            Some(UserPositive) => parts.push("Tant mieux !".into()),
            Some(UserNeutral) => parts.push(
                if nodes
                    .iter()
                    .any(|n| n["source"].as_str().is_some_and(|s| normal(s) == "ca va"))
                {
                    "Tant mieux, alors !"
                } else {
                    "Je t’entends, merci de me le dire."
                }
                .into(),
            ),
            None if has(Gratitude) => parts.push("Avec plaisir !".into()),
            _ => {}
        }
        if has(PersonaState) {
            parts.push("De mon côté, je suis là, prête à discuter avec toi.".into());
        }
        if has(UserNegative) {
            parts.push("Tu veux en parler, ou préfères-tu qu’on fasse autre chose ?".into());
        } else if state.is_some() && !has(PersonaState) {
            parts.push("Tu veux reprendre un sujet ou me raconter ta journée ?".into());
        }
    } else {
        return None;
    }
    Some(parts)
}
