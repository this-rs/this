//! Admission par ressources partagées entre conversations, par machine.
//!
//! Aucune vraie compilation : les « compilations » et « tests » sont des charges
//! FACTICES dont le coût et la durée sont bornés par des mesures injectées, et dont le
//! temps passe sur une horloge tenue à la main. Le lanceur factice ne lance rien : il
//! compte les lancements que l'hôte a autorisés.

use std::cell::Cell;
use std::sync::{Arc, Barrier};
use this_harness::Clock;

use this_harness::Sleep;
use this_harness::resource_admission::{
    self, Admission, Basis, Declared, DeferReason, Dimension, Lease, LeaseError, LocalAdmission,
    MachinePolicy, Measured, Observation, Preview, ProcessProbe, ProcessState, Proposal, Refusal,
    Resources, Workload,
};

const MAC: &str = "mac";
const LINUX: &str = "linux";

// ---------------------------------------------------------------- horloge, sonde, lanceur

struct Horloge(Cell<f64>);

impl Horloge {
    fn a(ms: f64) -> Self {
        Self(Cell::new(ms))
    }
}

impl Clock for Horloge {
    fn now_ms(&self) -> f64 {
        self.0.get()
    }
    fn sleep(&self, _: u64) -> Option<Sleep> {
        None
    }
}

struct Sonde(ProcessState);

impl ProcessProbe for Sonde {
    fn state(&self, _: resource_admission::LeaseId, _: &str) -> ProcessState {
        self.0
    }
}

/// Le lanceur factice de l'hôte : ne lance qu'un bail que l'admission tient pour valide.
#[derive(Default)]
struct Lanceur {
    lances: Cell<u32>,
}

impl Lanceur {
    fn lancer(&self, adm: &LocalAdmission, bail: &Lease, h: &Horloge) -> Result<(), LeaseError> {
        adm.claim_launch(bail, h)?;
        self.lances.set(self.lances.get() + 1);
        Ok(())
    }
}

// ---------------------------------------------------------------- mise en scène

fn politique() -> MachinePolicy {
    MachinePolicy {
        capacity: Resources::new(8_000, 16_384, 100_000),
        margin: Resources::new(1_000, 2_048, 10_000),
        max_observation_age_ms: 5_000,
        lease_ttl_ms: 120_000,
        bypass_max_ms: 10_000,
        max_bypasses: 3,
        wait_ttl_ms: 600_000,
    }
}

fn libre() -> Resources {
    Resources::new(8_000, 16_384, 100_000)
}

/// Un registre avec deux machines, l'historique des compilations et des tests, et une
/// observation fraîche à t = 0.
fn registre() -> LocalAdmission {
    let adm = LocalAdmission::new()
        .with_machine(MAC, politique())
        .with_machine(LINUX, politique());
    // Trois compilations mesurées : pic (4000, 5000, 20000), 60 à 80 s.
    for duree in [60_000, 70_000, 80_000] {
        assert!(adm.record_measured(
            "compile",
            Measured {
                peak: Resources::new(4_000, 5_000, 20_000),
                duration_ms: duree,
            }
        ));
    }
    // Trois tests unitaires : petits et courts.
    for _ in 0..3 {
        adm.record_measured(
            "unit-test",
            Measured {
                peak: Resources::new(500, 300, 100),
                duration_ms: 2_000,
            },
        );
    }
    // Trois lints : petits mais longs (20 s).
    for _ in 0..3 {
        adm.record_measured(
            "lint",
            Measured {
                peak: Resources::new(300, 200, 50),
                duration_ms: 20_000,
            },
        );
    }
    observer(&adm, 0.0);
    adm
}

fn observer(adm: &LocalAdmission, t: f64) {
    for machine in [MAC, LINUX] {
        assert!(adm.observe(
            machine,
            Observation {
                free: libre(),
                at_mono_ms: t,
            }
        ));
    }
}

fn charge(conversation: &str, workload: &str, kind: &str, exclusive: &[&str]) -> Workload {
    Workload {
        conversation: conversation.into(),
        workload: workload.into(),
        machine: MAC.into(),
        kind: kind.into(),
        exclusive: exclusive.iter().map(|s| s.to_string()).collect(),
        declared: None,
    }
}

fn compile(conversation: &str) -> Workload {
    charge(
        conversation,
        &format!("compile-{conversation}"),
        "compile",
        &[],
    )
}

fn admis(a: Admission) -> Lease {
    match a {
        Admission::Admitted(lease) => lease,
        other => panic!("admission attendue, reçu {other:?}"),
    }
}

fn differe(a: Admission) -> resource_admission::Deferral {
    match a {
        Admission::Deferred(d) => d,
        other => panic!("attente attendue, reçu {other:?}"),
    }
}

fn refuse(a: Admission) -> Refusal {
    match a {
        Admission::Refused(r) => r,
        other => panic!("refus attendu, reçu {other:?}"),
    }
}

// ---------------------------------------------------------------- le scénario A/B

/// Deux conversations, deux fils, la même seconde : exactement une compilation passe.
/// Répété pour donner sa chance à la course.
#[test]
fn deux_conversations_simultanees_une_seule_compilation_admise() {
    for _ in 0..200 {
        let adm = registre();
        let depart = Arc::new(Barrier::new(2));
        let fils: Vec<_> = ["A", "B"]
            .into_iter()
            .map(|conv| {
                let adm = adm.clone();
                let depart = depart.clone();
                std::thread::spawn(move || {
                    let h = Horloge::a(1_000.0);
                    depart.wait();
                    match adm.admit(&compile(conv), &h) {
                        Admission::Admitted(lease) => Ok(lease.id()),
                        Admission::Deferred(d) => Err(d),
                        Admission::Refused(r) => panic!("refus inattendu : {r:?}"),
                    }
                })
            })
            .collect();
        let resultats: Vec<_> = fils.into_iter().map(|f| f.join().unwrap()).collect();
        let gagnants: Vec<_> = resultats.iter().filter_map(|r| r.as_ref().ok()).collect();
        let attentes: Vec<_> = resultats.iter().filter_map(|r| r.as_ref().err()).collect();
        assert_eq!(
            gagnants.len(),
            1,
            "jamais deux compilations sur la même place"
        );
        assert_eq!(attentes.len(), 1);
        let attente = attentes[0];
        assert_eq!(
            attente.reason,
            DeferReason::Insufficient {
                short: vec![Dimension::Cpu],
                uncertain: false
            }
        );
        assert_eq!(attente.waiting_on, vec![*gagnants[0]]);
        assert_eq!(attente.position, 0, "le perdant prend la tête de la file");
        assert_eq!(
            adm.report(MAC).unwrap().reserved,
            Resources::new(5_000, 6_250, 25_000),
            "une seule réservation dans le registre"
        );
    }
}

/// Le scénario complet, sur un fil : A compile, B attend, un petit test indépendant
/// passe devant parce que c'est sûr, un bail expiré ne libère pas tant que le
/// processus vit, la libération confirmée rend la place et B reprend.
#[test]
fn scenario_attente_petit_test_sur_expiration_puis_reprise() {
    let adm = registre();
    let lanceur = Lanceur::default();
    let h = Horloge::a(1_000.0);

    let a = admis(adm.admit(&compile("A"), &h));
    assert_eq!(
        a.estimate().basis,
        Basis::History {
            samples: 3,
            uncertain: false
        }
    );
    lanceur.lancer(&adm, &a, &h).unwrap();

    let b = differe(adm.admit(&compile("B"), &h));
    assert!(matches!(b.reason, DeferReason::Insufficient { .. }));

    // Petit test indépendant (conversation B aussi) : court, sans ressource exclusive
    // commune, il tient à côté de A — il passe devant l'attente.
    let t = admis(adm.admit(&charge("B", "test-b", "unit-test", &[]), &h));
    lanceur.lancer(&adm, &t, &h).unwrap();
    adm.release_confirmed(
        t,
        Some(Measured {
            peak: Resources::new(450, 280, 90),
            duration_ms: 1_800,
        }),
    )
    .unwrap();

    // Le bail de A expire ; le processus tourne encore → rien n'est libéré.
    let h = Horloge::a(130_000.0);
    observer(&adm, 130_000.0);
    assert_eq!(
        adm.verify(&a, &h),
        Err(LeaseError::Expired),
        "on ne lance plus sur un bail expiré"
    );
    let recolte = adm.reap(&Sonde(ProcessState::Running), &h);
    assert!(recolte.freed.is_empty());
    assert_eq!(recolte.kept, vec![(a.id(), ProcessState::Running)]);
    assert!(adm.report(MAC).unwrap().leases[0].overdue);
    assert!(matches!(
        differe(adm.admit(&compile("B"), &h)).reason,
        DeferReason::Insufficient { .. }
    ));

    // État inconnu : pas davantage.
    let recolte = adm.reap(&Sonde(ProcessState::Unknown), &h);
    assert_eq!(recolte.kept, vec![(a.id(), ProcessState::Unknown)]);
    differe(adm.admit(&compile("B"), &h));

    // Libération confirmée par l'hôte, avec la mesure réelle : B reprend.
    let libere = adm
        .release_confirmed(
            a,
            Some(Measured {
                peak: Resources::new(4_200, 5_100, 21_000),
                duration_ms: 125_000,
            }),
        )
        .unwrap();
    assert!(libere.measured_recorded);
    assert_eq!(libere.freed, Resources::new(5_000, 6_250, 25_000));

    let b = admis(adm.admit(&compile("B"), &h));
    lanceur.lancer(&adm, &b, &h).unwrap();
    // L'estimation intègre la nouvelle mesure, et reste une estimation nommée.
    assert_eq!(
        b.estimate().basis,
        Basis::History {
            samples: 4,
            uncertain: false
        }
    );
    assert_eq!(b.estimate().resources, Resources::new(5_250, 6_375, 26_250));
    assert_eq!(lanceur.lances.get(), 3);
    assert!(adm.report(MAC).unwrap().waiting.is_empty());
}

#[test]
fn un_bail_expire_dont_le_processus_est_constate_termine_est_recupere() {
    let adm = registre();
    let a = admis(adm.admit(&compile("A"), &Horloge::a(0.0)));
    let h = Horloge::a(121_000.0);
    let recolte = adm.reap(&Sonde(ProcessState::Exited), &h);
    assert_eq!(recolte.freed, vec![a.id()]);
    assert_eq!(
        adm.verify(&a, &h),
        Err(LeaseError::Unknown),
        "un bail récupéré ne lance plus"
    );
    assert_eq!(adm.release_confirmed(a, None), Err(LeaseError::Unknown));
}

#[test]
fn un_bail_non_expire_n_est_jamais_recupere_meme_processus_termine() {
    let adm = registre();
    let a = admis(adm.admit(&compile("A"), &Horloge::a(0.0)));
    let recolte = adm.reap(&Sonde(ProcessState::Exited), &Horloge::a(1_000.0));
    assert!(recolte.freed.is_empty() && recolte.kept.is_empty());
    assert!(adm.verify(&a, &Horloge::a(1_000.0)).is_ok());
}

#[test]
fn un_bail_renouvele_reprend_et_peut_relancer() {
    let adm = registre();
    let a = admis(adm.admit(&compile("A"), &Horloge::a(0.0)));
    let h = Horloge::a(125_000.0);
    adm.reap(&Sonde(ProcessState::Running), &h);
    adm.renew(&a, &h).unwrap();
    assert!(adm.verify(&a, &h).is_ok());
    assert!(!adm.report(MAC).unwrap().leases[0].overdue);
}

// ---------------------------------------------------------------- dépasser une attente : seulement si sûr

#[test]
fn un_petit_test_qui_veut_la_ressource_exclusive_d_une_attente_ne_passe_pas() {
    let adm = registre();
    let h = Horloge::a(1_000.0);
    admis(adm.admit(&charge("A", "compile-A", "compile", &["target:/a"]), &h));
    differe(adm.admit(&charge("B", "compile-B", "compile", &["target:/b"]), &h));
    let d = differe(adm.admit(&charge("B", "test-b", "unit-test", &["target:/b"]), &h));
    assert_eq!(
        d.reason,
        DeferReason::BehindWaiter {
            workload: "compile-B".into()
        }
    );
    assert_eq!(d.position, 1);
}

#[test]
fn une_ressource_exclusive_tenue_fait_attendre() {
    let adm = registre();
    let h = Horloge::a(1_000.0);
    let a = admis(adm.admit(&charge("A", "test-a", "unit-test", &["target:/w"]), &h));
    let d = differe(adm.admit(&charge("B", "test-b", "unit-test", &["target:/w"]), &h));
    assert_eq!(
        d.reason,
        DeferReason::ExclusiveHeld {
            resource: "target:/w".into(),
            by: a.id()
        }
    );
}

#[test]
fn une_tache_longue_ne_passe_pas_devant_une_attente() {
    let adm = registre();
    let h = Horloge::a(1_000.0);
    admis(adm.admit(&compile("A"), &h));
    differe(adm.admit(&compile("B"), &h));
    let d = differe(adm.admit(&charge("C", "lint-c", "lint", &[]), &h));
    assert!(
        matches!(d.reason, DeferReason::BehindWaiter { .. }),
        "{d:?}"
    );
}

#[test]
fn une_attente_ne_peut_etre_depassee_qu_un_nombre_borne_de_fois() {
    let adm = registre();
    let h = Horloge::a(1_000.0);
    admis(adm.admit(&compile("A"), &h));
    differe(adm.admit(&compile("B"), &h));
    for i in 0..3 {
        let t = admis(adm.admit(&charge("C", &format!("test-{i}"), "unit-test", &[]), &h));
        adm.release_confirmed(t, None).unwrap();
    }
    let d = differe(adm.admit(&charge("C", "test-3", "unit-test", &[]), &h));
    assert!(
        matches!(d.reason, DeferReason::BehindWaiter { .. }),
        "famine bornée"
    );
}

#[test]
fn une_attente_abandonnee_est_oubliee_apres_son_delai() {
    let adm = registre();
    let h = Horloge::a(1_000.0);
    admis(adm.admit(&compile("A"), &h));
    differe(adm.admit(&compile("B"), &h));
    let h = Horloge::a(700_000.0);
    observer(&adm, 700_000.0);
    admis(adm.admit(&charge("C", "lint-c", "lint", &[]), &h));
    assert!(adm.report(MAC).unwrap().waiting.is_empty());
}

// ---------------------------------------------------------------- observations et marges

#[test]
fn sans_observation_ou_avec_une_observation_perimee_rien_n_est_admis() {
    let adm = LocalAdmission::new().with_machine(MAC, politique());
    adm.record_measured(
        "unit-test",
        Measured {
            peak: Resources::new(100, 100, 100),
            duration_ms: 1_000,
        },
    );
    let w = charge("A", "t", "unit-test", &[]);
    assert_eq!(
        differe(adm.admit(&w, &Horloge::a(0.0))).reason,
        DeferReason::NoObservation
    );
    adm.observe(
        MAC,
        Observation {
            free: libre(),
            at_mono_ms: 0.0,
        },
    );
    assert_eq!(
        differe(adm.admit(&w, &Horloge::a(6_000.0))).reason,
        DeferReason::StaleObservation { age_ms: 6_000 }
    );
}

#[test]
fn le_libre_observe_borne_meme_si_la_capacite_reservee_le_permettrait() {
    let adm = registre();
    // Un processus hors registre occupe la machine : il ne reste que 4 cœurs.
    adm.observe(
        MAC,
        Observation {
            free: Resources::new(4_000, 16_384, 100_000),
            at_mono_ms: 10.0,
        },
    );
    let d = differe(adm.admit(&compile("A"), &Horloge::a(20.0)));
    assert_eq!(
        d.reason,
        DeferReason::Insufficient {
            short: vec![Dimension::Cpu],
            uncertain: false
        }
    );
}

#[test]
fn une_observation_plus_ancienne_que_la_precedente_est_ignoree() {
    let adm = registre();
    assert!(!adm.observe(
        MAC,
        Observation {
            free: Resources::new(0, 0, 0),
            at_mono_ms: -1.0,
        }
    ));
    admis(adm.admit(&compile("A"), &Horloge::a(10.0)));
}

#[test]
fn les_machines_ne_partagent_pas_leurs_reservations() {
    let adm = registre();
    let h = Horloge::a(1_000.0);
    admis(adm.admit(&compile("A"), &h));
    differe(adm.admit(&compile("B"), &h));
    let mut b_linux = compile("B2");
    b_linux.machine = LINUX.into();
    admis(adm.admit(&b_linux, &h));
}

// ---------------------------------------------------------------- estimation prudente

#[test]
fn sans_mesure_ni_declaration_la_charge_est_refusee() {
    let adm = registre();
    let r = refuse(adm.admit(&charge("A", "x", "inconnu", &[]), &Horloge::a(0.0)));
    assert_eq!(r, Refusal::NoBasis);
}

#[test]
fn une_seule_mesure_double_l_estimation_et_le_dit() {
    let adm = registre();
    adm.record_measured(
        "bench",
        Measured {
            peak: Resources::new(2_000, 1_000, 1_000),
            duration_ms: 5_000,
        },
    );
    let e = adm.estimate(&charge("A", "b", "bench", &[])).unwrap();
    assert_eq!(
        e.basis,
        Basis::History {
            samples: 1,
            uncertain: true
        }
    );
    assert_eq!(e.resources, Resources::new(5_000, 2_500, 2_500));
}

#[test]
fn des_mesures_dispersees_sont_incertaines() {
    let adm = registre();
    for duree in [1_000, 2_000, 10_000] {
        adm.record_measured(
            "e2e",
            Measured {
                peak: Resources::new(100, 100, 100),
                duration_ms: duree,
            },
        );
    }
    let e = adm.estimate(&charge("A", "e", "e2e", &[])).unwrap();
    assert!(e.basis.uncertain());
}

#[test]
fn une_incertitude_qui_ne_tient_pas_fait_attendre_en_le_disant() {
    let adm = registre();
    adm.record_measured(
        "gros",
        Measured {
            peak: Resources::new(1_500, 500, 500),
            duration_ms: 1_000,
        },
    );
    let h = Horloge::a(1_000.0);
    admis(adm.admit(&compile("A"), &h));
    // 1500 doublé et majoré = 3750 mCPU > 2000 restants.
    let d = differe(adm.admit(&charge("C", "g", "gros", &[]), &h));
    assert_eq!(
        d.reason,
        DeferReason::Insufficient {
            short: vec![Dimension::Cpu],
            uncertain: true
        }
    );
    assert_eq!(
        d.estimate.basis,
        Basis::History {
            samples: 1,
            uncertain: true
        }
    );
}

#[test]
fn une_declaration_seule_est_une_estimation_incertaine() {
    let adm = registre();
    let mut w = charge("A", "d", "nouveau", &[]);
    w.declared = Some(Declared {
        resources: Resources::new(1_000, 1_000, 1_000),
        duration_ms: 1_000,
    });
    let e = adm.estimate(&w).unwrap();
    assert_eq!(e.basis, Basis::Declared);
    assert_eq!(e.resources, Resources::new(2_500, 2_500, 2_500));
}

#[test]
fn une_declaration_ne_peut_que_relever_une_estimation_mesuree() {
    let adm = registre();
    let mut w = compile("A");
    w.declared = Some(Declared {
        resources: Resources::new(1, 1, 1),
        duration_ms: 1,
    });
    let e = adm.estimate(&w).unwrap();
    assert_eq!(
        e.resources,
        Resources::new(5_000, 6_250, 25_000),
        "pas abaissée"
    );
    assert_eq!(
        e.basis,
        Basis::History {
            samples: 3,
            uncertain: false
        }
    );
}

#[test]
fn un_surcout_qui_ne_tiendra_jamais_est_refuse_pas_mis_en_attente() {
    let adm = registre();
    let mut w = charge("A", "enorme", "nouveau", &[]);
    w.declared = Some(Declared {
        resources: Resources::new(4_000, 1_000, 1_000),
        duration_ms: 1_000,
    });
    match refuse(adm.admit(&w, &Horloge::a(0.0))) {
        Refusal::NeverFits { short, estimate } => {
            assert_eq!(short, vec![Dimension::Cpu]);
            assert_eq!(estimate.resources.cpu_milli, 10_000);
        }
        other => panic!("{other:?}"),
    }
    assert!(adm.report(MAC).unwrap().waiting.is_empty());
}

// ---------------------------------------------------------------- la génération propose, l'hôte admet

#[test]
fn une_proposition_ne_reserve_rien_et_ne_donne_aucun_bail() {
    let adm = registre();
    let h = Horloge::a(1_000.0);
    let proposition = Proposal {
        workloads: vec![compile("A"), compile("B"), charge("A", "x", "inconnu", &[])],
    };
    let apercus = adm.preview_proposal(&proposition, &h);
    // Chaque aperçu est jugé seul : les deux compilations « tiendraient » séparément.
    assert!(matches!(apercus[0], Preview::Admit(_)));
    assert!(matches!(apercus[1], Preview::Admit(_)));
    assert_eq!(apercus[2], Preview::Refuse(Refusal::NoBasis));
    let bilan = adm.report(MAC).unwrap();
    assert_eq!(bilan.reserved, Resources::default());
    assert!(bilan.leases.is_empty() && bilan.waiting.is_empty());
    // Seule l'admission tranche, et elle n'en admet qu'une.
    admis(adm.admit(&proposition.workloads[0], &h));
    differe(adm.admit(&proposition.workloads[1], &h));
}

#[test]
fn une_charge_ne_tient_qu_un_bail() {
    let adm = registre();
    let h = Horloge::a(0.0);
    let a = admis(adm.admit(&compile("A"), &h));
    assert_eq!(
        refuse(adm.admit(&compile("A"), &h)),
        Refusal::AlreadyHeld(a.id())
    );
}

#[test]
fn une_horloge_illisible_ou_une_charge_invalide_sont_refusees() {
    let adm = registre();
    assert_eq!(
        refuse(adm.admit(&compile("A"), &Horloge::a(f64::NAN))),
        Refusal::ClockUnreliable
    );
    assert!(matches!(
        refuse(adm.admit(&charge("A", " ", "compile", &[]), &Horloge::a(0.0))),
        Refusal::InvalidWorkload(_)
    ));
    let mut inconnue = compile("A");
    inconnue.machine = "ailleurs".into();
    assert_eq!(
        refuse(adm.admit(&inconnue, &Horloge::a(0.0))),
        Refusal::UnknownMachine
    );
}

#[test]
fn un_bail_etranger_ne_libere_pas_un_id_local_identique() {
    let a = registre();
    let b = registre();
    let clock = Horloge::a(1_000.0);
    let own = admis(a.admit(&compile("A"), &clock));
    let foreign = admis(b.admit(&compile("A"), &clock));
    assert_eq!(own.id(), foreign.id(), "IDs are local, not capabilities");
    assert_eq!(a.verify(&foreign, &clock), Err(LeaseError::Unknown));
    assert_eq!(a.renew(&foreign, &clock), Err(LeaseError::Unknown));
    assert_eq!(a.release_confirmed(foreign, None), Err(LeaseError::Unknown));
    assert_eq!(a.report(MAC).unwrap().leases.len(), 1);
}

#[test]
fn une_sortie_etrangere_n_efface_pas_le_bail_du_registre() {
    let a = registre();
    let b = registre();
    let clock = Horloge::a(1_000.0);
    let _ = admis(a.admit(&compile("A"), &clock));
    let foreign = admis(b.admit(&compile("B"), &clock));
    assert_eq!(a.release_confirmed(foreign, None), Err(LeaseError::Unknown));
    assert_eq!(a.report(MAC).unwrap().leases.len(), 1);
}

#[test]
fn la_reservation_annulee_avant_lancement_ne_peut_plus_etre_lancee() {
    let adm = registre();
    let clock = Horloge::a(1_000.0);
    let hold = admis(adm.admit(&compile("A"), &clock));
    let released = adm.cancel_unstarted(&hold).unwrap();
    assert_eq!(released.freed, Resources::new(5_000, 6_250, 25_000));
    assert_eq!(adm.claim_launch(&hold, &clock), Err(LeaseError::Unknown));
    assert_eq!(adm.report(MAC).unwrap().reserved, Resources::default());
}

#[test]
fn un_lancement_et_une_annulation_concurrents_ne_gagnent_pas_tous_deux() {
    for _ in 0..100 {
        let adm = registre();
        let lease = admis(adm.admit(&compile("A"), &Horloge::a(1_000.0)));
        let barrier = Barrier::new(2);
        let (launch, canceled) = std::thread::scope(|s| {
            let launch = s.spawn(|| {
                barrier.wait();
                adm.claim_launch(&lease, &Horloge::a(1_000.0))
            });
            let canceled = s.spawn(|| {
                barrier.wait();
                adm.cancel_unstarted(&lease)
            });
            (launch.join().unwrap(), canceled.join().unwrap())
        });
        if launch.is_ok() {
            assert_eq!(canceled, Err(LeaseError::LaunchClaimed));
            assert_eq!(
                adm.claim_launch(&lease, &Horloge::a(1_000.0)),
                Err(LeaseError::LaunchClaimed)
            );
            adm.release_confirmed(lease, None).unwrap(); // host measured the exit
        } else {
            assert_eq!(launch, Err(LeaseError::Unknown));
            assert!(canceled.is_ok());
        }
        assert_eq!(adm.report(MAC).unwrap().reserved, Resources::default());
    }
}

mod harness_witness {
    use super::*;
    use async_trait::async_trait;
    use futures::{channel::oneshot, executor::block_on};
    use serde_json::json;
    use std::{cell::RefCell, rc::Rc};
    use this_agent::substrate::{Grant, Grants};
    use this_harness::{
        Cancel, Declaration, Delta, Failure, Finish, Harness, Limits, Outcome, Reply, Request,
        ToolCall, ToolSpec, Toolbox, Transport,
    };

    #[derive(Default)]
    struct RequestOnce(Cell<bool>);
    #[async_trait(?Send)]
    impl Transport for RequestOnce {
        async fn stream(&self, _: &Request, _: &Cancel, _: Delta) -> Result<Reply, Failure> {
            let first = !self.0.replace(true);
            Ok(Reply {
                text: if first { String::new() } else { "Done.".into() },
                calls: if first {
                    vec![ToolCall {
                        id: "inert-call".into(),
                        name: "host_fixture".into(),
                        arguments: json!({}),
                    }]
                } else {
                    vec![]
                },
                finish: if first { Finish::Tools } else { Finish::Stop },
                served: None,
                usage: None,
            })
        }
    }

    /// The host owns the lease beyond the Harness's call lifetime.
    struct HostFixture {
        registry: LocalAdmission,
        work: Workload,
        hold: RefCell<Option<Lease>>,
        started_signal: RefCell<Option<oneshot::Sender<()>>>,
        starts: Cell<usize>,
        deferrals: Cell<usize>,
    }

    impl HostFixture {
        fn new(
            registry: LocalAdmission,
            work: Workload,
            signal: Option<oneshot::Sender<()>>,
        ) -> Self {
            Self {
                registry,
                work,
                hold: RefCell::new(None),
                started_signal: RefCell::new(signal),
                starts: Cell::new(0),
                deferrals: Cell::new(0),
            }
        }
        fn observed_exit(&self) {
            let hold = self
                .hold
                .borrow_mut()
                .take()
                .expect("host witnessed the inert worker exit");
            self.registry.release_confirmed(hold, None).unwrap();
        }
    }

    #[async_trait(?Send)]
    impl Toolbox for HostFixture {
        fn specs(&self) -> Vec<ToolSpec> {
            vec![ToolSpec {
                name: "host_fixture".into(),
                description: "host-owned virtual work; no real process".into(),
                parameters: json!({"type":"object","additionalProperties":false}),
                parallel_safe: false,
            }]
        }
        fn declarations(&self) -> Vec<Declaration> {
            vec![Declaration::writes("host_fixture")]
        }
        async fn call(&self, _: &ToolCall) -> Outcome {
            Outcome::refused(
                "A cancellation channel is required",
                "fixture.requires_cancel",
            )
        }
        async fn call_with_cancel(&self, call: &ToolCall, cancel: &Cancel) -> Outcome {
            if call.arguments != json!({}) {
                return Outcome::refused("Host fixes workload and machine", "fixture.arguments");
            }
            let clock = Horloge::a(1_000.0);
            let held = match self.registry.admit(&self.work, &clock) {
                Admission::Admitted(held) => held,
                Admission::Deferred(_) => {
                    self.deferrals.set(self.deferrals.get() + 1);
                    return Outcome::refused(
                        "Capacity not attached to this run",
                        "fixture.capacity",
                    );
                }
                Admission::Refused(r) => panic!("unexpected fixture refusal {r:?}"),
            };
            if cancel.is_cancelled() {
                self.registry.cancel_unstarted(&held).unwrap();
                return Outcome::refused(
                    "Canceled before virtual launch",
                    "fixture.canceled_before",
                );
            }
            self.registry.claim_launch(&held, &clock).unwrap();
            self.starts.set(self.starts.get() + 1);
            self.hold.replace(Some(held));
            let started_signal = self.started_signal.borrow_mut().take();
            if let Some(signal) = started_signal {
                signal.send(()).unwrap();
                cancel.cancelled().await;
                // Cancellation is not an observation of exit. Resource owner
                // keeps the live reservation until it sees the worker stop.
                return Outcome::refused(
                    "Cancellation requested, awaiting host stop observation",
                    "fixture.stopping",
                );
            }
            self.observed_exit();
            Outcome::ok("Virtual workload completed")
        }
    }

    fn session(tool: Rc<HostFixture>) -> Harness {
        let mut grants = Grants::new();
        grants.put(Grant::granted("host_fixture", "fixture owner"));
        Harness::new(
            "inert fixture",
            Limits {
                max_relances: 0,
                ..Limits::default()
            },
            Rc::new(RequestOnce::default()),
            tool,
            |_| {},
        )
        .with_grants(grants)
    }

    #[test]
    fn deux_vrais_harnais_partagent_la_place_jusqu_a_la_sortie_constatee() {
        let registry = registre();
        let (tx, rx) = oneshot::channel();
        let a = Rc::new(HostFixture::new(registry.clone(), compile("A"), Some(tx)));
        let b = Rc::new(HostFixture::new(registry.clone(), compile("B"), None));
        let mut other_machine = compile("C");
        other_machine.machine = LINUX.into();
        let c = Rc::new(HostFixture::new(registry.clone(), other_machine, None));
        let live = session(a.clone());
        let stop = live.handle();
        block_on(async {
            let control = async {
                rx.await.unwrap(); // A now owns a launched reservation.
                assert_eq!(
                    registry.report(MAC).unwrap().reserved,
                    Resources::new(5_000, 6_250, 25_000)
                );
                session(b.clone())
                    .send("request another inert workload")
                    .await;
                assert_eq!(b.starts.get(), 0);
                assert_eq!(b.deferrals.get(), 1);
                session(c.clone())
                    .send("request workload on another virtual machine")
                    .await;
                assert_eq!(c.starts.get(), 1);
                stop.interrupt();
                // Stop request, not exit; B cannot use the reservation yet.
                session(b.clone()).send("retry before exit was seen").await;
                assert_eq!(b.deferrals.get(), 2);
                assert_eq!(a.starts.get(), 1);
            };
            futures::join!(live.send("hold the virtual reservation"), control);
            assert_eq!(b.starts.get(), 0);
            assert_eq!(registry.report(MAC).unwrap().leases.len(), 1);
            a.observed_exit();
            session(b.clone())
                .send("retry after host observed exit")
                .await;
            assert_eq!(b.starts.get(), 1);
            assert_eq!(registry.report(MAC).unwrap().reserved, Resources::default());
            assert_eq!(
                registry.report(LINUX).unwrap().reserved,
                Resources::default()
            );
        });
    }
}
