//! Le chœur : combien de modèles reçoivent un même tour, et lequel parle.
//!
//! Le routeur décide **une** paire par tour ([`Route`]). Le chœur est la
//! question d'après : combien de paires reçoivent ce tour en parallèle, et
//! laquelle des réponses est celle qu'on montre — et qu'on prononce.
//!
//! ## Pourquoi ici, et pas dans l'application
//!
//! Le routeur a déjà classé les perdantes : [`Decision::alternatives`] rend les
//! candidates **notées**, la meilleure d'abord, avec leur `score` et leur
//! `rejected`. Un plan de branches n'a donc aucun score à calculer — il prend
//! les N premières éligibles. Écrire ce choix dans une application créerait un
//! second arbitre, qui divergerait du premier au premier tour venu.
//!
//! ## Ce que ce module ne fait pas
//!
//! Ni réseau, ni horloge, ni exécution : il dit **qui** recevrait le tour et
//! **qui** parle. Lancer N runs, régler leurs budgets, couper les autres,
//! c'est l'hôte — et l'interruption (« la personne reprend la parole ») doit
//! atteindre toutes les branches d'un coup, voir
//! [`Cancel::group`](crate::Cancel::group).
//!
//! ## Le défaut ne change rien
//!
//! [`Chorus::Solo`] et [`Arbitration::Directe`] sont les valeurs par défaut, et
//! le plan qu'elles produisent est exactement celui d'avant ce module : une
//! route, celle du routeur.
//!
//! [`Decision::alternatives`]: super::decide::Decision

use serde::{Deserialize, Serialize};

use super::candidate::{Pick, same_pair};
use super::decide::Alternative;
use super::router::Route;

/// Le plus grand nombre de branches qu'un tour peut ouvrir.
///
/// Trois, et pas « autant que le pool en contient » : chaque branche est un run
/// entier (son contexte, ses outils, son coût), et un tour qui part en six
/// exemplaires ne se relit plus.
pub const MAX_BRANCHES: usize = 3;

/// Combien de modèles reçoivent le même tour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Chorus {
    /// Un seul modèle : le comportement d'avant le chœur.
    #[default]
    Solo,
    /// Deux modèles.
    Deux,
    /// Trois modèles ([`MAX_BRANCHES`]).
    Trois,
}

impl Chorus {
    /// Le nombre de branches demandé, borné par [`MAX_BRANCHES`].
    pub fn branches(self) -> usize {
        match self {
            Self::Solo => 1,
            Self::Deux => 2,
            Self::Trois => MAX_BRANCHES,
        }
    }

    /// Ce qu'un nombre de branches veut dire. Un chiffre venu d'un réglage
    /// rangé ne peut pas dépasser le plafond : il retombe sur `Trois`.
    pub fn from_branches(n: usize) -> Self {
        match n {
            0 | 1 => Self::Solo,
            2 => Self::Deux,
            _ => Self::Trois,
        }
    }
}

/// Qui parle, quand plusieurs branches ont répondu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Arbitration {
    /// La branche unique parle, quoi qu'elle dise. Le comportement d'avant.
    #[default]
    Directe,
    /// La première branche qui a conclu sans demander d'outil parle : les
    /// autres continuent. C'est ce qui masque la latence d'un modèle lent.
    Premiere,
    /// La branche la mieux notée par le routeur parle, à la fin.
    Meilleure,
    /// Personne ne parle : l'appelant enchaîne un tour de synthèse. Ce module
    /// ne le construit pas — il dit seulement que la réponse n'est aucune des
    /// branches prise seule.
    Synthese,
}

impl Arbitration {
    /// Une branche parle-t-elle directement, ou faut-il un tour de plus ?
    pub fn speaks_directly(self) -> bool {
        !matches!(self, Self::Synthese)
    }
}

/// Pourquoi le plan a retenu ce nombre de branches.
///
/// Nommé, et jamais un booléen muet : une dégradation silencieuse (trois
/// branches demandées, une seule partie) se lit comme un chœur qui n'a jamais
/// fonctionné, et personne ne peut le distinguer d'un tour ordinaire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum ChorusWhy {
    /// Le chœur n'a pas été demandé.
    Solo,
    /// Autant de branches que demandé.
    Demande,
    /// Moins que demandé : le budget ne peut pas réserver les autres.
    Budget { demandees: usize, retenues: usize },
    /// Moins que demandé : le pool n'a pas assez de paires éligibles.
    Candidats { demandees: usize, retenues: usize },
    /// Aucune paire du tout : le routeur n'a rien rendu, l'hôte garde son repli.
    AucunePaire,
}

/// Ce que la conversation demande au chœur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BranchRequest {
    /// Combien de modèles reçoivent le tour.
    pub chorus: Chorus,
    /// Qui parle parmi eux.
    pub arbitration: Arbitration,
    /// Combien de réservations le budget peut honorer **maintenant**, la
    /// branche principale comprise. `None` : aucune limite connue de ce côté.
    ///
    /// C'est le seul chiffre que ce module accepte du dehors, et il est une
    /// mesure de l'hôte (le ledger), pas une politique : le plan ne décide
    /// jamais combien d'argent il a.
    pub reservable: Option<usize>,
}

/// Les branches d'un tour, décidées.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchPlan {
    /// Les paires, la mieux notée d'abord. Vide seulement quand le routeur n'a
    /// rendu aucune paire (`ChorusWhy::AucunePaire`).
    pub routes: Vec<Route>,
    /// Qui parle. Replié sur [`Arbitration::Directe`] dès qu'il n'y a qu'une
    /// branche : arbitrer entre une réponse et elle-même n'a pas de sens.
    pub arbitration: Arbitration,
    /// Pourquoi ce nombre — jamais deviné par l'appelant.
    pub why: ChorusWhy,
}

impl BranchPlan {
    /// Une seule branche, la paire du routeur : le comportement d'avant.
    pub fn une(route: Route) -> Self {
        Self {
            routes: vec![route],
            arbitration: Arbitration::Directe,
            why: ChorusWhy::Solo,
        }
    }

    /// Le nombre de branches réellement retenues.
    pub fn len(&self) -> usize {
        self.routes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.routes.is_empty()
    }
}

/// Ce qu'une branche a rendu, une fois son tour fini.
///
/// L'ordre du tableau que reçoit [`speaker`] est l'ordre d'**arrivée** (la
/// première qui a fini d'abord), pas l'ordre du plan : c'est ce qui permet à
/// [`Arbitration::Premiere`] de masquer la latence. `index` nomme la branche du
/// plan, lui.
#[derive(Debug, Clone, PartialEq)]
pub struct BranchIssue {
    /// Le rang de la branche dans le plan (0 = la mieux notée).
    pub index: usize,
    /// Le texte du tour. Vide : la branche n'a rien dit (elle a demandé un
    /// outil, ou elle a été coupée).
    pub text: String,
    /// Nombre d'appels d'outils demandés dans ce tour. Un tour qui appelle un
    /// outil n'a rien conclu : il attend son résultat.
    pub calls: usize,
    /// L'utilité de la paire, telle que le routeur l'a notée.
    pub score: Option<f64>,
    /// Le run a conclu (fin normale), et n'a pas été coupé.
    pub complete: bool,
}

/// Le plan d'un tour : quelles paires le reçoivent, et qui parle.
///
/// `choisie` et `classement` sont ceux de la décision du routeur
/// (`decision.chosen`, `decision.alternatives`) : ce module ne renote rien.
pub fn plan_branches(
    choisie: Option<&Pick>,
    classement: &[Alternative],
    demande: BranchRequest,
) -> BranchPlan {
    let mut picks: Vec<&Pick> = Vec::new();
    if let Some(pick) = choisie {
        picks.push(pick);
    }
    for alternative in classement {
        // Une paire rejetée par un filtre dur n'est pas une branche : elle a
        // déjà dit pourquoi elle ne pouvait pas servir ce tour.
        if alternative.rejected.is_some() {
            continue;
        }
        if picks.iter().any(|p| same_pair(p, &alternative.pick)) {
            continue;
        }
        picks.push(&alternative.pick);
    }

    let Some(_) = picks.first() else {
        return BranchPlan {
            routes: Vec::new(),
            arbitration: Arbitration::Directe,
            why: ChorusWhy::AucunePaire,
        };
    };

    let demandees = demande.chorus.branches().clamp(1, MAX_BRANCHES);
    let plafond = picks.len();
    let retenues = demandees
        .min(plafond)
        .min(demande.reservable.unwrap_or(usize::MAX))
        // Un plan ne descend jamais sous une branche : le tour existe, et
        // « zéro branche » n'est pas un plan. Si le budget ne peut pas en
        // payer une seule, c'est au budget de refuser le tour — pas au plan
        // de le rendre muet.
        .max(1);

    let routes: Vec<Route> = picks
        .iter()
        .take(retenues)
        .map(|p| Route::of(p.provider_id.clone(), &p.model))
        .collect();

    let why = if demandees == 1 {
        ChorusWhy::Solo
    } else if retenues >= demandees {
        ChorusWhy::Demande
    } else if demande
        .reservable
        .is_some_and(|reservable| reservable < demandees && reservable < plafond)
    {
        ChorusWhy::Budget {
            demandees,
            retenues,
        }
    } else {
        ChorusWhy::Candidats {
            demandees,
            retenues,
        }
    };

    BranchPlan {
        routes,
        // Une seule branche ne s'arbitre pas : on retombe sur le comportement
        // d'avant plutôt que de payer une synthèse à un seul son de cloche.
        arbitration: if retenues <= 1 {
            Arbitration::Directe
        } else {
            demande.arbitration
        },
        why,
    }
}

/// La branche qui parle, s'il y en a une.
///
/// Rend le `index` de la branche retenue, dans les termes de [`BranchIssue`].
/// `None` veut dire **personne ne parle** : soit une synthèse suit
/// ([`Arbitration::Synthese`]), soit aucun tour n'a rien dit.
pub fn speaker(arbitration: Arbitration, issues: &[BranchIssue]) -> Option<usize> {
    match arbitration {
        Arbitration::Synthese => None,
        Arbitration::Directe => issues.first().map(|issue| issue.index),
        Arbitration::Premiere => issues
            .iter()
            .find(|issue| issue.complete && issue.calls == 0 && !issue.text.trim().is_empty())
            .map(|issue| issue.index),
        Arbitration::Meilleure => issues
            .iter()
            .filter(|issue| !issue.text.trim().is_empty())
            .max_by(|a, b| {
                let score = |issue: &BranchIssue| issue.score.unwrap_or(f64::NEG_INFINITY);
                score(a)
                    .total_cmp(&score(b))
                    // Égalité de note : la branche la mieux classée par le
                    // routeur l'emporte, donc le plus petit index.
                    .then_with(|| b.index.cmp(&a.index))
            })
            .map(|issue| issue.index),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(provider: &str, model: &str) -> Pick {
        Pick::new(provider, model)
    }

    fn alternative(provider: &str, model: &str, score: f64) -> Alternative {
        Alternative {
            pick: pick(provider, model),
            score: Some(score),
            rejected: None,
        }
    }

    fn issue(index: usize, text: &str, calls: usize, score: f64) -> BranchIssue {
        BranchIssue {
            index,
            text: text.to_string(),
            calls,
            score: Some(score),
            complete: true,
        }
    }

    fn trois() -> Chorus {
        Chorus::Trois
    }

    /// Le témoin de non-régression : sans chœur, le plan est la paire du
    /// routeur et rien d'autre.
    #[test]
    fn sans_choeur_le_plan_est_la_paire_du_routeur() {
        let choisie = pick("nvidia", "deepseek-v3");
        let plan = plan_branches(
            Some(&choisie),
            &[alternative("openrouter", "minimax", 0.5)],
            BranchRequest::default(),
        );
        assert_eq!(plan.routes, vec![Route::of("nvidia", "deepseek-v3")]);
        assert_eq!(plan.arbitration, Arbitration::Directe);
        assert_eq!(plan.why, ChorusWhy::Solo);
    }

    /// Les branches sont les alternatives DÉJÀ classées par le routeur : aucun
    /// nouveau score n'est calculé, et une paire rejetée n'en est pas une.
    #[test]
    fn le_choeur_prend_les_alternatives_deja_classees() {
        let choisie = pick("nvidia", "deepseek-v3");
        let mut rejetee = alternative("local", "trop-petit", 0.1);
        rejetee.rejected = Some(super::super::candidate::RejectReason::ContextTooSmall {
            need: 100_000,
            have: Some(8_000),
        });
        let plan = plan_branches(
            Some(&choisie),
            &[
                alternative("openrouter", "minimax", 0.7),
                rejetee,
                alternative("openai", "gpt-x", 0.6),
            ],
            BranchRequest {
                chorus: trois(),
                ..BranchRequest::default()
            },
        );
        assert_eq!(
            plan.routes,
            vec![
                Route::of("nvidia", "deepseek-v3"),
                Route::of("openrouter", "minimax"),
                Route::of("openai", "gpt-x"),
            ],
            "l'ordre du routeur est l'ordre du chœur, et la rejetée est écartée"
        );
        assert_eq!(plan.why, ChorusWhy::Demande);
    }

    /// Une paire qui est à la fois la choisie et une alternative ne compte
    /// qu'une fois : trois branches doivent être trois modèles.
    #[test]
    fn une_paire_ne_compte_qu_une_fois() {
        let choisie = pick("nvidia", "deepseek-v3");
        let plan = plan_branches(
            Some(&choisie),
            &[
                alternative("nvidia", "deepseek-v3", 0.9),
                alternative("openrouter", "minimax", 0.7),
            ],
            BranchRequest {
                chorus: trois(),
                ..BranchRequest::default()
            },
        );
        assert_eq!(plan.len(), 2);
        assert_eq!(
            plan.why,
            ChorusWhy::Candidats {
                demandees: 3,
                retenues: 2
            }
        );
    }

    /// Le budget réserve, il ne décide pas : le plan se replie et le DIT.
    #[test]
    fn le_budget_replie_le_choeur_et_le_dit() {
        let plan = plan_branches(
            Some(&pick("nvidia", "deepseek-v3")),
            &[
                alternative("openrouter", "minimax", 0.7),
                alternative("openai", "gpt-x", 0.6),
            ],
            BranchRequest {
                chorus: trois(),
                arbitration: Arbitration::Meilleure,
                reservable: Some(1),
            },
        );
        assert_eq!(plan.len(), 1);
        assert_eq!(
            plan.why,
            ChorusWhy::Budget {
                demandees: 3,
                retenues: 1
            }
        );
        // Une branche ne s'arbitre pas.
        assert_eq!(plan.arbitration, Arbitration::Directe);
    }

    /// Un pool court est un motif DIFFÉRENT d'un budget court : l'interface
    /// doit pouvoir dire lequel des deux a replié le chœur.
    #[test]
    fn un_pool_court_n_est_pas_un_budget_court() {
        let plan = plan_branches(
            Some(&pick("nvidia", "deepseek-v3")),
            &[alternative("openrouter", "minimax", 0.7)],
            BranchRequest {
                chorus: trois(),
                reservable: Some(3),
                ..BranchRequest::default()
            },
        );
        assert_eq!(
            plan.why,
            ChorusWhy::Candidats {
                demandees: 3,
                retenues: 2
            }
        );
    }

    #[test]
    fn aucune_paire_rend_un_plan_vide_et_le_nomme() {
        let plan = plan_branches(None, &[], BranchRequest::default());
        assert!(plan.is_empty());
        assert_eq!(plan.why, ChorusWhy::AucunePaire);
        assert_eq!(plan.arbitration, Arbitration::Directe);
    }

    /// Le nombre de branches est borné même quand un réglage rangé dit 9.
    #[test]
    fn le_nombre_de_branches_est_borne() {
        assert_eq!(MAX_BRANCHES, 3);
        assert_eq!(Chorus::from_branches(9).branches(), MAX_BRANCHES);
        assert_eq!(Chorus::from_branches(0).branches(), 1);
        assert_eq!(Chorus::from_branches(2).branches(), 2);
    }

    /// `Premiere` : un tour qui demande un outil n'a rien conclu, il passe son
    /// tour à la branche suivante.
    #[test]
    fn la_premiere_concluante_parle() {
        let issues = vec![
            BranchIssue {
                index: 0,
                text: String::new(),
                calls: 2,
                score: Some(0.9),
                complete: false,
            },
            issue(1, "voilà", 0, 0.5),
            issue(2, "plus tard", 0, 0.4),
        ];
        assert_eq!(speaker(Arbitration::Premiere, &issues), Some(1));
    }

    /// `Premiere` ignore aussi une branche coupée qui aurait dit quelque chose.
    #[test]
    fn une_branche_coupee_ne_parle_pas_la_premiere() {
        let issues = vec![
            BranchIssue {
                complete: false,
                ..issue(0, "à moitié", 0, 0.9)
            },
            issue(1, "entier", 0, 0.5),
        ];
        assert_eq!(speaker(Arbitration::Premiere, &issues), Some(1));
    }

    /// `Meilleure` prend la note du routeur, et l'égalité va à la mieux
    /// classée (le plus petit index), pas à la dernière arrivée.
    #[test]
    fn la_meilleure_note_parle_et_l_egalite_va_au_rang() {
        let issues = vec![
            issue(0, "a", 0, 0.60),
            issue(1, "b", 0, 0.90),
            issue(2, "c", 0, 0.60),
        ];
        assert_eq!(speaker(Arbitration::Meilleure, &issues), Some(1));
        let egalite = vec![issue(2, "tard", 0, 0.60), issue(0, "tôt", 0, 0.60)];
        assert_eq!(
            speaker(Arbitration::Meilleure, &egalite),
            Some(0),
            "à note égale, la branche la mieux classée par le routeur"
        );
    }

    /// Une branche muette ne peut pas être « la meilleure ».
    #[test]
    fn une_branche_muette_ne_parle_jamais_par_meilleure_note() {
        let issues = vec![issue(0, "   ", 0, 0.99), issue(1, "dit", 0, 0.10)];
        assert_eq!(speaker(Arbitration::Meilleure, &issues), Some(1));
        assert_eq!(speaker(Arbitration::Meilleure, &[]), None);
    }

    /// La synthèse ne fait parler personne : la réponse n'est aucune des
    /// branches prise seule.
    #[test]
    fn la_synthese_ne_fait_parler_personne() {
        let issues = vec![issue(0, "a", 0, 0.9), issue(1, "b", 0, 0.8)];
        assert_eq!(speaker(Arbitration::Synthese, &issues), None);
        assert!(!Arbitration::Synthese.speaks_directly());
        assert!(Arbitration::Premiere.speaks_directly());
    }
}
