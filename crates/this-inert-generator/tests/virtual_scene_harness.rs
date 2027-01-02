//! Test-only consumer of the existing harness and resolver for static virtual scenes.
//! Place at crates/this-inert-generator/tests/virtual_scene_harness.rs.
//! Run: cargo test --locked -p this-inert-generator --features harness --test virtual_scene_harness
//! No production tool registration, arbitrary model assertions, graph writes,
//! real construction, native geometry or external proof import.
#![cfg(feature = "harness")]
use async_trait::async_trait;
use futures::executor::block_on;
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};
use this_harness::{
    Cancel, Declaration, Effect, Outcome, ToolCall, ToolCallContext, ToolSpec, Toolbox,
};
use this_inert_generator::resolve::{
    Answer, Level, Limits, Lit, Query, ResolveTool, Rule, Theory, Verdict,
};

const TOOL: &str = "inspect_virtual_scene";
const TOOL_REV: u32 = 1;
#[derive(Clone, Debug, PartialEq, Eq)]
struct Context {
    scope: u8,
    may_read: bool,
    rule_rev: u32,
    palette_rev: u32,
    capability_rev: u32,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Piece {
    cell: Option<[i16; 2]>,
    roughness_milli: Option<i32>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct AssemblyReceipt {
    id: u8,
    scene_rev: u64,
    context: Context,
    complete: bool,
    occupied: Vec<(u8, [i16; 2])>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Scene {
    id: u8,
    revision: u64,
    members: Vec<u8>,
    pieces: BTreeMap<u8, Piece>,
    assembled: Option<AssemblyReceipt>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Host {
    context: Context,
    scenes: [Scene; 2],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Readiness {
    Ready,
    Refused,
    Unsettled,
}

/// Execute the tiny virtual-placement witness on a fresh synthetic grid.
/// This does not construct an actual physical object or claim native mesh proof.
fn virtual_receipt(s: &Scene, c: &Context) -> Option<AssemblyReceipt> {
    if !c.may_read || s.members.is_empty() {
        return None;
    }
    let mut ids = BTreeSet::new();
    let mut cells = BTreeSet::new();
    let mut occupied = vec![];
    for &id in &s.members {
        if !ids.insert(id) {
            return None;
        }
        let p = s.pieces.get(&id)?.cell?;
        if !cells.insert(p) {
            return None;
        }
        occupied.push((id, p));
    }
    Some(AssemblyReceipt {
        id: s.id,
        scene_rev: s.revision,
        context: c.clone(),
        complete: true,
        occupied,
    })
}
/// Host-side independent measurements. Only actual complete matching synthetic
/// receipt is admitted as a fact; mere observation, missing rows, stale version
/// and incomplete receipt are not proof.
fn measure(s: &Scene, c: &Context) -> (Readiness, Readiness) {
    let mut material = Readiness::Ready;
    let mut geometry = Readiness::Ready;
    if s.members.is_empty() {
        material = Readiness::Unsettled;
        geometry = Readiness::Unsettled;
    }
    let mut ids = BTreeSet::new();
    let mut cells = BTreeSet::new();
    for &id in &s.members {
        if !ids.insert(id) {
            geometry = Readiness::Refused;
        }
        let Some(p) = s.pieces.get(&id) else {
            if material != Readiness::Refused {
                material = Readiness::Unsettled;
            }
            if geometry != Readiness::Refused {
                geometry = Readiness::Unsettled;
            }
            continue;
        };
        match p.roughness_milli {
            Some(v) if !(0..=1000).contains(&v) => material = Readiness::Refused,
            Some(_) => {}
            None if material != Readiness::Refused => material = Readiness::Unsettled,
            _ => {}
        }
        match p.cell {
            Some(v) if !cells.insert(v) => geometry = Readiness::Refused,
            Some(_) => {}
            None if geometry != Readiness::Refused => geometry = Readiness::Unsettled,
            _ => {}
        }
    }
    if geometry == Readiness::Ready
        && (s.assembled.is_none() || s.assembled != virtual_receipt(s, c))
    {
        geometry = Readiness::Unsettled;
    }
    (material, geometry)
}
/// Separate integral oracle: no normalized theory, no cache, no solver or
/// measured helper. Every member and exact execution receipt is checked anew.
fn full(s: &Scene, c: &Context) -> Readiness {
    let mut missing = s.members.is_empty();
    // Membership uniqueness is independent of whether rows/cells exist.
    let mut all_ids = s.members.clone();
    all_ids.sort_unstable();
    if all_ids.windows(2).any(|p| p[0] == p[1]) {
        return Readiness::Refused;
    }
    let mut pairs = Vec::new();
    for &id in &s.members {
        let Some(row) = s.pieces.get(&id) else {
            missing = true;
            continue;
        };
        if row
            .roughness_milli
            .is_some_and(|v| !(0..=1000).contains(&v))
        {
            return Readiness::Refused;
        }
        if row.roughness_milli.is_none() {
            missing = true
        }
        if let Some(cell) = row.cell {
            if pairs.iter().any(|&(i, p)| i == id || p == cell) {
                return Readiness::Refused;
            }
            pairs.push((id, cell));
        } else {
            missing = true
        }
    }
    if missing {
        return Readiness::Unsettled;
    }
    let Some(r) = &s.assembled else {
        return Readiness::Unsettled;
    };
    if r.complete
        && r.id == s.id
        && r.scene_rev == s.revision
        && r.context == *c
        && r.occupied == pairs
        && c.may_read
    {
        Readiness::Ready
    } else {
        Readiness::Unsettled
    }
}
fn name(id: u8) -> String {
    format!("virtual-scene-{id}:ready")
}
fn facts(t: &mut Theory, s: &Scene, c: &Context) -> Lit {
    let ready = t.claim(&name(s.id)).unwrap();
    let material = t
        .claim(&format!("virtual-scene-{}:material", s.id))
        .unwrap();
    let geometry = t
        .claim(&format!("virtual-scene-{}:assembly", s.id))
        .unwrap();
    let source = t
        .claim(&format!("virtual-scene-{}:rev{}", s.id, s.revision))
        .unwrap();
    t.known(source).unwrap();
    let mut known = |lit: Lit, r| match r {
        Readiness::Ready => {
            t.known(lit).unwrap();
        }
        Readiness::Refused => {
            t.known(!lit).unwrap();
        }
        Readiness::Unsettled => {}
    };
    let (a, b) = measure(s, c);
    known(material, a);
    known(geometry, b);
    t.rule(Rule::when([source, material, geometry]).then([ready]))
        .unwrap();
    t.rule(Rule::when([source, !material]).then([!ready]))
        .unwrap();
    t.rule(Rule::when([source, !geometry]).then([!ready]))
        .unwrap();
    ready
}
fn theory(s: &Scene, c: &Context) -> (Theory, Lit) {
    let mut t = Theory::new();
    let l = facts(&mut t, s, c);
    (t, l)
}
fn whole_host(h: &Host) -> Theory {
    let mut t = Theory::new();
    for s in &h.scenes {
        facts(&mut t, s, &h.context);
    }
    t
}
fn query(lit: Lit, negate: bool) -> Query {
    Query {
        why: vec![if negate { !lit } else { lit }],
        repairs: 1,
        consequences: false,
    }
}
fn expected(v: Readiness, negate: bool) -> Option<Verdict> {
    match (v, negate) {
        (Readiness::Ready, false) | (Readiness::Refused, true) => Some(Verdict::Follows),
        (Readiness::Refused, false) | (Readiness::Ready, true) => Some(Verdict::RuledOut),
        (Readiness::Unsettled, _) => None,
    }
}
fn check_reason(answer: &Answer, t: &Theory, v: Readiness, negate: bool) {
    assert!(answer.matches_theory(t));
    let reason = &answer.reasons()[0];
    match expected(v, negate) {
        Some(e) => {
            assert_eq!(reason.verdict, e);
            assert_eq!(reason.level, Some(Level::Certain));
            assert!(reason.proof.is_some());
        }
        None => assert!(matches!(reason.verdict, Verdict::Open | Verdict::Unsettled)),
    }
}
fn certified(a: &Answer) -> bool {
    a.reasons().len() == 1
        && matches!(a.reasons()[0].verdict, Verdict::Follows | Verdict::RuledOut)
        && a.reasons()[0].level == Some(Level::Certain)
        && a.reasons()[0].proof.is_some()
}
/// Test-only trusted local cache. No imported Answer admitted. Complete scene
/// and context are exact, not a hash alone; query, limits and tool version
/// also bind the witness. Certain negative conclusions are valid evidence;
/// unknown/unsettled answers and tool refusals are never retained.
struct Entry {
    scene: Scene,
    context: Context,
    query: Query,
    limits: Limits,
    tool: u32,
    answer: Answer,
}
struct SceneTool {
    host: Rc<RefCell<Host>>,
    limits: Cell<Limits>,
    cache: RefCell<Vec<Entry>>,
    solves: Cell<usize>,
    hits: Cell<usize>,
}
impl SceneTool {
    fn new(host: Rc<RefCell<Host>>) -> Self {
        Self {
            host,
            limits: Cell::new(Limits::QUICK),
            cache: RefCell::new(vec![]),
            solves: Cell::new(0),
            hits: Cell::new(0),
        }
    }
    fn checked(&self, id: u8, negate: bool) -> Outcome {
        let h = self.host.borrow();
        if !h.context.may_read {
            return Outcome::refused(
                "Virtual scene not readable in this fixture",
                "virtual_scene_scope",
            );
        }
        let Some(s) = h.scenes.get(id as usize) else {
            return Outcome::invalid_arguments("Unknown fixture scene", "virtual_scene_id");
        };
        let c = &h.context;
        let limits = self.limits.get();
        let (t, l) = theory(s, c);
        let q = query(l, negate);
        let mut cache = self.cache.borrow_mut();
        cache.retain(|e| e.context == *c && (e.scene.id != id || e.scene == *s));
        if let Some(e) = cache.iter().find(|e| {
            e.scene == *s
                && e.context == *c
                && e.query == q
                && e.limits == limits
                && e.tool == TOOL_REV
                && e.answer.matches_theory(&t)
                && certified(&e.answer)
        }) {
            self.hits.set(self.hits.get() + 1);
            return Outcome::ok(e.answer.text(&t)).with_structured(e.answer.json(&t));
        }
        let a = t.resolve(&q, limits);
        self.solves.set(self.solves.get() + 1);
        let outcome = Outcome::ok(a.text(&t)).with_structured(a.json(&t));
        if certified(&a) {
            if cache.len() >= 8 {
                cache.remove(0);
            }
            cache.push(Entry {
                scene: s.clone(),
                context: c.clone(),
                query: q,
                limits,
                tool: TOOL_REV,
                answer: a,
            });
        }
        outcome
    }
}
#[async_trait(?Send)]
impl Toolbox for SceneTool {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: TOOL.into(),
            description: "Read only a host-owned virtual scene fixture's checked readiness".into(),
            parameters: json!({"type":"object","additionalProperties":false,"required":["scene","not_ready"],"properties":{"scene":{"type":"integer","minimum":0,"maximum":1},"not_ready":{"type":"boolean"}}}),
            parallel_safe: false,
        }]
    }
    fn declarations(&self) -> Vec<Declaration> {
        vec![Declaration::reads(TOOL)]
    }
    async fn call_with_cancel(&self, call: &ToolCall, cancel: &Cancel) -> Outcome {
        if cancel.is_cancelled() {
            return Outcome::refused("Virtual fixture call cancelled", "virtual_scene_cancelled");
        }
        self.call(call).await
    }
    async fn call(&self, call: &ToolCall) -> Outcome {
        let a = &call.arguments;
        if call.name != TOOL || a.as_object().is_none_or(|o| o.len() != 2) {
            return Outcome::invalid_arguments(
                "Only the virtual scene fixture query is allowed",
                "virtual_scene_arguments",
            );
        }
        match (a["scene"].as_u64(), a["not_ready"].as_bool()) {
            (Some(id), Some(n)) if id <= 1 => self.checked(id as u8, n),
            _ => Outcome::invalid_arguments(
                "Invalid virtual fixture query",
                "virtual_scene_arguments",
            ),
        }
    }
}
fn request(tool: &str, id: u8, negate: bool) -> ToolCall {
    ToolCall {
        id: "virtual-fixture-call".into(),
        name: tool.into(),
        arguments: json!({"scene":id,"not_ready":negate}),
    }
}
fn initial() -> Host {
    let context = Context {
        scope: 1,
        may_read: true,
        rule_rev: 1,
        palette_rev: 1,
        capability_rev: 1,
    };
    let scene = |id: u8, offset: i16| {
        let mut s = Scene {
            id,
            revision: 0,
            members: vec![0, 1],
            pieces: BTreeMap::from([
                (
                    0,
                    Piece {
                        cell: Some([offset, 0]),
                        roughness_milli: Some(450),
                    },
                ),
                (
                    1,
                    Piece {
                        cell: Some([offset, 1]),
                        roughness_milli: Some(700),
                    },
                ),
            ]),
            assembled: None,
        };
        s.assembled = virtual_receipt(&s, &context);
        s
    };
    let scenes = [scene(0, 0), scene(1, 10)];
    Host { context, scenes }
}
fn call_check(tool: &SceneTool, host: &Rc<RefCell<Host>>, id: u8, negate: bool) {
    let before = host.borrow().clone();
    let context = ToolCallContext {
        index: 0,
        origin: None,
    };
    let cancel = Cancel::new();
    // Actual harness context entry, no synthetic nested delivery or invented origin.
    // Closed test fixture authority is host-owned, never from call arguments.
    let got = block_on(Toolbox::call_with_context(
        tool,
        &request(TOOL, id, negate),
        &cancel,
        &context,
    ));
    assert_eq!(*host.borrow(), before);
    let h = host.borrow();
    let s = &h.scenes[id as usize];
    let (t, l) = theory(s, &h.context);
    let fresh = t.resolve(&query(l, negate), tool.limits.get());
    check_reason(&fresh, &t, full(s, &h.context), negate);
    assert_eq!(got.structured, Some(fresh.json(&t)));
    assert_eq!(got.text, fresh.text(&t));
    assert!(
        got.refused.is_none()
            && got.failed.is_none()
            && got.before.is_empty()
            && got.after.is_empty()
    );
    assert!(got.observable.is_none() && got.deferred.is_none());
}
#[test]
fn actual_harness_toolbox_binds_query_limits_context_and_exact_receipt() {
    let host = Rc::new(RefCell::new(initial()));
    let tool = SceneTool::new(host.clone());
    assert_eq!(tool.declarations()[0].effect, Effect::Read);
    assert_eq!(tool.specs()[0].name, TOOL);
    call_check(&tool, &host, 0, false);
    call_check(&tool, &host, 1, false);
    call_check(&tool, &host, 0, false);
    assert_eq!(tool.hits.get(), 1);
    // Opposite question, identical theory: must not reuse the answer.
    call_check(&tool, &host, 0, true);
    assert_eq!(tool.solves.get(), 3);
    tool.limits.set(Limits::DEFAULT);
    call_check(&tool, &host, 0, true);
    assert_eq!(tool.solves.get(), 4);
    // Test-only stale adapter version cannot serve the current request even
    // though its theory/query/limits remain identical.
    for e in tool.cache.borrow_mut().iter_mut() {
        if e.scene.id == 0 && e.limits == Limits::DEFAULT {
            e.tool = 0;
        }
    }
    let before = tool.solves.get();
    call_check(&tool, &host, 0, true);
    assert_eq!(tool.solves.get(), before + 1);
    tool.limits.set(Limits::QUICK);
    // Edit only scene0: scene1's complete source footprint is unchanged.
    {
        let mut h = host.borrow_mut();
        let s = &mut h.scenes[0];
        s.revision += 1;
        s.pieces.get_mut(&0).unwrap().roughness_milli = Some(1200);
    }
    let before = tool.solves.get();
    call_check(&tool, &host, 1, false);
    assert_eq!(tool.solves.get(), before);
    call_check(&tool, &host, 0, false);
    assert_eq!(tool.solves.get(), before + 1);
    // The independently proven negative is a successful read, not a refusal.
    let negative_hits = tool.hits.get();
    call_check(&tool, &host, 0, false);
    assert_eq!(tool.hits.get(), negative_hits + 1);
    // Remove a material measurement. Stale assembly/knowledge becomes open;
    // no proof cache hit and no successful reinterpretation of missing data.
    {
        let mut h = host.borrow_mut();
        let s = &mut h.scenes[0];
        s.revision += 1;
        s.pieces.get_mut(&0).unwrap().roughness_milli = None;
    }
    let before = tool.solves.get();
    call_check(&tool, &host, 0, false);
    call_check(&tool, &host, 0, false);
    assert_eq!(tool.solves.get(), before + 2);
    // Restore measured scene with a new actually generated virtual receipt.
    {
        let mut h = host.borrow_mut();
        let c = h.context.clone();
        let s = &mut h.scenes[0];
        s.revision += 1;
        s.pieces.get_mut(&0).unwrap().roughness_milli = Some(450);
        s.assembled = virtual_receipt(s, &c);
    }
    call_check(&tool, &host, 0, false);
    // Same geometry, rule revision changed: old know-how is not admitted.
    {
        host.borrow_mut().context.rule_rev += 1;
    }
    call_check(&tool, &host, 0, false);
    let before = tool.solves.get();
    let cancelled = Cancel::new();
    cancelled.cancel();
    let context = ToolCallContext {
        index: 7,
        origin: None,
    };
    let cancellation = block_on(Toolbox::call_with_context(
        &tool,
        &request(TOOL, 0, false),
        &cancelled,
        &context,
    ));
    assert_eq!(
        cancellation.refused.as_deref(),
        Some("virtual_scene_cancelled")
    );
    assert_eq!(tool.solves.get(), before);
    {
        host.borrow_mut().context.may_read = false;
    }
    let refused = block_on(Toolbox::call(&tool, &request(TOOL, 0, false)));
    assert!(refused.refused.is_some());
    assert_eq!(tool.solves.get(), before);
    let invalid = block_on(Toolbox::call(
        &tool,
        &ToolCall {
            id: "x".into(),
            name: TOOL.into(),
            arguments: json!({"scene":0,"not_ready":false,"known":["virtual-scene-0:ready"]}),
        },
    ));
    assert!(invalid.invalid_arguments && invalid.refused.is_some());
}
#[test]
fn existing_resolve_live_harness_toolbox_matches_fresh_whole_virtual_oracle() {
    let host = Rc::new(RefCell::new(initial()));
    let shared = host.clone();
    let live =
        ResolveTool::over_live(move || whole_host(&shared.borrow())).with_limits(Limits::QUICK);
    assert_eq!(live.declarations()[0].effect, Effect::Read);
    for stage in 0..4 {
        if stage == 1 {
            let mut h = host.borrow_mut();
            h.scenes[0].revision += 1;
            h.scenes[0].pieces.get_mut(&0).unwrap().roughness_milli = Some(1200);
        }
        if stage == 2 {
            let mut h = host.borrow_mut();
            h.scenes[0].revision += 1;
            h.scenes[0].pieces.get_mut(&0).unwrap().roughness_milli = None;
        }
        if stage == 3 {
            let mut h = host.borrow_mut();
            let c = h.context.clone();
            let s = &mut h.scenes[0];
            s.revision += 1;
            s.pieces.get_mut(&0).unwrap().roughness_milli = Some(450);
            s.assembled = virtual_receipt(s, &c);
        }
        let full_tool = ResolveTool::over(whole_host(&host.borrow()))
            .whole()
            .with_limits(Limits::QUICK);
        for id in 0..2u8 {
            for negative in [false, true] {
                let literal = if negative {
                    format!("!{}", name(id))
                } else {
                    name(id)
                };
                let call = ToolCall {
                    id: "read-only".into(),
                    name: "resolve_claims".into(),
                    arguments: json!({"why":[literal],"repairs":1,"consequences":false}),
                };
                let a = block_on(Toolbox::call(&live, &call)).structured.unwrap();
                let b = block_on(Toolbox::call(&full_tool, &call))
                    .structured
                    .unwrap();
                let project = |v: &Value| {
                    json!([
                        v["why"][0]["literal"],
                        v["why"][0]["verdict"],
                        v["why"][0]["level"],
                        v["why"][0]["proved"]
                    ])
                };
                assert_eq!(project(&a), project(&b));
                let h = host.borrow();
                if let Some(e) = expected(full(&h.scenes[id as usize], &h.context), negative) {
                    assert_eq!(
                        a["why"][0]["verdict"],
                        match e {
                            Verdict::Follows => "follows",
                            Verdict::RuledOut => "ruled_out",
                            _ => unreachable!(),
                        }
                    );
                    assert_eq!(a["why"][0]["level"], "certain");
                    assert_eq!(a["why"][0]["proved"], true);
                } else {
                    assert!(matches!(
                        a["why"][0]["verdict"].as_str(),
                        Some("open" | "unsettled")
                    ));
                }
            }
        }
    }
}

#[test]
fn duplicate_missing_members_and_stale_virtual_receipts_refuse_or_remain_open() {
    let h = initial();
    let c = &h.context;
    let original = &h.scenes[0];
    for missing in [0, 1, 2] {
        let mut s = original.clone();
        s.members = vec![0, 1, 0];
        s.revision += 1;
        if missing == 1 {
            s.pieces.remove(&0);
        }
        if missing == 2 {
            s.pieces.get_mut(&0).unwrap().cell = None;
        }
        let (m, g) = measure(&s, c);
        assert!(m != Readiness::Refused);
        assert_eq!(g, Readiness::Refused);
        assert_eq!(full(&s, c), Readiness::Refused);
        let (t, l) = theory(&s, c);
        let a = t.resolve(&query(l, false), Limits::QUICK);
        check_reason(&a, &t, Readiness::Refused, false);
    }
    let mut s = original.clone();
    s.assembled = Some(AssemblyReceipt {
        complete: false,
        ..s.assembled.take().unwrap()
    });
    assert_eq!(full(&s, c), Readiness::Unsettled);
    assert_eq!(measure(&s, c).1, Readiness::Unsettled);
    for changed in [
        Context {
            palette_rev: c.palette_rev + 1,
            ..(*c).clone()
        },
        Context {
            rule_rev: c.rule_rev + 1,
            ..(*c).clone()
        },
        Context {
            capability_rev: c.capability_rev + 1,
            ..(*c).clone()
        },
        Context {
            scope: c.scope + 1,
            ..(*c).clone()
        },
    ] {
        assert_eq!(full(original, &changed), Readiness::Unsettled);
        assert_eq!(measure(original, &changed).1, Readiness::Unsettled);
    }
}
