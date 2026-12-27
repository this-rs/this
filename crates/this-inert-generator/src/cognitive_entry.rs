//! Entrée cognitive branchée sur le VRAI générateur (feature `harness`).
//!
//! Direction des dépendances : ce crate dépend de `this-harness` ; `this-harness` ne connaît
//! jamais ce crate. L'hôte construit cette entrée et la branche avec
//! `Harness::with_turn_entry`. Le modèle ne reçoit aucun outil de substitution.
//!
//! Trois chemins, chacun avec des compteurs distincts :
//! - salut : chemin léger, UNE entrée moteur, aucun effet, aucun modèle ;
//! - `Commande::Prevoir` : prévision par `PortSimulator::simulate` (le générateur `generate`),
//!   aucun effet ;
//! - `Commande::Appliquer` : exige un permis de réveil appartenant à la portée ; passe par
//!   `Journal::run_guarded`, donc par le même pipeline que `PortTrialTool`.
//!
//! La commande est TYPÉE, produite par la reconnaissance de l'HÔTE (jamais par le modèle).
//! Par défaut la reconnaissance lit un format préfixé JSON (tests) ; l'hôte la remplace par
//! [`GeneratorEntry::avec_reconnaissance`].
//!
//! `appels` compte les entrées dans le moteur. `effets` compte les actions réellement
//! appliquées (`PortSimulator::applied`). Les deux ne sont jamais confondus.

use std::{cell::Cell, rc::Rc};

use async_trait::async_trait;
use this_harness::{
    Clock, TurnEntry,
    durable::RecoveryStore,
    entry::{Entry, REPONSE_SALUTATION, TurnInput, est_salutation},
    persistent_wake::WakePermit,
    pre_action::{ExperienceScope, Journal, Run, Simulator},
};

use crate::{Spec, harness::PortSimulator};

pub const PREFIXE_PREVISION: &str = "prevoir ";
pub const PREFIXE_APPLIQUER: &str = "appliquer ";

/// Ce que le moteur a fait : `appels` (entrées dans le moteur), `effets` (actions appliquées).
#[derive(Debug, Default)]
pub struct Ledger {
    appels: Cell<u32>,
    effets: Cell<u32>,
}

impl Ledger {
    pub fn appels(&self) -> u32 {
        self.appels.get()
    }
    pub fn effets(&self) -> u32 {
        self.effets.get()
    }
}

/// Une commande DÉJÀ typée par l'hôte. Le modèle ne la produit jamais.
#[derive(Clone, Debug)]
pub enum Commande {
    Prevoir(Spec),
    Appliquer(Spec),
}

/// Reconnaissance hôte : texte de la personne -> commande typée, ou `None` (tour normal).
pub type Reconnaissance = Rc<dyn Fn(&str) -> Option<Commande>>;

fn spec_de(texte: &str) -> Option<Spec> {
    serde_json::from_str::<Spec>(texte).ok()
}

/// Reconnaissance par défaut : le format préfixé JSON, utile aux tests.
pub fn reconnaissance_prefixee(question: &str) -> Option<Commande> {
    let q = question.trim();
    if let Some(json) = q.strip_prefix(PREFIXE_PREVISION) {
        return spec_de(json).map(Commande::Prevoir);
    }
    if let Some(json) = q.strip_prefix(PREFIXE_APPLIQUER) {
        return spec_de(json).map(Commande::Appliquer);
    }
    None
}

pub struct GeneratorEntry<S: RecoveryStore> {
    store: Rc<S>,
    scope: ExperienceScope,
    permit: Option<WakePermit>,
    clock: Rc<dyn Clock>,
    ledger: Rc<Ledger>,
    reconnaitre: Reconnaissance,
}

impl<S: RecoveryStore> GeneratorEntry<S> {
    /// `permit` absent : `Appliquer` refuse avant d'entrer dans le moteur.
    pub fn new(
        store: Rc<S>,
        scope: ExperienceScope,
        permit: Option<WakePermit>,
        clock: Rc<dyn Clock>,
        ledger: Rc<Ledger>,
    ) -> Self {
        Self {
            store,
            scope,
            permit,
            clock,
            ledger,
            reconnaitre: Rc::new(reconnaissance_prefixee),
        }
    }

    /// Remplace la reconnaissance par défaut par celle de l'hôte.
    pub fn avec_reconnaissance(mut self, reconnaitre: Reconnaissance) -> Self {
        self.reconnaitre = reconnaitre;
        self
    }

    fn compte_appel(&self) {
        self.ledger.appels.set(self.ledger.appels.get() + 1);
    }
}

#[async_trait(?Send)]
impl<S: RecoveryStore> TurnEntry for GeneratorEntry<S> {
    async fn enter(&self, input: &TurnInput) -> Entry {
        // Une notice (rapport d'un travail lancé) n'est jamais une demande : elle n'entre pas
        // dans le moteur, quel que soit son texte.
        if input.is_notice() {
            return Entry::Model;
        }
        let question = input.question.as_str();
        // Chemin léger : une seule entrée moteur, aucune simulation, aucun effet.
        if est_salutation(question) {
            self.compte_appel();
            return Entry::Answer(REPONSE_SALUTATION.to_string());
        }

        match (self.reconnaitre)(question) {
            None => Entry::Model,

            Some(Commande::Prevoir(spec)) => {
                self.compte_appel();
                // `simulate` est pur : il ne rend qu'une prévision, jamais un effet.
                let sim = PortSimulator::new(spec.revision);
                match sim.simulate(&spec) {
                    Ok((_, prevision)) => Entry::Answer(format!(
                        "Prévision (aucun effet) : action {}, utilité {}, {} tick(s).",
                        prevision.action, prevision.measure.utility, prevision.measure.ticks
                    )),
                    Err(_) => Entry::Refuse("prévision refusée par le générateur".into()),
                }
            }

            Some(Commande::Appliquer(spec)) => {
                // Refus AVANT le moteur : sans permis, ou permis d'une autre portée/expiré.
                let Some(permit) = self.permit.as_ref() else {
                    return Entry::Refuse("permis de réveil absent : aucune action".into());
                };
                let autorise = || {
                    self.scope.owns_wake(permit)
                        && permit.remaining_ms(self.clock.as_ref()).is_some()
                };
                if !autorise() {
                    return Entry::Refuse("permis expiré ou d'une autre conversation".into());
                }
                self.compte_appel();
                let mut sim = PortSimulator::new(spec.revision);
                let resultat = Journal::from_host(self.store.as_ref(), &self.scope)
                    .run_guarded(permit.dedup(), &mut sim, &spec, autorise)
                    .await;
                // Le simulateur est neuf à chaque commande : ses effets s'ajoutent aux précédents.
                self.ledger
                    .effets
                    .set(self.ledger.effets.get() + sim.applied() as u32);
                match resultat {
                    Ok(Run::Rejected(_)) => Entry::Refuse("aucune action simulée admise".into()),
                    Ok(Run::Lived(_)) => Entry::Answer(format!(
                        "Action appliquée (effet inerte) : {} reçu(s).",
                        sim.applied()
                    )),
                    Err(_) => Entry::Refuse("expérience non confirmée".into()),
                }
            }
        }
    }
}
