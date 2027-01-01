//! Candidate pure native referent lens. No backend, no lexical phrase matching,
//! no answer templates, no tool grants. The production integration MUST create
//! `AdmittedView` only after `context_archive::admit` has authenticated the exact
//! head and complete required alias/frontier buckets. These unit tests exercise
//! the typed state transitions, not native Merkle proof construction.
use std::collections::{BTreeMap, BTreeSet};

pub type Digest = [u8; 32];
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
#[expect(
    dead_code,
    reason = "The legacy page admits only cognition scope; other hosts have distinct scope keys"
)]
pub enum ScopeKind {
    Identity,
    Cognition,
    Knowledge,
    Voice,
    WorldVirtual,
    WorldReal,
}
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ScopeKey {
    pub kind: ScopeKind,
    pub id: String,
    pub epoch: u64,
}
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct EntityScope {
    pub kind: ScopeKind,
    pub id: String,
}
impl ScopeKey {
    pub fn entity_scope(&self) -> EntityScope {
        EntityScope {
            kind: self.kind.clone(),
            id: self.id.clone(),
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HeadStamp {
    pub scope: ScopeKey,
    pub version: u64,
    pub record_root: Digest,
    pub index_root: Digest,
}
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct EvidenceRef {
    pub scope: ScopeKey,
    pub seq: u64,
    pub digest: Digest,
}
/// Stable typed identity derives from the admitted creation record, not from its
/// mutable display alias. Equal spellings in different scopes are not equal IDs.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct EntityId {
    pub scope: EntityScope,
    pub creation: Digest,
}
impl EntityId {
    /// Opaque stable adapter key for the lexical relation lens. The length
    /// prefix prevents delimiter collisions; neither alias nor epoch is part
    /// of identity. The creation digest is already verified by admission.
    pub fn opaque_key(&self) -> String {
        let kind = match self.scope.kind {
            ScopeKind::Identity => "identity",
            ScopeKind::Cognition => "cognition",
            ScopeKind::Knowledge => "knowledge",
            ScopeKind::Voice => "voice",
            ScopeKind::WorldVirtual => "world-virtual",
            ScopeKind::WorldReal => "world-real",
        };
        let hex = self
            .creation
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        format!("{}:{}:{}:{}", kind, self.scope.id.len(), self.scope.id, hex)
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EntityCreation {
    pub entity: EntityId,
    pub source: EvidenceRef,
}
/// Normalization belongs to the existing lexical lens; no new phrase parser.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct AliasKey(pub String);
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AliasOp {
    Bind,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Typed pending-choice and retirement witness requires a sealed archive closure"
        )
    )]
    Retire,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AliasEvent {
    pub alias: AliasKey,
    pub entity: EntityId,
    pub op: AliasOp,
    pub source: EvidenceRef,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FocusOp {
    Select(EntityId),
    Clear,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FocusEvent {
    pub op: FocusOp,
    pub source: EvidenceRef,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RelationId {
    pub id: String,
    pub schema_version: u64,
    pub schema_digest: Digest,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TargetRef {
    pub entity: EntityId,
    pub source: EvidenceRef,
    pub explicit: bool,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Target {
    Explicit(AliasKey),
    CurrentFocus,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Resolution {
    Unique(TargetRef),
    Ambiguous(Vec<TargetRef>),
    Unknown,
    NoFocus,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Refusal {
    Scope,
    InvalidEvidence,
    MissingClosure,
    ConflictingEvent,
    InvalidRelation,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Typed pending-choice and retirement witness requires a sealed archive closure"
        )
    )]
    StaleChoice,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Typed pending-choice and retirement witness requires a sealed archive closure"
        )
    )]
    WrongChoice,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Typed pending-choice and retirement witness requires a sealed archive closure"
        )
    )]
    ConsumedChoice,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QueryPlan {
    pub expected_head: HeadStamp,
    pub entity: EntityId,
    pub relation: RelationId,
    pub referent_evidence: EvidenceRef,
    pub require_focus_commit: bool,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PromptEvidence {
    pub source: EvidenceRef,
    pub candidates: Vec<TargetRef>,
    pub consumed_by: Option<EvidenceRef>,
}
#[derive(Clone, Debug, Eq, PartialEq)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Typed pending-choice and retirement witness requires a sealed archive closure"
    )
)]
pub struct PendingChoice {
    pub expected_head: HeadStamp,
    pub prompt_digest: Digest,
    pub candidates: Vec<TargetRef>,
}
/// Private construction seam. Integration adapter must supply this only from
/// native admitted closure (records, exact bucket proofs, no omitted tombstone).
/// Never deserialize `AdmittedParts` from user input or external content.
#[derive(Clone, Debug)]
pub(crate) struct AdmittedParts {
    pub head: HeadStamp,
    pub entities: Vec<EntityCreation>,
    pub aliases: Vec<AliasEvent>,
    pub focuses: Vec<FocusEvent>,
    pub complete_aliases: BTreeSet<AliasKey>,
    pub frontier_complete: bool,
    pub pending_complete: bool,
    pub prompt: Option<PromptEvidence>,
}
#[derive(Clone, Debug)]
pub struct AdmittedView {
    head: HeadStamp,
    entities: BTreeMap<EntityId, EvidenceRef>,
    bindings: BTreeMap<AliasKey, BTreeMap<EntityId, EvidenceRef>>,
    complete_aliases: BTreeSet<AliasKey>,
    latest_focus: Option<FocusEvent>,
    frontier_complete: bool,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Typed pending-choice and retirement witness requires a sealed archive closure"
        )
    )]
    pending_complete: bool,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Typed pending-choice and retirement witness requires a sealed archive closure"
        )
    )]
    prompt: Option<PromptEvidence>,
}
fn valid_scope(s: &ScopeKey) -> bool {
    !s.id.is_empty() && s.id.len() <= 128
}
fn valid_digest(d: &Digest) -> bool {
    d.iter().any(|x| *x != 0)
}
fn valid_alias(a: &AliasKey) -> bool {
    !a.0.trim().is_empty() && a.0.len() <= 256
}
impl AdmittedView {
    /// Call site will be native archive admission, not a JSON parser. This does
    /// bounded structural checks in addition to the upstream cryptographic proof.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Typed pending-choice and retirement witness requires a sealed archive closure"
        )
    )]
    pub(crate) fn from_admitted_parts(p: AdmittedParts) -> Result<Self, Refusal> {
        Self::from_parts(p, false)
    }
    /// A legacy observation episode contains both an alias binding and the
    /// focus selection. The verified native adapter must derive both from that
    /// same exact Episode, never synthesize an additional evidence identity.
    /// Production archive admission continues to require separate events.
    pub(crate) fn from_legacy_admitted_parts(p: AdmittedParts) -> Result<Self, Refusal> {
        Self::from_parts(p, true)
    }
    fn from_parts(mut p: AdmittedParts, legacy_combined_episode: bool) -> Result<Self, Refusal> {
        let h = &p.head;
        if !valid_scope(&h.scope)
            || h.version == 0
            || !valid_digest(&h.record_root)
            || !valid_digest(&h.index_root)
        {
            return Err(Refusal::InvalidEvidence);
        }
        let check = |r: &EvidenceRef| {
            if r.scope != h.scope {
                Err(Refusal::Scope)
            } else if r.seq >= h.version || !valid_digest(&r.digest) {
                Err(Refusal::InvalidEvidence)
            } else {
                Ok(())
            }
        };
        let mut seen = BTreeSet::new();
        let mut entities = BTreeMap::new();
        for e in p.entities {
            check(&e.source)?;
            if e.entity.scope != h.scope.entity_scope()
                || e.entity.creation != e.source.digest
                || entities.insert(e.entity, e.source.clone()).is_some()
                || !seen.insert(e.source.seq)
            {
                return Err(Refusal::ConflictingEvent);
            }
        }
        let mut bindings: BTreeMap<AliasKey, BTreeMap<EntityId, EvidenceRef>> = BTreeMap::new();
        let mut legacy_alias_witness = BTreeMap::<u64, (EntityId, EvidenceRef)>::new();
        p.aliases.sort_by_key(|a| a.source.seq);
        for a in p.aliases {
            check(&a.source)?;
            if !valid_alias(&a.alias)
                || entities
                    .get(&a.entity)
                    .is_none_or(|created| created.seq >= a.source.seq)
                || !seen.insert(a.source.seq)
            {
                return Err(Refusal::InvalidEvidence);
            }
            // Every alias event must belong to a complete requested alias bucket;
            // old tombstones cannot be omitted from that closure.
            if !p.complete_aliases.contains(&a.alias) {
                return Err(Refusal::MissingClosure);
            }
            let bound = bindings.entry(a.alias).or_default();
            match a.op {
                AliasOp::Bind => {
                    if legacy_combined_episode {
                        legacy_alias_witness
                            .insert(a.source.seq, (a.entity.clone(), a.source.clone()));
                    }
                    if bound.insert(a.entity, a.source).is_some() {
                        return Err(Refusal::ConflictingEvent);
                    }
                }
                AliasOp::Retire => {
                    if bound.remove(&a.entity).is_none() {
                        return Err(Refusal::ConflictingEvent);
                    }
                }
            }
        }
        if p.complete_aliases.iter().any(|x| !valid_alias(x)) {
            return Err(Refusal::InvalidEvidence);
        }
        p.focuses.sort_by_key(|f| f.source.seq);
        let mut latest_focus = None;
        for f in p.focuses {
            check(&f.source)?;
            if !seen.insert(f.source.seq) {
                let same_legacy_episode = legacy_combined_episode
                    && legacy_alias_witness
                        .get(&f.source.seq)
                        .is_some_and(|(entity, evidence)| {
                            evidence == &f.source && f.op == FocusOp::Select(entity.clone())
                        });
                if !same_legacy_episode {
                    return Err(Refusal::ConflictingEvent);
                }
            }
            if let FocusOp::Select(ref entity) = f.op {
                if entities
                    .get(entity)
                    .is_none_or(|created| created.seq >= f.source.seq)
                {
                    return Err(Refusal::InvalidEvidence);
                }
            }
            latest_focus = Some(f);
        }
        if let Some(prompt) = &p.prompt {
            check(&prompt.source)?;
            if !p.pending_complete
                || !seen.insert(prompt.source.seq)
                || prompt.candidates.len() < 2
                || prompt.candidates.iter().any(|r| {
                    !r.explicit
                        || r.source.scope != h.scope
                        || r.source.seq >= prompt.source.seq
                        || !entities.contains_key(&r.entity)
                })
            {
                return Err(Refusal::InvalidEvidence);
            }
            if let Some(source) = &prompt.consumed_by {
                check(source)?;
                if source.seq <= prompt.source.seq || !seen.insert(source.seq) {
                    return Err(Refusal::InvalidEvidence);
                }
            }
        }
        Ok(Self {
            head: p.head,
            entities,
            bindings,
            complete_aliases: p.complete_aliases,
            latest_focus,
            frontier_complete: p.frontier_complete,
            pending_complete: p.pending_complete,
            prompt: p.prompt,
        })
    }
    pub fn resolve(&self, target: &Target) -> Result<Resolution, Refusal> {
        match target {
            Target::Explicit(alias) => {
                if !self.complete_aliases.contains(alias) {
                    return Err(Refusal::MissingClosure);
                }
                let found = self
                    .bindings
                    .get(alias)
                    .map(|m| {
                        m.iter()
                            .map(|(e, s)| TargetRef {
                                entity: e.clone(),
                                source: s.clone(),
                                explicit: true,
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                Ok(match found.len() {
                    0 => Resolution::Unknown,
                    1 => Resolution::Unique(found[0].clone()),
                    _ => Resolution::Ambiguous(found),
                })
            }
            Target::CurrentFocus => {
                if !self.frontier_complete {
                    return Err(Refusal::MissingClosure);
                }
                match self.latest_focus.as_ref() {
                    Some(f) => match &f.op {
                        FocusOp::Select(entity) => Ok(Resolution::Unique(TargetRef {
                            entity: entity.clone(),
                            source: f.source.clone(),
                            explicit: false,
                        })),
                        FocusOp::Clear => Ok(Resolution::NoFocus),
                    },
                    None => Ok(Resolution::NoFocus),
                }
            }
        }
    }
    /// The relation lens supplies typed stable schema ID + provenance; the
    /// resulting plan is a *question* to This solver, never the answer/value.
    /// An explicit alias selection requires committed FocusEvent in same turn.
    pub fn plan(&self, target: &TargetRef, relation: RelationId) -> Result<QueryPlan, Refusal> {
        if !self.entities.contains_key(&target.entity)
            || target.source.scope != self.head.scope
            || target.source.seq >= self.head.version
        {
            return Err(Refusal::Scope);
        }
        if relation.id.is_empty()
            || relation.schema_version == 0
            || !valid_digest(&relation.schema_digest)
        {
            return Err(Refusal::InvalidRelation);
        }
        // Cannot manufacture TargetRef from arbitrary JSON: check exact evidence
        // still exists in the admitted current alias/frontier closure.
        let verified = if target.explicit {
            self.bindings
                .values()
                .any(|m| m.get(&target.entity) == Some(&target.source))
        } else {
            matches!(self.latest_focus.as_ref(),Some(f) if self.frontier_complete&&f.source==target.source&&f.op==FocusOp::Select(target.entity.clone()))
        };
        if !verified {
            return Err(Refusal::InvalidEvidence);
        }
        Ok(QueryPlan {
            expected_head: self.head.clone(),
            entity: target.entity.clone(),
            relation,
            referent_evidence: target.source.clone(),
            require_focus_commit: target.explicit,
        })
    }
    /// Called only after committed prompt evidence has entered the authenticated
    /// cognition/pending closure. The expected head is the actual post-prompt
    /// revision; old tokens cannot consume a new or already answered prompt.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Typed pending-choice and retirement witness requires a sealed archive closure"
        )
    )]
    pub fn pending(&self) -> Result<PendingChoice, Refusal> {
        if !self.pending_complete {
            return Err(Refusal::MissingClosure);
        }
        let prompt = self.prompt.as_ref().ok_or(Refusal::WrongChoice)?;
        if prompt.consumed_by.is_some() {
            return Err(Refusal::ConsumedChoice);
        }
        if prompt.candidates.iter().any(|r| {
            !self
                .bindings
                .values()
                .any(|m| m.get(&r.entity) == Some(&r.source))
        }) {
            return Err(Refusal::StaleChoice);
        }
        Ok(PendingChoice {
            expected_head: self.head.clone(),
            prompt_digest: prompt.source.digest,
            candidates: prompt.candidates.clone(),
        })
    }
    /// Append the consumed-choice evidence atomically with the focus update.
    /// The caller cannot declare consumed=false: it comes from admitted history.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Typed pending-choice and retirement witness requires a sealed archive closure"
        )
    )]
    pub fn consume_choice(
        &self,
        p: &PendingChoice,
        selected: &EntityId,
    ) -> Result<TargetRef, Refusal> {
        let current = self.pending()?;
        if current != *p {
            return Err(Refusal::StaleChoice);
        }
        p.candidates
            .iter()
            .find(|r| &r.entity == selected)
            .cloned()
            .ok_or(Refusal::WrongChoice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn scope(kind: ScopeKind, id: &str) -> ScopeKey {
        ScopeKey {
            kind,
            id: id.into(),
            epoch: 1,
        }
    }
    fn evidence(s: &ScopeKey, seq: u64, n: u8) -> EvidenceRef {
        EvidenceRef {
            scope: s.clone(),
            seq,
            digest: [n; 32],
        }
    }
    fn entity(s: &ScopeKey, seq: u64, n: u8) -> EntityCreation {
        let source = evidence(s, seq, n);
        EntityCreation {
            entity: EntityId {
                scope: s.entity_scope(),
                creation: source.digest,
            },
            source,
        }
    }
    fn alias(
        s: &ScopeKey,
        seq: u64,
        n: u8,
        name: &str,
        e: &EntityCreation,
        op: AliasOp,
    ) -> AliasEvent {
        AliasEvent {
            alias: AliasKey(name.into()),
            entity: e.entity.clone(),
            op,
            source: evidence(s, seq, n),
        }
    }
    fn focus(s: &ScopeKey, seq: u64, n: u8, op: FocusOp) -> FocusEvent {
        FocusEvent {
            op,
            source: evidence(s, seq, n),
        }
    }
    fn fixture() -> AdmittedParts {
        let s = scope(ScopeKind::Knowledge, "synthetic-lab");
        let a = entity(&s, 0, 1);
        let b = entity(&s, 1, 2);
        let c = entity(&s, 2, 3);
        AdmittedParts {
            head: HeadStamp {
                scope: s.clone(),
                version: 50,
                record_root: [31; 32],
                index_root: [32; 32],
            },
            aliases: vec![
                alias(&s, 3, 4, "disque de lohar", &a, AliasOp::Bind),
                alias(&s, 4, 5, "plume de penir", &b, AliasOp::Bind),
                alias(&s, 5, 6, "caillou de felor", &c, AliasOp::Bind),
            ],
            focuses: vec![
                focus(&s, 6, 7, FocusOp::Select(a.entity.clone())),
                focus(&s, 7, 8, FocusOp::Select(b.entity.clone())),
            ],
            entities: vec![a, b, c],
            complete_aliases: ["disque de lohar", "plume de penir", "caillou de felor"]
                .into_iter()
                .map(|s| AliasKey(s.into()))
                .collect(),
            frontier_complete: true,
            pending_complete: true,
            prompt: None,
        }
    }
    fn unique(r: Resolution) -> TargetRef {
        match r {
            Resolution::Unique(t) => t,
            _ => panic!("not unique"),
        }
    }
    fn relation() -> RelationId {
        RelationId {
            id: "schema-relation-7".into(),
            schema_version: 2,
            schema_digest: [9; 32],
        }
    }
    #[test]
    fn exact_combined_legacy_episode_does_not_change_archive_admission() {
        let mut p = fixture();
        let a = p.aliases[0].clone();
        p.focuses = vec![FocusEvent {
            op: FocusOp::Select(a.entity.clone()),
            source: a.source.clone(),
        }];
        assert!(AdmittedView::from_admitted_parts(p.clone()).is_err());
        let v = AdmittedView::from_legacy_admitted_parts(p.clone()).unwrap();
        assert_eq!(
            unique(v.resolve(&Target::CurrentFocus).unwrap()).entity,
            a.entity
        );
        p.focuses[0].op = FocusOp::Select(p.entities[1].entity.clone());
        assert!(AdmittedView::from_legacy_admitted_parts(p).is_err());
    }
    #[test]
    fn latest_focus_and_explicit_revisit() {
        let mut p = fixture();
        let expected = p.entities[0].entity.clone();
        let last = p.entities[1].entity.clone();
        let v = AdmittedView::from_admitted_parts(p.clone()).unwrap();
        assert_eq!(
            unique(v.resolve(&Target::CurrentFocus).unwrap()).entity,
            last
        );
        let t = unique(
            v.resolve(&Target::Explicit(AliasKey("disque de lohar".into())))
                .unwrap(),
        );
        assert_eq!(t.entity, expected);
        assert!(v.plan(&t, relation()).unwrap().require_focus_commit);
        p.focuses.push(focus(
            &p.head.scope,
            40,
            9,
            FocusOp::Select(t.entity.clone()),
        ));
        let v = AdmittedView::from_admitted_parts(p).unwrap();
        let next = unique(v.resolve(&Target::CurrentFocus).unwrap());
        assert_eq!(next.entity, expected);
        assert!(!v.plan(&next, relation()).unwrap().require_focus_commit);
    }
    #[test]
    fn distant_explicit_alias_and_topic_boundary() {
        let mut p = fixture();
        let expected = p.entities[2].entity.clone();
        p.focuses.push(focus(&p.head.scope, 47, 10, FocusOp::Clear));
        let v = AdmittedView::from_admitted_parts(p).unwrap();
        assert_eq!(
            v.resolve(&Target::CurrentFocus).unwrap(),
            Resolution::NoFocus
        );
        assert_eq!(
            unique(
                v.resolve(&Target::Explicit(AliasKey("caillou de felor".into())))
                    .unwrap()
            )
            .entity,
            expected
        );
    }
    #[test]
    fn same_labels_different_scopes_and_foreign_record_refused() {
        let mut p = fixture();
        let other = scope(ScopeKind::WorldVirtual, "nadir-door");
        let foreign = entity(&other, 8, 11);
        p.entities.push(foreign);
        assert_eq!(
            AdmittedView::from_admitted_parts(p).unwrap_err(),
            Refusal::Scope
        );
    }
    #[test]
    fn omitted_alias_or_focus_closure_is_not_absence() {
        let mut p = fixture();
        p.frontier_complete = false;
        let v = AdmittedView::from_admitted_parts(p).unwrap();
        assert_eq!(
            v.resolve(&Target::CurrentFocus),
            Err(Refusal::MissingClosure)
        );
        assert_eq!(
            v.resolve(&Target::Explicit(AliasKey("unknown".into()))),
            Err(Refusal::MissingClosure)
        );
    }
    #[test]
    fn ambiguity_consumed_once_version_and_choice() {
        let mut p = fixture();
        let selected = p.entities[1].entity.clone();
        p.aliases.push(alias(
            &p.head.scope,
            8,
            12,
            "disque de lohar",
            &p.entities[1],
            AliasOp::Bind,
        ));
        let v = AdmittedView::from_admitted_parts(p.clone()).unwrap();
        let ambiguous = v
            .resolve(&Target::Explicit(AliasKey("disque de lohar".into())))
            .unwrap();
        let Resolution::Ambiguous(candidates) = ambiguous else {
            panic!("expected ambiguity")
        };
        // Pre-prompt view cannot mint authority; commit prompt at seq 50,
        // then admit the actual post-prompt head (version 51).
        assert_eq!(v.pending(), Err(Refusal::WrongChoice));
        p.prompt = Some(PromptEvidence {
            source: evidence(&p.head.scope, 50, 21),
            candidates,
            consumed_by: None,
        });
        p.head.version = 51;
        let v = AdmittedView::from_admitted_parts(p.clone()).unwrap();
        let pending = v.pending().unwrap();
        assert_eq!(
            v.consume_choice(&pending, &selected).unwrap().entity,
            selected
        );
        assert_eq!(
            v.consume_choice(&pending, &p.entities[2].entity),
            Err(Refusal::WrongChoice)
        );
        p.head.version += 1;
        let new = AdmittedView::from_admitted_parts(p.clone()).unwrap();
        assert_eq!(
            new.consume_choice(&pending, &selected),
            Err(Refusal::StaleChoice)
        );
        p.prompt.as_mut().unwrap().consumed_by = Some(evidence(&p.head.scope, 51, 22));
        let consumed = AdmittedView::from_admitted_parts(p).unwrap();
        assert_eq!(consumed.pending(), Err(Refusal::ConsumedChoice));
    }
    #[test]
    fn alias_correction_preserves_entity_and_unrelated_alias() {
        let mut p = fixture();
        let e = p.entities[0].clone();
        let unrelated = p.entities[1].entity.clone();
        p.aliases.push(alias(
            &p.head.scope,
            9,
            13,
            "disque de lohar",
            &e,
            AliasOp::Retire,
        ));
        p.complete_aliases.insert(AliasKey("disque bleu".into()));
        p.aliases.push(alias(
            &p.head.scope,
            10,
            14,
            "disque bleu",
            &e,
            AliasOp::Bind,
        ));
        let v = AdmittedView::from_admitted_parts(p).unwrap();
        assert_eq!(
            v.resolve(&Target::Explicit(AliasKey("disque de lohar".into())))
                .unwrap(),
            Resolution::Unknown
        );
        assert_eq!(
            unique(
                v.resolve(&Target::Explicit(AliasKey("disque bleu".into())))
                    .unwrap()
            )
            .entity,
            e.entity
        );
        assert_eq!(
            unique(
                v.resolve(&Target::Explicit(AliasKey("plume de penir".into())))
                    .unwrap()
            )
            .entity,
            unrelated
        );
    }
    #[test]
    fn fabricated_target_or_schema_refused() {
        let p = fixture();
        let target = TargetRef {
            entity: p.entities[0].entity.clone(),
            source: evidence(&p.head.scope, 22, 44),
            explicit: true,
        };
        let v = AdmittedView::from_admitted_parts(p).unwrap();
        assert_eq!(v.plan(&target, relation()), Err(Refusal::InvalidEvidence));
        let t = unique(v.resolve(&Target::CurrentFocus).unwrap());
        assert_eq!(
            v.plan(
                &t,
                RelationId {
                    id: "".into(),
                    schema_version: 0,
                    schema_digest: [0; 32]
                }
            ),
            Err(Refusal::InvalidRelation)
        );
    }
    #[test]
    fn invalid_tombstone_and_scope_replay_refused() {
        let mut p = fixture();
        p.aliases.push(alias(
            &p.head.scope,
            9,
            15,
            "caillou de felor",
            &p.entities[0],
            AliasOp::Retire,
        ));
        assert_eq!(
            AdmittedView::from_admitted_parts(p).unwrap_err(),
            Refusal::ConflictingEvent
        );
        let mut p = fixture();
        p.head.scope.epoch += 1;
        assert_eq!(
            AdmittedView::from_admitted_parts(p).unwrap_err(),
            Refusal::Scope
        );
    }
    #[test]
    fn verified_context_epoch_change_preserves_entity_id() {
        let mut p = fixture();
        let expected = p.entities[0].entity.clone();
        p.head.scope.epoch = 2;
        for e in &mut p.entities {
            e.source.scope.epoch = 2
        }
        for a in &mut p.aliases {
            a.source.scope.epoch = 2
        }
        for f in &mut p.focuses {
            f.source.scope.epoch = 2
        }
        let v = AdmittedView::from_admitted_parts(p).unwrap();
        assert_eq!(
            unique(
                v.resolve(&Target::Explicit(AliasKey("disque de lohar".into())))
                    .unwrap()
            )
            .entity,
            expected
        );
    }
    #[test]
    fn opaque_entity_keys_distinguish_homonym_domains() {
        let a = entity(&scope(ScopeKind::WorldVirtual, "Azur"), 0, 1).entity;
        let b = entity(&scope(ScopeKind::WorldReal, "Azur"), 0, 1).entity;
        assert_ne!(a.opaque_key(), b.opaque_key());
        let mut c = scope(ScopeKind::WorldVirtual, "Azur");
        c.epoch = 42;
        assert_eq!(a.opaque_key(), entity(&c, 0, 1).entity.opaque_key());
    }
}
