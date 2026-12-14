//! Implémentation **mémoire** de tous les stores : un seul verrou, donc chaque écriture est
//! atomique. Pour les tests et les démonstrations ; rien n'est persisté.

use crate::challenge::{Challenge, ChallengeId, TicketInscription};
use crate::conditions::{Abonnement, Acceptation, Consentement, Finalite, VersionConditions};
use crate::entites::{
    Appareil, AppareilId, Compte, CompteId, Identifiant, IdentiteRattachee, TypeIdentite,
};
use crate::normalisation::IdentifiantNormalise;
use crate::profil::Profil;
use crate::store::{
    StoreAppareils, StoreComptes, StoreConditions, StoreIdentites, StoreProfils, StoreVerification,
};
use crate::{Erreur, Resultat};
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

#[derive(Debug, Default)]
struct Etat {
    comptes: BTreeMap<CompteId, Compte>,
    /// pseudo → compte (index d'unicité).
    pseudos: BTreeMap<String, CompteId>,
    identifiants: BTreeMap<IdentifiantNormalise, Identifiant>,
    appareils: BTreeMap<AppareilId, Appareil>,
    identites: BTreeMap<(TypeIdentite, String), IdentiteRattachee>,
    challenges: BTreeMap<ChallengeId, Challenge>,
    tickets: BTreeMap<String, TicketInscription>,
    profils: BTreeMap<CompteId, (Profil, u64)>,
    conditions: BTreeMap<(Option<String>, u32), VersionConditions>,
    acceptations: BTreeMap<(CompteId, Option<String>, u32), Acceptation>,
    consentements: BTreeMap<(CompteId, Finalite), Consentement>,
    abonnements: BTreeMap<(CompteId, String), Abonnement>,
}

/// Les stores en mémoire.
#[derive(Debug, Default)]
pub struct Memoire(Mutex<Etat>);

impl Memoire {
    pub fn new() -> Self {
        Self::default()
    }

    fn etat(&self) -> Resultat<MutexGuard<'_, Etat>> {
        self.0
            .lock()
            .map_err(|_| Erreur::Stockage("verrou empoisonné".into()))
    }
}

impl StoreComptes for Memoire {
    fn creer_compte(&self, compte: &Compte, identifiant: &Identifiant) -> Resultat<()> {
        let mut e = self.etat()?;
        if e.pseudos.contains_key(&compte.pseudo) {
            return Err(Erreur::PseudoPris);
        }
        if e.identifiants.contains_key(&identifiant.valeur) {
            return Err(Erreur::IdentifiantPris);
        }
        e.pseudos.insert(compte.pseudo.clone(), compte.id);
        e.comptes.insert(compte.id, compte.clone());
        e.identifiants
            .insert(identifiant.valeur.clone(), identifiant.clone());
        Ok(())
    }

    fn compte(&self, id: CompteId) -> Resultat<Option<Compte>> {
        Ok(self.etat()?.comptes.get(&id).cloned())
    }

    fn compte_par_pseudo(&self, pseudo: &str) -> Resultat<Option<Compte>> {
        let e = self.etat()?;
        Ok(e.pseudos
            .get(pseudo)
            .and_then(|id| e.comptes.get(id))
            .cloned())
    }

    fn maj_compte(&self, compte: &Compte) -> Resultat<()> {
        let mut e = self.etat()?;
        let ancien = e
            .comptes
            .get(&compte.id)
            .map(|c| c.pseudo.clone())
            .ok_or(Erreur::CompteInconnu)?;
        if ancien != compte.pseudo {
            if e.pseudos.contains_key(&compte.pseudo) {
                return Err(Erreur::PseudoPris);
            }
            e.pseudos.remove(&ancien);
            e.pseudos.insert(compte.pseudo.clone(), compte.id);
        }
        e.comptes.insert(compte.id, compte.clone());
        Ok(())
    }

    fn identifiant(&self, valeur: &IdentifiantNormalise) -> Resultat<Option<Identifiant>> {
        Ok(self.etat()?.identifiants.get(valeur).cloned())
    }

    fn ajouter_identifiant(&self, identifiant: &Identifiant) -> Resultat<()> {
        let mut e = self.etat()?;
        if !e.comptes.contains_key(&identifiant.compte) {
            return Err(Erreur::CompteInconnu);
        }
        if e.identifiants.contains_key(&identifiant.valeur) {
            return Err(Erreur::IdentifiantPris);
        }
        e.identifiants
            .insert(identifiant.valeur.clone(), identifiant.clone());
        Ok(())
    }

    fn identifiants_du_compte(&self, compte: CompteId) -> Resultat<Vec<Identifiant>> {
        Ok(self
            .etat()?
            .identifiants
            .values()
            .filter(|i| i.compte == compte)
            .cloned()
            .collect())
    }
}

impl StoreAppareils for Memoire {
    fn ajouter_appareil(&self, appareil: &Appareil) -> Resultat<Appareil> {
        let mut e = self.etat()?;
        if let Some(existant) = e.appareils.get(&appareil.id) {
            // L'id dérive de 8 octets de la clé : on compare la clé entière.
            return if existant.compte == appareil.compte && existant.cle == appareil.cle {
                Ok(existant.clone())
            } else {
                Err(Erreur::AppareilDejaLie)
            };
        }
        e.appareils.insert(appareil.id.clone(), appareil.clone());
        Ok(appareil.clone())
    }

    fn appareil(&self, id: &AppareilId) -> Resultat<Option<Appareil>> {
        Ok(self.etat()?.appareils.get(id).cloned())
    }

    fn appareils_du_compte(&self, compte: CompteId) -> Resultat<Vec<Appareil>> {
        Ok(self
            .etat()?
            .appareils
            .values()
            .filter(|a| a.compte == compte)
            .cloned()
            .collect())
    }

    fn modifier_appareil(
        &self,
        id: &AppareilId,
        maj: &mut dyn FnMut(&mut Appareil),
    ) -> Resultat<()> {
        let mut e = self.etat()?;
        let a = e.appareils.get_mut(id).ok_or(Erreur::AppareilInconnu)?;
        maj(a);
        Ok(())
    }
}

impl StoreIdentites for Memoire {
    fn rattacher(&self, identite: &IdentiteRattachee) -> Resultat<IdentiteRattachee> {
        let mut e = self.etat()?;
        let cle = (identite.kind, identite.sujet.clone());
        if let Some(existante) = e.identites.get(&cle) {
            return if existante.compte == identite.compte {
                Ok(existante.clone())
            } else {
                Err(Erreur::IdentiteDejaRattachee)
            };
        }
        e.identites.insert(cle, identite.clone());
        Ok(identite.clone())
    }

    fn identite(&self, kind: TypeIdentite, sujet: &str) -> Resultat<Option<IdentiteRattachee>> {
        Ok(self
            .etat()?
            .identites
            .get(&(kind, sujet.to_string()))
            .cloned())
    }

    fn identites_du_compte(&self, compte: CompteId) -> Resultat<Vec<IdentiteRattachee>> {
        Ok(self
            .etat()?
            .identites
            .values()
            .filter(|i| i.compte == compte)
            .cloned()
            .collect())
    }
}

impl StoreVerification for Memoire {
    fn inserer_challenge(&self, challenge: &Challenge) -> Resultat<()> {
        self.etat()?
            .challenges
            .insert(challenge.id.clone(), challenge.clone());
        Ok(())
    }

    fn modifier_challenge(
        &self,
        id: &ChallengeId,
        maj: &mut dyn FnMut(&mut Challenge),
    ) -> Resultat<()> {
        let mut e = self.etat()?;
        let c = e.challenges.get_mut(id).ok_or(Erreur::ChallengeInconnu)?;
        maj(c);
        Ok(())
    }

    fn inserer_ticket(&self, ticket: &TicketInscription) -> Resultat<()> {
        self.etat()?
            .tickets
            .insert(ticket.hache.clone(), ticket.clone());
        Ok(())
    }

    fn ticket(&self, hache: &str) -> Resultat<Option<TicketInscription>> {
        Ok(self.etat()?.tickets.get(hache).cloned())
    }

    fn modifier_ticket(
        &self,
        hache: &str,
        maj: &mut dyn FnMut(&mut TicketInscription),
    ) -> Resultat<()> {
        let mut e = self.etat()?;
        let t = e.tickets.get_mut(hache).ok_or(Erreur::TicketInconnu)?;
        maj(t);
        Ok(())
    }
}

impl StoreProfils for Memoire {
    fn profil(&self, compte: CompteId) -> Resultat<Option<(Profil, u64)>> {
        Ok(self.etat()?.profils.get(&compte).cloned())
    }

    fn ecrire_profil(
        &self,
        compte: CompteId,
        profil: &Profil,
        attendue: Option<u64>,
    ) -> Resultat<u64> {
        let mut e = self.etat()?;
        let actuelle = e.profils.get(&compte).map(|(_, r)| *r);
        if actuelle != attendue {
            return Err(Erreur::ConflitVersion { attendue, actuelle });
        }
        let suivante = actuelle.map_or(1, |r| r + 1);
        e.profils.insert(compte, (profil.clone(), suivante));
        Ok(suivante)
    }
}

impl StoreConditions for Memoire {
    fn publier_conditions(&self, v: &VersionConditions) -> Resultat<()> {
        let mut e = self.etat()?;
        let cle = (v.service.clone(), v.version);
        if e.conditions.contains_key(&cle) {
            return Err(Erreur::ConditionsDejaPubliees);
        }
        e.conditions.insert(cle, v.clone());
        Ok(())
    }

    fn versions_conditions(&self) -> Resultat<Vec<VersionConditions>> {
        Ok(self.etat()?.conditions.values().cloned().collect())
    }

    fn accepter_conditions(&self, a: &Acceptation) -> Resultat<()> {
        let mut e = self.etat()?;
        e.acceptations
            .entry((a.compte, a.service.clone(), a.version))
            .or_insert_with(|| a.clone());
        Ok(())
    }

    fn acceptations_du_compte(&self, compte: CompteId) -> Resultat<Vec<Acceptation>> {
        Ok(self
            .etat()?
            .acceptations
            .values()
            .filter(|a| a.compte == compte)
            .cloned()
            .collect())
    }

    fn poser_consentement(&self, c: &Consentement) -> Resultat<()> {
        self.etat()?
            .consentements
            .insert((c.compte, c.finalite), c.clone());
        Ok(())
    }

    fn consentements_du_compte(&self, compte: CompteId) -> Resultat<Vec<Consentement>> {
        Ok(self
            .etat()?
            .consentements
            .values()
            .filter(|c| c.compte == compte)
            .cloned()
            .collect())
    }

    fn poser_abonnement(&self, a: &Abonnement) -> Resultat<()> {
        self.etat()?
            .abonnements
            .insert((a.compte, a.service.clone()), a.clone());
        Ok(())
    }

    fn abonnement(&self, compte: CompteId, service: &str) -> Resultat<Option<Abonnement>> {
        Ok(self
            .etat()?
            .abonnements
            .get(&(compte, service.to_string()))
            .cloned())
    }

    fn abonnements_du_compte(&self, compte: CompteId) -> Resultat<Vec<Abonnement>> {
        Ok(self
            .etat()?
            .abonnements
            .values()
            .filter(|a| a.compte == compte)
            .cloned()
            .collect())
    }
}
