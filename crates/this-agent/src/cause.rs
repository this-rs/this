//! # Une cause se prouve par intersection, pas par récit
//!
//! `evidence` confronte « j'ai fait », « j'ai noté », « je me souviens » aux étapes du run.
//! Une affirmation de **cause** (« la cause est… », « cause confirmée », « c'est parce que… »)
//! n'est pas de cette famille : aucune étape ne l'« écrit ». Elle se tient sur trois objets
//! de graphe, que ce module rend purs (sans entrée/sortie, sans horloge, sans regex).
//!
//! ## 1. Les justifications : un hypergraphe de Horn, et son point fixe minimal
//!
//! Les sommets sont des faits (observations ou affirmations). Une justification est une
//! hyper-arête `P → c` : « si tous les faits de `P` sont acquis, `c` l'est ». Les
//! **axiomes** (observations réellement faites) sont acquis d'office. L'ensemble des faits
//! acquis est le **plus petit point fixe** de l'opérateur « ajoute ce que une justification
//! dont les prémisses sont acquises conclut » ([`fermeture`]) :
//!
//! - monotone : ajouter un axiome ou une justification n'enlève jamais un fait acquis ;
//! - **un cycle sans axiome n'acquiert rien** : `a → b`, `b → a` ne prouvent ni `a` ni `b`.
//!   C'est la propriété qui interdit de se prouver soi-même ;
//! - linéaire en la taille du graphe (compteurs de prémisses manquantes, Dowling–Gallier).
//!
//! ## 2. Les portées : une équivalence engendrée par des identités OBSERVÉES
//!
//! Une observation parle d'un objet (sa **portée**) : le relais local, le relais oneway.
//! Elle ne soutient une affirmation que si les deux portées sont dans la même classe de
//! l'équivalence engendrée (union-find, réflexive, symétrique, transitive) par les identités
//! **observées** entre portées. Une identité supposée n'est pas une arête : sans elle, deux
//! portées voisines restent deux classes. C'est exactement l'erreur qu'on veut interdire :
//! « j'ai mesuré le serveur local » ne prouve rien de « le serveur distant ».
//!
//! ## 3. L'identifiabilité : l'intersection des hypothèses compatibles
//!
//! Chaque observation dit à quelles hypothèses de cause elle est **compatible**. Les
//! observations de la portée de l'affirmation, prises ensemble, laissent un ensemble de
//! candidats : l'intersection des ensembles compatibles, restreinte à l'univers déclaré des
//! rivales. Cette intersection est monotone (chaque observation la réduit ou la laisse) et
//! **ne dépend pas de l'ordre** des observations.
//!
//! - candidats = `{h}` : la cause `h` est [`Standing::Proven`] ;
//! - `h` absent des candidats : [`Standing::Contradicted`] ;
//! - plusieurs candidats : [`Standing::Underdetermined`] — l'observation est vraie mais ne
//!   **discrimine** pas (un « HTTP 400 » est compatible avec toutes les causes d'un 400) ;
//! - aucune observation dans la portée : [`Standing::NoEvidence`].
//!
//! ## Ce que ce module ne prétend pas
//!
//! `Proven` est **relatif à l'univers déclaré** : si la vraie cause n'est pas parmi les
//! rivales, l'intersection peut se réduire à tort à `{h}`. L'hôte doit donc y inscrire une
//! hypothèse résiduelle (« autre ») compatible avec toute observation qui ne l'exclut pas.
//! Et un modèle de langage ne fournit pas les ensembles compatibles : c'est l'hôte qui les
//! déduit des corps de réponse qu'il a LUS, jamais le récit.

use std::collections::{BTreeSet, HashMap};

/// Ce que les observations disent d'une affirmation de cause.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    /// Les observations de la portée ne laissent que cette cause parmi les rivales.
    Proven,
    /// Les observations sont compatibles avec plusieurs causes : aucune n'est prouvée. La
    /// liste est triée.
    Underdetermined(Vec<String>),
    /// Les observations de la portée excluent cette cause.
    Contradicted,
    /// Aucune observation dans la portée de l'affirmation : le récit est seul.
    NoEvidence,
}

impl Standing {
    /// Ce qui manque, en une proposition, pour le rappel au modèle.
    pub fn manque(&self) -> Option<String> {
        match self {
            Self::Proven => None,
            Self::NoEvidence => Some(
                "aucune observation de cet objet dans ce run ne la soutient (une mesure faite sur un autre objet n'est pas une mesure de celui-ci)"
                    .to_string(),
            ),
            Self::Underdetermined(candidats) => Some(format!(
                "ce que le run a observé reste compatible avec plusieurs causes ({}) : il faut une observation qui les départage",
                candidats.join(", ")
            )),
            Self::Contradicted => {
                Some("ce que le run a observé exclut cette cause".to_string())
            }
        }
    }
}

/// Un fait observé : sur quel objet, et avec quelles causes il est compatible.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    /// L'objet observé (« relais-local », « oneway »).
    pub portee: String,
    /// Les causes que cette observation n'exclut pas. Vide : elle les exclut toutes
    /// (observation incompatible avec l'univers, donc contradictoire).
    pub compatibles: Vec<String>,
}

/// Une équivalence de portées par union-find avec compression de chemin.
struct Classes {
    parent: HashMap<String, String>,
}

impl Classes {
    fn new() -> Self {
        Self {
            parent: HashMap::new(),
        }
    }

    fn racine(&mut self, x: &str) -> String {
        let mut courant = x.to_string();
        while let Some(p) = self.parent.get(&courant).cloned() {
            if p == courant {
                break;
            }
            courant = p;
        }
        // Compression de chemin.
        let racine = courant;
        let mut suivant = x.to_string();
        while let Some(p) = self.parent.get(&suivant).cloned() {
            if p == racine {
                break;
            }
            self.parent.insert(suivant.clone(), racine.clone());
            suivant = p;
        }
        racine
    }

    fn unir(&mut self, a: &str, b: &str) {
        let (ra, rb) = (self.racine(a), self.racine(b));
        self.parent.entry(ra.clone()).or_insert_with(|| ra.clone());
        self.parent.entry(rb.clone()).or_insert_with(|| rb.clone());
        if ra != rb {
            self.parent.insert(ra, rb);
        }
    }
}

/// Ce que valent les observations pour l'affirmation « la cause de la panne de `portee` est
/// `hypothese` », parmi les rivales de `univers`.
///
/// `identites` : les équivalences de portées **observées** (jamais supposées). `hypothese`
/// est ajoutée à l'univers si l'hôte l'a omise.
pub fn standing(
    hypothese: &str,
    portee: &str,
    univers: &[String],
    observations: &[Observation],
    identites: &[(String, String)],
) -> Standing {
    let mut classes = Classes::new();
    for (a, b) in identites {
        classes.unir(a, b);
    }
    let cible = classes.racine(portee);
    let mut candidats: BTreeSet<String> = univers.iter().cloned().collect();
    candidats.insert(hypothese.to_string());
    let mut vues = 0usize;
    for o in observations {
        if classes.racine(&o.portee) != cible {
            continue;
        }
        vues += 1;
        let permises: BTreeSet<&str> = o.compatibles.iter().map(String::as_str).collect();
        candidats.retain(|c| permises.contains(c.as_str()));
    }
    if vues == 0 {
        return Standing::NoEvidence;
    }
    if !candidats.contains(hypothese) {
        return Standing::Contradicted;
    }
    if candidats.len() == 1 {
        Standing::Proven
    } else {
        Standing::Underdetermined(candidats.into_iter().collect())
    }
}

/// Une justification : si toutes les `premisses` sont acquises, `conclusion` l'est.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Justification {
    pub premisses: Vec<String>,
    pub conclusion: String,
}

/// L'ensemble des faits acquis : le plus petit point fixe des `justifications` à partir des
/// `axiomes` (les observations réellement faites). Triée.
///
/// Un fait qui ne repose que sur un cycle de justifications n'est pas acquis. Une
/// justification sans prémisse est un axiome déguisé : elle est acquise d'office, comme le
/// ferait une clause de Horn sans corps ; l'hôte ne doit pas en écrire pour un récit.
pub fn fermeture(axiomes: &[String], justifications: &[Justification]) -> Vec<String> {
    // Compteurs de prémisses manquantes (sans doublon : `{a, a}` compte une prémisse).
    let mut manquantes: Vec<usize> = justifications
        .iter()
        .map(|j| j.premisses.iter().collect::<BTreeSet<_>>().len())
        .collect();
    let mut utilisee_par: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, j) in justifications.iter().enumerate() {
        for p in j.premisses.iter().collect::<BTreeSet<_>>() {
            utilisee_par.entry(p.as_str()).or_default().push(i);
        }
    }
    let mut acquis: BTreeSet<String> = BTreeSet::new();
    let mut file: Vec<String> = axiomes.to_vec();
    for (i, j) in justifications.iter().enumerate() {
        if manquantes[i] == 0 {
            file.push(j.conclusion.clone());
        }
    }
    while let Some(fait) = file.pop() {
        if !acquis.insert(fait.clone()) {
            continue;
        }
        if let Some(regles) = utilisee_par.get(fait.as_str()) {
            for &i in regles {
                manquantes[i] -= 1;
                if manquantes[i] == 0 {
                    file.push(justifications[i].conclusion.clone());
                }
            }
        }
    }
    acquis.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(x: &str) -> String {
        x.to_string()
    }

    fn univers() -> Vec<String> {
        [
            "contexte_trop_long",
            "format_refuse",
            "droit_refuse",
            "autre",
        ]
        .iter()
        .map(|x| s(x))
        .collect()
    }

    fn obs(portee: &str, compatibles: &[&str]) -> Observation {
        Observation {
            portee: s(portee),
            compatibles: compatibles.iter().map(|x| s(x)).collect(),
        }
    }

    #[test]
    fn une_mesure_d_un_autre_objet_ne_prouve_rien() {
        // L'erreur d'origine : le serveur LOCAL a été mesuré, l'affirmation parle d'ONEWAY.
        let o = [obs("relais-local", &["contexte_trop_long"])];
        let st = standing("contexte_trop_long", "oneway", &univers(), &o, &[]);
        assert_eq!(st, Standing::NoEvidence);
        assert!(st.manque().unwrap().contains("autre objet"));
    }

    #[test]
    fn une_identite_observee_ouvre_la_portee_une_identite_supposee_non() {
        let o = [obs("relais-local", &["contexte_trop_long"])];
        let observee = [(s("relais-local"), s("oneway"))];
        assert_eq!(
            standing("contexte_trop_long", "oneway", &univers(), &o, &observee),
            Standing::Proven
        );
        // Sans l'arête, la même observation reste hors portée : l'identité n'a pas été vue.
        assert_eq!(
            standing("contexte_trop_long", "oneway", &univers(), &o, &[]),
            Standing::NoEvidence
        );
    }

    #[test]
    fn l_identite_est_transitive_et_symetrique() {
        let o = [obs("c", &["contexte_trop_long"])];
        let ids = [(s("a"), s("b")), (s("c"), s("b"))];
        assert_eq!(
            standing("contexte_trop_long", "a", &univers(), &o, &ids),
            Standing::Proven
        );
    }

    #[test]
    fn un_http_400_seul_ne_departage_rien() {
        // « HTTP 400 » est compatible avec toute cause qui produit un 400.
        let o = [obs(
            "oneway",
            &["contexte_trop_long", "format_refuse", "autre"],
        )];
        match standing("contexte_trop_long", "oneway", &univers(), &o, &[]) {
            Standing::Underdetermined(c) => {
                assert_eq!(
                    c,
                    vec![s("autre"), s("contexte_trop_long"), s("format_refuse")]
                );
            }
            autre => panic!("{autre:?}"),
        }
    }

    #[test]
    fn le_corps_lu_departage_et_une_observation_contraire_contredit() {
        let a = obs("oneway", &["contexte_trop_long", "format_refuse", "autre"]);
        let corps = obs("oneway", &["contexte_trop_long"]);
        assert_eq!(
            standing(
                "contexte_trop_long",
                "oneway",
                &univers(),
                &[a.clone(), corps],
                &[]
            ),
            Standing::Proven
        );
        let contraire = obs("oneway", &["format_refuse"]);
        assert_eq!(
            standing(
                "contexte_trop_long",
                "oneway",
                &univers(),
                &[a, contraire],
                &[]
            ),
            Standing::Contradicted
        );
    }

    #[test]
    fn l_intersection_ne_depend_pas_de_l_ordre_et_ne_fait_que_reduire() {
        let a = obs("x", &["contexte_trop_long", "format_refuse", "autre"]);
        let b = obs("x", &["contexte_trop_long", "droit_refuse", "autre"]);
        let c = obs("x", &["contexte_trop_long", "autre"]);
        let permutations = [
            [a.clone(), b.clone(), c.clone()],
            [c.clone(), a.clone(), b.clone()],
            [b.clone(), c.clone(), a.clone()],
        ];
        let reference = standing("contexte_trop_long", "x", &univers(), &permutations[0], &[]);
        for p in &permutations {
            assert_eq!(
                standing("contexte_trop_long", "x", &univers(), p, &[]),
                reference
            );
        }
        // Monotonie : ajouter une observation n'élargit jamais l'ensemble des candidats.
        let taille = |o: &[Observation]| match standing("autre", "x", &univers(), o, &[]) {
            Standing::Underdetermined(c) => c.len(),
            Standing::Proven => 1,
            _ => 0,
        };
        assert!(taille(&permutations[0][..2]) <= taille(&permutations[0][..1]));
        assert!(taille(&permutations[0]) <= taille(&permutations[0][..2]));
    }

    #[test]
    fn une_observation_sans_compatible_contredit_tout() {
        let o = [obs("x", &[])];
        assert_eq!(
            standing("contexte_trop_long", "x", &univers(), &o, &[]),
            Standing::Contradicted
        );
    }

    fn j(p: &[&str], c: &str) -> Justification {
        Justification {
            premisses: p.iter().map(|x| s(x)).collect(),
            conclusion: s(c),
        }
    }

    #[test]
    fn la_fermeture_suit_les_chaines_et_les_diamants() {
        let js = [
            j(&["o1"], "a"),
            j(&["o2"], "b"),
            j(&["a", "b"], "c"),
            j(&["c"], "d"),
        ];
        assert_eq!(
            fermeture(&[s("o1"), s("o2")], &js),
            vec![s("a"), s("b"), s("c"), s("d"), s("o1"), s("o2")]
        );
        // Une prémisse manque : rien en aval.
        assert_eq!(fermeture(&[s("o1")], &js), vec![s("a"), s("o1")]);
    }

    #[test]
    fn un_cycle_sans_axiome_n_acquiert_rien() {
        // Se prouver soi-même : a ⇐ b et b ⇐ a ne tiennent pas debout.
        let js = [j(&["b"], "a"), j(&["a"], "b")];
        assert!(fermeture(&[], &js).is_empty());
        // Avec un axiome qui amorce le cycle, les deux sont acquis.
        assert_eq!(fermeture(&[s("a")], &js), vec![s("a"), s("b")]);
    }

    #[test]
    fn la_fermeture_est_monotone_et_ignore_les_doublons_de_premisses() {
        let js = [j(&["a", "a"], "b"), j(&["b"], "c")];
        let petit = fermeture(&[s("a")], &js);
        assert_eq!(petit, vec![s("a"), s("b"), s("c")]);
        let grand = fermeture(&[s("a"), s("z")], &js);
        assert!(petit.iter().all(|f| grand.contains(f)));
        // Plus de justifications : jamais moins de faits acquis.
        let mut plus = js.to_vec();
        plus.push(j(&["z"], "w"));
        assert!(fermeture(&[s("a"), s("z")], &plus).len() >= grand.len());
    }

    #[test]
    fn une_cause_derivee_exige_toutes_ses_premisses_observees() {
        // « cause confirmée » ⇐ {corps lu, même objet} : sans l'un des deux, rien.
        let js = [j(&["corps_lu", "meme_objet"], "cause_confirmee")];
        assert!(!fermeture(&[s("corps_lu")], &js).contains(&s("cause_confirmee")));
        assert!(fermeture(&[s("corps_lu"), s("meme_objet")], &js).contains(&s("cause_confirmee")));
    }
}
