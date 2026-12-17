//! TÉMOIN D'EXÉCUTION INTÉGRÉ des quatre modules persistants (#573 eval, #574 wake,
//! #575 goal, #576 guard), en simulateur inerte : magasin CAS en mémoire, horloge et
//! hôte simulés, transport scripté, outil qui ne fait qu'écrire dans un journal local.
//! Aucun réseau, aucun fichier, aucun processus.
//!
//! Un seul scénario, dans l'ordre :
//!   1. un objectif est enregistré (goal) ;
//!   2. un réveil le déclenche, un VRAI run du harnais exécute l'outil à travers la garde,
//!      sous un VRAI `Recovery` (admit → arm_receipts → resume → finish_clean) ;
//!   3. l'événement de fin arrive DEUX fois ; le reçu (trace + critère) n'est écrit qu'une fois ;
//!   4. un crash au milieu du traitement de fin, REDÉMARRAGE complet, redélivrance : le
//!      traitement est rejoué (déclaré idempotent), sans second effet ni second « Applied » ;
//!   5. un pas distribué dont l'effet est inconnu reste BLOQUÉ, même conversation au repos ;
//!   6. la réconciliation (lue dans le journal d'effets) le libère, puis une RÉVOCATION de
//!      l'hôte, intervenue avant le prochain appel, empêche l'appel : aucun effet de plus ;
//!   7. l'évaluation est SÉPARÉE : autre évaluateur, autre trace que celle qui a motivé
//!      l'amélioration, et un verdict non concluant ne promeut rien.
//!
//! Les écarts d'API que ce scénario a obligé à contourner sont marqués `ÉCART n` et listés
//! dans la description de la PR ; aucun module n'a été modifié pour les faire disparaître.

#![cfg(not(target_arch = "wasm32"))]

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    convert::Infallible,
    rc::Rc,
};

use async_trait::async_trait;
use futures::executor::block_on;
use serde_json::json;
use this_agent::substrate::{Grant, Grants};
use this_harness::{
    BeliefOrigin, Cancel, Clock, ConversationIdentity, ConversationMessageSource, Declaration,
    Delta, Failure, Finish, Harness, Limits, Outcome, ProofLevel, Reply, Request, RevisionOutcome,
    Sleep, Stop, ToolCall, ToolSpec, Toolbox, Transport,
    durable::{Phase, Recovery, RecoveryKey, RecoveryStore},
    persistent_eval as eval, persistent_goal as goal, persistent_guard as guard,
    persistent_wake as wake,
};

// ───────────────────────────── le monde simulé ─────────────────────────────

/// Magasin CAS atomique en mémoire : « durable » = survit à la chute d'un `World`.
#[derive(Default)]
struct Mem {
    records: RefCell<BTreeMap<String, (u64, Vec<u8>)>>,
}

fn id(key: &RecoveryKey) -> String {
    serde_json::to_string(key).unwrap()
}

#[async_trait(?Send)]
impl RecoveryStore for Mem {
    type Error = Infallible;
    async fn load(&self, key: &RecoveryKey) -> Result<Option<Vec<u8>>, Infallible> {
        Ok(self.records.borrow().get(&id(key)).map(|(_, b)| b.clone()))
    }
    async fn compare_and_swap(
        &self,
        key: &RecoveryKey,
        expected: Option<u64>,
        new_revision: u64,
        record: &[u8],
    ) -> Result<bool, Infallible> {
        let mut records = self.records.borrow_mut();
        if records.get(&id(key)).map(|(r, _)| *r) != expected {
            return Ok(false);
        }
        records.insert(id(key), (new_revision, record.to_vec()));
        Ok(true)
    }
}

impl Mem {
    fn keys_containing(&self, needle: &str) -> usize {
        self.records
            .borrow()
            .keys()
            .filter(|k| k.contains(needle))
            .count()
    }
}

/// Le monde extérieur : il SURVIT aux redémarrages. Journal d'effets (ce que l'outil a
/// réellement fait) et état d'habilitation de l'hôte.
struct Outside {
    effects: RefCell<Vec<String>>,
    standing: RefCell<guard::Standing>,
    mono: Cell<f64>,
}

struct Host(Rc<Outside>);
impl guard::PersistentHost for Host {
    fn identity(&self) -> Option<guard::HostIdentity> {
        Some(guard::HostIdentity {
            host: "atelier".into(),
            principal: "agent".into(),
            epoch: 1,
        })
    }
    fn standing(&self, _: &guard::HostIdentity) -> guard::Standing {
        self.0.standing.borrow().clone()
    }
}

struct SimClock(Rc<Outside>);
impl Clock for SimClock {
    fn now_ms(&self) -> f64 {
        1_000_000.0 + self.0.mono.get()
    }
    fn now_mono_ms(&self) -> f64 {
        self.0.mono.get()
    }
    fn sleep(&self, _: u64) -> Option<Sleep> {
        None
    }
}

/// L'outil inerte : il écrit une ligne dans le journal d'effets. C'est TOUT ce qu'il fait.
struct Deploy(Rc<Outside>);
#[async_trait(?Send)]
impl Toolbox for Deploy {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: "deploy".into(),
            description: "inert".into(),
            parameters: json!({"type": "object"}),
            parallel_safe: false,
        }]
    }
    fn declarations(&self) -> Vec<Declaration> {
        vec![Declaration::writes("deploy")]
    }
    async fn call(&self, call: &ToolCall) -> Outcome {
        self.0.effects.borrow_mut().push(call.id.clone());
        Outcome::ok("deployed")
    }
}

/// Un modèle scripté : appelle `deploy` une fois (id = `call_id`), puis répond.
struct Script {
    call_id: String,
    spoke: RefCell<bool>,
}
#[async_trait(?Send)]
impl Transport for Script {
    async fn stream(&self, _: &Request, _: &Cancel, _: Delta) -> Result<Reply, Failure> {
        let first = !self.spoke.replace(true);
        Ok(Reply {
            text: if first { String::new() } else { "Done.".into() },
            calls: if first {
                vec![ToolCall {
                    id: self.call_id.clone(),
                    name: "deploy".into(),
                    arguments: json!({}),
                }]
            } else {
                Vec::new()
            },
            finish: if first { Finish::Tools } else { Finish::Stop },
            served: None,
            usage: None,
        })
    }
}

// ───────────────────────────── identités ─────────────────────────────
// ÉCART 1 : quatre vocabulaires d'identité, aucun type commun ni conversion :
//   goal  : ConversationIdentity{entity,scope,conversation,session}
//   wake/Recovery : RecoveryKey{principal,scope,conversation}
//   guard : HostIdentity{host,principal,epoch}
//   eval  : (principal, scope) en `label_ok` (charset plus étroit : pas d'espace, etc.)
// Le test les aligne À LA MAIN (entity == principal == "agent", scope == "ws").

fn who() -> ConversationIdentity {
    ConversationIdentity {
        entity: "agent".into(),
        scope: "ws".into(),
        conversation: "conv".into(),
        session: "s1".into(),
    }
}

fn run_key() -> RecoveryKey {
    RecoveryKey {
        principal: "agent".into(),
        scope: "ws".into(),
        conversation: "conv".into(),
    }
}

fn wake_key() -> RecoveryKey {
    RecoveryKey {
        principal: "agent".into(),
        scope: "ws".into(),
        conversation: "wake:conv".into(),
    }
}

fn owner_word(n: u32) -> ConversationMessageSource {
    ConversationMessageSource {
        id: format!("m{n}"),
        author: "agent".into(),
    }
}

fn ceiling() -> Grants {
    let mut g = Grants::new();
    g.put(Grant::granted("deploy", "test"));
    g
}

fn event(kind: &str, id: &str) -> wake::Wake {
    wake::HostEvent {
        source: "host".into(),
        kind: kind.into(),
        id: id.into(),
        payload: json!({ "id": id }),
    }
    .normalize()
    .unwrap()
}

// ───────────────────────────── un « processus » ─────────────────────────────

/// Tout ce qu'un processus reconstruit à son démarrage, uniquement depuis le magasin durable.
struct World<'a> {
    store: &'a Mem,
    outside: Rc<Outside>,
    ledger: wake::WakeLedger<'a, Mem>,
    goal: goal::PersistentGoal<'a, Mem>,
    eval: eval::PersistentEval<'a, Mem>,
}

async fn boot<'a>(store: &'a Mem, outside: &Rc<Outside>, first: bool) -> World<'a> {
    let ledger = wake::WakeLedger::open(store, wake_key()).await.unwrap();
    let goal = if first {
        goal::PersistentGoal::create(
            store,
            &who(),
            "g1",
            "Déployer la v1",
            vec![goal::GoalCriterion {
                id: "deployed".into(),
                text: "la v1 est déployée".into(),
            }],
            owner_word(1),
            1_000,
        )
        .await
        .unwrap()
    } else {
        goal::PersistentGoal::open(store, &who(), "g1")
            .await
            .unwrap()
    };
    let eval = eval::PersistentEval::new(store, "agent", "ws").unwrap();
    World {
        store,
        outside: outside.clone(),
        ledger,
        goal,
        eval,
    }
}

/// Un run du harnais SOUS `Recovery`, l'outil passant par la garde. Rend l'arrêt et la garde.
/// Si `finish`, l'enregistrement de reprise repasse à Idle (finish_clean) ; sinon il reste
/// InFlight, comme après un arrêt non propre.
async fn run_once(
    w: &World<'_>,
    run: &str,
    call_id: &str,
    finish: bool,
) -> (Option<Stop>, Rc<guard::PersistentGuard>) {
    let guard = Rc::new(
        guard::PersistentGuard::bind(
            Rc::new(Deploy(w.outside.clone())),
            Rc::new(Host(w.outside.clone())),
            Rc::new(SimClock(w.outside.clone())),
            guard::KillSwitch::new(),
            "atelier",
            ceiling(),
            guard::GuardLimits::new(5, 60_000).unwrap(),
        )
        .unwrap(),
    );
    let harness = Harness::new(
        "fixture",
        Limits::default(),
        Rc::new(Script {
            call_id: call_id.into(),
            spoke: RefCell::new(false),
        }),
        guard.clone(),
        |_| {},
    );
    let mut recovery = match Recovery::open(w.store, &run_key()).await {
        Ok(r) => r,
        Err(_) => Recovery::initialize(w.store, run_key(), &harness)
            .await
            .unwrap(),
    };
    recovery.restore(&harness).unwrap();
    harness.handle().enqueue("go");
    recovery.save_queue(&harness).await.unwrap();
    recovery.admit(run.into(), &harness).await.unwrap();
    recovery.arm_receipts(&harness).unwrap();
    let stop = harness.resume().await;
    if finish {
        let receipt = recovery.take_receipt(&harness).unwrap();
        recovery.finish_clean(&harness, &receipt).await.unwrap();
    }
    (stop, guard)
}

async fn phase(store: &Mem) -> Phase {
    match Recovery::open(store, &run_key()).await {
        Ok(r) => r.phase().clone(),
        Err(_) => Phase::Idle, // jamais initialisé : rien n'a tourné
    }
}

/// Le traitement de l'événement de fin : il écrit le reçu (trace) et le critère. IDEMPOTENT
/// par construction : `save_trace` est write-once, le geste du but porte un id stable.
/// Rend combien de fois le critère a été réellement APPLIQUÉ (0 ou 1).
async fn close_run(w: &mut World<'_>, run: &str) -> u32 {
    let effects = w.outside.effects.borrow().clone();
    let out_hash = eval::digest(effects.join(",").as_bytes());
    let trace = eval::Trace::new(
        run,
        "done",
        [("deploys".to_string(), effects.len() as u64)],
        vec![out_hash.clone()],
    )
    .unwrap();
    w.eval.save_trace(&trace).await.unwrap();
    let request = goal::GoalRequest {
        id: format!("close:{run}"),
        identity: who(),
        change: goal::GoalChange::MarkCriterion {
            criterion: "deployed".into(),
            met: true,
            origin: BeliefOrigin::Observation {
                tool: "deploy".into(),
                step_index: 0,
                out_hash,
                level: ProofLevel::Write,
            },
        },
        at_ms: 2_000,
    };
    match w.goal.apply(&request).await.unwrap() {
        RevisionOutcome::Applied => 1,
        RevisionOutcome::Replayed => 0,
        RevisionOutcome::Refused { reason } => panic!("critère refusé : {reason}"),
    }
}

// ───────────────────────────── le scénario ─────────────────────────────

#[test]
fn integrated_witness_goal_wake_guard_eval() {
    let store = Mem::default();
    let outside = Rc::new(Outside {
        effects: RefCell::new(Vec::new()),
        standing: RefCell::new(guard::Standing::Active),
        mono: Cell::new(0.0),
    });
    // Compteur de « Applied » du critère sur TOUTE la vie du scénario.
    let mut applied = 0u32;

    block_on(async {
        // ── 1. objectif enregistré ───────────────────────────────────────────────────────
        let mut w = boot(&store, &outside, true).await;
        let step = goal::GoalRequest {
            id: "next-1".into(),
            identity: who(),
            change: goal::GoalChange::SetNextStep {
                text: "déployer la v1".into(),
                origin: BeliefOrigin::Person {
                    source: owner_word(2),
                },
            },
            at_ms: 1_100,
        };
        assert_eq!(w.goal.apply(&step).await.unwrap(), RevisionOutcome::Applied);
        // Le modèle ne peut pas déclarer le critère atteint.
        let claim = goal::GoalRequest {
            id: "claim-1".into(),
            identity: who(),
            change: goal::GoalChange::MarkCriterion {
                criterion: "deployed".into(),
                met: true,
                origin: BeliefOrigin::ModelClaim,
            },
            at_ms: 1_200,
        };
        assert!(matches!(
            w.goal.apply(&claim).await.unwrap(),
            RevisionOutcome::Refused { .. }
        ));
        assert!(!w.goal.achieved());

        // ── 2. un réveil déclenche UN run, l'outil passe par la garde ────────────────────
        let start = event("start", "start-1");
        let start_key = start.dedup().to_string();
        assert!(matches!(
            w.ledger.accept(start.clone()).await.unwrap(),
            wake::Admission::New { .. }
        ));
        assert_eq!(
            w.ledger.resume_plan(&phase(&store).await),
            vec![(start_key.clone(), wake::Resume::Start)]
        );
        // `deploy` est déclaré Write ⇒ jamais rejouable sans réconciliation.
        let replay = wake::Replay::from_declarations(&Deploy(outside.clone()).declarations());
        assert_eq!(replay, wake::Replay::Never);
        // Ordre : dispatch durable AVANT admit/appel (sinon un crash ne laisse aucune trace).
        w.ledger
            .dispatch(&start_key, "run-1", replay)
            .await
            .unwrap();
        let (stop, g) = run_once(&w, "run-1", "call-1", true).await;
        assert_eq!(stop, Some(Stop::Done));
        assert_eq!(g.report().admitted, 1);
        w.ledger
            .complete(&start_key, "run-1", &phase(&store).await)
            .await
            .unwrap();
        assert_eq!(
            *outside.effects.borrow(),
            vec!["call-1".to_string()],
            "effet exécuté UNE fois"
        );
        assert_eq!(phase(&store).await, Phase::Idle);

        // ── 3. l'événement de fin arrive DEUX fois ───────────────────────────────────────
        let end = event("finished", "end-1");
        let end_key = end.dedup().to_string();
        assert!(matches!(
            w.ledger.accept(end.clone()).await.unwrap(),
            wake::Admission::New { .. }
        ));
        // Le traitement de fin est idempotent : l'hôte le déclare, il ne se déduit pas.
        w.ledger
            .dispatch(&end_key, "close-1", wake::Replay::Idempotent)
            .await
            .unwrap();
        applied += close_run(&mut w, "run-1").await;
        // ── 4a. CRASH au milieu : le reçu est écrit, mais `complete` n'a pas eu lieu ────
        drop(w);

        // ── 4b. REDÉMARRAGE complet : tout est relu depuis le magasin ────────────────────
        let mut w = boot(&store, &outside, false).await;
        assert!(w.goal.achieved(), "le critère a survécu au redémarrage");
        // Redélivrance du même événement : doublon, pas un nouveau réveil.
        assert!(matches!(
            w.ledger.accept(end.clone()).await.unwrap(),
            wake::Admission::Duplicate {
                state: wake::EntryState::Dispatched { .. },
                ..
            }
        ));
        let plan = w.ledger.resume_plan(&phase(&store).await);
        assert_eq!(
            plan,
            vec![(
                end_key.clone(),
                wake::Resume::Replay {
                    run: "close-1".into()
                }
            )],
            "seul le traitement idempotent est rejouable"
        );
        w.ledger
            .replay(&end_key, "close-1", "close-2")
            .await
            .unwrap();
        applied += close_run(&mut w, "run-1").await; // rejeu : Replayed, pas Applied
        w.ledger
            .complete(&end_key, "close-2", &phase(&store).await)
            .await
            .unwrap();
        // Troisième livraison, après tout : doublon terminé, rien à faire.
        assert!(matches!(
            w.ledger.accept(end).await.unwrap(),
            wake::Admission::Duplicate {
                state: wake::EntryState::Done,
                ..
            }
        ));
        assert_eq!(applied, 1, "le critère n'a été APPLIQUÉ qu'une fois");
        assert_eq!(outside.effects.borrow().len(), 1, "aucun second effet");
        assert_eq!(
            store.keys_containing("peval/trace/"),
            1,
            "le reçu n'existe qu'une fois"
        );

        // ── 5. effet inconnu : distribué, puis crash AVANT toute admission ──────────────
        let start2 = event("start", "start-2");
        let start2_key = start2.dedup().to_string();
        w.ledger.accept(start2).await.unwrap();
        w.ledger
            .dispatch(&start2_key, "run-2", wake::Replay::Never)
            .await
            .unwrap();
        drop(w); // crash entre dispatch et admit
        let mut w = boot(&store, &outside, false).await;
        let blocked = wake::Resume::Blocked(wake::Block::UnknownEffect {
            run: "run-2".into(),
        });
        // Conversation AU REPOS : l'absence d'InFlight ne prouve rien, c'est bloqué quand même.
        assert_eq!(phase(&store).await, Phase::Idle);
        assert_eq!(
            w.ledger.resume_plan(&Phase::Idle),
            vec![(start2_key.clone(), blocked.clone())]
        );
        // Le harnais n'est PAS lancé : l'effet reste à un.
        assert_eq!(outside.effects.borrow().len(), 1);

        // ── 6. réconciliation lue dans le journal d'effets, puis RÉVOCATION ─────────────
        // ÉCART 2 : rien ne relie le verdict (`wake::Verdict`) à une preuve ; l'hôte lit LUI-MÊME
        // son journal. Ici : aucun effet n'appartient à run-2 ⇒ NoEffect est exact.
        assert!(!outside.effects.borrow().iter().any(|e| e.contains("run-2")));
        w.ledger
            .reconcile(&start2_key, "run-2", wake::Verdict::NoEffect)
            .await
            .unwrap();
        assert_eq!(
            w.ledger.resume_plan(&Phase::Idle),
            vec![(start2_key.clone(), wake::Resume::Start)]
        );
        w.ledger
            .dispatch(&start2_key, "run-3", wake::Replay::Never)
            .await
            .unwrap();
        // L'hôte révoque l'identité AVANT le prochain appel de l'outil.
        *outside.standing.borrow_mut() = guard::Standing::Revoked("révoquée par l'hôte".into());
        // ÉCART 3 : la garde est liée à une identité pour la vie du `bind`, mais son état de
        // verrouillage et ses compteurs sont en mémoire : un redémarrage les remet à zéro (le
        // budget d'appels n'est pas durable). Ici la révocation vient de l'hôte, relue au bind.
        let bound = guard::PersistentGuard::bind(
            Rc::new(Deploy(outside.clone())),
            Rc::new(Host(outside.clone())),
            Rc::new(SimClock(outside.clone())),
            guard::KillSwitch::new(),
            "atelier",
            ceiling(),
            guard::GuardLimits::new(5, 60_000).unwrap(),
        );
        assert_eq!(
            bound.err().unwrap().refusal,
            guard::Refusal::Revoked,
            "plus de liaison"
        );
        // Et une garde liée AVANT la révocation refuse le prochain appel, sans effet :
        *outside.standing.borrow_mut() = guard::Standing::Active;
        let live = guard::PersistentGuard::bind(
            Rc::new(Deploy(outside.clone())),
            Rc::new(Host(outside.clone())),
            Rc::new(SimClock(outside.clone())),
            guard::KillSwitch::new(),
            "atelier",
            ceiling(),
            guard::GuardLimits::new(5, 60_000).unwrap(),
        )
        .unwrap();
        *outside.standing.borrow_mut() = guard::Standing::Revoked("révoquée par l'hôte".into());
        let call = ToolCall {
            id: "call-3".into(),
            name: "deploy".into(),
            arguments: json!({}),
        };
        let refused = live.call(&call).await;
        assert_eq!(refused.refused.as_deref(), Some("persistent_guard.revoked"));
        // Même si l'hôte redit « actif », la garde reste verrouillée.
        *outside.standing.borrow_mut() = guard::Standing::Active;
        assert!(live.call(&call).await.refused.is_some());
        assert!(live.is_latched());
        assert_eq!(live.report().admitted, 0);
        assert_eq!(
            outside.effects.borrow().len(),
            1,
            "aucun effet après révocation"
        );
        // Un outil hors plafond est refusé sans consommer de budget.
        let other = ToolCall {
            id: "x".into(),
            name: "shell".into(),
            arguments: json!({}),
        };
        assert!(live.call(&other).await.refused.is_some());
        // run-3 reste « distribué, effet inconnu » : bloqué jusqu'à la prochaine réconciliation.
        assert_eq!(
            w.ledger.resume_plan(&Phase::Idle),
            vec![(
                start2_key.clone(),
                wake::Resume::Blocked(wake::Block::UnknownEffect {
                    run: "run-3".into()
                })
            )]
        );

        // ── 7. évaluation SÉPARÉE ────────────────────────────────────────────────────────
        // T1 : trace du run qui a motivé l'amélioration (déjà écrite par close_run).
        let t1 = {
            let effects = outside.effects.borrow().clone();
            eval::Trace::new(
                "run-1",
                "done",
                [("deploys".to_string(), effects.len() as u64)],
                vec![eval::digest(effects.join(",").as_bytes())],
            )
            .unwrap()
        };
        assert!(
            w.eval.load_trace(&t1.id).await.is_ok(),
            "la trace du run est relue après redémarrage"
        );
        let improvement =
            eval::Improvement::propose("agent", &t1, &eval::digest(b"patch v2")).unwrap();
        w.eval.propose(&improvement).await.unwrap();
        // T2 : une AUTRE trace, d'un autre run de référence.
        let t2 = eval::Trace::new(
            "run-ref",
            "done",
            [("deploys".to_string(), 1u64)],
            vec![eval::digest(b"ref")],
        )
        .unwrap();
        w.eval.save_trace(&t2).await.unwrap();
        let criteria = [
            eval::Criterion {
                id: "one-deploy".into(),
                check: eval::Check::AtMost {
                    metric: "deploys".into(),
                    bound: 1,
                },
                min_evidence: 1,
            },
            eval::Criterion {
                id: "done".into(),
                check: eval::Check::OutcomeIs {
                    outcome: "done".into(),
                },
                min_evidence: 0,
            },
        ];
        let subject = eval::Subject::Improvement(improvement.id.clone());

        // (a) le proposant ne s'évalue pas lui-même.
        let by_proposer = eval::evaluate(subject.clone(), &t2, &criteria, "agent").unwrap();
        w.eval.save_evaluation(&by_proposer).await.unwrap();
        assert!(matches!(
            w.eval.decide(&improvement.id, &by_proposer.id).await,
            Err(eval::EvalError::NotPromotable("evaluator is the proposer"))
        ));
        // (b) évaluer sur la trace qui a motivé l'amélioration ne prouve rien.
        let on_motivating = eval::evaluate(subject.clone(), &t1, &criteria, "reviewer").unwrap();
        w.eval.save_evaluation(&on_motivating).await.unwrap();
        assert!(matches!(
            w.eval.decide(&improvement.id, &on_motivating.id).await,
            Err(eval::EvalError::NotPromotable(
                "evaluated on the trace that motivated it"
            ))
        ));
        // (c) une preuve manquante est « non concluant », jamais un succès.
        let gap = [eval::Criterion {
            id: "latency".into(),
            check: eval::Check::AtMost {
                metric: "latency_ms".into(),
                bound: 10,
            },
            min_evidence: 0,
        }];
        let inconclusive = eval::evaluate(subject.clone(), &t2, &gap, "reviewer").unwrap();
        assert_eq!(inconclusive.body.overall, eval::Overall::Inconclusive);
        w.eval.save_evaluation(&inconclusive).await.unwrap();
        assert!(matches!(
            w.eval.decide(&improvement.id, &inconclusive.id).await,
            Err(eval::EvalError::NotPromotable("inconclusive evaluation"))
        ));
        // (d) autre évaluateur, autre trace, preuve présente : promue.
        // ÉCART 4 : `evaluator` est un libellé libre (`label_ok`) ; rien ne l'oppose à
        // `HostIdentity.principal` : « agent-2 » passerait pour un tiers. Le contrôle
        // d'indépendance est donc nominal, pas lié à l'identité authentifiée de la garde.
        let good = eval::evaluate(subject, &t2, &criteria, "reviewer").unwrap();
        assert_eq!(good.body.overall, eval::Overall::Pass);
        w.eval.save_evaluation(&good).await.unwrap();
        let decided = w.eval.decide(&improvement.id, &good.id).await.unwrap();
        assert_eq!(
            decided.status,
            eval::Status::Promoted {
                evaluation: good.id.clone()
            }
        );
        // Aucune texte libre dans le magasin d'évaluation : seulement des reçus.
        assert!(
            !store
                .records
                .borrow()
                .iter()
                .filter(|(k, _)| k.contains("peval/"))
                .any(|(_, (_, b))| String::from_utf8_lossy(b).contains("deployed"))
        );
    });
    assert_eq!(applied, 1);
}
