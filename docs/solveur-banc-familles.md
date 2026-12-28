# Le solveur ouvert mesuré sur des familles de formules

Le solveur ouvert (`this-inert-generator`, module `cdcl_open`) a deux façons de décider :
`Activity`, qui suit les conflits récents, et `Lookahead`, qui lit la formule et essaie
avant de décider. Jusqu'ici, laquelle prendre se décidait à la main, et les chiffres qui
circulaient venaient de scripts jetés après usage.

Cette page décrit ce qui les remplace :

- **un banc qui se relance tel quel**, `sat_families` : les formules sont tirées de graines
  fixes par le binaire lui-même, la limite est comptée en pas du solveur et non en temps ;
- **`cdcl_open::solve_by_turns`** : les deux règles à tour de rôle, pour l'appelant qui ne
  sait pas laquelle sa formule demande ;
- **`Solver::resume`** : reprendre une recherche qu'une limite a coupée.

Tout est additif. `solve`, `Solver::solve` et `Branching` n'ont pas changé : le banc donne
pour `activity` et `lookahead:16` les mêmes réponses, conflits et pas avant et après.

## Lancer le banc

```text
cargo run --release -p this-inert-generator --example sat_families -- run quick
sat_families list   [<suite>]
sat_families run    [<suite>] [--rules activity,lookahead:16,turns:16] [--steps <n>]
sat_families dimacs <dossier> [<suite>]
```

Une suite est `smoke` (9 formules, celle des essais), `quick` (18, une dizaine de secondes),
`full` (40, quelques minutes), ou des noms de formules séparés par des virgules. Un nom
porte tous les paramètres de sa formule : une ligne d'une table se relance seule
(`run pigeons-10-9,random3-250-4260-s3`). `list` donne l'empreinte de chaque formule,
`dimacs` les écrit en fichiers pour n'importe quel autre solveur.

Une recherche s'arrête à `--steps` unités du compte de travail du solveur (2 milliards par
défaut). Ce qui est résolu dans la limite est donc le même sur toute machine ; seules les
millisecondes dépendent de l'endroit.

## Les familles

| Famille | Ce que c'est | Réponse garantie |
|---|---|---|
| `random3-<n>-4260` | 3-SAT aléatoire uniforme au seuil (4,26 clauses par variable) : petit et dur | aucune, moitié-moitié |
| `random3-<n>-2000` | le même loin sous le seuil : grand et facile, sans un conflit | aucune, un modèle en pratique |
| `pigeons-<p>-<t>` | `t + 1` pigeons dans `t` trous | pas de modèle |
| `latin-<k>-420` | carré latin d'ordre `k`, 42 % des cases à remplir : 1,2 million de clauses à l'ordre 30 | un modèle |
| `colouring-<n>-2300` | 3-coloration d'un graphe aléatoire, 2,3 arêtes par sommet | aucune, moitié-moitié |

## Ce que le banc contrôle

- Chaque modèle rendu est rejoué sur les clauses.
- Une réponse contraire à ce que la construction garantit, ou deux règles en désaccord sur
  une formule, terminent le programme en erreur.
- `tests/sat_families.rs` fige les empreintes de la suite `smoke` : changer un générateur
  sans le vouloir casse un essai, pas les tables publiées en silence. Le même fichier fait
  répondre chaque règle à cette suite et rejoue chaque réfutation pas à pas (`rup_refutes`).

Le banc ne rejoue pas les réfutations des suites `quick` et `full` : le journal de preuve
fausserait les temps.

## Ce qu'il mesure

Suite `full`, 40 formules, limite de 2 milliards de pas, une exécution, bac à sable à deux
cœurs partagés (Xeon 2,3 GHz), `rustc` 1.100.1, le 28/12/2026. Temps en millisecondes,
formules non résolues comprises (elles comptent pour ce qu'elles ont consommé).

| Famille | `activity` | `lookahead:16` | `turns:16` |
|---|---:|---:|---:|
| `pigeons-9-8` | 362 | **13** | 42 |
| `pigeons-10-9` | 3 383 | **60** | 149 |
| `pigeons-11-10` | non résolu | **230** | 496 |
| `pigeons-12-11` | non résolu | **1 031** | 2 087 |
| `latin-30` (2) | **601** | 0 sur 2 | 1 246 |
| `latin-35` (2) | 6 464 | 0 sur 2 | **4 266** |
| `random3-200000-2000` (2) | **690** | 0 sur 2 | 847 |
| `colouring-300` (6) | **389** | 660 | 432 |
| `colouring-400` (6) | **9 905** | 23 849 (5 sur 6) | 17 062 |
| `random3-200-4260` (6) | **171** | 348 | 327 |
| `random3-250-4260` (6) | 6 530 | **3 714** | 6 897 |
| `random3-300-4260` (6) | 1 sur 6 | **2 sur 6** | 1 sur 6 |
| **Résolues sur 40** | 33 | 29 | **35** |
| **Temps total** | 84,1 s | 101,5 s | **76,7 s** |
| **Pire rapport à la meilleure des deux règles seules** (en pas, formules résolues) | × 58 | × 62 | **× 10,6** |

Ce que ça dit :

- **Aucune règle seule n'est la bonne.** Sur les pigeons le lookahead va 56 fois plus vite
  que l'activité à 10 pigeons et l'activité ne conclut plus à 11. Sur les grandes formules
  c'est l'inverse : le lookahead ne conclut sur aucune. Sur la coloration l'activité va
  environ deux fois plus vite ; sur le 3-SAT au seuil les deux se valent à peu près.
- **Un seuil de taille ne suffit pas à choisir.** La coloration et les pigeons sont toutes
  deux petites et dures, et demandent chacune l'autre règle.

## `solve_by_turns` : les deux règles à tour de rôle

```rust
use this_inert_generator::cdcl_open::{solve_by_turns, Budget, Options};
let attempt = solve_by_turns(vars, &clauses, budget, Options::default())?;
```

Deux solveurs portent les clauses, un par règle. Ils cherchent à tour de rôle, autant de pas
chacun, le double à chaque manche, jusqu'à ce que l'un réponde. L'activité commence.

- **Le budget est un seul budget** pour les deux ; les compteurs rendus sont leur somme.
- **La réponse est celle du solveur qui l'a trouvée**, lemmes compris : une réfutation se
  rejoue comme celle de `solve`.
- **Le second solveur n'est chargé qu'à son premier tour**, et un tour trop court pour
  1 024 décisions du lookahead (`READINGS`) est sauté : une grande formule facile n'est
  jamais chargée deux fois, et ce que l'activité règle dans son premier tour
  (`FIRST_TURN`, 2²⁰ pas) l'est comme par `solve`, au pas près.
- `options.branching` donne la règle qui lit la formule (`Lookahead { width }` ou
  `Residual`) ; `Activity` y vaut `Lookahead { width: 16 }`.

**Ce que ça coûte, ce que ça garantit.** Quand le lookahead conclut, l'activité a eu les
mêmes tours et un de plus : au plus deux fois ses pas. D'où une borne, tant que le travail
d'une règle s'ajoute d'un tour au suivant : trois fois les pas de la meilleure règle quand
c'est le lookahead, deux fois quand c'est l'activité, plus un premier tour. Mesuré :

- sur 40 formules `random3-200-4260`, les 16 réfutations coûtent par tours 1,95 fois la
  meilleure règle en médiane, 2,36 fois au pire ;
- sur les 24 qui ont un modèle il n'y a pas de borne : trouver un modèle tient de la chance
  du parcours. Médiane 2,0, pire cas 21,5. Une règle seule fait pire sur les mêmes
  formules : jusqu'à 132 fois l'autre ;
- sur la suite `full` : plus de formules résolues que chaque règle (35, contre 33 et 29),
  en moins de temps au total, et jamais plus de 10,6 fois la meilleure règle.

C'est une assurance, pas un gain partout : là où les deux règles se valent, les tours
coûtent à peu près le double. Qui connaît sa formule garde `solve` avec la règle qu'il faut.

## Écarté après mesure : une seule base de clauses

La première version alternait les deux règles dans le même solveur, clauses apprises en
commun. Elle a été mesurée plus lente que chacune des deux règles seules :

| | `activity` | `lookahead:16` | alternance, une base |
|---|---:|---:|---:|
| `pigeons-9-8` | 361 ms | 13 ms | 1 210 ms |
| `pigeons-10-9` | 3 371 ms | 60 ms | non résolu en 2 milliards de pas |

Ce que l'activité apprend pèse sur chaque essai du lookahead (de 5 500 pas par conflit seul
à 17 000 puis 80 000 dans l'alternance), et ce que le lookahead apprend est oublié au rythme
de l'activité. Les deux solveurs de `solve_by_turns` ne partagent donc rien.

## `Solver::resume` : reprendre une recherche coupée

Un nouveau `solve` oublie la plus longue affectation sans conflit que la recherche a
atteinte, et que ses décisions visent. `resume` la garde. Sur huit carrés latins d'ordre 35 :

- coupée en tours sans `resume`, la recherche par activité prend 1,8 fois les pas de la
  recherche d'un seul tenant (moyenne géométrique ; pire sur six des huit) ;
- avec `resume`, elle en prend la moitié (3,6 milliards de pas contre 7,0 au total ; mieux
  sur sept des huit).

Deux réserves. Chaque appel repart de zéro décision : des morceaux d'une même longueur
peuvent ne jamais finir, il faut donner plus à chaque fois, comme le fait `solve_by_turns`.
Et le second chiffre dit que couper et reprendre bat ici la recherche d'un seul tenant : le
calendrier des redémarrages du moteur est sans doute à revoir sur cette famille. Ce n'est
pas étudié ici.

## Qualifié par quel essai

| Propriété | Essai |
|---|---|
| Des tours de toute longueur, du pas unique au tour jamais fini, répondent comme l'énumération de toutes les affectations ; chaque modèle est rejoué, chaque réfutation aussi ; le même appel rend la même réponse | `turns_of_any_length_answer_like_exhaustive_truth` |
| Sur 8 pigeons, les tours coûtent au plus trois fois le lookahead seul plus deux premiers tours, et moins de la moitié de l'activité seule ; l'activité commence ; la règle qui lit est celle de l'appelant | `turns_cost_a_small_multiple_of_the_better_rule` |
| Une grande formule facile reste à l'activité seule : même recherche que `solve`, second solveur jamais chargé | `a_large_easy_formula_is_left_to_activity_alone` |
| Chaque limite du budget tient pour les deux recherches ensemble ; un journal de preuve plein termine l'appel au lieu de le faire tourner | `turns_end_at_every_limit_and_at_a_full_proof_log` |
| `resume` garde ce que `solve` oublie, et sur un solveur neuf c'est `solve` | `a_search_taken_up_again_is_a_search_from_the_same_solver` |
| Un nom est une formule, la même partout ; les réponses garanties sont celles de chaque règle | `tests/sat_families.rs` |

Treize défauts ont été introduits un à un dans `solve_by_turns` et `resume` (budget non
partagé, limite prise pour une fin de tour, compteurs non sommés, ordre inversé, règle de
l'appelant ignorée, tour non doublé…). Les essais les trouvent tous les treize. Six
passaient d'abord inaperçus : les essais ont été renforcés pour eux.

## Non qualifié

- **Aucune instance industrielle** (vérification de matériel, planification réelle) : les
  cinq familles sont engendrées. `dimacs` permet de passer les mêmes formules à un autre
  solveur ; ce banc ne le fait pas.
- **Une exécution par formule**, dans un bac à sable partagé : les pas sont exacts, les
  millisecondes indicatives.
- **Les formules à modèle** : pas de borne pour les tours, seulement des mesures.
- **Les appelants n'en profitent pas encore.** `resolve_claims` et
  `solve_constraints` ont chacun leur règle : l'activité d'abord, puis l'autre
  règle une fois, avec ce qui reste du budget, sur les petites formules. Aucun
  des deux n'alterne. Les faire passer aux tours demande leurs propres
  mesures : ce n'est pas fait. (Une première version de cette page disait que
  `solve_constraints` décidait par activité seule : c'était faux.)
- **L'usage incrémental** : `solve_by_turns` prend une formule entière. Deux solveurs tenus
  à jour d'un appel au suivant (hypothèses, clauses ajoutées) ne sont pas écrits.

## Vérification

```text
cargo test -p this-inert-generator --lib cdcl_open
cargo test -p this-inert-generator --test sat_families
cargo run --release -p this-inert-generator --example sat_families -- run quick
```
