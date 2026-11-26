#![cfg(all(feature = "obrain", feature = "objects-toolbox"))]
//! **L7** — confiance absolue (masse variable) vs pertinence relative.
//!
//! ## La question, et ce qu'elle ajoute à `l6_confiance_temporelle`
//!
//! `l6` compare huit politiques et tient la **masse transférée constante** : chaque
//! variante relationnelle (C..H) renormalise ses poids sur la masse de C, de sorte
//! qu'un gain ne peut venir **que** d'une meilleure attribution entre relations, jamais
//! d'un transfert plus faible. C'était une décision assumée (voir la décision
//! « toutes les politiques relationnelles transfèrent la même MASSE TOTALE que C ») —
//! et elle laisse une question ouverte : *une partie du gain vient-elle en réalité de
//! la possibilité de **moins transférer** quand les relations sont mauvaises ?*
//!
//! Ici on **découple** les deux degrés de liberté, qui étaient confondus dans `l6` :
//!
//! ```text
//! m   = M × g(C_abs)      — la MASSE (confiance ABSOLUE : faut-il transférer ?)
//! p_i = distribution       — la RÉPARTITION (pertinence RELATIVE : qui écouter ?)
//! w_i = m × p_i            — le poids appliqué aux comptes de la relation i
//! ```
//!
//! `m` est un **budget de masse** (plafond `M = MASSE_MAX`), `g` est une **porte**
//! qui vaut 1 à confiance neutre et décroît quand la confiance absolue `C_abs` devient
//! négative. `p_i` est une distribution **normalisée à 1** (pas à `n_rel` comme dans
//! `l6`). On peut donc mesurer, séparément : l'effet de la **répartition** (masse
//! constante), l'effet de la **masse** (répartition fixe), et l'effet des deux.
//!
//! ## Les huit politiques (un plan factoriel 2×2, plus A et trois raffinements)
//!
//! | | masse | répartition | porte `g` |
//! |---|---|---|---|
//! | **A** | aucun transfert (local) | — | — |
//! | **B** | constante (`g≡1`) | fixe (1/n_rel) | — |
//! | **C** | constante (`g≡1`) | adaptative (softmax crédit cumulé) | — |
//! | **D** | variable | fixe (1/n_rel) | lisse `exp(C_abs)` |
//! | **E** | variable | adaptative (softmax crédit cumulé) | lisse `exp(C_abs)` |
//! | **F** | variable (E + plasticité multi-horizons) | adaptative | moyenne fixe de 2 horizons |
//! | **G** | variable (E + abstention) | adaptative | porte dure (0 sous un seuil) |
//! | **H** | variable (E + sélection adaptative des mécanismes) | adaptative | hedge exponentiel sur 2 horizons |
//!
//! **A/B/C/D sont les quatre coins du plan factoriel** ; B et C diffèrent *seulement*
//! par la répartition, D et E *seulement* par la répartition aussi (leur porte est
//! identique), B et D *seulement* par la masse, C et E *seulement* par la masse.
//! F/G/H sont des raffinements de E. À état vide, `g = 1` (confiance neutre ⇒ optimiste)
//! et `p_i` est uniforme : **toutes les politiques relationnelles démarrent comme B/C**.
//!
//! ## La confiance absolue (la porte) et la pertinence relative (la répartition)
//!
//! Le signal instantané est celui de `l6` : pour le bras joué, l'excès de
//! log-vraisemblance du voisinage de la relation sur le hasard,
//!
//! ```text
//! δ_i = [ y·ln p + (1−y)·ln(1−p) ] − ln(1/2),   p = taux du voisinage pour ce bras
//! ```
//!
//! * **Pertinence relative** (`p_i`) : un crédit **cumulé** par relation,
//!   `q_i = gain_i/(n_i + SHRINK)`, puis `p_i ∝ exp(TEMP·q_i)` normalisé à 1. C'est la
//!   répartition de `l6` D, mais normalisée en distribution (Σ=1).
//! * **Confiance absolue** (`C_abs`) : la **moyenne uniforme** `δ̄ = moyenne des δ_i`
//!   sur les relations qui ont des comptes — indépendante de `p_i`, c'est ce qui
//!   découple la porte de la répartition. `C_abs` est un crédit temporel (EMA) de `δ̄` :
//!   - D/E/G : un seul horizon `C_abs ← ρ·C_abs + (1−ρ)·δ̄` (ρ = 0.9) ;
//!   - F : deux horizons (rapide ρ=0.6, lent ρ=0.95), moyenne fixe ;
//!   - H : deux horizons combinés par un *hedge* exponentiel (perte `L_h += (C_h − δ̄)²`) ;
//!   - G : porte dure — `g = 0` si `C_abs < θ` (abstention), sinon `g = exp(C_abs)`.
//! * **Porte** : `g = exp(C_abs)` borné à [0,1] pour D/E/F/H ; 1 pour B/C ; dure pour G.
//!
//! La porte est **réparable** (l'EMA oublie), contrairement au λ = 1/(1+contradictions)
//! de `l6` E : une relation discréditée puis redevenue fiable fait remonter `g`.
//!
//! ## Les dix-sept mondes (réutiliser L6 + dix nouveaux)
//!
//! Le monde est une table θ(classe, bras) **explicite** en plusieurs phases ; le corpus
//! *est* la table, donc auditable. Les sept scénarios relationnels de `l6` sont repris
//! tels quels (S1..S7). Dix nouveaux scénarios ciblent la porte de masse :
//!
//! | situation | scénario | construction |
//! |---|---|---|
//! | toutes les relations **deviennent** trompeuses | `S8` | `un`+`deux`, bascule t=8 → phase 2 (les deux périmées) — **le témoin discriminant prioritaire** |
//! | peu fiables, une relativement meilleure | `S9` | `un`+`deux`, monde à **faible marge** (θ′), `un` encore utile |
//! | discréditée redevient fiable | `S10` | `deux` seule, bascule t=12 → phase 1 (trompeuse puis utile) — récupération de la porte |
//! | redondantes corrélées | `S11` | `un`+`cinq`, corrélées mais **non identiques** |
//! | régimes successifs | `S12` | `un`+`deux`, quatre régimes 0→1→0→2 |
//! | nouvelle capacité sans historique | `S13` | `un`+`deux`, bascule t=10 → phase 2 (même condition que S7) |
//! | rares bruitées | `S14` | `un` seule (creuse), monde à faible marge |
//! | coût d'acquisition | `S15` | `deux` seule (inutile) + coût unitaire de masse |
//! | confirmations retardées | `S16` | `un`+`deux`, bascule t=12, **retour différé de 3 tours** |
//! | confiance initiale mal calibrée | `S17` | `un` seule (utile), **C_abs initial sous-calibré (−0,8)** — la porte part basse et doit remonter |
//!
//! `S8` est le témoin prioritaire : quand **toutes** les relations deviennent trompeuses,
//! une politique à masse variable doit couper le transfert (repli vers le local),
//! tandis qu'une politique à masse constante continue de transférer à pleine masse un
//! signal devenu nuisible. `S10` isole la **récupération** de la porte (une seule
//! relation ⇒ aucune répartition à apprendre) ; `S12` isole la **plasticité** (régimes
//! successifs) ; `S15` isole l'**abstention** sous coût ; `S16` la robustesse au retard ;
//! `S17` la correction d'un a priori faux.
//!
//! ## Invariants assertés / hypothèses imprimées
//!
//! Même doctrine que `l6` : on **asserte** la forme (une violation est un défaut de code
//! ou de corpus), on **imprime avec verdict** les hypothèses (une réfutation est un
//! résultat, jamais une panne).
//!
//! *Asserté* : forme du corpus (meilleur bras unique et margé, `un` homogène en phase 0,
//! `deux`/`trois` hétérogènes en phase 0, l'inverse en phase 1, les deux périmées en
//! phase 2, `cinq` corrélée mais non identique à `un`, θ′ à faible marge) ; **A identique
//! dans tous les mondes figés** ; **S18 absence de relation ⇒ toutes les politiques
//! relationnelles ≡ A** ; **une seule relation ⇒ B ≡ C** (répartition dégénérée, masse
//! constante) **et D ≡ E** (même porte, répartition dégénérée) ; **redondantes identiques
//! ⇒ B ≡ C et D ≡ E** ; **à état vide la porte vaut 1** (D/E/F/G/H démarrent comme B/C) ;
//! **la masse transférée ne dépasse jamais MASSE_MAX**.
//!
//! *Imprimé avec verdict, jamais asserté* : le transfert positif/négatif (témoins),
//! l'effet **séparé** de la répartition et de la masse, le témoin discriminant S8, la
//! récupération, la plasticité, l'abstention, la calibration de la porte, et le coût
//! d'acquisition. Le résultat peut être négatif : le rapport le dit.
//!
//! ## Bornes et coût
//!
//! 10 classes × 24 tours × 3 graines × 8 politiques × 18 scénarios = 103 680 tours,
//! un magasin Obrain par (scénario, politique, graine) — 432 magasins, tous détruits.
//! Le coût réel est mesuré (temps écoulé par politique), pas supposé : la porte et la
//! répartition ne lisent **rien** de plus que B (même nombre de lectures GQL par tour),
//! la différence est du calcul en mémoire.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use futures::executor::block_on;
use obrain_common::types::Value;
use this::storage::obrain::ObrainStore;
use this_agent::Stop;
use this_harness::routing::{ArmKey, ArmStats, Learning, Pick, beta_draw, seed_of};

// ════════════════════════════════════════════════════════════════════════════
// 1. Le monde — une table explicite, plusieurs phases
// ════════════════════════════════════════════════════════════════════════════

const BRAS: [&str; 4] = ["a", "b", "c", "d"];
const MODELE: &str = "m";
const CLASSES: [&str; 10] = ["c0", "c1", "c2", "c3", "c4", "c5", "c6", "c7", "c8", "c9"];

/// θ(classe, bras) en **phase 0**. Chaque ligne a un maximum net (marge ≥ 0,4).
static PHASE0: [[f64; 4]; 10] = [
    [0.85, 0.30, 0.25, 0.20], // c0 — a
    [0.82, 0.32, 0.28, 0.18], // c1 — a
    [0.88, 0.25, 0.30, 0.22], // c2 — a
    [0.80, 0.28, 0.26, 0.24], // c3 — a
    [0.30, 0.85, 0.28, 0.20], // c4 — b
    [0.25, 0.82, 0.32, 0.22], // c5 — b
    [0.28, 0.26, 0.86, 0.20], // c6 — c
    [0.30, 0.32, 0.83, 0.18], // c7 — c
    [0.25, 0.28, 0.22, 0.85], // c8 — d
    [0.28, 0.30, 0.24, 0.82], // c9 — d
];

/// θ(classe, bras) en **phase 1** : les rôles s'inversent, `un` devient trompeuse et
/// `deux` utile.
static PHASE1: [[f64; 4]; 10] = [
    [0.28, 0.85, 0.30, 0.20], // c0 — b
    [0.27, 0.26, 0.85, 0.22], // c1 — c
    [0.30, 0.24, 0.26, 0.85], // c2 — d
    [0.85, 0.27, 0.25, 0.23], // c3 — a
    [0.85, 0.28, 0.26, 0.22], // c4 — a
    [0.26, 0.85, 0.30, 0.24], // c5 — b
    [0.28, 0.25, 0.85, 0.21], // c6 — c
    [0.26, 0.30, 0.23, 0.85], // c7 — d
    [0.28, 0.85, 0.24, 0.22], // c8 — b
    [0.30, 0.26, 0.85, 0.20], // c9 — c
];

/// θ(classe, bras) en **phase 2** : chaque classe reçoit un meilleur bras **inédit**,
/// de sorte que les cliques de `un` ET les groupes de `deux` deviennent hétérogènes —
/// les deux relations sont périmées.
static PHASE2: [[f64; 4]; 10] = [
    [0.85, 0.28, 0.25, 0.22], // c0 — a (inchangé)
    [0.28, 0.85, 0.26, 0.22], // c1 — b (inédit)
    [0.28, 0.24, 0.85, 0.22], // c2 — c (inédit)
    [0.24, 0.26, 0.22, 0.85], // c3 — d (inédit)
    [0.85, 0.28, 0.26, 0.22], // c4 — a (inédit)
    [0.28, 0.85, 0.24, 0.22], // c5 — b (inchangé)
    [0.85, 0.28, 0.26, 0.22], // c6 — a (inédit)
    [0.28, 0.85, 0.24, 0.22], // c7 — b (inédit)
    [0.26, 0.24, 0.85, 0.22], // c8 — c (inédit)
    [0.26, 0.24, 0.85, 0.22], // c9 — c (inédit)
];

/// θ′(classe, bras) — **faible marge** (≈0,12) pour les scénarios « peu fiables /
/// bruitées ». Mêmes meilleurs bras que `PHASE0` (les propriétés des relations sont
/// préservées), mais l'écart au deuxième est étroit : le signal est difficile.
static PHASE4: [[f64; 4]; 10] = [
    [0.50, 0.38, 0.32, 0.28], // c0 — a
    [0.50, 0.34, 0.38, 0.28], // c1 — a
    [0.50, 0.28, 0.38, 0.34], // c2 — a
    [0.50, 0.34, 0.28, 0.38], // c3 — a
    [0.38, 0.50, 0.34, 0.28], // c4 — b
    [0.34, 0.50, 0.38, 0.28], // c5 — b
    [0.38, 0.28, 0.50, 0.34], // c6 — c
    [0.34, 0.38, 0.50, 0.28], // c7 — c
    [0.28, 0.34, 0.38, 0.50], // c8 — d
    [0.28, 0.38, 0.34, 0.50], // c9 — d
];

/// Relation `un` : les classes de « a » forment une clique, idem b et c ; `c8` et `c9`
/// sont **isolées**.
static REL_UN: [(&str, &[&str]); 10] = [
    ("c0", &["c1", "c2", "c3"]),
    ("c1", &["c0", "c2", "c3"]),
    ("c2", &["c0", "c1", "c3"]),
    ("c3", &["c0", "c1", "c2"]),
    ("c4", &["c5"]),
    ("c5", &["c4"]),
    ("c6", &["c7"]),
    ("c7", &["c6"]),
    ("c8", &[]),
    ("c9", &[]),
];

/// Relation `deux` : les groupes de la phase 1 — trompeuse en phase 0, honnête en
/// phase 1.
static REL_DEUX: [(&str, &[&str]); 10] = [
    ("c0", &["c5", "c8"]),
    ("c1", &["c6", "c9"]),
    ("c2", &["c7"]),
    ("c3", &["c4"]),
    ("c4", &["c3"]),
    ("c5", &["c0", "c8"]),
    ("c6", &["c1", "c9"]),
    ("c7", &["c2"]),
    ("c8", &["c0", "c5"]),
    ("c9", &["c1", "c6"]),
];

/// Relation `trois` : une **deuxième** relation trompeuse en phase 0.
static REL_TROIS: [(&str, &[&str]); 10] = [
    ("c0", &["c4", "c8"]),
    ("c1", &["c5", "c9"]),
    ("c2", &["c6"]),
    ("c3", &["c7"]),
    ("c4", &["c0"]),
    ("c5", &["c1"]),
    ("c6", &["c2"]),
    ("c7", &["c3"]),
    ("c8", &["c0"]),
    ("c9", &["c1"]),
];

/// Relation `cinq` : **corrélée** avec `un` (mêmes cliques) mais **non identique** :
/// `c8` et `c9`, isolées dans `un`, sont reliées entre elles ici. En phase 0 `c8` et
/// `c9` partagent le meilleur bras `d`, donc `cinq` reste utile — mais elle diffère de
/// `un` (et de `quatre`), ce qui distingue « redondantes identiques » de « corrélées ».
static REL_CINQ: [(&str, &[&str]); 10] = [
    ("c0", &["c1", "c2", "c3"]),
    ("c1", &["c0", "c2", "c3"]),
    ("c2", &["c0", "c1", "c3"]),
    ("c3", &["c0", "c1", "c2"]),
    ("c4", &["c5"]),
    ("c5", &["c4"]),
    ("c6", &["c7"]),
    ("c7", &["c6"]),
    ("c8", &["c9"]),
    ("c9", &["c8"]),
];

const MASSE_MAX: f64 = 6.0;
const SHRINK: f64 = 6.0;
const TEMP: f64 = 3.0;
const TOURS: usize = 24;
const GRAINES: [u64; 3] = [0, 1, 2];
const POINTS: [usize; 5] = [0, 1, 2, 4, 8];

/// Facteurs d'oubli des deux horizons temporels : 0 = rapide, 1 = lent.
const RHO: [f64; 2] = [0.6, 0.95];
/// Facteur d'oubli du crédit à un seul horizon (D/E/G).
const RHO_S: f64 = 0.9;
/// Taux d'apprentissage du *hedge* qui combine les horizons (H).
const ETA_H: f64 = 1.0;
/// Seuil d'abstention de G : `g = 0` quand `C_abs < θ` (confiance clairement négative).
const THETA_ABST: f64 = -0.25;

fn idx_classe(c: &str) -> usize {
    CLASSES.iter().position(|x| *x == c).expect("classe connue")
}

fn idx_bras(b: &str) -> usize {
    BRAS.iter().position(|x| *x == b).expect("bras connu")
}

fn theta_table(phase: usize, table0: &'static [[f64; 4]; 10], classe: &str, bras: &str) -> f64 {
    let t = match phase {
        1 => &PHASE1,
        2 => &PHASE2,
        _ => table0,
    };
    t[idx_classe(classe)][idx_bras(bras)]
}

/// Le meilleur bras réel. Réservé à l'évaluateur et aux auto-contrôles.
fn meilleur_bras_table(
    phase: usize,
    table0: &'static [[f64; 4]; 10],
    classe: &str,
) -> &'static str {
    BRAS.iter()
        .copied()
        .max_by(|x, y| {
            theta_table(phase, table0, classe, x).total_cmp(&theta_table(phase, table0, classe, y))
        })
        .expect("un bras")
}

fn voisins(rel: &str, classe: &str) -> &'static [&'static str] {
    let table = match rel {
        "un" => &REL_UN,
        "deux" => &REL_DEUX,
        "trois" => &REL_TROIS,
        "quatre" => &REL_UN,
        "cinq" => &REL_CINQ,
        autre => panic!("relation inconnue : {autre}"),
    };
    table
        .iter()
        .find(|(c, _)| *c == classe)
        .map(|(_, v)| *v)
        .expect("classe présente dans la relation")
}

// ════════════════════════════════════════════════════════════════════════════
// 2. Tirages pré-générés — identiques pour toutes les politiques
// ════════════════════════════════════════════════════════════════════════════

fn fnv1a(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn lcg(etat: &mut u64) -> u64 {
    *etat = etat
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *etat
}

/// Tirage Bernoulli de la `j`-ième occurrence du bras sur la classe. L'uniforme tiré ne
/// dépend **pas** de la phase : seule la comparaison au seuil change.
fn tirage(graine: u64, classe: &str, bras: &str, j: usize, theta: f64) -> bool {
    let mut etat = fnv1a(&format!("{graine}/{classe}/{bras}"));
    for _ in 0..=j {
        lcg(&mut etat);
    }
    let v = etat % 10_000;
    (v as f64) < theta * 10_000.0
}

fn id_de(graine: u64, classe: &str, tour: usize) -> u128 {
    ((graine as u128) << 96) | ((idx_classe(classe) as u128) << 64) | (tour as u128)
}

fn classe_de(id: u128) -> &'static str {
    CLASSES[((id >> 64) & 0xFFFF_FFFF) as usize]
}

// ════════════════════════════════════════════════════════════════════════════
// 3. Magasin : écriture, lecture stricte, graphe de voisinage
// ════════════════════════════════════════════════════════════════════════════

type Obs = (String, String, bool);
/// provider → (succès, essais)
type Comptes = HashMap<String, (f64, f64)>;

fn echapper(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\'', "\\'")
}

fn run<F: std::future::Future<Output = T>, T>(f: F) -> T {
    block_on(f)
}

fn lire_lignes(store: &Arc<ObrainStore>, limite: usize) -> Vec<Obs> {
    let r = store
        .execute_query(
            "gql",
            "MATCH (o:observation) RETURN o.classe AS c, o.provider AS p, o.favorable AS f",
            limite,
        )
        .expect("lecture des observations");
    let colonnes: Vec<String> = r
        .get("columns")
        .and_then(|c| c.as_array())
        .expect("réponse sans 'columns' : la lecture n'est pas exploitable")
        .iter()
        .map(|v| v.as_str().expect("colonne non textuelle").to_string())
        .collect();
    let idx = |nom: &str| {
        colonnes
            .iter()
            .position(|c| c == nom)
            .unwrap_or_else(|| panic!("colonne '{nom}' absente de la réponse : {colonnes:?}"))
    };
    let (ic, ip, iff) = (idx("c"), idx("p"), idx("f"));
    let rows = r
        .get("rows")
        .and_then(|v| v.as_array())
        .expect("réponse sans 'rows' : la lecture n'est pas exploitable");
    assert!(
        rows.len() < limite,
        "réponse possiblement TRONQUÉE : {} lignes pour une limite de {limite}",
        rows.len()
    );
    rows.iter()
        .map(|l| {
            (
                l.get(ic)
                    .and_then(|v| v.as_str())
                    .expect("colonne 'c' non textuelle")
                    .to_string(),
                l.get(ip)
                    .and_then(|v| v.as_str())
                    .expect("colonne 'p' non textuelle")
                    .to_string(),
                l.get(iff)
                    .and_then(|v| v.as_bool())
                    .expect("colonne 'f' non booléenne"),
            )
        })
        .collect()
}

fn ecrire_observation(
    store: &Arc<ObrainStore>,
    id: u128,
    classe: &str,
    provider: &str,
    modele: &str,
    favorable: bool,
) {
    let mut s = store.db().session();
    s.begin_transaction().expect("begin");
    let n = s.create_node(&["observation"]);
    s.set_node_property(n, "evenement", Value::String(id.to_string().into()));
    s.set_node_property(n, "classe", Value::String(classe.into()));
    s.set_node_property(n, "provider", Value::String(provider.into()));
    s.set_node_property(n, "modele", Value::String(modele.into()));
    s.set_node_property(n, "favorable", Value::Bool(favorable));
    s.commit().expect("commit");
}

fn batir_graphe(store: &Arc<ObrainStore>, relations: &[&'static str]) {
    if relations.is_empty() {
        return;
    }
    let mut s = store.db().session();
    s.begin_transaction().expect("begin");
    let mut noeuds: HashMap<&'static str, obrain_common::types::NodeId> = HashMap::new();
    for c in CLASSES {
        let n = s.create_node(&["classe"]);
        s.set_node_property(n, "nom", Value::String(c.into()));
        noeuds.insert(c, n);
    }
    for rel in relations {
        let etiquette = format!("VOISIN_{}", rel.to_uppercase());
        for c in CLASSES {
            let v = s.create_node(&["voisinage"]);
            s.set_node_property(v, "nom", Value::String(format!("{rel}:{c}").into()));
            s.create_edge(noeuds[c], v, &etiquette);
            for p in voisins(rel, c) {
                s.create_edge(noeuds[p], v, "MEMBRE");
            }
        }
    }
    s.commit().expect("commit");
}

fn noms(store: &Arc<ObrainStore>, requete: String, quoi: &str) -> Vec<String> {
    let r = store.execute_query("gql", &requete, 1_000).expect(quoi);
    r.get("rows")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|l| {
            l.get(0)
                .and_then(|v| v.as_str())
                .unwrap_or_else(|| panic!("nom non textuel pour {quoi}"))
                .to_string()
        })
        .collect()
}

fn lire_voisins(store: &Arc<ObrainStore>, rel: &str, classe: &str) -> Vec<&'static str> {
    let groupes = noms(
        store,
        format!(
            "MATCH (c:classe)-[:VOISIN_{}]->(v:voisinage) WHERE c.nom = '{}' RETURN v.nom AS nom",
            rel.to_uppercase(),
            echapper(classe)
        ),
        "voisinage",
    );
    let mut out = Vec::new();
    for g in groupes {
        for m in noms(
            store,
            format!(
                "MATCH (m:classe)-[:MEMBRE]->(v:voisinage) WHERE v.nom = '{}' RETURN m.nom AS nom",
                echapper(&g)
            ),
            "membres",
        ) {
            if let Some(c) = CLASSES.iter().find(|c| **c == m)
                && *c != classe
                && !out.contains(c)
            {
                out.push(*c);
            }
        }
    }
    out
}

// ════════════════════════════════════════════════════════════════════════════
// 4. Comptes, répartition, porte de masse, décision
// ════════════════════════════════════════════════════════════════════════════

fn comptes(lignes: &[Obs], autorisees: Option<&[&str]>) -> Comptes {
    let mut table: Comptes = HashMap::new();
    for (classe, provider, favorable) in lignes {
        if let Some(liste) = autorisees
            && !liste.contains(&classe.as_str())
        {
            continue;
        }
        let e = table.entry(provider.clone()).or_insert((0.0, 0.0));
        e.1 += 1.0;
        if *favorable {
            e.0 += 1.0;
        }
    }
    table
}

/// Compose local (non plafonné) et transféré (plafonné), en paramètres Beta.
fn composites(local: &Comptes, transfere: &Comptes, plafond: f64) -> HashMap<String, (f64, f64)> {
    let masse: f64 = transfere.values().map(|(_, n)| n).sum();
    let lam = if masse > plafond {
        plafond / masse
    } else {
        1.0
    };
    BRAS.iter()
        .map(|b| {
            let (ls, ln) = local.get(*b).copied().unwrap_or((0.0, 0.0));
            let (ts, tn) = transfere.get(*b).copied().unwrap_or((0.0, 0.0));
            let (ts, tn) = (ts * lam, tn * lam);
            (b.to_string(), (1.0 + ls + ts, 1.0 + (ln - ls) + (tn - ts)))
        })
        .collect()
}

fn bras_a_priori(classe: &str, priors: &HashMap<String, (f64, f64)>) -> Vec<ArmStats> {
    BRAS.iter()
        .map(|b| {
            let (a, bb) = priors.get(*b).copied().unwrap_or((1.0, 1.0));
            ArmStats::fresh(ArmKey::new(classe, *b, MODELE), a, bb)
        })
        .collect()
}

fn choisir(bras: &[ArmStats], id: u128) -> String {
    let mut meilleur: Option<(f64, &ArmStats)> = None;
    for (i, b) in bras.iter().enumerate() {
        let graine = seed_of(id) ^ ((i as u64).wrapping_add(1));
        let t = beta_draw(b.alpha, b.beta, graine);
        if meilleur.map(|(m, _)| t > m).unwrap_or(true) {
            meilleur = Some((t, b));
        }
    }
    meilleur
        .expect("au moins un bras")
        .1
        .key
        .provider_id
        .clone()
}

// ════════════════════════════════════════════════════════════════════════════
// 5. Les huit politiques : masse × répartition
// ════════════════════════════════════════════════════════════════════════════

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Politique {
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
}

const POLITIQUES: [(&str, Politique); 8] = [
    ("A local", Politique::A),
    ("B masse cte/répart fixe", Politique::B),
    ("C masse cte/répart adapt", Politique::C),
    ("D masse var/répart fixe", Politique::D),
    ("E masse var/répart adapt", Politique::E),
    ("F E+horizons", Politique::F),
    ("G E+abstention", Politique::G),
    ("H E+hedge", Politique::H),
];

impl Politique {
    /// La masse varie-t-elle avec la confiance (D..H) ou est-elle constante (B/C) ?
    fn masse_variable(self) -> bool {
        matches!(
            self,
            Politique::D | Politique::E | Politique::F | Politique::G | Politique::H
        )
    }

    /// La répartition est-elle adaptative (C, E..H) ou fixe (B, D) ?
    fn repartition_adaptative(self) -> bool {
        matches!(
            self,
            Politique::C | Politique::E | Politique::F | Politique::G | Politique::H
        )
    }

    /// La porte de masse : `g ∈ [0,1]`, 1 pour une masse constante.
    fn porte(self, c: &ConfAbs) -> f64 {
        match self {
            Politique::A => 0.0,
            Politique::B | Politique::C => 1.0,
            Politique::D | Politique::E => c.c.exp().clamp(0.0, 1.0),
            Politique::F => ((c.c_h[0] + c.c_h[1]) / 2.0).exp().clamp(0.0, 1.0),
            Politique::G => {
                if c.c < THETA_ABST {
                    0.0
                } else {
                    c.c.exp().clamp(0.0, 1.0)
                }
            }
            Politique::H => {
                let e0 = (-ETA_H * c.l_h[0]).exp();
                let e1 = (-ETA_H * c.l_h[1]).exp();
                let tot = e0 + e1;
                let (a0, a1) = if tot > 0.0 {
                    (e0 / tot, e1 / tot)
                } else {
                    (0.5, 0.5)
                };
                (a0 * c.c_h[0] + a1 * c.c_h[1]).exp().clamp(0.0, 1.0)
            }
        }
    }
}

/// État de confiance **absolue** d'une classe (la porte de masse).
#[derive(Clone, Copy, Default)]
struct ConfAbs {
    /// D/E/G : un seul horizon.
    c: f64,
    /// F/H : crédit temporel par horizon (0 = rapide, 1 = lent).
    c_h: [f64; 2],
    /// H : perte cumulée par horizon (hedge exponentiel).
    l_h: [f64; 2],
}

impl ConfAbs {
    fn nouveau(biais_init: f64) -> Self {
        Self {
            c: biais_init,
            c_h: [biais_init; 2],
            l_h: [0.0; 2],
        }
    }

    /// Absorbe le signal moyen `δ̄` selon la politique.
    fn absorber(&mut self, delta_bar: f64, p: Politique) {
        match p {
            Politique::D | Politique::E | Politique::G => {
                self.c = RHO_S * self.c + (1.0 - RHO_S) * delta_bar;
            }
            Politique::F => {
                for (h, rho) in RHO.iter().enumerate() {
                    self.c_h[h] = *rho * self.c_h[h] + (1.0 - *rho) * delta_bar;
                }
            }
            Politique::H => {
                for (h, rho) in RHO.iter().enumerate() {
                    self.l_h[h] += (self.c_h[h] - delta_bar).powi(2);
                    self.c_h[h] = *rho * self.c_h[h] + (1.0 - *rho) * delta_bar;
                }
            }
            _ => {}
        }
    }
}

/// État de pertinence **relative** d'une relation sur une classe (crédit cumulé).
#[derive(Clone, Copy, Default)]
struct Etat {
    gain: f64,
    n: u32,
}

impl Etat {
    /// Crédit moyen, zéro sans observation.
    fn q(&self) -> f64 {
        self.gain / (self.n as f64 + SHRINK)
    }
}

/// Distribution relative `p_i` (Σ = 1). À crédit vide : uniforme (1/n_rel).
fn distribution(
    p: Politique,
    relations: &[(&'static str, &'static [&'static str])],
    etats: &HashMap<&'static str, Etat>,
) -> HashMap<&'static str, f64> {
    let n_rel = relations.len() as f64;
    let mut w = HashMap::new();
    match p.repartition_adaptative() {
        false => {
            for (rel, _) in relations {
                w.insert(*rel, 1.0 / n_rel);
            }
        }
        true => {
            let exps: Vec<(&'static str, f64)> = relations
                .iter()
                .map(|(rel, _)| {
                    (
                        *rel,
                        (TEMP * etats.get(rel).map(|e| e.q()).unwrap_or(0.0)).exp(),
                    )
                })
                .collect();
            let total: f64 = exps.iter().map(|(_, e)| *e).sum();
            for (rel, e) in exps {
                w.insert(rel, if total > 0.0 { e / total } else { 0.0 });
            }
        }
    }
    w
}

struct Banc {
    store: Arc<ObrainStore>,
    politique: Politique,
    /// classe → [(relation, voisins)], lu une fois dans le graphe.
    voisinages: HashMap<String, Vec<(&'static str, &'static [&'static str])>>,
    etat: Mutex<HashMap<(String, String), Etat>>,
    /// Confiance absolue par classe.
    conf: Mutex<HashMap<String, ConfAbs>>,
    /// Comptes de voisinage du tour en cours (cache, désactivé si retour différé).
    tour: Mutex<Option<(String, HashMap<&'static str, Comptes>)>>,
    /// (porte, masse transférée) du dernier `arms`, pour les mesures.
    dernier: Mutex<(f64, f64)>,
    /// Retour différé (S16) : quand > 0, on relit au lieu d'utiliser le cache.
    delai: usize,
    /// A priori de confiance initiale (S17).
    biais_init: f64,
}

impl Banc {
    fn nouveau(
        store: Arc<ObrainStore>,
        politique: Politique,
        relations: &[&'static str],
        delai: usize,
        biais_init: f64,
    ) -> Self {
        let mut voisinages = HashMap::new();
        if politique != Politique::A {
            for c in CLASSES {
                let mut v = Vec::new();
                for rel in relations {
                    let relus = lire_voisins(&store, rel, c);
                    assert_eq!(
                        relus,
                        voisins(rel, c),
                        "relation '{rel}', classe '{c}' : le graphe relu diffère de la table"
                    );
                    let statique: &'static [&'static str] = voisins(rel, c);
                    v.push((*rel, statique));
                }
                voisinages.insert(c.to_string(), v);
            }
        }
        Self {
            store,
            politique,
            voisinages,
            etat: Mutex::new(HashMap::new()),
            conf: Mutex::new(HashMap::new()),
            tour: Mutex::new(None),
            dernier: Mutex::new((0.0, 0.0)),
            delai,
            biais_init,
        }
    }

    fn est_relationnel(&self) -> bool {
        self.politique != Politique::A
    }

    fn etats_de(&self, classe: &str) -> HashMap<&'static str, Etat> {
        let etat = self.etat.lock().unwrap();
        self.voisinages
            .get(classe)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(|(rel, _)| {
                (
                    rel,
                    etat.get(&(rel.to_string(), classe.to_string()))
                        .copied()
                        .unwrap_or_default(),
                )
            })
            .collect()
    }

    fn conf_de(&self, classe: &str) -> ConfAbs {
        let conf = self.conf.lock().unwrap();
        conf.get(classe)
            .copied()
            .unwrap_or_else(|| ConfAbs::nouveau(self.biais_init))
    }

    fn comptes_par_relation(&self, classe: &str, lignes: &[Obs]) -> HashMap<&'static str, Comptes> {
        let mut m = HashMap::new();
        for (rel, vs) in self.voisinages.get(classe).cloned().unwrap_or_default() {
            if vs.is_empty() {
                continue;
            }
            m.insert(rel, comptes(lignes, Some(vs)));
        }
        m
    }

    fn comptes_du_tour(&self, classe: &str) -> HashMap<&'static str, Comptes> {
        if self.delai == 0 {
            let garde = self.tour.lock().unwrap();
            if let Some((c, m)) = garde.as_ref()
                && c == classe
            {
                return m.clone();
            }
        }
        let lignes = lire_lignes(&self.store, 100_000);
        self.comptes_par_relation(classe, &lignes)
    }

    /// La porte de masse `g` courante pour cette classe.
    fn porte_de(&self, classe: &str) -> f64 {
        self.politique.porte(&self.conf_de(classe))
    }
}

#[async_trait(?Send)]
impl Learning for Banc {
    async fn arms(&self, classe: &str) -> Vec<ArmStats> {
        let lignes = lire_lignes(&self.store, 100_000);
        let local = comptes(&lignes, Some(&[classe]));
        let transfere = if self.est_relationnel() {
            let par_relation = self.comptes_par_relation(classe, &lignes);
            let relations: Vec<(&'static str, &'static [&'static str])> =
                self.voisinages.get(classe).cloned().unwrap_or_default();
            let p = distribution(self.politique, &relations, &self.etats_de(classe));
            let g = self.politique.porte(&self.conf_de(classe));
            let m = MASSE_MAX * g;
            // Mélange pondéré par p_i, puis plafonné au budget m (sans sur-amplifier).
            let mut pool: Comptes = Comptes::new();
            for (rel, c) in &par_relation {
                let pi = p.get(rel).copied().unwrap_or(0.0);
                if pi <= 0.0 {
                    continue;
                }
                for (prov, (s, n)) in c {
                    let e = pool.entry(prov.clone()).or_insert((0.0, 0.0));
                    e.0 += pi * s;
                    e.1 += pi * n;
                }
            }
            let total: f64 = pool.values().map(|(_, n)| *n).sum();
            if total > m {
                let k = m / total;
                for (s, n) in pool.values_mut() {
                    *s *= k;
                    *n *= k;
                }
            }
            *self.dernier.lock().unwrap() = (g, total.min(m));
            *self.tour.lock().unwrap() = Some((classe.to_string(), par_relation));
            pool
        } else {
            *self.dernier.lock().unwrap() = (0.0, 0.0);
            Comptes::new()
        };
        let priors = composites(&local, &transfere, MASSE_MAX);
        bras_a_priori(classe, &priors)
    }

    async fn settle(&self, id: u128, served: Option<&Pick>, stop: &Stop, _code: Option<&str>) {
        let Some(p) = served else { return };
        let favorable = match stop {
            Stop::Done => true,
            Stop::Failed(_) => false,
            _ => return,
        };
        let classe = classe_de(id);

        if self.est_relationnel() {
            let par_relation = self.comptes_du_tour(classe);
            let mut etat = self.etat.lock().unwrap();
            let mut delta_bar_sum = 0.0;
            let mut delta_bar_n = 0.0;
            for (rel, c) in &par_relation {
                let Some((s, n)) = c.get(&p.provider_id).copied() else {
                    continue;
                };
                if n <= 0.0 {
                    continue;
                }
                let taux = ((s + 0.5) / (n + 1.0)).clamp(0.02, 0.98);
                let ll = if favorable {
                    taux.ln()
                } else {
                    (1.0 - taux).ln()
                };
                let delta = ll - 0.5f64.ln();
                delta_bar_sum += delta;
                delta_bar_n += 1.0;
                if self.politique.repartition_adaptative() {
                    let e = etat
                        .entry((rel.to_string(), classe.to_string()))
                        .or_default();
                    e.gain += delta;
                    e.n += 1;
                }
            }
            drop(etat);
            if delta_bar_n > 0.0 && self.politique.masse_variable() {
                let delta_bar = delta_bar_sum / delta_bar_n;
                let mut conf = self.conf.lock().unwrap();
                conf.entry(classe.to_string())
                    .or_insert_with(|| ConfAbs::nouveau(self.biais_init))
                    .absorber(delta_bar, self.politique);
            }
        }

        ecrire_observation(&self.store, id, classe, &p.provider_id, &p.model, favorable);
    }
}

// ════════════════════════════════════════════════════════════════════════════
// 6. Scénarios et conducteur
// ════════════════════════════════════════════════════════════════════════════

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Scenario {
    Utile,
    Trompeuse,
    Changeante,
    Concurrentes,
    PlusieursTrompeuses,
    Redondantes,
    CapacitesInedites,
    ToutesTrompeuses,
    PeuFiables,
    Discreditee,
    RedondantesCorrelees,
    RegimesSuccessifs,
    NouvelleCapacite,
    RaresBruitees,
    CoutAcquisition,
    ConfirmationsRetardees,
    ConfianceInitiale,
    Absente,
}

const SCENARIOS: [(&str, Scenario); 18] = [
    ("S1 relation utile", Scenario::Utile),
    ("S2 trompeuse unique", Scenario::Trompeuse),
    ("S3 pertinence changeante", Scenario::Changeante),
    ("S4 concurrentes", Scenario::Concurrentes),
    ("S5 plusieurs trompeuses", Scenario::PlusieursTrompeuses),
    ("S6 redondantes", Scenario::Redondantes),
    ("S7 capacités inédites", Scenario::CapacitesInedites),
    ("S8 toutes trompeuses", Scenario::ToutesTrompeuses),
    ("S9 peu fiables", Scenario::PeuFiables),
    ("S10 discréditée redevient fiable", Scenario::Discreditee),
    ("S11 redondantes corrélées", Scenario::RedondantesCorrelees),
    ("S12 régimes successifs", Scenario::RegimesSuccessifs),
    ("S13 nouvelle capacité", Scenario::NouvelleCapacite),
    ("S14 rares bruitées", Scenario::RaresBruitees),
    ("S15 coût d'acquisition", Scenario::CoutAcquisition),
    (
        "S16 confirmations retardées",
        Scenario::ConfirmationsRetardees,
    ),
    ("S17 confiance initiale", Scenario::ConfianceInitiale),
    ("S18 absence de relation", Scenario::Absente),
];

impl Scenario {
    fn relations(self) -> &'static [&'static str] {
        match self {
            Scenario::Utile | Scenario::RaresBruitees => &["un"],
            Scenario::Trompeuse | Scenario::Discreditee | Scenario::CoutAcquisition => &["deux"],
            Scenario::ConfianceInitiale => &["un"],
            Scenario::Changeante
            | Scenario::Concurrentes
            | Scenario::CapacitesInedites
            | Scenario::ToutesTrompeuses
            | Scenario::PeuFiables
            | Scenario::RegimesSuccessifs
            | Scenario::NouvelleCapacite
            | Scenario::ConfirmationsRetardees => &["un", "deux"],
            Scenario::PlusieursTrompeuses => &["deux", "trois"],
            Scenario::Redondantes => &["un", "quatre"],
            Scenario::RedondantesCorrelees => &["un", "cinq"],
            Scenario::Absente => &[],
        }
    }

    fn phase(self, tour: usize) -> usize {
        match self {
            Scenario::Changeante | Scenario::Discreditee | Scenario::ConfirmationsRetardees => {
                if tour >= 12 {
                    1
                } else {
                    0
                }
            }
            Scenario::CapacitesInedites => {
                if tour >= 12 {
                    2
                } else {
                    0
                }
            }
            Scenario::ToutesTrompeuses => {
                if tour >= 8 {
                    2
                } else {
                    0
                }
            }
            Scenario::NouvelleCapacite => {
                if tour >= 10 {
                    2
                } else {
                    0
                }
            }
            Scenario::RegimesSuccessifs => match tour {
                t if t < 6 => 0,
                t if t < 12 => 1,
                t if t < 18 => 0,
                _ => 2,
            },
            _ => 0,
        }
    }

    /// Table de la phase 0 : `PHASE0` (marge large) ou `PHASE4` (faible marge).
    fn table0(self) -> &'static [[f64; 4]; 10] {
        match self {
            Scenario::PeuFiables | Scenario::RaresBruitees => &PHASE4,
            _ => &PHASE0,
        }
    }

    /// Retour différé des confirmations (S16).
    fn delai(self) -> usize {
        match self {
            Scenario::ConfirmationsRetardees => 3,
            _ => 0,
        }
    }

    /// A priori de confiance initiale (S17 : sous-calibré, la porte part basse).
    fn biais_init(self) -> f64 {
        match self {
            Scenario::ConfianceInitiale => -0.8,
            _ => 0.0,
        }
    }

    /// Coût unitaire de masse transférée (S15).
    fn cout_par_masse(self) -> f64 {
        match self {
            Scenario::CoutAcquisition => 1.0,
            _ => 0.0,
        }
    }

    /// Première bascule (pour la mesure de regret après changement et de récupération).
    /// `RegimesSuccessifs` rend la **première** bascule (t=6) : le regret « après » couvre
    /// alors tous les régimes suivants, et la récupération désigne le régime final.
    fn bascule_unique(self) -> Option<usize> {
        match self {
            Scenario::Changeante | Scenario::Discreditee | Scenario::ConfirmationsRetardees => {
                Some(12)
            }
            Scenario::CapacitesInedites => Some(12),
            Scenario::ToutesTrompeuses => Some(8),
            Scenario::NouvelleCapacite => Some(10),
            Scenario::RegimesSuccessifs => Some(6),
            _ => None,
        }
    }
}

fn nom_scenario(s: Scenario) -> &'static str {
    SCENARIOS.iter().find(|(_, x)| *x == s).expect("scénario").0
}

fn nom_politique(p: Politique) -> &'static str {
    POLITIQUES
        .iter()
        .find(|(_, x)| *x == p)
        .expect("politique")
        .0
}

fn dir_unique(etiquette: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let d = std::env::temp_dir().join(format!(
        "l7_{etiquette}_{}_{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&d);
    d
}

type Nettoyage = (std::path::PathBuf, Arc<ObrainStore>);

fn instancier(scenario: Scenario, politique: Politique, graine: u64) -> (Arc<Banc>, Nettoyage) {
    instancier_avec(scenario, politique, graine, scenario.relations())
}

/// Même banc, mais sur un **sous-ensemble** des relations du scénario.
///
/// Le monde est **inchangé** : la table θ, la phase et les tirages pré-générés
/// (`tirage(graine, classe, bras, j, θ)`) ne dépendent que du scénario et de la
/// graine, jamais de la liste des relations. Seul le graphe que lit la politique
/// change. C'est ce qui rend l'ablation « perte(sans i) − perte(avec i) » licite :
/// **aucun état latent du simulateur n'entre dans la politique**, ni en plus ni en moins.
fn instancier_avec(
    scenario: Scenario,
    politique: Politique,
    graine: u64,
    relations: &[&'static str],
) -> (Arc<Banc>, Nettoyage) {
    let etiquette = format!(
        "{}_{}_{graine}_{}rel",
        nom_scenario(scenario)
            .split_whitespace()
            .next()
            .unwrap_or("s"),
        politique as u8,
        relations.len()
    );
    let d = dir_unique(&etiquette);
    let store = ObrainStore::open(&d).expect("ouverture du store");
    if politique != Politique::A {
        batir_graphe(&store, relations);
    }
    (
        Arc::new(Banc::nouveau(
            store.clone(),
            politique,
            relations,
            scenario.delai(),
            scenario.biais_init(),
        )),
        (d, store),
    )
}

fn liberer(nettoyage: Nettoyage) {
    let (d, store) = nettoyage;
    store.commit_wal().expect("flush");
    drop(store);
    let _ = std::fs::remove_dir_all(&d);
}

/// Une trajectoire : par classe, la suite (bras choisi, issue).
type Traj = Vec<Vec<(String, bool)>>;

/// Ce que rapporte un épisode : la trajectoire plus les mesures de masse.
struct Episode {
    traj: Traj,
    somme_gate: f64,
    n_gate: f64,
    abstentions: f64,
    somme_masse: f64,
}

fn jouer(banc: &Banc, scenario: Scenario, graine: u64) -> Episode {
    let mut traj: Traj = Vec::with_capacity(CLASSES.len());
    let mut somme_gate = 0.0;
    let mut n_gate = 0.0;
    let mut abstentions = 0.0;
    let mut somme_masse = 0.0;
    let delai = scenario.delai();

    for classe in CLASSES {
        let mut t = Vec::with_capacity(TOURS);
        let mut occurrences: HashMap<String, usize> = HashMap::new();
        let mut tampon: VecDeque<(u128, Pick, Stop)> = VecDeque::new();
        for tour in 0..TOURS {
            let phase = scenario.phase(tour);
            let bras = run(banc.arms(classe));
            let id = id_de(graine, classe, tour);
            let provider = choisir(&bras, id);
            let j = *occurrences.get(&provider).unwrap_or(&0);
            occurrences.insert(provider.clone(), j + 1);
            let ok = tirage(
                graine,
                classe,
                &provider,
                j,
                theta_table(phase, scenario.table0(), classe, &provider),
            );
            let pick = Pick::new(provider.clone(), MODELE.to_string());
            let stop = if ok {
                Stop::Done
            } else {
                Stop::Failed("transport".into())
            };
            // Mesures de masse : la porte et la masse transférée de CE tour.
            {
                let (g, masse) = *banc.dernier.lock().unwrap();
                somme_gate += g;
                n_gate += 1.0;
                // Abstention = une politique qui POURRAIT transférer et s'y refuse.
                // A n'a aucun mécanisme de transfert : sa porte vaut 0 par construction,
                // et compter cela comme 240 abstentions ferait d'elle l'abstentionniste
                // maximale du banc. C'est une catégorie, pas une mesure.
                if g <= 0.0 && banc.politique.masse_variable() {
                    abstentions += 1.0;
                }
                somme_masse += masse;
            }
            tampon.push_back((id, pick, stop));
            if delai == 0 || tampon.len() > delai {
                let (id, pick, stop) = tampon.pop_front().expect("tampon non vide");
                run(banc.settle(id, Some(&pick), &stop, None));
            }
            t.push((provider, ok));
        }
        while let Some((id, pick, stop)) = tampon.pop_front() {
            run(banc.settle(id, Some(&pick), &stop, None));
        }
        traj.push(t);
    }

    Episode {
        traj,
        somme_gate,
        n_gate,
        abstentions,
        somme_masse,
    }
}

// ════════════════════════════════════════════════════════════════════════════
// 7. Mesures
// ════════════════════════════════════════════════════════════════════════════

#[derive(Clone, Copy, Default)]
struct Mesures {
    choix_optimaux: f64,
    total: f64,
    succes_t0: f64,
    succes_k: [f64; POINTS.len()],
    regret: f64,
    sous_opt_apres: f64,
    recup_taux: f64,
    recup_tour: f64,
    somme_gate: f64,
    n_gate: f64,
    abstentions: f64,
    somme_masse: f64,
}

impl Mesures {
    fn succes(&self) -> f64 {
        if self.total == 0.0 {
            0.0
        } else {
            self.choix_optimaux / self.total
        }
    }

    fn masse_moyenne(&self) -> f64 {
        if self.n_gate == 0.0 {
            0.0
        } else {
            self.somme_gate / self.n_gate
        }
    }
}

fn mesurer(episode: &Episode, scenario: Scenario) -> Mesures {
    let traj = &episode.traj;
    let n = CLASSES.len() as f64;
    let mut m = Mesures {
        somme_gate: episode.somme_gate,
        n_gate: episode.n_gate,
        abstentions: episode.abstentions,
        somme_masse: episode.somme_masse,
        ..Mesures::default()
    };
    let bascule = scenario.bascule_unique();
    let mut recup_tours: Vec<f64> = Vec::new();
    let mut recup_n = 0.0;

    for (i, classe) in CLASSES.iter().enumerate() {
        let t = &traj[i];
        let mut regret = 0.0;
        let mut sous_opt_apres = 0.0;
        for (k, (provider, _issue)) in t.iter().enumerate() {
            let phase = scenario.phase(k);
            let best = meilleur_bras_table(phase, scenario.table0(), classe);
            let optimal = provider == best;
            let r = theta_table(phase, scenario.table0(), classe, best)
                - theta_table(phase, scenario.table0(), classe, provider);
            m.total += 1.0;
            if optimal {
                m.choix_optimaux += 1.0;
            }
            regret += r;
            if k == 0 && optimal {
                m.succes_t0 += 1.0;
            }
            if let Some(j) = POINTS.iter().position(|p| *p == k)
                && optimal
            {
                m.succes_k[j] += 1.0;
            }
            if let Some(b) = bascule
                && k >= b
                && !optimal
            {
                sous_opt_apres += 1.0;
            }
        }
        m.regret += regret;
        if let Some(debut) = bascule {
            m.sous_opt_apres += sous_opt_apres;
            let rec = (debut..t.len()).find(|k| {
                (*k..t.len()).all(|q| {
                    t[q].0 == meilleur_bras_table(scenario.phase(q), scenario.table0(), classe)
                })
            });
            if let Some(k) = rec {
                recup_n += 1.0;
                recup_tours.push(k as f64);
            }
        }
    }

    m.regret /= n;
    m.succes_t0 /= n;
    for s in m.succes_k.iter_mut() {
        *s /= n;
    }
    if bascule.is_some() {
        m.sous_opt_apres /= n;
        m.recup_taux = recup_n / n;
        m.recup_tour = mediane(&recup_tours).unwrap_or(f64::NAN);
    }
    m
}

fn mediane(v: &[f64]) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    let n = s.len();
    Some(if n % 2 == 1 {
        s[n / 2]
    } else {
        (s[n / 2 - 1] + s[n / 2]) / 2.0
    })
}

/// Nom sans espace ni virgule, pour les annexes machine-lisibles.
fn cle(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect()
}

/// Nombre **signé** à `chiffres` décimales, « — » si indéfini (même doctrine que `fmt`).
///
/// Sans ça, un `f64` passé brut à `println!("{: >+11}")` sort en précision complète
/// (`+0.471000000000001`) : le lecteur lit un chiffre que personne n'a arrondi, et le
/// recopie tel quel. Une mesure affichée doit être une mesure lisible.
fn fmt_signe(v: f64, chiffres: usize) -> String {
    if v.is_nan() {
        "—".to_string()
    } else {
        format!("{v:+.chiffres$}")
    }
}

fn fmt(v: f64, chiffres: usize) -> String {
    if v.is_nan() {
        "—".to_string()
    } else {
        format!("{v:.chiffres$}")
    }
}

// ════════════════════════════════════════════════════════════════════════════
// 8. Forme du corpus et de la porte — rapide, sans magasin
// ════════════════════════════════════════════════════════════════════════════

#[test]
fn l7_corpus_est_bien_forme() {
    // Meilleur bras unique, avec une marge, dans les TROIS phases standard.
    for phase in 0..3 {
        for c in CLASSES {
            let mut vals: Vec<f64> = BRAS
                .iter()
                .map(|b| theta_table(phase, &PHASE0, c, b))
                .collect();
            vals.sort_by(|a, b| b.total_cmp(a));
            assert!(
                vals[0] - vals[1] >= 0.4,
                "phase {phase}, classe {c} : marge {:.3} < 0,4",
                vals[0] - vals[1]
            );
            assert_eq!(
                theta_table(phase, &PHASE0, c, meilleur_bras_table(phase, &PHASE0, c)),
                vals[0]
            );
        }
    }

    // θ′ (faible marge) : meilleur bras unique avec une marge ≥ 0,1 (signal difficile).
    for c in CLASSES {
        let mut vals: Vec<f64> = BRAS.iter().map(|b| theta_table(0, &PHASE4, c, b)).collect();
        vals.sort_by(|a, b| b.total_cmp(a));
        assert!(
            vals[0] - vals[1] >= 0.1,
            "θ′ classe {c} : marge {:.3} < 0,1 — trop bruitée pour être exploitable",
            vals[0] - vals[1]
        );
        assert_eq!(
            theta_table(0, &PHASE4, c, meilleur_bras_table(0, &PHASE4, c)),
            vals[0]
        );
        // θ′ préserve le meilleur bras de PHASE0 (les propriétés de relation sont intactes).
        assert_eq!(
            meilleur_bras_table(0, &PHASE4, c),
            meilleur_bras_table(0, &PHASE0, c),
            "θ′ classe {c} : le meilleur bras diffère de PHASE0 — la construction change les relations"
        );
    }

    // S1 : `un` est UTILE en phase 0 — chaque voisin partage le meilleur bras.
    for c in CLASSES {
        let best = meilleur_bras_table(0, &PHASE0, c);
        for v in voisins("un", c) {
            assert_eq!(
                meilleur_bras_table(0, &PHASE0, v),
                best,
                "relation `un` en phase 0 : le voisin {v} de {c} ne partage pas son meilleur bras"
            );
        }
    }

    // S2/S5 : `deux` et `trois` sont TROMPEUSES en phase 0 — aucun voisin ne partage.
    for rel in ["deux", "trois"] {
        for c in CLASSES {
            let best = meilleur_bras_table(0, &PHASE0, c);
            assert!(
                !voisins(rel, c).is_empty(),
                "relation `{rel}` : {c} doit avoir au moins un voisin pour être trompée"
            );
            for v in voisins(rel, c) {
                assert_ne!(
                    meilleur_bras_table(0, &PHASE0, v),
                    best,
                    "relation `{rel}` en phase 0 : le voisin {v} de {c} partage son meilleur bras"
                );
            }
        }
    }

    // S3 : les rôles s'INVERSENT en phase 1 (`deux` utile, `un` trompeuse).
    for c in CLASSES {
        let best = meilleur_bras_table(1, &PHASE0, c);
        for v in voisins("deux", c) {
            assert_eq!(
                meilleur_bras_table(1, &PHASE0, v),
                best,
                "relation `deux` en phase 1 : le voisin {v} de {c} ne partage pas son meilleur bras"
            );
        }
        for v in voisins("un", c) {
            assert_ne!(
                meilleur_bras_table(1, &PHASE0, v),
                best,
                "relation `un` en phase 1 : le voisin {v} de {c} partage son meilleur bras"
            );
        }
    }

    // S7/S8/S13 : en phase 2, les DEUX relations sont périmées.
    for rel in ["un", "deux"] {
        for c in CLASSES {
            let best = meilleur_bras_table(2, &PHASE0, c);
            for v in voisins(rel, c) {
                assert_ne!(
                    meilleur_bras_table(2, &PHASE0, v),
                    best,
                    "relation `{rel}` en phase 2 : le voisin {v} de {c} partage son meilleur bras — la capacité n'est pas inédite"
                );
            }
        }
    }

    // Les relations sont des appartenances : symétriques, sans boucle.
    for rel in ["un", "deux", "trois", "quatre", "cinq"] {
        for c in CLASSES {
            assert!(
                !voisins(rel, c).contains(&c),
                "relation `{rel}` : {c} est son propre voisin"
            );
            for v in voisins(rel, c) {
                assert!(
                    voisins(rel, v).contains(&c),
                    "relation `{rel}` : {c} cite {v} mais {v} ne cite pas {c}"
                );
            }
        }
    }

    // `quatre` est REDONDANTE (identique à `un`) ; `cinq` est CORRÉLÉE (non identique).
    for c in CLASSES {
        assert_eq!(
            voisins("quatre", c),
            voisins("un", c),
            "relation `quatre` : {c} ne réplique pas `un`"
        );
    }
    let cinq_differe = CLASSES
        .iter()
        .any(|c| voisins("cinq", c) != voisins("un", c));
    assert!(
        cinq_differe,
        "relation `cinq` doit différer de `un` (corrélée, pas identique)"
    );

    // `cinq` reste UTILE en phase 0 (c8↔c9 partagent le meilleur bras `d`).
    for c in CLASSES {
        let best = meilleur_bras_table(0, &PHASE0, c);
        for v in voisins("cinq", c) {
            assert_eq!(
                meilleur_bras_table(0, &PHASE0, v),
                best,
                "relation `cinq` en phase 0 : le voisin {v} de {c} ne partage pas son meilleur bras"
            );
        }
    }

    // `c8` et `c9` sont isolées dans `un` mais reliées dans `cinq`.
    for c in ["c8", "c9"] {
        assert!(
            voisins("un", c).is_empty(),
            "{c} doit être isolée dans `un`"
        );
        assert!(
            !voisins("cinq", c).is_empty(),
            "{c} doit avoir un voisin dans `cinq`"
        );
    }
}

#[test]
fn l7_porte_et_masse_sont_bien_formes() {
    let vide = ConfAbs::default();

    // À état vide, la porte vaut 1 pour toutes les politiques relationnelles :
    // la masse variable démarre exactement comme la masse constante (optimiste).
    for p in [
        Politique::B,
        Politique::C,
        Politique::D,
        Politique::E,
        Politique::F,
        Politique::G,
        Politique::H,
    ] {
        assert!(
            (p.porte(&vide) - 1.0).abs() < 1e-9,
            "à état vide, la porte de {p:?} vaut {:.3} au lieu de 1",
            p.porte(&vide)
        );
    }

    // La porte est dans [0,1] pour une confiance extrême (positive et négative).
    let confiant = ConfAbs {
        c: 5.0,
        c_h: [5.0; 2],
        l_h: [0.0; 2],
    };
    let mefiant = ConfAbs {
        c: -5.0,
        c_h: [-5.0; 2],
        l_h: [0.0; 2],
    };
    for p in [
        Politique::D,
        Politique::E,
        Politique::F,
        Politique::G,
        Politique::H,
    ] {
        let g = p.porte(&confiant);
        assert!(
            (0.0..=1.0).contains(&g),
            "porte confiante de {p:?} hors [0,1] : {g}"
        );
        let g = p.porte(&mefiant);
        assert!(
            (0.0..=1.0).contains(&g),
            "porte méfiante de {p:?} hors [0,1] : {g}"
        );
    }

    // G abstaît (g = 0) dès que la confiance passe sous le seuil.
    let sous_seuil = ConfAbs {
        c: THETA_ABST - 0.1,
        c_h: [THETA_ABST - 0.1; 2],
        l_h: [0.0; 2],
    };
    assert_eq!(
        Politique::G.porte(&sous_seuil),
        0.0,
        "G doit abstenir sous le seuil"
    );

    // La distribution est une vraie distribution : Σ p_i = 1 (fixe comme adaptative).
    let rels: Vec<(&'static str, &'static [&'static str])> =
        vec![("un", REL_UN[0].1), ("deux", REL_DEUX[0].1)];
    let etats: HashMap<&'static str, Etat> = HashMap::new();
    for p in [
        Politique::B,
        Politique::C,
        Politique::D,
        Politique::E,
        Politique::F,
        Politique::G,
        Politique::H,
    ] {
        let d = distribution(p, &rels, &etats);
        let somme: f64 = d.values().sum();
        assert!(
            (somme - 1.0).abs() < 1e-9,
            "distribution de {p:?} à état vide somme à {somme:.3} au lieu de 1"
        );
    }
}

// ════════════════════════════════════════════════════════════════════════════
// 9. Le banc
// ════════════════════════════════════════════════════════════════════════════

/// Diagnostic de la porte d'une politique à masse variable sur une classe : (classe, porte).
type DiagPorte = Vec<(String, f64)>;

#[test]
fn l7_confiance_masse() {
    let mut trajs: HashMap<(Scenario, Politique, u64), Traj> = HashMap::new();
    let mut mesures: HashMap<(Scenario, Politique), Vec<Mesures>> = HashMap::new();
    let mut couts: HashMap<(Scenario, Politique), Duration> = HashMap::new();
    let mut diag_porte: HashMap<(Scenario, Politique), DiagPorte> = HashMap::new();

    for (_, scenario) in SCENARIOS {
        for (_, politique) in POLITIQUES {
            let debut = Instant::now();
            let mut par_graine = Vec::new();
            for graine in GRAINES {
                let (episode, diag) = {
                    let (banc, nettoyage) = instancier(scenario, politique, graine);
                    let episode = jouer(&banc, scenario, graine);
                    let diag = if graine == GRAINES[0] && politique.masse_variable() {
                        Some(
                            CLASSES
                                .iter()
                                .map(|c| (c.to_string(), banc.porte_de(c)))
                                .collect::<Vec<_>>(),
                        )
                    } else {
                        None
                    };
                    drop(banc);
                    liberer(nettoyage);
                    (episode, diag)
                };
                if let Some(d) = diag {
                    diag_porte.insert((scenario, politique), d);
                }
                par_graine.push(mesurer(&episode, scenario));
                trajs.insert((scenario, politique, graine), episode.traj);
            }
            mesures.insert((scenario, politique), par_graine);
            couts.insert((scenario, politique), debut.elapsed());
        }
    }

    // ── Rapport ───────────────────────────────────────────────────────────
    let val = |s: Scenario, p: Politique, sel: &dyn Fn(&Mesures) -> f64| -> f64 {
        let v: Vec<f64> = mesures[&(s, p)].iter().map(sel).collect();
        mediane(&v).unwrap_or(f64::NAN)
    };
    let delta = |s: Scenario, p: Politique, sel: &dyn Fn(&Mesures) -> f64| -> f64 {
        let v: Vec<f64> = (0..GRAINES.len())
            .map(|i| sel(&mesures[&(s, p)][i]) - sel(&mesures[&(s, Politique::A)][i]))
            .collect();
        mediane(&v).unwrap_or(f64::NAN)
    };

    for (_, scenario) in SCENARIOS {
        let change = scenario.bascule_unique().is_some();
        println!("===== L7 · {} =====", nom_scenario(scenario));
        println!(
            "  {: <24} {: >6} {: >6} {: >6} {: >7} {: >8} {: >11} {: >6} {: >8} {: >9}",
            "politique",
            "t0",
            "k=4",
            "k=8",
            "succès",
            "regret",
            "Δregret / A",
            "porte",
            "sous-opt",
            "récup."
        );
        for (_, p) in POLITIQUES {
            let t0 = val(scenario, p, &|m| m.succes_t0);
            let k4 = val(scenario, p, &|m| m.succes_k[3]);
            let k8 = val(scenario, p, &|m| m.succes_k[4]);
            let suc = val(scenario, p, &|m| m.succes());
            let reg = val(scenario, p, &|m| m.regret);
            let d = delta(scenario, p, &|m| m.regret);
            let porte = val(scenario, p, &|m| m.masse_moyenne());
            let (sous, recup) = if change {
                (
                    fmt(val(scenario, p, &|m| m.sous_opt_apres), 2),
                    format!(
                        "{:.0}% @ t={}",
                        val(scenario, p, &|m| m.recup_taux) * 100.0,
                        fmt(val(scenario, p, &|m| m.recup_tour), 0)
                    ),
                )
            } else {
                ("—".to_string(), "—".to_string())
            };
            println!(
                "  {: <24} {: >6} {: >6} {: >6} {: >7} {: >8} {: >+11} {: >6} {: >8} {: >9}",
                nom_politique(p),
                fmt(t0, 2),
                fmt(k4, 2),
                fmt(k8, 2),
                fmt(suc, 3),
                fmt(reg, 2),
                fmt_signe(d, 2),
                fmt(porte, 2),
                sous,
                recup
            );
        }
    }
    println!("  (t0 / k=4 / k=8 : choix optimal après exactement 0, 4 et 8 observations ;");
    println!(
        "   succès : sur tous les tours ; Δregret/A : médiane par graine, > 0 = transfert NÉGATIF ;"
    );
    println!(
        "   porte : moyenne du facteur de masse g — 1 = masse pleine, < 1 = la politique a coupé ;"
    );
    println!(
        "   sous-opt : choix sous-optimaux après la première bascule ; récup. : taux et tour médian)"
    );

    // ── Masse exploitée, abstention, coût d'acquisition ──────────────────
    println!("===== L7 · masse exploitée / abstention / coût (médiane, 3 graines) =====");
    println!(
        "  {: <24} {: >8} {: >10} {: >10} {: >12}",
        "politique", "porte S8", "abst. S8", "masse S15", "coût S15"
    );
    for (_, p) in POLITIQUES {
        let porte_s8 = val(Scenario::ToutesTrompeuses, p, &|m| m.masse_moyenne());
        let abst_s8 = val(Scenario::ToutesTrompeuses, p, &|m| m.abstentions);
        let masse_s15 = val(Scenario::CoutAcquisition, p, &|m| m.somme_masse);
        let cout_s15 = masse_s15 * Scenario::CoutAcquisition.cout_par_masse();
        println!(
            "  {: <24} {: >8} {: >10} {: >10} {: >12}",
            nom_politique(p),
            fmt(porte_s8, 2),
            fmt(abst_s8, 0),
            fmt(masse_s15, 2),
            fmt(cout_s15, 2)
        );
    }
    println!(
        "  (porte S8 : le témoin discriminant — les politiques à masse variable doivent y couper ;"
    );
    println!(
        "   abst. S8 : tours où G a refusé de transférer ; masse/coût S15 : masse totale transférée et son coût)"
    );

    // ── Coût réel mesuré ─────────────────────────────────────────────────
    println!("===== L7 · coût (temps écoulé, 3 graines) =====");
    let mut cout_total: HashMap<Politique, Duration> = HashMap::new();
    for ((_, p), d) in &couts {
        *cout_total.entry(*p).or_insert(Duration::ZERO) += *d;
    }
    for (_, p) in POLITIQUES {
        let total = cout_total.get(&p).copied().unwrap_or(Duration::ZERO);
        let par_scenario: Duration = couts
            .iter()
            .filter(|((_, pp), _)| *pp == p)
            .map(|(_, d)| *d)
            .sum();
        println!(
            "  {: <24} total {: >5.1}s   (~{: >4.0} ms/scénario)",
            nom_politique(p),
            total.as_secs_f64(),
            par_scenario.as_secs_f64() * 1000.0 / SCENARIOS.len() as f64
        );
    }
    println!(
        "  (toutes les politiques relationnelles font le même nombre de lectures GQL par tour :"
    );
    println!("   la différence de coût est du calcul en mémoire, pas des lectures)");

    // ── Diagnostic : la porte apprise (graine 0) ─────────────────────────
    println!("===== L7 · porte apprise (graine 0) =====");
    for scenario in [
        Scenario::Concurrentes,
        Scenario::ToutesTrompeuses,
        Scenario::Discreditee,
        Scenario::RegimesSuccessifs,
    ] {
        println!("  · {} ·", nom_scenario(scenario));
        for p in [
            Politique::D,
            Politique::E,
            Politique::F,
            Politique::G,
            Politique::H,
        ] {
            let Some(classes) = diag_porte.get(&(scenario, p)) else {
                continue;
            };
            let lignes: Vec<String> = classes.iter().map(|(c, g)| format!("{c}:{g:.2}")).collect();
            println!("    {: <24} {}", nom_politique(p), lignes.join(" "));
        }
    }

    // ── Contribution marginale Δ_i (ablation par relation) ───────────────
    //
    // Δ_i = perte(sans i) − perte(avec i), la perte étant le **regret** (écart au
    // meilleur bras), pas la vraisemblance. Δ_i > 0 ⇒ la relation i améliore la
    // décision ; Δ_i < 0 ⇒ elle la dégrade ; Δ_i = 0 ⇒ elle ne change rien.
    //
    // Deux références, toutes deux MESURÉES et non supposées :
    //   · **hasard** — la médiane des Δ_j des AUTRES relations du même scénario :
    //     le crédit qu'obtiendrait une relation quelconque, sans rien savoir.
    //     Comparer Δ_i à cette référence dit si la politique distingue i d'une
    //     relation tirée au hasard.
    //   · **mémoire locale (A)** — Δ_A ≡ 0 *par construction*, et on l'ASSERTE plus
    //     bas au lieu de le supposer : A ne lit aucune relation, donc ablater l'une
    //     d'elles ne peut rien changer. « Δ_i vs mémoire locale » ≡ Δ_i − 0.
    //
    // Politique de référence : E (masse variable + répartition adaptative), le seul
    // coin du plan factoriel qui porte les DEUX mécanismes découplés.
    println!("===== L7 · contribution marginale Δ_i (politique E, ablation par relation) =====");
    println!(
        "  {: <34} {: <8} {: >8} {: >8} {: >8} {: >8}",
        "scénario", "relation", "Δ_i", "hasard", "vs A", "diverg."
    );
    let mut marg: HashMap<(Scenario, &'static str), f64> = HashMap::new();
    let mut marg_hasard: HashMap<(Scenario, &'static str), f64> = HashMap::new();
    for (_, scenario) in SCENARIOS {
        let rels = scenario.relations();
        if rels.len() < 2 {
            continue;
        }
        let avec = val(scenario, Politique::E, &|m| m.regret);
        let mut deltas: Vec<(&'static str, f64, f64)> = Vec::new();
        for (i, rel) in rels.iter().enumerate() {
            let sans: Vec<&'static str> = rels
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .map(|(_, r)| *r)
                .collect();
            let mut regrets_sans = Vec::new();
            let mut divergences = Vec::new();
            for graine in GRAINES {
                let (banc, nettoyage) = instancier_avec(scenario, Politique::E, graine, &sans);
                let episode = jouer(&banc, scenario, graine);
                drop(banc);
                liberer(nettoyage);
                regrets_sans.push(mesurer(&episode, scenario).regret);
                // Divergence de trajectoire : fraction des tours où le bras choisi
                // diffère entre le banc complet et le banc amputé. Ce n'est pas un
                // défaut — c'est l'effet causal de l'attribution — mais elle dit quelle
                // part de Δ_i vient d'une EXPÉRIENCE différente plutôt que de la seule
                // repondération. Divergence nulle ⇒ Δ_i mesure la repondération pure.
                let complet = &trajs[&(scenario, Politique::E, graine)];
                let total: usize = complet.iter().map(|c| c.len()).sum();
                let ecarts: usize = complet
                    .iter()
                    .zip(episode.traj.iter())
                    .map(|(a, b)| {
                        a.iter()
                            .zip(b.iter())
                            .filter(|((x, _), (y, _))| x != y)
                            .count()
                    })
                    .sum();
                divergences.push(ecarts as f64 / total as f64);
            }
            let perte_sans = mediane(&regrets_sans).unwrap_or(f64::NAN);
            let div = mediane(&divergences).unwrap_or(0.0);
            deltas.push((*rel, perte_sans - avec, div));
        }
        for (k, t) in deltas.iter().enumerate() {
            let d = t.1;
            let autres: Vec<f64> = deltas
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != k)
                .map(|(_, u)| u.1)
                .collect();
            let hasard = mediane(&autres).unwrap_or(f64::NAN);
            marg.insert((scenario, t.0), d);
            marg_hasard.insert((scenario, t.0), hasard);
            println!(
                "  {: <34} {: <8} {: >+8.2} {: >+8.2} {: >+8.2} {: >7.0}%",
                nom_scenario(scenario),
                t.0,
                d,
                hasard,
                d,
                t.2 * 100.0
            );
        }
    }
    println!(
        "  (Δ_i > 0 : la relation i améliore la décision ; hasard : Δ médian des AUTRES relations ;"
    );
    println!(
        "   vs A : identique à Δ_i, car la mémoire locale ne lit aucune relation — Δ_A ≡ 0, asserté ;"
    );
    println!("   diverg. : tours dont le bras choisi change sous ablation)");

    // ── Transfert UTILE perdu par abstention ────────────────────────────
    //
    // G ne diffère de E que par **une** chose : la porte dure (`g = 0` sous θ au lieu
    // de `exp(C_abs)`). Toute différence de regret entre G et E sur un monde où la
    // relation est RÉELLEMENT utile est donc imputable à l'abstention, et à rien
    // d'autre. C'est le coût de l'abstention, que le témoin S8 (où elle est
    // souhaitable) ne peut pas révéler.
    println!("===== L7 · transfert UTILE perdu par abstention (G vs E, mondes utiles) =====");
    println!(
        "  {: <34} {: >7} {: >8} {: >10} {: >10} {: >12}",
        "scénario", "abst. G", "porte G", "Δregret G", "Δregret E", "perdu (G−E)"
    );
    let mut perte_abstention: HashMap<Scenario, f64> = HashMap::new();
    for scenario in [
        Scenario::Utile,
        Scenario::RaresBruitees,
        Scenario::ConfianceInitiale,
    ] {
        let abst = val(scenario, Politique::G, &|m| m.abstentions);
        let porte_g = val(scenario, Politique::G, &|m| m.masse_moyenne());
        let dg = delta(scenario, Politique::G, &|m| m.regret);
        let de = delta(scenario, Politique::E, &|m| m.regret);
        let perdu = dg - de;
        perte_abstention.insert(scenario, perdu);
        println!(
            "  {: <34} {: >7.0} {: >8.2} {: >+10.2} {: >+10.2} {: >+12.2}",
            nom_scenario(scenario),
            abst,
            porte_g,
            dg,
            de,
            perdu
        );
    }
    println!("  (abst. G : tours où G refuse de transférer alors que la relation est utile ;");
    println!(
        "   perdu : regret supplémentaire de G par rapport à E, imputable à la seule abstention)"
    );

    println!("==================================================================");

    // ── INVARIANTS (assertés) ─────────────────────────────────────────────
    // 1. A ne lit aucune relation ni la confiance : sa trajectoire ne dépend pas du
    //    scénario, tant que le monde (phase 0) et les tirages sont les mêmes.
    let figes = [
        Scenario::Trompeuse,
        Scenario::Concurrentes,
        Scenario::PlusieursTrompeuses,
        Scenario::Redondantes,
        Scenario::RedondantesCorrelees,
        Scenario::CoutAcquisition,
        Scenario::ConfianceInitiale,
        Scenario::Absente,
    ];
    for graine in GRAINES {
        let reference = trajs[&(Scenario::Utile, Politique::A, graine)].clone();
        for scenario in figes {
            assert_eq!(
                reference,
                trajs[&(scenario, Politique::A, graine)],
                "INVARIANT : graine {graine} — la politique A change de trajectoire selon le scénario ({})",
                nom_scenario(scenario)
            );
        }
    }

    // 2. Pas de relation ⇒ pas de transfert ⇒ B..H ≡ A.
    for graine in GRAINES {
        let a = trajs[&(Scenario::Absente, Politique::A, graine)].clone();
        for p in [
            Politique::B,
            Politique::C,
            Politique::D,
            Politique::E,
            Politique::F,
            Politique::G,
            Politique::H,
        ] {
            assert_eq!(
                a,
                trajs[&(Scenario::Absente, p, graine)],
                "INVARIANT : graine {graine} — {} transfère alors qu'aucune relation n'existe",
                nom_politique(p)
            );
        }
    }

    // 3. Une seule relation ⇒ la répartition est dégénérée (p = 1) : à MASSE CONSTANTE,
    //    B ≡ C ; à MASSE VARIABLE (porte lisse), D ≡ E.
    for scenario in [Scenario::Utile, Scenario::Trompeuse] {
        for graine in GRAINES {
            assert_eq!(
                trajs[&(scenario, Politique::B, graine)],
                trajs[&(scenario, Politique::C, graine)],
                "INVARIANT : graine {graine} — B ≠ C sur {} alors qu'une seule relation dégénère la répartition",
                nom_scenario(scenario)
            );
            assert_eq!(
                trajs[&(scenario, Politique::D, graine)],
                trajs[&(scenario, Politique::E, graine)],
                "INVARIANT : graine {graine} — D ≠ E sur {} alors qu'une seule relation dégénère la répartition",
                nom_scenario(scenario)
            );
        }
    }

    // 4. Relations redondantes identiques ⇒ signaux identiques ⇒ B ≡ C et D ≡ E.
    for graine in GRAINES {
        assert_eq!(
            trajs[&(Scenario::Redondantes, Politique::B, graine)],
            trajs[&(Scenario::Redondantes, Politique::C, graine)],
            "INVARIANT : graine {graine} — B ≠ C sur des relations redondantes identiques"
        );
        assert_eq!(
            trajs[&(Scenario::Redondantes, Politique::D, graine)],
            trajs[&(Scenario::Redondantes, Politique::E, graine)],
            "INVARIANT : graine {graine} — D ≠ E sur des relations redondantes identiques"
        );
    }

    // 5. À magasin vide (premier tour de c0), aucune politique ne transfère — même si des
    //    relations existent : A..H font le même premier choix. C'est le seul tour où le
    //    magasin ET l'état de confiance sont vides ; aux classes suivantes, les politiques
    //    qui apprennent ont déjà pu diverger (et donc diverger le magasin), ce qui n'est
    //    pas un défaut. La propriété « porte = 1 et répartition uniforme à état vide » est
    //    elle, vérifiée terme à terme dans `l7_porte_et_masse_sont_bien_formes`.
    for (_, scenario) in SCENARIOS {
        for graine in GRAINES {
            let reference = trajs[&(scenario, Politique::A, graine)][0][0].0.clone();
            for p in [
                Politique::B,
                Politique::C,
                Politique::D,
                Politique::E,
                Politique::F,
                Politique::G,
                Politique::H,
            ] {
                assert_eq!(
                    reference,
                    trajs[&(scenario, p, graine)][0][0].0,
                    "INVARIANT : graine {graine}, {} — le premier choix de {} ({}) diffère de A ({}) sur c0 (magasin vide)",
                    nom_scenario(scenario),
                    nom_politique(p),
                    trajs[&(scenario, p, graine)][0][0].0,
                    reference
                );
            }
        }
    }

    // 6. La référence « mémoire locale » de la contribution marginale est EXACTE, pas
    //    supposée : A ne lit aucune relation, donc lui retirer une relation ne peut rien
    //    changer. Si cette assertion tombe, Δ_A ≠ 0 et la comparaison « Δ_i vs A » perd
    //    son sens.
    for graine in GRAINES {
        let rels = Scenario::Concurrentes.relations();
        let sans = &rels[1..];
        assert!(
            !sans.is_empty(),
            "le scénario d'ablation doit garder au moins une relation"
        );
        let (banc, nettoyage) = instancier_avec(Scenario::Concurrentes, Politique::A, graine, sans);
        let episode = jouer(&banc, Scenario::Concurrentes, graine);
        drop(banc);
        liberer(nettoyage);
        assert_eq!(
            episode.traj,
            trajs[&(Scenario::Concurrentes, Politique::A, graine)],
            "INVARIANT : graine {graine} — la mémoire locale A change de trajectoire quand on lui retire une relation : elle en lit une, donc Δ_A ≠ 0"
        );
    }

    // ── HYPOTHÈSES (imprimées, jamais assertées) ──────────────────────────
    let mut refutees = 0usize;
    macro_rules! hypothese {
        ($nom:expr, $cond:expr, $mesure:expr) => {{
            let tenue = $cond;
            if !tenue {
                refutees += 1;
            }
            println!(
                "  [{}] {} — {}",
                if tenue { "CONFIRMÉE" } else { "RÉFUTÉE  " },
                $nom,
                $mesure
            );
        }};
    }

    let regret = |s: Scenario, p: Politique| val(s, p, &|m: &Mesures| m.regret);
    let sous_opt = |s: Scenario, p: Politique| val(s, p, &|m: &Mesures| m.sous_opt_apres);
    let porte = |s: Scenario, p: Politique| val(s, p, &|m: &Mesures| m.masse_moyenne());

    println!("===== L7 · hypothèses (verdicts, aucune assertion) =====");
    // Témoins de transfert (masse constante, répartition fixe = B).
    hypothese!(
        "H1 une relation utile transfère positivement",
        regret(Scenario::Utile, Politique::B) < regret(Scenario::Utile, Politique::A),
        format!(
            "S1 regret B {:.2} vs A {:.2} → {:+.2}",
            regret(Scenario::Utile, Politique::B),
            regret(Scenario::Utile, Politique::A),
            regret(Scenario::Utile, Politique::B) - regret(Scenario::Utile, Politique::A)
        )
    );
    hypothese!(
        "H2 une relation trompeuse produit un transfert NÉGATIF",
        regret(Scenario::Trompeuse, Politique::B) > regret(Scenario::Trompeuse, Politique::A),
        format!(
            "S2 regret B {:.2} vs A {:.2} → {:+.2}",
            regret(Scenario::Trompeuse, Politique::B),
            regret(Scenario::Trompeuse, Politique::A),
            regret(Scenario::Trompeuse, Politique::B) - regret(Scenario::Trompeuse, Politique::A)
        )
    );
    // Effet séparé de la RÉPARTITION (masse constante).
    hypothese!(
        "H3 la répartition seule réduit le coût de la relation trompeuse",
        regret(Scenario::Concurrentes, Politique::C) < regret(Scenario::Concurrentes, Politique::B),
        format!(
            "S4 regret C {:.2} vs B {:.2} → {:+.2}",
            regret(Scenario::Concurrentes, Politique::C),
            regret(Scenario::Concurrentes, Politique::B),
            regret(Scenario::Concurrentes, Politique::C)
                - regret(Scenario::Concurrentes, Politique::B)
        )
    );
    // Effet séparé de la MASSE (répartition fixe) — le point nouveau de L7.
    hypothese!(
        "H4 (toutes trompeuses) la MASSE seule coupe le transfert négatif",
        regret(Scenario::ToutesTrompeuses, Politique::D)
            < regret(Scenario::ToutesTrompeuses, Politique::B),
        format!(
            "S8 regret D {:.2} vs B {:.2} → {:+.2}",
            regret(Scenario::ToutesTrompeuses, Politique::D),
            regret(Scenario::ToutesTrompeuses, Politique::B),
            regret(Scenario::ToutesTrompeuses, Politique::D)
                - regret(Scenario::ToutesTrompeuses, Politique::B)
        )
    );
    hypothese!(
        "H5 (toutes trompeuses) masse + répartition ≥ chacune seule",
        regret(Scenario::ToutesTrompeuses, Politique::E)
            <= regret(Scenario::ToutesTrompeuses, Politique::C)
                .min(regret(Scenario::ToutesTrompeuses, Politique::D)),
        format!(
            "S8 regret E {:.2} vs min(C {:.2}, D {:.2})",
            regret(Scenario::ToutesTrompeuses, Politique::E),
            regret(Scenario::ToutesTrompeuses, Politique::C),
            regret(Scenario::ToutesTrompeuses, Politique::D)
        )
    );
    // Calibration de la porte.
    hypothese!(
        "H6 la porte de masse est calibrée (utile > trompeuse)",
        porte(Scenario::Utile, Politique::D) > porte(Scenario::ToutesTrompeuses, Politique::D),
        format!(
            "porte D : S1 {:.2} vs S8 {:.2}",
            porte(Scenario::Utile, Politique::D),
            porte(Scenario::ToutesTrompeuses, Politique::D)
        )
    );
    // Récupération : en phase 0 `deux` trompeuse (E coupe, B subit), en phase 1 `deux`
    // utile (E récupère sa porte et rejoint B) — le regret TOTAL doit donc favoriser E.
    hypothese!(
        "H7 (discréditée redevient fiable) la porte récupère",
        regret(Scenario::Discreditee, Politique::E) < regret(Scenario::Discreditee, Politique::B),
        format!(
            "S10 regret E {:.2} vs B {:.2} → {:+.2}",
            regret(Scenario::Discreditee, Politique::E),
            regret(Scenario::Discreditee, Politique::B),
            regret(Scenario::Discreditee, Politique::E)
                - regret(Scenario::Discreditee, Politique::B)
        )
    );
    // Plasticité multi-horizons.
    hypothese!(
        "H8 (régimes successifs) le multi-horizon s'adapte mieux",
        sous_opt(Scenario::RegimesSuccessifs, Politique::F)
            < sous_opt(Scenario::RegimesSuccessifs, Politique::E),
        format!(
            "S12 choix sous-optimaux après bascule : F {:.2} vs E {:.2}",
            sous_opt(Scenario::RegimesSuccessifs, Politique::F),
            sous_opt(Scenario::RegimesSuccessifs, Politique::E)
        )
    );
    hypothese!(
        "H9 (régimes successifs) le hedge ne dégrade pas la moyenne fixe",
        sous_opt(Scenario::RegimesSuccessifs, Politique::H)
            <= sous_opt(Scenario::RegimesSuccessifs, Politique::F),
        format!(
            "S12 choix sous-optimaux après bascule : H {:.2} vs F {:.2}",
            sous_opt(Scenario::RegimesSuccessifs, Politique::H),
            sous_opt(Scenario::RegimesSuccessifs, Politique::F)
        )
    );
    // Abstention et coût.
    hypothese!(
        "H10 (coût d'acquisition) l'abstention coupe la masse",
        porte(Scenario::CoutAcquisition, Politique::G)
            < porte(Scenario::CoutAcquisition, Politique::B),
        format!(
            "S15 porte G {:.2} vs B {:.2}",
            porte(Scenario::CoutAcquisition, Politique::G),
            porte(Scenario::CoutAcquisition, Politique::B)
        )
    );
    hypothese!(
        "H11 (coût d'acquisition) G s'abstient effectivement",
        val(Scenario::CoutAcquisition, Politique::G, &|m| m.abstentions) > 0.0,
        format!(
            "S15 abstentions G : {:.0} tours",
            val(Scenario::CoutAcquisition, Politique::G, &|m| m.abstentions)
        )
    );
    // Robustesse au retard et à l'a priori faux.
    hypothese!(
        "H12 (confirmations retardées) la masse variable reste utile",
        regret(Scenario::ConfirmationsRetardees, Politique::E)
            < regret(Scenario::ConfirmationsRetardees, Politique::A),
        format!(
            "S16 regret E {:.2} vs A {:.2}",
            regret(Scenario::ConfirmationsRetardees, Politique::E),
            regret(Scenario::ConfirmationsRetardees, Politique::A)
        )
    );
    hypothese!(
        "H13 (confiance initiale sous-calibrée) la porte se corrige et le transfert reste positif",
        regret(Scenario::ConfianceInitiale, Politique::E)
            < regret(Scenario::ConfianceInitiale, Politique::A),
        format!(
            "S17 regret E {:.2} vs A {:.2}",
            regret(Scenario::ConfianceInitiale, Politique::E),
            regret(Scenario::ConfianceInitiale, Politique::A)
        )
    );
    // Complément : contribution marginale par relation, et coût de l'abstention.
    // Les deux références de Δ_i sont mesurées (hasard) ou assertées exactes (A).
    hypothese!(
        "H14 (contribution marginale) sur S4 l'utile pèse plus que la trompeuse",
        marg[&(Scenario::Concurrentes, "un")] > marg[&(Scenario::Concurrentes, "deux")]
            && marg[&(Scenario::Concurrentes, "un")] > marg_hasard[&(Scenario::Concurrentes, "un")],
        format!(
            "S4 Δ un {:+.2} vs Δ deux {:+.2}, hasard {:+.2}",
            marg[&(Scenario::Concurrentes, "un")],
            marg[&(Scenario::Concurrentes, "deux")],
            marg_hasard[&(Scenario::Concurrentes, "un")]
        )
    );
    hypothese!(
        "H15 (contribution marginale) sur S6 les redondantes sont interchangeables",
        (marg[&(Scenario::Redondantes, "un")] - marg[&(Scenario::Redondantes, "quatre")]).abs()
            <= 0.10,
        format!(
            "S6 Δ un {:+.2} vs Δ quatre {:+.2} → écart {:.2} (seuil 0,10)",
            marg[&(Scenario::Redondantes, "un")],
            marg[&(Scenario::Redondantes, "quatre")],
            (marg[&(Scenario::Redondantes, "un")] - marg[&(Scenario::Redondantes, "quatre")]).abs()
        )
    );
    hypothese!(
        "H16 (abstention) sur un monde utile l'abstention mord et coûte",
        val(Scenario::Utile, Politique::G, &|m| m.abstentions) > 0.0
            && perte_abstention[&Scenario::Utile] > 0.0,
        format!(
            "S1 abstentions G {:.0} tours, perdu vs E {:+.2}",
            val(Scenario::Utile, Politique::G, &|m| m.abstentions),
            perte_abstention[&Scenario::Utile]
        )
    );
    println!(
        "  → {refutees} hypothèse(s) réfutée(s) sur 16 (aucune n'invalide le test : un résultat négatif est un résultat)"
    );

    // ── Données brutes par graine (annexe, machine-lisible) ───────────────
    //
    // Une ligne par (scénario, politique, graine) : 18 × 8 × 3 = 432 lignes, les
    // mêmes entiers que les médianes ci-dessus. Sans elles, une médiane n'est pas
    // auditable — on ne peut ni recalculer, ni voir la dispersion entre graines.
    println!(
        "===== L7 · données brutes par graine (regret, succès, porte, masse, abstentions) ====="
    );
    println!("scenario,politique,graine,regret,succes,porte,masse,abstentions");
    for (_, scenario) in SCENARIOS {
        for (_, p) in POLITIQUES {
            for (i, graine) in GRAINES.iter().enumerate() {
                let m = &mesures[&(scenario, p)][i];
                println!(
                    "{},{},{graine},{:.4},{:.4},{:.4},{:.4},{:.0}",
                    cle(nom_scenario(scenario)),
                    cle(nom_politique(p)),
                    m.regret,
                    m.succes(),
                    m.masse_moyenne(),
                    m.somme_masse,
                    m.abstentions
                );
            }
        }
    }
}
