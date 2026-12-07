//! Vocabulaire de domaine pour la reconnaissance vocale, et correction prudente de ses sorties.
//!
//! Deux usages, un seul contrat :
//!
//! 1. **Biais avant reconnaissance** — [`Lexique::contextual_strings`] fournit la liste que le
//!    moteur natif reçoit (`SFSpeechRecognitionRequest.contextualStrings` sur macOS). C'est le
//!    moyen de faire entendre « Alya » plutôt que « Alia » dès le départ.
//! 2. **Correction après reconnaissance** — [`Lexique::corriger`] rétablit une forme connue quand
//!    la sortie en est un voisin proche, et seulement dans les cas où le choix est sûr. Chaque
//!    substitution est rendue avec sa trace ([`Correction`]) : rien n'est corrigé en silence.
//!
//! Ce module ne contient **aucune liste de mots** : le vocabulaire est fourni par l'appelant (en
//! pratique, extrait du graphe Obrain). Il ne sait rien d'Apple et se teste sans appareil.
//!
//! Règles de sûreté de la correction :
//! - une forme dont la graphie normalisée (minuscules, sans accents) est déjà présente est
//!   retablie dans sa casse exacte — aucune lettre n'est changée ;
//! - une correction floue (distance d'édition 1) ne s'applique qu'aux **noms propres** déclarés,
//!   qui commencent par une majuscule dans la sortie, de quatre lettres au moins ;
//! - s'il existe **plusieurs** candidats à égalité, rien n'est corrigé : l'ambiguïté n'est pas
//!   une identité.

use std::collections::HashSet;

use serde::Serialize;

/// Longueur minimale (en caractères normalisés) pour qu'une correction floue soit tentée.
const LONGUEUR_MIN_FLOUE: usize = 4;

/// Une forme du vocabulaire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entree {
    /// La graphie à produire (casse et accents exacts).
    pub forme: String,
    /// `true` pour un nom propre (personne, projet, outil) : seul cas où la correction floue
    /// est autorisée.
    pub nom_propre: bool,
}

/// Une substitution effectuée, avec sa trace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Correction {
    /// Le mot tel que le moteur l'a rendu.
    pub entendu: String,
    /// La forme du vocabulaire qui le remplace.
    pub forme: String,
    /// Position du mot dans le texte, en nombre de mots.
    pub rang: usize,
}

/// Vocabulaire de domaine.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lexique {
    entrees: Vec<Entree>,
    /// Graphie normalisée de chaque entrée, calculée une fois à la construction : la correction
    /// la compare à chaque mot, et la renormaliser à chaque comparaison coûterait cher.
    normalisees: Vec<String>,
}

impl Lexique {
    /// Construit un lexique. Les formes vides ou en double (à la casse et aux accents près)
    /// sont écartées ; l'ordre est conservé (l'appelant classe par pertinence, par exemple
    /// selon l'activation du graphe).
    pub fn new(entrees: impl IntoIterator<Item = Entree>) -> Self {
        let mut retenues = Vec::new();
        let mut normalisees = Vec::new();
        let mut vues: HashSet<String> = HashSet::new();
        for entree in entrees {
            let forme = entree.forme.trim();
            if forme.is_empty() {
                continue;
            }
            let normalisee = normaliser(forme);
            if !vues.insert(normalisee.clone()) {
                continue;
            }
            retenues.push(Entree {
                forme: forme.to_string(),
                nom_propre: entree.nom_propre,
            });
            normalisees.push(normalisee);
        }
        Self {
            entrees: retenues,
            normalisees,
        }
    }

    /// Nombre de formes.
    pub fn len(&self) -> usize {
        self.entrees.len()
    }

    /// `true` si le lexique est vide.
    pub fn is_empty(&self) -> bool {
        self.entrees.is_empty()
    }

    /// Les formes à transmettre au moteur de reconnaissance, bornées à `max`.
    pub fn contextual_strings(&self, max: usize) -> Vec<String> {
        self.entrees
            .iter()
            .take(max)
            .map(|e| e.forme.clone())
            .collect()
    }

    /// Corrige un texte reconnu. Renvoie le texte corrigé et la liste des substitutions.
    pub fn corriger(&self, texte: &str) -> (String, Vec<Correction>) {
        let mut sortie = String::with_capacity(texte.len());
        let mut corrections = Vec::new();
        let mut rang = 0usize;

        for (segment, est_mot) in segmenter(texte) {
            if !est_mot {
                sortie.push_str(segment);
                continue;
            }
            let remplacement = self.remplacer_mot(segment);
            match remplacement {
                Some(forme) if forme != segment => {
                    corrections.push(Correction {
                        entendu: segment.to_string(),
                        forme: forme.clone(),
                        rang,
                    });
                    sortie.push_str(&forme);
                }
                _ => sortie.push_str(segment),
            }
            rang += 1;
        }
        (sortie, corrections)
    }

    /// Décide, pour un mot isolé, la forme à produire (ou `None` pour le garder tel quel).
    fn remplacer_mot(&self, mot: &str) -> Option<String> {
        let norm = normaliser(mot);

        // 1. Même graphie à la casse et aux accents près : on rétablit la forme du vocabulaire.
        //    Les formes normalisées sont uniques (dédoublonnées), donc au plus une correspondance.
        if let Some(i) = self.normalisees.iter().position(|n| *n == norm) {
            return Some(self.entrees[i].forme.clone());
        }

        // 2. Correction floue : noms propres seulement, mot en majuscule, assez long.
        let longueur = norm.chars().count();
        if longueur < LONGUEUR_MIN_FLOUE || !commence_par_majuscule(mot) {
            return None;
        }
        let mut trouve: Option<usize> = None;
        for (i, (entree, n)) in self.entrees.iter().zip(&self.normalisees).enumerate() {
            let lc = n.chars().count();
            // Une distance d'édition 1 ne change pas la longueur de plus d'une lettre : on évite
            // le calcul complet pour les candidats manifestement trop différents.
            if !entree.nom_propre || lc < LONGUEUR_MIN_FLOUE || lc.abs_diff(longueur) > 1 {
                continue;
            }
            if distance_edition(&norm, n) <= 1 {
                if trouve.is_some() {
                    return None; // plusieurs candidats à égalité : pas de choix
                }
                trouve = Some(i);
            }
        }
        trouve.map(|i| self.entrees[i].forme.clone())
    }
}

/// Découpe un texte en segments alternés : mots (lettres et chiffres) et séparateurs.
/// Chaque élément indique s'il s'agit d'un mot.
fn segmenter(texte: &str) -> Vec<(&str, bool)> {
    let mut out = Vec::new();
    let mut debut = 0usize;
    let mut dans_mot: Option<bool> = None;
    for (i, c) in texte.char_indices() {
        let est_mot = c.is_alphanumeric();
        match dans_mot {
            None => dans_mot = Some(est_mot),
            Some(etat) if etat != est_mot => {
                out.push((&texte[debut..i], etat));
                debut = i;
                dans_mot = Some(est_mot);
            }
            _ => {}
        }
    }
    if let Some(etat) = dans_mot {
        out.push((&texte[debut..], etat));
    }
    out
}

fn commence_par_majuscule(mot: &str) -> bool {
    mot.chars().next().is_some_and(|c| c.is_uppercase())
}

/// Minuscules, sans accents usuels du français. Suffisant pour comparer des noms.
fn normaliser(texte: &str) -> String {
    texte
        .chars()
        .flat_map(|c| c.to_lowercase())
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ÿ' => 'y',
            autre => autre,
        })
        .collect()
}

/// Distance de Levenshtein entre deux chaînes (sur les caractères).
fn distance_edition(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut precedente: Vec<usize> = (0..=b.len()).collect();
    let mut courante = vec![0usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        courante[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cout = usize::from(ca != cb);
            courante[j + 1] = (precedente[j + 1] + 1)
                .min(courante[j] + 1)
                .min(precedente[j] + cout);
        }
        std::mem::swap(&mut precedente, &mut courante);
    }
    precedente[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nom(forme: &str) -> Entree {
        Entree {
            forme: forme.to_string(),
            nom_propre: true,
        }
    }

    fn commun(forme: &str) -> Entree {
        Entree {
            forme: forme.to_string(),
            nom_propre: false,
        }
    }

    #[test]
    fn alia_devient_alya_quand_le_nom_est_connu() {
        let lex = Lexique::new([nom("Alya")]);
        let (texte, corr) = lex.corriger("Alia est dans la pièce.");
        assert_eq!(texte, "Alya est dans la pièce.");
        assert_eq!(corr.len(), 1);
        assert_eq!(corr[0].entendu, "Alia");
        assert_eq!(corr[0].forme, "Alya");
        assert_eq!(corr[0].rang, 0);
    }

    #[test]
    fn une_forme_deja_juste_ne_change_pas() {
        let lex = Lexique::new([nom("Alya")]);
        let (texte, corr) = lex.corriger("Alya dort.");
        assert_eq!(texte, "Alya dort.");
        assert!(corr.is_empty());
    }

    #[test]
    fn la_casse_du_vocabulaire_est_retablie_sans_toucher_aux_lettres() {
        let lex = Lexique::new([nom("Obrain")]);
        let (texte, corr) = lex.corriger("le moteur obrain répond");
        assert_eq!(texte, "le moteur Obrain répond");
        assert_eq!(corr.len(), 1);
        assert_eq!(corr[0].entendu, "obrain");
    }

    #[test]
    fn un_candidat_ambigu_ne_declenche_aucune_correction() {
        // « Alia » est à distance 1 de « Alya » ET de « Alla » : pas de choix possible.
        let lex = Lexique::new([nom("Alya"), nom("Alla")]);
        let (texte, corr) = lex.corriger("Alia");
        assert_eq!(texte, "Alia");
        assert!(corr.is_empty());
    }

    #[test]
    fn un_nom_commun_n_est_jamais_corrige_par_flou() {
        let lex = Lexique::new([commun("Chab")]);
        let (texte, _) = lex.corriger("un chat noir");
        assert_eq!(texte, "un chat noir");
    }

    #[test]
    fn un_mot_minuscule_n_est_pas_corrige_par_flou() {
        // Pas de majuscule en tête : la correction floue reste fermée, même pour un nom propre.
        let lex = Lexique::new([nom("Alya")]);
        let (texte, _) = lex.corriger("alia arrive");
        assert_eq!(texte, "alia arrive");
    }

    #[test]
    fn les_mots_trop_courts_restent_intacts() {
        let lex = Lexique::new([nom("Ana")]);
        let (texte, corr) = lex.corriger("Ani court");
        assert_eq!(texte, "Ani court");
        assert!(corr.is_empty());
    }

    #[test]
    fn le_rang_compte_les_mots_pas_les_separateurs() {
        let lex = Lexique::new([nom("Alya")]);
        let (_, corr) = lex.corriger("bonjour, Alia ! Alia encore");
        assert_eq!(corr.iter().map(|c| c.rang).collect::<Vec<_>>(), vec![1, 2]);
    }

    #[test]
    fn contextual_strings_respecte_la_borne_et_l_ordre() {
        let lex = Lexique::new([nom("Alya"), commun("Obrain"), nom("Alya"), nom("  ")]);
        assert_eq!(lex.len(), 2);
        assert_eq!(lex.contextual_strings(1), vec!["Alya".to_string()]);
        assert_eq!(
            lex.contextual_strings(10),
            vec!["Alya".to_string(), "Obrain".to_string()]
        );
    }

    #[test]
    fn un_lexique_vide_ne_touche_a_rien() {
        let lex = Lexique::default();
        let (texte, corr) = lex.corriger("Alia et obrain");
        assert_eq!(texte, "Alia et obrain");
        assert!(corr.is_empty());
    }

    #[test]
    fn une_cible_trop_courte_n_est_jamais_une_correction_floue() {
        // « Ala » fait trois lettres : trop court pour servir de cible à une correction floue.
        let lex = Lexique::new([nom("Ala")]);
        let (texte, corr) = lex.corriger("Alia");
        assert_eq!(texte, "Alia");
        assert!(corr.is_empty());
    }

    #[test]
    fn deux_formes_identiques_a_la_casse_et_aux_accents_pres_ne_font_qu_une_entree() {
        let lex = Lexique::new([nom("Élodie"), nom("elodie"), commun("ÉLODIE")]);
        assert_eq!(lex.len(), 1);
        assert_eq!(lex.contextual_strings(10), vec!["Élodie".to_string()]);
    }

    #[test]
    fn la_distance_d_edition_est_correcte() {
        assert_eq!(distance_edition("alia", "alya"), 1);
        assert_eq!(distance_edition("alia", "alla"), 1);
        assert_eq!(distance_edition("kitten", "sitting"), 3);
        assert_eq!(distance_edition("", "abc"), 3);
    }
}
