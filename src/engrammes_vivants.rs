//! Lecture TYPÉE des engrammes VIVANTS d'un substrat Obrain (adaptateur de This).
//!
//! Consomme l'API publique d'Obrain [`lire_etat_natif_vivant`] (pin `1f2e5923`,
//! #459 ; lecture sans création de zone depuis #472, `incarnation.rs:390`) et ne relit JAMAIS un slot par
//! `Writer::read_engram_state` brut : un slot peut rester occupé après un retrait
//! interrompu, et la lecture brute réadmettrait alors une incarnation éteinte.
//!
//! Ce module n'écrit rien, ne répare rien, n'attribue aucune incarnation, ne
//! migre aucun slot historique, n'ajoute aucun registre et n'active aucune route
//! de rappel. L'identité d'un engramme reste celle d'Obrain.
//!
//! # Séquence (par engramme déjà sélectionné par l'appelant)
//!
//! 1. **Préfiltre SANS poids** : `Writer::engram_members` (membres seuls). Un
//!    engramme dont un membre sort du périmètre est [`Lecture::HorsPerimetre`] :
//!    aucun poids n'est lu ni validé, et `lire_etat_natif_vivant` n'est pas appelé.
//! 2. **Appel live** pour les seuls candidats : `lire_etat_natif_vivant`, qui lit
//!    membres et poids d'un tenant puis revalide l'incarnation.
//! 3. **Revalidation de TOUS les membres du `Some` retourné** contre le périmètre :
//!    l'état lu peut différer du préfiltre (deux lectures, deux instants).
//!
//! La garantie est OPTIMISTE, PAR SLOT : ce n'est ni un snapshot global ni une
//! transaction multi-slots, et ce module n'introduit aucune autorité nouvelle.
//!
//! # Abstention
//!
//! `Ok(None)` d'Obrain regroupe EXPRÈS : engramme historique sans incarnation,
//! incarnation déjà éteinte (slot éventuellement encore occupé), identifiant hors
//! `u16`, slot vide. Ce module n'invente aucune variante runtime pour les
//! distinguer, ne lit aucun label interne et n'offre aucun repli brut :
//! [`Lecture::Abstention`] est une abstention, jamais une preuve d'extinction ni
//! d'ancienneté. Les fixtures de test exercent ces causes séparément sans promettre
//! de les reconnaître à l'exécution.
//!
//! # Erreurs
//!
//! Les erreurs typées d'Obrain sont conservées ([`ErreurLecture::Native`]) ;
//! `ExtinctionPendantLecture` ne désigne que le changement d'incarnation entre les
//! deux snapshots d'Obrain. Un refus n'est jamais une liste vide.
//!
//! # Poids non disponibles
//!
//! `poids: None` côté Obrain signifie : pas d'entrée de poids pour CE slot. Aucune
//! cause n'est déduite (ni ancienneté de la base, ni autre). Politique explicite
//! dans le type : [`PoidsAdmis::NonDisponibles`], jamais un poids par défaut.
//!
//! # Périmètre et collection
//!
//! Le `BTreeSet<u32>` de slots vient de l'HÔTE, pour ce même store et ce même
//! instant de lecture. Une future conversion depuis des identifiants `u64` devra
//! être vérifiée (`try_from`), jamais un `as`. [`lire_perimetre`] ne garde que la
//! garantie optimiste par slot et refuse les erreurs : elle ne relit pas pour
//! comparer un contenu. Les slots rejetés par le préfiltre ne font lire aucun poids ;
//! sous mutation entre les deux appels, seule la projection finale est protégée.
//! Une confidentialité absolue des poids exigerait une sérialisation côté hôte ou
//! une API supplémentaire d'Obrain, hors de ce lot.

use std::collections::BTreeSet;
use std::fmt;

use obrain_cognitive::engram::{ErreurLectureNative, EtatNatifVivant, lire_etat_natif_vivant};
use obrain_substrate::SubstrateStore;

/// Les poids d'un état admis : lus, ou absents par politique explicite.
#[derive(Debug, Clone, PartialEq)]
pub enum PoidsAdmis {
    /// Poids alignés sur [`EtatAdmis::membres`], un par membre.
    Lus(Vec<f32>),
    /// Obrain ne rend AUCUNE entrée de poids pour CE slot (`None`) : aucun poids
    /// n'est inventé. Ce n'est pas un diagnostic : l'absence d'entrée se voit aussi
    /// sur une base récente dont d'autres slots portent des poids.
    NonDisponibles,
}

/// L'état d'un engramme VIVANT dont tous les membres sont dans le périmètre.
#[derive(Debug, Clone, PartialEq)]
pub struct EtatAdmis {
    /// Slots de nœuds membres : tous dans le périmètre.
    pub membres: Vec<u32>,
    /// Poids de ces membres.
    pub poids: PoidsAdmis,
}

/// Issue d'une lecture qui n'a pas échoué.
#[derive(Debug, Clone, PartialEq)]
pub enum Lecture {
    /// Incarnation vivante revalidée ; tous les membres lus sont dans le périmètre.
    Vivant(EtatAdmis),
    /// Abstention : rien à publier (historique sans incarnation, éteint, hors
    /// `u16` ou slot vide, non distingués ; voir la doc du module).
    Abstention,
    /// Au moins un membre hors périmètre au préfiltre : poids jamais lus.
    HorsPerimetre,
}

/// Refus ou lecture impossible : jamais une liste vide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErreurLecture {
    /// Refus ou échec rendu par `lire_etat_natif_vivant` (cause conservée).
    Native(ErreurLectureNative),
    /// Lecture du préfiltre (membres sans poids) impossible.
    Prefiltre(String),
    /// Un membre de l'état lu par l'appel live est hors périmètre alors que le
    /// préfiltre l'avait admis : l'engramme a changé entre les deux lectures.
    MembreHorsPerimetreApresLecture {
        /// Identifiant de l'engramme.
        engramme: u64,
        /// Slot du membre sorti du périmètre.
        membre: u32,
    },
    /// Poids non alignés sur les membres : l'alignement ne peut pas être établi.
    PoidsIncoherents {
        /// Nombre de membres lus.
        membres: usize,
        /// Nombre de poids lus.
        poids: usize,
    },
}

impl fmt::Display for ErreurLecture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Native(e) => write!(f, "lecture native refusée : {e}"),
            Self::Prefiltre(e) => write!(f, "préfiltre des membres impossible : {e}"),
            Self::MembreHorsPerimetreApresLecture { engramme, membre } => write!(
                f,
                "engramme {engramme} : le membre {membre} est hors périmètre à la lecture live alors que le préfiltre l'admettait : non publié"
            ),
            Self::PoidsIncoherents { membres, poids } => write!(
                f,
                "poids non alignés sur les membres ({poids} poids pour {membres} membres) : lecture refusée"
            ),
        }
    }
}

impl std::error::Error for ErreurLecture {}

impl From<ErreurLectureNative> for ErreurLecture {
    fn from(e: ErreurLectureNative) -> Self {
        Self::Native(e)
    }
}

/// Revalide TOUS les membres de l'état retourné contre le périmètre, puis aligne
/// les poids. Aucun membre n'est écarté en silence.
fn admettre(
    engram_id: u64,
    etat: EtatNatifVivant,
    perimetre: &BTreeSet<u32>,
) -> Result<EtatAdmis, ErreurLecture> {
    if let Some(&membre) = etat.membres.iter().find(|m| !perimetre.contains(m)) {
        return Err(ErreurLecture::MembreHorsPerimetreApresLecture {
            engramme: engram_id,
            membre,
        });
    }
    let poids = match etat.poids {
        None => PoidsAdmis::NonDisponibles,
        Some(p) if p.len() == etat.membres.len() => PoidsAdmis::Lus(p),
        Some(p) => {
            return Err(ErreurLecture::PoidsIncoherents {
                membres: etat.membres.len(),
                poids: p.len(),
            });
        }
    };
    Ok(EtatAdmis {
        membres: etat.membres,
        poids,
    })
}

/// Lit UN engramme déjà sélectionné par l'appelant (voir la séquence du module).
pub fn lire_engramme(
    store: &SubstrateStore,
    engram_id: u64,
    perimetre: &BTreeSet<u32>,
) -> Result<Lecture, ErreurLecture> {
    // Hors `u16` : Obrain s'abstient aussi ; aucun slot à pré-lire.
    let Ok(slot) = u16::try_from(engram_id) else {
        return Ok(Lecture::Abstention);
    };
    // 1. Préfiltre SANS poids. `None` : slot vide, rien à lire en direct.
    let membres = store
        .writer()
        .engram_members(slot)
        .map_err(|e| ErreurLecture::Prefiltre(e.to_string()))?;
    let Some(membres) = membres else {
        return Ok(Lecture::Abstention);
    };
    if membres.iter().any(|m| !perimetre.contains(m)) {
        return Ok(Lecture::HorsPerimetre);
    }
    // 2. Appel live pour ce seul candidat ; 3. revalidation de tous ses membres.
    match lire_etat_natif_vivant(store, engram_id)? {
        None => Ok(Lecture::Abstention),
        Some(etat) => Ok(Lecture::Vivant(admettre(engram_id, etat, perimetre)?)),
    }
}

/// Lit plusieurs engrammes déjà sélectionnés et ne rend que les `Vivant`.
///
/// Garantie OPTIMISTE PAR SLOT seulement : pas de seconde lecture, pas de
/// comparaison de contenu, pas d'instantané commun. Le refus d'UN engramme refuse
/// tout l'ensemble : une erreur ne devient jamais une liste partielle ou vide.
pub fn lire_perimetre(
    store: &SubstrateStore,
    engram_ids: &[u64],
    perimetre: &BTreeSet<u32>,
) -> Result<Vec<(u64, EtatAdmis)>, ErreurLecture> {
    let mut vivants = Vec::new();
    for &id in engram_ids {
        if let Lecture::Vivant(etat) = lire_engramme(store, id, perimetre)? {
            vivants.push((id, etat));
        }
    }
    Ok(vivants)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn perimetre(slots: &[u32]) -> BTreeSet<u32> {
        slots.iter().copied().collect()
    }

    /// Un membre hors périmètre dans l'état live n'est JAMAIS écarté en silence :
    /// l'engramme n'est pas admis (changement entre préfiltre et appel live).
    #[test]
    fn un_membre_hors_perimetre_a_la_lecture_live_refuse_l_engramme() {
        let etat = EtatNatifVivant {
            membres: vec![1, 2],
            poids: Some(vec![0.1, 0.2]),
        };
        assert_eq!(
            admettre(5, etat, &perimetre(&[1])),
            Err(ErreurLecture::MembreHorsPerimetreApresLecture {
                engramme: 5,
                membre: 2
            })
        );
    }

    /// Des poids non alignés ne donnent pas un alignement deviné.
    #[test]
    fn des_poids_non_alignes_sont_refuses() {
        let etat = EtatNatifVivant {
            membres: vec![1, 2],
            poids: Some(vec![0.5]),
        };
        assert_eq!(
            admettre(5, etat, &perimetre(&[1, 2])),
            Err(ErreurLecture::PoidsIncoherents {
                membres: 2,
                poids: 1
            })
        );
    }

    /// Pas d'entrée de poids pour ce slot : nommé, sans diagnostic, aucun poids inventé.
    /// (Pas de fixture publique : une incarnation vivante est toujours formée avec
    /// ses poids ; ce cas n'est donc exercé qu'ici, sur l'état d'Obrain.)
    #[test]
    fn l_absence_d_entree_de_poids_est_nommee_et_n_invente_aucun_poids() {
        let etat = EtatNatifVivant {
            membres: vec![1, 2],
            poids: None,
        };
        let admis = admettre(5, etat, &perimetre(&[1, 2])).unwrap();
        assert_eq!(admis.poids, PoidsAdmis::NonDisponibles);
    }

    /// Les poids restent alignés sur les membres, dans l'ordre.
    #[test]
    fn les_poids_restent_alignes_sur_les_membres() {
        let etat = EtatNatifVivant {
            membres: vec![1, 3],
            poids: Some(vec![0.1, 0.3]),
        };
        let admis = admettre(5, etat, &perimetre(&[1, 3])).unwrap();
        assert_eq!(admis.membres, vec![1, 3]);
        assert_eq!(admis.poids, PoidsAdmis::Lus(vec![0.1, 0.3]));
    }
}
