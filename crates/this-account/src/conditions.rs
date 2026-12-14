//! Conditions d'accès à un service : CGU/CGV versionnées, acceptation, état d'abonnement.
//!
//! Domaine **pur** (aucune I/O, aucune horloge). Règles :
//! - une version de conditions est **immuable** une fois publiée (même numéro, même
//!   empreinte) ; un texte modifié est une **nouvelle** version ;
//! - une acceptation vaut pour *un* numéro de version ET *une* empreinte : si le texte
//!   change sous le même numéro, elle ne couvre plus rien ;
//! - une version peut porter un délai de grâce : pendant la grâce l'accès reste ouvert et
//!   la réponse le signale ;
//! - le **paiement** n'est ici qu'un état (`Abonnement`) : aucun fournisseur, aucun
//!   montant, aucune donnée bancaire. Un service `Gratuit` ne le consulte jamais ;
//! - un **consentement** (analyse d'usage, anticipation des besoins, recherche) est
//!   distinct de l'acceptation des conditions et ne conditionne jamais l'accès.

use crate::{CompteId, Instant};
use serde::{Deserialize, Serialize};

/// Nature de l'accès à un service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Tarif {
    #[default]
    Gratuit,
    Payant,
}

/// Une version publiée des conditions. `service = None` : conditions générales de la
/// plateforme ; sinon conditions propres à ce service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionConditions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
    pub version: u32,
    /// Empreinte (hexadécimale) du texte publié ; le texte lui-même vit ailleurs.
    pub empreinte: String,
    pub en_vigueur: Instant,
    /// Jusqu'à cet instant, l'absence d'acceptation de cette version n'ôte pas l'accès.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grace_jusqu: Option<Instant>,
}

/// L'acceptation d'une version par un compte. Ajoutée, jamais modifiée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Acceptation {
    pub compte: CompteId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
    pub version: u32,
    pub empreinte: String,
    pub accepte_le: Instant,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appareil: Option<String>,
}

impl Acceptation {
    /// Couvre `v` : même portée, même numéro ET même empreinte.
    pub fn couvre(&self, v: &VersionConditions) -> bool {
        self.service == v.service && self.version == v.version && self.empreinte == v.empreinte
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EtatAbonnement {
    EnAttente,
    Actif,
    Impaye,
    Resilie,
}

/// L'état d'abonnement d'un compte à un service. Aucun montant, aucun moyen de paiement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Abonnement {
    pub compte: CompteId,
    pub service: String,
    pub etat: EtatAbonnement,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub periode_fin: Option<Instant>,
}

impl Abonnement {
    pub fn est_actif(&self, maintenant: Instant) -> bool {
        self.etat == EtatAbonnement::Actif && self.periode_fin.is_none_or(|f| maintenant < f)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Finalite {
    AnalyseUsage,
    AnticipationBesoins,
    Recherche,
}

impl Finalite {
    pub const TOUTES: [Finalite; 3] = [
        Finalite::AnalyseUsage,
        Finalite::AnticipationBesoins,
        Finalite::Recherche,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Finalite::AnalyseUsage => "analyse_usage",
            Finalite::AnticipationBesoins => "anticipation_besoins",
            Finalite::Recherche => "recherche",
        }
    }

    pub fn depuis_code(s: &str) -> Option<Self> {
        Self::TOUTES.into_iter().find(|f| f.code() == s)
    }
}

/// Le choix d'un compte pour une finalité. Le dernier posé fait foi ; l'historique est
/// gardé par le journal d'audit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Consentement {
    pub compte: CompteId,
    pub finalite: Finalite,
    pub accorde: bool,
    pub date: Instant,
    /// La version des conditions sous laquelle le choix a été fait.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
}

/// Ce que le contrôle d'accès accorde.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "acces", rename_all = "snake_case")]
pub enum Acces {
    Complet,
    /// Accès ouvert, mais une acceptation est attendue avant `jusqu`.
    EnGrace {
        jusqu: Instant,
    },
}

/// Pourquoi l'accès est refusé (deny by default).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "manque", rename_all = "snake_case")]
pub enum ConditionManquante {
    Droit,
    ConditionsNonAcceptees {
        service: Option<String>,
        version: u32,
    },
    AbonnementRequis,
}

/// Décide l'accès. Ordre : droit → conditions (grâce admise) → abonnement si `Payant`
/// (jamais de grâce sur le paiement). `conditions` : les versions en vigueur qui
/// s'appliquent (générale + propre au service) ; `acceptations` : celles du compte.
pub fn verifier_acces(
    tarif: Tarif,
    a_le_droit: bool,
    conditions: &[VersionConditions],
    acceptations: &[Acceptation],
    abonnement: Option<&Abonnement>,
    maintenant: Instant,
) -> Result<Acces, ConditionManquante> {
    if !a_le_droit {
        return Err(ConditionManquante::Droit);
    }
    let mut acces = Acces::Complet;
    for v in conditions {
        if acceptations.iter().any(|a| a.couvre(v)) {
            continue;
        }
        match v.grace_jusqu {
            Some(g) if maintenant < g => {
                // La grâce la plus proche l'emporte.
                acces = match acces {
                    Acces::EnGrace { jusqu } if jusqu <= g => Acces::EnGrace { jusqu },
                    _ => Acces::EnGrace { jusqu: g },
                };
            }
            _ => {
                return Err(ConditionManquante::ConditionsNonAcceptees {
                    service: v.service.clone(),
                    version: v.version,
                });
            }
        }
    }
    if tarif == Tarif::Payant && !abonnement.is_some_and(|a| a.est_actif(maintenant)) {
        return Err(ConditionManquante::AbonnementRequis);
    }
    Ok(acces)
}

/// La version en vigueur à `maintenant` pour une portée : la plus haute déjà entrée en
/// vigueur.
pub fn en_vigueur<'a>(
    versions: &'a [VersionConditions],
    service: Option<&str>,
    maintenant: Instant,
) -> Option<&'a VersionConditions> {
    versions
        .iter()
        .filter(|v| v.service.as_deref() == service && v.en_vigueur <= maintenant)
        .max_by_key(|v| v.version)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compte() -> CompteId {
        CompteId(uuid::Uuid::nil())
    }

    fn v(service: Option<&str>, version: u32, emp: &str, grace: Option<i64>) -> VersionConditions {
        VersionConditions {
            service: service.map(String::from),
            version,
            empreinte: emp.into(),
            en_vigueur: Instant(0),
            grace_jusqu: grace.map(Instant),
        }
    }

    fn acc(service: Option<&str>, version: u32, emp: &str) -> Acceptation {
        Acceptation {
            compte: compte(),
            service: service.map(String::from),
            version,
            empreinte: emp.into(),
            accepte_le: Instant(1),
            appareil: None,
        }
    }

    const T: Instant = Instant(100);

    #[test]
    fn sans_droit_refus_meme_si_tout_est_accepte() {
        let c = [v(None, 1, "a", None)];
        let a = [acc(None, 1, "a")];
        assert_eq!(
            verifier_acces(Tarif::Gratuit, false, &c, &a, None, T),
            Err(ConditionManquante::Droit)
        );
    }

    #[test]
    fn conditions_non_acceptees_refusent() {
        let c = [v(None, 2, "b", None)];
        assert_eq!(
            verifier_acces(Tarif::Gratuit, true, &c, &[], None, T),
            Err(ConditionManquante::ConditionsNonAcceptees {
                service: None,
                version: 2
            })
        );
    }

    #[test]
    fn une_ancienne_version_acceptee_ne_couvre_pas_la_nouvelle() {
        let c = [v(None, 2, "b", None)];
        let a = [acc(None, 1, "a")];
        assert!(verifier_acces(Tarif::Gratuit, true, &c, &a, None, T).is_err());
    }

    #[test]
    fn meme_numero_autre_empreinte_ne_couvre_pas() {
        let c = [v(None, 1, "modifie", None)];
        let a = [acc(None, 1, "origine")];
        assert!(verifier_acces(Tarif::Gratuit, true, &c, &a, None, T).is_err());
    }

    #[test]
    fn la_grace_ouvre_l_acces_puis_expire() {
        let c = [v(None, 2, "b", Some(200))];
        assert_eq!(
            verifier_acces(Tarif::Gratuit, true, &c, &[], None, T),
            Ok(Acces::EnGrace {
                jusqu: Instant(200)
            })
        );
        assert!(verifier_acces(Tarif::Gratuit, true, &c, &[], None, Instant(200)).is_err());
    }

    #[test]
    fn la_portee_compte_generale_et_service() {
        let c = [v(None, 1, "g", None), v(Some("voix"), 1, "s", None)];
        let a = [acc(None, 1, "g")];
        assert_eq!(
            verifier_acces(Tarif::Gratuit, true, &c, &a, None, T),
            Err(ConditionManquante::ConditionsNonAcceptees {
                service: Some("voix".into()),
                version: 1
            })
        );
        let a = [acc(None, 1, "g"), acc(Some("voix"), 1, "s")];
        assert_eq!(
            verifier_acces(Tarif::Gratuit, true, &c, &a, None, T),
            Ok(Acces::Complet)
        );
    }

    #[test]
    fn un_service_payant_exige_un_abonnement_actif_sans_grace() {
        let c = [v(None, 1, "g", None)];
        let a = [acc(None, 1, "g")];
        assert_eq!(
            verifier_acces(Tarif::Payant, true, &c, &a, None, T),
            Err(ConditionManquante::AbonnementRequis)
        );
        let mut ab = Abonnement {
            compte: compte(),
            service: "voix".into(),
            etat: EtatAbonnement::Impaye,
            periode_fin: None,
        };
        assert!(verifier_acces(Tarif::Payant, true, &c, &a, Some(&ab), T).is_err());
        ab.etat = EtatAbonnement::Actif;
        assert!(verifier_acces(Tarif::Payant, true, &c, &a, Some(&ab), T).is_ok());
        ab.periode_fin = Some(Instant(50));
        assert!(verifier_acces(Tarif::Payant, true, &c, &a, Some(&ab), T).is_err());
    }

    #[test]
    fn un_service_gratuit_ignore_l_abonnement() {
        assert!(verifier_acces(Tarif::Gratuit, true, &[], &[], None, T).is_ok());
    }

    #[test]
    fn la_version_en_vigueur_est_la_plus_haute_deja_commencee() {
        let mut futur = v(None, 3, "c", None);
        futur.en_vigueur = Instant(500);
        let vs = [v(None, 1, "a", None), v(None, 2, "b", None), futur];
        assert_eq!(en_vigueur(&vs, None, T).map(|x| x.version), Some(2));
        assert_eq!(en_vigueur(&vs, Some("voix"), T), None);
    }

    #[test]
    fn aucun_champ_de_paiement_dans_les_types() {
        let ab = serde_json::to_string(&Abonnement {
            compte: compte(),
            service: "voix".into(),
            etat: EtatAbonnement::Actif,
            periode_fin: None,
        })
        .unwrap();
        for interdit in ["carte", "iban", "montant", "card", "amount"] {
            assert!(!ab.contains(interdit));
        }
    }

    #[test]
    fn finalites_aller_retour() {
        for f in Finalite::TOUTES {
            assert_eq!(Finalite::depuis_code(f.code()), Some(f));
        }
        assert_eq!(Finalite::depuis_code("autre"), None);
    }
}
