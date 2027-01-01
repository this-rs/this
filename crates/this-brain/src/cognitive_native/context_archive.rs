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
#[derive(Default)]
#[cfg_attr(test, derive(Clone))]
struct Archive {
    records: Vec<Record>,
    by_digest: BTreeMap<String, usize>,
    subjects: BTreeMap<String, BTreeSet<usize>>,
    active: BTreeSet<String>,
    pending: BTreeMap<String, String>,
    // Derived only from validated Directive + Episode pairs. Archives from
    // before directive support keep exactly their old frontier and head.
    goal_start: Option<usize>,
}
#[cfg(test)]
fn selected_source_key(episode: &str) -> String {
    format!("goal-source/{episode}")
}

fn keys(body: &Event) -> Vec<String> {
    match body {
        Event::Observation { prop, .. } => vec![format!("knowledge/{}", normal(&prop.subject))],
        #[cfg(test)]
        Event::GoalLifecycleV1 { transition } => vec![transition.identity.key()],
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
        #[cfg(test)]
        if matches!(&body,Event::GoalLifecycleV1{transition} if transition.selected.is_some()) {
            return Err("selected goal requires an atomic batch".into());
        }
        self.append_record(body)
    }
    fn append_record(&mut self, body: Event) -> Result<()> {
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
            #[cfg(test)]
            Event::GoalLifecycleV1 { transition } if transition.selected.is_some() => {
                // Source revalidation needs the contiguous prefix. Never
                // admit a source that cannot be included in a bounded capsule.
                if r.seq as usize >= MAX_CAPSULE_RECORDS {
                    return Err("selected source prefix hors budget".into());
                }
                goal_lifecycle_contract::validate(&self.records, &r)?;
            }
            #[cfg(test)]
            Event::GoalLifecycleV1 { transition } => {
                let key = transition.identity.key();
                let history = self
                    .subjects
                    .get(&key)
                    .into_iter()
                    .flatten()
                    .map(|&i| &self.records[i]);
                goal_lifecycle_contract::validate(history, &r)?;
            }
            Event::Observation { prop, source, .. } if prop.valid() && source.len() <= 1024 => {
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
                self.active.remove(target);
            }
            Event::Episode {
                input,
                output,
                act,
                focus,
            } if input.len() <= 1024 && output.len() <= 4000 => {
                self.admit_goal_episode(input, output, act, focus)?;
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
        if !matches!(r.body, Event::Directive { .. } | Event::Episode { .. }) {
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

    /// A separately staged in-memory copy, not a second store. No published
    /// head is migrated here. Commit the entire selected group only after
    /// both source-bound capsules have been constructed and verified.
    #[cfg(test)]
    fn append_selected_batch(
        &mut self,
        transitions: &[goal_lifecycle_contract::Transition],
        scope: &str,
        epoch: u64,
    ) -> Result<Checkpoint> {
        if transitions.is_empty() || transitions.iter().any(|t| t.selected.is_none()) {
            return Err("expected native selected batch".into());
        }
        if self
            .records
            .len()
            .checked_add(transitions.len())
            .is_none_or(|n| n > MAX_CAPSULE_RECORDS)
        {
            return Err("selected source prefix hors budget".into());
        }
        let mut staged = self.clone();
        let mut roots = BTreeSet::new();
        for t in transitions {
            roots.insert(t.identity.key());
            staged.append_record(Event::GoalLifecycleV1 {
                transition: t.clone(),
            })?;
        }
        let checkpoint = staged.checkpoint(scope, epoch)?;
        for root in roots {
            let capsule = checkpoint.capsule(&staged.records, &root)?;
            admit(&checkpoint.head, &capsule)?;
        }
        *self = staged;
        Ok(checkpoint)
    }
    /// Exact native source index: the full original prefix plus the complete
    /// selected batch, not a guessed compact proof. All source keys and root
    /// links are derived from the validated journal.
    #[cfg(test)]
    fn selected_source_buckets(&self, scope: &str) -> Result<Vec<Bucket>> {
        goal_lifecycle_contract::validate_batches(&self.records)?;
        let mut sources = BTreeMap::<String, Vec<usize>>::new();
        for (key, seq) in &self.subjects {
            if !key.starts_with("goal/") {
                continue;
            }
            let mut required = seq.clone();
            for &i in seq {
                let Event::GoalLifecycleV1 { transition } = &self.records[i].body else {
                    return Err("invalid goal index".into());
                };
                if let Some(e) = &transition.selected {
                    let source_key = selected_source_key(&e.episode);
                    let start = *self
                        .by_digest
                        .get(&e.episode)
                        .ok_or("selected source absent")?;
                    let count = self.records[start + 1..]
                        .iter()
                        .take_while(|r| {
                            matches!(&r.body,Event::GoalLifecycleV1{transition}
                        if transition.selected.as_ref().is_some_and(|s| s.episode==e.episode))
                        })
                        .count();
                    let end = start.checked_add(count).ok_or("selected source overflow")?;
                    if end >= MAX_CAPSULE_RECORDS {
                        return Err("selected source prefix hors budget".into());
                    }
                    let entries = (0..=end).collect::<Vec<_>>();
                    required.extend(entries.iter().copied());
                    if let Some(previous) = sources.insert(source_key, entries.clone()) {
                        if previous != entries {
                            return Err("inconsistent selected source closure".into());
                        }
                    }
                }
            }
            let state =
                goal_lifecycle_contract::replay(required.iter().map(|&i| &self.records[i]), key)?
                    .ok_or("goal index missing history")?;
            if state.identity.scope != scope {
                return Err("goal outside checkpoint scope".into());
            }
        }
        Ok(sources
            .into_iter()
            .map(|(key, seq)| Bucket {
                key,
                seq,
                dependencies: vec![format!("identity/{scope}")],
            })
            .collect())
    }
    fn buckets(&self, scope: &str) -> Result<Vec<Bucket>> {
        if matches!(
            self.records.last().map(|r| &r.body),
            Some(Event::Directive { .. })
        ) {
            return Err("directive sans épisode de projet correspondant".into());
        }
        #[cfg(test)]
        let selected_sources = self.selected_source_buckets(scope)?;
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
                #[cfg(test)]
                for &i in v {
                    if let Event::GoalLifecycleV1 { transition } = &self.records[i].body {
                        if let Some(e) = &transition.selected {
                            dependencies.insert(selected_source_key(&e.episode));
                        }
                    }
                }
                Bucket {
                    key: k.clone(),
                    seq: v.iter().copied().collect(),
                    dependencies: dependencies.into_iter().collect(),
                }
            })
            .collect::<Vec<_>>();
        #[cfg(test)]
        buckets.extend(selected_sources);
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
        if let Some(first) = self.goal_start {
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
            dependencies: vec![identity_key, "cognition/pending".into()],
        });
        buckets.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(buckets)
    }
    fn checkpoint(&self, scope: &str, epoch: u64) -> Result<Checkpoint> {
        let buckets = self.buckets(scope)?;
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
    fn make_checkpoint(
        &self,
        scope: &str,
        epoch: u64,
        buckets: Vec<Bucket>,
        rt: Merkle,
        it: Merkle,
    ) -> Result<Checkpoint> {
        let schema = "elun-resume-v1";
        #[cfg(test)]
        let schema = if buckets.iter().any(|b| b.key.starts_with("goal/")) {
            "elun-goal-resume-v1"
        } else {
            schema
        };
        let head = Head {
            schema: schema.into(),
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
        #[cfg(test)]
        if (old.head.schema == "elun-goal-resume-v1")
            != self.subjects.keys().any(|k| k.starts_with("goal/"))
        {
            return Err("goal archive migration is not implicit".into());
        }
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
        let buckets = self.buckets(&old.head.scope)?;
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
        let selector = normal(subject);
        #[cfg(test)]
        let selector = if self.head.schema == "elun-goal-resume-v1" {
            if !subject.starts_with("goal/") || subject.len() != 69 {
                return Err("goal capsule requires an exact goal index".into());
            }
            subject.to_owned()
        } else {
            selector
        };
        if !subject.trim().is_empty() {
            #[cfg(test)]
            if self.head.schema == "elun-goal-resume-v1" {
                pending.push(selector.clone());
            } else {
                pending.push(format!("knowledge/{selector}"));
            }
            #[cfg(not(test))]
            pending.push(format!("knowledge/{selector}"));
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
            #[cfg(test)]
            schema: self.head.schema.clone(),
            #[cfg(not(test))]
            schema: "elun-resume-v1".into(),
            scope: self.head.scope.clone(),
            context_epoch: self.head.context_epoch,
            expected_version: self.head.version,
            observed_version: self.head.version,
            loaded_ranges: ranges.clone(),
            required_ranges: ranges,
            head: self.head.clone(),
            subject: selector,
            entries,
            index,
        })
    }
}
pub(super) fn admit(trusted: &Head, c: &Resume) -> Result<Vec<Record>> {
    let schema_known = c.schema == "elun-resume-v1";
    #[cfg(test)]
    let schema_known = schema_known
        || (c.schema == "elun-goal-resume-v1"
            && c.subject.starts_with("goal/")
            && c.subject.len() == 69);
    #[cfg(test)]
    let schema_known = schema_known && c.schema == trusted.schema;
    if !schema_known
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
        #[cfg(test)]
        if c.schema == "elun-goal-resume-v1" {
            pending.push(c.subject.clone());
        } else {
            pending.push(format!("knowledge/{}", c.subject));
        }
        #[cfg(not(test))]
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
    let records = records.into_values().cloned().collect::<Vec<_>>();
    #[cfg(test)]
    if c.schema == "elun-goal-resume-v1" {
        // For each selected target require its exact source bucket to be
        // present, contiguous and globally indexed, then independently replay
        // the complete multi-act batch. Unrelated sparse frontier records are
        // never mistaken for a source prefix.
        let target = buckets.get(&c.subject).ok_or("goal index absent")?;
        for r in &records {
            if let Event::GoalLifecycleV1 { transition } = &r.body {
                if transition.identity.key() != c.subject {
                    continue;
                }
                if let Some(e) = &transition.selected {
                    let key = selected_source_key(&e.episode);
                    if !target.dependencies.contains(&key) {
                        return Err("goal source dependency absent".into());
                    }
                    let source = buckets.get(&key).ok_or("source bucket absent")?;
                    if source.seq.len() > MAX_CAPSULE_RECORDS
                        || !source.seq.iter().copied().eq(0..source.seq.len())
                    {
                        return Err("source prefix not complete and bounded".into());
                    }
                    let selected = source
                        .seq
                        .iter()
                        .map(|&i| {
                            records
                                .iter()
                                .find(|r| r.seq as usize == i)
                                .cloned()
                                .ok_or("source record absent")
                        })
                        .collect::<std::result::Result<Vec<_>, _>>()?;
                    goal_lifecycle_contract::validate_batches(&selected)?;
                    let i = selected
                        .iter()
                        .position(|r| r.digest == e.episode)
                        .ok_or("source episode absent")?;
                    let expected = act_dispatch::native_goal_evidence(
                        &selected[..=i],
                        &e.episode,
                        &e.scope,
                        &e.owner,
                    )?;
                    if selected.len() != i + 1 + expected.len() {
                        return Err("source batch not complete".into());
                    }
                }
            }
        }
        let state = goal_lifecycle_contract::replay(&records, &c.subject)?
            .ok_or("goal capsule missing history: UNKNOWN")?;
        if state.identity.scope != trusted.scope {
            return Err("goal capsule wrong scope".into());
        }
    }
    Ok(records)
}
/// Distinct readset witness, not a Resume, GoalLifecycleV1 proof or
/// replacement of the full-prefix reader. Its trusted head is constructed
/// by the actual archive indexer over verified records.
#[cfg(any(test, feature = "lab-durable-context"))]
const ACT_READ_SCHEMA: &str = "elun-act-read-v1";
#[cfg(any(test, feature = "lab-durable-context"))]
const ACT_HEAD_KEY: &str = "cognition/act-producer-head";
#[cfg(any(test, feature = "lab-durable-context"))]
const ACT_BOUNDARY_KEY: &str = "cognition/act-producer-social-boundary";
// A separate serialized-read budget, not an increase to the 64-record
// archive cap. Valid but oversized readsets are refused.
#[cfg(any(test, feature = "lab-durable-context"))]
const MAX_ACT_READ_BYTES: usize = 64 * 1024;
#[cfg(any(test, feature = "lab-durable-context"))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ActReadCapsule {
    head: Head,
    raw_digest: String,
    entries: Vec<Entry>,
    index: Vec<IndexEntry>,
}
#[cfg(any(test, feature = "lab-durable-context"))]
impl Archive {
    /// Cold replay of the actual journal and its semantic index. The head
    /// must come from the trusted caller, never from the serialized capsule.
    #[cfg(test)]
    fn reopen_act_read(records: &[Record], trusted: &Head) -> Result<Checkpoint> {
        if trusted.schema != ACT_READ_SCHEMA {
            return Err("unsupported act read head".into());
        }
        let mut archive = Self::default();
        for r in records {
            archive.insert(r.clone())?;
        }
        let checkpoint = archive.checkpoint_act_read(&trusted.scope, trusted.context_epoch)?;
        if &checkpoint.head != trusted {
            return Err("cold act read head mismatch".into());
        }
        Ok(checkpoint)
    }
    #[cfg(test)]
    fn checkpoint_act_read(&self, scope: &str, epoch: u64) -> Result<Checkpoint> {
        let base = self.checkpoint(scope, epoch)?;
        self.derive_act_read(&base)
    }

    /// The derived read index is local to this validated checkpoint. It
    /// does not replace its published index or introduce another CAS head.
    fn derive_act_read(&self, base: &Checkpoint) -> Result<Checkpoint> {
        let last = self.records.last().ok_or("archive vide")?;
        if base.head.version != self.records.len()
            || base.head.archive_head != last.digest
            || base.head.records_root != base.rt.root()
            || base.head.index_root != base.it.root()
        {
            return Err("act read source checkpoint divergent".into());
        }
        let scope = &base.head.scope;
        let epoch = base.head.context_epoch;
        let identity = format!("identity/{scope}");
        let mut buckets = base.buckets.clone();
        // These are semantic index answers from the complete native journal,
        // not an absence guessed from a sparse set of returned records.
        buckets.push(Bucket {
            key: ACT_HEAD_KEY.into(),
            seq: vec![last.seq as usize],
            dependencies: vec![identity.clone()],
        });
        buckets.push(Bucket {
            key: ACT_BOUNDARY_KEY.into(),
            seq: social_exchange::social_boundary(&self.records)
                .map(|r| vec![r.seq as usize])
                .unwrap_or_default(),
            dependencies: vec![identity],
        });
        buckets.sort_by(|a, b| a.key.cmp(&b.key));
        // Reuse the authenticated checkpoint's record Merkle tree; only
        // the additional local index is built. No full record rehash.
        let rt = base.rt.clone();
        let it = Merkle::new(
            buckets
                .iter()
                .map(|b| leaf_hash("bucket", b))
                .collect::<Result<Vec<_>>>()?,
        )?;
        let mut checkpoint = self.make_checkpoint(scope, epoch, buckets, rt, it)?;
        checkpoint.head.schema = ACT_READ_SCHEMA.into();
        Ok(checkpoint)
    }
}
#[cfg(any(test, feature = "lab-durable-context"))]
impl Checkpoint {
    fn act_read_capsule(&self, records: &[Record], raw: &str) -> Result<ActReadCapsule> {
        if self.head.schema != ACT_READ_SCHEMA {
            return Err("wrong act read schema".into());
        }
        let identity = format!("identity/{}", self.head.scope);
        let mut index = Vec::new();
        let mut seq = BTreeSet::new();
        for key in [identity.as_str(), ACT_HEAD_KEY, ACT_BOUNDARY_KEY] {
            let i = self
                .buckets
                .binary_search_by(|b| b.key.as_str().cmp(key))
                .map_err(|_| "required act read index absent")?;
            let b = &self.buckets[i];
            seq.extend(b.seq.iter().copied());
            index.push(IndexEntry {
                bucket: b.clone(),
                proof: self.it.inclusion(i)?,
            });
        }
        let entries = seq
            .iter()
            .map(|&i| {
                Ok(Entry {
                    record: records.get(i).ok_or("act read source absent")?.clone(),
                    proof: self.rt.inclusion(i)?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(ActReadCapsule {
            head: self.head.clone(),
            raw_digest: hash(&raw.trim())?,
            entries,
            index,
        })
    }
}
/// Read back serialized proof bytes against an independently supplied head.
/// This does not publish that head or authorize a tool.
#[cfg(any(test, feature = "lab-durable-context"))]
fn restore_act_read(trusted: &Head, bytes: &[u8], raw: &str) -> Result<Value> {
    if bytes.len() > MAX_ACT_READ_BYTES {
        return Err("act read serialized capsule hors budget".into());
    }
    let capsule: ActReadCapsule = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    admit_act_read(trusted, &capsule, raw)
}
#[cfg(any(test, feature = "lab-durable-context"))]
fn admit_act_read(trusted: &Head, c: &ActReadCapsule, raw: &str) -> Result<Value> {
    if trusted.schema != ACT_READ_SCHEMA
        || &c.head != trusted
        || trusted.version == 0
        || c.raw_digest != hash(&raw.trim())?
        || c.index.len() != 3
        || c.entries.len() > 2
    {
        return Err("act read scope/head/source mismatch".into());
    }
    let identity = format!("identity/{}", trusted.scope);
    let mut buckets = BTreeMap::new();
    for e in &c.index {
        if e.proof.count != trusted.buckets
            || !check_leaf(
                leaf_hash("bucket", &e.bucket)?,
                &e.proof,
                &trusted.index_root,
            )?
            || buckets.insert(e.bucket.key.as_str(), &e.bucket).is_some()
        {
            return Err("act read index membership invalid".into());
        }
    }
    let owner = buckets
        .get(identity.as_str())
        .ok_or("identity bucket absent")?;
    let head = buckets
        .get(ACT_HEAD_KEY)
        .ok_or("latest record bucket absent")?;
    let boundary = buckets
        .get(ACT_BOUNDARY_KEY)
        .ok_or("social boundary absence not proven")?;
    if !owner.seq.is_empty()
        || !owner.dependencies.is_empty()
        || head.dependencies != vec![identity.clone()]
        || boundary.dependencies != vec![identity]
        || head.seq != vec![trusted.version - 1]
        || boundary.seq.len() > 1
    {
        return Err("act read closure shape invalid".into());
    }
    let required = head
        .seq
        .iter()
        .chain(&boundary.seq)
        .copied()
        .collect::<BTreeSet<_>>();
    let mut admitted = BTreeMap::new();
    for e in &c.entries {
        let r = &e.record;
        let i = r.seq as usize;
        if e.proof.index != i
            || e.proof.count != trusted.version
            || record(r.seq, r.previous.clone(), r.body.clone())?.digest != r.digest
            || !check_leaf(leaf_hash("record", r)?, &e.proof, &trusted.records_root)?
            || admitted.insert(i, r).is_some()
        {
            return Err("act read record membership invalid".into());
        }
    }
    if required != admitted.keys().copied().collect() {
        return Err("act read records incomplete".into());
    }
    let selected = admitted.into_values().cloned().collect::<Vec<_>>();
    if selected.last().map(|r| r.digest.as_str()) != Some(trusted.archive_head.as_str())
        || social_exchange::social_boundary(&selected).map(|r| r.seq as usize)
            != boundary.seq.first().copied()
    {
        return Err("act read frontier/boundary inconsistent".into());
    }
    // Only the explicit start_plan producer may use this closure. The old
    // Resume and full-prefix native_goal_evidence stay untouched.
    act_dispatch::producer_read_receipt(raw, &selected)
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
        let checkpoint = archive.checkpoint(scope, epoch)?;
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
        let checkpoint = archive.checkpoint(&trusted.scope, trusted.context_epoch)?;
        if &checkpoint.head != trusted {
            return Err("archive durable divergente".into());
        }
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
        self.checkpoint.capsule(&self.archive.records, subject)
    }

    #[cfg(feature = "lab-durable-context")]
    fn act_read_checkpoint(&self, trusted: &Head) -> Result<Checkpoint> {
        if self.tentative.is_some()
            || &self.checkpoint.head != trusted
            || trusted.schema != "elun-resume-v1"
        {
            return Err("act read requires the current published archive head".into());
        }
        self.archive.derive_act_read(&self.checkpoint)
    }
    // The host-facing path also uses the existing outer speech admission.
    // The producer-specific oracle itself still measures only its readset.
    #[cfg(feature = "lab-durable-context")]
    fn act_read_input(raw: &str) -> Result<()> {
        if raw.trim().is_empty() || raw.trim().len() > 1024 {
            return Err("raw message outside contract".into());
        }
        let utterance = turn_utterance(raw.trim());
        if speech_admission::admit(utterance.text, utterance.question)
            .is_some_and(|s| s != speech_admission::Scope::Gratitude)
        {
            return Err("act read outside direct speech admission".into());
        }
        Ok(())
    }
    /// Read-only experimental native host operation. The caller must first
    /// read the exact canonical RecoveryStore head for this session.
    #[cfg(feature = "lab-durable-context")]
    pub(super) fn prepare_act_read(&self, trusted: &Head, raw: &str) -> Result<Vec<u8>> {
        Self::act_read_input(raw)?;
        let checkpoint = self.act_read_checkpoint(trusted)?;
        let capsule = checkpoint.act_read_capsule(&self.archive.records, raw)?;
        let bytes = serde_json::to_vec(&capsule).map_err(|e| e.to_string())?;
        // Do not export a proof outside its qualified producer or byte budget.
        restore_act_read(&checkpoint.head, &bytes, raw)?;
        Ok(bytes)
    }
    #[cfg(feature = "lab-durable-context")]
    pub(super) fn qualify_act_read(
        &self,
        trusted: &Head,
        raw: &str,
        bytes: &[u8],
    ) -> Result<Value> {
        if bytes.len() > MAX_ACT_READ_BYTES {
            return Err("act read serialized capsule hors budget".into());
        }
        Self::act_read_input(raw)?;
        let checkpoint = self.act_read_checkpoint(trusted)?;
        restore_act_read(&checkpoint.head, bytes, raw)
    }
    /// Resolve the same utterance that will be interpreted by stage_turn.
    /// This only selects readback scope; actual facts are admitted in stage_turn.
    #[cfg(any(test, feature = "lab-archive-worker"))]
    fn selector_for_turn(&self, raw: &str) -> Result<Resume> {
        let raw = raw.trim();
        if raw.is_empty() || raw.len() > 1024 {
            return Err("texte hors contrat".into());
        }
        let utterance = turn_utterance(raw);
        let frontier = self.capsule("")?;
        if speech_admission::admit(utterance.text, utterance.question)
            .is_some_and(|s| s != speech_admission::Scope::Gratitude)
        {
            // Such material is admitted only as an episode, not as a fact
            // or permission; there is no need to read referenced knowledge.
            return Ok(frontier);
        }
        let r = admit(self.head(), &frontier)?;
        let focus = context_followup::active_focus(&r);
        let candidate = factual_correction_body(utterance.text).unwrap_or(utterance.text);
        let n = normal(candidate);
        let exact = relation(candidate, focus.as_ref()).map(|(p, _)| normal(&p.subject));
        let subject = if let Some(subject) = exact {
            if self
                .archive
                .subjects
                .contains_key(&format!("knowledge/{subject}"))
            {
                subject
            } else {
                String::new()
            }
        } else {
            let words = n.split_whitespace().collect::<Vec<_>>();
            let hits = self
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
            } else if hits.is_empty() {
                focus
                    .filter(|p| {
                        self.archive
                            .subjects
                            .contains_key(&format!("knowledge/{}", normal(&p.subject)))
                    })
                    .map(|p| normal(&p.subject))
                    .unwrap_or_default()
            } else {
                return Err("plusieurs sujets possibles : précise la portée".into());
            }
        };
        self.capsule(&subject)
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
        let TurnUtterance {
            greeting: hello,
            text: utterance,
            normalized: n,
            question: isq,
        } = turn_utterance(text);
        let correction = factual_correction_body(utterance);
        let candidate = correction.unwrap_or(utterance);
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
        let local = local_plan(utterance, &selected);
        let scope = speech_admission::admit(utterance, isq);
        let (act, mut parts) = if let Some(plan) = local {
            use conversation_bridge::Plan;
            let (act, parts, world, directives) = match plan {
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
        } else if let Some(rule) =
            re(r"(?i)^si\s+(.+?)\s*,?\s+alors\s+(.+)$").captures(tidy(utterance))
        {
            if isq {
                return Err("interrogation sans admission de règle ; journal intact".into());
            }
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
                let phrase = p.phrase(truth);
                new_focus = Some(p);
                ("observe", vec![format!("Observation déclarée : {phrase}")])
            }
        } else {
            return Err(
                "tour hors domaine du raccord archive expérimental ; journal intact".into(),
            );
        };
        reject_question_fact_writes(isq, &changes)?;
        if let Some(greeting) = hello {
            parts.insert(0, greeting);
        }
        let (chosen, decision) = select_native(vec![(act, 1)])?;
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
        // A newly staged restricted episode must be replayable by the
        // classic verifier before it can enter the durable journal. Do not
        // reinterpret existing records on cold reopen: the current digest
        // has no per-episode admission version.
        if act.starts_with("scope_") {
            speech_admission::verify_episode(text, &output, act, &new_focus)?;
        }
        changes.push(Event::Episode {
            input: text.into(),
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
            let checkpoint = archive.checkpoint(&head.scope, head.context_epoch)?;
            if checkpoint.head != head {
                return Err("archive durable divergente".into());
            }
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
            worker_session(|s| Ok(json!({"selector":s.selector_for_turn(text)?,"head":s.head()})))
        }
        "stage" => {
            let readback: Resume =
                serde_json::from_value(input["readback"].clone()).map_err(|e| e.to_string())?;
            let text = input["text"].as_str().ok_or("texte absent")?;
            worker_session(|s| Ok(json!(s.stage_turn(text, &readback)?)))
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
    fn archive_and_classic_normalize_before_admitting_facts() -> Result<()> {
        let (_, legacy, _) = fixture(0)?;
        for (text, question) in [
            ("Bonjour, est-ce que le capteur ancien est rouge", true),
            ("Le capteur ancien est-il rouge", true),
            (
                "Salut, une revue rapporte : le capteur ancien est jaune",
                false,
            ),
        ] {
            let input = turn_utterance(text);
            assert_eq!(input.question, question);
            if !question {
                assert_eq!(
                    speech_admission::admit(input.text, input.question),
                    Some(speech_admission::Scope::Reported)
                );
            }
            // Exact previously admitted source journal, not fabricated facts.
            let page = turn(&json!({"text":text,"records":legacy}))?;
            if question {
                assert_eq!(page["act"], "query");
                assert_eq!(page["world"]["proof"]["why"][0]["verdict"], "follows");
            } else {
                assert_eq!(page["act"], "scope_reported");
            }
            let page_records: Vec<Record> =
                serde_json::from_value(page["records"].clone()).map_err(|e| e.to_string())?;
            assert_eq!(&page_records[..legacy.len()], legacy.as_slice());
            assert!(matches!(
                &page_records[legacy.len()..],
                [Record {
                    body: Event::Episode { input, .. },
                    ..
                }] if input == text
            ));
            let mut session = DurableSession::migrate(&legacy, "scope-A", 17)?;
            let previous = session.head().clone();
            let capsule = session.selector_for_turn(text)?;
            assert_eq!(
                capsule.subject,
                if question { "le capteur ancien" } else { "" }
            );
            let delta = session.stage_turn(text, &capsule)?;
            assert_eq!(session.head(), &previous);
            assert!(matches!(
                delta.records.as_slice(),
                [Record {
                    body: Event::Episode { input, .. },
                    ..
                }] if input == text
            ));
            assert!(!matches!(
                delta.receipt["act"].as_str(),
                Some("observe" | "rule")
            ));
            assert_eq!(delta.receipt["external_effect"], false);
        }
        // A direct question cannot be committed as a rule by either fallback.
        let rule = Event::Rule {
            premise: prop("capteur", "est", "rouge"),
            premise_truth: true,
            conclusion: prop("relais", "peut", "agir"),
            conclusion_truth: true,
            source: "fixture".into(),
        };
        assert!(reject_question_fact_writes(true, std::slice::from_ref(&rule)).is_err());
        assert!(reject_question_fact_writes(false, &[rule]).is_ok());
        // Direct declaration remains admitted by both routes.
        let text = "Le capteur neuf est bleu.";
        let page = turn(&json!({"text":text,"records":legacy}))?;
        assert_eq!(page["act"], "observe");
        let page_records: Vec<Record> =
            serde_json::from_value(page["records"].clone()).map_err(|e| e.to_string())?;
        assert_eq!(&page_records[..legacy.len()], legacy.as_slice());
        assert!(matches!(
            &page_records[legacy.len()..],
            [Record { body: Event::Observation { source, .. }, .. },
             Record { body: Event::Episode { input, .. }, .. }]
             if source == text && input == text
        ));

        let mut session = DurableSession::migrate(&legacy, "scope-A", 17)?;
        let previous = session.head().clone();
        let selector = session.selector_for_turn(text)?;
        // Before the new fact exists, only the frontier needs reading.
        assert_eq!(selector.subject, "");
        let direct = session.stage_turn(text, &selector)?;
        assert_eq!(direct.receipt["act"], "observe");
        assert_eq!(direct.expected, previous);
        assert!(matches!(
            direct.records.as_slice(),
            [Record { body: Event::Observation { source, .. }, .. },
             Record { body: Event::Episode { input, .. }, .. }]
             if source == text && input == text
        ));
        assert_eq!(direct.readback_selector.subject, "le capteur neuf");
        // Recompute the checkpoint independently from the whole synthetic journal.
        let fresh = session.archive.checkpoint("scope-A", 17)?;
        assert_eq!(fresh.head, direct.next);
        let frontier_only = fresh.capsule(&session.archive.records, "")?;
        let frontier_rows = admit(&fresh.head, &frontier_only)?;
        // The frontier includes the newest episode but not the new knowledge
        // bucket. A valid Merkle capsule can still be an incomplete delta.
        assert!(
            frontier_rows
                .iter()
                .any(|r| r.digest == direct.records[1].digest)
        );
        assert!(
            !frontier_rows
                .iter()
                .any(|r| r.digest == direct.records[0].digest)
        );
        assert_eq!(
            session
                .acknowledge(&direct.token, &frontier_only, &fresh.head)
                .unwrap_err(),
            "delta durable non relu"
        );
        assert_eq!(session.head(), &previous);
        assert!(session.tentative.is_some());
        // The independently recomputed readback of the new subject, not a
        // trusted copy of the staged selector, must include both exact records.
        let complete = fresh.capsule(&session.archive.records, "le capteur neuf")?;
        let rows = admit(&fresh.head, &complete)?;
        assert!(direct.records.iter().all(|d| rows.iter().any(|r| r == d)));
        session.acknowledge(&direct.token, &complete, &fresh.head)?;
        assert_eq!(session.head(), &direct.next);
        assert!(session.tentative.is_none());
        let reopened = DurableSession::reopen(&session.archive.records, session.head())?;
        assert_eq!(&reopened.archive.records[..legacy.len()], legacy.as_slice());
        assert_eq!(
            &reopened.archive.records[legacy.len()..],
            direct.records.as_slice()
        );
        assert_eq!(reopened.head(), &direct.next);
        Ok(())
    }

    // Exercise the entry point used by the browser worker, not a manually
    // selected knowledge capsule. The readback/commit below is an isolated
    // synthetic host fixture, not evidence that a persistent Obrain host ran.
    #[cfg(feature = "lab-archive-worker")]
    #[test]
    fn actual_worker_selector_stage_replay_and_refusal() -> Result<()> {
        let (_, legacy, original) = fixture(0)?;
        for (text, subject, expected_act) in [
            (
                "Bonjour, est-ce que le capteur ancien est rouge",
                "le capteur ancien",
                "query",
            ),
            (
                "Le capteur ancien est-il rouge",
                "le capteur ancien",
                "query",
            ),
            (
                "Salut, une revue rapporte : le capteur ancien est jaune",
                "",
                "scope_reported",
            ),
            (
                "Bonjour, si le capteur ancien est rouge alors le relais peut agir ?",
                "",
                "scope_hypothetical",
            ),
        ] {
            worker_call(
                &json!({"action":"migrate","records":legacy,"scope":"scope-A","context_epoch":17}),
            )?;
            let before = worker_session(|s| Ok(s.head().clone()))?;
            let chosen = worker_call(&json!({"action":"selector","text":text}))?;
            assert_eq!(chosen["head"], json!(&before));
            assert_eq!(chosen["selector"]["subject"], subject);
            let delta: StagedDelta = serde_json::from_value(worker_call(&json!({
                "action":"stage","text":text,"readback":chosen["selector"]
            }))?)
            .map_err(|e| e.to_string())?;
            assert_eq!(delta.expected, before);
            assert_eq!(delta.receipt["act"], expected_act);
            assert_eq!(delta.receipt["external_effect"], false);
            if expected_act == "query" {
                assert_eq!(
                    delta.receipt["world"]["proof"]["why"][0]["verdict"],
                    "follows"
                );
            } else {
                assert_eq!(delta.receipt["world"]["admission"]["authority"], false);
            }
            assert!(matches!(
                delta.records.as_slice(),
                [Record {
                    body: Event::Episode { input, .. },
                    ..
                }] if input == text
            ));
            // Independent full-prefix replay (synthetic, no external host).
            let mut prefix = legacy.clone();
            prefix.extend(delta.records.iter().cloned());
            verify(&prefix)?;
            let oracle = DurableSession::reopen(&prefix, &delta.next)?;
            let readback = oracle.capsule(subject)?;
            assert_eq!(worker_session(|s| Ok(s.head().clone()))?, before);
            let committed = worker_call(&json!({
                "action":"commit", "token":delta.token,
                "readback":readback, "published_head":delta.next
            }))?;
            assert_eq!(committed["status"], "committed");
            worker_session(|s| {
                assert_eq!(s.archive.records, prefix);
                assert_eq!(s.head(), oracle.head());
                Ok(())
            })?;
        }

        // Prove the same correction extraction is used by selection and
        // staging. Only the exact prior fact is retracted; raw source and
        // episode remain verbatim in the new durable record.
        worker_call(
            &json!({"action":"migrate","records":legacy,"scope":"scope-A","context_epoch":17}),
        )?;
        let text = "Bonjour, correction : le capteur ancien est bleu.";
        let before = worker_session(|s| Ok(s.head().clone()))?;
        let chosen = worker_call(&json!({"action":"selector","text":text}))?;
        assert_eq!(chosen["selector"]["subject"], "le capteur ancien");
        let delta: StagedDelta = serde_json::from_value(worker_call(&json!({
            "action":"stage","text":text,"readback":chosen["selector"]
        }))?)
        .map_err(|e| e.to_string())?;
        assert_eq!(delta.expected, before);
        assert!(delta.records.iter().any(
            |r| matches!(&r.body,Event::Retract{target,source} if target==&original && source==text)
        ));
        assert!(
            delta
                .records
                .iter()
                .any(|r| matches!(&r.body,Event::Observation{source,..} if source==text))
        );
        assert!(
            matches!(delta.records.last().map(|r| &r.body),Some(Event::Episode{input,..}) if input==text)
        );
        worker_call(&json!({"action":"rollback","token":delta.token,"persisted_head":before}))?;
        worker_session(|s| {
            assert_eq!(s.archive.records, legacy);
            assert_eq!(s.head(), &before);
            Ok(())
        })?;

        // Without '?' this conditional inversion is recognized as a question
        // by the new admission but cannot be replayed by the old unversioned
        // scope classifier. This is intentionally a refusal, not a workaround
        // accepting both semantics for an indistinguishable stored record.
        let uncertain = "Si le capteur ancien est rouge alors le relais peut-il agir";
        assert!(turn_utterance(uncertain).question);
        let chosen = worker_call(&json!({"action":"selector","text":uncertain}))?;
        assert_eq!(chosen["selector"]["subject"], "");
        assert!(
            worker_call(&json!({
                "action":"stage","text":uncertain,"readback":chosen["selector"]
            }))
            .is_err()
        );
        assert!(turn(&json!({"text":uncertain,"records":legacy})).is_err());
        worker_session(|s| {
            assert!(s.tentative.is_none());
            assert_eq!(s.archive.records, legacy);
            assert_eq!(s.head(), &before);
            Ok(())
        })?;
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

#[cfg(test)]
mod goal_lifecycle_archive_witness {
    use super::*;
    use goal_lifecycle_contract::tests::command;
    use goal_lifecycle_contract::{Change, Identity, Phase, replay};

    #[test]
    fn exact_goal_index_completeness_stale_refusal_and_cold_replay() {
        let scope = "synthetic-owner-scope";
        let a = Identity::new(scope, "owner", "clock").unwrap();
        let b = Identity::new(scope, "owner", "garden").unwrap();
        let mut legacy = Archive::default();
        legacy
            .append(Event::Episode {
                input: "Salut".into(),
                act: "greeting".into(),
                output: "Salut.".into(),
                focus: None,
            })
            .unwrap();
        let old = legacy.checkpoint(scope, 1).unwrap();
        assert_eq!(old.head.schema, "elun-resume-v1");
        let old_record = legacy.records[0].clone();
        legacy
            .append(Event::GoalLifecycleV1 {
                transition: command(
                    &a,
                    None,
                    "start-a",
                    Change::Create {
                        contract: "Clock".into(),
                    },
                ),
            })
            .unwrap();
        assert!(legacy.checkpoint_delta(&old).is_err());
        assert_eq!(legacy.records[0], old_record);
        let mut archive = Archive::default();
        for (root, source, contract) in [(&a, "start-a", "Clock"), (&b, "start-b", "Garden")] {
            archive
                .append(Event::GoalLifecycleV1 {
                    transition: command(
                        root,
                        None,
                        source,
                        Change::Create {
                            contract: contract.into(),
                        },
                    ),
                })
                .unwrap();
        }
        let a1 = replay(&archive.records, &a.key()).unwrap().unwrap();
        archive
            .append(Event::GoalLifecycleV1 {
                transition: command(
                    &a,
                    Some(&a1),
                    "ask",
                    Change::Pending {
                        question: "What diameter?".into(),
                    },
                ),
            })
            .unwrap();
        let pending = replay(&archive.records, &a.key()).unwrap().unwrap();
        let size = archive.records.len();
        assert!(
            archive
                .append(Event::GoalLifecycleV1 {
                    transition: command(&a, Some(&a1), "stale", Change::ClosedLocal),
                })
                .is_err()
        );
        assert_eq!(archive.records.len(), size);
        archive
            .append(Event::GoalLifecycleV1 {
                transition: command(
                    &a,
                    Some(&pending),
                    "decline",
                    Change::Declined {
                        pending: pending.head.clone(),
                    },
                ),
            })
            .unwrap();
        let open = replay(&archive.records, &a.key()).unwrap().unwrap();
        archive
            .append(Event::GoalLifecycleV1 {
                transition: command(&a, Some(&open), "close", Change::ClosedLocal),
            })
            .unwrap();
        let closed = replay(&archive.records, &a.key()).unwrap().unwrap();
        assert!(matches!(closed.phase, Phase::ClosedLocal));
        // Long unrelated real journal, not a second synthetic storage backend.
        for _ in 0..10_000 {
            archive
                .append(Event::Episode {
                    input: "Salut".into(),
                    act: "greeting".into(),
                    output: "Salut.".into(),
                    focus: None,
                })
                .unwrap();
        }
        assert!(archive.checkpoint("wrong-scope", 1).is_err());
        let checkpoint = archive.checkpoint(scope, 1).unwrap();
        assert_eq!(checkpoint.head.schema, "elun-goal-resume-v1");
        let capsule = checkpoint.capsule(&archive.records, &a.key()).unwrap();
        let admitted = admit(&checkpoint.head, &capsule).unwrap();
        assert_eq!(replay(&admitted, &a.key()).unwrap().unwrap(), closed);
        assert!(admitted.len() <= MAX_CAPSULE_RECORDS);
        assert!(Memory::replay(&admitted).obs.is_empty());
        assert!(Memory::replay(&archive.records).obs.is_empty());
        let absent = Identity::new(scope, "owner", "never-created").unwrap();
        assert!(checkpoint.capsule(&archive.records, &absent.key()).is_err());
        let mut incomplete = capsule.clone();
        let create = archive.records[0].digest.clone();
        incomplete.entries.retain(|e| e.record.digest != create);
        assert!(admit(&checkpoint.head, &incomplete).is_err());
        let mut legacy_schema = capsule.clone();
        legacy_schema.schema = "elun-resume-v1".into();
        assert!(admit(&checkpoint.head, &legacy_schema).is_err());
        let reopened = DurableSession::reopen(&archive.records, &checkpoint.head).unwrap();
        let again = reopened.capsule(&a.key()).unwrap();
        assert_eq!(
            replay(&admit(reopened.head(), &again).unwrap(), &a.key())
                .unwrap()
                .unwrap(),
            closed
        );
        let b_capsule = reopened.capsule(&b.key()).unwrap();
        let b_state = replay(&admit(reopened.head(), &b_capsule).unwrap(), &b.key())
            .unwrap()
            .unwrap();
        assert!(matches!(b_state.phase, Phase::Open));
        archive
            .append(Event::GoalLifecycleV1 {
                transition: command(&a, Some(&closed), "reopen", Change::ReopenLocal),
            })
            .unwrap();
        let (next, work) = archive.checkpoint_delta(&checkpoint).unwrap();
        let full = archive.checkpoint(scope, 1).unwrap();
        assert_eq!(next.head, full.head);
        assert!(admit(&next.head, &capsule).is_err());
        let next_capsule = next.capsule(&archive.records, &a.key()).unwrap();
        let open = replay(&admit(&next.head, &next_capsule).unwrap(), &a.key())
            .unwrap()
            .unwrap();
        assert!(matches!(open.phase, Phase::Open));
        assert_eq!(open.identity, closed.identity);
        assert_eq!(open.version, closed.version);
        println!(
            "native journal {} records, complete goal proof {} selected records, {} bytes capsule; delta work {}; no external authority and no Obrain storage claim",
            archive.records.len(),
            admitted.len(),
            serde_json::to_vec(&capsule).unwrap().len(),
            work
        );
    }
    #[test]
    fn complete_goal_over_budget_refuses_instead_of_truncating() {
        let scope = "synthetic-budget-scope";
        let a = Identity::new(scope, "owner", "oversized").unwrap();
        let b = Identity::new(scope, "owner", "small").unwrap();
        let mut archive = Archive::default();
        for (root, source) in [(&a, "create-a"), (&b, "create-b")] {
            archive
                .append(Event::GoalLifecycleV1 {
                    transition: command(
                        root,
                        None,
                        source,
                        Change::Create {
                            contract: "initial".into(),
                        },
                    ),
                })
                .unwrap();
        }
        for i in 0..MAX_CAPSULE_RECORDS {
            let state = replay(&archive.records, &a.key()).unwrap().unwrap();
            archive
                .append(Event::GoalLifecycleV1 {
                    transition: command(
                        &a,
                        Some(&state),
                        &format!("revise-{i}"),
                        Change::Revise {
                            contract: format!("contract {i}"),
                        },
                    ),
                })
                .unwrap();
        }
        let checkpoint = archive.checkpoint(scope, 1).unwrap();
        let before = archive.records.clone();
        let error = checkpoint
            .capsule(&archive.records, &a.key())
            .expect_err("full index exceeds cap");
        assert!(error.contains("hors budget"));
        assert_eq!(archive.records, before);
        // Distinct small goal still readable: no global eviction.
        let capsule = checkpoint.capsule(&archive.records, &b.key()).unwrap();
        let selected = admit(&checkpoint.head, &capsule).unwrap();
        let view = replay(&selected, &b.key()).unwrap().unwrap();
        assert_eq!(view.identity, b);
        assert_eq!(view.version, 1);
        assert!(matches!(view.phase, Phase::Open));
    }
    #[test]
    fn actual_selected_batch_archives_complete_source_and_cold_reopens() {
        let scope = "synthetic-native-selected-archive";
        let initial = turn(&json!({"op":"inspect","records":[]})).unwrap();
        let prior=turn(&json!({"op":"turn","text":"Salut","records":initial["records"],"actual_graph":initial["graph"],"require_graph":true})).unwrap();
        let raw =
            "Bonjour, ça va et toi ? Je veux concevoir un étui. Je veux fabriquer un support.";
        let reply=turn(&json!({"op":"turn","text":raw,"records":prior["records"],"actual_graph":prior["graph"],"require_graph":true})).unwrap();
        assert_eq!(reply["act"], "multi_goal_dispatch", "{reply}");
        let prefix: Vec<Record> = serde_json::from_value(reply["records"].clone()).unwrap();
        let episode = prefix.last().unwrap().digest.clone();
        let evidence =
            act_dispatch::native_goal_evidence(&prefix, &episode, scope, "owner").unwrap();
        assert_eq!(evidence.len(), 2);
        let transitions = evidence
            .iter()
            .cloned()
            .map(goal_lifecycle_contract::from_selected)
            .collect::<Result<Vec<_>>>()
            .unwrap();
        let mut archive = Archive::import(&prefix).unwrap();
        let old = archive.checkpoint(scope, 3).unwrap();
        assert_eq!(old.head.schema, "elun-resume-v1");
        assert!(
            archive
                .append(Event::GoalLifecycleV1 {
                    transition: transitions[0].clone()
                })
                .is_err()
        );
        assert!(
            archive
                .append_selected_batch(&transitions[..1], scope, 3)
                .is_err()
        );
        assert!(
            archive
                .append_selected_batch(&[transitions[1].clone(), transitions[0].clone()], scope, 3)
                .is_err()
        );
        assert!(
            archive
                .append_selected_batch(&transitions, "foreign-scope", 3)
                .is_err()
        );
        let mut altered = evidence[0].clone();
        altered.byte_start += 1;
        let bad = goal_lifecycle_contract::from_selected(altered).unwrap();
        assert!(
            archive
                .append_selected_batch(&[bad, transitions[1].clone()], scope, 3)
                .is_err()
        );
        assert_eq!(archive.records, prefix);
        assert_eq!(archive.checkpoint(scope, 3).unwrap().head, old.head);

        // A new explicitly versioned archive checkpoint, not a migration or
        // publication of the old head. Only the complete batch becomes visible.
        let checkpoint = archive
            .append_selected_batch(&transitions, scope, 3)
            .unwrap();
        assert_eq!(checkpoint.head.schema, "elun-goal-resume-v1");
        assert!(archive.checkpoint_delta(&old).is_err());
        assert_eq!(&archive.records[..prefix.len()], prefix.as_slice());
        assert_eq!(archive.records.len(), prefix.len() + 2);
        let source_key = selected_source_key(&episode);
        let source = checkpoint
            .buckets
            .iter()
            .find(|b| b.key == source_key)
            .unwrap();
        assert_eq!(source.seq, (0..archive.records.len()).collect::<Vec<_>>());
        let mut capsules = Vec::new();
        for t in &transitions {
            let key = t.identity.key();
            let bucket = checkpoint.buckets.iter().find(|b| b.key == key).unwrap();
            assert!(bucket.dependencies.contains(&source_key));
            let c = checkpoint.capsule(&archive.records, &key).unwrap();
            let selected = admit(&checkpoint.head, &c).unwrap();
            assert_eq!(selected, archive.records);
            let state = replay(&selected, &key).unwrap().unwrap();
            assert_eq!(state.identity, t.identity);
            assert_eq!(state.version, 1);
            assert!(matches!(state.phase, Phase::Open));
            let mut missing = c.clone();
            missing.entries.retain(|e| e.record.digest != episode);
            assert!(admit(&checkpoint.head, &missing).is_err());
            let mut missing_index = c.clone();
            missing_index.index.retain(|e| e.bucket.key != source_key);
            assert!(admit(&checkpoint.head, &missing_index).is_err());
            let mut wrong = c.clone();
            wrong.context_epoch += 1;
            assert!(admit(&checkpoint.head, &wrong).is_err());
            capsules.push(c);
        }
        assert!(Memory::replay(&archive.records).obs.is_empty());
        assert!(
            DurableSession::reopen(
                &archive.records[..archive.records.len() - 1],
                &checkpoint.head
            )
            .is_err()
        );
        let reopened = DurableSession::reopen(&archive.records, &checkpoint.head).unwrap();
        for (t, c) in transitions.iter().zip(&capsules) {
            let again = reopened.capsule(&t.identity.key()).unwrap();
            assert_eq!(
                admit(reopened.head(), &again).unwrap(),
                admit(&checkpoint.head, c).unwrap()
            );
        }
        archive
            .append(Event::Episode {
                input: "Salut".into(),
                act: "greeting".into(),
                output: "Salut.".into(),
                focus: None,
            })
            .unwrap();
        let (next, work) = archive.checkpoint_delta(&checkpoint).unwrap();
        assert_eq!(next.head, archive.checkpoint(scope, 3).unwrap().head);
        assert_eq!(
            next.buckets.iter().find(|b| b.key == source_key).unwrap(),
            source
        );
        assert!(admit(&next.head, &capsules[0]).is_err());
        for t in &transitions {
            let c = next.capsule(&archive.records, &t.identity.key()).unwrap();
            let selected = admit(&next.head, &c).unwrap();
            assert_eq!(
                replay(&selected, &t.identity.key())
                    .unwrap()
                    .unwrap()
                    .identity,
                t.identity
            );
        }
        println!(
            "native selected archive prefix {} records, complete source {} records, delta work {}",
            prefix.len(),
            source.seq.len(),
            work
        );
    }

    #[test]
    fn actual_selected_source_after_ten_thousand_records_refuses_full_prefix_budget() {
        let scope = "synthetic-native-selected-over-budget";
        let mut archive = Archive::default();
        for _ in 0..10_000 {
            archive
                .append(Event::Episode {
                    input: "Salut".into(),
                    act: "greeting".into(),
                    output: "Salut.".into(),
                    focus: None,
                })
                .unwrap();
        }
        let checkpoint = archive.checkpoint(scope, 1).unwrap();
        let mut session = DurableSession {
            archive,
            checkpoint,
            tentative: None,
        };
        let raw = "Je veux construire un casier. Je veux apprendre les proportions.";
        let capsule = session.selector_for_turn(raw).unwrap();
        let delta = session.stage_turn(raw, &capsule).unwrap();
        assert_eq!(delta.receipt["act"], "multi_goal_dispatch");
        let episode = delta.records.last().unwrap().digest.clone();
        let evidence =
            act_dispatch::native_goal_evidence(&session.archive.records, &episode, scope, "owner")
                .unwrap();
        assert_eq!(evidence.len(), 2);
        let transitions = evidence
            .into_iter()
            .map(goal_lifecycle_contract::from_selected)
            .collect::<Result<Vec<_>>>()
            .unwrap();
        let count = session.archive.records.len();
        let before = session.head().clone();
        let error = session
            .archive
            .append_selected_batch(&transitions, scope, 1)
            .expect_err("oversized source must be refused");
        assert!(error.contains("hors budget"));
        assert_eq!(session.archive.records.len(), count);
        assert_eq!(session.head(), &before);
        // Existing legacy tentative turn remains exactly as it was: no
        // selected lifecycle publication or persistence has been claimed.
        assert!(session.tentative.is_some());
        assert!(
            session
                .archive
                .records
                .iter()
                .all(|r| !matches!(r.body, Event::GoalLifecycleV1 { .. }))
        );
    }
}

#[cfg(test)]
mod producer_readset_witness {
    use super::*;
    fn greeting(archive: &mut Archive) {
        archive
            .append(Event::Episode {
                input: "Salut".into(),
                act: "greeting".into(),
                output: "Salut ! Comment vas-tu ?".into(),
                focus: None,
            })
            .unwrap();
    }
    fn observation(archive: &mut Archive, truth: bool) {
        archive
            .append(Event::Observation {
                prop: Prop {
                    subject: "un casier".into(),
                    predicate: "est".into(),
                    object: "bleu".into(),
                },
                truth,
                source: "synthetic declared fixture".into(),
            })
            .unwrap();
    }
    fn compare(archive: &Archive, cp: &Checkpoint, raw: &str) -> (ActReadCapsule, Value) {
        let c = cp.act_read_capsule(&archive.records, raw).unwrap();
        let full = act_dispatch::producer_read_receipt(raw, &archive.records).unwrap();
        let compact = admit_act_read(&cp.head, &c, raw).unwrap();
        assert_eq!(compact, full);
        assert_eq!(compact["authority"], false);
        (c, compact)
    }
    #[test]
    fn exact_forced_producer_readset_after_ten_thousand_actual_records() {
        let scope = "synthetic-producer-readset";
        let mut archive = Archive::default();
        for _ in 0..10_000 {
            greeting(&mut archive);
        }
        // This bounded producer does not read prior world facts or aliases.
        // Include conflicting declared observations of a same-spelling topic;
        // equality is for current explicit goal candidates, not truth/recall.
        observation(&mut archive, true);
        observation(&mut archive, false);
        let cp = archive.checkpoint_act_read(scope, 4).unwrap();
        let raw = "Ça va et toi ? Je veux concevoir un casier. Je veux fabriquer un banc. Pour le casier, budget maximum 50 euros.";
        let (c, receipt) = compare(&archive, &cp, raw);
        assert_eq!(receipt["act"], "multi_goal_dispatch", "{receipt}");
        assert_eq!(receipt["roots"].as_array().unwrap().len(), 2);
        assert_eq!(
            receipt["roots"][0]["constraints"].as_array().unwrap().len(),
            1
        );
        assert!(
            receipt["roots"][1]["constraints"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert_eq!(c.entries.len(), 2);
        assert_eq!(c.index.len(), 3);
        assert!(
            receipt["delta"]
                .as_array()
                .unwrap()
                .iter()
                .all(|r| matches!(r["body"]["kind"].as_str(), Some("directive" | "episode")))
        );
        let delta: Vec<Record> = serde_json::from_value(receipt["delta"].clone()).unwrap();
        assert_eq!(delta[0].seq as usize, archive.records.len());
        assert_eq!(delta[0].previous, cp.head.archive_head);
        assert_eq!(receipt["roots"][0]["digest"], delta[0].digest);
        let ambiguity = "Je veux construire un casier. Je veux fabriquer un banc. Avec du bois.";
        let (_, repair) = compare(&archive, &cp, ambiguity);
        assert_eq!(repair["act"], "multi_goal_repair");
        assert_eq!(repair["proof"]["act_dispatch"]["status"], "ambiguous_cover");
        assert!(repair["roots"].as_array().unwrap().is_empty());

        let mut missing = c.clone();
        missing.entries.pop();
        assert!(admit_act_read(&cp.head, &missing, raw).is_err());
        let mut omitted = c.clone();
        omitted.index.retain(|e| e.bucket.key != ACT_BOUNDARY_KEY);
        assert!(admit_act_read(&cp.head, &omitted, raw).is_err());
        let mut false_absence = c.clone();
        false_absence
            .index
            .iter_mut()
            .find(|e| e.bucket.key == ACT_BOUNDARY_KEY)
            .unwrap()
            .bucket
            .seq
            .clear();
        assert!(admit_act_read(&cp.head, &false_absence, raw).is_err());
        let mut forged = c.clone();
        forged.entries[0].record.digest = "forged".into();
        assert!(admit_act_read(&cp.head, &forged, raw).is_err());
        let mut foreign = cp.head.clone();
        foreign.scope = "other".into();
        assert!(admit_act_read(&foreign, &c, raw).is_err());
        let mut wrong_epoch = cp.head.clone();
        wrong_epoch.context_epoch += 1;
        assert!(admit_act_read(&wrong_epoch, &c, raw).is_err());
        assert!(admit_act_read(&cp.head, &c, ambiguity).is_err());
        for outside in ["Quels sont mes objectifs ?", "Compare les sources."] {
            let outside_c = cp.act_read_capsule(&archive.records, outside).unwrap();
            assert!(admit_act_read(&cp.head, &outside_c, outside).is_err());
        }
        // Persist only opaque serialized proof bytes. Rebuild a fresh
        // checkpoint by replaying the real journal, and use the original
        // separately retained expected head, not the capsule's own head.
        let capsule_bytes = serde_json::to_vec(&c).unwrap();
        let bytes = capsule_bytes.len();
        let records_bytes = serde_json::to_vec(&archive.records).unwrap();
        let cold_records: Vec<Record> = serde_json::from_slice(&records_bytes).unwrap();
        let cold = Archive::reopen_act_read(&cold_records, &cp.head).unwrap();
        assert_eq!(cold.head, cp.head);
        assert_eq!(cold.buckets, cp.buckets);
        assert_eq!(
            restore_act_read(&cold.head, &capsule_bytes, raw).unwrap(),
            receipt
        );
        let cold_capsule = cold.act_read_capsule(&cold_records, raw).unwrap();
        assert_eq!(serde_json::to_vec(&cold_capsule).unwrap(), capsule_bytes);
        let mut damaged = cold_records.clone();
        damaged.last_mut().unwrap().digest = "changed".into();
        assert!(Archive::reopen_act_read(&damaged, &cp.head).is_err());
        assert!(
            Archive::reopen_act_read(&cold_records[..cold_records.len() - 1], &cp.head).is_err()
        );
        let oversized = vec![b' '; MAX_ACT_READ_BYTES + 1];
        assert!(
            restore_act_read(&cold.head, &oversized, raw)
                .unwrap_err()
                .contains("hors budget")
        );
        let mut damaged_capsule = c.clone();
        damaged_capsule.index.pop();
        assert!(
            restore_act_read(
                &cold.head,
                &serde_json::to_vec(&damaged_capsule).unwrap(),
                raw
            )
            .is_err()
        );
        archive
            .append(Event::Episode {
                input: "Autre sujet".into(),
                act: "context_shift".into(),
                output: "D’accord.".into(),
                focus: None,
            })
            .unwrap();
        let next = archive.checkpoint_act_read(scope, 4).unwrap();
        assert!(admit_act_read(&next.head, &c, raw).is_err());
        assert!(restore_act_read(&next.head, &capsule_bytes, raw).is_err());
        println!(
            "actual archive {} records, explicit producer proof reads {} records/{} buckets/{} capsule bytes; no global routing claim",
            cp.head.version,
            c.entries.len(),
            c.index.len(),
            bytes
        );
    }

    #[test]
    fn authenticated_social_boundary_including_research_and_absence() {
        let scope = "synthetic-boundary-readset";
        let raw = "Ça va et toi ? Je veux apprendre les ratios. Je veux fabriquer une lampe.";
        for kind in ["request", "result", "failure"] {
            let mut archive = Archive::default();
            greeting(&mut archive);
            let request = research::make_request(
                "Recherche des informations sur un moulin.",
                &archive.records.last().unwrap().digest,
            )
            .unwrap();
            archive
                .append(Event::ResearchRequest {
                    request: request.clone(),
                })
                .unwrap();
            match kind {
                "result" => archive
                    .append(Event::ResearchResult {
                        request_id: request.id,
                        query: request.query,
                        sources: vec![],
                        received_at: "synthetic".into(),
                    })
                    .unwrap(),
                "failure" => {
                    // The classic producer legitimately records a failed
                    // research receipt. The narrower archive domain must
                    // reject that very record, not silently permit it.
                    let before = archive.clone();
                    let before_head = archive.checkpoint_act_read(scope, 1).unwrap().head;
                    let reply = turn(&json!({"op":"tool_failure","request_id":request.id,
                        "reason":"timeout","records":archive.records}))
                    .unwrap();
                    assert_eq!(reply["act"], "research_failure");
                    let mut native: Vec<Record> =
                        serde_json::from_value(reply["records"].clone()).unwrap();
                    verify(&native).unwrap();
                    let boundary = native.last().unwrap().clone();
                    assert!(
                        matches!(&boundary.body,Event::ResearchFailure{reason,..} if reason=="timeout")
                    );
                    let error = archive
                        .append(boundary.body.clone())
                        .expect_err("failure receipt is outside archive domain");
                    assert!(error.contains("hors domaine archive"));
                    assert_eq!(archive.records, before.records);
                    assert_eq!(archive.pending, before.pending);
                    assert_eq!(archive.active, before.active);
                    assert_eq!(archive.subjects, before.subjects);
                    assert_eq!(archive.by_digest, before.by_digest);
                    assert_eq!(archive.goal_start, before.goal_start);
                    assert_eq!(
                        archive.checkpoint_act_read(scope, 1).unwrap().head,
                        before_head
                    );

                    // A later validated native fact does not erase the
                    // failure boundary. The classic prefix is still valid,
                    // while the omitted boundary changes the producer proof.
                    append(
                        &mut native,
                        Event::Observation {
                            prop: Prop {
                                subject: "un casier".into(),
                                predicate: "est".into(),
                                object: "bleu".into(),
                            },
                            truth: true,
                            source: "synthetic declared fixture".into(),
                        },
                    )
                    .unwrap();
                    verify(&native).unwrap();
                    assert_eq!(social_exchange::social_boundary(&native), Some(&boundary));
                    let naive = vec![native[0].clone(), native.last().unwrap().clone()];
                    assert_ne!(
                        act_dispatch::producer_read_receipt(raw, &native).unwrap(),
                        act_dispatch::producer_read_receipt(raw, &naive).unwrap()
                    );
                    assert!(Archive::import(&native).is_err());
                    continue;
                }
                _ => {}
            }
            let boundary = archive.records.last().unwrap().clone();
            observation(&mut archive, true);
            let cp = archive.checkpoint_act_read(scope, 1).unwrap();
            let (c, actual) = compare(&archive, &cp, raw);
            assert!(c.entries.iter().any(|e| e.record == boundary));
            // A subset which omits the later research stop and reaches for
            // an older social anchor gives a different proof: never admit it.
            let naive = vec![
                archive.records[0].clone(),
                archive.records.last().unwrap().clone(),
            ];
            assert_ne!(
                act_dispatch::producer_read_receipt(raw, &naive).unwrap(),
                actual
            );
            let mut missing = c.clone();
            missing.entries.retain(|e| e.record != boundary);
            assert!(admit_act_read(&cp.head, &missing, raw).is_err());
        }
        let mut no_boundary = Archive::default();
        observation(&mut no_boundary, true);
        let cp = no_boundary.checkpoint_act_read(scope, 2).unwrap();
        // The old durable reader still refuses this distinct schema.
        assert!(DurableSession::reopen(&no_boundary.records, &cp.head).is_err());
        let old = no_boundary.checkpoint(scope, 2).unwrap();
        assert!(Archive::reopen_act_read(&no_boundary.records, &old.head).is_err());
        let (c, _) = compare(&no_boundary, &cp, raw);
        assert!(
            c.index
                .iter()
                .find(|e| e.bucket.key == ACT_BOUNDARY_KEY)
                .unwrap()
                .bucket
                .seq
                .is_empty()
        );
        let mut omitted = c.clone();
        omitted.index.retain(|e| e.bucket.key != ACT_BOUNDARY_KEY);
        assert!(admit_act_read(&cp.head, &omitted, raw).is_err());
    }
}
