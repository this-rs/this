# Raisonner sur des affirmations : un outil optionnel du harnais

`this_inert_generator::resolve` prend ce qui est **connu**, ce qui est seulement
**supposé** et des **règles** entre les deux, et dit exactement ce qui tient
ensemble, ce qui en découle et ce qu'il faut abandonner quand ça ne tient pas.
Il repose sur le solveur du crate (`cdcl_open`) sans le modifier.

Rien n'est branché par défaut : un hôte choisit de l'exposer. Aucun outil
n'apparaît dans les hôtes existants et aucune permission n'est élargie.

```text
resolve_claims({
  "known":   ["door_locked", "!has_key"],
  "assumed": ["can_enter"],
  "rules":   [{"name": "needs key", "if": ["door_locked", "can_enter"], "then": ["has_key"]}],
  "why":     ["can_enter"]
})
→ CONFLICT, proved (RUP proof replayed by an independent checker): these cannot all hold together:
  - known "door_locked"
  - known "!has_key"
  - assumed "can_enter" (trust 1)
  - rule 1 ("needs key")
  None of these can be dropped.
  REPAIR, proved the cheapest (cost 1): give up assumed "can_enter" (trust 1). …
  CERTAIN (follows from what is known and the rules alone): !can_enter
  WHY can_enter: RULED OUT, certain (…), by: …
```

## Ce qu'il répond

| Réponse | Sens |
|---|---|
| `CONTRADICTION` | ce qui est connu et les règles fermes ne tiennent pas ensemble ; rien d'autre n'est dit |
| `CONFLICT` | les suppositions ne peuvent pas toutes être gardées : l'ensemble en cause, dont rien ne peut être retiré |
| `REPAIR` | quoi abandonner, du moins coûteux (somme des `trust`) au plus coûteux : ce sont les diagnostics du conflit |
| `CONSISTENT` | un scénario satisfait tout |
| `CERTAIN` | ce qui découle du connu et des règles fermes seuls |
| `EXPECTED` | ce qui découle en plus quand les suppositions tiennent |
| `AFTER THE REPAIR` | ce qui découle une fois la première réparation faite |
| `WHY x` | `FOLLOWS`, `RULED OUT` ou `OPEN` ; de quoi, sans rien de trop ; et pour chaque appui s'il est **nécessaire** (sans lui seul, la conclusion tombe) |

Une règle est ferme, sauf si elle porte son propre `trust` : elle devient alors
une chose qu'on peut abandonner, comme une supposition. `what_if` prend des
littéraux pour vrais le temps d'un appel.

## Trois façons de le brancher

| Voie | Quand | Ce que vous liez |
|---|---|---|
| **Outil libre** | un agent vérifie son propre raisonnement | `ResolveTool::new()` dans `Toolboxes::with` |
| **Outil lié à un hôte** | l'hôte détient les faits : un monde de jeu, une mémoire, un graphe | `ResolveTool::over(theorie)` ou `over_live(\|\| theorie())` |
| **API typée** | du code hôte, sans modèle ni harnais | `resolve::Theory`, sans la feature `harness` |

### Outil lié : le modèle n'ajoute jamais au certain

```rust
let outil = ResolveTool::over_live(move || monde.theorie())   // relu à chaque appel
    .named("npc_reason")                                       // deux outils liés : deux noms
    .with_limits(resolve::Limits::QUICK)                       // un tour de PNJ : peu de travail
    .with_note("Claims: night, gate_shut, guard_awake, player_seen, alarm.");
let outils = Toolboxes::new().with(Rc::new(outil));
```

Ce que l'appel donne comme `known` et ses règles sont tenus pour des
suppositions, et `CERTAIN` ne repose que sur l'hôte et sur ce que l'appel
suppose par `what_if`. Deux règles le garantissent, toutes deux ajoutées après
#615, qui ne les avait pas :

- **Un choix déclaré par l'appel a au moins deux valeurs distinctes.** Un choix
  à une seule valeur est une certitude déguisée ; l'outil libre l'accepte,
  l'outil lié le refuse.
- **Une réparation fait d'abord perdre le moins possible à l'hôte, puis à
  l'appel.** La parole de l'appel cède avant une supposition de l'hôte, quelle
  que soit sa confiance ; la réponse le dit (`REPAIR ORDER`) et le coût affiché
  reste la somme des confiances.

La réponse marque `[host]` ce qui vient de l'hôte. Un appel ne change rien : la
théorie de l'hôte est lue, les ajouts de l'appel durent un appel.

### API typée : le graphe que l'hôte a déjà

Un nœud est une affirmation, une arête est une règle, une justification à
plusieurs prémisses est un `if` à plusieurs littéraux. Quelle arête veut dire
quoi est le choix de l'hôte, fait une fois :

```rust
let mut t = Theory::new();
let (a, b) = (t.claim("cache_reusable")?, t.claim("codec_exact")?);
t.known(mesure)?;                 // observé, reproductible : connu
t.assume(a, 2)?;                  // affirmé : tenu jusqu'à conflit, confiance 2
t.implies(a, b)?;                 // A dépend de B
t.excludes(b, lossy)?;            // B réfute « lossy »
t.rule(Rule::when([m1, m2]).then([lossy]).named("évidence").trusted(8))?;  // soutien : peut céder
let reponse = t.resolve(&Query::default(), Limits::DEFAULT);
```

`examples/resolve_graph.rs` fait ce trajet sur un petit graphe. Cette voie n'a
pas les bornes d'une requête : une requête ajoute au plus 4 096 affirmations et
8 192 énoncés, un hôte en énonce jusqu'à un million.

### Sur un store obrain

`tests/resolve_claims_obrain.rs` (crate racine, feature `obrain`) lit un vrai
store embarqué et lie l'outil dessus avec `ResolveTool::over_live` : le store
est relu à chaque appel. L'adaptateur tient en une fonction, `theory_of`, et
ne prend au store que sa couche conceptuelle :

| Dans le store | Dans la théorie |
|---|---|
| `Event` ; `Evidence` avec `reproductible: true` | connu |
| `Evidence` non reproductible | supposé, confiance 50 |
| `Claim` | supposé, confiance 5 |
| arête `DEPEND_DE` de A vers B | règle ferme « si A alors B » |
| arête `REFUTE` de A vers B | règle ferme « jamais A et B ensemble » |
| arête `SOUTIENT` de A vers B | règle « si A alors B », confiance 2 : elle cède la première |
| `REPOND_A`, `PRODUIT`, `PORTE_SUR`, tout autre label | rien |

Le `statut` écrit sur un `Claim` n'est jamais une prémisse : c'est ce que la
réponse permet de vérifier. Les règles ne sont pas nommées, pour que la
réponse les montre telles qu'elles sont (`if A then B`).

L'essai passe par la boucle réelle avec un seul outil pour trois appels : avant
une observation, tout tient ; l'observation et son arête `REFUTE` écrites dans
le store, la même question reçoit « exclu, certain », avec l'observation et les
deux dépendances dont cela découle ; et quand le modèle affirme comme connue
l'affirmation réfutée, le certain ne bouge pas. Quatre défauts introduits dans
l'adaptateur (réfutation ignorée, dépendance inversée, observation seulement
supposée, store lu une seule fois) font tous échouer l'essai — le dernier
seulement depuis que les trois appels passent par le même outil.

Ce n'est pas une procédure d'obrain : `deny.toml` y refuse les dépendances git
et `this-inert-generator` n'est pas publié. L'adaptateur vit donc du côté qui a
déjà les deux, comme essai de référence, pas comme API.

## Ce qui est qualifié, et par quel essai

Tous les essais sont dans `crates/this-inert-generator` (`src/resolve/tests.rs`,
`tests/resolve_harness.rs`, `tests/guarded_repairs.rs`).

| Garantie | Essai |
|---|---|
| Statut, conflit et sa minimalité, réparations dans l'ordre de coût sans en manquer, certain / attendu / après réparation, verdict de chaque `why`, minimalité de ses appuis et « nécessaire » : identiques à l'énumération de toutes les affectations par un lecteur qui ne partage rien avec le module (1 500 théories aléatoires de toutes les formes) | `answers_match_every_assignment` |
| Un scénario est relu contre un énoncé comme le lecteur le lit : chaque énoncé de 600 théories, dans chaque affectation | `a_scenario_is_read_as_written` |
| À court de travail, la réponse dit moins et jamais faux (1 200 théories sous des limites tirées au hasard) | `starved_answers_stay_true` |
| « La moins chère » et « aucune autre réparation » recomptés par une seconde routine, confrontée à tous les sous-ensembles (3 000 tirages) | `the_counts_behind_a_repair_agree_with_every_subset` |
| Une réfutation par propagation seule est sa propre preuve ; sinon une preuve est écrite et rejouée, ou jugée par le vérificateur du Harnais | `a_refutation_by_propagation_is_its_own_proof` |
| Deux retraits au même prix peuvent avoir des effets différents. Vérification du retrait exact dans les deux ordres de déclaration | `dropping_an_unrelated_statement_has_the_same_price_but_leaves_the_conflict` |
| Un appel lié déclare un choix et une règle homonyme de celle de l’hôte. Vérification des retraits, des coûts par origine, des ex æquo et de la fin de liste sur 54 cas avec quatre plafonds | `guarded_choices_and_rules_report_the_exact_ranked_repairs` |
| Même requête, même réponse | `the_same_request_gets_the_same_answer` |
| Un appel lié n'ajoute jamais au certain, y compris par un choix à une valeur | `a_guarded_call_never_adds_to_what_is_certain`, `guarded_choices_do_not_create_certain_facts` |
| Sur 4 000 paires tirées, 2 263 appels lus dont 560 avec un choix propre. Les conclusions certaines restent celles de l’hôte avec les mêmes suppositions `what_if`, aux énoncés de l’appel près. Parmi les 1 248 réponses en conflit, 660 le sont déjà dans cette référence et 588 le deviennent avec les autres apports de l’appel | `a_bound_call_is_as_certain_as_its_host_alone` |
| La première réparation d’un appel lié correspond à l’un des retraits valides de rang optimal, perte de l’hôte puis perte de l’appel, sur 1 686 conflits tirés au hasard, dont 352 où la simple somme des confiances aurait choisi autrement ; le rang attendu est calculé par l'essai seul | `a_bound_repair_takes_from_the_call_before_the_host` |
| Un appel lié cède avant l'hôte : la perte de l'hôte est minimisée d'abord | `guarded_repairs_use_host_loss_before_call_loss`, `a_guarded_known_cannot_displace_a_host_assumption_first` |
| Une requête est bornée par ce qu'elle ajoute, pas par son hôte | `a_request_is_bounded_by_what_it_adds_not_by_its_host` |
| Une requête illisible dit quoi corriger (32 formes) | `a_request_that_cannot_be_read_says_what_to_change` |
| Aucune requête ne fait tomber l'outil : 20 000 requêtes abîmées une ou deux fois (valeur remplacée, champ retiré, renommé ou ajouté, élément répété), lues par l'outil libre et par-dessus un hôte, reçoivent une réponse ou une phrase à corriger | `no_request_makes_the_tool_fall_over` |
| Par la boucle réelle (`Harness::send`, modèle scripté) : l'outil est offert, déclaré en lecture, appelé, et le tour suivant lit la réponse | `the_model_calls_the_tool_and_reads_a_checked_answer` |
| Deux outils liés et `solve_constraints` dans un même `Toolboxes` | `two_bound_tools_and_the_solver_share_one_harness` |
| L'outil lié en direct relit son hôte à chaque appel et ne le modifie pas | `a_live_tool_reads_the_world_as_it_is_at_each_call` |
| Les arguments passent le validateur du harnais (`validate_args`) | `the_arguments_fit_the_schema_the_tool_states` |

Les essais eux-mêmes ont été éprouvés : 28 défauts introduits un à un dans le
module (le signe d'une règle, un compteur, la réduction d'un conflit, l'ordre des
réparations, le niveau d'une conséquence, « nécessaire », la garde d'un appel
lié…). 26 font échouer la suite. Les deux qui passent ne changent aucune
réponse : l'un retire une vérification qui ne sert que si la recherche se
trompe, l'autre ralentit sans fausser. Parmi les 26, deux avaient d'abord passé — les
règles d'un appel lié prises pour fermes, la relecture d'un compte oubliant son
maximum : chacun a reçu son essai, et échoue maintenant.

## Limites et comportement

- **Prouvé veut dire prouvé de ce qui a été énoncé.** Une règle fausse donne une
  conclusion prouvée et fausse. L'outil lié sépare ce que l'hôte énonce de ce
  que le modèle affirme ; il ne juge pas si l'hôte a raison.
- **Une réfutation porte sur les clauses écrites pour les énoncés.** Un scénario
  est relu contre l'énoncé lui-même ; un « ne tient pas » est prouvé des clauses.
  Que ces clauses disent bien l'énoncé n'est pas vérifié par un vérificateur :
  c'est établi par la confrontation exhaustive des essais, et par rien d'autre.
- La base de confiance : la relecture d'un énoncé tel qu'écrit, la propagation
  unitaire du côté de la vérification, le rejeu RUP existant (`rup_refutes`) ou
  le vérificateur du Harnais, et les deux recomptages des réparations.
- Le travail est compté, pas chronométré : même théorie, mêmes limites, même
  réponse sur toute machine. `Limits::DEFAULT` pour un appel qu'un agent attend,
  `Limits::QUICK` (cent fois moins) pour un appel fréquent. Quand la limite est
  atteinte, la réponse dit ce qui reste ouvert.
- `AFTER THE REPAIR` ne vaut que pour la **première** réparation listée. Quand
  plusieurs coûtent autant, c'est l'une d'elles.
- Vrai ou faux seulement : pas de degré de croyance, pas de probabilité. Le
  `trust` ordonne ce qu'on abandonne, il ne pondère pas une conclusion.
- `what_if` suppose en plus du connu. Supposer le contraire d'un fait connu est
  une contradiction, pas un contrefactuel.
- Le texte liste au plus 40 énoncés par ensemble ; le résultat structuré les a tous.

### Mesures

Release, machine partagée à deux cœurs, `resolve_scale` (essai ignoré), meilleure de
trois exécutions ; d'une exécution à l'autre les temps varient d'environ 30 % :

Ces mesures ont été prises sur `main` après #610. Avec le moteur précédent,
les deux diagnostics prenaient 6,4 ms et 0,70 s. Pour les 9 pigeons sous
`DEFAULT`, le temps de 0,69 s correspondait à une contradiction trouvée.
La relecture sur `03574ee9` donne `conflict.proved=false`, avec et sans
`harness`. Sur `7ff9812b`, ce cas reste ouvert.

Le banc affiche le vérificateur de la réfutation dans `refutation`.
La valeur `unverified` indique une contradiction sans certificat vérifié,
et `n/a` une réponse sans objet `conflict`.

| Cas | Temps |
|---|---|
| Chaîne de 1 000 implications, 1 001 conséquences | 2,5 ms |
| Graphe de 1 000 affirmations (prémisses, règles abandonnables, dix dénis), trois réparations | 8,2 ms |
| Graphe de 3 000 affirmations, même forme | 25 ms |
| Graphe d'hôte de 100 000 affirmations, 100 000 conséquences | 59 ms pour le construire, 0,80 s pour répondre |
| Diagnostic d'une chaîne de 100 étapes, cinq réparations | 2,5 ms |
| Conflit minimal de 2 002 énoncés (chaîne de 1 000 étapes) | 0,19 s |
| Question difficile (8 pigeons, 7 trous) | prouvée impossible en 0,30 s sous `DEFAULT` |
| Question plus difficile (9 pigeons, 8 trous) | laissée ouverte après 0,53 s sous `DEFAULT` (la limite de pas ; 1,6 s sans elle), après 6,0 ms sous `QUICK` |

La première version cherchait chaque conséquence une à une : 243 ms pour la
chaîne de 1 000, et la limite atteinte à 4 000 (10 ms maintenant). Les conséquences par propagation
sont maintenant lues d'un coup, et les autres cherchées en écartant d'abord tout
ce qui reste en doute.

## Non qualifié

- **Le mode lié est confronté sur de petits cas, pas sur tout.** Ce qu'il
  donne pour certain est comparé à l'hôte seul sur des paires tirées au hasard
  (`a_bound_call_is_as_certain_as_its_host_alone`). L'ordre de ses réparations
  est comparé à une lecture que l'essai fait lui-même, toutes affectations et
  tous abandons énumérés (`a_bound_repair_takes_from_the_call_before_the_host`),
  mais seulement pour des hôtes de 3 à 6 affirmations aux règles binaires et des
  appels sans règles ni choix. La comparaison aléatoire du rang ne couvre donc
  pas les appels qui apportent une règle ou un choix. #615 avait été fusionnée
  avec deux défauts dans ce mode ; lancés sur son code, ces deux essais les
  trouvent tous les deux.
- **Aucun hôte n'est branché** : ni Atelier, ni this-game, ni this-3d, ni Project
  Orchestrator. Ce document décrit la prise, pas son usage.
- **Pas de procédure dans obrain** : l'adaptateur de référence est un essai du
  crate racine (voir « Sur un store obrain »), sur un store de cinq
  affirmations. Rien n'est mesuré sur un store réel de grande taille, et les
  confiances (5, 50, 2) sont un choix de l'essai, pas une calibration.
- **wasm32 : compilé, pas exécuté.** Le job « Wasm-only crates » compile
  `this-inert-generator` pour `wasm32-unknown-unknown`, seul puis avec
  `harness`, et passe. Aucun essai du module ne tourne sur cette cible.
- **Aucun modèle réel** : la boucle est essayée avec un modèle scripté. Qu'un
  modèle donné écrive de bonnes requêtes n'est pas mesuré.
- **Le moteur n'est pas touché** : `cdcl_open` et `cdcl_mrv2` sont inchangés.

## Vérification

```sh
cargo test -p this-inert-generator --features harness
cargo test -p this-inert-generator                       # le module seul, sans le harnais
cargo test --release -p this-inert-generator resolve_scale -- --ignored --nocapture
cargo run -q -p this-inert-generator --example resolve_request -- \
    crates/this-inert-generator/examples/claims/plan.json
cargo run -q -p this-inert-generator --example resolve_graph
```
