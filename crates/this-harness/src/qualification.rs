//! **Contrat nommé des six paires** : proposition / fait, tentative / réussite,
//! intention / action, erreur / observation, décision / preuve, répétition /
//! expérience.
//!
//! Chaque paire est lue sur un point de passage qui existe déjà — jamais sur un mot :
//! [`Decision`] (`chosen`, `used`), [`Learning::settle`](crate::routing::Learning::settle)
//! (paire réellement servie, [`Stop`], code), [`Cycle`] d'attribution, [`Verdict`] des
//! étapes. Une paire est [`Fondement::Propose`] tant que le fait qui la prouve n'est pas
//! DISPONIBLE ; elle ne devient [`Fondement::Atteste`] que par une [`Preuve`] nommée.
//!
//! Bornes (testées) :
//! - [`Stop::Done`] seul n'atteste ni la qualité ni la réussite : c'est un arrêt, pas un fait ;
//! - une paire prévue n'est jamais « servie » sans la paire que le transport a rendue ;
//! - une révision durable ([`Qualification::autorise_revision`]) exige la provenance
//!   courante ET l'action attestée ; la QUALITÉ ([`Qualification::qualite_attestee`])
//!   exige en plus le verdict et la confirmation — deux autorisations distinctes ;
//! - une répétition (rejeu d'un même K) n'est jamais une expérience nouvelle.

use this_agent::Stop;
use this_agent::evidence::Verdict;

use crate::attribution::{Attribution, Cycle, Etat, Resultat};
use crate::routing::same_pair;
use crate::routing::{Decision, Pick};

/// Version du contrat : une qualification d'une autre version n'autorise rien.
pub const VERSION: u32 = 1;

/// D'où vient la qualification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origine {
    /// Calculée par le harnais à partir de ses propres points de passage.
    Harnais,
    /// Relue d'un support (graphe, journal) : à re-vérifier avant de s'y fier.
    Relue,
}

/// Provenance et version d'une qualification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Provenance {
    pub version: u32,
    pub decision_id: u128,
    pub origine: Origine,
}

/// Le fait qui prouve une paire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preuve {
    /// Le tour est parti sur la paire décidée (`Decision::used` = `chosen`).
    PaireEngagee,
    /// Le transport a rendu la paire demandée (`served`).
    PaireServie,
    /// L'erreur est accompagnée d'un code observé.
    CodeObserve,
    /// Le verdict des étapes est [`Verdict::Proven`].
    VerdictProven,
    /// Le cycle d'attribution est `Confirme` avec un résultat `Succes`.
    CycleConfirme,
    /// Au moins deux observations DISTINCTES (K différents) concordent.
    ObservationsDistinctes,
}

/// État d'une paire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fondement {
    /// Proposition seule : le fait n'est pas disponible.
    Propose,
    /// Le fait est disponible, nommé.
    Atteste(Preuve),
    /// La paire n'a pas d'objet sur ce tour (pas d'erreur à observer).
    SansObjet,
}

impl Fondement {
    pub fn est_atteste(&self) -> bool {
        matches!(self, Fondement::Atteste(_))
    }
}

/// Une observation d'un K, avec sa provenance (le périmètre où elle a été faite).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObservationVue {
    /// L'identité K de la décision observée.
    pub k: u128,
    /// Le périmètre (conversation, domaine) de cette observation.
    pub perimetre: String,
    /// L'observation concorde avec la décision qualifiée.
    pub concorde: bool,
}

/// Ce que le harnais sait au règlement d'une décision. Les champs sont privés : un
/// cycle, un verdict ou des observations ne s'ajoutent que par les méthodes qui les
/// rattachent à CETTE décision.
#[derive(Clone, Debug)]
pub struct Entrees<'a> {
    decision_id: u128,
    prevue: Option<&'a Pick>,
    engagee: Option<&'a Pick>,
    /// La décision a été appliquée (`Decision::applied`) — pas consultative.
    appliquee: bool,
    servie: Option<&'a Pick>,
    /// Une RÉPONSE réussie a nommé le modèle demandé (preuve de la session), distincte du
    /// signal de disponibilité et de l'arrêt.
    reponse_attestee: bool,
    /// La fin de l'objectif est ATTRIBUÉE à la paire décidée (récompense). Faux sur un
    /// objectif MIXTE (le repli après quota a conclu) : l'observation de la paire
    /// initiale reste, mais rien n'est crédité, qualifié ni révisé.
    objectif_attribue: bool,
    stop: &'a Stop,
    code: Option<&'a str>,
    verdict: Option<Verdict>,
    cycle: Option<&'a Cycle>,
    observations_distinctes: usize,
}

impl<'a> Entrees<'a> {
    /// Entrées minimales depuis le chemin `record`/`settle` : aucun verdict, cycle ni
    /// répétition n'est supposé.
    pub fn depuis(
        decision: &'a Decision,
        servie: Option<&'a Pick>,
        stop: &'a Stop,
        code: Option<&'a str>,
    ) -> Self {
        Self {
            decision_id: decision.id,
            prevue: decision.chosen.as_ref(),
            engagee: decision.used.as_ref(),
            appliquee: decision.applied,
            servie,
            reponse_attestee: false,
            objectif_attribue: false,
            stop,
            code,
            verdict: None,
            cycle: None,
            observations_distinctes: 0,
        }
    }

    /// La session (ou l'appelant qui l'atteste) dit qu'une réponse réussie a nommé la paire
    /// demandée. Sans cela, une paire « servie » au sens de la disponibilité (erreur du
    /// moteur comprise) n'atteste pas l'action.
    pub(crate) fn avec_reponse_attestee(mut self, attestee: bool) -> Self {
        self.reponse_attestee = attestee;
        self
    }

    /// La fin de l'objectif est ATTRIBUÉE à la paire décidée. Faux = objectif mixte :
    /// l'observation de la paire initiale survit, mais aucune révision n'est ouverte.
    pub(crate) fn avec_objectif_attribue(mut self, attribue: bool) -> Self {
        self.objectif_attribue = attribue;
        self
    }

    /// Rattache le cycle d'attribution de CETTE décision, retrouvé par son identité :
    /// le cycle d'une autre décision n'est pas acceptable.
    pub fn avec_attribution(mut self, attribution: &'a Attribution) -> Self {
        self.cycle = attribution.etat(self.decision_id);
        self
    }

    /// Rattache le verdict du run que le harnais règle AVEC cette décision. Réservé au
    /// crate : la seule jonction est `session.rs` → [`TurnRouter::settle_run`](crate::routing::TurnRouter::settle_run),
    /// où le verdict du run et la décision ouverte sont réglés ensemble. Le K d'une décision
    /// n'est pas un identifiant de run : aucun verdict ne se rattache de l'extérieur, un
    /// verdict étranger n'a donc aucun chemin.
    pub(crate) fn avec_verdict_du_run_regle(mut self, verdict: Verdict) -> Self {
        self.verdict = Some(verdict);
        self
    }

    /// Rattache les observations connues d'un périmètre. Ne comptent que les K
    /// DISTINCTS, du même périmètre, concordants, dont celui de la décision qualifiée :
    /// un rejeu du même K, ou un autre périmètre, n'ajoute rien.
    pub fn avec_observations(mut self, perimetre: &str, vues: &[ObservationVue]) -> Self {
        self.observations_distinctes = k_distincts(self.decision_id, perimetre, vues);
        self
    }
}

/// Les six paires d'un règlement, avec leur provenance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Qualification {
    pub provenance: Provenance,
    /// La fin de l'objectif est attribuée à la paire décidée. Faux = objectif mixte :
    /// aucune révision n'est ouverte, même si la paire initiale a bien servi.
    pub objectif_attribue: bool,
    pub hypothese_fait: Fondement,
    pub tentative_reussite: Fondement,
    pub intention_action: Fondement,
    pub erreur_observation: Fondement,
    pub decision_preuve: Fondement,
    pub repetition_experience: Fondement,
}

fn meme(a: Option<&Pick>, b: Option<&Pick>) -> bool {
    matches!((a, b), (Some(a), Some(b)) if same_pair(a, b))
}

fn cycle_reussi(c: &Cycle) -> bool {
    c.etat == Etat::Confirme
        && c.observation
            .as_ref()
            .is_some_and(|o| o.resultat == Resultat::Succes)
}

/// Nombre de K DISTINCTS qui attestent l'expérience : même périmètre, concordants, sans
/// contradiction, dont celui de la décision qualifiée (sinon 0).
fn k_distincts(decision_id: u128, perimetre: &str, vues: &[ObservationVue]) -> usize {
    let du_perimetre = || vues.iter().filter(|v| v.perimetre == perimetre);
    let mut ks: Vec<u128> = du_perimetre()
        .filter(|v| v.concorde)
        .map(|v| v.k)
        .filter(|k| !du_perimetre().any(|v| v.k == *k && !v.concorde))
        .collect();
    ks.sort_unstable();
    ks.dedup();
    if ks.contains(&decision_id) {
        ks.len()
    } else {
        0
    }
}

/// Qualifie un règlement : lit les six paires sur les faits disponibles.
pub fn qualifier(e: &Entrees<'_>) -> Qualification {
    // Appliquée ET engagée : `chosen == used` seul ne suffit pas (mode consultatif).
    let hypothese_fait = if e.appliquee && meme(e.prevue, e.engagee) {
        Fondement::Atteste(Preuve::PaireEngagee)
    } else {
        Fondement::Propose
    };
    // L'ACTION exige une réponse réussie qui a nommé la paire (`reponse_attestee`), pas un arrêt :
    // une erreur du moteur (HTTP 500) compte comme joint pour la disponibilité mais n'atteste
    // rien ; à l'inverse, un échec ULTÉRIEUR (outil, limite, annulation) n'efface pas une
    // réponse déjà attestée. La réussite, elle, reste portée par le cycle et le verdict.
    let intention_action = if e.reponse_attestee && meme(e.prevue, e.servie) {
        Fondement::Atteste(Preuve::PaireServie)
    } else {
        Fondement::Propose
    };
    let tentative_reussite = match e.cycle {
        Some(c) if cycle_reussi(c) => Fondement::Atteste(Preuve::CycleConfirme),
        _ => Fondement::Propose,
    };
    let erreur_observation = match e.stop {
        Stop::Failed(_) | Stop::Refused(_) if e.code.is_some() => {
            Fondement::Atteste(Preuve::CodeObserve)
        }
        Stop::Failed(_) | Stop::Refused(_) => Fondement::Propose,
        _ => Fondement::SansObjet,
    };
    // `Stop::Done` n'entre PAS ici : seul le verdict des étapes prouve.
    let decision_preuve = if e.verdict == Some(Verdict::Proven) {
        Fondement::Atteste(Preuve::VerdictProven)
    } else {
        Fondement::Propose
    };
    let repetition_experience = if e.observations_distinctes >= 2 {
        Fondement::Atteste(Preuve::ObservationsDistinctes)
    } else {
        Fondement::Propose
    };
    Qualification {
        provenance: Provenance {
            version: VERSION,
            decision_id: e.decision_id,
            origine: Origine::Harnais,
        },
        objectif_attribue: e.objectif_attribue,
        hypothese_fait,
        tentative_reussite,
        intention_action,
        erreur_observation,
        decision_preuve,
        repetition_experience,
    }
}

impl Qualification {
    /// L'autorité d'attribution, APRÈS avoir publié l'effet, complète la qualification avec
    /// le cycle de CETTE décision (retrouvé par son identité). Réussite confirmée seulement :
    /// absent, ouvert, abandonné, confirmé en échec ou d'une autre décision → inchangé.
    /// Une qualification non courante n'est jamais promue.
    pub fn confirmee_par(mut self, attribution: &Attribution) -> Self {
        if self.courante()
            && attribution
                .etat(self.provenance.decision_id)
                .is_some_and(cycle_reussi)
        {
            self.tentative_reussite = Fondement::Atteste(Preuve::CycleConfirme);
        }
        self
    }

    /// L'autorité d'observations complète la paire répétition / expérience avec les
    /// observations connues d'UN périmètre (voir [`ObservationVue`]). Un rejeu du même K,
    /// un K contradictoire, un autre périmètre ou l'absence du K de la décision : inchangé.
    pub fn repetee_par(mut self, perimetre: &str, vues: &[ObservationVue]) -> Self {
        if self.courante() && k_distincts(self.provenance.decision_id, perimetre, vues) >= 2 {
            self.repetition_experience = Fondement::Atteste(Preuve::ObservationsDistinctes);
        }
        self
    }

    /// La qualification d'une décision réglée SANS ses faits (abandonnée, réparée après
    /// délai, jamais finalisée) : tout reste proposé, rien n'est autorisé.
    pub fn sans_fait(decision_id: u128) -> Self {
        Self {
            provenance: Provenance {
                version: VERSION,
                decision_id,
                origine: Origine::Harnais,
            },
            objectif_attribue: false,
            hypothese_fait: Fondement::Propose,
            tentative_reussite: Fondement::Propose,
            intention_action: Fondement::Propose,
            erreur_observation: Fondement::SansObjet,
            decision_preuve: Fondement::Propose,
            repetition_experience: Fondement::Propose,
        }
    }

    /// Une qualification d'une autre version, ou relue d'un support, n'autorise rien
    /// sans re-vérification.
    pub fn courante(&self) -> bool {
        self.provenance.version == VERSION && self.provenance.origine == Origine::Harnais
    }

    /// Une révision DURABLE est autorisée : la paire décidée est celle sur laquelle le
    /// tour est parti ET celle que le transport a servie. Rien d'autre (ni `Done`, ni
    /// un verdict) n'y suffit ou n'y est requis : la révision enregistre la trace d'un
    /// tour servi, pas un jugement de qualité.
    pub fn autorise_revision(&self) -> bool {
        self.courante()
            && self.objectif_attribue
            && self.hypothese_fait.est_atteste()
            && self.intention_action.est_atteste()
    }

    /// La QUALITÉ du tour est attestée : verdict prouvé ET cycle confirmé en succès.
    pub fn qualite_attestee(&self) -> bool {
        self.autorise_revision()
            && self.decision_preuve.est_atteste()
            && self.tentative_reussite.est_atteste()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attribution::{Definition, Observation};

    fn p(a: &str, m: &str) -> Pick {
        Pick {
            provider_id: a.into(),
            model: m.into(),
        }
    }

    fn base<'a>(prevue: &'a Pick, servie: Option<&'a Pick>, stop: &'a Stop) -> Entrees<'a> {
        Entrees {
            decision_id: 7,
            prevue: Some(prevue),
            engagee: Some(prevue),
            appliquee: true,
            servie,
            reponse_attestee: true,
            objectif_attribue: true,
            stop,
            code: None,
            verdict: None,
            cycle: None,
            observations_distinctes: 0,
        }
    }

    #[test]
    fn done_seul_n_atteste_ni_la_qualite_ni_la_reussite() {
        let a = p("a", "m1");
        let q = qualifier(&base(&a, Some(&a), &Stop::Done));
        assert!(q.autorise_revision(), "paire servie : trace révisable");
        assert!(!q.qualite_attestee(), "Done seul n'est pas la qualité");
        assert_eq!(q.decision_preuve, Fondement::Propose);
        assert_eq!(q.tentative_reussite, Fondement::Propose);
    }

    #[test]
    fn l_intention_n_est_pas_l_action_sans_paire_servie() {
        let a = p("a", "m1");
        let autre = p("b", "m2");
        let rien = qualifier(&base(&a, None, &Stop::Done));
        assert_eq!(rien.intention_action, Fondement::Propose);
        assert!(!rien.autorise_revision());
        let diverge = qualifier(&base(&a, Some(&autre), &Stop::Done));
        assert_eq!(diverge.intention_action, Fondement::Propose);
        assert!(!diverge.autorise_revision());
    }

    fn cycle_confirme(att: &mut Attribution, id: u128, res: Resultat) {
        att.record(
            id,
            Definition {
                identite: None,
                prevue: None,
                servie: None,
            },
        );
        att.recevoir(
            id,
            Observation {
                fournisseur: "a".into(),
                modele: "m1".into(),
                resultat: res,
            },
        );
        let t = att.reserver(id).expect("tentative");
        assert!(att.confirmer(id, t));
    }

    #[test]
    fn la_qualite_exige_verdict_du_run_et_cycle_de_la_decision() {
        let a = p("a", "m1");
        let mut att = Attribution::new();
        cycle_confirme(&mut att, 7, Resultat::Succes);
        cycle_confirme(&mut att, 8, Resultat::Succes);
        // Positif : verdict du MÊME run + cycle de CETTE décision confirmé en succès.
        let q = qualifier(
            &base(&a, Some(&a), &Stop::Done)
                .avec_attribution(&att)
                .avec_verdict_du_run_regle(Verdict::Proven),
        );
        assert!(q.qualite_attestee());
        // Verdict non prouvé du run réglé : pas une preuve.
        let q = qualifier(
            &base(&a, Some(&a), &Stop::Done)
                .avec_attribution(&att)
                .avec_verdict_du_run_regle(Verdict::Unverified),
        );
        assert_eq!(q.decision_preuve, Fondement::Propose);
        assert!(!q.qualite_attestee());
        // Cycle d'une autre décision (9 absent) : jamais retrouvé, jamais prêté.
        let mut e = base(&a, Some(&a), &Stop::Done);
        e.decision_id = 9;
        let q = qualifier(
            &e.avec_attribution(&att)
                .avec_verdict_du_run_regle(Verdict::Proven),
        );
        assert_eq!(q.tentative_reussite, Fondement::Propose);
        // Cycle confirmé en ÉCHEC : pas une réussite.
        let mut att2 = Attribution::new();
        cycle_confirme(&mut att2, 7, Resultat::Echec);
        let q = qualifier(&base(&a, Some(&a), &Stop::Done).avec_attribution(&att2));
        assert_eq!(q.tentative_reussite, Fondement::Propose);
    }

    #[test]
    fn le_mode_consultatif_n_est_pas_une_decision_appliquee() {
        let a = p("a", "m1");
        let mut e = base(&a, Some(&a), &Stop::Done);
        e.appliquee = false; // Shadow : même paire par défaut que le choix
        let q = qualifier(&e);
        assert_eq!(q.hypothese_fait, Fondement::Propose);
        assert!(!q.autorise_revision());
    }

    #[test]
    fn l_action_repose_sur_la_reponse_attestee_pas_sur_l_arret() {
        let a = p("a", "m1");
        for stop in [
            Stop::Failed("outil".into()),
            Stop::Refused("non".into()),
            Stop::Cancelled,
            Stop::Interrupted,
            Stop::Budget,
        ] {
            // Une réponse a nommé la paire AVANT l'échec : l'action a eu lieu, la réussite non.
            let q = qualifier(&base(&a, Some(&a), &stop));
            assert!(q.intention_action.est_atteste(), "{stop:?}");
            assert!(!q.qualite_attestee(), "{stop:?}");
            // Sans réponse attestée (erreur du moteur : « joint » mais rien nommé) : proposée.
            let mut e = base(&a, Some(&a), &stop);
            e.reponse_attestee = false;
            let q = qualifier(&e);
            assert_eq!(q.intention_action, Fondement::Propose, "{stop:?}");
            assert!(!q.autorise_revision(), "{stop:?}");
        }
    }

    #[test]
    fn une_erreur_sans_code_reste_une_proposition() {
        let a = p("a", "m1");
        let stop = Stop::Failed("x".into());
        let sans = qualifier(&base(&a, None, &stop));
        assert_eq!(sans.erreur_observation, Fondement::Propose);
        let mut e = base(&a, None, &stop);
        e.code = Some("E42");
        assert_eq!(
            qualifier(&e).erreur_observation,
            Fondement::Atteste(Preuve::CodeObserve)
        );
        assert_eq!(
            qualifier(&base(&a, Some(&a), &Stop::Done)).erreur_observation,
            Fondement::SansObjet
        );
    }

    #[test]
    fn un_rejeu_ou_un_autre_perimetre_n_est_pas_une_experience_nouvelle() {
        let a = p("a", "m1");
        let v = |k: u128, per: &str, concorde: bool| ObservationVue {
            k,
            perimetre: per.into(),
            concorde,
        };
        let q = |vues: &[ObservationVue]| {
            qualifier(&base(&a, Some(&a), &Stop::Done).avec_observations("c1", vues))
                .repetition_experience
        };
        assert_eq!(q(&[v(7, "c1", true)]), Fondement::Propose);
        // Rejeu du même K : une seule expérience.
        assert_eq!(q(&[v(7, "c1", true), v(7, "c1", true)]), Fondement::Propose);
        // K distinct mais AUTRE périmètre ou discordant : rien.
        assert_eq!(q(&[v(7, "c1", true), v(8, "c2", true)]), Fondement::Propose);
        assert_eq!(
            q(&[v(7, "c1", true), v(8, "c1", false)]),
            Fondement::Propose
        );
        // K distincts, même périmètre, concordants, dont celui de la décision.
        assert!(q(&[v(7, "c1", true), v(8, "c1", true)]).est_atteste());
        // K2 concordant PUIS discordant : contradictoire, exclu avant de compter.
        assert_eq!(
            q(&[v(7, "c1", true), v(8, "c1", true), v(8, "c1", false)]),
            Fondement::Propose
        );
        // Sans le K de la décision qualifiée : les observations d'autrui ne l'attestent pas.
        assert_eq!(q(&[v(8, "c1", true), v(9, "c1", true)]), Fondement::Propose);
    }

    #[test]
    fn l_autorite_complete_le_cycle_de_cette_decision_seulement() {
        let a = p("a", "m1");
        let q0 = qualifier(&base(&a, Some(&a), &Stop::Done));
        assert_eq!(q0.tentative_reussite, Fondement::Propose);
        let mut att = Attribution::new();
        // Cycle ouvert (pas publié) : rien.
        att.record(
            7,
            Definition {
                identite: None,
                prevue: None,
                servie: None,
            },
        );
        assert_eq!(
            q0.confirmee_par(&att).tentative_reussite,
            Fondement::Propose
        );
        // Cycle d'une AUTRE décision confirmé : jamais prêté.
        cycle_confirme(&mut att, 8, Resultat::Succes);
        assert_eq!(
            q0.confirmee_par(&att).tentative_reussite,
            Fondement::Propose
        );
        // Autorité vide (après redémarrage, cycle RAM perdu) : proposé.
        assert_eq!(
            q0.confirmee_par(&Attribution::new()).tentative_reussite,
            Fondement::Propose
        );
        // Cycle de CETTE décision confirmé en succès.
        let mut ok = Attribution::new();
        cycle_confirme(&mut ok, 7, Resultat::Succes);
        assert!(q0.confirmee_par(&ok).tentative_reussite.est_atteste());
        // Qualification non courante : jamais promue.
        let mut etrangere = q0;
        etrangere.provenance.version = VERSION + 1;
        assert_eq!(
            etrangere.confirmee_par(&ok).tentative_reussite,
            Fondement::Propose
        );
    }

    #[test]
    fn l_autorite_d_observations_exclut_rejeu_contradiction_et_autre_perimetre() {
        let a = p("a", "m1");
        let q0 = qualifier(&base(&a, Some(&a), &Stop::Done));
        let v = |k: u128, per: &str, concorde: bool| ObservationVue {
            k,
            perimetre: per.into(),
            concorde,
        };
        let r = |vues: &[ObservationVue]| q0.repetee_par("c1", vues).repetition_experience;
        assert_eq!(r(&[]), Fondement::Propose);
        assert_eq!(r(&[v(7, "c1", true), v(7, "c1", true)]), Fondement::Propose);
        assert_eq!(r(&[v(7, "c1", true), v(8, "c2", true)]), Fondement::Propose);
        assert_eq!(
            r(&[v(7, "c1", true), v(8, "c1", true), v(8, "c1", false)]),
            Fondement::Propose
        );
        assert_eq!(r(&[v(8, "c1", true), v(9, "c1", true)]), Fondement::Propose);
        assert!(r(&[v(7, "c1", true), v(8, "c1", true)]).est_atteste());
    }

    #[test]
    fn une_version_ou_une_origine_etrangere_n_autorise_rien() {
        let a = p("a", "m1");
        let mut q = qualifier(&base(&a, Some(&a), &Stop::Done));
        assert!(q.autorise_revision());
        q.provenance.version = VERSION + 1;
        assert!(!q.autorise_revision());
        q.provenance.version = VERSION;
        q.provenance.origine = Origine::Relue;
        assert!(!q.autorise_revision());
    }
}
