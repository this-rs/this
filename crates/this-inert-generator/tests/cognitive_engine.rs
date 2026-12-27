//! TÉMOIN de l'entrée cognitive branchée sur le vrai générateur.
//!
//! Passe par `Harness::send` (boucle réelle). Le point d'entrée n'est pas mocké : c'est
//! `GeneratorEntry`, qui appelle `forecast` ou `Journal::run_guarded`.
//! Le transport compte les appels modèle ; le `Ledger` compte appels moteur et effets.
//! Un moteur débranché doit faire ÉCHOUER le témoin (test dédié ci-dessous).
#![cfg(feature = "harness")]

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    convert::Infallible,
    rc::Rc,
    time::Instant,
};

use async_trait::async_trait;
use futures::executor::block_on;
use serde_json::json;
use this_harness::{
    Cancel, Clock, ConversationIdentity, Declaration, Delta, Event, Failure, Finish, Harness,
    Limits, Reply, Request, Running, Sleep, Stop, ToolCall, ToolSpec, Toolbox, Transport,
    durable::{RecoveryKey, RecoveryStore},
    entry::REPONSE_SALUTATION,
    persistent_wake::{HostEvent, Replay, WakeLedger, WakeOwner, WakePermit},
    pre_action::{ExperienceScope, Journal, Refusal, Run},
};
use this_inert_generator::{
    Job, Spec,
    cognitive_entry::{Commande, GeneratorEntry, Ledger, PREFIXE_APPLIQUER, PREFIXE_PREVISION},
    generate,
    harness::PortSimulator,
};

// ---------------------------------------------------------------- store & horloge

#[derive(Default)]
struct Mem(RefCell<BTreeMap<String, (u64, Vec<u8>)>>);

fn k(key: &RecoveryKey) -> String {
    serde_json::to_string(key).unwrap()
}

#[async_trait(?Send)]
impl RecoveryStore for Mem {
    type Error = Infallible;
    async fn load(&self, key: &RecoveryKey) -> Result<Option<Vec<u8>>, Infallible> {
        Ok(self.0.borrow().get(&k(key)).map(|(_, b)| b.clone()))
    }
    async fn compare_and_swap(
        &self,
        key: &RecoveryKey,
        expected: Option<u64>,
        new: u64,
        rec: &[u8],
    ) -> Result<bool, Infallible> {
        let mut m = self.0.borrow_mut();
        if m.get(&k(key)).map(|(r, _)| *r) != expected {
            return Ok(false);
        }
        m.insert(k(key), (new, rec.to_vec()));
        Ok(true)
    }
}

struct FixedClock(Cell<f64>);

impl Clock for FixedClock {
    fn now_ms(&self) -> f64 {
        self.0.get()
    }
    fn now_mono_ms(&self) -> f64 {
        self.0.get()
    }
    fn sleep(&self, _ms: u64) -> Option<Sleep> {
        None
    }
}

// ---------------------------------------------------------------- transport & outils

/// Le modèle : compte ses appels ; s'il est sollicité, il répond un texte fixe.
struct Modele {
    appels: Cell<usize>,
}

#[async_trait(?Send)]
impl Transport for Modele {
    async fn stream(&self, _r: &Request, _c: &Cancel, _d: Delta) -> Result<Reply, Failure> {
        self.appels.set(self.appels.get() + 1);
        Ok(Reply {
            usage: None,
            served: None,
            text: "réponse du modèle".into(),
            calls: vec![],
            finish: Finish::Stop,
        })
    }
}

struct Aucun;

#[async_trait(?Send)]
impl Toolbox for Aucun {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![]
    }
    fn declarations(&self) -> Vec<Declaration> {
        vec![]
    }
    async fn call(&self, _c: &ToolCall) -> this_harness::Outcome {
        this_harness::Outcome::refused("aucun outil", "aucun_outil")
    }
}

// ---------------------------------------------------------------- portée & permis

fn identite() -> ConversationIdentity {
    ConversationIdentity {
        entity: "local-agent".into(),
        scope: "inert-workspace".into(),
        conversation: "scene-room".into(),
        session: "fixture".into(),
    }
}

fn portee() -> ExperienceScope {
    ExperienceScope::from_authenticated_host(&identite(), "virtual-port-fixture", "scene-witness")
        .unwrap()
}

fn portee_autre() -> ExperienceScope {
    let mut autre = identite();
    autre.conversation = "autre-conversation".into();
    ExperienceScope::from_authenticated_host(&autre, "virtual-port-fixture", "scene-witness")
        .unwrap()
}

fn cle_reveil() -> RecoveryKey {
    RecoveryKey {
        principal: "local-agent".into(),
        scope: "inert-workspace".into(),
        conversation: "wake:scene-room".into(),
    }
}

fn permis(store: &Mem, clock: &FixedClock) -> WakePermit {
    block_on(async {
        let mut owner = WakeOwner::open(store, cle_reveil(), clock).await.unwrap();
        let grant = owner.enable(30_000, 4).await.unwrap();
        let mut ledger = WakeLedger::open(store, cle_reveil(), clock).await.unwrap();
        let wake = HostEvent {
            source: "fixture-host".into(),
            kind: "cognitive-engine".into(),
            id: "cognitive-1".into(),
            payload: serde_json::Value::Null,
        }
        .normalize()
        .unwrap();
        let dedup = wake.dedup().to_owned();
        ledger.accept(&grant, wake).await.unwrap();
        let replay = Replay::from_declarations(&[Declaration::writes("apply_inert")]);
        ledger.dispatch(&dedup, "run-1", replay).await.unwrap()
    })
}

// ---------------------------------------------------------------- montage & témoin

fn spec() -> Spec {
    let job = |id: &str, d: u8, r| Job {
        id: id.into(),
        port: "port".into(),
        arrival: 0,
        duration: d,
        reward: r,
    };
    Spec {
        revision: 4,
        capacities: [("port".into(), 1)].into(),
        jobs: vec![job("synthetique-a", 2, 4), job("synthetique-b", 3, 9)],
        horizon: 6,
    }
}

type Log = Rc<RefCell<Vec<Event>>>;

struct Rapport {
    stop: Option<Stop>,
    spoke: Vec<String>,
    appels_moteur: u32,
    effets: u32,
    appels_modele: usize,
}

/// Témoin du salut : exactement un appel moteur, zéro effet, zéro modèle, réponse normale.
fn temoin_salut(r: &Rapport) -> Result<(), String> {
    if r.appels_moteur != 1 {
        return Err(format!(
            "moteur : {} appel(s) pour un salut, attendu 1",
            r.appels_moteur
        ));
    }
    if r.effets != 0 {
        return Err(format!("effets : {} pour un salut, attendu 0", r.effets));
    }
    if r.appels_modele != 0 {
        return Err(format!("modèle : {} appel(s), attendu 0", r.appels_modele));
    }
    if r.stop != Some(Stop::Done) {
        return Err(format!("arrêt : {:?}, attendu Done", r.stop));
    }
    if r.spoke != [REPONSE_SALUTATION.to_string()] {
        return Err(format!("réponse : {:?}", r.spoke));
    }
    Ok(())
}

fn envoyer(entree: Option<GeneratorEntry<Mem>>, ledger: &Ledger, question: &str) -> Rapport {
    let modele = Rc::new(Modele {
        appels: Cell::new(0),
    });
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let vu = log.clone();
    let mut h = Harness::new(
        "tu es l'atelier",
        Limits::default(),
        modele.clone(),
        Rc::new(Aucun),
        move |e| vu.borrow_mut().push(e),
    )
    .with_clock(Rc::new(FixedClock(Cell::new(1_000.0))));
    if let Some(entree) = entree {
        h = h.with_turn_entry(Rc::new(entree));
    }
    let running = block_on(h.send(question));
    let stop = match running {
        Running::Ran(s) => Some(s),
        _ => None,
    };
    let spoke = log
        .borrow()
        .iter()
        .filter_map(|e| match e {
            Event::Spoke { text } => Some(text.clone()),
            _ => None,
        })
        .collect();
    Rapport {
        stop,
        spoke,
        appels_moteur: ledger.appels(),
        effets: ledger.effets(),
        appels_modele: modele.appels.get(),
    }
}

fn entree_avec(
    store: Rc<Mem>,
    scope: ExperienceScope,
    permit: Option<WakePermit>,
    clock: Rc<FixedClock>,
    ledger: Rc<Ledger>,
) -> GeneratorEntry<Mem> {
    GeneratorEntry::new(store, scope, permit, clock, ledger)
}

// ---------------------------------------------------------------- tests

#[test]
fn salut_appelle_le_moteur_exactement_une_fois_sans_effet_ni_modele() {
    let store = Rc::new(Mem::default());
    let clock = Rc::new(FixedClock(Cell::new(1_000.0)));
    let ledger = Rc::new(Ledger::default());
    let entree = entree_avec(store, portee(), None, clock, ledger.clone());

    let r = envoyer(Some(entree), &ledger, "salut");

    temoin_salut(&r).expect("le témoin du salut doit passer quand le moteur est branché");
}

#[test]
fn moteur_debranche_fait_echouer_le_temoin() {
    // Même harnais, sans entrée : le témoin DOIT échouer. Sinon il ne prouve rien.
    let ledger = Ledger::default();
    let r = envoyer(None, &ledger, "salut");

    let erreur = temoin_salut(&r).expect_err("un moteur débranché ne doit pas passer le témoin");
    assert!(erreur.contains("0 appel"), "{erreur}");
}

#[test]
fn prevision_structuree_passe_par_le_generateur_sans_effet() {
    let store = Rc::new(Mem::default());
    let clock = Rc::new(FixedClock(Cell::new(1_000.0)));
    let ledger = Rc::new(Ledger::default());
    let entree = entree_avec(store, portee(), None, clock, ledger.clone());
    let s = spec();
    let question = format!("{PREFIXE_PREVISION}{}", serde_json::to_string(&s).unwrap());

    let r = envoyer(Some(entree), &ledger, &question);

    assert_eq!(r.stop, Some(Stop::Done));
    assert_eq!(r.appels_moteur, 1, "une entrée moteur pour la prévision");
    assert_eq!(r.effets, 0, "une prévision n'applique rien");
    assert_eq!(r.appels_modele, 0);
    // La prévision vient du générateur réel : même action que `generate` seul.
    let plan = generate(&s).expect("le générateur accepte la spec");
    let choisi = &plan.alternatives[plan.selected.unwrap()];
    let action =
        this_inert_generator::harness::digest(&serde_json::to_vec(&choisi.actions).unwrap());
    assert_eq!(
        r.spoke,
        [format!(
            "Prévision (aucun effet) : action {action}, utilité {}, {} tick(s).",
            choisi.prediction.score, choisi.prediction.makespan
        )]
    );
}

#[test]
fn appliquer_sans_permis_est_refuse_avant_le_moteur() {
    let store = Rc::new(Mem::default());
    let clock = Rc::new(FixedClock(Cell::new(1_000.0)));
    let ledger = Rc::new(Ledger::default());
    let entree = entree_avec(store, portee(), None, clock, ledger.clone());
    let question = format!(
        "{PREFIXE_APPLIQUER}{}",
        serde_json::to_string(&spec()).unwrap()
    );

    let r = envoyer(Some(entree), &ledger, &question);

    assert!(matches!(r.stop, Some(Stop::Refused(_))), "{:?}", r.stop);
    assert_eq!(r.appels_moteur, 0, "refus avant toute entrée moteur");
    assert_eq!(r.effets, 0);
    assert_eq!(r.appels_modele, 0);
}

#[test]
fn appliquer_avec_permis_distingue_appel_et_effet() {
    let store = Rc::new(Mem::default());
    let clock = Rc::new(FixedClock(Cell::new(1_000.0)));
    let permit = permis(&store, &clock);
    let ledger = Rc::new(Ledger::default());
    let entree = entree_avec(store, portee(), Some(permit), clock, ledger.clone());
    let question = format!(
        "{PREFIXE_APPLIQUER}{}",
        serde_json::to_string(&spec()).unwrap()
    );

    let r = envoyer(Some(entree), &ledger, &question);

    assert_eq!(r.stop, Some(Stop::Done), "{:?}", r.stop);
    assert_eq!(r.appels_moteur, 1, "une entrée moteur");
    assert_eq!(r.effets, 1, "une action inerte appliquée une fois");
    assert_eq!(r.appels_modele, 0);
}

#[test]
fn revision_epuisee_refusee_avant_reservation_du_journal() {
    let store = Mem::default();
    let scope = portee();
    let journal = Journal::from_host(&store, &scope);
    let mut s = spec();
    s.revision = u64::MAX;
    let mut sim = PortSimulator::new(s.revision);
    let wake = "a".repeat(64);
    let result = block_on(journal.run(&wake, &mut sim, &s)).unwrap();
    assert_eq!(result, Run::Rejected(Refusal::InvalidScenario));
    assert_eq!(sim.applied(), 0);
    assert_eq!(block_on(journal.recalled(&wake)).unwrap(), None);
}

fn essai_avec_permis() -> (Harness, Rc<Ledger>, Rc<Modele>, String) {
    let store = Rc::new(Mem::default());
    let clock = Rc::new(FixedClock(Cell::new(1_000.0)));
    let permit = permis(&store, &clock);
    let ledger = Rc::new(Ledger::default());
    let entree = entree_avec(store, portee(), Some(permit), clock.clone(), ledger.clone());
    let modele = Rc::new(Modele {
        appels: Cell::new(0),
    });
    let h = Harness::new(
        "tu es l'atelier",
        Limits::default(),
        modele.clone(),
        Rc::new(Aucun),
        |_| {},
    )
    .with_clock(clock)
    .with_turn_entry(Rc::new(entree));
    let question = format!(
        "{PREFIXE_APPLIQUER}{}",
        serde_json::to_string(&spec()).unwrap()
    );
    (h, ledger, modele, question)
}

#[test]
fn une_image_passe_au_modele_sans_appliquer_ni_reserver_le_reveil() {
    use this_harness::{ImagePart, ImageSource};
    let (h, ledger, modele, question) = essai_avec_permis();
    let image = ImagePart::new("image/png", ImageSource::Ref("fixture-image".into()));
    assert_eq!(
        block_on(h.send_with_images(&question, vec![image])),
        Running::Ran(Stop::Done)
    );
    assert_eq!(modele.appels.get(), 1);
    assert_eq!((ledger.appels(), ledger.effets()), (0, 0));
    assert_eq!(block_on(h.send(question)), Running::Ran(Stop::Done));
    assert_eq!((ledger.appels(), ledger.effets()), (1, 1));
    assert_eq!(modele.appels.get(), 1);
}

#[test]
fn permis_d_une_autre_conversation_est_refuse_avant_le_moteur() {
    let store = Rc::new(Mem::default());
    let clock = Rc::new(FixedClock(Cell::new(1_000.0)));
    let permit = permis(&store, &clock);
    let ledger = Rc::new(Ledger::default());
    // Le permis appartient à « scene-room » ; la portée de l'entrée est une autre conversation.
    let entree = entree_avec(store, portee_autre(), Some(permit), clock, ledger.clone());
    let question = format!(
        "{PREFIXE_APPLIQUER}{}",
        serde_json::to_string(&spec()).unwrap()
    );

    let r = envoyer(Some(entree), &ledger, &question);

    assert!(matches!(r.stop, Some(Stop::Refused(_))), "{:?}", r.stop);
    assert_eq!(r.appels_moteur, 0);
    assert_eq!(r.effets, 0);
}

#[test]
fn reconnaissance_hote_mappe_une_formulation_connue_sans_pseudo_commande() {
    // La personne écrit une phrase naturelle ; l'HÔTE la reconnaît et type la commande.
    // Le texte ne contient ni JSON ni préfixe, et le modèle n'est pas sollicité.
    let store = Rc::new(Mem::default());
    let clock = Rc::new(FixedClock(Cell::new(1_000.0)));
    let ledger = Rc::new(Ledger::default());
    let reconnaitre: this_inert_generator::cognitive_entry::Reconnaissance = Rc::new(|q: &str| {
        // Normalisation de l'hôte : casse et ponctuation finale, puis correspondance exacte.
        let n = q.trim().trim_end_matches('.').to_lowercase();
        match n.as_str() {
            "prévois le port de démonstration" => Some(Commande::Prevoir(spec())),
            _ => None,
        }
    });
    let entree =
        entree_avec(store, portee(), None, clock, ledger.clone()).avec_reconnaissance(reconnaitre);

    let r = envoyer(Some(entree), &ledger, "Prévois le port de démonstration.");

    assert_eq!(r.stop, Some(Stop::Done), "{:?}", r.stop);
    assert_eq!(r.appels_moteur, 1);
    assert_eq!(r.effets, 0);
    assert_eq!(r.appels_modele, 0);
}

#[test]
fn phrase_inconnue_suit_le_tour_normal_sans_appel_moteur() {
    let store = Rc::new(Mem::default());
    let clock = Rc::new(FixedClock(Cell::new(1_000.0)));
    let ledger = Rc::new(Ledger::default());
    let reconnaitre: this_inert_generator::cognitive_entry::Reconnaissance = Rc::new(|_| None);
    let entree =
        entree_avec(store, portee(), None, clock, ledger.clone()).avec_reconnaissance(reconnaitre);

    let r = envoyer(Some(entree), &ledger, "raconte-moi une histoire");

    assert_eq!(
        r.appels_moteur, 0,
        "pas d'entrée moteur hors reconnaissance"
    );
    assert_eq!(r.effets, 0);
    assert_eq!(
        r.appels_modele, 1,
        "le tour normal, sans outil de substitution"
    );
}

#[test]
fn le_temoin_salut_coute_peu_par_message() {
    // Mesure, pas un seuil : une moyenne sur le chemin léger du salut (entrée + harnais).
    let store = Rc::new(Mem::default());
    let clock = Rc::new(FixedClock(Cell::new(1_000.0)));
    let ledger = Rc::new(Ledger::default());
    let debut = Instant::now();
    const N: u32 = 2_000;
    for _ in 0..N {
        let entree = entree_avec(store.clone(), portee(), None, clock.clone(), ledger.clone());
        let _ = envoyer(Some(entree), &ledger, "salut");
    }
    let par_message = debut.elapsed() / N;
    println!("MESURE salut (entrée + Harness::send, N={N}) : {par_message:?} par message");
    assert_eq!(ledger.appels(), N, "une entrée moteur par message");
    let _ = json!({});
}

mod annulation {
    use super::*;
    use futures::FutureExt;
    use this_harness::pre_action::Error;
    use this_inert_generator::harness::PortTrialTool;

    // Suspendre soit l'accusé de réception de la réservation déjà écrite,
    // soit la confirmation de l'effet avant son écriture. Les deux laissent Armed.
    struct Suspendu {
        mem: Mem,
        apres_effet: bool,
    }

    #[async_trait(?Send)]
    impl RecoveryStore for Suspendu {
        type Error = Infallible;

        async fn load(&self, key: &RecoveryKey) -> Result<Option<Vec<u8>>, Infallible> {
            self.mem.load(key).await
        }

        async fn compare_and_swap(
            &self,
            key: &RecoveryKey,
            expected: Option<u64>,
            new: u64,
            rec: &[u8],
        ) -> Result<bool, Infallible> {
            if new == 2 && self.apres_effet {
                std::future::pending::<()>().await;
            }
            let written = self.mem.compare_and_swap(key, expected, new, rec).await?;
            if new == 1 && !self.apres_effet {
                std::future::pending::<()>().await;
            }
            Ok(written)
        }
    }

    fn verifier_reservation(store: &Mem, wake: &str) {
        let scope = portee();
        let journal = Journal::from_host(store, &scope);
        assert!(matches!(
            block_on(journal.recalled(wake)),
            Err(Error::EffectUnknown)
        ));
        let mut sim = PortSimulator::new(spec().revision);
        assert!(matches!(
            block_on(journal.run(wake, &mut sim, &spec())),
            Err(Error::AlreadyAttempted)
        ));
        assert_eq!(sim.applied(), 0);
    }

    #[test]
    fn outil_compte_seulement_les_effets_avant_annulation() {
        for apres_effet in [false, true] {
            let store = Rc::new(Suspendu {
                mem: Mem::default(),
                apres_effet,
            });
            let clock = Rc::new(FixedClock(Cell::new(1_000.0)));
            let permit = permis(&store.mem, &clock);
            let wake = permit.dedup().to_owned();
            let outil =
                PortTrialTool::from_host(store.clone(), portee(), permit, clock, spec()).unwrap();
            let call = ToolCall {
                id: "essai".into(),
                name: "run_inert_trial".into(),
                arguments: json!({}),
            };
            let mut appel = outil.call(&call);
            assert!(appel.as_mut().now_or_never().is_none());
            assert_eq!(outil.applied(), usize::from(apres_effet));
            drop(appel);
            assert_eq!(outil.applied(), usize::from(apres_effet));
            assert!(outil.take_result().is_none());
            verifier_reservation(&store.mem, &wake);
            assert!(block_on(outil.call(&call)).refused.is_some());
            assert_eq!(outil.applied(), usize::from(apres_effet));
        }
    }
}

#[test]
fn appliquer_compact_preserve_les_octets_du_journal_classique() {
    let store = Rc::new(Mem::default());
    let clock = Rc::new(FixedClock(Cell::new(1_000.0)));
    let permit = permis(&store, &clock);
    let wake = permit.dedup().to_owned();
    let scope = portee();

    // Même réservation possible dans deux magasins indépendants, pour le même réveil.
    let reference = Mem(RefCell::new(store.0.borrow().clone()));
    let mut scenario = spec();
    scenario.jobs.reverse();
    let mut sim = PortSimulator::new(scenario.revision);
    let classique = Journal::from_host(&reference, &scope);
    let Run::Lived(attendu) = block_on(classique.run(&wake, &mut sim, &scenario)).unwrap() else {
        panic!("le scénario doit être admis");
    };
    assert!(attendu.eligible_evidence());

    let ledger = Rc::new(Ledger::default());
    let entree = entree_avec(store.clone(), portee(), Some(permit), clock, ledger.clone());
    let question = format!(
        "{PREFIXE_APPLIQUER}{}",
        serde_json::to_string(&scenario).unwrap()
    );
    let resultat = envoyer(Some(entree), &ledger, &question);
    assert_eq!(resultat.stop, Some(Stop::Done));
    assert_eq!(resultat.effets, 1);
    assert_eq!(*store.0.borrow(), *reference.0.borrow());
    let relu = Journal::from_host(store.as_ref(), &scope);
    assert_eq!(block_on(relu.recalled(&wake)).unwrap(), Some(attendu));
}

#[test]
fn une_notice_salut_n_entre_jamais_dans_le_moteur() {
    let store = Rc::new(Mem::default());
    let clock = Rc::new(FixedClock(Cell::new(1_000.0)));
    let ledger = Rc::new(Ledger::default());
    let entree = entree_avec(store, portee(), None, clock.clone(), ledger.clone());
    let modele = Rc::new(Modele {
        appels: Cell::new(0),
    });
    let h = Harness::new(
        "tu es l'atelier",
        Limits::default(),
        modele.clone(),
        Rc::new(Aucun),
        |_e| {},
    )
    .with_clock(clock)
    .with_turn_entry(Rc::new(entree));

    assert!(h.handle().expect_notice("t-1"));
    let _ = block_on(h.notify(this_harness::Notice::new("t-1", "shell", "salut")));

    assert_eq!(ledger.appels(), 0, "une notice n'est pas une demande");
    assert_eq!(ledger.effets(), 0);
    assert_eq!(modele.appels.get(), 1, "la notice va au modèle");
}

#[test]
fn un_rejeu_refuse_n_efface_pas_l_effet_deja_compte() {
    let store = Rc::new(Mem::default());
    let clock = Rc::new(FixedClock(Cell::new(1_000.0)));
    let permit = permis(&store, &clock);
    let ledger = Rc::new(Ledger::default());
    let entree = entree_avec(store, portee(), Some(permit), clock.clone(), ledger.clone());
    let modele = Rc::new(Modele {
        appels: Cell::new(0),
    });
    let h = Harness::new(
        "tu es l'atelier",
        Limits::default(),
        modele,
        Rc::new(Aucun),
        |_e| {},
    )
    .with_clock(clock)
    .with_turn_entry(Rc::new(entree));
    let question = format!(
        "{PREFIXE_APPLIQUER}{}",
        serde_json::to_string(&spec()).unwrap()
    );

    let _ = block_on(h.send(question.as_str()));
    assert_eq!((ledger.appels(), ledger.effets()), (1, 1));

    // Le journal refuse la même action sous le même réveil : aucun nouvel effet, et le
    // premier reste compté.
    let rejeu = block_on(h.send(question.as_str()));
    assert!(matches!(rejeu, Running::Ran(Stop::Refused(_))));
    assert_eq!((ledger.appels(), ledger.effets()), (2, 1));
}
