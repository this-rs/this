//! Apprentissage en boucle fermée. Le monde de test a deux spécialistes,
//! tous deux éligibles. Seule la paire servie révèle son résultat.
use async_trait::async_trait;
use futures::executor::block_on;
use std::cell::RefCell;
use std::rc::Rc;
use this_harness::Stop;
use this_harness::routing::adaptive::{AttestedTurn, PairReport, Projection, arms};
use this_harness::routing::*;

fn turn(k: u128, model: &str, images: bool, success: bool) -> AttestedTurn<'_> {
    AttestedTurn {
        decision: k,
        provider: "local",
        model,
        served: model,
        manual: false,
        images: Some(images),
        stop: if success { "done" } else { "failed" },
        doubt: false,
        first_ms: Some(300),
        vote: None,
    }
}

#[test]
fn ni_rejeu_ni_repli_ni_interruption_ni_decision_manuelle() {
    let mut p = Projection::default();
    let t = |k| turn(k, "a", true, true);
    for (i, stop) in ["interrupted", "cancelled", "refused", "?"]
        .into_iter()
        .enumerate()
    {
        p.push(AttestedTurn {
            stop,
            ..t(i as u128)
        });
    }
    p.push(AttestedTurn {
        manual: true,
        ..t(4)
    });
    p.push(AttestedTurn {
        served: "b",
        ..t(5)
    });
    p.push(AttestedTurn { served: "", ..t(6) });
    p.push(AttestedTurn {
        served: "a-2026",
        first_ms: Some(90_000),
        vote: Some("a_cote"),
        ..t(7)
    });
    p.push(t(7));
    p.push(AttestedTurn {
        stop: "budget",
        first_ms: None,
        ..t(8)
    });
    p.push(AttestedTurn {
        doubt: true,
        first_ms: None,
        ..t(9)
    });
    let r = p.reports();
    let a = arms(&r, "c", Some(true));
    assert_eq!(a.len(), 1);
    assert_eq!((a[0].n, a[0].alpha, a[0].beta), (3, 2., 6.));
    assert_eq!(a[0].mean_latency_ms(), Some(30_000.));
    assert!(a[0].mean_cost_usd().is_none());
    assert!(arms(&r, "c", Some(false)).is_empty());
    assert_eq!(a, arms(&r, "c", Some(true)));
}

#[test]
fn ancien_format_lisible_sans_inventer_de_modalite() {
    let j = serde_json::json!({"provider":"p","model":"a","reussis":3,"rates":1,
        "premierMotSommeMs":500,"premierMotN":1,"utiles":1,"aCote":0});
    let b: PairReport = serde_json::from_value(j.clone()).unwrap();
    assert_eq!(serde_json::to_value(&b).unwrap(), j);
    let r = [b];
    for mode in [Some(true), Some(false), None] {
        let a = arms(&r, "x", mode);
        assert_eq!((a[0].alpha, a[0].beta, a[0].n), (7., 2., 4));
    }
}

#[test]
fn fenetres_independantes_et_changement_de_regime() {
    let mut p = Projection::default();
    for k in (1..=160).rev() {
        p.push(turn(k, "a", k <= 60, k <= 110));
    }
    p.push(AttestedTurn {
        provider: "autre",
        ..turn(161, "a", false, true)
    });
    let r = p.reports();
    let a = r.iter().find(|r| r.provider == "local").unwrap();
    assert_eq!(r.len(), 2);
    assert_eq!(a.global.rates, 50);
    assert_eq!(a.sans_image.as_ref().unwrap().rates, 50);
    assert_eq!(a.avec_image.as_ref().unwrap().reussis, 50);
}

#[derive(Default)]
struct Host {
    pending: RefCell<Option<(u128, bool, Pick)>>,
    log: RefCell<Vec<(u128, String, bool, bool)>>,
    reports: RefCell<Vec<PairReport>>,
}

#[async_trait(?Send)]
impl Learning for Host {
    async fn arms_for(&self, class: &str, images: bool) -> Vec<ArmStats> {
        arms(&self.reports.borrow(), class, Some(images))
    }
    async fn record(&self, d: &Decision) {
        *self.pending.borrow_mut() = d
            .used
            .clone()
            .map(|pick| (d.id, d.signature.needs_images, pick));
    }
    async fn settle(&self, k: u128, served: Option<&Pick>, stop: &Stop, _: Option<&str>) {
        let Some((id, images, pick)) = self.pending.take() else {
            return;
        };
        assert_eq!((id, Some(&pick)), (k, served));
        let mut log = self.log.borrow_mut();
        log.push((id, pick.model, images, matches!(stop, Stop::Done)));
        let mut p = Projection::default();
        for (k, m, i, ok) in log.iter().rev() {
            p.push(turn(*k, m, *i, *ok));
        }
        *self.reports.borrow_mut() = p.reports();
    }
}

fn router(host: Rc<dyn Learning>, seed: u128) -> TurnRouter {
    let pool = ["a", "b"].map(|m| {
        Candidate::new(
            "local",
            m,
            Capabilities {
                tools: true,
                images: true,
                reasoning: false,
                context_window: Some(100_000),
            },
        )
    });
    TurnRouter::new(
        RouterSpec::new(
            Rc::new(MemoryPool::new(pool.to_vec())),
            Rc::new(SequenceSeeds::from(seed)),
            "",
            "",
        )
        .auto()
        .learning(host),
    )
}

fn input(images: bool) -> TurnInput<'static> {
    TurnInput {
        text: "Analyse.",
        has_images: images,
        hints: Default::default(),
        honored: true,
    }
}

#[test]
fn la_boucle_complete_ameliore_les_choix_sur_des_graines_distinctes() {
    block_on(async {
        let host = Rc::new(Host::default());
        let r = router(host.clone(), 1);
        for i in 0..160 {
            let images = i % 2 == 1;
            let choice = r.route(input(images)).await;
            let d = choice.decision.unwrap();
            assert!(d.class_key().is_none());
            r.record(&d).await;
            let ok = choice.route.model() == Some(if images { "b" } else { "a" });
            let stop = if ok {
                Stop::Done
            } else {
                Stop::Failed("test".into())
            };
            r.settle(&stop, None, true).await;
        }
        assert_eq!(host.log.borrow().len(), 160);
        let global = Rc::new(MemoryLearning::new());
        global.set_arms(arms(
            &host.reports.borrow(),
            this_harness::cognition::CLASSE_INCONNUE,
            None,
        ));
        let mut hits = [0_usize; 3];
        for (n, learning) in [
            Rc::new(NoLearning) as Rc<dyn Learning>,
            global,
            host.clone(),
        ]
        .into_iter()
        .enumerate()
        {
            for i in 0..800 {
                let images = i % 2 == 1;
                let r = router(learning.clone(), 100_000 + i * 7919);
                let choice = r.route(input(images)).await;
                hits[n] +=
                    usize::from(choice.route.model() == Some(if images { "b" } else { "a" }));
            }
        }
        eprintln!("160 observations, 800 choix gelés, à froid, global, adaptatif = {hits:?}");
        assert!(hits[2] > hits[0].max(hits[1]) + 240 && hits[2] >= 720);
        assert_eq!(host.log.borrow().len(), 160);
    });
}

#[test]
fn repli_par_modalite_et_priorite_aux_contraintes() {
    block_on(async {
        let host = Rc::new(Host::default());
        let mut p = Projection::default();
        for k in 0..80 {
            let image = k % 2 == 1;
            let model = if k % 4 < 2 { "a" } else { "b" };
            p.push(turn(k, model, image, image == (model == "b")));
        }
        *host.reports.borrow_mut() = p.reports();
        let r = router(host.clone(), 50);
        let refus = [Pick::new("local", "autre")];
        for (images, model) in [(true, "b"), (false, "a")] {
            let f = r.after_unavailable(input(images), &refus).await.unwrap();
            assert_eq!(f.route.model(), Some(model));
        }
        let refus = [Pick::new("local", "b")];
        let f = r.after_limit(input(true), &refus, None).await.unwrap();
        assert_eq!(f.route.model(), Some("a"));
        let mut advisory = input(true);
        advisory.honored = false;
        let d = r.route(advisory).await.decision.unwrap();
        assert!(!d.applied && d.used.is_none());
        r.record(&d).await;
        r.settle(&Stop::Done, None, true).await;
        assert!(host.log.borrow().is_empty());
        r.set_by_hand("local", "a");
        let manuel = r.route(input(true)).await;
        assert_eq!(manuel.route.model(), Some("a"));
        assert!(manuel.decision.is_none());
    });
}
