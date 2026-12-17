//! Garde du harnais persistant : identité, limites, arrêt.
//!
//! Sans réseau, sans disque : un faux hôte, une horloge à la main, un outil INERTE dont
//! le seul effet est de compter qu'il a été atteint. La preuve centrale est une absence :
//! après une révocation, le compteur du port ne bouge plus, quelle que soit l'entrée du
//! port empruntée, et même si l'hôte redit « actif ».
use this_harness::{
    Cancel, Clock, Declaration, Outcome, ToolCall, ToolCallContext, ToolExecutor, ToolSpec, Toolbox,
};

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use async_trait::async_trait;
use futures::executor::block_on;
use serde_json::json;

use this_agent::substrate::{Grant, Grants};
use this_harness::persistent_guard::{
    Denial, GuardLimits, HostIdentity, KillSwitch, MAX_BUDGET_MS_CEILING, MAX_CALLS_CEILING,
    MAX_REASON_CHARS, PersistentGuard, PersistentHost, Refusal, Standing,
};
use this_harness::{
    Delta, Failure, Finish, Harness, Limits, Reply, Request, Sleep, ToolExecution, Transport,
};

const HOTE: &str = "mac-de-theo";
const ECRIRE: &str = "ecrire";
const LANCER: &str = "lancer";
const SHELL: &str = "shell";

// ---------------------------------------------------------------- faux hôte et ports

/// L'hôte : ce qu'il atteste et ce qu'il dit de l'identité, modifiables en cours de test.
struct Hote {
    identite: RefCell<Option<HostIdentity>>,
    etat: RefCell<Standing>,
    questions: Cell<u32>,
}

impl Hote {
    fn actif() -> Rc<Self> {
        Rc::new(Self {
            identite: RefCell::new(Some(identite(1))),
            etat: RefCell::new(Standing::Active),
            questions: Cell::new(0),
        })
    }
}

fn identite(epoch: u64) -> HostIdentity {
    HostIdentity {
        host: HOTE.into(),
        principal: "theo".into(),
        epoch,
    }
}

impl PersistentHost for Hote {
    fn identity(&self) -> Option<HostIdentity> {
        self.identite.borrow().clone()
    }
    fn standing(&self, _: &HostIdentity) -> Standing {
        self.questions.set(self.questions.get() + 1);
        self.etat.borrow().clone()
    }
}

/// Une horloge qu'on avance (ou recule) à la main.
struct Horloge(Cell<f64>);

impl Clock for Horloge {
    fn now_ms(&self) -> f64 {
        self.0.get()
    }
    fn sleep(&self, _: u64) -> Option<Sleep> {
        None
    }
    fn has_timer(&self) -> bool {
        false
    }
}

/// L'outil inerte : il ne fait RIEN au monde, il compte qu'on l'a atteint.
#[derive(Default)]
struct Inerte {
    atteint: Cell<u32>,
    annules: RefCell<Vec<String>>,
    /// Les autorisations que l'outillage tient lui-même, s'il en tient.
    siennes: RefCell<Option<Grants>>,
    delai: Cell<Option<u64>>,
    couper_en_vol: RefCell<Option<KillSwitch>>,
}

#[async_trait(?Send)]
impl Toolbox for Inerte {
    fn specs(&self) -> Vec<ToolSpec> {
        [ECRIRE, LANCER, SHELL]
            .into_iter()
            .map(|name| ToolSpec {
                name: name.into(),
                description: "inerte".into(),
                parameters: json!({"type": "object"}),
                parallel_safe: false,
            })
            .collect()
    }
    fn declarations(&self) -> Vec<Declaration> {
        // Sans déclaration d'effet, le harnais refuse l'outil avant la garde : le témoin
        // du run réel ne prouverait rien.
        vec![Declaration::writes(ECRIRE), Declaration::writes(LANCER)]
    }
    fn grants(&self) -> Option<Grants> {
        self.siennes.borrow().clone()
    }
    fn tool_timeout_ms(&self, _: &ToolCall) -> Option<u64> {
        self.delai.get()
    }
    fn cancel_deferred(&self, ticket: &str) {
        self.annules.borrow_mut().push(ticket.into());
    }
    async fn call(&self, call: &ToolCall) -> Outcome {
        self.atteint.set(self.atteint.get() + 1);
        if call.name == LANCER {
            if let Some(kill) = self.couper_en_vol.borrow().as_ref() {
                kill.trip("stop pendant le lancement");
            }
            return Outcome::ok("lancé").deferred(format!("ticket-{}", self.atteint.get()));
        }
        Outcome::ok("fait")
    }
}

/// Un exécuteur de sous-appels qui ne sert qu'à emprunter `call_with_executor`.
struct SansSousAppel;

#[async_trait(?Send)]
impl ToolExecutor for SansSousAppel {
    async fn call(&self, _: &dyn Toolbox, _: &ToolCall, _: &Cancel) -> ToolExecution {
        ToolExecution {
            outcome: Outcome::failed("aucun sous-appel", "test"),
            needs_human: false,
            interrupted: false,
        }
    }
}

// ---------------------------------------------------------------- mise en scène

fn plafond(outils: &[&str]) -> Grants {
    let mut g = Grants::new();
    for outil in outils {
        g.put(Grant::granted(*outil, "hôte"));
    }
    g
}

fn appel(nom: &str) -> ToolCall {
    ToolCall {
        id: "c1".into(),
        name: nom.into(),
        arguments: json!({}),
    }
}

struct Scene {
    hote: Rc<Hote>,
    horloge: Rc<Horloge>,
    outil: Rc<Inerte>,
    coupe: KillSwitch,
    garde: PersistentGuard,
}

fn scene_avec(limites: GuardLimits, plafond: Grants) -> Scene {
    let hote = Hote::actif();
    let horloge = Rc::new(Horloge(Cell::new(1_000.0)));
    let outil = Rc::new(Inerte::default());
    let coupe = KillSwitch::new();
    let garde = PersistentGuard::bind(
        outil.clone(),
        hote.clone(),
        horloge.clone(),
        coupe.clone(),
        HOTE,
        plafond,
        limites,
    )
    .expect("un hôte actif et authentifié se lie");
    Scene {
        hote,
        horloge,
        outil,
        coupe,
        garde,
    }
}

fn scene() -> Scene {
    scene_avec(
        GuardLimits::new(10, 60_000).unwrap(),
        plafond(&[ECRIRE, LANCER]),
    )
}

fn motif(outcome: &Outcome) -> &str {
    outcome.refused.as_deref().expect("un refus attendu")
}

/// Emprunte les CINQ entrées du port et rend les cinq résultats.
fn cinq_entrees(garde: &PersistentGuard, nom: &str) -> Vec<Outcome> {
    let call = appel(nom);
    let cancel = Cancel::new();
    let contexte = ToolCallContext {
        index: 0,
        origin: None,
    };
    block_on(async {
        vec![
            garde.call(&call).await,
            garde.call_with_cancel(&call, &cancel).await,
            garde.call_with_context(&call, &cancel, &contexte).await,
            garde
                .call_with_executor(&call, &cancel, &contexte, &SansSousAppel)
                .await,
            garde.call_nested(&call, &cancel, Some(&contexte)).await,
        ]
    })
}

fn lier(hote: Rc<Hote>, coupe: KillSwitch, horloge: f64) -> Result<PersistentGuard, Denial> {
    PersistentGuard::bind(
        Rc::new(Inerte::default()),
        hote,
        Rc::new(Horloge(Cell::new(horloge))),
        coupe,
        HOTE,
        plafond(&[ECRIRE]),
        GuardLimits::new(1, 1).unwrap(),
    )
}

fn refus_de_liaison(resultat: Result<PersistentGuard, Denial>) -> Refusal {
    match resultat {
        Ok(_) => panic!("la liaison aurait dû être refusée"),
        Err(denial) => denial.refusal,
    }
}

// ---------------------------------------------------------------- identité

#[test]
fn temoin_une_identite_active_atteint_le_port_par_les_cinq_entrees() {
    let s = scene();
    let resultats = cinq_entrees(&s.garde, ECRIRE);
    assert!(
        resultats
            .iter()
            .all(|o| o.refused.is_none() && o.text == "fait")
    );
    assert_eq!(
        s.outil.atteint.get(),
        5,
        "chaque entrée atteint l'outil une fois"
    );
    let bilan = s.garde.report();
    assert_eq!(
        (bilan.admitted, bilan.refused, bilan.remaining_calls),
        (5, 0, 5)
    );
    assert_eq!(bilan.identity, identite(1));
}

#[test]
fn la_liaison_refuse_sans_identite_attestee() {
    let hote = Hote::actif();
    *hote.identite.borrow_mut() = None;
    assert_eq!(
        refus_de_liaison(lier(hote, KillSwitch::new(), 0.0)),
        Refusal::Unauthenticated
    );
}

#[test]
fn la_liaison_refuse_un_sujet_vide() {
    let hote = Hote::actif();
    hote.identite.borrow_mut().as_mut().unwrap().principal = "  ".into();
    assert_eq!(
        refus_de_liaison(lier(hote, KillSwitch::new(), 0.0)),
        Refusal::Unauthenticated
    );
}

#[test]
fn la_liaison_refuse_l_identite_d_un_autre_hote() {
    let hote = Hote::actif();
    hote.identite.borrow_mut().as_mut().unwrap().host = "autre-machine".into();
    assert_eq!(
        refus_de_liaison(lier(hote, KillSwitch::new(), 0.0)),
        Refusal::ForeignHost
    );
}

#[test]
fn la_liaison_refuse_une_identite_deja_revoquee_ou_un_coupe_circuit_deja_declenche() {
    let hote = Hote::actif();
    *hote.etat.borrow_mut() = Standing::Revoked("compte fermé".into());
    assert_eq!(
        refus_de_liaison(lier(hote, KillSwitch::new(), 0.0)),
        Refusal::Revoked
    );

    let coupe = KillSwitch::new();
    coupe.trip("arrêt d'urgence");
    assert_eq!(
        refus_de_liaison(lier(Hote::actif(), coupe, 0.0)),
        Refusal::KillSwitch
    );
}

#[test]
fn la_liaison_refuse_une_horloge_illisible() {
    assert_eq!(
        refus_de_liaison(lier(Hote::actif(), KillSwitch::new(), f64::NAN)),
        Refusal::ClockUnreliable
    );
}

#[test]
fn une_identite_qui_change_d_epoque_n_est_plus_servie_meme_revenue() {
    let s = scene();
    *s.hote.identite.borrow_mut() = Some(identite(2));
    let refus = block_on(s.garde.call(&appel(ECRIRE)));
    assert_eq!(motif(&refus), "persistent_guard.identity_changed");
    // L'hôte ré-atteste l'ancienne identité : la garde reste arrêtée.
    *s.hote.identite.borrow_mut() = Some(identite(1));
    let encore = block_on(s.garde.call(&appel(ECRIRE)));
    assert_eq!(motif(&encore), "persistent_guard.identity_changed");
    assert_eq!(s.outil.atteint.get(), 0);
}

#[test]
fn une_identite_passee_a_un_autre_hote_ou_perdue_est_refusee() {
    let s = scene();
    s.hote.identite.borrow_mut().as_mut().unwrap().host = "autre-machine".into();
    assert_eq!(
        motif(&block_on(s.garde.call(&appel(ECRIRE)))),
        "persistent_guard.foreign_host"
    );

    let s = scene();
    *s.hote.identite.borrow_mut() = None;
    assert_eq!(
        motif(&block_on(s.garde.call(&appel(ECRIRE)))),
        "persistent_guard.unauthenticated"
    );
    assert_eq!(s.outil.atteint.get(), 0);
}

// ---------------------------------------------------------------- arrêt et révocation

#[test]
fn apres_revocation_aucune_entree_du_port_n_atteint_l_outil() {
    let s = scene();
    // Témoin dans la même scène : avant la révocation, l'outil est atteint.
    assert!(block_on(s.garde.call(&appel(ECRIRE))).refused.is_none());
    assert_eq!(s.outil.atteint.get(), 1);

    *s.hote.etat.borrow_mut() = Standing::Revoked("consentement retiré".into());
    let resultats = cinq_entrees(&s.garde, ECRIRE);

    assert_eq!(
        s.outil.atteint.get(),
        1,
        "AUCUN appel au port après la révocation"
    );
    for refus in &resultats {
        assert_eq!(motif(refus), "persistent_guard.revoked");
        assert!(refus.text.contains("consentement retiré"));
    }
    let bilan = s.garde.report();
    assert_eq!((bilan.admitted, bilan.refused), (1, 5));
    assert_eq!(bilan.latched.unwrap().refusal, Refusal::Revoked);
}

#[test]
fn une_revocation_levee_par_l_hote_ne_ressuscite_pas_la_garde() {
    let s = scene();
    *s.hote.etat.borrow_mut() = Standing::Revoked("retrait".into());
    assert!(s.garde.enforce().is_err());
    *s.hote.etat.borrow_mut() = Standing::Active;

    let resultats = cinq_entrees(&s.garde, ECRIRE);
    assert!(
        resultats
            .iter()
            .all(|o| motif(o) == "persistent_guard.revoked")
    );
    assert_eq!(s.outil.atteint.get(), 0);
    assert!(s.garde.is_latched());
}

#[test]
fn la_revocation_est_relue_avant_chaque_appel_jamais_mise_en_cache() {
    let s = scene();
    let avant = s.hote.questions.get();
    cinq_entrees(&s.garde, ECRIRE);
    assert_eq!(
        s.hote.questions.get() - avant,
        5,
        "une question à l'hôte par appel"
    );
}

#[test]
fn un_arret_de_l_hote_verrouille_comme_une_revocation() {
    let s = scene();
    *s.hote.etat.borrow_mut() = Standing::Stopped("maintenance".into());
    let resultats = cinq_entrees(&s.garde, ECRIRE);
    assert!(
        resultats
            .iter()
            .all(|o| motif(o) == "persistent_guard.stopped")
    );
    assert_eq!(s.outil.atteint.get(), 0);
}

#[test]
fn le_coupe_circuit_arrete_tout_et_garde_son_premier_motif() {
    let s = scene();
    s.coupe.trip("arrêt d'urgence");
    s.coupe.trip("second motif ignoré");
    let resultats = cinq_entrees(&s.garde, ECRIRE);
    for refus in &resultats {
        assert_eq!(motif(refus), "persistent_guard.kill_switch");
        assert!(refus.text.contains("arrêt d'urgence"));
    }
    assert_eq!(s.outil.atteint.get(), 0);
    // L'hôte n'a même pas été interrogé : le coupe-circuit passe avant lui.
    assert_eq!(s.hote.questions.get(), 1, "seule la question de la liaison");
}

#[test]
fn l_arret_annule_les_travaux_differes_lances_a_travers_la_garde() {
    let s = scene();
    let lance = block_on(s.garde.call(&appel(LANCER)));
    assert_eq!(lance.deferred.as_deref(), Some("ticket-1"));
    assert!(s.outil.annules.borrow().is_empty());

    s.coupe.trip("arrêt");
    assert_eq!(s.garde.enforce().unwrap_err().refusal, Refusal::KillSwitch);
    assert_eq!(*s.outil.annules.borrow(), vec!["ticket-1".to_string()]);

    // Une seconde vérification n'annule pas deux fois.
    let _ = s.garde.enforce();
    assert_eq!(s.outil.annules.borrow().len(), 1);
}

#[test]
fn annuler_un_differe_reste_permis_garde_arretee_et_n_est_pas_rejoue() {
    let s = scene();
    block_on(s.garde.call(&appel(LANCER)));
    s.garde.cancel_deferred("ticket-1");
    s.coupe.trip("arrêt");
    let _ = s.garde.enforce();
    assert_eq!(*s.outil.annules.borrow(), vec!["ticket-1".to_string()]);
    s.garde.cancel_deferred("ticket-inconnu");
    assert_eq!(s.outil.annules.borrow().len(), 2, "arrêter passe toujours");
}

#[test]
fn un_run_deja_annule_est_refuse_sans_verrouiller_la_garde() {
    let s = scene();
    let cancel = Cancel::new();
    cancel.cancel();
    let refus = block_on(s.garde.call_with_cancel(&appel(ECRIRE), &cancel));
    assert_eq!(motif(&refus), "persistent_guard.cancelled");
    assert_eq!(s.outil.atteint.get(), 0);
    assert!(!s.garde.is_latched());
    // Le run suivant, non annulé, passe.
    assert!(block_on(s.garde.call(&appel(ECRIRE))).refused.is_none());
}

#[test]
fn une_garde_arretee_ne_montre_plus_d_outil_et_ne_remplace_pas_les_autorisations() {
    let s = scene();
    assert_eq!(s.garde.specs().len(), 2);
    *s.hote.etat.borrow_mut() = Standing::Revoked("retrait".into());
    assert!(s.garde.specs().is_empty(), "la surface disparaît");
    assert!(s.garde.grants().is_none());
    assert_eq!(
        motif(&block_on(s.garde.call(&appel(ECRIRE)))),
        "persistent_guard.revoked"
    );
    assert_eq!(s.outil.atteint.get(), 0);
}

// ---------------------------------------------------------------- limites

#[test]
fn les_bornes_sont_obligatoires_finies_et_plafonnees() {
    let refus = |r: Result<GuardLimits, Denial>| r.unwrap_err().refusal;
    assert_eq!(refus(GuardLimits::new(0, 1)), Refusal::LimitsInvalid);
    assert_eq!(refus(GuardLimits::new(1, 0)), Refusal::LimitsInvalid);
    assert_eq!(
        refus(GuardLimits::new(MAX_CALLS_CEILING + 1, 1)),
        Refusal::LimitsInvalid
    );
    assert_eq!(
        refus(GuardLimits::new(1, MAX_BUDGET_MS_CEILING + 1)),
        Refusal::LimitsInvalid
    );
    let max = GuardLimits::new(MAX_CALLS_CEILING, MAX_BUDGET_MS_CEILING).unwrap();
    assert_eq!(
        (max.max_calls(), max.budget_ms()),
        (MAX_CALLS_CEILING, MAX_BUDGET_MS_CEILING)
    );
}

#[test]
fn le_budget_d_appels_s_epuise_et_ne_revient_pas() {
    let s = scene_avec(GuardLimits::new(2, 60_000).unwrap(), plafond(&[ECRIRE]));
    assert!(block_on(s.garde.call(&appel(ECRIRE))).refused.is_none());
    assert!(block_on(s.garde.call(&appel(ECRIRE))).refused.is_none());
    let resultats = cinq_entrees(&s.garde, ECRIRE);
    assert!(
        resultats
            .iter()
            .all(|o| motif(o) == "persistent_guard.call_budget")
    );
    assert_eq!(
        s.outil.atteint.get(),
        2,
        "exactement le budget, pas un de plus"
    );
    assert_eq!(s.garde.report().remaining_calls, 0);
}

#[test]
fn le_budget_de_temps_se_mesure_sur_l_horloge_monotone() {
    let s = scene_avec(GuardLimits::new(10, 500).unwrap(), plafond(&[ECRIRE]));
    s.horloge.0.set(1_499.0);
    assert!(block_on(s.garde.call(&appel(ECRIRE))).refused.is_none());
    s.horloge.0.set(1_500.0);
    let refus = block_on(s.garde.call(&appel(ECRIRE)));
    assert_eq!(motif(&refus), "persistent_guard.time_budget");
    assert_eq!(s.outil.atteint.get(), 1);
}

#[test]
fn une_horloge_qui_recule_ne_rend_pas_de_budget() {
    let s = scene_avec(GuardLimits::new(10, 500).unwrap(), plafond(&[ECRIRE]));
    s.horloge.0.set(1_400.0);
    assert!(block_on(s.garde.call(&appel(ECRIRE))).refused.is_none());
    s.horloge.0.set(1_000.0);
    let refus = block_on(s.garde.call(&appel(ECRIRE)));
    assert_eq!(motif(&refus), "persistent_guard.clock_unreliable");
    // Revenue à une heure plausible, la garde reste arrêtée.
    s.horloge.0.set(1_450.0);
    assert_eq!(
        motif(&block_on(s.garde.call(&appel(ECRIRE)))),
        "persistent_guard.clock_unreliable"
    );
    assert_eq!(s.outil.atteint.get(), 1);
}

#[test]
fn le_delai_d_outil_ne_depasse_jamais_le_temps_restant() {
    let s = scene_avec(GuardLimits::new(10, 500).unwrap(), plafond(&[ECRIRE]));
    let call = appel(ECRIRE);
    assert_eq!(
        s.garde.tool_timeout_ms(&call),
        Some(500),
        "sans délai propre"
    );
    s.outil.delai.set(Some(200));
    assert_eq!(
        s.garde.tool_timeout_ms(&call),
        Some(200),
        "le plus strict gagne"
    );
    s.horloge.0.set(1_400.0);
    assert_eq!(
        s.garde.tool_timeout_ms(&call),
        Some(100),
        "le restant borne même avant le prochain appel"
    );
}

// ---------------------------------------------------------------- aucune extension de droits

#[test]
fn un_outil_hors_plafond_est_refuse_sans_consommer_ni_verrouiller() {
    let s = scene();
    let refus = block_on(s.garde.call(&appel(SHELL)));
    assert_eq!(motif(&refus), "persistent_guard.not_granted");
    assert_eq!(s.outil.atteint.get(), 0);
    assert_eq!(s.garde.report().remaining_calls, 10, "rien de consommé");
    assert!(!s.garde.is_latched());
    let noms: Vec<String> = s.garde.specs().into_iter().map(|s| s.name).collect();
    assert_eq!(noms, vec![ECRIRE.to_string(), LANCER.to_string()]);
}

#[test]
fn le_plafond_ne_s_ajoute_pas_aux_autorisations_de_l_outillage() {
    let s = scene_avec(
        GuardLimits::new(10, 60_000).unwrap(),
        plafond(&[ECRIRE, SHELL]),
    );
    // L'outillage n'accorde que `lancer` et retire `ecrire` ; il ignore `shell`.
    let mut siennes = Grants::new();
    siennes.put(Grant::granted(LANCER, "hôte"));
    siennes.put(Grant::refused(ECRIRE, "hôte", "retiré par l'hôte"));
    *s.outil.siennes.borrow_mut() = Some(siennes);

    // `ecrire` : dans le plafond, retiré par l'outillage → refusé.
    // `shell` : dans le plafond, inconnu de l'outillage → refusé.
    // `lancer` : accordé par l'outillage, absent du plafond → refusé.
    for outil in [ECRIRE, SHELL, LANCER] {
        let refus = block_on(s.garde.call(&appel(outil)));
        assert_eq!(motif(&refus), "persistent_guard.not_granted", "{outil}");
    }
    assert_eq!(s.outil.atteint.get(), 0);
    assert!(s.garde.specs().is_empty());

    assert!(
        s.garde.grants().is_none(),
        "les autorisations du harnais ne sont jamais remplacées"
    );
}

#[test]
fn sans_autorisations_propres_la_garde_ne_remplace_pas_celles_du_harnais() {
    let s = scene();
    assert!(
        s.garde.grants().is_none(),
        "rendre le plafond remplacerait `with_grants` et pourrait accorder"
    );
}

#[test]
fn un_motif_d_hote_demesure_est_borne() {
    let s = scene();
    *s.hote.etat.borrow_mut() = Standing::Revoked("x".repeat(10_000));
    let denial = s.garde.enforce().unwrap_err();
    assert_eq!(denial.reason.chars().count(), MAX_REASON_CHARS);
    assert_eq!(denial.motif(), "persistent_guard.revoked");
}

// ---------------------------------------------------------------- dans un vrai run

/// Demande `ecrire` une fois, puis conclut.
#[derive(Default)]
struct Demande {
    fait: Cell<bool>,
}

#[async_trait(?Send)]
impl Transport for Demande {
    async fn stream(&self, _: &Request, _: &Cancel, _: Delta) -> Result<Reply, Failure> {
        let calls = if self.fait.replace(true) {
            vec![]
        } else {
            vec![appel(ECRIRE)]
        };
        Ok(Reply {
            usage: None,
            served: None,
            text: if calls.is_empty() {
                "fini".into()
            } else {
                String::new()
            },
            finish: if calls.is_empty() {
                Finish::Stop
            } else {
                Finish::Tools
            },
            calls,
        })
    }
}

/// Un run complet du harnais sur la garde. Rend le nombre de fois où l'outil a été atteint.
fn run_complet(revoque: bool) -> u32 {
    let s = scene();
    if revoque {
        *s.hote.etat.borrow_mut() = Standing::Revoked("retrait".into());
    }
    let outil = s.outil.clone();
    let harnais = Harness::new(
        "consigne",
        Limits {
            max_relances: 0,
            ..Limits::default()
        },
        Rc::new(Demande::default()),
        Rc::new(s.garde),
        |_| {},
    )
    .with_grants(plafond(&[ECRIRE]));
    block_on(harnais.send("écris"));
    outil.atteint.get()
}

#[test]
fn dans_un_run_reel_une_identite_revoquee_n_atteint_jamais_l_outil() {
    assert_eq!(run_complet(true), 0);
}

#[test]
fn temoin_dans_un_run_reel_une_identite_active_atteint_l_outil() {
    assert_eq!(run_complet(false), 1);
}

#[test]
fn dans_un_run_reel_le_refus_du_harnais_prime_sur_un_accord_interne() {
    let s = scene();
    *s.outil.siennes.borrow_mut() = Some(plafond(&[ECRIRE]));
    let mut deny = Grants::new();
    deny.put(Grant::refused(
        ECRIRE,
        "fixture-owner",
        "action intentionally unavailable",
    ));
    let outil = s.outil.clone();
    let harnais = Harness::new(
        "fixture",
        Limits {
            max_relances: 0,
            ..Limits::default()
        },
        Rc::new(Demande::default()),
        Rc::new(s.garde),
        |_| {},
    )
    .with_grants(deny);
    block_on(harnais.send("run the inert test"));
    assert_eq!(outil.atteint.get(), 0, "the owner declined this action");
}

#[test]
fn une_tache_differee_arrivant_apres_arret_est_annulee_avant_de_rendre_le_ticket() {
    let s = scene();
    *s.outil.couper_en_vol.borrow_mut() = Some(s.coupe.clone());
    let outcome = block_on(s.garde.call(&appel(LANCER)));
    assert_eq!(*s.outil.annules.borrow(), vec!["ticket-1"]);
    assert!(outcome.deferred.is_none());
    assert_eq!(motif(&outcome), "persistent_guard.kill_switch");
    assert_eq!(
        s.garde.report().admitted,
        1,
        "launch itself happened, never deny it happened"
    );
}

struct InterventionApresAnnonce {
    inner: Demande,
    before_first_call: Box<dyn Fn()>,
}
#[async_trait(?Send)]
impl Transport for InterventionApresAnnonce {
    async fn stream(&self, req: &Request, cancel: &Cancel, delta: Delta) -> Result<Reply, Failure> {
        if !self.inner.fait.get() {
            assert!(
                req.tools().iter().any(|spec| spec.name == ECRIRE),
                "tool was advertised before the change"
            );
            (self.before_first_call)();
        }
        self.inner.stream(req, cancel, delta).await
    }
}

#[test]
fn dans_un_run_reel_la_garde_reverifie_apres_lannonce_avant_le_port() {
    for expected in [
        Refusal::IdentityChanged,
        Refusal::TimeBudget,
        Refusal::KillSwitch,
    ] {
        let s = scene_avec(GuardLimits::new(1, 150).unwrap(), plafond(&[ECRIRE]));
        let guard = Rc::new(s.garde);
        let hote = s.hote.clone();
        let horloge = s.horloge.clone();
        let coupe = s.coupe.clone();
        let request = InterventionApresAnnonce {
            inner: Demande::default(),
            before_first_call: Box::new(move || match expected {
                Refusal::IdentityChanged => *hote.identite.borrow_mut() = Some(identite(2)),
                Refusal::TimeBudget => horloge.0.set(1_150.0),
                Refusal::KillSwitch => coupe.trip("arrêt explicite de l’hôte"),
                _ => unreachable!(),
            }),
        };
        let harness = Harness::new(
            "fixture",
            Limits {
                max_relances: 0,
                ..Limits::default()
            },
            Rc::new(request),
            guard.clone(),
            |_| {},
        )
        .with_grants(plafond(&[ECRIRE]));
        block_on(harness.send("run the inert test"));
        let report = guard.report();
        assert_eq!(report.latched.unwrap().refusal, expected);
        assert_eq!(report.admitted, 0);
        assert_eq!(
            s.outil.atteint.get(),
            0,
            "the advertised tool did not acquire an effect"
        );
    }
}

struct CompositeInerte {
    child: Rc<Inerte>,
}
#[async_trait(?Send)]
impl Toolbox for CompositeInerte {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: ECRIRE.into(),
            description: "composition inerte".into(),
            parameters: json!({"type":"object"}),
            parallel_safe: false,
        }]
    }
    fn declarations(&self) -> Vec<Declaration> {
        vec![Declaration::writes(ECRIRE)]
    }
    async fn call(&self, _: &ToolCall) -> Outcome {
        Outcome::failed("contexte absent", "fixture")
    }
    async fn call_with_executor(
        &self,
        _: &ToolCall,
        cancel: &Cancel,
        _: &ToolCallContext<'_>,
        executor: &dyn ToolExecutor,
    ) -> Outcome {
        let mut nested = appel(LANCER);
        nested.id = "child".into();
        executor
            .call(self.child.as_ref(), &nested, cancel)
            .await
            .outcome
    }
}
#[test]
fn dans_un_run_reel_un_composite_ne_peut_pas_utiliser_un_port_enfant_non_garde() {
    let child = Rc::new(Inerte::default());
    let owner = Hote::actif();
    let guard = Rc::new(
        PersistentGuard::bind(
            Rc::new(CompositeInerte {
                child: child.clone(),
            }),
            owner,
            Rc::new(Horloge(Cell::new(1_000.0))),
            KillSwitch::new(),
            HOTE,
            plafond(&[ECRIRE]),
            GuardLimits::new(1, 1_000).unwrap(),
        )
        .unwrap(),
    );
    let harness = Harness::new(
        "fixture",
        Limits {
            max_relances: 0,
            ..Limits::default()
        },
        Rc::new(Demande::default()),
        guard.clone(),
        |_| {},
    )
    .with_grants(plafond(&[ECRIRE, LANCER]));
    block_on(harness.send("run the inert test"));
    assert_eq!(guard.report().admitted, 1);
    assert_eq!(
        child.atteint.get(),
        0,
        "the delegated capability must not bypass the guard's ceiling"
    );
}
