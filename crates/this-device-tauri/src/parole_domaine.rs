//! Les termes du domaine (tirés d'Obrain) face à ce que le moteur de reconnaissance a entendu.
//!
//! **D'où viennent les termes.** De la connaissance constituée (le graphe Obrain : entités,
//! projets, personnes, termes des notes) — jamais des dictées. L'appelant les fournit ; ce
//! module ne sait rien du graphe, ni d'Apple, et se teste sans appareil.
//!
//! Trois usages :
//!
//! 1. **Biais avant reconnaissance** — [`Domaine::contextual_strings`] choisit au plus N termes
//!    (100 pour `SFSpeechRecognitionRequest.contextualStrings`), ceux que la conversation
//!    évoque d'abord, puis les plus pondérés.
//! 2. **Passages suspects** — [`Domaine::analyser`] repère, dans un énoncé, les groupes de 1 à
//!    3 mots qui *sonnent* comme un terme du domaine sans en être la graphie (« au brin » →
//!    `obrain`, « Alia » → `Alya`), ceux dont une alternative du moteur pointe vers un terme, et
//!    les mots à faible confiance. Chaque passage porte ses raisons et ses candidats
//!    (terme, score, source) : l'interface les montre, l'usager tranche.
//! 3. **Prononciations apprises** — [`Prononciations`] retient, par interlocuteur, qu'une forme
//!    entendue désigne un terme (une correction confirmée). La suivante est appliquée d'office.
//!
//! Règles de sûreté de la correction automatique (sinon : on signale, on ne touche pas) :
//! - une prononciation **apprise** de cet interlocuteur (ou de tous) l'emporte ;
//! - sinon, la clé phonétique du passage doit être **identique** à celle d'un seul terme, d'au
//!   moins quatre sons, et le moteur ne doit pas être sûr de lui (confiance < 0,9). Un mot seul
//!   de confiance inconnue est corrigé (« Alia » → `Alya`) ; un groupe de plusieurs mots ne l'est
//!   que si le moteur a dit douter d'un de ses mots — « au brun » est aussi du français ;
//! - une différence de casse seule est proposée, jamais imposée (« l'atelier du menuisier ») ;
//! - toute substitution est rendue avec sa trace : rien n'est corrigé en silence.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Seuil sous lequel un mot est dit « à faible confiance ».
pub const SEUIL_FAIBLE_CONFIANCE: f32 = 0.5;
/// Score minimal pour proposer un terme comme candidat.
pub const SCORE_MIN_CANDIDAT: f32 = 0.8;
/// Au-delà de cette confiance, le moteur est réputé sûr : on signale, on ne corrige pas.
const CONFIANCE_SURE: f32 = 0.9;
/// Longueur minimale (en sons) d'une clé pour être comparée.
const CLE_MIN: usize = 3;
/// Longueur minimale (en sons) d'une clé pour une correction automatique.
const CLE_MIN_AUTO: usize = 4;
/// Taille maximale d'un groupe de mots examiné.
const GROUPE_MAX: usize = 3;

/// Un terme du domaine, tel que la connaissance le porte.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Terme {
    /// La graphie à produire (casse et accents exacts).
    pub forme: String,
    /// D'où il vient (« entite », « projet », « personne », « note »…) : affiché, jamais interprété.
    pub source: String,
    /// Importance relative (fréquence, centralité…), ≥ 0.
    pub poids: f32,
}

/// Un mot tel que le moteur l'a rendu.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MotEntendu {
    pub texte: String,
    /// Confiance du moteur dans [0, 1] ; `None` quand le moteur ne la donne pas (partiels).
    #[serde(default)]
    pub confiance: Option<f32>,
    /// Autres lectures proposées par le moteur pour ce mot.
    #[serde(default)]
    pub alternatives: Vec<String>,
}

impl MotEntendu {
    pub fn simple(texte: &str) -> Self {
        Self {
            texte: texte.to_owned(),
            ..Self::default()
        }
    }
}

/// Pourquoi un passage est signalé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Raison {
    /// Le moteur doute de ce mot.
    FaibleConfiance,
    /// Une alternative du moteur est un terme du domaine.
    AlternativeVersTerme,
    /// Le passage sonne comme un terme du domaine.
    ProcheDeTerme,
    /// Cet interlocuteur (ou l'usager) a déjà confirmé ce que cette forme désigne.
    PrononciationApprise,
}

/// Un terme proposé pour un passage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Candidat {
    pub forme: String,
    pub source: String,
    /// Score de ressemblance dans [0, 1].
    pub score: f32,
}

/// Un passage de l'énoncé qui mérite un regard.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Suspicion {
    /// Premier mot du passage (rang dans l'énoncé).
    pub debut: usize,
    /// Mot suivant le dernier (exclusif).
    pub fin: usize,
    /// Le passage tel qu'entendu.
    pub entendu: String,
    pub raisons: Vec<Raison>,
    /// Du meilleur au moins bon ; vide pour un simple doute sans terme proche.
    pub candidats: Vec<Candidat>,
    /// `Some(forme)` si le passage a été remplacé d'office dans [`Analyse::texte`].
    pub corrige_en: Option<String>,
}

/// Le résultat de l'analyse d'un énoncé.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Analyse {
    /// L'énoncé, corrections sûres appliquées.
    pub texte: String,
    /// Les passages signalés, dans l'ordre de l'énoncé.
    pub suspicions: Vec<Suspicion>,
}

/// Les formes entendues qu'un interlocuteur a confirmées : clé phonétique → terme.
///
/// Sérialisable tel quel : l'appelant le range dans le graphe, attaché à l'interlocuteur.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Prononciations {
    /// clé phonétique de la forme entendue → (graphie voulue, nombre de confirmations).
    pub appris: HashMap<String, (String, u32)>,
}

impl Prononciations {
    /// Retient que `entendu` désignait `forme`. Une confirmation contraire remplace l'ancienne.
    pub fn apprendre(&mut self, entendu: &str, forme: &str) {
        let cle = cle_phonetique(entendu);
        if cle.is_empty() {
            return;
        }
        let entree = self
            .appris
            .entry(cle)
            .or_insert_with(|| (forme.to_owned(), 0));
        if entree.0 != forme {
            *entree = (forme.to_owned(), 0);
        }
        entree.1 += 1;
    }

    /// Oublie ce que `entendu` désignait (l'usager a refusé la correction).
    pub fn oublier(&mut self, entendu: &str) {
        self.appris.remove(&cle_phonetique(entendu));
    }

    fn chercher(&self, cle: &str) -> Option<&str> {
        self.appris.get(cle).map(|(forme, _)| forme.as_str())
    }
}

#[derive(Debug, Clone)]
struct TermeIndexe {
    terme: Terme,
    normalise: String,
    cle: String,
}

/// Les termes du domaine, indexés pour la comparaison.
#[derive(Debug, Clone, Default)]
pub struct Domaine {
    termes: Vec<TermeIndexe>,
}

impl Domaine {
    /// Indexe les termes. Doublons (même graphie normalisée) fusionnés : le plus lourd reste.
    pub fn new(termes: impl IntoIterator<Item = Terme>) -> Self {
        let mut index: Vec<TermeIndexe> = Vec::new();
        for terme in termes {
            let normalise = normaliser(terme.forme.trim());
            if normalise.is_empty() {
                continue;
            }
            let cle = cle_phonetique(&terme.forme);
            match index.iter_mut().find(|t| t.normalise == normalise) {
                Some(t) if t.terme.poids >= terme.poids => {}
                Some(t) => t.terme = terme,
                None => index.push(TermeIndexe {
                    terme,
                    normalise,
                    cle,
                }),
            }
        }
        index.sort_by(|a, b| b.terme.poids.total_cmp(&a.terme.poids));
        Self { termes: index }
    }

    pub fn len(&self) -> usize {
        self.termes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.termes.is_empty()
    }

    /// Au plus `max` termes pour le moteur : d'abord ceux que `contexte` évoque, puis les plus
    /// pondérés.
    pub fn contextual_strings(&self, contexte: &str, max: usize) -> Vec<String> {
        let mots: Vec<String> = mots(contexte).map(|(_, m)| normaliser(m)).collect();
        let cles: Vec<String> = mots.iter().map(|m| cle_phonetique(m)).collect();
        let evoque = |t: &TermeIndexe| {
            let premier = t.normalise.split_whitespace().next().unwrap_or("");
            mots.iter().any(|m| m == premier) || (t.cle.len() >= CLE_MIN && cles.contains(&t.cle))
        };
        let (mut devant, derriere): (Vec<&TermeIndexe>, Vec<&TermeIndexe>) =
            self.termes.iter().partition(|t| evoque(t));
        devant.extend(derriere);
        devant
            .into_iter()
            .take(max)
            .map(|t| t.terme.forme.clone())
            .collect()
    }

    /// Analyse un texte brut (aucune confiance connue).
    pub fn analyser_texte(&self, texte: &str, prononciations: &[&Prononciations]) -> Analyse {
        let entendus: Vec<MotEntendu> = mots(texte).map(|(_, m)| MotEntendu::simple(m)).collect();
        self.analyser(&entendus, prononciations)
    }

    /// Repère les passages suspects et applique les corrections sûres.
    ///
    /// `prononciations` : celles de l'interlocuteur d'abord, puis celles communes à tous.
    pub fn analyser(&self, entendus: &[MotEntendu], prononciations: &[&Prononciations]) -> Analyse {
        let propres: Vec<String> = entendus.iter().map(|m| nettoyer(&m.texte)).collect();
        let mut propositions: Vec<Suspicion> = Vec::new();

        for debut in 0..entendus.len() {
            for taille in 1..=GROUPE_MAX.min(entendus.len() - debut) {
                let fin = debut + taille;
                let groupe = &propres[debut..fin];
                if groupe.iter().any(String::is_empty) {
                    break;
                }
                let joint = groupe.join(" ");
                if let Some(s) = self.examiner(entendus, debut, fin, &joint, prononciations) {
                    propositions.push(s);
                }
            }
        }

        // Garder les meilleurs passages sans chevauchement : appris d'abord, puis score, puis
        // le plus long.
        propositions.sort_by(|a, b| {
            let rang = |s: &Suspicion| s.raisons.contains(&Raison::PrononciationApprise);
            rang(b)
                .cmp(&rang(a))
                .then(meilleur(b).total_cmp(&meilleur(a)))
                .then((b.fin - b.debut).cmp(&(a.fin - a.debut)))
        });
        let mut pris = vec![false; entendus.len()];
        let mut suspicions: Vec<Suspicion> = Vec::new();
        for s in propositions {
            if pris[s.debut..s.fin].iter().any(|p| *p) {
                continue;
            }
            pris[s.debut..s.fin].iter_mut().for_each(|p| *p = true);
            suspicions.push(s);
        }

        // Les doutes du moteur sans terme proche restent signalés.
        for (rang, mot) in entendus.iter().enumerate() {
            if !pris[rang] && faible(mot) && !propres[rang].is_empty() {
                suspicions.push(Suspicion {
                    debut: rang,
                    fin: rang + 1,
                    entendu: mot.texte.clone(),
                    raisons: vec![Raison::FaibleConfiance],
                    candidats: Vec::new(),
                    corrige_en: None,
                });
            }
        }
        suspicions.sort_by_key(|s| s.debut);

        let texte = recomposer(entendus, &suspicions);
        Analyse { texte, suspicions }
    }

    fn examiner(
        &self,
        entendus: &[MotEntendu],
        debut: usize,
        fin: usize,
        joint: &str,
        prononciations: &[&Prononciations],
    ) -> Option<Suspicion> {
        let groupe = &entendus[debut..fin];
        let normalise = normaliser(joint);
        let cle = cle_phonetique(joint);
        if cle.len() < CLE_MIN {
            return None;
        }
        // Déjà la graphie d'un terme : rien à dire. À la casse près, on le signale sans corriger :
        // un nom de domaine peut aussi être un mot courant (« l'atelier du menuisier »).
        if let Some(t) = self.termes.iter().find(|t| t.normalise == normalise) {
            if t.terme.forme != joint && t.terme.forme.chars().any(char::is_uppercase) {
                return Some(Suspicion {
                    debut,
                    fin,
                    entendu: texte_groupe(groupe),
                    raisons: vec![Raison::ProcheDeTerme],
                    candidats: vec![candidat(t, 1.0)],
                    corrige_en: None,
                });
            }
            return None;
        }

        let mut raisons = Vec::new();
        let mut candidats: Vec<Candidat> = Vec::new();
        let mut corrige_en = None;

        // 1. Prononciation apprise.
        if let Some(forme) = prononciations.iter().find_map(|p| p.chercher(&cle)) {
            raisons.push(Raison::PrononciationApprise);
            let source = self
                .termes
                .iter()
                .find(|t| t.terme.forme == forme)
                .map_or_else(|| "appris".to_owned(), |t| t.terme.source.clone());
            candidats.push(Candidat {
                forme: forme.to_owned(),
                source,
                score: 1.0,
            });
            corrige_en = Some(forme.to_owned());
        }

        // 2. Une alternative du moteur est un terme (mot seul).
        if fin - debut == 1 {
            for alt in &groupe[0].alternatives {
                let n = normaliser(&nettoyer(alt));
                if let Some(t) = self.termes.iter().find(|t| t.normalise == n) {
                    pousser(&mut raisons, Raison::AlternativeVersTerme);
                    ajouter(&mut candidats, candidat(t, 0.95));
                }
            }
        }

        // 3. Ressemblance phonétique (et orthographique, pour départager).
        let mut identiques = 0;
        for t in &self.termes {
            if t.cle.len() < CLE_MIN {
                continue;
            }
            let ecart = t.cle.chars().count().abs_diff(cle.chars().count());
            if ecart > 2 {
                continue;
            }
            let phon = similarite(&cle, &t.cle);
            let ortho = trigrammes(&normalise, &t.normalise);
            let score = if phon >= 1.0 {
                0.9 + 0.1 * ortho
            } else {
                0.8 * phon + 0.2 * ortho
            };
            if score >= SCORE_MIN_CANDIDAT {
                if phon >= 1.0 {
                    identiques += 1;
                }
                pousser(&mut raisons, Raison::ProcheDeTerme);
                ajouter(&mut candidats, candidat(t, score));
            }
        }
        if candidats.is_empty() {
            return None;
        }
        candidats.sort_by(|a, b| b.score.total_cmp(&a.score));

        let doute = groupe.iter().any(faible);
        if doute {
            raisons.insert(0, Raison::FaibleConfiance);
        }

        if corrige_en.is_none() {
            let sur = groupe
                .iter()
                .all(|m| m.confiance.is_some_and(|c| c >= CONFIANCE_SURE));
            // Un groupe de mots courants peut être un vrai homophone (« au brun » / obrain) :
            // il n'est remplacé que si le moteur a dit douter d'au moins un de ses mots.
            let groupe_douteux = fin - debut == 1
                || groupe
                    .iter()
                    .any(|m| m.confiance.is_some_and(|c| c < CONFIANCE_SURE));
            let pointe = raisons.contains(&Raison::AlternativeVersTerme);
            let premier = &candidats[0];
            let cle_premier = cle_phonetique(&premier.forme);
            let homophone_sur = identiques == 1
                && cle_premier == cle
                && cle.chars().count() >= CLE_MIN_AUTO
                && (!sur || pointe)
                && groupe_douteux;
            // Le moteur doute, et sa propre alternative est un terme.
            let alternative_suivie = pointe && doute;
            if homophone_sur || alternative_suivie {
                corrige_en = Some(premier.forme.clone());
            }
        }

        Some(Suspicion {
            debut,
            fin,
            entendu: texte_groupe(groupe),
            raisons,
            candidats,
            corrige_en,
        })
    }
}

fn candidat(t: &TermeIndexe, score: f32) -> Candidat {
    Candidat {
        forme: t.terme.forme.clone(),
        source: t.terme.source.clone(),
        score,
    }
}

fn pousser(raisons: &mut Vec<Raison>, r: Raison) {
    if !raisons.contains(&r) {
        raisons.push(r);
    }
}

fn ajouter(candidats: &mut Vec<Candidat>, c: Candidat) {
    match candidats.iter_mut().find(|x| x.forme == c.forme) {
        Some(x) => x.score = x.score.max(c.score),
        None => candidats.push(c),
    }
}

fn meilleur(s: &Suspicion) -> f32 {
    s.candidats.first().map_or(0.0, |c| c.score)
}

fn faible(m: &MotEntendu) -> bool {
    m.confiance.is_some_and(|c| c < SEUIL_FAIBLE_CONFIANCE)
}

fn texte_groupe(groupe: &[MotEntendu]) -> String {
    groupe
        .iter()
        .map(|m| m.texte.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Recompose l'énoncé, en gardant la ponctuation collée aux mots remplacés.
fn recomposer(entendus: &[MotEntendu], suspicions: &[Suspicion]) -> String {
    let mut sortie: Vec<String> = Vec::new();
    let mut rang = 0;
    while rang < entendus.len() {
        match suspicions
            .iter()
            .find(|s| s.debut == rang && s.corrige_en.is_some())
        {
            Some(s) => {
                let (avant, _) = bords(&entendus[s.debut].texte);
                let (_, apres) = bords(&entendus[s.fin - 1].texte);
                sortie.push(format!(
                    "{avant}{}{apres}",
                    s.corrige_en.as_deref().unwrap_or("")
                ));
                rang = s.fin;
            }
            None => {
                sortie.push(entendus[rang].texte.clone());
                rang += 1;
            }
        }
    }
    sortie.join(" ")
}

/// Ponctuation en tête et en queue d'un mot.
fn bords(mot: &str) -> (&str, &str) {
    let debut = mot.len() - mot.trim_start_matches(|c: char| !c.is_alphanumeric()).len();
    let fin = mot.trim_end_matches(|c: char| !c.is_alphanumeric()).len();
    if fin <= debut {
        return (mot, "");
    }
    (&mot[..debut], &mot[fin..])
}

/// Le mot sans la ponctuation qui l'entoure.
fn nettoyer(mot: &str) -> String {
    mot.trim_matches(|c: char| !c.is_alphanumeric()).to_owned()
}

/// Les mots d'un texte, avec leur position en octets.
fn mots(texte: &str) -> impl Iterator<Item = (usize, &str)> {
    texte
        .split_whitespace()
        .map(move |m| (m.as_ptr() as usize - texte.as_ptr() as usize, m))
}

/// Minuscules, sans accents usuels du français.
pub fn normaliser(texte: &str) -> String {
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

/// Clé phonétique approchée du français : deux graphies qui se prononcent pareil donnent la même
/// clé (« au brin » / « obrain » → `obr1`, « Alia » / « Alya » → `alia`). Les espaces disparaissent :
/// un terme entendu en plusieurs mots se compare à sa graphie d'un seul tenant.
///
/// Sons codés sur un caractère : `1` = in/ain/ein/un, `2` = an/en, `3` = on, `8` = ou.
pub fn cle_phonetique(texte: &str) -> String {
    let mut sons: Vec<String> = Vec::new();
    for mot in texte.split(|c: char| !c.is_alphanumeric()) {
        let mot = normaliser_pour_sons(mot);
        if !mot.is_empty() {
            sons.push(sons_du_mot(&mot));
        }
    }
    let mut cle = String::new();
    for c in sons.concat().chars() {
        if !cle.ends_with(c) {
            cle.push(c);
        }
    }
    cle
}

fn normaliser_pour_sons(mot: &str) -> String {
    mot.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'ç' => 's',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            autre => autre,
        })
        .collect::<String>()
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ÿ' => 'y',
            autre => autre,
        })
        .collect()
}

fn voyelle(c: Option<char>) -> bool {
    matches!(c, Some('a' | 'e' | 'i' | 'o' | 'u' | 'y'))
}

/// Les sons d'un mot normalisé.
fn sons_du_mot(mot: &str) -> String {
    let c: Vec<char> = mot.chars().collect();
    let n = c.len();
    let a = |i: usize| c.get(i).copied();
    let commence =
        |i: usize, motif: &str| motif.chars().enumerate().all(|(k, m)| a(i + k) == Some(m));
    // Une nasale : le motif suivi d'une consonne (autre que n/m) ou de la fin du mot.
    let nasale = |i: usize, motif: &str| {
        let suite = a(i + motif.chars().count());
        commence(i, motif) && !voyelle(suite) && !matches!(suite, Some('n' | 'm'))
    };

    let mut s = String::new();
    let mut i = 0;
    while i < n {
        let (son, pas): (&str, usize) = if commence(i, "eau") {
            ("o", 3)
        } else if nasale(i, "ain") || nasale(i, "ein") || nasale(i, "aim") {
            ("1", 3)
        } else if nasale(i, "in")
            || nasale(i, "im")
            || nasale(i, "un")
            || nasale(i, "um")
            || nasale(i, "yn")
        {
            ("1", 2)
        } else if nasale(i, "an") || nasale(i, "am") || nasale(i, "en") || nasale(i, "em") {
            ("2", 2)
        } else if nasale(i, "on") || nasale(i, "om") {
            ("3", 2)
        } else if commence(i, "au") {
            ("o", 2)
        } else if commence(i, "ou") {
            ("8", 2)
        } else if commence(i, "ai") || commence(i, "ei") {
            ("e", 2)
        } else if commence(i, "ph") {
            ("f", 2)
        } else if commence(i, "th") {
            ("t", 2)
        } else if commence(i, "ch") || commence(i, "sh") {
            ("x", 2)
        } else if commence(i, "qu") || commence(i, "ck") {
            ("k", 2)
        } else if commence(i, "gu") && matches!(a(i + 2), Some('e' | 'i' | 'y')) {
            ("g", 2)
        } else {
            let son = match c[i] {
                'c' if matches!(a(i + 1), Some('e' | 'i' | 'y')) => "s",
                'c' | 'k' | 'q' => "k",
                'g' if matches!(a(i + 1), Some('e' | 'i' | 'y')) => "j",
                'h' => "",
                'y' => "i",
                'w' => "v",
                'z' => "s",
                's' if voyelle(a(i.wrapping_sub(1))) && voyelle(a(i + 1)) && i > 0 => "s",
                'x' => "ks",
                autre => {
                    s.push(autre);
                    i += 1;
                    continue;
                }
            };
            (son, 1)
        };
        s.push_str(son);
        i += pas;
    }

    // Finales muettes, et « -er » / « -ez » prononcés « é ».
    if s.ends_with("er") || s.ends_with("ez") {
        s.truncate(s.len() - 1);
    }
    while s.chars().count() > 2 && matches!(s.chars().last(), Some('s' | 't' | 'd' | 'x' | 'p')) {
        s.pop();
    }
    if s.chars().count() > 2 && s.ends_with('e') {
        s.pop();
    }
    s
}

/// Ressemblance de deux clés dans [0, 1] (1 = identiques).
fn similarite(a: &str, b: &str) -> f32 {
    let long = a.chars().count().max(b.chars().count());
    if long == 0 {
        return 0.0;
    }
    1.0 - distance_edition(a, b) as f32 / long as f32
}

/// Recouvrement des trigrammes (Jaccard) de deux graphies, espaces retirés.
fn trigrammes(a: &str, b: &str) -> f32 {
    fn ensemble(s: &str) -> Vec<String> {
        let c: Vec<char> = format!("  {}  ", s.replace(' ', "")).chars().collect();
        let mut v: Vec<String> = c.windows(3).map(|w| w.iter().collect()).collect();
        v.sort();
        v.dedup();
        v
    }
    let (ea, eb) = (ensemble(a), ensemble(b));
    let communs = ea.iter().filter(|t| eb.contains(t)).count();
    let total = ea.len() + eb.len() - communs;
    if total == 0 {
        0.0
    } else {
        communs as f32 / total as f32
    }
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

    fn terme(forme: &str, source: &str, poids: f32) -> Terme {
        Terme {
            forme: forme.into(),
            source: source.into(),
            poids,
        }
    }

    fn domaine() -> Domaine {
        Domaine::new([
            terme("obrain", "projet", 5.0),
            terme("Alya", "personne", 4.0),
            terme("this-rs", "projet", 3.0),
            terme("Atelier", "projet", 3.0),
            terme("Tauri", "entite", 1.0),
        ])
    }

    fn mot(texte: &str, confiance: f32) -> MotEntendu {
        MotEntendu {
            texte: texte.into(),
            confiance: Some(confiance),
            alternatives: vec![],
        }
    }

    #[test]
    fn les_cles_rapprochent_ce_qui_se_prononce_pareil() {
        assert_eq!(cle_phonetique("au brin"), cle_phonetique("obrain"));
        assert_eq!(cle_phonetique("Alia"), cle_phonetique("Alya"));
        assert_eq!(cle_phonetique("O'Brain"), cle_phonetique("obrain"));
        assert_ne!(cle_phonetique("brin"), cle_phonetique("obrain"));
        assert_ne!(cle_phonetique("maison"), cle_phonetique("obrain"));
    }

    #[test]
    fn au_brin_sans_confiance_est_signale_pas_corrige() {
        let a = domaine().analyser_texte("je travaille sur au brin ce matin", &[]);
        assert_eq!(a.texte, "je travaille sur au brin ce matin");
        let s = &a.suspicions[0];
        assert_eq!((s.debut, s.fin, s.entendu.as_str()), (3, 5, "au brin"));
        assert_eq!(s.candidats[0].forme, "obrain");
        assert_eq!(s.corrige_en, None);
    }

    #[test]
    fn au_brin_devient_obrain_avec_sa_trace() {
        let entendus = [
            mot("je", 0.95),
            mot("travaille", 0.95),
            mot("sur", 0.95),
            mot("au", 0.6),
            mot("brin", 0.7),
            mot("ce", 0.95),
            mot("matin", 0.95),
        ];
        let a = domaine().analyser(&entendus, &[]);
        assert_eq!(a.texte, "je travaille sur obrain ce matin");
        assert_eq!(a.suspicions.len(), 1);
        let s = &a.suspicions[0];
        assert_eq!((s.debut, s.fin), (3, 5));
        assert_eq!(s.entendu, "au brin");
        assert_eq!(s.corrige_en.as_deref(), Some("obrain"));
        assert_eq!(s.candidats[0].source, "projet");
        assert!(s.raisons.contains(&Raison::ProcheDeTerme));
    }

    #[test]
    fn alia_devient_alya_et_la_ponctuation_reste() {
        let a = domaine().analyser_texte("Dis bonjour à Alia.", &[]);
        assert_eq!(a.texte, "Dis bonjour à Alya.");
        assert_eq!(a.suspicions[0].entendu, "Alia.");
    }

    #[test]
    fn la_casse_d_un_terme_est_proposee_pas_imposee() {
        let a = domaine().analyser_texte("on ouvre atelier", &[]);
        assert_eq!(a.texte, "on ouvre atelier");
        assert_eq!(a.suspicions[0].candidats[0].forme, "Atelier");
        assert_eq!(a.suspicions[0].corrige_en, None);
    }

    #[test]
    fn des_voisins_d_un_terme_ne_sont_pas_des_termes() {
        let d = domaine();
        for phrase in [
            "il prend un bain au bain public",
            "allez y vite",
            "au brun foncé",
            "il a mis la toile",
        ] {
            let a = d.analyser_texte(phrase, &[]);
            assert_eq!(a.texte, phrase, "{:?}", a.suspicions);
        }
    }

    #[test]
    fn la_bonne_graphie_ne_dit_rien() {
        let a = domaine().analyser_texte("obrain et Alya dans Atelier", &[]);
        assert!(a.suspicions.is_empty(), "{:?}", a.suspicions);
        assert_eq!(a.texte, "obrain et Alya dans Atelier");
    }

    #[test]
    fn aucun_faux_positif_sur_des_phrases_courantes() {
        let d = domaine();
        for phrase in [
            "un brin d'herbe dans le jardin",
            "il fait beau ce matin et la maison est calme",
            "je vais à la boulangerie acheter du pain",
            "elle a lu le livre au bord de l'eau",
            "on se voit demain pour en parler",
            "le train arrive à quai dans une heure",
        ] {
            let a = d.analyser_texte(phrase, &[]);
            assert!(a.suspicions.is_empty(), "{phrase} → {:?}", a.suspicions);
            assert_eq!(a.texte, phrase);
        }
    }

    #[test]
    fn un_moteur_sur_de_lui_est_signale_pas_corrige() {
        let entendus = [mot("parle", 0.95), mot("à", 0.95), mot("Alia", 0.97)];
        let a = domaine().analyser(&entendus, &[]);
        assert_eq!(a.texte, "parle à Alia");
        assert_eq!(a.suspicions.len(), 1);
        assert_eq!(a.suspicions[0].corrige_en, None);
        assert_eq!(a.suspicions[0].candidats[0].forme, "Alya");
    }

    #[test]
    fn un_doute_sans_terme_proche_reste_signale() {
        let entendus = [mot("le", 0.9), mot("chafouin", 0.3), mot("dort", 0.9)];
        let a = domaine().analyser(&entendus, &[]);
        assert_eq!(a.suspicions.len(), 1);
        assert_eq!(a.suspicions[0].raisons, vec![Raison::FaibleConfiance]);
        assert!(a.suspicions[0].candidats.is_empty());
        assert_eq!(a.texte, "le chafouin dort");
    }

    #[test]
    fn une_alternative_du_moteur_vers_un_terme_est_suivie_si_le_moteur_doute() {
        let mut m = mot("Tori", 0.3);
        m.alternatives = vec!["Tauri".into()];
        let a = domaine().analyser(&[mot("avec", 0.9), m], &[]);
        assert_eq!(a.texte, "avec Tauri");
        let s = &a.suspicions[0];
        assert!(s.raisons.contains(&Raison::FaibleConfiance));
        assert!(s.raisons.contains(&Raison::AlternativeVersTerme));
    }

    #[test]
    fn la_prononciation_d_un_interlocuteur_est_appliquee_d_office() {
        // Cet interlocuteur dit « obi brain » pour obrain : aucune règle ne le devine.
        let mut p = Prononciations::default();
        p.apprendre("obi brain", "obrain");
        let entendus = [mot("lance", 0.95), mot("obi", 0.97), mot("brain", 0.97)];
        let d = domaine();
        assert_eq!(d.analyser(&entendus, &[]).texte, "lance obi brain");
        let a = d.analyser(&entendus, &[&p]);
        assert_eq!(a.texte, "lance obrain");
        assert_eq!(a.suspicions[0].raisons[0], Raison::PrononciationApprise);
        // Un autre interlocuteur n'en hérite pas.
        assert_eq!(
            d.analyser(&entendus, &[&Prononciations::default()]).texte,
            "lance obi brain"
        );
    }

    #[test]
    fn une_correction_refusee_s_oublie() {
        let mut p = Prononciations::default();
        p.apprendre("obi brain", "obrain");
        p.oublier("obi brain");
        let a = domaine().analyser_texte("lance obi brain", &[&p]);
        assert_eq!(a.texte, "lance obi brain");
    }

    #[test]
    fn les_prononciations_se_rangent_et_se_relisent() {
        let mut p = Prononciations::default();
        p.apprendre("Alia", "Alya");
        p.apprendre("Alia", "Alya");
        let json = serde_json::to_string(&p).unwrap();
        let relu: Prononciations = serde_json::from_str(&json).unwrap();
        assert_eq!(relu, p);
        assert_eq!(relu.appris.values().next().unwrap().1, 2);
    }

    #[test]
    fn le_contexte_fait_passer_ses_termes_devant() {
        let d = domaine();
        assert_eq!(d.contextual_strings("", 2), vec!["obrain", "Alya"]);
        assert_eq!(
            d.contextual_strings("on parle de tauri", 2),
            vec!["Tauri", "obrain"]
        );
        assert_eq!(d.contextual_strings("x", 100).len(), 5);
    }

    #[test]
    fn les_doublons_se_fusionnent_au_plus_lourd() {
        let d = Domaine::new([terme("Obrain", "note", 1.0), terme("obrain", "projet", 5.0)]);
        assert_eq!(d.len(), 1);
        assert_eq!(d.contextual_strings("", 10), vec!["obrain"]);
    }
}
