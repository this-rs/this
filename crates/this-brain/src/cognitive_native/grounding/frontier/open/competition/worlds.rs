//! Resolve the observable effect of a scoped request *before* committing
//! to one event. The hypotheses are local, their sources are journal ids.
use super::*;
mod coverage;
pub(super) use coverage::cover;
mod prove;
mod query;
mod revise;
use prove::{Branch, Verdicts, prove};

struct Outcome {
    mode: Mode,
    operation: &'static str,
    reply: String,
    proof: Verdicts,
    projection: Projection,
    support: BTreeSet<usize>,
    domain: Vec<reference::Binding>,
    focus: Option<reference::Binding>,
}
impl Outcome {
    fn new(mode: Mode, operation: &'static str, reply: impl Into<String>, proof: Verdicts) -> Self {
        Self {
            mode,
            operation,
            reply: reply.into(),
            proof,
            projection: Projection::default(),
            support: BTreeSet::new(),
            domain: vec![],
            focus: None,
        }
    }
    fn hold(proof: Verdicts) -> Self {
        let mut o = Self::new(
            Mode::Abstain,
            "hold_effect",
            "Je ne peux pas établir cette information pour ce que tu demandes.",
            proof,
        );
        o.projection.admitted_end = Some(0);
        o
    }
    fn using(mut self, rows: &[&Entry]) -> Self {
        for row in rows {
            self.support.insert(row.witness);
            self.projection
                .dependencies
                .extend(row.observation.iter().cloned());
        }
        self
    }
    fn ask(v: &View<'_>, rows: &[&Entry], proof: Verdicts) -> Self {
        if rows.len() < 2 || rows.len() > prove::MAX {
            return Self::hold(proof);
        }
        let names = rows
            .iter()
            .map(|r| realize::article(&r.edge.subject))
            .collect::<Vec<_>>();
        let mut o = Self::new(
            Mode::Ask,
            "separate_effects",
            format!("Tu parles de {} ?", names.join(" ou ")),
            proof,
        )
        .using(rows);
        o.domain = rows.iter().map(|r| r.link(v)).collect();
        o
    }
    fn finish(mut self, v: &View<'_>, h: &Timeline) -> Option<Plan> {
        let certain = self.proof.certain.is_some();
        if matches!(self.mode, Mode::Read | Mode::Tell | Mode::Revise) && !certain {
            return None;
        }
        let mut idea = Idea::new(self.operation, self.mode, self.support.first().copied(), 1);
        for &idx in &self.support {
            idea = idea.via(idx);
            self.projection
                .dependencies
                .push(v.prior.get(idx)?.id.clone());
        }
        if let Some(b) = &self.focus {
            idea = idea.slot("target", &b.target).slot("key", b.key.as_ref()?);
        }
        if let Some(ref effect) = self.proof.certain {
            idea = idea.slot("effect", effect).signal("checked_effect", 4);
        }
        // Descent enforces the evidence dependencies. The competing bindings,
        // including excluded ones, are recorded in the checked theory below.
        let mut options = vec![idea];
        if certain {
            options.push(Idea::new("defer_effect", Mode::Abstain, None, 1));
        }
        let (chosen, mut trace) = choose::solve(v, options)?;
        if chosen.kind != self.operation {
            return None;
        }
        let mut refs = reference::references(&trace).ok()?;
        refs.domain.clone_from(&self.domain);
        refs.presented = self.domain;
        let mut changes = vec![];
        if !self.projection.edges.is_empty() {
            update::commit(v, h, &mut self.projection, &mut changes, true)?;
        }
        self.projection.dependencies.sort();
        self.projection.dependencies.dedup();
        let act = match self.mode {
            Mode::Ask => "grounding_v10_ask",
            Mode::Read => "grounding_v10_recall",
            Mode::Tell => "grounding_v10_listen",
            Mode::Revise => "grounding_v10_revise",
            Mode::Abstain => "grounding_v10_reserve",
            Mode::Propose => return None,
        };
        if v.formal {
            self.reply = episode::polite(self.reply)
        }
        if self.reply.len() > 1000 || self.reply.is_empty() {
            return None;
        }
        trace["source_bytes"] = json!(v.now.text.len());
        trace["effects"] = self.proof.trace;
        let sel = &trace["selection"];
        let decision = json!({"kind":"native_descent_choose","selected":act,"steps":sel["steps"],"scales":sel["scales"],"candidates":sel["candidates"],"interpretation":sel});
        let proof = json!({"schema":"this-discourse/10","authority":false,"local_only":true,
            "basis":"speaker_and_observation","writes":changes.len(),
            "window":v.prior.iter().map(|t|json!({"event":t.id,"act":t.act})).collect::<Vec<_>>(),
            "references":refs,"projection":self.projection,"interpretation":trace});
        Some(Plan {
            act,
            parts: vec![self.reply],
            focus: None,
            changes,
            proof,
            decision,
        })
    }
}
fn selected(t: &Turn, row: &Entry) -> bool {
    if row.edge.subject == "toi" {
        t.has(&["moi", "je", "j", "mon", "ma", "mes"])
    } else {
        cues::mentions(t, &row.edge.subject)
    }
}

pub(super) fn resolve_turn(
    v: &View<'_>,
    h: &Timeline,
    records: &[Record],
    coverage: bool,
) -> Option<Plan> {
    let t = &v.now;
    // The effect proof needs a complete local interval. Sparse archive
    // selections keep their own admission contract.
    if records
        .windows(2)
        .rev()
        .take(96)
        .any(|w| w[0].seq.checked_add(1) != Some(w[1].seq))
    {
        return None;
    }
    let out = if t.question || t.text.contains('?') {
        query::read(v, h, coverage)
    } else if !cues::unasserted(t)
        && !t.has(&[
            "il semble",
            "je suppose",
            "a raconte",
            "on m a dit",
            "pas encore",
            "ne change rien",
            "a entendu",
            "j ai cru",
            "ce serait",
            "apparemment",
            "raconte que",
            "dit que",
            "affirme que",
            "exemple",
            "annulee",
            "sans certitude",
        ])
    {
        revise::interpret(v, h, coverage)
    } else {
        None
    }?;
    out.finish(v, h)
        .or_else(|| Outcome::hold(Verdicts::unresolved()).finish(v, h))
}
