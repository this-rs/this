//! L'ATTENDU indépendant d'une tentative (H3 natif) : ce que l'hôte inscrit AVANT la
//! publication, et ce contre quoi il compare ensuite la référence reçue.
//!
//! ## Pourquoi ce contrat
//!
//! Une [`ReferenceTentative`] ne porte que des CLÉS (`texte`, `projet`), pas leurs valeurs, et
//! sa résolution native calcule l'intégrité sur les seules clés qu'on lui présente. Une
//! référence tronquée (`texte`+`projet` réduite à `texte`) ou substituée (une autre tentative
//! authentique, même cible, même clé) peut donc être `Integrale` pour le substrat sans être
//! la tentative que l'hôte a autorisée. Seul un attendu écrit AVANT la publication, par une
//! autorité indépendante de la référence reçue, ferme cette porte.
//!
//! ## Ce que ce module n'est pas
//!
//! - Pas un registre, un journal ni une file : [`InscriptionAttendu`] est un port que l'HÔTE
//!   implémente. This ne retient rien entre deux appels.
//! - Pas une autorité de `K` : `k` est fourni par l'hôte (son cycle d'attribution) et reste
//!   opaque ici. Il n'est jamais déduit d'un index de livraison ni d'un identifiant de store.
//! - Pas une attestation : [`VerdictAttendu::Compatible`] dit « engagé, contenu et estampille
//!   canonique égaux à l'attendu, à l'instant de la résolution ». Ni durabilité, ni validité
//!   future, ni preuve que `k` désigne la bonne opération.
//! - Pas de « absence définitive » : une tentative non retrouvée reste
//!   [`VerdictAttendu::Indetermine`] (jamais engagée OU compactée), jamais un feu vert pour
//!   rejouer.

use std::fmt;

use obrain_common::types::Value;
use obrain_substrate::{EtatPropriete, ReferenceTentative, ResolutionEffet, ResolutionTentative};

/// L'attendu d'UNE tentative autorisée, tel que l'hôte l'inscrit avant de publier.
///
/// Construit à la frontière de la préparation (la référence existe, rien n'est publié) et
/// REMIS à l'hôte par [`InscriptionAttendu::inscrire`]. Les écritures et préconditions sont
/// normalisées (triées par clé) ; les octets OBRT exacts sont ceux de la référence.
#[derive(Debug, Clone, PartialEq)]
pub struct AttenduTentative {
    k: u128,
    reference: ReferenceTentative,
    ecritures: Vec<(String, Value)>,
    preconditions: Vec<(String, Value)>,
}

/// Pourquoi un attendu n'a pas pu être construit. Rien n'est publié dans ce cas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErreurAttendu {
    /// La référence porte `domaine == 0` (« non spécifié », legacy) : elle ne distingue pas
    /// deux bases, donc ne peut pas être liée à un domaine.
    DomaineNonSpecifie,
    /// Une même clé figure deux fois dans les écritures.
    CleEnDouble(String),
    /// Les clés écrites ne sont pas exactement celles de la référence.
    EffetsDifferents,
}

impl fmt::Display for ErreurAttendu {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DomaineNonSpecifie => {
                write!(f, "référence de domaine non spécifié (0) : non attribuable")
            }
            Self::CleEnDouble(cle) => write!(f, "la clé « {cle} » est écrite deux fois"),
            Self::EffetsDifferents => {
                write!(f, "les clés écrites ne sont pas celles de la référence")
            }
        }
    }
}

impl std::error::Error for ErreurAttendu {}

impl AttenduTentative {
    /// Construit l'attendu. `k` vient de l'hôte et n'est jamais interprété.
    ///
    /// Refuse un domaine non spécifié, une clé écrite deux fois, et des clés écrites qui ne
    /// sont pas EXACTEMENT celles de la référence (à l'ordre près : tout est normalisé).
    pub fn new(
        k: u128,
        reference: ReferenceTentative,
        mut ecritures: Vec<(String, Value)>,
        mut preconditions: Vec<(String, Value)>,
    ) -> Result<Self, ErreurAttendu> {
        if reference.domaine() == 0 {
            return Err(ErreurAttendu::DomaineNonSpecifie);
        }
        ecritures.sort_by(|a, b| a.0.cmp(&b.0));
        preconditions.sort_by(|a, b| a.0.cmp(&b.0));
        if let Some(paire) = ecritures.windows(2).find(|p| p[0].0 == p[1].0) {
            return Err(ErreurAttendu::CleEnDouble(paire[0].0.clone()));
        }
        let mut cles_reference: Vec<&str> = reference.effets().iter().map(String::as_str).collect();
        cles_reference.sort_unstable();
        let cles_ecrites: Vec<&str> = ecritures.iter().map(|(c, _)| c.as_str()).collect();
        if cles_reference != cles_ecrites {
            return Err(ErreurAttendu::EffetsDifferents);
        }
        Ok(Self {
            k,
            reference,
            ecritures,
            preconditions,
        })
    }

    /// L'identité LOGIQUE fournie par l'hôte (opaque).
    pub fn k(&self) -> u128 {
        self.k
    }

    /// La référence attendue (domaine, cible, auteur, horloge, clés).
    pub fn reference(&self) -> &ReferenceTentative {
        &self.reference
    }

    /// Les octets OBRT EXACTS de la référence attendue.
    pub fn octets(&self) -> Vec<u8> {
        self.reference.to_bytes()
    }

    /// Les clés/valeurs ÉCRITES, normalisées (triées par clé).
    pub fn ecritures(&self) -> &[(String, Value)] {
        &self.ecritures
    }

    /// Les clés/valeurs ÉPINGLÉES en précondition (lues, non écrites), normalisées.
    pub fn preconditions(&self) -> &[(String, Value)] {
        &self.preconditions
    }
}

/// Le port que l'HÔTE implémente : rendre l'attendu durable chez lui.
///
/// Appelé par l'adaptateur entre `reference_tentative()` et la publication, dans la MÊME
/// préparation. `Ok(())` vaut « inscrit, au sens de durabilité de l'hôte » ; `Err` interdit la
/// publication (rien n'est publié). This ne garde aucune copie : l'hôte est l'autorité.
pub trait InscriptionAttendu {
    fn inscrire(&self, attendu: &AttenduTentative) -> Result<(), String>;
}

/// En quoi la référence REÇUE n'est pas celle attendue. La résolution du contenu n'a pas été
/// consultée dans ces cas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DivergenceReference {
    /// Domaine différent de l'attendu ou du store, ou « non spécifié » (legacy).
    DomaineEtranger,
    /// Autre cible.
    Cible,
    /// Autre auteur.
    Auteur,
    /// Même domaine/cible/auteur mais autre horloge : une AUTRE tentative authentique.
    Horloge,
    /// Mêmes domaine/cible/auteur/horloge, mais les clés reçues sont un sous-ensemble strict
    /// des clés attendues (réduction).
    Tronquee,
    /// Mêmes domaine/cible/auteur/horloge, clés différentes (ou ordre différent : les octets
    /// OBRT ne sont pas ceux de l'attendu).
    Effets,
}

/// Le verdict d'une résolution comparée à l'attendu. Cinq issues DISTINCTES : aucune ne se
/// convertit en une autre, et aucune n'autorise un rejeu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerdictAttendu {
    /// Tous les effets attendus sont engagés ET canoniques courants, avec la valeur ET
    /// l'estampille (auteur, horloge) de LA tentative attendue.
    ///
    /// **Portée : les EFFETS ÉCRITS, et eux seuls.** Une révision écrit `texte` et ne fait de
    /// `projet` qu'une PRÉCONDITION : un `projet` changé plus tard, sans retoucher `texte`,
    /// laisse la révision `Compatible`. L'hôte revalide `projet`/périmètre avant d'admettre.
    Compatible,
    /// La référence reçue n'est pas l'attendue.
    ReferenceDivergente(DivergenceReference),
    /// Tous les effets sont engagés, mais l'état courant d'au moins une clé n'est plus celui
    /// de la tentative : valeur différente, estampille différente (même valeur écrite par une
    /// autre tentative comprise) ou suppression.
    Masque { cles: Vec<String> },
    /// Au moins un effet est engagé et au moins un n'est pas retrouvé.
    Partiel { absents: Vec<String> },
    /// Aucun effet n'est retrouvé : jamais engagé OU compacté. Rien n'est tranché.
    Indetermine,
}

/// Ce qui a été observé pour UN effet (valeurs déjà extraites de la résolution native).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ObsEffet {
    pub(crate) cle: String,
    pub(crate) attendue: Value,
    /// L'entrée de CETTE tentative figure dans la chaîne canonique accessible.
    pub(crate) engage: bool,
    /// État courant : valeur vivante, avec l'estampille (auteur, horloge) qui la porte.
    pub(crate) courant: Option<(Value, u64, u64)>,
}

/// Classe les effets observés contre la tentative `(auteur, horloge)`. Pur : testable sans store.
pub(crate) fn classer(auteur: u64, horloge: u64, obs: &[ObsEffet]) -> VerdictAttendu {
    let engages = obs.iter().filter(|o| o.engage).count();
    if engages == 0 {
        return VerdictAttendu::Indetermine;
    }
    if engages < obs.len() {
        let absents = obs
            .iter()
            .filter(|o| !o.engage)
            .map(|o| o.cle.clone())
            .collect();
        return VerdictAttendu::Partiel { absents };
    }
    let compatible = |o: &ObsEffet| {
        matches!(
            &o.courant,
            Some((valeur, a, h)) if *valeur == o.attendue && *a == auteur && *h == horloge
        )
    };
    let cles: Vec<String> = obs
        .iter()
        .filter(|o| !compatible(o))
        .map(|o| o.cle.clone())
        .collect();
    if cles.is_empty() {
        VerdictAttendu::Compatible
    } else {
        VerdictAttendu::Masque { cles }
    }
}

/// Compare la référence REÇUE à l'attendue, champ par champ, SANS consulter le store.
/// `None` = octets OBRT identiques.
pub(crate) fn comparer_references(
    recue: &ReferenceTentative,
    attendue: &ReferenceTentative,
) -> Option<DivergenceReference> {
    if recue.to_bytes() == attendue.to_bytes() {
        return None;
    }
    if recue.domaine() != attendue.domaine() || recue.domaine() == 0 {
        return Some(DivergenceReference::DomaineEtranger);
    }
    if recue.cible() != attendue.cible() {
        return Some(DivergenceReference::Cible);
    }
    if recue.auteur() != attendue.auteur() {
        return Some(DivergenceReference::Auteur);
    }
    if recue.horloge() != attendue.horloge() {
        return Some(DivergenceReference::Horloge);
    }
    let mut cles_recues: Vec<&str> = recue.effets().iter().map(String::as_str).collect();
    let mut cles_attendues: Vec<&str> = attendue.effets().iter().map(String::as_str).collect();
    cles_recues.sort_unstable();
    cles_attendues.sort_unstable();
    let reduction = cles_recues.len() < cles_attendues.len()
        && cles_recues.iter().all(|c| cles_attendues.contains(c));
    Some(if reduction {
        DivergenceReference::Tronquee
    } else {
        DivergenceReference::Effets
    })
}

/// Le verdict d'une résolution native de la référence ATTENDUE.
pub(crate) fn verdict_depuis_resolution(
    attendu: &AttenduTentative,
    resolution: &ResolutionTentative,
) -> VerdictAttendu {
    let reference = attendu.reference();
    if resolution.cible() != reference.cible() {
        return VerdictAttendu::ReferenceDivergente(DivergenceReference::Cible);
    }
    if resolution.auteur_resolvant() != reference.auteur() {
        return VerdictAttendu::ReferenceDivergente(DivergenceReference::Auteur);
    }
    if resolution.nb_effets() != attendu.ecritures().len() {
        return VerdictAttendu::ReferenceDivergente(DivergenceReference::Effets);
    }
    let mut obs = Vec::with_capacity(resolution.nb_effets());
    for i in 0..resolution.nb_effets() {
        let effet = resolution.effet(i);
        let Some((_, attendue)) = attendu.ecritures().iter().find(|(c, _)| c == effet.cle()) else {
            return VerdictAttendu::ReferenceDivergente(DivergenceReference::Effets);
        };
        let courant = match effet.etat_courant() {
            EtatPropriete::Presente { estampille, valeur } => {
                Some((valeur.clone(), estampille.auteur, estampille.horloge))
            }
            EtatPropriete::Supprimee(_)
            | EtatPropriete::Absente
            | EtatPropriete::RessourceInexistante => None,
        };
        obs.push(ObsEffet {
            cle: effet.cle().to_string(),
            attendue: attendue.clone(),
            engage: effet.etat() == ResolutionEffet::Engage,
            courant,
        });
    }
    classer(reference.auteur(), reference.horloge(), &obs)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Octets OBRT v2 (format documenté par le pin) : magic | version | auteur LE |
    /// horloge LE | cible LE | domaine BE | n LE | [len LE | octets]*n.
    fn octets(auteur: u64, horloge: u64, cible: u64, domaine: u128, cles: &[&str]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"OBRT");
        out.push(2);
        out.extend_from_slice(&auteur.to_le_bytes());
        out.extend_from_slice(&horloge.to_le_bytes());
        out.extend_from_slice(&cible.to_le_bytes());
        out.extend_from_slice(&domaine.to_be_bytes());
        out.extend_from_slice(&(cles.len() as u32).to_le_bytes());
        for cle in cles {
            out.extend_from_slice(&(cle.len() as u32).to_le_bytes());
            out.extend_from_slice(cle.as_bytes());
        }
        out
    }

    fn reference(
        auteur: u64,
        horloge: u64,
        cible: u64,
        domaine: u128,
        cles: &[&str],
    ) -> ReferenceTentative {
        ReferenceTentative::from_bytes(&octets(auteur, horloge, cible, domaine, cles))
            .expect("octets OBRT bien formés")
    }

    fn obs(cle: &str, valeur: &str, engage: bool, courant: Option<(&str, u64, u64)>) -> ObsEffet {
        ObsEffet {
            cle: cle.to_string(),
            attendue: Value::from(valeur),
            engage,
            courant: courant.map(|(v, a, h)| (Value::from(v), a, h)),
        }
    }

    #[test]
    fn tout_engage_canonique_et_egal_est_compatible() {
        let o = [
            obs("texte", "t", true, Some(("t", 7, 42))),
            obs("projet", "p", true, Some(("p", 7, 42))),
        ];
        assert_eq!(classer(7, 42, &o), VerdictAttendu::Compatible);
    }

    #[test]
    fn une_valeur_differente_est_masquee() {
        // MÊME estampille (auteur 7, horloge 42) : seule la VALEUR diffère, donc seule la
        // comparaison de valeur est en cause. L'estampille seule est couverte par le test
        // suivant, qui la fait varier à valeur constante.
        let o = [obs("texte", "t", true, Some(("autre", 7, 42)))];
        assert_eq!(
            classer(7, 42, &o),
            VerdictAttendu::Masque {
                cles: vec!["texte".into()]
            }
        );
    }

    #[test]
    fn la_meme_valeur_avec_une_autre_estampille_n_est_pas_compatible() {
        let o = [obs("texte", "t", true, Some(("t", 7, 43)))];
        assert_eq!(
            classer(7, 42, &o),
            VerdictAttendu::Masque {
                cles: vec!["texte".into()]
            }
        );
        // Même horloge, autre auteur : tout autant masqué.
        let o = [obs("texte", "t", true, Some(("t", 8, 42)))];
        assert_eq!(
            classer(7, 42, &o),
            VerdictAttendu::Masque {
                cles: vec!["texte".into()]
            }
        );
    }

    #[test]
    fn une_cle_supprimee_ou_absente_apres_engagement_est_masquee() {
        let o = [obs("texte", "t", true, None)];
        assert_eq!(
            classer(7, 42, &o),
            VerdictAttendu::Masque {
                cles: vec!["texte".into()]
            }
        );
    }

    #[test]
    fn un_effet_retrouve_et_un_autre_non_est_partiel_et_pas_masque() {
        let o = [
            obs("texte", "t", true, Some(("t", 7, 42))),
            obs("projet", "p", false, None),
        ];
        assert_eq!(
            classer(7, 42, &o),
            VerdictAttendu::Partiel {
                absents: vec!["projet".into()]
            }
        );
    }

    #[test]
    fn aucun_effet_retrouve_reste_indetermine() {
        let o = [
            obs("texte", "t", false, None),
            obs("projet", "p", false, None),
        ];
        assert_eq!(classer(7, 42, &o), VerdictAttendu::Indetermine);
        assert_eq!(classer(7, 42, &[]), VerdictAttendu::Indetermine);
    }

    #[test]
    fn les_references_comparees_champ_par_champ() {
        let attendue = reference(7, 42, 9, 1000, &["projet", "texte"]);
        assert_eq!(comparer_references(&attendue, &attendue), None);
        let cas = [
            (
                reference(7, 42, 9, 1001, &["projet", "texte"]),
                DivergenceReference::DomaineEtranger,
            ),
            (
                reference(7, 42, 10, 1000, &["projet", "texte"]),
                DivergenceReference::Cible,
            ),
            (
                reference(8, 42, 9, 1000, &["projet", "texte"]),
                DivergenceReference::Auteur,
            ),
            (
                reference(7, 43, 9, 1000, &["projet", "texte"]),
                DivergenceReference::Horloge,
            ),
            (
                reference(7, 42, 9, 1000, &["texte"]),
                DivergenceReference::Tronquee,
            ),
            (
                reference(7, 42, 9, 1000, &["texte", "autre"]),
                DivergenceReference::Effets,
            ),
            (
                reference(7, 42, 9, 1000, &["texte", "projet"]),
                DivergenceReference::Effets,
            ),
        ];
        for (recue, attendu) in cas {
            assert_eq!(
                comparer_references(&recue, &attendue),
                Some(attendu),
                "{recue:?}"
            );
        }
    }

    #[test]
    fn un_domaine_non_specifie_n_est_jamais_confirme() {
        let attendue = reference(7, 42, 9, 1000, &["texte"]);
        let legacy = reference(7, 42, 9, 0, &["texte"]);
        assert_eq!(
            comparer_references(&legacy, &attendue),
            Some(DivergenceReference::DomaineEtranger)
        );
        assert_eq!(
            AttenduTentative::new(1, legacy, vec![("texte".into(), Value::from("t"))], vec![]),
            Err(ErreurAttendu::DomaineNonSpecifie)
        );
    }

    #[test]
    fn la_construction_normalise_et_refuse_les_incoherences() {
        let r = reference(7, 42, 9, 1000, &["texte", "projet"]);
        let attendu = AttenduTentative::new(
            5,
            r.clone(),
            vec![
                ("texte".into(), Value::from("t")),
                ("projet".into(), Value::from("p")),
            ],
            vec![],
        )
        .expect("construit");
        let cles: Vec<&str> = attendu
            .ecritures()
            .iter()
            .map(|(c, _)| c.as_str())
            .collect();
        assert_eq!(cles, ["projet", "texte"], "trié par clé");
        assert_eq!(attendu.k(), 5);
        assert_eq!(attendu.octets(), r.to_bytes());

        assert_eq!(
            AttenduTentative::new(
                5,
                r.clone(),
                vec![("texte".into(), Value::from("t"))],
                vec![]
            ),
            Err(ErreurAttendu::EffetsDifferents)
        );
        assert_eq!(
            AttenduTentative::new(
                5,
                r,
                vec![
                    ("texte".into(), Value::from("a")),
                    ("texte".into(), Value::from("b"))
                ],
                vec![],
            ),
            Err(ErreurAttendu::CleEnDouble("texte".into()))
        );
    }
}
