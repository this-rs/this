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
struct Archive {
    records: Vec<Record>,
    by_digest: BTreeMap<String, usize>,
    subjects: BTreeMap<String, BTreeSet<usize>>,
    active: BTreeSet<String>,
    pending: BTreeMap<String, String>,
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
        match &r.body {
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
            Event::Episode { input, output, .. } if input.len() <= 1024 && output.len() <= 4000 => {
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
        let i = self.records.len();
        for k in event_keys(&r.body, &self.records, &self.by_digest)? {
            self.subjects.entry(k).or_default().insert(i);
        }
        self.by_digest.insert(r.digest.clone(), i);
        self.records.push(r);
        Ok(())
    }
    fn buckets(&self, scope: &str) -> Result<Vec<Bucket>> {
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
        if text.trim().is_empty() || text.len() > 1024 {
            return Err("texte hors contrat".into());
        }
        let selected = admit(self.head(), c)?;
        let m = Memory::replay(&selected);
        let focus = context_followup::active_focus(&selected);
        let n = normal(text);
        let isq = text.trim_end().ends_with('?')
            || ["est ce", "qui ", "quel", "ou ", "comment ", "pourquoi "]
                .iter()
                .any(|x| n.starts_with(x));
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
        let (act, parts) = if context_core::topic_shift(&n) {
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
            let (parts, r, p) = context_followup::answer(op, &m, &selected)?;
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
            } else {
                let targets = revision_targets(&m, &p, correction.is_some())?;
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
            receipt: json!({"act":act,"text":output,"world":proof,"metrics":metrics,"status":"tentative","external_effect":false}),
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
            worker_session(|s| {
                let frontier = s.capsule("")?;
                let r = admit(s.head(), &frontier)?;
                let focus = context_followup::active_focus(&r);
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
