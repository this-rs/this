//! Bounded archive/capsule witness over original Record and Memory types.
//! No production cap removal. Host must authenticate a CAS-approved head;
//! this module cannot authenticate a user or perform an effect. Only the
//! explicitly qualified event subset is admissible in this experiment.
use super::*;
#[cfg(test)]
use std::time::Instant;
const MAX_CAPSULE_RECORDS: usize = 64;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Bucket {
    key: String,
    seq: Vec<usize>,
    dependencies: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Inclusion {
    index: usize,
    count: usize,
    siblings: Vec<String>,
}
#[derive(Clone, Debug)]
struct Merkle {
    levels: Vec<Vec<String>>,
}
impl Merkle {
    fn new(leaves: Vec<String>) -> Result<Self> {
        if leaves.is_empty() {
            return Err("index vide".into());
        }
        let mut levels = vec![leaves];
        while levels.last().unwrap().len() > 1 {
            let v = levels
                .last()
                .unwrap()
                .chunks(2)
                .map(|p| node_hash(&p[0], p.get(1).unwrap_or(&p[0])))
                .collect::<Result<Vec<_>>>()?;
            levels.push(v)
        }
        Ok(Self { levels })
    }
    /// Update only the affected branch. Append does not rehash earlier records.
    fn append(&mut self, leaf: String) -> Result<usize> {
        let i = self.levels[0].len();
        self.levels[0].push(leaf);
        self.rehash(i)
    }
    fn set(&mut self, i: usize, leaf: String) -> Result<usize> {
        if i >= self.levels[0].len() {
            return Err("feuille absente".into());
        }
        self.levels[0][i] = leaf;
        self.rehash(i)
    }
    fn rehash(&mut self, mut index: usize) -> Result<usize> {
        let mut depth = 0;
        let mut hashes = 0;
        while self.levels[depth].len() > 1 {
            let at = index / 2;
            let row = &self.levels[depth];
            let a = &row[at * 2];
            let b = row.get(at * 2 + 1).unwrap_or(a);
            let h = node_hash(a, b)?;
            hashes += 1;
            depth += 1;
            if self.levels.len() == depth {
                self.levels.push(vec![h]);
            } else if self.levels[depth].len() == at {
                self.levels[depth].push(h);
            } else if self.levels[depth].len() > at {
                self.levels[depth][at] = h;
            } else {
                return Err("arbre incohérent".into());
            }
            index = at;
        }
        Ok(hashes)
    }
    fn root(&self) -> String {
        self.levels.last().unwrap()[0].clone()
    }
    fn inclusion(&self, index: usize) -> Result<Inclusion> {
        let count = self.levels[0].len();
        if index >= count {
            return Err("indice absent".into());
        }
        let mut i = index;
        let mut siblings = vec![];
        for level in &self.levels[..self.levels.len() - 1] {
            let k = if i % 2 == 0 {
                (i + 1).min(level.len() - 1)
            } else {
                i - 1
            };
            siblings.push(level[k].clone());
            i /= 2
        }
        Ok(Inclusion {
            index,
            count,
            siblings,
        })
    }
}
fn node_hash(a: &str, b: &str) -> Result<String> {
    hash(&("context-tree-node/v1", a, b))
}
fn leaf_hash<T: Serialize>(kind: &str, x: &T) -> Result<String> {
    hash(&("context-tree-leaf/v1", kind, x))
}
fn check_leaf(leaf: String, p: &Inclusion, root: &str) -> Result<bool> {
    if p.count == 0 || p.index >= p.count || p.siblings.len() > 32 {
        return Ok(false);
    }
    let mut v = leaf;
    let mut n = p.count;
    let mut i = p.index;
    let mut used = 0;
    while n > 1 {
        let s = p.siblings.get(used).ok_or("branche incomplète")?;
        if i % 2 == 0 && i + 1 == n && s != &v {
            return Ok(false);
        }
        v = if i % 2 == 0 {
            node_hash(&v, s)?
        } else {
            node_hash(s, &v)?
        };
        i /= 2;
        n = n.div_ceil(2);
        used += 1
    }
    Ok(used == p.siblings.len() && v == root)
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Head {
    pub(super) schema: String,
    pub(super) scope: String,
    pub(super) context_epoch: u64,
    pub(super) version: usize,
    pub(super) archive_head: String,
    pub(super) records_root: String,
    pub(super) index_root: String,
    pub(super) buckets: usize,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Entry {
    record: Record,
    proof: Inclusion,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct IndexEntry {
    bucket: Bucket,
    proof: Inclusion,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Resume {
    schema: String,
    scope: String,
    context_epoch: u64,
    expected_version: usize,
    observed_version: usize,
    loaded_ranges: Vec<[usize; 2]>,
    required_ranges: Vec<[usize; 2]>,
    head: Head,
    subject: String,
    entries: Vec<Entry>,
    index: Vec<IndexEntry>,
}
// The index root, not an untrusted version tag, determines the layout.
// Open older heads verbatim. Only a committed delta upgrades their edges.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Layout {
    Legacy,
    Episodes,
    Linked,
}

#[derive(Default)]
struct Archive {
    records: Vec<Record>,
    by_digest: BTreeMap<String, usize>,
    subjects: BTreeMap<String, BTreeSet<usize>>,
    active: BTreeSet<String>,
    pending: BTreeMap<String, String>,
    // Derived only from validated Directive + Episode pairs. Archives from
    // before directive support keep exactly their old frontier and head.
    goal_start: Option<usize>,
    latest_shift: Option<usize>,
    // Derived in memory on open. Counts may veto incomplete calculations,
    // never serve as unproved values for an answer.
    active_fields: BTreeMap<&'static str, usize>,
}
fn keys(body: &Event) -> Vec<String> {
    match body {
        Event::Observation { prop, .. } => vec![format!("knowledge/{}", normal(&prop.subject))],
        Event::Rule {
            premise,
            conclusion,
            ..
        } => vec![
            format!("knowledge/{}", normal(&premise.subject)),
            format!("knowledge/{}", normal(&conclusion.subject)),
        ],
        _ => vec![],
    }
}
fn event_keys(
    body: &Event,
    records: &[Record],
    by_digest: &BTreeMap<String, usize>,
) -> Result<Vec<String>> {
    if let Event::Retract { target, .. } = body {
        let i = *by_digest.get(target).ok_or("cible orpheline")?;
        return Ok(keys(&records[i].body));
    }
    Ok(keys(body))
}
impl Archive {
    /// Validate new goal writes on append and on cold reopen. Never renumber
    /// the records: the preceding Episode anchors the first directive digest.
    fn admit_goal_episode(
        &mut self,
        input: &str,
        output: &str,
        act: &str,
        focus: &Option<Prop>,
    ) -> Result<()> {
        let end = self.records.len();
        let mut start = end;
        while start > 0 && matches!(self.records[start - 1].body, Event::Directive { .. }) {
            start -= 1;
        }
        let root = matches!(
            act,
            "project_plan" | "composite_goal" | "multi_goal_dispatch"
        );
        let continuation = matches!(
            act,
            "goal_change" | "goal_ask" | "goal_simulate" | "goal_continue"
        );
        if start == end && !(self.goal_start.is_some() && (act == "goal_revision" || continuation))
        {
            if !goal_revision::context_preserved(act) {
                self.goal_start = None;
            }
            return Ok(());
        }
        let (_, text) = discourse::greeting_prefix(input);
        if speech_admission::admit(text, question_text(text))
            .is_some_and(|scope| scope != speech_admission::Scope::Gratitude)
        {
            return Err("objectif hors portée de la déclaration".into());
        }
        let first = if root {
            // Goal initiation is self-contained except for a possible social
            // reply to the immediately preceding turn and the chain link.
            start.saturating_sub(1)
        } else {
            self.goal_start.ok_or("révision sans objectif actif")?
        };
        let before = &self.records[first..];
        match act {
            "project_plan" if end - start == 1 => {
                project_dialogue::verify_episode(input, output, act, focus, before)?
            }
            "composite_goal" => goal_graph::verify_episode(input, output, act, focus, before)?,
            "multi_goal_dispatch" => {
                act_dispatch::verify_episode(input, output, act, focus, before)?
            }
            "goal_revision"
                if start == end
                    || (end - start == 1
                        && matches!(&self.records[start].body,Event::Directive {directive} if directive.kind == "constraint")) =>
            {
                goal_revision::verify_episode(input, output, act, focus, before)?
            }
            _ if continuation && end - start == usize::from(act == "goal_change") => {
                goal_revision::continuation::verify_episode(input, output, act, focus, before)?
            }
            _ => return Err("directive sans épisode de projet correspondant".into()),
        }
        self.goal_start = Some(first);
        Ok(())
    }
    fn import(old: &[Record]) -> Result<Self> {
        verify(old)?;
        let mut a = Self::default();
        for r in old {
            a.insert(r.clone())?;
        }
        Ok(a)
    }
    fn append(&mut self, body: Event) -> Result<()> {
        let p = self
            .records
            .last()
            .map(|r| r.digest.clone())
            .unwrap_or_default();
        let r = record(
            self.records
                .len()
                .try_into()
                .map_err(|_| "séquence débordée")?,
            p,
            body,
        )?;
        self.insert(r)
    }
    fn insert(&mut self, r: Record) -> Result<()> {
        let prev = self
            .records
            .last()
            .map(|r| r.digest.clone())
            .unwrap_or_default();
        if r.seq as usize != self.records.len()
            || r.previous != prev
            || record(r.seq, prev, r.body.clone())?.digest != r.digest
        {
            return Err("chaîne archive invalide".into());
        }
        if matches!(
            self.records.last().map(|r| &r.body),
            Some(Event::Directive { .. })
        ) && !matches!(r.body, Event::Directive { .. } | Event::Episode { .. })
        {
            return Err("directive orpheline".into());
        }
        match &r.body {
            Event::Directive { directive }
                if matches!(directive.kind.as_str(), "interest" | "constraint") =>
            {
                discourse::validate(directive)?;
                if self.records.last().is_some_and(|r| {
                    !matches!(r.body, Event::Directive { .. } | Event::Episode { .. })
                }) {
                    return Err("tour précédent incomplet".into());
                }
            }
            Event::OpenQuestion { topic, source }
                if !topic.trim().is_empty() && topic.len() <= 600 && source.len() <= 1024 => {}
            Event::Observation { prop, source, .. } if prop.valid() && source.len() <= 1024 => {
                *self
                    .active_fields
                    .entry(grounding::field(&prop.predicate))
                    .or_default() += 1;
                self.active.insert(r.digest.clone());
            }
            Event::Rule {
                premise,
                conclusion,
                source,
                ..
            } if premise.valid() && conclusion.valid() && source.len() <= 1024 => {
                self.active.insert(r.digest.clone());
            }
            Event::Retract { target, source }
                if source.len() <= 1024 && self.active.contains(target) =>
            {
                if let Event::Observation { prop, .. } = &self.records[self.by_digest[target]].body
                {
                    let n = self
                        .active_fields
                        .get_mut(grounding::field(&prop.predicate))
                        .ok_or("compteur de faits absent")?;
                    *n = n.checked_sub(1).ok_or("compteur de faits incohérent")?;
                }
                self.active.remove(target);
            }
            Event::Episode {
                reading,
                input,
                output,
                act,
                focus,
            } if input.len() <= 1024 && output.len() <= 4000 => {
                if act.starts_with("grounding_v6_")
                    || act.starts_with("grounding_v7_")
                    || act.starts_with("grounding_v8_")
                    || act.starts_with("grounding_v9_")
                    || act.starts_with("grounding_v10_")
                    || act.starts_with("grounding_v11_")
                    || act.starts_with("grounding_v12_")
                {
                    // The capsule may omit a competing root. Before publishing
                    // a reference, require the same binding on the full prefix.
                    grounding::verify_episode(
                        input,
                        output,
                        act,
                        focus,
                        reading.as_deref(),
                        &self.records,
                    )?;
                } else if act.starts_with("grounding_v5_") != reading.is_some()
                    || reading.as_ref().is_some_and(|r| r.has_references())
                {
                    return Err("lecture absente ou inattendue".into());
                }
                if let Some(link) = reading {
                    link.check(&self.records)?;
                }
                self.admit_goal_episode(input, output, act, focus)?;
                if act == "context_shift" {
                    self.latest_shift = Some(self.records.len());
                }
            }
            Event::ResearchRequest { request } => {
                research::validate_request(request)?;
                if self.pending.contains_key(&request.id) {
                    return Err("requête dupliquée".into());
                }
                self.pending
                    .insert(request.id.clone(), request.query.clone());
            }
            Event::ResearchResult {
                request_id,
                query,
                sources,
                received_at,
            } => {
                research::validate_sources(sources)?;
                if self.pending.get(request_id) != Some(query) || received_at.len() > 64 {
                    return Err("résultat non corrélé".into());
                }
                self.pending.remove(request_id);
            }
            Event::ContextConfirmation {
                research_digest,
                query,
            } => {
                let i = *self
                    .by_digest
                    .get(research_digest)
                    .ok_or("source absente")?;
                if !matches!(&self.records[i].body,Event::ResearchResult{query:q,sources,..}if q==query&&!sources.is_empty())
                {
                    return Err("confirmation sans source".into());
                }
            }
            Event::ContextConfirmationAnswer { target, .. } => {
                if pending_confirmation(&self.records).map(|(r, _, _)| r.digest.as_str())
                    != Some(target.as_str())
                {
                    return Err("confirmation déjà consommée ou périmée".into());
                }
            }
            _ => return Err("event hors domaine archive expérimentale".into()),
        }
        if !matches!(
            r.body,
            Event::Directive { .. }
                | Event::Episode { .. }
                | Event::Observation { .. }
                | Event::Retract { .. }
                | Event::OpenQuestion { .. }
        ) {
            self.goal_start = None;
        }
        let i = self.records.len();
        for k in event_keys(&r.body, &self.records, &self.by_digest)? {
            self.subjects.entry(k).or_default().insert(i);
        }
        self.by_digest.insert(r.digest.clone(), i);
        self.records.push(r);
        Ok(())
    }
    // Reconstruct only the historical index on already admitted records.
    // bdd00f2 ended goals on observations and did not store open questions.
    // Keep this allowlist independent from evolving live dialogue policies.
    fn legacy_goal_start(&self) -> Result<Option<usize>> {
        let mut first = None;
        let mut directive_start = None;
        for (i, record) in self.records.iter().enumerate() {
            match &record.body {
                Event::OpenQuestion { .. } => return Err("question hors ancien index".into()),
                Event::Directive { .. } => {
                    directive_start.get_or_insert(i);
                }
                Event::Episode { act, .. } => {
                    let start = directive_start.take();
                    if let Some(start) = start {
                        if matches!(
                            act.as_str(),
                            "project_plan" | "composite_goal" | "multi_goal_dispatch"
                        ) {
                            first = Some(start.saturating_sub(1));
                        } else if first.is_none() {
                            return Err("révision hors ancien index".into());
                        }
                    } else if !matches!(
                        act.as_str(),
                        "goal_revision"
                            | "goal_revision_read"
                            | "goal_revision_repair"
                            | "goal_revision_proposal"
                            | "goal_spec_query"
                            | "multi_goal_memory"
                            | "composite_goal_memory"
                            | "project_followup"
                            | "project_memory"
                            | "social_exchange"
                            | "social"
                            | "greeting"
                            | "mood"
                            | "scope_declined"
                            | "scope_reported"
                            | "scope_mention"
                            | "scope_unresolved"
                            | "scope_hypothetical"
                            | "social_recall"
                            | "social_continue"
                            | "self_model"
                            | "self_model_typed"
                            | "goal_change"
                            | "goal_continue"
                            | "goal_simulate"
                            | "goal_ask"
                    ) {
                        first = None;
                    }
                }
                _ => first = None,
            }
        }
        Ok(first)
    }
    fn extend_frontier(
        &self,
        front: &mut BTreeSet<usize>,
        dependencies: &mut BTreeSet<String>,
        linked: bool,
    ) -> Result<()> {
        // Sparse subject buckets may contain older observations. Keep the
        // latest topic boundary even when it predates the recent window.
        if let Some(i) = self.latest_shift {
            front.insert(i);
        }
        // Keep the exact roots of concurrent questions and their original
        // subject buckets, even when the conversational tail is all social.
        for (index, versions) in grounding::frontier::dependencies(&self.records) {
            front.insert(index);
            for version in versions {
                if let Some(&j) = self.by_digest.get(version) {
                    dependencies.extend(keys(&self.records[j].body));
                }
            }
        }
        // The historical episode layout only included the extended
        // dialogue window after a stored reading existed.
        let recent = self.records.iter().enumerate().rev().take(96);
        let has_reading = recent.clone().any(|(_, r)| {
            matches!(
                &r.body,
                Event::Episode {
                    reading: Some(_),
                    ..
                }
            )
        });
        if has_reading || linked {
            let mut seen = 0;
            for (i, r) in recent {
                if let Event::Episode { act, .. } = &r.body {
                    // A fresh project uses its predecessor as a digest
                    // anchor only. Do not import an unrelated older graph
                    // into the project budget in the absence of a reading.
                    if act == "context_shift"
                        || (!has_reading && self.goal_start.is_some_and(|first| i <= first))
                    {
                        break;
                    }
                    // Even before the first stored reading an observation
                    // can supply the missing argument of a correction.
                    let direct = matches!(act.as_str(), "observe" | "rule");
                    if has_reading || (linked && direct) {
                        front.insert(i);
                        if linked && (direct || act.starts_with("grounding_")) {
                            self.source_keys(i, dependencies)?;
                        }
                    }
                    if !act.starts_with("scope_")
                        && !act.starts_with("research_")
                        && !act.starts_with("avatar_")
                        && !act.starts_with("document_")
                    {
                        seen += 1;
                    }
                    if seen >= 24 {
                        break;
                    }
                }
            }
        }
        // Grounded turns close over subject buckets, including tombstones.
        let mut seen = 0;
        for (i, r) in self.records.iter().enumerate().rev().take(32) {
            match &r.body {
                Event::OpenQuestion { .. } => {
                    front.insert(i);
                }
                Event::Episode {
                    act,
                    focus: Some(p),
                    ..
                } if act == "observe"
                    && p.subject == "toi"
                    && matches!(p.predicate.as_str(), "nom" | "habite" | "aime") =>
                {
                    dependencies.insert("knowledge/toi".into());
                    front.insert(i);
                }
                Event::Episode { act, .. } if act.starts_with("grounding_") => {
                    front.insert(i);
                    for previous in self.records[..i]
                        .iter()
                        .rev()
                        .take_while(|r| !matches!(r.body, Event::Episode { .. }))
                    {
                        dependencies.extend(keys(&previous.body));
                        if matches!(
                            previous.body,
                            Event::Retract { .. } | Event::OpenQuestion { .. }
                        ) {
                            front.insert(previous.seq as usize);
                        }
                    }
                    seen += 1;
                    if seen >= 8 {
                        break;
                    }
                }
                _ => {}
            }
        }
        // A social continuation can refer to an earlier turn across a
        // short interruption. Keep the bounded contiguous run it consumes,
        // along with explicitly declared address preferences.
        for (i, r) in self.records.iter().enumerate().rev().take(6) {
            if matches!(&r.body,Event::Episode {act,..} if matches!(act.as_str(),
                "social_exchange"|"social_recall"|"social_continue"|"social_repair"|"mood"))
            {
                front.insert(i);
            }
        }
        for (i, _) in self
            .records
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, r)| {
                matches!(&r.body,Event::Episode {act,..} if act=="social_exchange")
                    && social_exchange::preference(r)
            })
            .take(3)
        {
            front.insert(i);
        }
        Ok(())
    }
    fn buckets(&self, scope: &str, layout: Layout) -> Result<Vec<Bucket>> {
        let goal_start = if layout == Layout::Legacy {
            self.legacy_goal_start()?
        } else {
            self.goal_start
        };
        self.buckets_at(scope, layout, goal_start)
    }
    fn buckets_at(
        &self,
        scope: &str,
        layout: Layout,
        goal_start: Option<usize>,
    ) -> Result<Vec<Bucket>> {
        if matches!(
            self.records.last().map(|r| &r.body),
            Some(Event::Directive { .. })
        ) {
            return Err("directive sans épisode de projet correspondant".into());
        }
        let identity_key = format!("identity/{scope}");
        let mut buckets = self
            .subjects
            .iter()
            .map(|(k, v)| {
                let mut dependencies = v
                    .iter()
                    .flat_map(|&i| keys(&self.records[i].body))
                    .filter(|x| x != k)
                    .collect::<BTreeSet<_>>();
                dependencies.insert(identity_key.clone());
                Bucket {
                    key: k.clone(),
                    seq: v.iter().copied().collect(),
                    dependencies: dependencies.into_iter().collect(),
                }
            })
            .collect::<Vec<_>>();
        buckets.push(Bucket {
            key: identity_key.clone(),
            seq: vec![],
            dependencies: vec![],
        });
        // Keep the latest actual boundary and newest event rather than the
        // full unrelated greeting/social tail. Its authority is the verified
        // archive checkpoint, not a query-supplied historical focus.
        let mut front = BTreeSet::new();
        // Seal the entire active specification history, including revisions
        // and intervening acts. The capsule limit refuses overflow atomically
        // instead of dropping an older constraint, alternative or boundary.
        if let Some(first) = goal_start {
            front.extend(first..self.records.len());
        }
        if let Some(i) = self.records.len().checked_sub(1) {
            front.insert(i);
        }
        for (i, r) in self.records.iter().enumerate().rev() {
            if matches!(&r.body,Event::Episode{act,..}if matches!(act.as_str(),"greeting"|"social"))
            {
                continue;
            }
            if matches!(
                &r.body,
                Event::Episode { .. }
                    | Event::ResearchResult { .. }
                    | Event::ResearchFailure { .. }
                    | Event::ResearchRequest { .. }
                    | Event::MethodStudy { .. }
            ) {
                front.insert(i);
                break;
            }
        }
        let mut dependencies =
            BTreeSet::from([identity_key.clone(), "cognition/pending".to_string()]);
        if layout != Layout::Legacy {
            self.extend_frontier(&mut front, &mut dependencies, layout == Layout::Linked)?;
        }
        let mut cognition = Bucket {
            key: "cognition/pending".into(),
            seq: vec![],
            dependencies: vec![identity_key.clone()],
        };
        if let Some((prompt, _, _)) = pending_confirmation(&self.records) {
            let i = *self.by_digest.get(&prompt.digest).ok_or("prompt absent")?;
            cognition.seq.push(i);
            if let Event::ContextConfirmation {
                research_digest, ..
            } = &prompt.body
            {
                let j = *self
                    .by_digest
                    .get(research_digest)
                    .ok_or("source absente")?;
                let key = format!("knowledge/source/{research_digest}");
                buckets.push(Bucket {
                    key: key.clone(),
                    seq: vec![j],
                    dependencies: vec![identity_key.clone()],
                });
                cognition.dependencies.push(key);
            }
        }
        buckets.push(cognition);
        buckets.push(Bucket {
            key: "experience/frontier".into(),
            seq: front.into_iter().collect(),
            dependencies: dependencies.into_iter().rev().collect(),
        });
        buckets.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(buckets)
    }
    // A selected episode is the end of a transaction. The original slot
    // values, and any subsequent tombstones, are proved by subject buckets.
    // Following only the focus loses secondary writes and old targets.
    fn source_keys(&self, index: usize, keys: &mut BTreeSet<String>) -> Result<()> {
        for r in self.records[..index].iter().rev().take_while(|r| {
            matches!(
                r.body,
                Event::Observation { .. }
                    | Event::Rule { .. }
                    | Event::Retract { .. }
                    | Event::OpenQuestion { .. }
            )
        }) {
            keys.extend(event_keys(&r.body, &self.records, &self.by_digest)?);
        }
        Ok(())
    }

    fn checkpoint(&self, scope: &str, epoch: u64) -> Result<Checkpoint> {
        self.checkpoint_from(scope, epoch, self.buckets(scope, Layout::Linked)?)
    }
    fn checkpoint_from(&self, scope: &str, epoch: u64, buckets: Vec<Bucket>) -> Result<Checkpoint> {
        let rt = Merkle::new(
            self.records
                .iter()
                .map(|r| leaf_hash("record", r))
                .collect::<Result<Vec<_>>>()?,
        )?;
        let it = Merkle::new(
            buckets
                .iter()
                .map(|b| leaf_hash("bucket", b))
                .collect::<Result<Vec<_>>>()?,
        )?;
        self.make_checkpoint(scope, epoch, buckets, rt, it)
    }
    fn has_v9(&self) -> bool {
        self.records.iter().any(
            |r| matches!(&r.body, Event::Episode {act, ..} if act.starts_with("grounding_v9_") || act.starts_with("grounding_v10_") || act.starts_with("grounding_v11_") || act.starts_with("grounding_v12_")),
        )
    }

    // The trusted head remains the CAS predecessor and the source of all
    // proofs until an acknowledged delta publishes the current layout.
    fn checkpoint_for_open(&self, trusted: &Head) -> Result<Checkpoint> {
        let current = self.checkpoint(&trusted.scope, trusted.context_epoch)?;
        if current.head == *trusted {
            return Ok(current);
        }
        let mut candidate = current.head.clone();
        candidate.index_root.clone_from(&trusted.index_root);
        if candidate != *trusted {
            return Err("archive durable divergente".into());
        }
        // A v9 episode could never have been sealed in the previous layout.
        // On older journals recognize the exact predecessor without changing
        // its authenticated root or the CAS base of the next publication.
        if self.has_v9() {
            return Err("archive durable divergente".into());
        }
        let prior = self.buckets(&trusted.scope, Layout::Episodes)?;
        if prior != current.buckets {
            let index = Merkle::new(
                prior
                    .iter()
                    .map(|b| leaf_hash("bucket", b))
                    .collect::<Result<Vec<_>>>()?,
            )?;
            if index.root() == trusted.index_root && prior.len() == trusted.buckets {
                return self.make_checkpoint(
                    &trusted.scope,
                    trusted.context_epoch,
                    prior,
                    current.rt,
                    index,
                );
            }
        }
        // In v3 a completed actor clarification closed the goal bucket.
        // Accept that exact predecessor only after matching the trusted
        // root. Preserve it until the next successful CAS publication.
        if self.goal_start.is_some_and(|k| {
            self.records[k..]
                .iter()
                .any(|r| matches!(&r.body,Event::Episode{act,..} if act=="grounding_v3_resumed"))
        }) && !self
            .records
            .iter()
            .any(|r| matches!(&r.body,Event::Episode{act,..} if act.starts_with("grounding_v4_")))
        {
            let old = self.buckets_at(&trusted.scope, Layout::Episodes, None)?;
            let index = Merkle::new(
                old.iter()
                    .map(|b| leaf_hash("bucket", b))
                    .collect::<Result<Vec<_>>>()?,
            )?;
            if index.root() == trusted.index_root && old.len() == trusted.buckets {
                return self.make_checkpoint(
                    &trusted.scope,
                    trusted.context_epoch,
                    old,
                    current.rt,
                    index,
                );
            }
        }
        let buckets = self.buckets(&trusted.scope, Layout::Legacy)?;
        let it = Merkle::new(
            buckets
                .iter()
                .map(|b| leaf_hash("bucket", b))
                .collect::<Result<Vec<_>>>()?,
        )?;
        let legacy = self.make_checkpoint(
            &trusted.scope,
            trusted.context_epoch,
            buckets,
            current.rt,
            it,
        )?;
        if legacy.head != *trusted {
            return Err("archive durable divergente".into());
        }
        Ok(legacy)
    }
    fn make_checkpoint(
        &self,
        scope: &str,
        epoch: u64,
        buckets: Vec<Bucket>,
        rt: Merkle,
        it: Merkle,
    ) -> Result<Checkpoint> {
        let head = Head {
            schema: "elun-resume-v1".into(),
            scope: scope.into(),
            context_epoch: epoch,
            version: self.records.len(),
            archive_head: self.records.last().ok_or("archive vide")?.digest.clone(),
            records_root: rt.root(),
            index_root: it.root(),
            buckets: buckets.len(),
        };
        Ok(Checkpoint {
            head,
            buckets,
            rt,
            it,
        })
    }
    /// Checkpoint increment: record Merkle update O(new records * log N).
    /// An existing index layout updates changed leaves only; insertions rebuild
    /// the index metadata tree (not the record tree). Bucket assembly currently
    /// walks the scoped knowledge index: not unbounded throughput.
    fn checkpoint_delta(&self, old: &Checkpoint) -> Result<(Checkpoint, Value)> {
        if old.head.version > self.records.len()
            || self
                .records
                .get(old.head.version.saturating_sub(1))
                .is_none_or(|r| r.digest != old.head.archive_head)
        {
            return Err("head archive divergent".into());
        }
        let mut rt = old.rt.clone();
        let mut record_hashes = 0;
        for r in &self.records[old.head.version..] {
            record_hashes += rt.append(leaf_hash("record", r)?)?;
        }
        let buckets = self.buckets(&old.head.scope, Layout::Linked)?;
        let same_layout = buckets.len() == old.buckets.len()
            && buckets
                .iter()
                .zip(&old.buckets)
                .all(|(a, b)| a.key == b.key);
        let mut index_hashes = 0;
        let it = if same_layout {
            let mut it = old.it.clone();
            for (i, (a, b)) in buckets.iter().zip(&old.buckets).enumerate() {
                if a != b {
                    index_hashes += it.set(i, leaf_hash("bucket", a)?)?;
                }
            }
            it
        } else {
            index_hashes = buckets.len().saturating_sub(1);
            Merkle::new(
                buckets
                    .iter()
                    .map(|b| leaf_hash("bucket", b))
                    .collect::<Result<Vec<_>>>()?,
            )?
        };
        Ok((
            self.make_checkpoint(&old.head.scope, old.head.context_epoch, buckets, rt, it)?,
            json!({"record_branch_hashes":record_hashes,"index_branch_hashes":index_hashes,"index_layout_rebuilt":!same_layout,"full_record_rehash":false,"metadata_index_walk":true}),
        ))
    }
}
#[derive(Clone, Debug)]
struct Checkpoint {
    head: Head,
    buckets: Vec<Bucket>,
    rt: Merkle,
    it: Merkle,
}
fn ranges(seq: &BTreeSet<usize>) -> Vec<[usize; 2]> {
    let mut r: Vec<[usize; 2]> = vec![];
    for &i in seq {
        if let Some(last) = r.last_mut() {
            if last[1] == i {
                last[1] += 1;
                continue;
            }
        }
        r.push([i, i + 1]);
    }
    r
}
impl Checkpoint {
    fn capsule(&self, records: &[Record], subject: &str) -> Result<Resume> {
        let mut pending = vec!["experience/frontier".into()];
        if !subject.trim().is_empty() {
            pending.push(format!("knowledge/{}", normal(subject)));
        }
        let mut visited = BTreeSet::new();
        let mut seq = BTreeSet::new();
        let mut index = vec![];
        while let Some(k) = pending.pop() {
            if !visited.insert(k.clone()) {
                continue;
            }
            let i = self
                .buckets
                .binary_search_by(|b| b.key.cmp(&k))
                .map_err(|_| "index absent : UNKNOWN, jamais absence de fait")?;
            let b = &self.buckets[i];
            for &j in &b.seq {
                seq.insert(j);
            }
            pending.extend(b.dependencies.iter().cloned());
            if seq.len() > MAX_CAPSULE_RECORDS || visited.len() > 32 {
                return Err("fermeture hors budget".into());
            }
            index.push(IndexEntry {
                bucket: b.clone(),
                proof: self.it.inclusion(i)?,
            });
        }
        let entries = seq
            .iter()
            .map(|&i| {
                Ok(Entry {
                    record: records[i].clone(),
                    proof: self.rt.inclusion(i)?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let ranges = ranges(&seq);
        Ok(Resume {
            schema: "elun-resume-v1".into(),
            scope: self.head.scope.clone(),
            context_epoch: self.head.context_epoch,
            expected_version: self.head.version,
            observed_version: self.head.version,
            loaded_ranges: ranges.clone(),
            required_ranges: ranges,
            head: self.head.clone(),
            subject: normal(subject),
            entries,
            index,
        })
    }
}
pub(super) fn admit(trusted: &Head, c: &Resume) -> Result<Vec<Record>> {
    if c.schema != "elun-resume-v1"
        || &c.head != trusted
        || c.scope != trusted.scope
        || c.context_epoch != trusted.context_epoch
        || c.expected_version != trusted.version
        || c.observed_version != trusted.version
    {
        return Err("scope/epoch/version STALE ou UNKNOWN".into());
    }
    if c.entries.len() > MAX_CAPSULE_RECORDS || c.index.len() > 32 {
        return Err("capsule hors budget".into());
    }
    let mut records = BTreeMap::new();
    for e in &c.entries {
        let i = e.record.seq as usize;
        if e.proof.index != i
            || e.proof.count != trusted.version
            || record(
                e.record.seq,
                e.record.previous.clone(),
                e.record.body.clone(),
            )?
            .digest
                != e.record.digest
            || !check_leaf(
                leaf_hash("record", &e.record)?,
                &e.proof,
                &trusted.records_root,
            )?
            || records.insert(i, &e.record).is_some()
        {
            return Err("record absent/altéré".into());
        }
    }
    let mut buckets = BTreeMap::new();
    for e in &c.index {
        if e.proof.count != trusted.buckets
            || !check_leaf(
                leaf_hash("bucket", &e.bucket)?,
                &e.proof,
                &trusted.index_root,
            )?
            || buckets.insert(&e.bucket.key, &e.bucket).is_some()
        {
            return Err("index altéré".into());
        }
    }
    let mut pending = vec!["experience/frontier".into()];
    if !c.subject.is_empty() {
        pending.push(format!("knowledge/{}", c.subject));
    }
    let mut visited = BTreeSet::new();
    let mut required = BTreeSet::new();
    while let Some(k) = pending.pop() {
        if !visited.insert(k.clone()) {
            continue;
        }
        let b = buckets.get(&k).ok_or("fermeture index absente")?;
        pending.extend(b.dependencies.iter().cloned());
        for &i in &b.seq {
            let _r = records.get(&i).ok_or("record dépendant absent")?;
            required.insert(i);
        }
    }
    // Every sealed required item, no supplied extras or omitted tombstones.
    if required != records.keys().copied().collect()
        || visited.len() != buckets.len()
        || c.loaded_ranges != ranges(&required)
        || c.required_ranges != ranges(&required)
    {
        return Err("closure/ranges incomplètes".into());
    }
    Ok(records.into_values().cloned().collect())
}
/// Scope authenticated by the host; raw documents and user text cannot mint it.
/// Native session supports an explicitly limited archive-beta subset. It does
/// not infer external permissions or run tools.
pub(super) struct DurableSession {
    archive: Archive,
    checkpoint: Checkpoint,
    tentative: Option<Tentative>,
}
struct Tentative {
    token: String,
    next: Checkpoint,
    before: usize,
    delta_digests: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct StagedDelta {
    pub(super) token: String,
    pub(super) expected: Head,
    pub(super) next: Head,
    pub(super) records: Vec<Record>,
    buckets: Vec<Bucket>,
    pub(super) receipt: Value,
    readback_selector: Resume,
}
impl DurableSession {
    pub(super) fn migrate(old: &[Record], scope: &str, epoch: u64) -> Result<Self> {
        // Original admission before any migration. Unsupported historical
        // Event is a blocker for this subset; old page and journal stay intact.
        let archive = Archive::import(old)?;
        // An offline migration starts at the same projection as an older
        // host if the journal fits its layout. The first acknowledged
        // append publishes the expanded frontier (as on trusted reopen).
        // New questions, grounded episodes and continued goals require the
        // new closure immediately.
        let legacy = !old
            .iter()
            .any(|r| matches!(&r.body,Event::Episode{act,..} if act.starts_with("grounding_")))
            && archive
                .legacy_goal_start()
                .is_ok_and(|start| start == archive.goal_start);
        let checkpoint = if archive.has_v9() {
            archive.checkpoint(scope, epoch)?
        } else {
            let layout = if legacy {
                Layout::Legacy
            } else {
                Layout::Episodes
            };
            archive.checkpoint_from(scope, epoch, archive.buckets(scope, layout)?)?
        };
        Ok(Self {
            archive,
            checkpoint,
            tentative: None,
        })
    }
    #[cfg(any(test, feature = "lab-durable-context"))]
    pub(super) fn reopen(records: &[Record], trusted: &Head) -> Result<Self> {
        // Offline replay required on first open, never in every hot turn.
        // Each record is admitted by the same typed archive transition.
        let mut archive = Archive::default();
        for r in records {
            archive.insert(r.clone())?;
        }
        let checkpoint = archive.checkpoint_for_open(trusted)?;
        Ok(Self {
            archive,
            checkpoint,
            tentative: None,
        })
    }
    pub(super) fn projection(&self) -> Value {
        json!({"head":self.checkpoint.head,"records":self.archive.records,"buckets":self.checkpoint.buckets})
    }
    pub(super) fn head(&self) -> &Head {
        &self.checkpoint.head
    }
    pub(super) fn capsule(&self, subject: &str) -> Result<Resume> {
        if self.tentative.is_some() {
            return Err("publication en attente".into());
        }
        let capsule = self.checkpoint.capsule(&self.archive.records, subject)?;
        // A pre-upgrade checkpoint cannot grow new edges. The existing
        // selector can additionally request exactly one proved subject.
        // Never guess between missing subjects, or replace a named query.
        if subject.is_empty() && capsule.entries.iter().any(|e| {
            matches!(&e.record.body, Event::Episode {act,..} if act.starts_with("grounding_v8_"))
        }) {
            let mut missing = BTreeSet::new();
            for entry in &capsule.entries {
                let r = &entry.record;
                if matches!(&r.body, Event::Episode {act,..} if act == "observe" || act.starts_with("grounding_")) {
                    self.archive.source_keys(r.seq as usize, &mut missing)?;
                }
            }
            for item in &capsule.index {
                missing.remove(&item.bucket.key);
            }
            if missing.len() == 1 {
                if let Some(key) = missing.first().and_then(|k| k.strip_prefix("knowledge/")) {
                    return self.checkpoint.capsule(&self.archive.records, key);
                }
            }
        }
        Ok(capsule)
    }
    pub(super) fn rollback(&mut self, token: &str) -> Result<()> {
        let tentative = self
            .tentative
            .as_ref()
            .ok_or("aucune publication en attente")?;
        if tentative.token != token {
            return Err("mauvais jeton de transaction".into());
        }
        let mut archive = Archive::default();
        for r in &self.archive.records[..tentative.before] {
            archive.insert(r.clone())?
        }
        if archive.records.last().map(|r| &r.digest) != Some(&self.checkpoint.head.archive_head) {
            return Err("rollback divergent".into());
        }
        self.archive = archive;
        self.tentative = None;
        Ok(())
    }
    /// Read/write planning uses a re-read capsule from the scoped Obrain
    /// checkpoint. It returns tentative append-only records, never commits
    /// an observed effect. Caller MUST publish in Obrain and CAS trusted head.
    pub(super) fn stage_turn(&mut self, text: &str, c: &Resume) -> Result<StagedDelta> {
        if self.tentative.is_some() {
            return Err("publication en attente".into());
        }
        let text = text.trim();
        if text.is_empty() || text.len() > 1024 {
            return Err("texte hors contrat".into());
        }
        let selected = admit(self.head(), c)?;
        let m = Memory::replay(&selected);
        let focus = context_followup::active_focus(&selected);
        let raw = text;
        let (hello, text) = discourse::greeting_prefix(raw);
        let n = normal(text);
        let isq = question_text(text);
        let correction =
            re(r"(?i)^(?:non[, ]+|en fait[, ]+|correction\s*[: ,]+)(.+)$").captures(tidy(text));
        let candidate = correction
            .as_ref()
            .map(|x| x.get(1).unwrap().as_str())
            .unwrap_or(text);
        let mut changes = vec![];
        let mut proof = Value::Null;
        let mut new_focus = None;
        let mut subject_for_readback = c.subject.clone();
        let scoped = |p: &Prop| {
            c.index
                .iter()
                .any(|i| i.bucket.key == format!("knowledge/{}", normal(&p.subject)))
        };
        let allowed_subject = |p: &Prop| {
            scoped(p)
                || !self
                    .archive
                    .subjects
                    .contains_key(&format!("knowledge/{}", normal(&p.subject)))
        };
        // Use the page's actual planners on the sealed selection only. Their
        // proofs refer to original sequence numbers, never a compacted copy.
        // The archive stores local specifications but has no tool authority.
        let utterance = text;
        let local = turn_plan(text, &selected);
        let scope = speech_admission::admit(text, isq);
        let mut resolution = None;
        let (act, mut parts) = if let Some(plan) = local {
            use conversation_bridge::Plan;
            let (act, parts, world, directives) = match plan {
                Plan::Ground(p) => {
                    if p.changes.iter().any(|e| match e {
                        Event::Observation { prop, .. } => !allowed_subject(prop),
                        Event::Retract { target, .. } => {
                            !selected.iter().any(|r| &r.digest == target)
                        }
                        Event::OpenQuestion { .. } => false,
                        _ => true,
                    }) {
                        return Err("dépendance du dialogue hors capsule".into());
                    }
                    for proof in [&p.proof, &p.proof["followup"]] {
                        let query = &proof["interpretation"];
                        if (proof["choice"].is_object()
                            || matches!(
                                query["conclusion"]["operation"].as_str(),
                                Some("mem_place" | "mem_move")
                            ))
                            && m.obs
                                .iter()
                                .filter(|(_, p, _)| p.predicate == "lieu")
                                .count()
                                != self
                                    .archive
                                    .active_fields
                                    .get("place")
                                    .copied()
                                    .unwrap_or(0)
                        {
                            return Err("lieux incomplets dans la capsule".into());
                        }
                        if query["unrestricted"] == true && !query["computation"].is_null() {
                            let relation = query["facts"][0]["relation"]["predicate"]
                                .as_str()
                                .ok_or("mesure non typée")?;
                            let field = grounding::field(relation);
                            let retained = m
                                .obs
                                .iter()
                                .filter(|(_, p, _)| grounding::field(&p.predicate) == field)
                                .count();
                            if retained
                                != self.archive.active_fields.get(field).copied().unwrap_or(0)
                            {
                                return Err("ensemble de mesures incomplet dans la capsule".into());
                            }
                        }
                    }
                    changes.extend(p.changes);
                    new_focus = p.focus;
                    resolution = Some(p.decision);
                    (p.act, p.parts, p.proof, vec![])
                }
                Plan::Social(p) => (p.act, p.parts, p.proof, vec![]),
                Plan::Goal(p) => (p.act, p.parts, p.proof, p.directives),
                Plan::Dispatch(p) if p.proof["source_comparison"].is_null() => {
                    (p.act, p.parts, p.proof, p.directives)
                }
                _ => return Err("plan hors fermeture d’archive".into()),
            };
            changes.extend(
                directives
                    .into_iter()
                    .map(|directive| Event::Directive { directive }),
            );
            proof = world;
            (act, parts)
        } else if let Some(scope) = scope {
            proof = json!({"admission":{"schema":"outer-speech-scope/1","class":scope.label(),
                "authority":false,"observations_admitted":0,"rules_admitted":0,
                "requests_admitted":0,"permissions_admitted":0}});
            (scope.act(), scope.parts())
        } else if let Some(plan) = project_dialogue::plan(utterance, &selected) {
            let (act, parts, world) = project_dialogue::render(&plan);
            proof = world;
            if act == "project_plan" {
                let directive = discourse::Directive {
                    kind: "interest".into(),
                    value: proof["project"].as_str().ok_or("projet sans sujet")?.into(),
                    source: utterance.into(),
                };
                let next = record(
                    next_seq(&selected).ok_or("séquence débordée")?,
                    self.head().archive_head.clone(),
                    Event::Directive { directive },
                )?;
                proof["anchor"] = json!(next.digest);
                changes.push(next.body);
            }
            (act, parts)
        } else if matches!(n.as_str(), "salut" | "bonjour" | "bonsoir" | "coucou") {
            ("greeting", greeting_parts(&n, &m))
        } else if context_core::topic_shift(&n) {
            (
                "context_shift",
                vec!["D’accord, changeons de sujet.".into()],
            )
        } else if matches!(n.as_str(), "oui" | "non" | "exactement") {
            if let Some((prompt, q, sources)) = pending_confirmation(&selected) {
                let accepted = n != "non";
                changes.push(Event::ContextConfirmationAnswer {
                    target: prompt.digest.clone(),
                    accepted,
                });
                if accepted {
                    let (parts, r) = research::answer(q, sources)?;
                    proof = r;
                    ("context_confirmation", parts)
                } else {
                    (
                        "context_confirmation",
                        vec!["D’accord, je laisse ce sujet de côté.".into()],
                    )
                }
            } else {
                return Err("aucune confirmation active ; tour non modifié".into());
            }
        } else if let Some((subject, mode)) = graph_text::subject_operation(&n, &m) {
            let graph = Rhizome::from_memory(&m, None).plan(&selected);
            let r = graph_text::execute(
                graph_text::description_usage(mode)?,
                &json!({"subject":subject}),
                &m,
                &graph,
            )?;
            let text = r["text"].as_str().ok_or("formulation absente")?.to_owned();
            proof = r;
            ("graph_text", vec![text])
        } else if let Some(op) = context_core::parse(&n) {
            // A sealed record selection is not an Obrain graph readback.
            let (parts, r, p) = context_followup::answer(op, &m, &selected, None)?;
            proof = r;
            new_focus = p;
            ("context_followup", parts)
        } else if let Some(rule) = re(r"(?i)^si\s+(.+?)\s*,?\s+alors\s+(.+)$").captures(tidy(text))
        {
            let (a, at) = relation(&rule[1], focus.as_ref()).ok_or("prémisse non typée")?;
            let (b, bt) = relation(&rule[2], focus.as_ref()).ok_or("conclusion non typée")?;
            if !allowed_subject(&a) || !allowed_subject(&b) {
                return Err("fermeture de règle non chargée".into());
            }
            changes.push(Event::Rule {
                premise: a.clone(),
                premise_truth: at,
                conclusion: b,
                conclusion_truth: bt,
                source: raw_source(text),
            });
            subject_for_readback = normal(&a.subject);
            new_focus = Some(a);
            (
                "rule",
                vec!["Règle déclarée conservée ; sa vérité physique n’est pas supposée.".into()],
            )
        } else if let Some((p, truth)) = relation(candidate, focus.as_ref()) {
            if !allowed_subject(&p) {
                return Err("sujet absent de la fermeture vérifiée".into());
            }
            if isq {
                if scoped(&p) {
                    let (parts, r) = query(&p, truth, &m)?;
                    proof = r;
                    new_focus = Some(p);
                    ("query", parts)
                } else {
                    (
                        "clarify",
                        vec![
                            "Cette proposition est encore inconnue dans le rhizome qualifié."
                                .into(),
                        ],
                    )
                }
            } else if relation(candidate, None).is_none() {
                // A failed previous turn is not in this prefix. In particular
                // the last named subject may no longer be the intended one.
                // Only the shared planner can prove an anaphoric mutation.
                ("clarify", vec!["De qui ou de quoi parles-tu ?".into()])
            } else {
                let targets = revision_targets(&m, &p, correction.is_some(), false)?;
                if correction.is_some() && !scoped(&p) {
                    return Err("correction sans provenance active".into());
                }
                for target in targets {
                    changes.push(Event::Retract {
                        target,
                        source: raw_source(text),
                    });
                }
                changes.push(Event::Observation {
                    prop: p.clone(),
                    truth,
                    source: raw_source(text),
                });
                subject_for_readback = normal(&p.subject);
                let parts = viewpoint::acknowledge(&p, truth, true);
                new_focus = Some(p);
                ("observe", parts)
            }
        } else if let Some(p) = grounding::frontier::plan(text, &selected).filter(|p| {
            p.changes.is_empty()
                && p.focus.is_none()
                && p.proof["interpretation"]["conclusion"]["operation"] != "mem_place"
        }) {
            proof = p.proof;
            resolution = Some(p.decision);
            (p.act, p.parts)
        } else {
            return Err(
                "tour hors domaine du raccord archive expérimental ; journal intact".into(),
            );
        };
        if let Some(greeting) = hello {
            parts.insert(0, greeting);
        }
        let (chosen, decision) = if let Some(d) = resolution {
            (
                d["selected"].as_str().ok_or("démarche absente")?.to_owned(),
                d,
            )
        } else {
            select_native(vec![(act, 1)])?
        };
        if chosen != act {
            return Err("acte durable divergent".into());
        }
        let response = if act == "graph_text" {
            json!({"text":parts.join(" "),"kind":"graph_text"})
        } else {
            compose(act, parts)?
        };
        let output = response["text"]
            .as_str()
            .ok_or("formulation absente")?
            .to_owned();
        changes.push(Event::Episode {
            reading: grounding::frontier::reading_from(&proof)?,
            input: raw.into(),
            act: act.into(),
            output: output.clone(),
            focus: new_focus,
        });
        let before = self.archive.records.len();
        let expected = self.checkpoint.head.clone();
        // Staging is not externally visible. A failure rebuilds only on the rare
        // abort path, never during normal reads. The earlier head is unchanged.
        let staged = (|| -> Result<(Checkpoint, Value, Resume)> {
            for event in changes {
                self.archive.append(event)?;
            }
            let (next, metrics) = self.archive.checkpoint_delta(&self.checkpoint)?;
            let readback = next.capsule(&self.archive.records, &subject_for_readback)?;
            Ok((next, metrics, readback))
        })();
        let (next, metrics, readback) = match staged {
            Ok(x) => x,
            Err(e) => {
                let mut rollback = Archive::default();
                for r in &self.archive.records[..before] {
                    rollback.insert(r.clone())?
                }
                self.archive = rollback;
                return Err(e);
            }
        };
        let token = hash(&("context-stage/v1", &expected, &next.head))?;
        let delta = StagedDelta {
            token: token.clone(),
            expected,
            next: next.head.clone(),
            records: self.archive.records[before..].to_vec(),
            buckets: next.buckets.clone(),
            receipt: json!({"act":act,"text":output,"world":proof,"decision":decision,
                "metrics":metrics,"status":"tentative","external_effect":false}),
            readback_selector: readback,
        };
        self.tentative = Some(Tentative {
            token,
            next,
            before,
            delta_digests: delta.records.iter().map(|r| r.digest.clone()).collect(),
        });
        Ok(delta)
    }
    /// Host must call only after durable Obrain re-read AND successful CAS on
    /// authenticated head, as enforced by the separate RecoveryStore adapter.
    /// No user-provided boolean is accepted as evidence of external authority.
    pub(super) fn acknowledge(
        &mut self,
        token: &str,
        readback: &Resume,
        published: &Head,
    ) -> Result<Value> {
        let pending = self
            .tentative
            .as_ref()
            .ok_or("aucune écriture en attente")?;
        if pending.token != token || &pending.next.head != published {
            return Err("publication divergente".into());
        }
        let selected = admit(published, readback)?;
        if pending
            .delta_digests
            .iter()
            .any(|id| !selected.iter().any(|r| &r.digest == id))
        {
            return Err("delta durable non relu".into());
        }
        let pending = self.tentative.take().unwrap();
        self.checkpoint = pending.next;
        Ok(json!({"head":self.checkpoint.head,"status":"committed","external_effect":false}))
    }
}
fn raw_source(text: &str) -> String {
    text.to_owned()
}

// Browser-worker transport: separate experimental entry from the native
// authenticated RecoveryStore adapter; no external tools are exposed.
#[cfg(feature = "lab-archive-worker")]
thread_local! {
    static WORKER_SESSION:RefCell<Option<DurableSession>>=const{RefCell::new(None)};
    static WORKER_OPENING:RefCell<Option<(Head,Archive)>>=const{RefCell::new(None)};
}
#[cfg(feature = "lab-archive-worker")]
fn worker_session<T>(f: impl FnOnce(&mut DurableSession) -> Result<T>) -> Result<T> {
    WORKER_SESSION.with(|s| f(s.borrow_mut().as_mut().ok_or("archive non ouverte")?))
}
#[cfg(feature = "lab-archive-worker")]
pub(super) fn worker_call(input: &Value) -> Result<Value> {
    let action = input["action"].as_str().ok_or("action archive absente")?;
    match action {
        "migrate" => {
            let old: Vec<Record> =
                serde_json::from_value(input["records"].clone()).map_err(|e| e.to_string())?;
            let scope = input["scope"].as_str().ok_or("scope absent")?;
            let epoch = input["context_epoch"].as_u64().ok_or("epoch absent")?;
            if scope.is_empty() || scope.len() > 128 {
                return Err("scope invalide".into());
            }
            let session = DurableSession::migrate(&old, scope, epoch)?;
            let p = session.projection();
            let selector = session.capsule("")?;
            WORKER_SESSION.with(|s| *s.borrow_mut() = Some(session));
            Ok(
                json!({"projection":p,"selector":selector,"status":"migration_tentative","external_effect":false}),
            )
        }
        "open_begin" => {
            let head: Head =
                serde_json::from_value(input["head"].clone()).map_err(|e| e.to_string())?;
            if head.schema != "elun-resume-v1" || head.version == 0 {
                return Err("head archive invalide".into());
            }
            WORKER_OPENING.with(|s| *s.borrow_mut() = Some((head, Archive::default())));
            Ok(json!({"status":"opening"}))
        }
        "open_batch" => {
            let records: Vec<Record> =
                serde_json::from_value(input["records"].clone()).map_err(|e| e.to_string())?;
            if records.is_empty() || records.len() > 128 {
                return Err("lot archive hors budget".into());
            }
            WORKER_OPENING.with(|s| {
                let mut s = s.borrow_mut();
                let (head, archive) = s.as_mut().ok_or("ouverture absente")?;
                if archive.records.len() + records.len() > head.version {
                    return Err("lot après head".into());
                }
                for r in records {
                    archive.insert(r)?;
                }
                Ok(json!({"accepted":archive.records.len(),"required":head.version}))
            })
        }
        "open_finish" => {
            let (head, archive) =
                WORKER_OPENING.with(|s| s.borrow_mut().take().ok_or("ouverture absente"))?;
            let checkpoint = archive.checkpoint_for_open(&head)?;
            let result = json!({"status":"opened","head":head});
            WORKER_SESSION.with(|s| {
                *s.borrow_mut() = Some(DurableSession {
                    archive,
                    checkpoint,
                    tentative: None,
                })
            });
            Ok(result)
        }
        "selector" => {
            let text = input["text"].as_str().ok_or("texte absent")?;
            worker_session(|s| {
                let frontier = s.capsule("")?;
                let r = admit(s.head(), &frontier)?;
                let focus = context_followup::active_focus(&r);
                let (_, text) = discourse::greeting_prefix(text.trim());
                let candidate = re(r"(?i)^(?:non[, ]+|en fait[, ]+|correction\s*[: ,]+)(.+)$")
                    .captures(tidy(text));
                let candidate = candidate
                    .as_ref()
                    .map(|x| x.get(1).unwrap().as_str())
                    .unwrap_or(text);
                let n = normal(candidate);
                let exact = relation(candidate, focus.as_ref()).map(|(p, _)| normal(&p.subject));
                let subject = if let Some(subject) = exact {
                    if s.archive
                        .subjects
                        .contains_key(&format!("knowledge/{subject}"))
                    {
                        subject
                    } else {
                        String::new()
                    }
                } else {
                    let words = n.split_whitespace().collect::<Vec<_>>();
                    let hits = s
                        .archive
                        .subjects
                        .keys()
                        .filter_map(|k| k.strip_prefix("knowledge/"))
                        .filter(|k| {
                            let a = k.split_whitespace().collect::<Vec<_>>();
                            !a.is_empty() && words.windows(a.len()).any(|x| x == a.as_slice())
                        })
                        .collect::<Vec<_>>();
                    if hits.len() == 1 {
                        hits[0].to_owned()
                    } else if !hits.is_empty()
                        && hits.iter().all(|subject| {
                            frontier
                                .index
                                .iter()
                                .any(|item| item.bucket.key == format!("knowledge/{subject}"))
                        })
                    {
                        String::new()
                    } else if hits.is_empty() {
                        focus
                            .filter(|p| {
                                s.archive
                                    .subjects
                                    .contains_key(&format!("knowledge/{}", normal(&p.subject)))
                            })
                            .map(|p| normal(&p.subject))
                            .unwrap_or_default()
                    } else {
                        return Err("plusieurs sujets possibles : précise la portée".into());
                    }
                };
                Ok(json!({"selector":s.capsule(&subject)?,"head":s.head()}))
            })
        }
        "stage" => {
            let readback: Resume =
                serde_json::from_value(input["readback"].clone()).map_err(|e| e.to_string())?;
            let text = input["text"].as_str().ok_or("texte absent")?;
            worker_session(|s| Ok(json!(s.stage_turn(text, &readback)?)))
        }
        // After losing an ACK the host reopens the durable journal. Replaying
        // events authenticates the head, not the separate index read from disk.
        // Reuse the commit verifier without staging or publishing another turn.
        "verify_readback" => {
            let readback: Resume =
                serde_json::from_value(input["readback"].clone()).map_err(|e| e.to_string())?;
            worker_session(|s| {
                if s.tentative.is_some() {
                    return Err("publication en attente".into());
                }
                admit(s.head(), &readback)?;
                Ok(json!({"status":"verified","head":s.head(),"external_effect":false}))
            })
        }
        "commit" => {
            let readback: Resume =
                serde_json::from_value(input["readback"].clone()).map_err(|e| e.to_string())?;
            let head: Head = serde_json::from_value(input["published_head"].clone())
                .map_err(|e| e.to_string())?;
            let token = input["token"].as_str().ok_or("jeton absent")?;
            worker_session(|s| s.acknowledge(token, &readback, &head))
        }
        "rollback" => {
            let persisted: Head = serde_json::from_value(input["persisted_head"].clone())
                .map_err(|e| e.to_string())?;
            let token = input["token"].as_str().ok_or("jeton absent")?;
            worker_session(|s| {
                if s.head() != &persisted {
                    return Err("head avancé : réouvre l’archive".into());
                }
                s.rollback(token)?;
                Ok(json!({"status":"rolled_back","head":s.head()}))
            })
        }
        _ => Err("action archive inconnue ou non accordée".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn prop(s: &str, p: &str, o: &str) -> Prop {
        Prop {
            subject: s.into(),
            predicate: p.into(),
            object: o.into(),
        }
    }
    fn episode(input: &str, act: &str, focus: Option<Prop>) -> Event {
        Event::Episode {
            reading: None,
            input: input.into(),
            act: act.into(),
            output: "fixture".into(),
            focus,
        }
    }
    fn fixture(n: usize) -> Result<(Archive, Vec<Record>, String)> {
        let mut old = json!([]);
        for s in [
            "Le capteur ancien est rouge.",
            "Si le capteur ancien est rouge alors le relais peut agir.",
            "Si le relais peut agir alors le relais peut transmettre.",
        ] {
            old = turn(&json!({"text":s,"records":old}))?["records"].clone();
        }
        let old: Vec<Record> = serde_json::from_value(old).unwrap();
        let original = old
            .iter()
            .find(|r| matches!(&r.body, Event::Observation { .. }))
            .unwrap()
            .digest
            .clone();
        let mut a = Archive::import(&old)?;
        for i in 0..n {
            a.append(episode(
                &format!("message sans rapport {i}"),
                "clarify",
                None,
            ))?;
        }
        Ok((a, old, original))
    }
    #[test]
    fn archive_bounded_recall_revision_context_and_pending() -> Result<()> {
        for n in [100, 1000, 10000] {
            let t = Instant::now();
            let (mut a, old, original) = fixture(n)?;
            let initial = a.checkpoint("scope-A", 17)?;
            let offline_ms = t.elapsed().as_secs_f64() * 1000.;
            assert_eq!(&a.records[..old.len()], old.as_slice());
            let t = Instant::now();
            let c = initial.capsule(&a.records, "le capteur ancien")?;
            let mut snapshots = vec![
                json!({"phase":"initial","head":initial.head,"buckets":initial.buckets,"capsule":c}),
            ];
            let selected = admit(&initial.head, &c)?;
            let m = Memory::replay(&selected);
            let (_, proof) = query(&prop("le relais", "peut", "transmettre"), true, &m)?;
            assert_eq!(proof["proof"]["why"][0]["verdict"], "follows");
            assert!(selected.iter().any(|r| r.digest == original));
            assert!(context_followup::active_focus(&selected).is_none());
            println!(
                "ARCHIVE n={n} bytes={} records={} closure={} offline_ms={offline_ms:.2} hot_ms={:.3}",
                serde_json::to_vec(&c).unwrap().len(),
                selected.len(),
                c.index.len(),
                t.elapsed().as_secs_f64() * 1000.
            );
            let mut corrupt = c.clone();
            corrupt.entries.pop();
            assert!(admit(&initial.head, &corrupt).is_err());
            let mut wrong = c.clone();
            wrong.scope = "scope-B".into();
            assert!(admit(&initial.head, &wrong).is_err());
            let mut missing = c.clone();
            missing
                .index
                .retain(|i| i.bucket.key != "knowledge/le relais");
            assert!(admit(&initial.head, &missing).is_err());
            let mut missing_identity = c.clone();
            missing_identity
                .index
                .retain(|i| !i.bucket.key.starts_with("identity/"));
            assert!(admit(&initial.head, &missing_identity).is_err());
            a.append(Event::Retract {
                target: original.clone(),
                source: "correction".into(),
            })?;
            a.append(Event::Observation {
                prop: prop("le capteur ancien", "est", "bleu"),
                truth: true,
                source: "correction".into(),
            })?;
            a.append(episode("autre sujet", "context_shift", None))?;
            let current = a.checkpoint("scope-A", 17)?;
            assert!(admit(&current.head, &c).is_err());
            let revised = current.capsule(&a.records, "le capteur ancien")?;
            snapshots.push(json!({"phase":"revised","head":current.head,"buckets":current.buckets,"capsule":revised}));
            let selected = admit(&current.head, &revised)?;
            let m = Memory::replay(&selected);
            let (_, p) = query(&prop("le relais", "peut", "transmettre"), true, &m)?;
            assert_ne!(p["proof"]["why"][0]["verdict"], "follows");
            let (_, p) = query(&prop("le capteur ancien", "est", "bleu"), true, &m)?;
            assert_eq!(p["proof"]["why"][0]["verdict"], "follows");
            assert!(
                selected
                    .iter()
                    .any(|r| matches!(&r.body,Event::Retract{target,..}if target==&original))
            );
            let req =
                research::make_from_query("source fictive", &a.records.last().unwrap().digest)
                    .unwrap();
            a.append(Event::ResearchRequest {
                request: req.clone(),
            })?;
            a.append(Event::ResearchResult {
                request_id: req.id,
                query: req.query.clone(),
                sources: vec![research::Source {
                    title: "Source fictive".into(),
                    url: "https://fr.wikipedia.org/wiki/Source_fictive".into(),
                    excerpt: "Fixture attribuée.".into(),
                    page_id: 123,
                }],
                received_at: "fixture".into(),
            })?;
            let digest = a.records.last().unwrap().digest.clone();
            a.append(Event::ContextConfirmation {
                research_digest: digest,
                query: req.query,
            })?;
            a.append(episode("Et ce point ?", "clarify", None))?;
            let cp = a.checkpoint("scope-A", 17)?;
            let pending = cp.capsule(&a.records, "le capteur ancien")?;
            snapshots.push(
                json!({"phase":"pending","head":cp.head,"buckets":cp.buckets,"capsule":pending}),
            );
            let r = admit(&cp.head, &pending)?;
            let (prompt, _, _) = pending_confirmation(&r).ok_or("confirmation perdue")?;
            let target = prompt.digest.clone();
            a.append(Event::ContextConfirmationAnswer {
                target: target.clone(),
                accepted: true,
            })?;
            a.append(episode("Oui", "context_confirmation", None))?;
            assert!(
                a.append(Event::ContextConfirmationAnswer {
                    target,
                    accepted: true
                })
                .is_err()
            );
            let cp = a.checkpoint("scope-A", 17)?;
            let ended = cp.capsule(&a.records, "le capteur ancien")?;
            snapshots
                .push(json!({"phase":"ended","head":cp.head,"buckets":cp.buckets,"capsule":ended}));
            let selected = admit(&cp.head, &ended)?;
            assert!(pending_confirmation(&selected).is_none());
            assert!(context_followup::active_focus(&selected).is_none());
            if let Ok(path) = std::env::var("CONTEXT_ARCHIVE_PROJECT") {
                let path = format!("{path}-{n}.json");
                std::fs::write(
                    path,
                    serde_json::to_vec(&json!({"n":n,"records":a.records,"snapshots":snapshots}))
                        .unwrap(),
                )
                .unwrap();
            }
            if let Ok(path) = std::env::var("CONTEXT_ARCHIVE_READBACK") {
                let path = format!("{path}-{n}.json");
                let input: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
                for (i, snap) in snapshots.iter().enumerate() {
                    let trusted: Head = serde_json::from_value(snap["head"].clone()).unwrap();
                    let actual: Resume =
                        serde_json::from_value(input["snapshots"][i]["capsule"].clone()).unwrap();
                    let r = admit(&trusted, &actual)?;
                    let m = Memory::replay(&r);
                    let (_, p) = query(&prop("le relais", "peut", "transmettre"), true, &m)?;
                    assert_eq!(p["proof"]["why"][0]["verdict"] == "follows", i == 0);
                    assert_eq!(pending_confirmation(&r).is_some(), i == 2);
                    assert!(context_followup::active_focus(&r).is_none());
                    println!(
                        "OBRAIN REOPEN n={n} phase={} records={} bytes={}",
                        snap["phase"],
                        r.len(),
                        serde_json::to_vec(&actual).unwrap().len()
                    );
                }
            }
        }
        Ok(())
    }
    #[test]
    fn actual_durable_turns_after_ten_thousand_and_rollback() -> Result<()> {
        let (a, legacy, original) = fixture(10000)?;
        let cp = a.checkpoint("scope-A", 17)?;
        // Both actual legacy migration and streamed re-open use original Record
        // hash chain. No old record is rehashed into a fake new identity.
        let migrated = DurableSession::migrate(&legacy, "scope-A", 17)?;
        assert_eq!(migrated.archive.records, legacy);
        let mut d = DurableSession::reopen(&a.records, &cp.head)?;
        let first = d.head().clone();
        let original_records = d.archive.records.clone();
        let c = d.capsule("le capteur ancien")?;
        let t = Instant::now();
        let read = d.stage_turn("Le relais peut transmettre ?", &c)?;
        let stage_ms = t.elapsed().as_secs_f64() * 1000.;
        assert_eq!(read.receipt["act"], "query");
        assert!(
            read.receipt["text"]
                .as_str()
                .unwrap()
                .contains("transmettre")
        );
        assert_eq!(
            read.receipt["world"]["proof"]["why"][0]["verdict"],
            "follows"
        );
        assert_eq!(&read.expected, &first);
        assert_eq!(d.head(), &first);
        assert_eq!(read.records[0].previous, first.archive_head);
        assert!(d.stage_turn("Le relais peut transmettre ?", &c).is_err());
        let oracle = d.archive.checkpoint("scope-A", 17)?;
        assert_eq!(oracle.head, read.next);
        let mut wrong = read.readback_selector.clone();
        wrong.entries.pop();
        assert!(d.acknowledge(&read.token, &wrong, &read.next).is_err());
        assert_eq!(d.head(), &first);
        d.acknowledge(&read.token, &read.readback_selector, &read.next)?;
        println!(
            "DURABLE_TURN stage {:.3}ms total_with_full_oracle {:.3}ms seq={} metrics={}",
            stage_ms,
            t.elapsed().as_secs_f64() * 1000.,
            read.records[0].seq,
            read.receipt["metrics"]
        );
        assert!(d.stage_turn("Le relais peut transmettre ?", &c).is_err());
        let before = d.head().clone();
        let c = d.capsule("le capteur ancien")?;
        let staged = d.stage_turn("Non, le capteur ancien est bleu.", &c)?;
        assert!(
            staged
                .records
                .iter()
                .any(|r| matches!(&r.body,Event::Retract{target,..}if target==&original))
        );
        assert_eq!(d.head(), &before);
        d.rollback(&staged.token)?;
        assert_eq!(d.head(), &before);
        // Same deterministic stage after rollback.
        let c = d.capsule("le capteur ancien")?;
        let correction = d.stage_turn("Non, le capteur ancien est bleu.", &c)?;
        assert_eq!(staged.next, correction.next);
        let oracle = d.archive.checkpoint("scope-A", 17)?;
        assert_eq!(oracle.head, correction.next);
        d.acknowledge(
            &correction.token,
            &correction.readback_selector,
            &correction.next,
        )?;
        assert_eq!(
            &d.archive.records[..original_records.len()],
            original_records.as_slice()
        );
        let c = d.capsule("le capteur ancien")?;
        let query = d.stage_turn("Le relais peut transmettre ?", &c)?;
        assert_ne!(
            query.receipt["world"]["proof"]["why"][0]["verdict"],
            "follows"
        );
        d.acknowledge(&query.token, &query.readback_selector, &query.next)?;
        let frontier = d.capsule("")?;
        let new = d.stage_turn("Le cristal de Varom est violet.", &frontier)?;
        assert_eq!(new.receipt["act"], "observe");
        let oracle = d.archive.checkpoint("scope-A", 17)?;
        assert_eq!(oracle.head, new.next);
        assert_eq!(new.receipt["metrics"]["index_layout_rebuilt"], true);
        d.acknowledge(&new.token, &new.readback_selector, &new.next)?;
        let c = d.capsule("le cristal de Varom")?;
        let recalled = d.stage_turn("Le cristal de Varom est violet ?", &c)?;
        assert_eq!(
            recalled.receipt["world"]["proof"]["why"][0]["verdict"],
            "follows"
        );
        d.acknowledge(&recalled.token, &recalled.readback_selector, &recalled.next)?;
        let c = d.capsule("")?;
        let shift = d.stage_turn("Changeons de sujet.", &c)?;
        d.acknowledge(&shift.token, &shift.readback_selector, &shift.next)?;
        let c = d.capsule("")?;
        let follow = d.stage_turn("Et pourquoi ?", &c)?;
        assert!(follow.receipt["world"]["anchor"].is_null());
        d.acknowledge(&follow.token, &follow.readback_selector, &follow.next)?;
        let c = d.capsule("")?;
        assert!(
            d.stage_turn(
                "Fais des choses impossibles à qualifier dans ce domaine.",
                &c
            )
            .is_err()
        );
        let oracle = d.archive.checkpoint("scope-A", 17)?;
        assert_eq!(oracle.head, *d.head());
        println!(
            "DURABLE_TURN final seq={} retained original={}",
            d.head().version,
            original_records.len()
        );
        if let Ok(path) = std::env::var("DURABLE_TURN_PROJECT") {
            std::fs::write(path,serde_json::to_vec(&json!({"old_head":first,"records":d.archive.records,"head":d.head(),"read":read,"correction":correction,"new":new,"recalled":recalled,"shift":shift,"follow":follow})).unwrap()).unwrap();
        }
        Ok(())
    }
    // Test double for the host's readback and publication. Reconstruct the
    // checkpoint from the entire synthetic journal, not the staged selector.
    fn publish(session: &mut DurableSession, text: &str) -> Result<StagedDelta> {
        let selector = session.capsule("")?;
        let delta = session.stage_turn(text, &selector)?;
        assert_eq!(delta.receipt["status"], "tentative");
        assert_eq!(delta.receipt["external_effect"], false);
        let fresh = session
            .archive
            .checkpoint(&session.head().scope, session.head().context_epoch)?;
        assert_eq!(fresh.head, delta.next);
        let readback = fresh.capsule(&session.archive.records, "")?;
        session.acknowledge(&delta.token, &readback, &fresh.head)?;
        Ok(delta)
    }

    #[test]
    fn v3_closed_goal_head_stays_trusted_after_actor_resume() -> Result<()> {
        let mut records = json!([]);
        for input in [
            "Je prépare un atelier pour huit personnes avec un budget maximum de 96 euros.",
            "Nora est née à Metz et Inès est née à Sète.",
            "Où est-elle née ?",
            "Nora.",
        ] {
            records =
                turn(&json!({"op":"turn","records":records,"text":input}))?["records"].clone();
        }
        let records: Vec<Record> = serde_json::from_value(records).unwrap();
        let mut a = Archive::import(&records)?;
        assert!(a.goal_start.take().is_some());
        // Exactly the previous goal boundary, including the v3 questions.
        let prior = a.checkpoint("scope-A", 17)?.head;
        let mut d = DurableSession::reopen(&records, &prior)?;
        assert_eq!(d.head(), &prior);
        let mut wrong = prior.clone();
        wrong.index_root = "0".repeat(64);
        assert!(DurableSession::reopen(&records, &wrong).is_err());
        let delta = publish(&mut d, "Bonjour")?;
        assert_eq!(delta.expected, prior);
        DurableSession::reopen(&d.archive.records, d.head())?;
        Ok(())
    }

    #[test]
    fn migration_keeps_the_older_social_frontier_until_first_publication() -> Result<()> {
        let mut records = json!([]);
        for input in ["Bonjour !", "Pas très bien, et toi ?", "Je suis stressé."] {
            records =
                turn(&json!({"op":"turn","records":records,"text":input}))?["records"].clone();
        }
        let records: Vec<Record> = serde_json::from_value(records).unwrap();
        let mut session = DurableSession::migrate(&records, "scope-A", 17)?;
        let old = session.head().clone();
        let prior = session.capsule("")?;
        assert_eq!(admit(&old, &prior)?.len(), 1);
        assert_eq!(session.archive.records, records);
        let delta = publish(&mut session, "Bonjour")?;
        assert_eq!(delta.expected, old);
        assert!(session.capsule("")?.entries.len() > 1);
        assert_eq!(
            &session.archive.records[..records.len()],
            records.as_slice()
        );
        DurableSession::reopen(&session.archive.records, session.head())?;
        Ok(())
    }

    #[test]
    fn bdd00f2_index_only_upgrades_on_committed_delta() -> Result<()> {
        let page = turn(
            &json!({"text":"Je veux fabriquer une table, budget maximum 50 euros.","records":[]}),
        )?;
        let records: Vec<Record> = serde_json::from_value(page["records"].clone()).unwrap();
        let mut a = Archive::import(&records)?;
        assert!(a.goal_start.is_some());
        a.append(episode("Ça va ?", "social_exchange", None))?;
        let p = prop("le capteur", "est", "bleu");
        a.append(Event::Observation {
            prop: p.clone(),
            truth: true,
            source: "Le capteur est bleu.".into(),
        })?;
        a.append(episode("Le capteur est bleu.", "observe", Some(p)))?;
        assert!(a.goal_start.is_some());

        // Recreate the historical frontier independently of the fallback:
        // observation cleared goal_start and only the latest Episode remained.
        let current = a.checkpoint("scope-A", 17)?;
        let mut buckets = current.buckets.clone();
        let front = buckets
            .iter_mut()
            .find(|b| b.key == "experience/frontier")
            .unwrap();
        front.seq = vec![a.records.len() - 1];
        front.dependencies = vec!["identity/scope-A".into(), "cognition/pending".into()];
        let it = Merkle::new(
            buckets
                .iter()
                .map(|b| leaf_hash("bucket", b))
                .collect::<Result<Vec<_>>>()?,
        )?;
        let mut old = current.head.clone();
        old.index_root = it.root();
        assert_ne!(old, current.head);
        let mut bad = old.clone();
        bad.records_root.clone_from(&old.index_root);
        assert!(DurableSession::reopen(&a.records, &bad).is_err());
        bad = old.clone();
        bad.index_root.clone_from(&old.records_root);
        assert!(DurableSession::reopen(&a.records, &bad).is_err());
        #[cfg(feature = "lab-archive-worker")]
        {
            worker_call(&json!({"action":"open_begin","head":old}))?;
            worker_call(&json!({"action":"open_batch","records":a.records}))?;
            let result = worker_call(&json!({"action":"open_finish"}))?;
            assert_eq!(result["head"], json!(old));
        }
        let mut session = DurableSession::reopen(&a.records, &old)?;
        let c = session.capsule("")?;
        assert_eq!(admit(&old, &c)?.len(), 1);
        let staged = session.stage_turn("Bonjour", &c)?;
        assert_eq!(staged.expected, old);
        assert_eq!(session.head(), &old);
        assert!(
            session
                .acknowledge(&staged.token, &staged.readback_selector, &old)
                .is_err()
        );
        session.rollback(&staged.token)?;
        assert_eq!(session.head(), &old);
        let delta = publish(&mut session, "Bonjour")?;
        assert_eq!(delta.expected, old);
        assert_eq!(session.head(), &delta.next);
        assert!(admit(session.head(), &c).is_err());
        assert!(session.capsule("")?.entries.len() > 2);
        DurableSession::reopen(&session.archive.records, session.head())?;
        Ok(())
    }

    #[test]
    fn topic_boundary_survives_sparse_subject_recall() -> Result<()> {
        let mut a = Archive::default();
        a.append(Event::Observation {
            prop: prop("Alice", "habite", "Paris"),
            truth: true,
            source: "Alice habite à Paris.".into(),
        })?;
        a.append(episode("Alice habite à Paris.", "grounding_inform", None))?;
        a.append(episode("Changeons de sujet.", "context_shift", None))?;
        for _ in 0..35 {
            a.append(episode("Bonjour", "greeting", None))?;
        }
        a.append(episode("J’aime le thé.", "grounding_inform", None))?;
        let cp = a.checkpoint("scope-A", 17)?;
        let c = cp.capsule(&a.records, "Alice")?;
        let selected = admit(&cp.head, &c)?;
        assert!(selected.iter().any(|r| r.seq == 0));
        assert!(selected.iter().any(|r| r.seq == 2));
        a.append(Event::OpenQuestion {
            topic: "où".into(),
            source: "où ?".into(),
        })?;
        assert!(a.buckets("scope-A", Layout::Legacy).is_err());
        Ok(())
    }

    #[test]
    fn source_closure_includes_all_subjects_and_tombstones_but_stops_at_a_shift() -> Result<()> {
        let mut a = Archive::default();
        for (name, value) in [("le vase", "rond"), ("le colis", "bleu")] {
            let p = prop(name, "est", value);
            a.append(Event::Observation {
                prop: p.clone(),
                truth: true,
                source: name.into(),
            })?;
            a.append(episode(name, "observe", Some(p)))?;
        }
        let target = a.records[2].digest.clone();
        a.append(episode("Autre sujet.", "context_shift", None))?;
        // A transaction with independent targets, only one of them in focus.
        a.append(Event::Retract {
            target: target.clone(),
            source: "Correction.".into(),
        })?;
        for name in ["le sac", "la valise"] {
            a.append(Event::Observation {
                prop: prop(name, "est", "vert"),
                truth: true,
                source: name.into(),
            })?;
        }
        a.append(episode(
            "Correction.",
            "observe",
            Some(prop("le sac", "est", "vert")),
        ))?;
        a.append(episode("Merci", "social", None))?;
        let cp = a.checkpoint("scope-A", 17)?;
        let mut c = cp.capsule(&a.records, "")?;
        let selected = admit(&cp.head, &c)?;
        let ids = selected.iter().map(|r| r.seq).collect::<Vec<_>>();
        assert_eq!(ids, [2, 4, 5, 6, 7, 8, 9]);
        assert!(
            !Memory::replay(&selected)
                .obs
                .iter()
                .any(|(id, _, _)| id == &target)
        );
        c.entries.retain(|e| e.record.seq != 5);
        assert!(admit(&cp.head, &c).is_err());
        Ok(())
    }

    #[test]
    fn ambiguous_reference_and_revision_survive_a_cold_reopen() -> Result<()> {
        let (original, ..) = fixture(500)?;
        let cp = original.checkpoint("scope-A", 17)?;
        let mut d = DurableSession::reopen(&original.records, &cp.head)?;
        publish(&mut d, "Jules habite à Paris et Sarah habite au Mans.")?;
        let q = publish(&mut d, "Où habite-t-elle ?")?;
        assert_eq!(q.receipt["act"], "grounding_ask");
        let mut d = DurableSession::reopen(&d.archive.records, d.head())?;
        let r = publish(&mut d, "Sarah.")?;
        assert_eq!(r.receipt["world"]["answers"][0], q.records[0].digest);
        assert!(r.receipt["text"].as_str().unwrap().contains("Mans"));
        publish(&mut d, "En fait, Sarah habite à Toulouse.")?;
        let mut d = DurableSession::reopen(&d.archive.records, d.head())?;
        let r = publish(&mut d, "Et avant ?")?;
        assert!(r.receipt["text"].as_str().unwrap().contains("Mans"));
        let q = publish(&mut d, "Bonjour, est-ce que le mur est violet")?;
        assert_eq!(q.records.len(), 1);
        Ok(())
    }

    #[test]
    fn a_sparse_subset_cannot_prove_an_unrestricted_total() -> Result<()> {
        let (original, ..) = fixture(35)?;
        let cp = original.checkpoint("scope-A", 17)?;
        let mut d = DurableSession::reopen(&original.records, &cp.head)?;
        for t in [
            "La pêche coûte 2 euros.",
            "La prune coûte 3 euros.",
            "Le melon coûte 4 euros.",
        ] {
            publish(&mut d, t)?;
        }
        let sum = publish(&mut d, "Quel est le prix total ?")?;
        assert_eq!(
            sum.receipt["world"]["interpretation"]["computation"]["numerator"],
            "9"
        );
        for name in ["June", "Lily", "Alice", "Paul", "Noémie"] {
            publish(&mut d, &format!("{name} habite à Lyon."))?;
        }
        let before = d.head().clone();
        let selector = d.capsule("")?;
        let rejected = d.stage_turn("Quel est le prix total ?", &selector);
        assert!(matches!(rejected, Err(e) if e.contains("incomplet")));
        assert_eq!(&before, d.head());
        Ok(())
    }

    #[test]
    fn sparse_goal_replay_keeps_global_ids_after_ten_thousand() -> Result<()> {
        let (original, ..) = fixture(10_000)?;
        let cp = original.checkpoint("scope-A", 17)?;
        let mut d = DurableSession::reopen(&original.records, &cp.head)?;
        let mut short = json!([]);
        for text in [
            "Salut",
            "Ça va et toi ?",
            "Je veux fabriquer une table, budget maximum 50 euros.",
        ] {
            let page = turn(&json!({"text":text,"records":short}))?;
            short = page["records"].clone();
            let delta = publish(&mut d, text)?;
            assert_eq!(delta.receipt["act"], page["act"]);
            assert_eq!(delta.receipt["text"], page["text"]);
            if delta.receipt["act"] == "composite_goal" {
                assert_eq!(
                    delta.receipt["world"]["goal_graph"]["root_digest"],
                    delta.records[0].digest
                );
            }
        }
        let anchor = d.head().archive_head.clone();
        let c = d.capsule("")?;
        assert!(c.entries.len() < 8);
        let mut missing = c.clone();
        missing
            .entries
            .retain(|e| !matches!(e.record.body, Event::Directive { .. }));
        let change = "Finalement, budget maximum 35 euros.";
        assert!(d.stage_turn(change, &missing).is_err());
        let a = d.stage_turn(change, &c)?;
        assert_eq!(a.receipt["act"], "goal_revision");
        assert_eq!(a.receipt["world"]["goal_revision"]["base_version"], anchor);
        assert_eq!(
            a.receipt["world"]["goal_revision"]["operation"]["added_digest"],
            a.records[0].digest
        );
        d.rollback(&a.token)?;
        let b = publish(&mut d, change)?;
        assert_eq!(a.records, b.records);
        assert!(d.stage_turn(change, &c).is_err());
        let mut resumed = DurableSession::reopen(&d.archive.records, d.head())?;
        let current = publish(&mut resumed, "Est-ce compatible avec 40 euros ?")?;
        assert_eq!(
            current.receipt["world"]["goal_spec_query"]["result"]["status"],
            "above_cap"
        );
        let old = publish(&mut resumed, "Quelles étaient les contraintes avant ?")?;
        assert!(old.receipt["text"].as_str().unwrap().contains("50 euros"));
        assert_eq!(
            &resumed.archive.records[..original.records.len()],
            &original.records
        );
        Ok(())
    }

    #[test]
    fn implicit_subject_cannot_publish_an_unproven_fact_after_restart() -> Result<()> {
        let (archive, ..) = fixture(500)?;
        let mut d =
            DurableSession::reopen(&archive.records, &archive.checkpoint("scope-A", 17)?.head)?;
        publish(
            &mut d,
            "Je laisse le double des clés dans la boîte à biscuits.",
        )?;
        let mut d = DurableSession::reopen(&d.archive.records, d.head())?;
        let utterance = publish(&mut d, "Il est trempé.")?;
        assert_eq!(utterance.records.len(), 1);
        assert!(matches!(utterance.records[0].body, Event::Episode { .. }));
        assert!(
            !utterance.receipt["text"]
                .as_str()
                .unwrap()
                .contains("clés est trempé")
        );
        Ok(())
    }

    #[test]
    fn event_edit_reopens_and_retry_reuses_the_binding() -> Result<()> {
        let (archive, ..) = fixture(500)?;
        let mut d =
            DurableSession::reopen(&archive.records, &archive.checkpoint("scope-A", 17)?.head)?;
        let first = publish(&mut d, "Départ lundi.")?;
        publish(&mut d, "Retour dimanche.")?;
        publish(&mut d, "Merci.")?;
        let edit = "On part mardi finalement.";
        let staged = d.stage_turn(edit, &d.capsule("")?)?;
        d.rollback(&staged.token)?;
        let mut d = DurableSession::reopen(&d.archive.records, d.head())?;
        let retry = publish(&mut d, edit)?;
        assert_eq!(retry.next, staged.next);
        assert_eq!(
            retry.receipt["world"]["references"]["selected"]["target"],
            first.records[0].digest
        );
        let mut d = DurableSession::reopen(&d.archive.records, d.head())?;
        assert!(
            publish(&mut d, "Quand est le retour ?")?.receipt["text"]
                .as_str()
                .unwrap()
                .contains("dimanche")
        );
        assert!(
            publish(&mut d, "Quand est le départ ?")?.receipt["text"]
                .as_str()
                .unwrap()
                .contains("mardi")
        );
        Ok(())
    }
    #[test]
    fn open_readings_survive_a_sparse_capsule_and_a_lost_ack() -> Result<()> {
        let (original, ..) = fixture(500)?;
        let cp = original.checkpoint("scope-A", 17)?;
        let mut d = DurableSession::reopen(&original.records, &cp.head)?;
        publish(&mut d, "Ma valise rouge est chez Léa.")?;
        publish(&mut d, "Ma valise verte est chez Max.")?;
        let root = publish(&mut d, "Où est ma valise ?")?;
        assert!(root.receipt["world"]["choice"].is_object());
        for _ in 0..27 {
            publish(&mut d, "Merci.")?;
        }
        let capsule = d.capsule("")?;
        let staged = d.stage_turn("La verte.", &capsule)?;
        assert!(staged.receipt["text"].as_str().unwrap().contains("Max"));
        d.rollback(&staged.token)?;
        let mut d = DurableSession::reopen(&d.archive.records, d.head())?;
        let retry = publish(&mut d, "La verte.")?;
        assert_eq!(retry.next, staged.next);
        assert_eq!(
            retry.receipt["world"]["choice"]["root"],
            root.records[0].digest
        );
        let mut d = DurableSession::reopen(&d.archive.records, d.head())?;
        let correction = publish(&mut d, "Non, l’autre.")?;
        assert!(correction.receipt["text"].as_str().unwrap().contains("Léa"));
        assert_eq!(correction.records.len(), 1);
        Ok(())
    }

    #[test]
    fn archived_distractions_preserve_competing_appointments_and_the_goal() -> Result<()> {
        let (archive, ..) = fixture(500)?;
        let mut d =
            DurableSession::reopen(&archive.records, &archive.checkpoint("scope-A", 17)?.head)?;
        publish(&mut d, "J’ai rendez-vous avec Nina lundi à 14 h.")?;
        publish(&mut d, "J’ai rendez-vous avec Léon jeudi à 17 h.")?;
        for _ in 0..8 {
            publish(&mut d, "Quelle heure avec Léon ?")?;
        }
        let mut d = DurableSession::reopen(&d.archive.records, d.head())?;
        let question = publish(&mut d, "Finalement à 18 h.")?;
        let text = question.receipt["text"].as_str().unwrap();
        assert!(
            text.contains("Nina") && text.contains("Léon") && text.contains('?'),
            "{text}"
        );
        let mut d =
            DurableSession::reopen(&archive.records, &archive.checkpoint("scope-B", 18)?.head)?;
        let project = publish(&mut d, "Je voudrais fabriquer un bureau.")?;
        let aside = publish(&mut d, "Moi c’est Jo, enchantée.")?;
        assert_eq!(aside.receipt["act"], "grounding_v5_listen");
        let mut d = DurableSession::reopen(&d.archive.records, d.head())?;
        let soft = publish(&mut d, "Merci, et avec du pin si possible.")?;
        assert_eq!(
            soft.receipt["world"]["continuation"]["root"],
            project.records[0].digest
        );
        assert_eq!(
            publish(&mut d, "Et si budget 60 ?")?.receipt["act"],
            "goal_ask"
        );
        Ok(())
    }

    #[test]
    fn archived_preference_and_pending_question_survive_reopen() -> Result<()> {
        let (original, ..) = fixture(500)?;
        let cp = original.checkpoint("scope-A", 17)?;
        let mut d = DurableSession::reopen(&original.records, &cp.head)?;
        let project = publish(&mut d, "Je voudrais fabriquer un bureau.")?;
        let soft = publish(&mut d, "Merci, et avec du pin si possible.")?;
        assert_eq!(soft.receipt["act"], "goal_change");
        assert_eq!(
            soft.receipt["world"]["continuation"]["root"],
            project.records[0].digest
        );
        assert_eq!(
            soft.receipt["world"]["continuation"]["specification"]["kind"],
            "prefer_include"
        );
        assert_eq!(soft.records.len(), 2);
        let q = publish(&mut d, "Et si budget 60 ?")?;
        assert_eq!(q.receipt["act"], "goal_ask");
        assert_eq!(q.records.len(), 1);
        let mut d = DurableSession::reopen(&d.archive.records, d.head())?;
        let simulation = publish(&mut d, "En euros.")?;
        assert_eq!(simulation.receipt["act"], "goal_simulate");
        assert_eq!(
            simulation.receipt["world"]["continuation"]["answers"][0],
            q.records[0].digest
        );
        assert_eq!(
            simulation.receipt["world"]["continuation"]["base_version"],
            soft.records[1].digest
        );
        assert_eq!(simulation.records.len(), 1);
        let c = d.capsule("")?;
        let active = admit(d.head(), &c)?;
        assert_eq!(
            active
                .iter()
                .filter(|r| matches!(r.body, Event::Directive { .. }))
                .count(),
            2
        );
        Ok(())
    }

    #[test]
    fn archive_scope_blocks_fact_and_directive_injection() -> Result<()> {
        let (_, legacy, _) = fixture(0)?;
        let mut d = DurableSession::migrate(&legacy, "scope-A", 17)?;
        let root = publish(&mut d, "Je veux fabriquer une chaise.")?;
        assert_eq!(root.receipt["act"], "project_plan");
        assert_eq!(root.receipt["world"]["anchor"], root.records[0].digest);
        let mut wrong = d.capsule("")?;
        wrong.scope = "scope-B".into();
        assert!(d.stage_turn("Ajoute une contrainte.", &wrong).is_err());
        for (text, class) in [
            ("« Le capteur ancien est vert. »", "scope_mention"),
            (
                "Une amie dit que le capteur ancien est jaune.",
                "scope_reported",
            ),
            ("« Finalement, budget maximum 7 euros. »", "scope_mention"),
            (
                "Si le capteur est allumé, alors le relais est bleu ?",
                "scope_hypothetical",
            ),
        ] {
            let p = publish(&mut d, text)?;
            assert_eq!(p.receipt["act"], class);
            assert_eq!(p.receipt["world"]["admission"]["authority"], false);
            assert!(matches!(
                p.records.as_slice(),
                [Record {
                    body: Event::Episode { focus: None, .. },
                    ..
                }]
            ));
        }
        let mut detached = Archive::default();
        detached.append(root.records[0].body.clone())?;
        assert!(detached.checkpoint("scope-A", 17).is_err());
        assert!(
            detached
                .append(episode(
                    "« Je veux fabriquer une chaise. »",
                    "project_plan",
                    None
                ))
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn full_goal_capsule_refuses_instead_of_forgetting() -> Result<()> {
        let (_, legacy, _) = fixture(0)?;
        let mut d = DurableSession::migrate(&legacy, "scope-A", 17)?;
        publish(&mut d, "Je veux fabriquer une table.")?;
        let available = MAX_CAPSULE_RECORDS - d.capsule("")?.entries.len();
        for _ in 0..available {
            d.archive.append(episode("Merci", "social", None))?;
        }
        d.checkpoint = d.archive.checkpoint("scope-A", 17)?;
        let c = d.capsule("")?;
        assert_eq!(c.entries.len(), MAX_CAPSULE_RECORDS);
        let before = d.archive.records.clone();
        assert!(d.stage_turn("Merci", &c).is_err());
        assert_eq!(d.archive.records, before);
        assert_eq!(d.head(), &c.head);
        publish(&mut d, "Changeons de sujet.")?;
        assert!(
            d.capsule("")?
                .entries
                .iter()
                .all(|e| !matches!(e.record.body, Event::Directive { .. }))
        );
        Ok(())
    }

    #[cfg(feature = "lab-archive-worker")]
    #[test]
    fn recovered_readback_checks_the_index_against_the_reopened_head() -> Result<()> {
        let (_, records, _) = fixture(0)?;
        let migration = worker_call(&json!({
            "action":"migrate","scope":"scope-A","context_epoch":17,"records":records
        }))?;
        let initial = &migration["selector"];
        let delta = worker_call(&json!({
            "action":"stage","text":"Merci","readback":initial
        }))?;
        let verify =
            |capsule: &Value| worker_call(&json!({"action":"verify_readback","readback":capsule}));
        assert!(verify(initial).is_err());
        // Simulate a durable publication with a missing acknowledgement.
        worker_call(&json!({"action":"open_begin","head":delta["next"]}))?;
        worker_call(&json!({"action":"open_batch","records":records}))?;
        worker_call(&json!({"action":"open_batch","records":delta["records"]}))?;
        worker_call(&json!({"action":"open_finish"}))?;
        assert!(verify(initial).is_err());
        let actual = &delta["readback_selector"];
        let mut damaged = actual.clone();
        damaged["index"][0]["bucket"]["dependencies"] = json!(["absent"]);
        assert_eq!(damaged["entries"], actual["entries"]);
        assert_eq!(verify(&damaged).unwrap_err(), "index altéré");
        let mut incomplete = actual.clone();
        incomplete["entries"].as_array_mut().unwrap().pop().unwrap();
        assert!(verify(&incomplete).is_err());
        let verified = verify(actual)?;
        assert_eq!(verified["head"], delta["next"]);
        assert_eq!(verified["status"], "verified");
        assert_eq!(verify(actual)?, verified);
        Ok(())
    }

    #[cfg(feature = "lab-archive-worker")]
    #[test]
    fn native_worker_streaming_open_and_actual_turn() -> Result<()> {
        let (a, _, _) = fixture(1000)?;
        let checkpoint = a.checkpoint("scope-A", 17)?;
        let call = |action: &str, body: Value| {
            let mut p = body;
            p["op"] = json!("archive_worker");
            p["action"] = json!(action);
            turn(&p)
        };
        call("open_begin", json!({"head":checkpoint.head}))?;
        for chunk in a.records.chunks(128) {
            call("open_batch", json!({"records":chunk}))?;
        }
        let opened = call("open_finish", json!({}))?;
        assert_eq!(opened["head"], json!(checkpoint.head));
        let s = call("selector", json!({"text":"Le relais peut transmettre ?"}))?;
        let d = call(
            "stage",
            json!({"text":"Le relais peut transmettre ?","readback":s["selector"]}),
        )?;
        assert_eq!(d["receipt"]["act"], "query");
        assert_eq!(
            d["receipt"]["world"]["proof"]["why"][0]["verdict"],
            "follows"
        );
        let commit = call(
            "commit",
            json!({"token":d["token"],"readback":d["readback_selector"],"published_head":d["next"]}),
        )?;
        assert_eq!(commit["head"], d["next"]);
        Ok(())
    }
}
