# Consolidation A/B/D/K — SHA commun + suites communes

## Identité

| objet | valeur |
|---|---|
| **SHA mesuré (code)** | `0a6211fc0d0832d7d5db02c72009b0e83e9b1665` |
| branche | `integ/abdk` |
| worktree isolé | `/Users/triviere/projects/this-rs/_wt-abdk` |
| base commune des deux lignées | `a583633faf2a29c8a641cd4723788636dde84d49` |
| delta A/B/D réuni | `6c21ed402c7d789ca1e7328a38cd14b11d7dabe9` (`chore/convergence-abd`) |
| delta K réuni | `33eb9dd1c38e99a1f389adeb817e33456a46a326` + `66eb98e1e7ada4f584817b641e885b941ed33469` (`qualif/k-allocation`) |
| toolchain | rustc 1.100.0 (0ef1bc386 2026-11-09) |
| features | `obrain` |
| target dir | `_wt-abdk-target` (hors arbre) |
| checkout partagé `this` | NON utilisé pour écrire ; `git status` vide avant et après |
| push | AUCUN |

Chaîne des commits de consolidation (au-dessus de `6c21ed40`) :

1. `bae60cdb` — cherry-pick `33eb9dd1` (allocation atomique K), **EXIT=0**
2. `b78aa8ea` — cherry-pick `66eb98e1` (journal k-alloc), **EXIT=0**
3. `2c986697` — résolution sémantique du codec OBRR + lints hérités bloquant clippy
4. `002ccf04` — rustfmt sur `h3_v2_chaine_autorite.rs` (dette héritée)
5. `850dee6f` — journal intermédiaire (documentation seule)
6. `0a6211fc` — rustfmt sur la dette héritée du périmètre A/B/D

## 1. Aucun conflit TEXTUEL, un seul conflit SÉMANTIQUE

Les deux lignées partageaient `a583633f` et n'écrivaient **jamais dans les mêmes
fichiers** : les deux cherry-picks sont passés à `EXIT=0`. Le conflit était réel
mais invisible au merge — quatre erreurs de compilation, toutes dans
`tests/k_allocation_atomique.rs`, toutes sur le **codec OBRR**.

| grandeur | survit | écarté |
|---|---|---|
| codec OBRR | A/B/D : `ENREGISTREMENT_VERSION = 5`, `domaine: String` + `ecrivain: u64`, `encoder() -> Result` | le témoin K avait été écrit contre `V2` : champ unique `backend: u64`, `encoder() -> Vec<u8>` |
| allocation K | K : `AutoriteK` à verrou exclusif (`src/autorite_k.rs`) — unique implémentation | A/B/D n'y touchait pas : aucun doublon à réconcilier |
| chaîne de récupération | A/B/D : `qualifier` → `relire_qualifie` → `RecordLegacy::resoudre_obligation` | aucune seconde chaîne |
| registre durable | `ecrire_durable` (`src/reconciliation.rs:620`), seule primitive, appelée par `autorite_k` | aucun registre ad hoc |

**Résolution retenue : c'est le codec de A/B/D qui survit**, et le témoin K est
PORTÉ dessus — pas l'inverse. `backend` se scinde en `domaine` + `ecrivain`, qui
sont **deux grandeurs distinctes** : l'identité de base est hors-bande et
n'apparaît nulle part dans la référence ; `writer.id` n'est pas un domaine (deux
bases peuvent le partager et produire des `ReferenceTentative` identiques octet
pour octet). Les fusionner aurait été la faute exacte que le renommage corrige.

**Le témoin n'a pas été affaibli** — assertions inchangées : V1 `k = "7"`
(chaîne) reste en `QuarantaineLegacy` et n'est **jamais** promu en `K = 7` ; le
codec courant refuse ces octets (`VersionInconnue(1)`) ; la corruption d'un
record courant reste un refus NOMMÉ (`VersionInconnue(99)`) ; les octets V1 sont
préservés VERBATIM au rejeu disque.

**Preuve structurelle de non-duplication** (`grep` sur `src/`) :
- un seul `pub fn emettre` — `src/autorite_k.rs:179`, délégué à `emettre_observe:190` ;
- un seul `ENREGISTREMENT_MAGIC` / une seule version courante — `src/reconciliation.rs:55,62` ;
- un seul `pub backend` restant, et c'est celui d'`EnregistrementV1` (vue legacy, `:725`), pas le record courant ;
- une seule `resoudre_obligation`, une seule `qualifier`, une seule `ecrire_durable`.

## 2. Trois familles de dettes HÉRITÉES, réparées (jamais de logique touchée)

Toutes viennent de `6c21ed40`, aucune n'est du code écrit par la fusion ; toutes
vérifiées telles sur `6c21ed40` **avant** correction.

| défaut | où | preuve du caractère neutre |
|---|---|---|
| `doc_lazy_continuation` (bloquait `clippy -D warnings`) | `tests/h3_v2_chaine_autorite.rs` | paragraphe séparé, doc seule |
| `redundant_field_names` ×3 (bloquait `clippy -D warnings`) | `tests/k_durable_autorite.rs`, `k: k` → `k` | sémantique identique |
| rustfmt (bloquait le hook pre-push), 8 hunks | `reconciliation.rs` (4), `h3_v2_cycle_harness.rs` (2), `durabilite_obrr.rs` (1), `reconciliation_composant.rs` (1) | flux de jetons comparé (espaces retirés) : **0 écart** pour `durabilite_obrr`/`h3_v2_cycle_harness` ; **1 écart** pour les deux autres = une VIRGULE TERMINALE |

Note : `src/lib.rs` paraissait non formaté ; en réalité rustfmt descend dans ses
sous-modules et signalait `reconciliation.rs`. `lib.rs` n'a pas été touché.

## 3. Pin Obrain RÉEL — déclaré / résolu / verrouillé

Les trois concordent (`bench/consolidation-abdk/pin.txt`), pour les six crates
`obrain-*`, `cargo metadata --features obrain` → `EXIT=0` :

```
source = git+file:///Users/triviere/projects/obrain/obrain-db?rev=dabcf91d38a6d779dea674b2f31007112971e5cf#dabcf91d...
```

**Écart de pin introduit par A/B/D** : `a583633f` portait
`git+https://github.com/obrain-db/obrain` rev `89d169d7…` ; `6c21ed40` le
re-pointe sur un chemin **LOCAL**. Ce sont les deux seuls pins de l'arbre
consolidé, et le seul pin EFFECTIF est le local.

Mesuré sur le dépôt obrain local : `dabcf91d` est un merge LOCAL de la branche
`exp/lot-de`, et **aucune branche de suivi distante du clone ne le contient**
(`git branch -r --contains dabcf91d` → vide). L'absence DISTANTE n'est **pas**
qualifiée : `git ls-remote` a été refusé (clé SSH indisponible ici).

Mesuré aussi : **`Cargo.lock` est ignoré par git** (`.gitignore:8`) — la
résolution des dépendances ne fait pas partie du SHA. Le SHA atteste les
sources, pas l'arbre résolu.

## 4. Suites exécutées ENSEMBLE, même SHA, codes de sortie séparés

`bench/consolidation-abdk/suites.log`, arbre commité ; hors le journal lui-même,
`git status` est propre :

| suite | tests | EXIT |
|---|---|---|
| `reconciliation_composant` | 2 | 0 |
| `h3_v2_cycle_harness` | 5 | 0 |
| `h3_v2_chaine_autorite` | 7 | 0 |
| `k_durable_autorite` | 8 | 0 |
| `durabilite_obrr` | 15 | 0 |
| `k_allocation_atomique` | 9 | 0 |
| `k_collision_concurrente` | 2 | 0 |
| **total** | **48** | **0 partout** |

Sur le même arbre :
- `cargo test --lib` → **1364 passed, 0 failed, 1 ignored**, `EXIT=0` ;
- `clippy -p this-rs --features obrain --all-targets -- -D warnings` → `EXIT=0` ;
- `rustfmt --edition 2024 --check` sur les 10 `.rs` du périmètre → `EXIT=0`.

Les lignes « 1 passed; N filtered out » des journaux sont les ré-exécutions du
binaire par les témoins multi-PROCESSUS (relance de soi-même en `--exact`), pas
des tests supplémentaires.

## 5. Ce que ce SHA établit

- **DÉMONTRÉ** — chaque témoin discriminant échoue si sa propriété manque.
  `k_collision_concurrente` échouait sur `a583633f`
  (`bench/k-alloc/base-collision.log`, `EXIT=101`, K(a)=K(b)=1) et passe ici
  (K distincts 1 et 2) : l'allocation atomique est bien la cause. Le V1 `"7"`
  n'est pas promu : s'il était réinterprété, les octets V1 (longueur 1 + `0x37`)
  donneraient un `k` de 16 octets différent de 7 et l'assertion tomberait.
- **MESURÉ** — 48/48 tests + 1364 tests de lib + clippy + rustfmt, tous `EXIT=0`,
  toolchain 1.100.0, features `obrain`, sur `0a6211fc`.
- **RELU** — une seule implémentation par grandeur (§1), sources nommées ;
  `domaine` est encodé mais JAMAIS vérifié depuis la référence.
- **INTERPRÉTÉ** — l'absence de conflit textuel signifie que les deux lignées
  n'ont jamais écrit dans les mêmes fichiers ; elle ne dit rien de leur
  compatibilité sémantique, qui a dû être établie à la main (§1).

## 6. Réserves NOMMÉES — ce que ce candidat ne prouve PAS

1. **Identité de domaine NON RÉSOLUE.** Le verrou d'`AutoriteK` est local au
   système de fichiers portant `<état>.verrou`. Il démontre l'atomicité entre
   instances et entre processus SUR CE FICHIER ; il ne démontre **aucune
   continuité après restauration** : un retour arrière du fichier d'état n'est
   pas détectable. Seule une régression *dans un processus vivant* est refusée
   (via `dernier_emis`). Un témoin externe (journal d'émission, ancre hors du
   domaine) serait nécessaire — il n'existe pas ici.
2. **Contrôle de domaine hors-bande ≠ identité native backend.** `domaine` est
   une chaîne conservée par le consommateur et jamais vérifiée par
   `reconcilier` (indémontrable depuis la référence). Ce n'est PAS une preuve
   d'origine fournie par le backend et ne doit jamais être présenté comme telle.
3. **Identité ENGAGÉE ≠ effet cognitif CONFIRMÉ.** Les suites montrent qu'une
   tentative est engagée, liée, résolue et rejouable. Elles ne montrent pas
   qu'un effet cognitif a été produit dans le backend ni qu'il est observable :
   aucun témoin de bout en bout ne le mesure.
4. **Pin non reproductible.** Pin effectif = `file://` sur un rev absent de
   toute branche de suivi distante du clone (absence distante non qualifiée).
   Candidat **expérimental et local** : ne se rejoue pas ailleurs, ne change pas
   le pin de production.
5. **`Cargo.lock` hors SHA** (`.gitignore:8`) : la résolution des dépendances
   n'est pas attestée par le SHA.
6. **Hook pre-push non exécuté en entier.** `rustfmt` et
   `clippy --features obrain --all-targets -D warnings` sont verts (les deux
   conditions du hook sur ce périmètre), mais la commande exacte du hook
   (`clippy --all-targets --all-features -D warnings`) n'a pas été menée à son
   terme ici : le build *toutes features* dépasse le budget de temps de la
   session. Le hook s'exécutera au push — acte de l'orchestrateur, pas le mien.
   Aucun `--no-verify` n'a jamais été utilisé.
7. **Autonomie des parties pures non extraite.** Le module `reconciliation.rs`
   importe les types substrate : « parties pures this-rs » est établi par
   SÉPARATION, jamais par extraction en module compilant sur le pin `7a795370`.
8. **Périmètre non mesuré** : ScyllaDB, les autres backends, le chargeur wasm,
   et toute la matrice transactionnelle (5 configs × 5 suites).

## 7. Verdict

**CANDIDAT EXPÉRIMENTAL — consolidation A/B/D/K RÉUSSIE, réserves nommées.**

Une seule allocation K, un seul codec OBRR, une seule chaîne de récupération,
un seul registre durable : mesuré structurellement ; et les 5 suites A/B/D et
les 2 suites K passent **ensemble** sur le même SHA, `EXIT=0` partout.

Ce verdict est prononcé sur `0a6211fc0d0832d7d5db02c72009b0e83e9b1665`
exactement, et **ne se transfère à aucun autre SHA**.
