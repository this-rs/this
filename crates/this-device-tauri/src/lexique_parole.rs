//! Vocabulaire de l'usage pour la reconnaissance vocale, et correction prudente de ses sorties.
//!
//! **Aucune liste déclarée.** Le vocabulaire est appris de ce que l'usager écrit lui-même, et
//! des corrections qu'il fait :
//!
//! - [`Lexique::depuis_usage`] retient les noms propres d'usage : les mots que l'usager écrit
//!   avec une majuscule **au milieu** d'une phrase, au moins N fois. Une majuscule en début de
//!   phrase ne compte pas (elle est grammaticale).
//! - [`Lexique::apprendre`] retient une correction confirmée (« au brain » → « Obrain ») : la
//!   suivante est appliquée automatiquement, sans nouvelle confirmation.
//!
//! Deux usages, un seul vocabulaire :
//!
//! 1. **Biais avant reconnaissance** — [`Lexique::contextual_strings`] fournit la liste que le
//!    moteur natif reçoit (`SFSpeechRecognitionRequest.contextualStrings` sur macOS).
//! 2. **Correction après reconnaissance** — [`Lexique::corriger`] rétablit une forme connue, et
//!    chaque substitution est rendue avec sa trace ([`Correction`]) : rien n'est corrigé en
//!    silence.
//!
//! Règles de sûreté de la correction, de la plus forte à la plus faible :
//! 1. une correction **apprise** (confirmée par l'usager) l'emporte, expression la plus longue
//!    d'abord ;
//! 2. une forme d'usage dont la graphie normalisée (minuscules, sans accents) est identique est
//!    rétablie dans sa casse exacte — aucune lettre n'est changée ;
//! 3. une correction floue (distance d'édition 1) ne vise que le vocabulaire d'usage, ne
//!    s'applique qu'à un mot commençant par une majuscule, de quatre lettres au moins, et
//!    seulement s'il n'existe **qu'un** candidat. L'ambiguïté n'est pas une identité.
//!
//! Le module ne sait rien d'Apple et se teste sans appareil. Il ne persiste rien : la
//! persistance (le graphe Obrain) appartient à l'appelant.

use std::collections::HashMap;

use serde::Serialize;

/// Longueur minimale (en caractères normalisés) pour qu'une correction floue soit tentée.
const LONGUEUR_MIN_FLOUE: usize = 4;

/// Caractères qui terminent une phrase : le mot suivant commence une phrase.
const FIN_DE_PHRASE: &[char] = &['.', '!', '?', '\n', ':', ';'];

/// Une substitution effectuée, avec sa trace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Correction {
    /// Le texte tel que le moteur l'a rendu.
    pub entendu: String,
    /// La graphie qui le remplace.
    pub forme: String,
    /// Position du mot dans le texte, en nombre de mots (les séparateurs ne comptent pas).
    pub rang: usize,
}

/// Une forme du vocabulaire d'usage.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entree {
    /// La graphie à produire (casse et accents exacts).
    forme: String,
    /// La graphie normalisée, calculée une fois.
    normalisee: String,
}

/// Vocabulaire appris de l'usage, et corrections confirmées.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lexique {
    /// Noms propres d'usage, du plus fréquent au moins fréquent.
    entrees: Vec<Entree>,
    /// Corrections confirmées : suite de mots normalisés → graphie voulue. Triées par longueur
    /// décroissante pour que l'expression la plus longue l'emporte.
    apprises: Vec<(Vec<String>, String)>,
}

/// Statistiques d'un mot sur l'ensemble des textes de l'usager.
#[derive(Default)]
struct Statistique {
    /// Graphies observées, avec leur nombre d'occurrences.
    graphies: HashMap<String, usize>,
    /// Occurrences avec une majuscule au milieu d'une phrase.
    milieu_majuscule: usize,
}

impl Lexique {
    /// Apprend le vocabulaire d'usage à partir des textes écrits par l'usager.
    ///
    /// Un mot devient nom propre d'usage s'il apparaît avec une majuscule au milieu d'une phrase
    /// au moins `min_occurrences` fois (au moins une, quelle que soit la valeur passée).
    pub fn depuis_usage<'a>(
        textes: impl IntoIterator<Item = &'a str>,
        min_occurrences: usize,
    ) -> Self {
        let mut stats: HashMap<String, Statistique> = HashMap::new();
        for texte in textes {
            let mut debut_de_phrase = true;
            for (debut, fin, est_mot) in segmenter(texte) {
                let segment = &texte[debut..fin];
                if !est_mot {
                    if segment.contains(FIN_DE_PHRASE) {
                        debut_de_phrase = true;
                    }
                    continue;
                }
                let stat = stats.entry(normaliser(segment)).or_default();
                *stat.graphies.entry(segment.to_string()).or_insert(0) += 1;
                if !debut_de_phrase && commence_par_majuscule(segment) {
                    stat.milieu_majuscule += 1;
                }
                debut_de_phrase = false;
            }
        }

        let seuil = min_occurrences.max(1);
        let mut retenus: Vec<(usize, String, String)> = stats
            .into_iter()
            .filter(|(_, s)| s.milieu_majuscule >= seuil)
            .map(|(normalisee, s)| {
                let forme = graphie_canonique(&s.graphies);
                (s.milieu_majuscule, normalisee, forme)
            })
            .collect();
        // Ordre déterministe : le plus fréquent d'abord, puis par graphie normalisée.
        retenus.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

        Self {
            entrees: retenus
                .into_iter()
                .map(|(_, normalisee, forme)| Entree { forme, normalisee })
                .collect(),
            apprises: Vec::new(),
        }
    }

    /// Enregistre une correction confirmée par l'usager : ce que le moteur a rendu (`entendu`)
    /// et ce qu'il voulait (`voulu`). La graphie voulue entre dans le vocabulaire.
    ///
    /// Une nouvelle correction pour la même suite de mots remplace la précédente.
    pub fn apprendre(&mut self, entendu: &str, voulu: &str) {
        let cle = mots_normalises(entendu);
        let voulu = voulu.trim();
        if cle.is_empty() || voulu.is_empty() {
            return;
        }
        let normalisee = normaliser(voulu);
        if !self.entrees.iter().any(|e| e.normalisee == normalisee) {
            self.entrees.push(Entree {
                forme: voulu.to_string(),
                normalisee,
            });
        }
        match self.apprises.iter_mut().find(|(c, _)| *c == cle) {
            Some(existante) => existante.1 = voulu.to_string(),
            None => self.apprises.push((cle, voulu.to_string())),
        }
        self.apprises
            .sort_by_key(|(cle, _)| std::cmp::Reverse(cle.len()));
    }

    /// Nombre de formes du vocabulaire d'usage.
    pub fn len(&self) -> usize {
        self.entrees.len()
    }

    /// `true` si aucune forme n'a été apprise.
    pub fn is_empty(&self) -> bool {
        self.entrees.is_empty()
    }

    /// Les formes à transmettre au moteur de reconnaissance, bornées à `max`, par fréquence.
    pub fn contextual_strings(&self, max: usize) -> Vec<String> {
        self.entrees
            .iter()
            .take(max)
            .map(|e| e.forme.clone())
            .collect()
    }

    /// Corrige un texte reconnu. Renvoie le texte corrigé et la liste des substitutions.
    pub fn corriger(&self, texte: &str) -> (String, Vec<Correction>) {
        let segments = segmenter(texte);
        let mots: Vec<usize> = segments
            .iter()
            .enumerate()
            .filter(|(_, s)| s.2)
            .map(|(i, _)| i)
            .collect();

        // Remplacement décidé à partir d'un segment : (dernier segment couvert, nouveau texte).
        let mut remplacements: Vec<Option<(usize, String)>> = vec![None; segments.len()];
        let mut corrections = Vec::new();

        let mut k = 0;
        while k < mots.len() {
            let Some((portee, forme)) = self.correction_au(texte, &segments, &mots, k) else {
                k += 1;
                continue;
            };
            let debut = mots[k];
            let fin = mots[k + portee - 1];
            let entendu = &texte[segments[debut].0..segments[fin].1];
            if entendu != forme {
                corrections.push(Correction {
                    entendu: entendu.to_string(),
                    forme: forme.clone(),
                    rang: k,
                });
                remplacements[debut] = Some((fin, forme));
            }
            k += portee;
        }

        let mut sortie = String::with_capacity(texte.len());
        let mut i = 0;
        while i < segments.len() {
            match &remplacements[i] {
                Some((fin, forme)) => {
                    sortie.push_str(forme);
                    i = fin + 1;
                }
                None => {
                    let (debut, fin, _) = segments[i];
                    sortie.push_str(&texte[debut..fin]);
                    i += 1;
                }
            }
        }
        (sortie, corrections)
    }

    /// Décide, à partir du mot d'indice `k`, la portée (en mots) et la graphie à produire.
    fn correction_au(
        &self,
        texte: &str,
        segments: &[(usize, usize, bool)],
        mots: &[usize],
        k: usize,
    ) -> Option<(usize, String)> {
        let mot_a = |j: usize| {
            let (debut, fin, _) = segments[mots[j]];
            &texte[debut..fin]
        };

        // 1. Correction apprise : la plus longue d'abord (la liste est triée ainsi).
        for (cle, voulu) in &self.apprises {
            let portee = cle.len();
            if k + portee <= mots.len() && (0..portee).all(|j| normaliser(mot_a(k + j)) == cle[j]) {
                return Some((portee, voulu.clone()));
            }
        }

        let mot = mot_a(k);
        let norm = normaliser(mot);

        // 2. Même graphie à la casse et aux accents près.
        if let Some(entree) = self.entrees.iter().find(|e| e.normalisee == norm) {
            return Some((1, entree.forme.clone()));
        }

        // 3. Correction floue : vocabulaire d'usage, mot en majuscule, assez long, candidat unique.
        let longueur = norm.chars().count();
        if longueur < LONGUEUR_MIN_FLOUE || !commence_par_majuscule(mot) {
            return None;
        }
        let mut trouve: Option<&Entree> = None;
        for entree in &self.entrees {
            let lc = entree.normalisee.chars().count();
            // Une distance d'édition 1 ne change pas la longueur de plus d'une lettre : on évite
            // le calcul complet pour les candidats manifestement trop différents.
            if lc < LONGUEUR_MIN_FLOUE || lc.abs_diff(longueur) > 1 {
                continue;
            }
            if distance_edition(&norm, &entree.normalisee) <= 1 {
                if trouve.is_some() {
                    return None; // plusieurs candidats à égalité : pas de choix
                }
                trouve = Some(entree);
            }
        }
        trouve.map(|e| (1, e.forme.clone()))
    }
}

/// Mots normalisés d'un texte, dans l'ordre (les séparateurs sont ignorés).
fn mots_normalises(texte: &str) -> Vec<String> {
    segmenter(texte)
        .into_iter()
        .filter(|s| s.2)
        .map(|(debut, fin, _)| normaliser(&texte[debut..fin]))
        .collect()
}

/// La graphie la plus fréquente parmi celles qui commencent par une majuscule. À égalité, la
/// plus petite en ordre lexicographique : le résultat ne dépend pas de l'ordre de parcours.
fn graphie_canonique(graphies: &HashMap<String, usize>) -> String {
    graphies
        .iter()
        .filter(|(g, _)| commence_par_majuscule(g))
        .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(g, _)| g.clone())
        .unwrap_or_default()
}

/// Découpe un texte en segments contigus : `(début, fin, est_un_mot)` en offsets d'octets.
/// Un mot est une suite de caractères alphanumériques ; le reste est un séparateur.
fn segmenter(texte: &str) -> Vec<(usize, usize, bool)> {
    let mut out = Vec::new();
    let mut debut = 0usize;
    let mut etat: Option<bool> = None;
    for (i, c) in texte.char_indices() {
        let est_mot = c.is_alphanumeric();
        match etat {
            None => etat = Some(est_mot),
            Some(precedent) if precedent != est_mot => {
                out.push((debut, i, precedent));
                debut = i;
                etat = Some(est_mot);
            }
            _ => {}
        }
    }
    if let Some(precedent) = etat {
        out.push((debut, texte.len(), precedent));
    }
    out
}

fn commence_par_majuscule(mot: &str) -> bool {
    mot.chars().next().is_some_and(char::is_uppercase)
}

/// Minuscules, sans accents usuels du français. Suffisant pour comparer des noms.
fn normaliser(texte: &str) -> String {
    texte
        .chars()
        .flat_map(char::to_lowercase)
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

    /// Un lexique appris de deux phrases où `Alya` apparaît au milieu, deux fois.
    fn lexique_alya() -> Lexique {
        Lexique::depuis_usage(["Je pense à Alya ce matin.", "Dis bonne nuit à Alya."], 2)
    }

    #[test]
    fn alia_devient_alya_apres_usage() {
        let lex = lexique_alya();
        let (texte, corr) = lex.corriger("Alia est dans la pièce.");
        assert_eq!(texte, "Alya est dans la pièce.");
        assert_eq!(corr.len(), 1);
        assert_eq!(corr[0].entendu, "Alia");
        assert_eq!(corr[0].forme, "Alya");
        assert_eq!(corr[0].rang, 0);
    }

    #[test]
    fn une_seule_occurrence_ne_suffit_pas() {
        let lex = Lexique::depuis_usage(["Je pense à Alya."], 2);
        let (texte, corr) = lex.corriger("Alia");
        assert_eq!(texte, "Alia");
        assert!(corr.is_empty());
    }

    #[test]
    fn une_majuscule_de_debut_de_phrase_ne_compte_pas() {
        // « Alya » ouvre chaque phrase : la majuscule est grammaticale, pas un indice de nom.
        let lex = Lexique::depuis_usage(["Alya arrive. Alya dort."], 2);
        assert!(lex.is_empty());
        let (texte, _) = lex.corriger("Alia");
        assert_eq!(texte, "Alia");
    }

    #[test]
    fn une_forme_deja_juste_ne_change_pas() {
        let lex = lexique_alya();
        let (texte, corr) = lex.corriger("Alya dort.");
        assert_eq!(texte, "Alya dort.");
        assert!(corr.is_empty());
    }

    #[test]
    fn la_casse_d_usage_est_retablie_sans_toucher_aux_lettres() {
        let lex = Lexique::depuis_usage(["le moteur Obrain répond", "Obrain tourne"], 1);
        let (texte, corr) = lex.corriger("le moteur obrain répond");
        assert_eq!(texte, "le moteur Obrain répond");
        assert_eq!(corr.len(), 1);
        assert_eq!(corr[0].entendu, "obrain");
    }

    #[test]
    fn un_candidat_ambigu_ne_declenche_aucune_correction() {
        // « Alia » est à distance 1 de « Alya » ET de « Alla » : pas de choix possible.
        let lex = Lexique::depuis_usage(["avec Alya et avec Alla", "chez Alya, chez Alla"], 2);
        let (texte, corr) = lex.corriger("Alia");
        assert_eq!(texte, "Alia");
        assert!(corr.is_empty());
    }

    #[test]
    fn un_mot_minuscule_n_est_pas_corrige_par_flou() {
        // Pas de majuscule en tête : la correction floue reste fermée.
        let (texte, _) = lexique_alya().corriger("alia arrive");
        assert_eq!(texte, "alia arrive");
    }

    #[test]
    fn une_cible_trop_courte_n_est_jamais_une_correction_floue() {
        // « Ana » fait trois lettres : trop court pour servir de cible à une correction floue.
        let lex = Lexique::depuis_usage(["à Ana et à Ana"], 2);
        let (texte, corr) = lex.corriger("Ani court");
        assert_eq!(texte, "Ani court");
        assert!(corr.is_empty());
    }

    #[test]
    fn une_correction_apprise_s_applique_a_une_expression_de_deux_mots() {
        // « au brain » ne peut pas être trouvé par distance : il faut l'avoir appris.
        let mut lex = Lexique::default();
        lex.apprendre("au brain", "Obrain");
        let (texte, corr) = lex.corriger("je lance au brain maintenant");
        assert_eq!(texte, "je lance Obrain maintenant");
        assert_eq!(corr.len(), 1);
        assert_eq!(corr[0].entendu, "au brain");
        assert_eq!(corr[0].rang, 2);
    }

    #[test]
    fn la_correction_apprise_l_emporte_sur_le_flou() {
        let mut lex = lexique_alya();
        lex.apprendre("Alia", "Aliya");
        let (texte, _) = lex.corriger("Alia");
        assert_eq!(texte, "Aliya");
    }

    #[test]
    fn apprendre_une_forme_la_rend_disponible_au_moteur() {
        let mut lex = Lexique::default();
        lex.apprendre("au brain", "Obrain");
        assert_eq!(lex.contextual_strings(10), vec!["Obrain".to_string()]);
    }

    #[test]
    fn une_nouvelle_correction_pour_la_meme_suite_remplace_l_ancienne() {
        let mut lex = Lexique::default();
        lex.apprendre("au brain", "Obrain");
        lex.apprendre("au brain", "Obrain Labs");
        let (texte, _) = lex.corriger("au brain");
        assert_eq!(texte, "Obrain Labs");
    }

    #[test]
    fn apprendre_ignore_les_entrees_vides() {
        let mut lex = Lexique::default();
        lex.apprendre("   ", "Obrain");
        lex.apprendre("au brain", "  ");
        assert!(lex.is_empty());
        assert!(lex.apprises.is_empty());
    }

    #[test]
    fn le_rang_compte_les_mots_pas_les_separateurs() {
        let (_, corr) = lexique_alya().corriger("bonjour, Alia ! Alia encore");
        assert_eq!(corr.iter().map(|c| c.rang).collect::<Vec<_>>(), vec![1, 2]);
    }

    #[test]
    fn contextual_strings_respecte_la_borne_et_la_frequence() {
        let lex = Lexique::depuis_usage(
            ["avec Obrain et avec Alya.", "avec Alya et avec Obrain."],
            2,
        );
        // À égalité de fréquence, l'ordre alphabétique normalisé départage.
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
    fn la_distance_d_edition_est_correcte() {
        assert_eq!(distance_edition("alia", "alya"), 1);
        assert_eq!(distance_edition("alia", "alla"), 1);
        assert_eq!(distance_edition("kitten", "sitting"), 3);
        assert_eq!(distance_edition("", "abc"), 3);
    }
}
