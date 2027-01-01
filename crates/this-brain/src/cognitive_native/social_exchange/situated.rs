//! Dialogue dependencies and competing pragmatic intentions. The host can
//! witness who said what, and whether it asked a question. It cannot witness
//! a private feeling, the truth of a story or the cause of an emotion.
use super::*;
use crate::descent::{Limits, Question};
use Scene::*;
#[path = "moves.rs"]
mod moves;
use moves::{Move, Slot};

impl Kind {
    fn scene(self) -> Option<Scene> {
        if let Kind::Scene(s) = self {
            Some(s)
        } else {
            None
        }
    }
    fn account(self) -> bool {
        self.user()
            || self
                .scene()
                .is_some_and(|s| s.report() || matches!(s, Reason | Detail))
    }
    fn closed(self) -> bool {
        matches!(
            self,
            Kind::Decline | Kind::Farewell | Kind::Scene(Close | NewTopic | Pause)
        )
    }
}

#[derive(Clone, Copy)]
struct Mention<'a> {
    kind: Kind,
    source: &'a str,
    record: &'a Record,
}

#[derive(Default)]
struct Thread<'a> {
    prior: Vec<Mention<'a>>,
    prompt: Option<&'a Record>,
    listening: Option<&'a Record>,
    extended: bool,
    choice: Option<usize>,
    recent: Vec<(&'a Record, &'a str)>,
}

impl<'a> Thread<'a> {
    fn read(records: &'a [Record]) -> Self {
        let mut thread = Self::default();
        let mut expected = records.last().map(|r| r.seq);
        for r in records.iter().rev().take(6) {
            if Some(r.seq) != expected {
                break;
            }
            expected = r.seq.checked_sub(1);
            let super::Event::Episode {
                input, output, act, ..
            } = &r.body
            else {
                break;
            };
            if thread.recent.is_empty()
                && act == "social_repair"
                && output.starts_with("Quel passage reprendre, «")
            {
                thread.prompt = Some(r);
                thread.recent.push((r, output.as_str()));
                continue;
            }
            if !matches!(
                act.as_str(),
                "social_exchange"
                    | "social_continue"
                    | "social_recall"
                    | "social"
                    | "mood"
                    | "greeting"
            ) {
                break;
            }
            let source = discourse::greeting_prefix(input).1;
            let nodes = if matches!(act.as_str(), "greeting" | "social_recall") {
                vec![]
            } else if let Some(a) = lattice(source, true, true) {
                a.nodes
            } else {
                break;
            };
            if nodes.iter().any(|n| n.kind.closed()) {
                break;
            }
            if thread.recent.is_empty()
                && (output.ends_with('?') || normal(output).ends_with("ecoute"))
            {
                thread.prompt = Some(r);
            }
            if nodes.iter().any(|n| n.kind.scene() == Some(Support)) {
                thread.listening = Some(r);
            }
            thread.extended |= nodes.iter().any(|n| n.kind.scene().is_some());
            if thread.prior.is_empty() {
                thread
                    .prior
                    .extend(nodes.iter().filter(|n| n.kind.account()).map(|n| Mention {
                        kind: n.kind,
                        source: &source[n.lo..n.hi],
                        record: r,
                    }));
            }
            thread.recent.push((r, output.as_str()));
            if nodes.iter().any(|n| n.kind.scene() == Some(Disagree)) {
                break;
            }
        }
        thread
    }
}

struct Frame<'a> {
    text: &'a str,
    nodes: &'a [Node],
    thread: Thread<'a>,
    style: context::Style<'a>,
}

impl Frame<'_> {
    fn scene(&self, k: Scene) -> bool {
        self.has(Kind::Scene(k))
    }
    fn has(&self, k: Kind) -> bool {
        self.nodes.iter().any(|n| n.kind == k)
    }
    fn span(&self, n: &Node) -> &str {
        &self.text[n.lo..n.hi]
    }
    fn focus(&self) -> Option<&Node> {
        self.nodes
            .iter()
            .rev()
            .find(|n| {
                n.kind
                    .scene()
                    .is_some_and(|k| k.report() || matches!(k, Detail | Reason))
            })
            .or_else(|| self.nodes.iter().find(|n| n.kind.user()))
    }
    fn prior(&self) -> Option<Mention<'_>> {
        self.thread
            .prior
            .iter()
            .find(|m| !m.kind.user())
            .or_else(|| self.thread.prior.last())
            .copied()
    }
    fn formal(&self) -> bool {
        self.scene(Formal)
            || self.has(Kind::Formal)
            || !(self.scene(Informal) || self.has(Kind::Informal))
                && self
                    .style
                    .address
                    .unwrap_or_else(|| normal(self.text).split_whitespace().any(|w| w == "vous"))
    }
    fn no_question(&self) -> bool {
        self.scene(Silence)
            || self.has(Kind::NoQuestions)
            || self.style.no_questions && !self.scene(InviteQuestion)
            || self.scene(Support)
            || self.thread.listening.is_some() && !self.scene(Advice) && !self.scene(InviteQuestion)
    }
    fn short(&self) -> bool {
        self.scene(Shorten) || self.has(Kind::Brief) || self.style.brief && !self.scene(Expand)
    }
    fn conflict(&self) -> bool {
        (self.has(Kind::Formal) || self.scene(Formal))
            && (self.has(Kind::Informal) || self.scene(Informal))
            || self.scene(Support) && self.scene(Advice)
            || self.scene(InviteQuestion) && (self.scene(Silence) || self.has(Kind::NoQuestions))
            || self.scene(Expand) && (self.scene(Shorten) || self.has(Kind::Brief))
    }
}

// A deictic reaction or recall can have several antecedents in one turn.
// Reports form alternatives, not a bag in which the last word wins. Specific
// requests for an expressed worry restrict the witnesses to explicit cues.
fn reference(f: &mut Frame<'_>) -> Option<Value> {
    if !(f.scene(Reflection) || f.scene(Revisit) || f.scene(Advice))
        || f.focus().is_some()
        || f.thread.prior.is_empty()
    {
        return Some(Value::Null);
    }
    let wants_worry = normal(f.text)
        .split_whitespace()
        .any(|w| matches!(w, "inquiete" | "preoccupe" | "souci"));
    let matches = |m: &Mention<'_>| matches!(m.kind, Kind::Scene(Worry) | Kind::UserNegative);
    let restrict = wants_worry && f.thread.prior.iter().any(matches);
    let mut t = Theory::new();
    let mut options = vec![];
    let mut candidates = vec![];
    for (i, m) in f.thread.prior.iter().enumerate() {
        let select = t.claim(&format!("host_{i}")).ok()?;
        let source = t
            .claim(&format!("prior_{}_{}", &m.record.digest[..16], i))
            .ok()?;
        t.known(source).ok()?;
        t.implies(select, source).ok()?;
        let compatible =
            (!restrict || matches(m)) && f.thread.choice.is_none_or(|choice| choice == i);
        if !compatible {
            t.known(!select).ok()?;
        }
        options.push(select);
        candidates.push(json!({"index":i,"episode":m.record.digest,"source":m.source,"actor":"interlocutor","compatible":compatible}));
    }
    t.rule(resolve::Rule::exactly(1, options.clone())).ok()?;
    let result = t.resolve(
        &Query {
            why: options,
            ..Query::default()
        },
        resolve::Limits::DEFAULT,
    );
    if !result.known_holds() || !result.matches_theory(&t) {
        return None;
    }
    let proof = result.json(&t);
    let mut selected = None;
    for item in proof["why"].as_array()? {
        if item["verdict"] == "follows" {
            let i = item["literal"]
                .as_str()?
                .strip_prefix("host_")?
                .parse::<usize>()
                .ok()?;
            if selected.replace(i).is_some() {
                return None;
            }
        }
    }
    if let Some(i) = selected {
        let m = *f.thread.prior.get(i)?;
        f.thread.prior = vec![m];
    } else {
        f.thread.prior.retain(|m| !restrict || matches(m));
    }
    Some(
        json!({"candidates":candidates,"selected":selected,"proof":proof,"authority":false,
        "answer_to":f.thread.choice.and(f.thread.prompt.map(|r|&r.digest))}),
    )
}

// One proof obligation per exact span. A dependent reply is licensed by a
// question actually asked, or by an explicit account. Distinct possible hosts
// remain distinct. The winning host must follow, never merely be satisfiable.
fn bind(f: &Frame<'_>) -> Option<(Value, Vec<Value>)> {
    let mut t = Theory::new();
    let mut ids = Vec::new();
    let mut why = Vec::new();
    let mut evidence = Vec::new();
    for (i, n) in f.nodes.iter().enumerate() {
        let h = hash(&(f.text, n.lo, n.hi, n.kind.name())).ok()?;
        let span = t.claim(&format!("source_{i}_{}", &h[..16])).ok()?;
        t.known(span).ok()?;
        ids.push(span);
    }
    for (i, n) in f.nodes.iter().enumerate() {
        let mut deps = vec![];
        let mut supports = vec![ids[i]];
        let relation = n.kind.scene();
        let dependent =
            relation.is_some_and(Scene::dependent) || n.ellipsis || n.kind == Kind::Situation;
        if dependent {
            let must_answer = matches!(relation, Some(Confirm | Detail | Disagree));
            let current = f.nodes[..i].iter().rposition(|other| other.kind.account());
            let earlier = f.prior().map(|m| m.record);
            let mut candidates = vec![];
            if let Some(j) = current.filter(|_| !must_answer) {
                candidates.push((ids[j], json!({"span":j,"relation":"elaboration"})));
            }
            if candidates.is_empty() {
                let prompt = f.thread.prompt;
                let choices = [
                    (
                        "answers",
                        prompt,
                        must_answer || earlier.is_none() && relation == Some(Reason),
                    ),
                    (
                        "continues",
                        earlier,
                        !must_answer || relation == Some(Disagree) && prompt.is_none(),
                    ),
                ];
                for (why, record, allowed) in choices {
                    if let Some(r) = record.filter(|_| allowed) {
                        let source = t.claim(&format!("episode_{}", &r.digest[..20])).ok()?;
                        t.known(source).ok()?;
                        candidates.push((source, json!({"episode":r.digest,"relation":why})));
                    }
                }
            }
            if candidates.is_empty() {
                return None;
            }
            for (host, dependency) in candidates {
                deps.push(dependency);
                supports.push(host);
            }
        }
        let obligation = t.claim(&format!("act_{i}_{}", n.kind.name())).ok()?;
        t.rule(resolve::Rule::when(supports).then([obligation]))
            .ok()?;
        why.push(obligation);
        evidence.push(json!({"id":i,"kind":n.kind.name(),"actor":n.kind.actor(),
            "source":f.span(n),"byte_start":n.lo,"byte_end":n.hi,"depends_on":deps,"authority":false}));
    }
    let report = t.resolve(
        &Query {
            why,
            ..Query::default()
        },
        resolve::Limits::DEFAULT,
    );
    if !report.known_holds() || !report.matches_theory(&t) {
        return None;
    }
    let proof = report.json(&t);
    if proof["why"]
        .as_array()?
        .iter()
        .any(|q| q["verdict"] != "follows")
    {
        return None;
    }
    Some((proof, evidence))
}

#[derive(Clone, Copy)]
struct OptionMove {
    slot: Slot,
    action: Move,
    score: i64,
    reason: &'static str,
}

fn select(f: &Frame<'_>, options: Vec<OptionMove>) -> Option<(Vec<Move>, Value)> {
    let mut q = Question::default();
    let mut groups = BTreeMap::<Slot, Vec<u32>>::new();
    let mut trace = vec![];
    for (i, c) in options.iter().enumerate() {
        let rank = i as u32;
        let group = groups.entry(c.slot).or_default();
        q.apart.extend(group.iter().map(|j| [*j, rank]));
        group.push(rank);
        let repetition = c.action.say(f).and_then(|line| {
            f.thread
                .recent
                .iter()
                .enumerate()
                .find(|(_, (_, o))| o.contains(&line))
        });
        let penalty = match repetition {
            Some((0, _)) => 14,
            Some((1..=2, _)) => 9,
            Some(_) => 5,
            None => 0,
        };
        q.worth.push((c.score - penalty).max(0));
        trace.push(
            json!({"rank":rank,"slot":format!("{:?}",c.slot),"move":format!("{:?}",c.action),
            "support":c.reason,"worth":c.score,"repeat_cost":penalty,
            "repeated_episode":repetition.map(|(_, (r,_))|&r.digest)}),
        );
    }
    q.one_of = groups.values().cloned().collect();
    for (i, c) in options.iter().enumerate() {
        for (j, p) in options.iter().enumerate() {
            if i < j && c.slot != p.slot && !moves::compatible(c.action, p.action) {
                q.apart.push([i as u32, j as u32]);
            }
        }
        if let Some(hosts) = moves::requires(c.action) {
            q.needs.push((
                i as u32,
                options
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| hosts.contains(&r.action))
                    .map(|(j, _)| j as u32)
                    .collect(),
            ));
        }
    }
    let answer = q.choose(0, Limits::default().each).ok()?;
    if !answer.proved || !q.allows(&answer.taken) {
        return None;
    }
    let mut selected = answer
        .taken
        .iter()
        .map(|&i| options[i as usize])
        .collect::<Vec<_>>();
    selected.sort_by_key(|x| x.slot);
    let actions = selected.iter().map(|x| x.action).collect::<Vec<_>>();
    let proof = json!({"engine":"descent::Question","formal":f.formal(),"preferences":f.style.evidence,
        "candidates":trace,"worth":q.worth,"one_of":q.one_of,"apart":q.apart,"needs":q.needs,
        "selected":answer.taken,"best":answer.worth,"proved":answer.proved,"steps":answer.steps,
        "prior_report":f.prior().map(|m|&m.record.digest),"prompt":f.thread.prompt.map(|r|&r.digest),
        "listening":f.thread.listening.map(|r|&r.digest)});
    Some((actions, proof))
}

fn choice_question(first: &str, second: &str) -> String {
    format!(
        "Quel passage reprendre, « {} » ou « {} » ?",
        first.chars().take(55).collect::<String>(),
        second.chars().take(55).collect::<String>()
    )
}

pub(super) fn plan(text: &str, records: &[Record]) -> Option<Plan> {
    if context_core::topic_shift(&normal(text)) {
        return None;
    }
    let mut a = lattice(text, true, true)?;
    let new = a.nodes.iter().any(|n| n.kind.scene().is_some());
    if !new
        && !a.nodes.iter().any(|n| {
            n.kind.user()
                || n.ellipsis
                || matches!(
                    n.kind,
                    Kind::Acknowledge | Kind::Decline | Kind::Invite | Kind::Situation
                )
        })
    {
        return None;
    }
    let mut thread = Thread::read(records);
    if let Some((_, question)) = thread
        .recent
        .first()
        .filter(|(r, _)| matches!(&r.body,super::Event::Episode{act,..} if act=="social_repair"))
    {
        let [a1, b1] = thread.prior.as_slice() else {
            return None;
        };
        if *question != choice_question(a1.source, b1.source) {
            return None;
        }
        thread.choice = match normal(text).as_str() {
            "le premier" | "la premiere" => Some(0),
            "le deuxieme" | "la deuxieme" | "le second" | "la seconde" => Some(1),
            _ => None,
        };
        if thread.choice.is_some() && a.nodes.len() == 1 {
            a.nodes[0].kind = Kind::Scene(Revisit);
        }
    }
    if !new && !thread.extended {
        return None;
    }
    if !thread.extended
        && a.nodes.iter().any(|n| n.kind.scene() == Some(Revisit))
        && super::follow(text, records).is_some()
    {
        return None;
    }
    if a.nodes.len() > 10
        || a.nodes.iter().any(|n| {
            n.hi - n.lo > 204 || matches!(n.kind, Kind::Taste | Kind::Residence | Kind::PersonaName)
        })
    {
        return None;
    }
    if speech_admission::admit(text, question_text(text))
        .is_some_and(|s| s != speech_admission::Scope::Gratitude)
    {
        return None;
    }
    let mut f = Frame {
        text,
        nodes: &a.nodes,
        thread,
        style: context::Style::read(records),
    };
    let reference = reference(&mut f)?;
    if !reference.is_null() && reference["selected"].is_null() {
        let parts = if f.no_question() {
            vec!["Plusieurs passages sont possibles. Je ne sais pas lequel reprendre.".into()]
        } else if let [a, b] = f.thread.prior.as_slice() {
            let question = choice_question(a.source, b.source);
            if question.len() > 330 {
                return None;
            }
            vec![question]
        } else {
            vec!["De quel moment du récit s’agit-il ?".into()]
        };
        return Some(Plan {
            parts,
            act: "social_repair",
            proof: json!({"social_exchange":{"status":"ambiguous_report","reference":reference,"authority":false,"fact_mutation":false}}),
        });
    }
    let (proof, receipts) = bind(&f)?;
    let (actions, strategy) = select(&f, moves::propose(&f))?;
    let parts = actions.iter().filter_map(|m| m.say(&f)).collect::<Vec<_>>();
    if parts.is_empty() || parts.len() > 6 || parts.iter().any(|s| s.len() > 330) {
        return None;
    }
    let origin = f
        .prior()
        .map(|m| m.record)
        .or(f.thread.prompt)
        .map(|r| &r.digest);
    let (act, status) = if f.conflict() {
        ("social_repair", "conflicting_requests")
    } else if f.scene(Revisit) {
        ("social_recall", "attributed_recall")
    } else if !f
        .nodes
        .iter()
        .any(|n| context::preference_kind(n.kind).is_some())
        && f.nodes
            .iter()
            .any(|n| n.kind.scene().is_some_and(Scene::dependent))
        && !f
            .nodes
            .iter()
            .any(|n| n.kind.scene().is_some_and(Scene::report))
        && origin.is_some()
    {
        ("social_continue", "continuation")
    } else {
        ("social_exchange", "composed")
    };
    let mut world = json!({"schema":"social-act-graph/2","social_exchange":{
        "status":status,"prior_episode":origin,"nodes":receipts,"proof":proof,"reference":reference,
        "strategy":strategy,"candidate_visits":a.visits,"token_count":a.token_count,
        "scope":"reported experience; private state and causal links unverified",
        "authority":false,"fact_mutation":false,"external_effects":false}});
    if act == "social_continue" || act == "social_recall" {
        world["social_continuity"] = json!({"prior_episode":origin,"authority":false,
            "fact_mutation":false,"actor":"interlocutor"});
    }
    Some(Plan {
        act,
        parts,
        proof: world,
    })
}
