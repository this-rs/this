//! Admission par ressources partagées entre conversations, par machine.
//!
//! Aucune vraie compilation : les « compilations » et « tests » sont des charges
//! FACTICES dont le coût et la durée sont bornés par des mesures injectées, et dont le
//! temps passe sur une horloge tenue à la main. Le lanceur factice ne lance rien : il
//! compte les lancements que l'hôte a autorisés.
//!
//! Le module n'est pas déclaré dans `lib.rs` (câblage commun, hors de ce lot) : il est
//! inclus par chemin et n'emprunte que `super::Clock`.

#[allow(unused_imports)]
use this_harness::Clock;

#[allow(dead_code)]
#[path = "../src/resource_admission.rs"]
mod resource_admission;

use std::cell::Cell;
use std::sync::{Arc, Barrier};

use resource_admission::{
    Admission, Basis, Declared, DeferReason, Dimension, Lease, LeaseError, LocalAdmission,
    MachinePolicy, Measured, Observation, Preview, ProcessProbe, ProcessState, Proposal, Refusal,
    Resources, Workload,
};
use this_harness::Sleep;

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
        adm.verify(bail, h)?;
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
