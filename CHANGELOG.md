# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- **Plans compacts de ports virtuels** (`this-inert-generator`). `generate_compact` conserve le classement complet et développe les alternatives à la demande. `commit_compact_with` produit le même reçu que `commit_with`. Le harnais utilise ce format pour appliquer une action locale et `forecast` pour prévoir sans construire le plan. Les plans reçus restent vérifiés intégralement par `commit_with`.
- **Solveur CDCL ouvert** (`this-inert-generator`, module `cdcl_open`). **Additif** : le noyau MRV2 (`cdcl_mrv2`) garde ses bornes et son comportement, au bit près. À côté d'eux, pour du code hôte qui possède ses entrées : pas de plafond sur les variables, les clauses ni leur longueur — le `Budget` de l'appelant (conflits, décisions, propagations, pas) est la seule borne sur le travail, et une limite atteinte rend `Unknown` en laissant le solveur utilisable. Incrémental : `Solver::add_clause` entre deux recherches, `solve(hypothèses, budget)`, et une réfutation nomme le sous-ensemble d'hypothèses qui ne tient pas (`Witness::Refuted { core, .. }`). Recherche faite pour la taille : tas d'activité, phases gardées, redémarrages de Luby, minimisation des clauses apprises, base apprise réduite par LBD. Cardinalité : `add_at_most`, `add_at_least`, `add_exactly`, `add_between` (un compteur à deux sens pour un intervalle). Déterministe, sans horloge ; `Options::seed` diversifie l'ordre et les phases. Les témoins restent des propositions : `model_satisfies` rejoue un modèle, `rup_refutes` rejoue une réfutation (journal RUP à additions seules, `Options::proof_literals`) par propagation unitaire sans rien partager avec la recherche ; pour 96 variables au plus, `constraint_proof::verify_witness` accepte ces mêmes témoins (essai sous la feature `harness`). Mesuré en release sur une machine partagée à deux cœurs (`scale_probe`, essai ignoré) : 100 000 variables et 300 000 clauses de 3-SAT aléatoire en 0,4 s, un million de variables en 7,6 s ; pigeons 10 → 9 réfuté en 7 s là où le noyau borné s'arrête à sa limite de pas ; sur pigeons 9 → 8 le noyau borné reste meilleur (10 836 conflits contre 47 634), les redémarrages coûtant cher sur cette famille.
- **Décisions lues dans la formule pour le solveur ouvert** (`this-inert-generator`, `cdcl_open::Branching`). `Options::branching` choisit la règle de décision ; `Activity` (le défaut, inchangé) reste celle des grandes entrées. `Residual` : la variable qui pèse le plus sur les clauses données encore ouvertes, une clause réduite à deux littéraux comptant cinq fois. `Lookahead { width }` : les `width` meilleures variables de `Residual` sont essayées dans les deux sens par propagation unitaire, et l'on décide celle dont les deux essais valent le plus — un essai vaut le poids résiduel de chaque variable qu'il force, plus, pour chaque clause qu'il réduit à deux littéraux, le produit des poids des opposés de ces deux littéraux. Un essai qui échoue est gardé comme décision : son conflit est compté, appris et journalisé comme les autres — une ligne de preuve par conflit, aucun ne se cache hors du `Budget` ; `Metrics::tries` compte les essais. Le compte des conflits suit celui du noyau : le conflit qui clôt une réfutation compte. Mesuré par la route du banc SAT historique du labo, réfutations vérifiées par drat-trim, avec les limites de ses moteurs (`examples/sat_bench_engine`) : sur son manifeste figé (17 formules × 128, 512, 2 048 et 8 192 conflits), `Activity` 57/68, `Residual` 61/68, `Lookahead { width: 16 }` 68/68 — moteur commun du banc 58/68, sa candidate 61/68. Les règles ont été choisies sur des formules neuves, jamais sur le manifeste. En 128 conflits : 3-SAT aléatoire (générateur du banc, 92 variables, graines disjointes, trois jeux de 200) `Lookahead` 571/600, candidate du banc 346, moteur commun 177 — dont 183/200 sur le jeu tenu à l'écart des choix, soit environ 95 % par formule : 68/68 tient pour ce manifeste, pas pour tout tirage ; parité (générateur du banc, 120 formules neuves) 120/120, comme `Residual`, là où une première pesée réglée sur le seul 3-SAT tombait à 105 ; six autres familles (pigeons, coloriage, principe d'ordre, 3-XOR, 3-SAT facile et surcontraint ; 68 formules × 4 plafonds) `Lookahead` 268/272, `Residual` 263, `Activity` 252, noyau 249. Coût : une décision de `Residual` lit chaque clause donnée, une décision de `Lookahead` fait jusqu'à `2 × width` propagations — 271 000 pas par formule du manifeste à 128 conflits contre 285 000 pour la candidate du banc ; sur 60 formules de 150 variables, médiane de 551 conflits contre 2 022 pour `Activity`, pour 2,7 millions de pas contre 1,5.
- **La route du labo derrière la frontière de preuve du Harnais** (`this-inert-generator`, module `route`, feature `harness`). Jusqu'ici le Harnais n'avait que le noyau borné comme producteur (`cdcl_mrv2_harness::solve_verified`, inchangé) ; les deux spécialistes de la route du labo n'existaient qu'en Python. `route::Route` est un `Producer` pour `check_trial` et `CnfTrialTool` qui enchaîne, dans l'ordre du labo : appariement (les clauses sont un placement : un couplage donne un modèle, sinon une violation de Hall), parité (les contraintes ou-exclusif écrites dans les clauses, sommées par élimination jusqu'à `0 = 1`), puis recherche par `cdcl_open` en `Lookahead { width: 16 }`. Chaque étage ne fait que proposer ; celui dont le témoin ne passe pas le vérificateur s'abstient et le suivant est essayé. `route::solve_verified` rend le verdict du vérificateur, l'étage qui a conclu (`Rule`) et le travail de la recherche. Le producteur refuse, avant tout travail, ce que le Harnais refuserait (plus de 96 variables, budget nul ou hors borne) : `cdcl_open` n'a pas de plafond à lui. Mesuré sur le manifeste figé du banc SAT du labo, verdicts rendus par le vérificateur du Harnais seul (`examples/sat_bench_route`) : 68/68 (appariement 8, parité 8, recherche 52), contre 50/68 pour le noyau borné seul et 62/68 pour la recherche en lookahead seule ; sur les six autres familles 271/272, contre 249 pour le noyau.
- **Deux certificats de plus à la frontière de preuve** (`this-harness`, `constraint_proof::Witness`). **La base de confiance grandit** : le vérificateur accepte deux formes de réfutation en plus du RUP, portées des vérifieurs Python de la route du labo. `ParityV1` : des groupes de clauses d'entrée, par indice, dont chacun énonce exactement une contrainte ou-exclusif sur ses variables (au plus 8, toutes les affectations énumérées, sur le même carburant borné que le RUP) et dont la somme est `0 = 1`. `HallV1` : des clauses d'entrée sans variable commune (les objets) dont les littéraux se répartissent en moins de groupes (les places) qu'il n'y a d'objets, deux littéraux d'un groupe venant de deux objets étant interdits ensemble par une clause d'entrée. Rien n'est cru du producteur : indices, littéraux, exclusions et décompte sont relus sur l'entrée. Essais : chaque certificat accepté est confronté à toutes les affectations de sa formule, sur des milliers d'encodages et de certificats abîmés au hasard (exclusion manquante ou retournée, objet répété, place fusionnée, clause retirée d'un ou-exclusif) — aucun accepté à tort. L'outil `check_inert_cnf` nomme ce qu'il a vérifié (`UNSAT: Hall violation independently checked`) ; le texte des preuves RUP et des modèles ne change pas. `Witness` gagne deux variantes : un `match` exhaustif en aval doit les traiter.
- **`solve_constraints` : un outil de contraintes pour le modèle** (`this-inert-generator`, module `constraints`, feature `harness`). Le modèle énonce des faits (vrai ou faux), des choix (une valeur parmi une liste) et des contraintes nommées — `any`, `all`, `if` avec `then` ou `then_any`, `at_most`, `at_least`, `exactly`, `all_different`, `odd`, `even` — et peut demander plusieurs solutions, la meilleure (`minimize`, `maximize`) ou une autre (`seed`). Rien n'est rapporté sur la parole de la recherche : une solution n'est rendue qu'une fois vérifiée sur chaque contrainte telle qu'écrite, pas sur les clauses qui la compilent ; « impossible », « pas d'autre solution » et « rien de mieux » ne sont dits prouvés qu'avec une réfutation des clauses en cause qu'un vérificateur rejoue — celui du Harnais quand elles tiennent dans ses bornes (violation de Hall, argument de parité, preuve RUP), le rejeu RUP indépendant au-delà. Avant toute recherche, les spécialistes de la route : des choix tous différents avec trop peu de valeurs, ou des parités qui se contredisent, sont prouvés d'emblée. L'ensemble en conflit est réduit jusqu'à ce qu'on n'en puisse plus rien retirer, sauf si le budget manque, et la réponse le dit. La recherche commence par la règle d'activité, qui suit la graine (des solutions variées), et passe à l'anticipation quand un premier lot de 2 000 conflits ne suffit pas. Chaque appel a un budget (100 000 conflits, 300 millions de pas, rejeu des preuves compris : jusqu'à 3,5 s en release sur une machine à deux cœurs) et dit ce qui reste ouvert. Essais : 1 500 problèmes aléatoires de toutes les formes, confrontés à toutes leurs affectations par un lecteur qui ne partage rien avec le module — chaque solution est juste, chaque impossibilité prouvée (795), chaque énumération complète et chaque optimum exact ; un sudoku 4 × 4 à réponse unique prouvée, un anneau de douze lampes dont la plus petite contradiction (huit lampes) est trouvée, dix gardes pour neuf postes prouvés par une violation de Hall. `ConstraintTool` est l'outil (`Toolbox`) ; `run` et `spec` servent un hôte qui distribue ses appels lui-même.
- **`solve_constraints` parle de cartes, de nombres et de zones** (`this-inert-generator`, `constraints`). **Additif** : une requête d'avant garde son sens. Un niveau de 26 × 14 avec sa clé avant la porte et son trésor derrière tient en une vingtaine de lignes et se résout en 30 ms ; une grotte d'un seul tenant de 100 × 80 en 0,5 s.
  - `sets`, `maps` (grilles, ou lieux et liens) et `for` / `where` / `each` écrivent une règle une fois pour tous ses cas ; un ensemble peut être une table (`[["scie", 4], ["perceuse", 6]]`).
  - `numbers` : des entiers bornés, comparés (`"hp>=30"`) et additionnés avec des poids dans `of`, `minimize` et `maximize` (`"-20*sword"`).
  - `connected` (d'un seul tenant), `apart` (des blocs qui ne se recouvrent pas : salles d'un plan, tâches d'une machine), `allowed` (les rangées de valeurs permises), et `if` devant un compte.
  - `differ` (des solutions vraiment différentes), `draw` (la carte dessinée dans la réponse), `show` (les noms à écrire).
  - Une somme ou une carte n'est pas écrite en clauses : chaque clause que la recherche en a tirée est contrôlée contre elle par un code à part, puis rejouée avec la preuve (`derived-replay`).
  - Limites relevées : 65 536 faits et contraintes, 4 096 choix de 4 096 valeurs. Dans les textes, les nombreux cas d'une même règle sont nommés ensemble.
  - Essais : des mondes aléatoires (12 000 à la main, 2 000 dans la suite) confrontés à toutes leurs affectations par un lecteur qui ne partage que le JSON ; des niveaux à porte verrouillée parcourus comme un joueur. Requêtes à lancer dans `examples/requests` : `cargo run --release -p this-inert-generator --features harness --example solve_request -- crates/this-inert-generator/examples/requests/key_and_door.json`.
- **`cdcl_open` et `reach` : sommes, entiers et connexité pendant la recherche** (`this-inert-generator`). **Additif** : `Solver::add_linear` (sommes pondérées de littéraux et de `Number`), `Solver::tighten`, `Solver::solve_with` avec des règles (`Rule`) qui donnent leurs clauses au fil de la recherche, `Solver::axioms` pour les contrôler, et `reach::Reach`, « tout ce qui est utilisé est d'un seul tenant », qui propose aussi où creuser.
- **Les formules se dessinent dans les réponses** (`this-ui`). `views::markdown` lit `$…$`, `\(…\)`, `$$…$$`, `\[…\]` et une clôture `math`, et les convertit en MathML avec `math-core` : le navigateur les dessine, un lecteur d'écran les lit, sans script, police ni réseau. Un prix (`5$/mois`) ou une variable de shell reste un dollar. Une formule que le convertisseur ne comprend pas reste affichée telle qu'elle est écrite. `views::math::{normalize, is_formula, is_math_fence}` sont publics, pour qu'un hôte qui lit un message à voix haute trouve les mêmes formules. **Changement de comportement** : ces formes s'affichaient comme du texte. Voir `crates/this-ui/MARKDOWN.md`.
- **iOS : le son de la reconnaissance, pour l'hôte** (`this-device-tauri`). `listen::speech_stream_start_avec_audio` ouvre le même flux que `speech_stream_start` et remet aussi à l'hôte le son que le reconnaisseur entend, en tranches `SpeechAudio` (PCM 16 bits, une voie, positions sans trou d'une tâche de reconnaissance à l'autre). Même captation : aucun second micro, aucun fichier. Sans écouteur, rien n'est copié et `speech_stream_start` ne change pas. Voir `crates/this-device-tauri/MICROPHONE-STREAM.md`.
- **Annuaire des services du compte** (`this-account`, `this-account-server`, `this-account-client`). `GET /v1/me/services` (authentifié) rend les adresses des services auxquels l'utilisateur a droit, depuis la nouvelle section `services` de la configuration du serveur (réglée par l'opérateur, vide par défaut, `https` sauf boucle locale, sans identifiants ni paramètres). Client : `ClientCompte::services` (adresses revalidées) et commande Tauri `compte_services`. Nouveau droit `llm.utiliser`. `POST /v1/me/service-token` accepte désormais les audiences `llm` et `forge`, **seulement** avec `llm.utiliser` ou `forge.build`. **Changement d'API** : `Parametres`, `Service` et `ConfigServeur` gagnent un champ public (`annuaire`, `services`). Voir `docs/service-de-comptes-admin.md`.
- **Aperçu de huit horaires et engagement plus rapide** (`this-inert-generator`). `preview_eight` conserve le nombre exact d’alternatives et les huit premières en mémoire, avec le même classement et le même budget. `CompactPlan::write_json` et `commit_compact_with` réutilisent les fragments JSON des grands plans. Le format, les reçus et la validation des plans importés restent inchangés.
- **L'ordre des réparations du mode lié a son oracle** (`a_bound_repair_takes_from_the_call_before_the_host`). Sur 3 000 petits hôtes et appels, l'essai énumère lui-même toutes les affectations et tous les ensembles d'énoncés abandonnés, en tire le rang attendu (la perte de l'hôte d'abord, puis celle de l'appel) et le compare à la première réparation rendue : 1 686 conflits, dont 352 où la simple somme des confiances aurait choisi autrement. Lancé sur le code de #615, il échoue : c'est le second défaut que #622 a corrigé. Limite : hôtes de 3 à 6 affirmations aux règles binaires, appels sans règles ni choix.
- **Le mode lié de `resolve_claims` confronté à son hôte seul** (`a_bound_call_is_as_certain_as_its_host_alone`). Sur 4 000 hôtes et appels tirés au hasard, ce qu'un appel lié donne pour certain est exactement ce qui l'est pour l'hôte seul, à ce que l'appel énonce lui-même près. Lancé sur le code de #615, l'essai échoue au premier choix à une valeur déclaré par un appel : c'est le défaut que #622 a corrigé. L'ordre des réparations (« la perte de l'hôte d'abord ») n'a toujours pas d'oracle indépendant. Au passage, la remarque clippy de l'exemple `verify_lrat` est corrigée (`as_chunks`).
- **`resolve_claims` lié à un store obrain** (essai `tests/resolve_claims_obrain.rs`, feature `obrain`, lancé par le job « Obrain Backend »). Un adaptateur de référence lit la couche conceptuelle d'un vrai store embarqué — `Claim`, `Evidence`, `Event`, arêtes `DEPEND_DE`, `REFUTE`, `SOUTIENT` — et lie l'outil dessus : le store est relu à chaque appel, par la boucle réelle du harnais, et ce que le modèle affirme ne déplace pas ce que le store a observé. Quatre défauts introduits dans l'adaptateur font échouer l'essai. Ce n'est pas une procédure d'obrain (son `deny.toml` refuse les dépendances git et `this-inert-generator` n'est pas publié) ni une API : les confiances sont un choix de l'essai. Au passage, l'erreur sur un nom de règle trop long dit sa limite (80 caractères) au lieu de « a short text ». Et un essai de plus sur l'outil lui-même : 20 000 requêtes abîmées (valeur remplacée, champ retiré, renommé ou ajouté, élément répété) reçoivent toutes une réponse ou une phrase à corriger, jamais une chute — un `unwrap` planté dans la lecture est trouvé au premier tirage.
- **`resolve_claims` : raisonner sur des affirmations, et le prouver** (`this-inert-generator`, module `resolve`, outil sous la feature `harness`). **Additif** : `cdcl_open`, `cdcl_mrv2` et `solve_constraints` ne changent pas. `solve_constraints` cherche une solution à un problème posé ; ici la question est l'inverse : étant donné ce qui est **connu**, ce qui est seulement **supposé** (chaque supposition avec sa confiance) et des **règles** entre les deux — `if` avec `then` ou `then_any`, `never`, `any`, `at_most`, `at_least`, `exactly`, fermes ou elles-mêmes abandonnables —, est-ce que ça tient ensemble, qu'est-ce qui en découle, pourquoi, et quoi abandonner. La réponse : `CONTRADICTION` (le connu ne tient pas seul), ou `CONFLICT` avec l'ensemble en cause dont rien ne peut être retiré et les `REPAIR` du moins coûteux au plus coûteux (les diagnostics du conflit), ou `CONSISTENT` ; puis ce qui est `CERTAIN` (du connu seul), `EXPECTED` (une fois les suppositions tenues) ou `AFTER THE REPAIR` ; et pour chaque littéral de `why`, s'il découle, est exclu ou reste ouvert, de quoi, et pour chaque appui s'il est nécessaire (sans lui seul, la conclusion tombe). Rien sur la parole de la recherche : un scénario est relu contre chaque énoncé tel qu'écrit ; « ne tient pas » et « découle » ne sont dits prouvés qu'avec une réfutation rejouée (propagation unitaire seule quand elle suffit, sinon preuve RUP rejouée, ou le vérificateur du Harnais dans ses bornes) ; « la moins chère » et « aucune autre réparation » sont recomptés par une seconde routine. **Prouvé veut dire prouvé de ce qui a été énoncé** : une règle fausse donne une conclusion prouvée et fausse. Trois branchements : `ResolveTool::new()` (l'appel énonce tout) ; `ResolveTool::over(théorie)` ou `over_live(|| …)` (lié à un hôte : ce que le modèle affirme comme connu n'est qu'une supposition, cède avant tout ce que l'hôte a énoncé et n'ajoute jamais au certain) ; `resolve::Theory` en Rust, **sans la feature `harness`**, pour un hôte qui a déjà son graphe (`implies`, `excludes`, une règle à plusieurs prémisses). Travail compté et non chronométré (`Limits::DEFAULT`, `Limits::QUICK` cent fois moindre) ; la limite atteinte, la réponse dit ce qui reste ouvert. Mesuré en release sur une machine partagée à deux cœurs : graphe de 1 000 affirmations avec trois réparations en 8,2 ms, de 3 000 en 25 ms, graphe d'hôte de 100 000 en 0,80 s (meilleure de trois exécutions, qui varient d'environ 30 %, sur le moteur d'après #610) ; une première version cherchait chaque conséquence une à une (243 ms pour une chaîne de 1 000, limite atteinte à 4 000) — la propagation les donne maintenant d'un coup (2,5 ms et 10 ms). Essais : 1 500 théories aléatoires confrontées à toutes leurs affectations par un lecteur qui ne partage rien avec le module (statut, minimalité, ordre et complétude des réparations, conséquences, appuis, « nécessaire ») ; 1 200 autres sous des limites tirées au hasard, où la réponse dit moins et jamais faux ; la boucle réelle (`Harness::send`, modèle scripté) avec deux outils liés et `solve_constraints` côte à côte ; et la suite elle-même éprouvée par 28 défauts introduits un à un dans le module, dont 26 la font échouer et deux ne changent aucune réponse. Non fait : aucun hôte n'est branché (Atelier, this-game, this-3d, Project Orchestrator) ; pour obrain, seul l'adaptateur de référence ci-dessus existe ; sur wasm32 le crate est compilé par la CI (job « Wasm-only crates »), aucun essai n'y tourne. Corrigé par #622 après une relecture : en mode lié, un choix déclaré par l'appel a au moins deux valeurs distinctes et une réparation fait d'abord perdre le moins possible à l'hôte — la version de #615 laissait un choix à une valeur sortir en `CERTAIN` et une supposition de l'hôte céder avant la parole de l'appel ; un littéral ou une réponse d'une autre théorie est refusé ; les 9 pigeons de l'ancien moteur étaient une contradiction trouvée, non prouvée. Voir `docs/harnais-raisonnement-verifie.md`.

### Changed
- **`solve_constraints` optimise, et prouve ce qu'une recherche ne peut pas compter** (`this-inert-generator`). **Changement de comportement** : à graine égale, les solutions ne sont plus les mêmes ; le budget d'un appel double en pas (600 millions, jusqu'à 5 s sur une machine à deux cœurs, 3,4 s au pire sur la suite) et en propagations.
  - Des contraintes qu'il suffit d'additionner sont réfutées ou bornées sur la requête elle-même, par des multiples entiers vérifiés en arithmétique exacte (`linear-sum`) : 40 objets pour 39 places réparties en trois tailles, « au moins 20 000 » contre « au plus 19 999 » parmi 60 000 faits (0,16 s, sans réponse avant).
  - L'optimisation part de cette borne, puis améliore la meilleure solution par morceaux. Une affectation 12 × 12 est prouvée optimale en 42 ms, huit tours sur une grille 14 × 10 en 33 ms. Quand l'optimum reste ouvert, la réponse dit ce qui est exclu : `nothing below 434 exists` (`best.no_better_than`).
  - `examples/constraint_suite.rs`, 134 requêtes : 1 laissée ouverte (6 avant), 16 optimums prouvés (12 avant).
- **`cdcl_open` : un moteur plus rapide sur la vraie charge** (`this-inert-generator`). Clauses contiguës, clauses à deux littéraux à part, tri des clauses apprises par usage, phases cibles, comptes écrits par moitiés. Rejoué sur les générateurs de circuits et de donjons de this-game (192 circuits, 100 donjons) : 61 s deviennent 33 s sans toucher aux générateurs, 15 s avec `solve_with` et `Reach`. **À graine égale, un autre modèle est rendu.** Sur du 3-SAT aléatoire ou des parités pures, rien à gagner : à quelques pour cent près, parfois moins bien (4-coloriages, parités).
- **`solve_constraints` prouve plus à budget égal** (`this-inert-generator`). Mesuré sur les 134 requêtes de `examples/constraint_suite.rs` (3-SAT au seuil, couvertures à minimiser, 3-coloriages, parités) : les requêtes laissées ouvertes passent de 28 à 6, les optimums prouvés de 9 à 12 ; le coût des couvertures trouvées ne bouge pas.
  - `cdcl_open` : un solveur sous hypothèses ne se perd plus dedans. Un redémarrage les garde en place, et leurs niveaux ne comptent plus dans la distance de blocs d'une clause apprise, qui faisait jeter les bonnes. Sans hypothèse, la recherche est inchangée.
  - Les parités sur des faits qui se contredisent sont cherchées par élimination sur la requête elle-même, à toute taille ; le Harnais vérifie ce qui tient dans ses bornes, une somme séparée le reste (`parity-sum`).
  - `route::matching` lit aussi un placement qui dit « un objet a au plus une place », l'écriture habituelle : 9 objets pour 8 places donnaient `Unknown`.
  - La preuve d'une impossibilité est faite avant de réduire l'ensemble en conflit, qui mangeait parfois le budget de la preuve.
  - Le rejeu d'une preuve est pris sur le budget de l'appel (`cdcl_open::rup_replay`).
- **Un fil long est compacté au lieu d'être refusé par le client** (`this-harness`, feature `providers`). **Changement de comportement.** Quand le client connaît la fenêtre du modèle (réglée, ou annoncée par `/models`), il refuse AVANT l'envoi toute demande qu'il compte au-dessus — à 3 caractères par jeton, sur le JSON rendu. Le harnais tient son budget à 4 caractères par jeton, sur le texte : mesuré le 24/12/2026 avec une fenêtre de 200 000 et un budget aux 4/5, le client refusait le fil à 76 % du budget (sorties d'outils pleines de retours à la ligne) et à 91 % au mieux. Le budget n'était donc jamais atteint, le compacteur jamais appelé, et le tour finissait sur « la requête demande N tokens… ». `ProviderTransport` donne maintenant à ce refus son compte (`Failure::context_overflow`), comme à un refus mesuré : le harnais règle son budget dessus, compacte, renvoie, et garde le rapport pour la session — un seul refus, qui n'a rien envoyé. La route validée par le moteur (`requires_provider_context_validation`) ne change pas : `ProviderError::Context` y dit que la fenêtre servie ne suffit pas à ce chemin, et raccourcir le fil n'y ferait rien. Un hôte qui construit ses pannes lui-même (un pont vers une page) doit faire la même chose de son côté.
- **La garde juge sans effacer** (`this-agent`, `this-harness`). **Changement de comportement.** Un souvenir non prouvé (`Claim::Memory`) ne relance plus le modèle : le run se termine normalement et le constat sort par `Run::take_constat`, puis `Event::Unverified { phrase, reason }` (variante additive, lue `Event::Unknown` par une version antérieure). Une action annoncée et non prouvée relance toujours, une fois par run, mais le rappel demande un court **ajout** sans réécrire ni redire la réponse : un hôte qui remplace la réponse sur `HintKind::Claim` doit désormais l'afficher **à la suite**. Les messages de la garde ne nomment plus `recall`. La mémoire conversationnelle reçoit la réponse contestée suivie de l'ajout. `Run` gagne le champ public `constat` (jamais sérialisé) : un hôte qui construirait `Run` par littéral doit l'ajouter.
- **Un objectif qui conclut à son dernier tour permis est fini** (`this-agent`). **Changement de comportement.** `Run::decide_default` comparait `tours >= max_tours` AVANT de regarder si le tour concluait : un modèle qui répondait à son dernier tour permis finissait en `Stop::Budget`, dont la phrase est « j'ai atteint ma limite de tours ou de temps sans conclure — dis-moi de continuer », sous une réponse entière. La borne interdit maintenant un tour DE PLUS, pas celui qui vient de s'achever : au dernier tour permis, une conclusion rend `Stop::Done`, et un arrêt qui a sa cause la dit (`Refused`, `Failed`) au lieu d'être couvert par `Budget`. Ce qui demanderait un tour de plus s'arrête toujours en `Budget` : des outils dont il faudrait lire le résultat, une relance, un rappel — qui ne partent pas : le run arrêté ne les porte pas et ne les compte pas (`relances_refus`, `relances_muet`, `rappels_recit`). Un tour au-delà de la borne ne conclut jamais. Le budget de TEMPS ne change pas : un tour qui s'achève après l'échéance reste `Budget`, comme l'affirme `le_temps_des_tours_compte_dans_le_budget`. Un hôte qui lit `Stop::Budget` comme « a utilisé tous ses tours » doit lire `Run::tours` à la place.
- **`EventJson` (`this-harness`, #314), additif** : enveloppe distincte de serde pour lire un événement depuis son texte JSON et relayer **exactement** un type inconnu (`EventJson::parse`, `to_json`, `known`, `unknown_type`, `to_wire`). Internes privés. Ce que `serde_json::Value` refuse est refusé nommément ; un `type` dupliqué ou non textuel est refusé ; une séquence n'est pas un événement. `UnknownEvent` et `EventWire` sont **inchangés** (la vue `Value` reste avec perte : elle arrondit au-delà de `u64`/`i64`). Aucune feature `serde_json` activée.
- **Repli de modèle après un refus de quota** (`this-harness`, avance C2 de #288). **Changement d'API publique** : `Failure` gagne le champ public `quota: Option<QuotaRefusal>` (`#[serde(default)]`) et n'est **pas** `#[non_exhaustive]` ; un hôte externe qui construit un littéral `Failure { … }` doit l'ajouter (aucun littéral dans le dépôt). **Changement de comportement** : `transient` (la décision de rejouer) ne rejoue plus un échec portant un quota qualifié (`quota.is_some()`). Avant cette PR la qualification n'existait pas : le 429 d'un quota épuisé était rejoué comme un 429 passager (3 rejeux avec attente) sur un modèle dont le quota est épuisé ; un 429 NON qualifié l'est toujours. Nouveau, tout additif (`RouteWhy` est `#[non_exhaustive]`) : `Failure::quota_exhausted`, `QuotaScope` (`Model`/`Account`), `TurnRouter::after_limit`, `QuotaFallback`, `RouteWhy::QuotaFallback` (code `quota_fallback`), `AFTER_QUOTA_LIMIT`, `TurnRouter::settle_served`, `MAX_QUOTA_FALLBACKS` ; `Event::Routed` dit le repli par `why: quota_fallback` (`changed` y dit « autre paire que celle qui a refusé », pas un changement d'état du routeur).
- **Moyenne du postérieur sans débordement** (`this-harness`, routage). `ArmStats::mean` et `utility_of` passent par `posterior_mean`, qui calcule `1 / (1 + β/α)` (ou `r / (1 + r)`) au lieu de `α / (α + β)` : même valeur mathématique, mais l'arrondi peut différer d'un ulp, donc un routage ordinaire peut départager autrement deux paires à égalité d'un ulp.
- **Sécurité : un secret ne part plus en clair vers une autre machine** (`this-llm-providers`). **Changement de comportement.** Avec un credential (`Env`, `Vault`, `Session`), `http` n'est permis que vers une IP loopback **littérale** (`127.0.0.0/8`, `[::1]`, IPv4-mappé) ; `localhost` en **nom** est refusé (résolu, donc non garanti), ainsi que tout faux préfixe (`localhost.exemple.test`, `127.0.0.1.evil.com`), `0.0.0.0`, les formes abrégées, un port ou un hôte mal formés. La règle vaut pour **tous les presets**, locaux compris. Depuis une page **wasm**, `http` + credential est toujours refusé (ni proxy ni redirection contrôlables). Côté client, `http` + secret coupe le **proxy d'environnement** et **ne suit aucune redirection** (test réel sur trois écouteurs loopback). Restent permis : `https` partout, et un preset local en `http` **sans credential** (les presets par défaut `http://localhost:…` sans clé restent valides). Une configuration dont la seule faute est ce transport reste **visible** à l'ouverture (`Hub::open`, `JsonFileStore::load`), pour être corrigée dans l'interface, mais `Hub::client` la refuse **avant** de résoudre le secret et `Hub::upsert` la refuse ; toute autre faute arrête l'ouverture. **À faire côté interface** : un preset configuré en `localhost` avec une clé doit passer à `127.0.0.1` ou `[::1]`, et le message doit le dire.
- **Profil d'exécution : le défaut ne promet plus rien** (`this-harness`, suite de #309). **Changement de comportement** : `Transport::profil_runtime` par défaut rend `ProfilRuntime::minimal()` (aucun délai, aucune annulation, isolation `Aucune`, aucune supervision) au lieu de `ProfilRuntime::natif()`. Un hôte natif qui s'appuyait sur le défaut doit maintenant le DÉCLARER (`natif()`). Les types `ProfilRuntime`, `Besoin`, `Refus`, `Isolation` sont réexportés à la racine du crate (la méthode publique les renvoyait sans pouvoir les nommer). Aucun consommateur du dépôt n'appelle `profil_runtime` hors du crate.
- **Limite de taille des noms de ports** (`this-inert-generator`). Un nom de port de plus de 64 octets UTF-8 entraîne désormais `InvalidSpec`, même pour un port inutilisé. Raccourcir les clés de `capacities` et les références correspondantes de `Job::port` avant la génération.
- **Mode Auto du harnais : corrections de la revue du premier lot** (`this-harness`). **Pas additif** : le premier lot (#249) n'a pas de version publiée, mais un consommateur compilé contre lui casse. Changements d'API, tous :
  - `Event` est désormais `#[non_exhaustive]`, et `Event::Routed` gagne le champ `advisory`. Un `match` sur `Event` doit garder un bras `_` (l'Atelier a cassé sur `Event::Routed` en match exhaustif : la cause est corrigée une fois pour toutes, chaque nouveau genre d'événement sera un ajout). Aucun consommateur du workspace ne fait de match exhaustif sur `Event` (vérifié : seul `Event::name`, dans le crate). Les variantes de `Event` restent constructibles et destructurables.
  - `RouteWhy` et `RejectReason` sont `#[non_exhaustive]` et gagnent des variantes (`Superseded`, `TimedOut` ; `InvalidPrice`, `InvalidArm`, `NotScorable`).
  - `Decision` et `Settled` sont `#[non_exhaustive]` (construits seulement par le crate). `Decision` gagne `used: Option<Pick>` ; `Decision.id` se sérialise en **chaîne** (et ne se relit qu'en chaîne, plus en nombre).
  - `Learning::settle` : `served: &Pick` devient `served: Option<&Pick>` ; `Settled.served` devient `Option<Pick>`.
  - `TurnRouter::settle(stop, code)` devient `settle(stop, code, honored)` ; `TurnRouter::route` n'appelle plus `Learning::record` : l'appelant passe la décision à `TurnRouter::record` (le harnais le fait).
  - `TurnInput` gagne `honored: bool`.
  - `Transport::honors_route` (méthode par défaut, faux) : additif. `Cancel::cancelled` : additif ; `Cancel` garde son API.
  - `TurnRouter::needs_repair` / `TurnRouter::repair` et `REPAIR_ATTEMPTS` : additifs (le harnais les appelle). `Cancel::cancelled` rend un type nommé, `Cancelled` (un réveil par attente vivante, retiré quand elle est lâchée). `MemoryLearning::duplicates()` : les fins reçues en double, ignorées.
  - Comportement de `TurnRouter::settle` : une décision dont le `settle` est coupé (borne, future lâchée) **reste ouverte** — avant, elle était perdue. Le message suivant la range parmi les abandonnées, et `TurnRouter::repair` (appelé par le harnais **après** la décision, dans sa propre borne, une par message) la dit en `Stop::Interrupted`, `served = None` ; quand `REPAIR_ATTEMPTS` (3) tentatives ont été coupées, l'appel suivant la lâche sans rappeler l'apprentissage (au 4e message), pour qu'un apprentissage qui pend durablement n'éteigne jamais Auto — il coûte alors jusqu'à 6 s par message (settle, record, réparation, chacun borné à 2 s) sans routage coupé — et 8 s avec le tour en repli (`timed_out`) si `arms` pend aussi —, et la file des abandonnées, bornée à 8, lâche les plus anciennes sans trace. Un hôte reçoit donc parfois deux fins pour un même identifiant : il garde la première (c'est le contrat de `Learning::settle`, et le double en mémoire le fait).
  - Une `Decision` persistée avec un `id` **numérique** (forme de #249) ne se relit plus : l'identifiant est une chaîne. Format de persistance d'une `Decision` : **JSON** (ou tout format auto-descriptif) — `RejectReason` étiqueté en interne et `Decision.used` omis quand il est vide exigent `deserialize_any`, que bincode ou postcard ne savent pas faire.
  - En mode consultatif (transport qui n'honore pas la paire), l'état servi du routeur ne bouge plus : `Event::Routed.changed` vaut `false`, la paire en vigueur, la garde de fournisseur et la décision ouverte restent ce qu'elles étaient.
  - Un tour n'est déclaré servi (`served = Some`) que si le moteur a répondu : morceau émis, réponse, ou refus du moteur (`Http`, `Provider`…) ; un moteur jamais joint (`Unreachable`), un délai d'ouverture (`Timeout` sans aucun morceau) ou une annulation avant toute réponse ne le fait pas servir — et la paire décidée mais jamais atteinte est alors **oubliée** : l'état servi du routeur revient à l'avant du changement (comme `forget_change` chez PO), avant d'attendre l'apprentissage et jamais par-dessus un réglage de la personne fait pendant le tour.
  - Un transport déclare s'il sert la paire du routeur (`Transport::honors_route`, faux par défaut) ; tant que c'est faux, `Event::Routed.advisory` vaut `true`, rien n'est ouvert chez le routeur et aucune fin n'est rendue à l'apprentissage.
  - Les appels au routeur sont bornés (`ROUTER_TIMEOUT_MS`, 2 s sur le `Clock` de l'hôte, repli `timed_out`) et coupés par l'annulation ; un `settle` qui pend ne retient ni `Stopped` ni `busy`.
  - Un tirage d'exploration ne laisse plus le tour hors du pool coché ou de la liste de la personne ; l'ouverture sur la sentinelle `auto` n'est plus comptée comme un changement de fournisseur.
  - `record` / `settle` : contrat écrit, tour abandonné déclaré (`Stop::Interrupted`), `Decision.used` dit la paire du tour et `applied` n'est vrai que si le choix a servi.
  - Le code de panne ne déborde plus d'un objectif sur le suivant (`Stopped` aussi) ; un réglage de la personne pendant une décision gagne toujours (`superseded`) ; les images déjà dans le fil comptent ; prix, bras et réglages invalides sont écartés avec un motif nommé ; `Decision.id` sort en chaîne ; la promesse de déterminisme est « à plateforme égale ».
  - Relecture de #251 : l'annulation **réveille** (`Cancel::cancelled`) et coupe un port qui pend même sans minuteur (page wasm) ; `record` vient après le commit de l'état et l'événement ; une décision consultative est enregistrée `applied: false`, `used: None` ; la sentinelle ne fuit plus dans `used` ; la paire en vigueur se reconnaît sous `m[1m]` ; un menu vide ne jette plus une décision en cours ; un `settle` coupé est redit `Interrupted` ; prix démesurés et notes non finies écartés (`invalid_price`, `not_scorable`) ; bras indexés par clé. Comportement changé : un bras à `alpha` ou `beta` ≤ 0 est écarté (PO le tolère par `max(1e-3)`, voir D9).

### Added
- **Catalogue d'outils d'auteur** (`this-harness`, additif) : un agent construit ses propres outils sans les recréer à tout va. `CatalogToolbox` enveloppe la boîte à outils de l'hôte et annonce **deux** méta-outils (`tools_find`, `tools_author`) plus au plus 8 outils d'auteur *chargés* à la demande ; un outil d'auteur est une **recette** (≤ 8 appels à des outils que l'hôte offre déjà, arguments `{{param}}`), jamais du code. Doublons refusés (nom pris, recette identique, outil trop proche), versions append-only avec verrou optimiste, retour arrière par copie, renforcement par l'usage (fiabilité, outil « fragile »), recherche lexicale, index borné du catalogue dans la description de `tools_find`. Sûreté : chaque étape repasse par la boîte de l'hôte, l'effet déclaré est le plus fort des étapes (étape non déclarée = `Write`), un outil n'est accordé que si **toutes** ses étapes le sont, pas de récursion, pas de `{{prev}}`. Mesuré : 16 585 → 1 485 octets de liste d'outils pour 40 outils d'auteur (9 %) ; 31 mutations sur 31 tuées ; moteur réel opt-in (`tests/catalogue_reel.rs`). Noms **sans `/`** : un moteur compatible OpenAI refuse `tools/find` (400), ce que 32 tests à transport factice n'avaient pas vu. Nouveaux exports : `Catalog`, `CatalogToolbox`, `CatalogStore`, `ToolDraft`, `ToolChange`, `RecipeStep`, `render_args`, `validate_args`… Voir `docs/harnais-catalogue-outils.md`.
- **Le banc du pont d'appareil : ce que l'appareil devant soi sait vraiment faire** (`tauri-plugin-this-device`, feature `banc`, et `tools/banc-appareil`). Ni le contrat ni la carte du framework ne peuvent dire ce qui **répond** sur un iPhone donné ; le banc le mesure. `THIS_DEVICE_BANC=1` au lancement balaie tout `METHODS` et écrit `Documents/banc.json` + `banc.log` ; `THIS_DEVICE_BANC_ECRITURES=sures|visibles` y ajoute les écritures, avec nettoyage là où le contrat en offre un. Chaque méthode est rangée par nature — `lecture` (appelée), `permission`/`interactif` (afficherait une boîte ou attend un geste), `ecriture` — et le banc **lit l'état de la capacité avant toute lecture de donnée** : aucune boîte de dialogue n'est laissée sur l'écran de quelqu'un, et rien de ce que l'appareil rend n'est recopié. `defauts` ne retient que ce qui accuse le pont (`internal`, `timeout`) : un refus d'argument et un code de famille (`unknown_activity`) sont des réponses. Mesuré le 13/11/2026 sur trois simulateurs (iOS 18.6, 26.0, 26.2) et sur un iPhone 16 Pro Max : zéro `panne`, et l'écriture de bout en bout (`filesWrite`, `contactsCreate`, `calendarCreateEvent`, `notificationsPending`/`Cancel`) répond.
- **`HostLimits::from_bench`** (`this-agent`) : le rapport du banc devient les limites du build. Une capacité mesurée `unsupported` passe en `Missing` dans la carte que lit l'agent, avec sa raison. Un `denied` n'en est **pas** une : la personne peut changer d'avis dans les Réglages. C'est le chemin par lequel ce que l'appareil a **répondu** arrive dans la carte, sans liste recopiée à la main.
- **`locationStatus`** (`this-platform`, iOS et macOS). La capacité `location` n'avait aucune méthode d'état, donc `Request::Status` répondait `unsupported` — un iPhone avec la localisation se lisait « pas de localisation ». `location` est `granted` en « pendant l'utilisation » comme en « toujours », `location_always` seulement en « toujours ».
- **La réponse `missing_argument` nomme ce qui manque** : `{"kind":"error","code":"missing_argument","missing":[…]}`. `missing_args` rend **tous** les manquants, plus le premier : découvrir la signature de `bluetoothWrite` une clé à la fois coûtait trois allers-retours avec l'appareil.

- **Le mode Auto du harnais, premier lot : le cœur de décision** (`this-harness`, module `routing`). Une conversation peut confier le choix de sa paire (fournisseur, modèle) à un routeur : `Harness::with_router` le branche, `Request::model()` / `Request::provider()` exposent la paire au transport, et `Event::Routed` dit laquelle le routeur a décidé et pourquoi. **Aucun transport ne la lit encore** : tant qu'un transport ne déclare pas `Transport::honors_route`, la décision est consultative (`advisory: true`). Trois modes (`primary` / `mixed` / `full` — à l'écran strict / mixed / auto), changeables en cours de conversation (`TurnRouter::reroute`). Un seul candidat éligible : on part dessus ; aucun : repli sur la paire en vigueur, jamais une erreur. `auto` n'est pas un nom de modèle et ne sort jamais vers un transport (garanti par le type `Route`). Pur et compatible wasm32 : ni E/S, ni horloge, ni hasard qui ne soit injecté ; candidats vivants, quotas et apprentissage passent par des ports (`PoolSource`, `QuotaView`, `Learning`, `Seeds`), avec des doubles en mémoire. Portage du routage cognitif de Project Orchestrator, ses tests repris comme vecteurs ; inventaire, tableau d'écart et divergences dans `docs/harnais-mode-auto.md`. Additif : sans routeur, la requête ne porte rien de plus et aucun événement de plus ne sort — toute la suite existante passe inchangée. L'apprentissage (coût × efficacité) n'est pas dans ce lot : seul son port existe.
- **`replaces` peut viser la vue d'un module requis** (`this-descriptor`). Une vue remplace désormais, par son nom nu (la forme que l'hôte résout déjà), une vue d'un module listé dans `requires[]` — vérifié par `check_with_required` / `views::issues_with_required` quand les modules requis sont fournis. Refus nommés : `view_replaces_module_not_required`, `view_replaces_not_in_required`, `view_replaces_ambiguous`, `view_replaces_surface_mismatch` ; `view_replaced_twice` et `view_replaces_cycle` voient aussi les vues des modules requis. Vérifié seul (`check`), un tel `replaces` reste refusé (`view_target_unknown`, dont le message nomme les modules requis non fournis). Aucune signature publique ne change ; un test différentiel prouve que le verdict de tout descripteur sans `replaces` inter-modules est identique.
- **`crates/` — the contracts and the frontend of an app, inside the framework.** Seven crates an application no longer rewrites:
  - `this-descriptor` — the serializable module descriptor shared by `this-rs`, `this-cli` and wasm32 fronts: types, validation, query filters, policies, errors, i18n.
  - `this-platform` — the platform shell contract: form factor, window chrome, device cutouts, lifecycle decisions, device capabilities. Pure — no Tauri, no DOM.
  - `this-app` — the pure contracts of an app: boot sequence, settings, notices, device capabilities. No DOM, no Tauri, no HTTP; 29 tests on the host.
  - `this-module-lang` — the module language: AST, type checker, interpreter and WAT emission. Total by construction — no loop, no undeclared I/O.
  - `this-ui` — the Leptos components of an app: splash, panel, settings, window chrome, notices. Consumed by a wasm front; 9 tests.
  - `this-client-web` — the wasm client of a this-rs server's protocols: gRPC-Web framing, minimal protobuf, unary calls and server streams.
  - `this-shell-tauri` — the Tauri 2 plugin that connects an app's window, Dock and lifecycle to the `this-platform` decisions.

  The last three keep their own `[workspace]` and are **not** members of the root one: a backend that needs none of it must not compile Leptos, a wasm client or Tauri. They are built from their own directory, for `wasm32` (or Tauri), which also means a root `cargo build` does not see them.

- **OIDC : un IdP externe devient un provider de première classe.** `provider: oidc` existait dans le
  contrat de configuration et **ne faisait rien** — un `warn`, puis un hôte sans authentification.
  `this` est un **resource server**, pas un serveur d'autorisation (ADR D11) : il vérifie des jetons
  qu'un OpenID Provider a émis, il n'en émet pas.
  - découverte `/.well-known/openid-configuration` → `jwks_uri` → jeu de clés, cache 5 min ;
  - rotation : un `kid` inconnu coûte **un** refetch, sérialisé et borné (un toutes les 5 s) ;
  - refus nommés : `HS*` et `none`, `aud` étrangère, `iss` étranger, `exp` dépassé, `nbf` non atteint,
    jeton sans tenant, provider injoignable (fermé, jamais ouvert) ; `auth.oidc.audience` obligatoire ;
  - `sub` opaque (`auth0|…`) → UUIDv5 dérivé du sujet, stable entre redémarrages, sans table ;
  - `Jwk::is_supported` n'est **pas** appelé : il déballe `key_algorithm`, donc un JWKS dont les
    entrées omettent `alg` (permis par la spec) ferait paniquer le thread.
  Feature `oidc` (`jsonwebtoken` + `reqwest`), ajoutée à `all` pour que la CI la couvre.
  ADR : [`docs/oidc-resource-server.md`](docs/oidc-resource-server.md).
- **Le `scope` du jeton devient un grant (RFC 9068).** `AuthContext::User` porte `scopes`, rempli par
  le provider OIDC depuis la chaîne `scope` (RFC 6749 §3.3). `perm:orders:read` est accordé par
  `orders:read`, `orders.read`, `orders:*`, `orders.*` ou `*` — une famille s'arrête au point
  (`order*` n'accorde rien).
  **Règle** : le scope n'accorde `perm:` que **lorsqu'aucun plan IAM n'est branché**. Un moteur
  branché garde le dernier mot, **y compris quand il répond « non tranchable »**, qui est un refus
  délibéré. Même règle sur REST (`Authorization::check_iam`) et sur les autres surfaces
  (`SurfaceGuard::with_env` — GraphQL, gRPC, WebSocket, host).
  **Limite assumée** : le scope est une **admission**, pas une restriction de lignes. `wami-scope`
  (T4 de l'ADR) demanderait un traducteur de prédicat par backend pour être poussé avant pagination ;
  il est reporté, et c'est écrit dans l'ADR §6 plutôt que sous-entendu.
- **Signature des modules stockés (ancre de confiance).** Un module stocké n'avait
  que l'**intégrité** : ses fichiers devaient correspondre aux etags d'un
  manifeste que quiconque peut écrire dans le store peut réécrire, de façon
  parfaitement cohérente. Il manquait l'**authentification**.
  `VfsModuleStore::with_trust_anchor(TrustAnchor)` (feature `module-signing`)
  exige désormais que le manifeste porte une signature **Ed25519** d'une clé
  connue de l'hôte ; `with_signing_key` signe à la publication, dans le même
  geste que l'écriture — les octets signés et les octets stockés sont donc les
  mêmes par construction, ce qui évite la signature qui ne vérifie nulle part.
  Le manifeste est le bon point de scellement : il porte l'etag de chaque
  fichier, donc le signer authentifie tout.
  Refus nommés : `this.module.unsigned` (pas de signature alors qu'une ancre est
  déclarée), `this.module.untrusted_key` (identifiant de clé inconnu),
  `this.module.bad_signature` (manifeste modifié après signature, ou signature
  forgée sous un identifiant connu). `verify_strict` plutôt que `verify` :
  les signatures malléables et les clés d'ordre faible sont rejetées.
  **Aucun changement sans ancre** : un hôte qui n'en déclare pas garde le
  comportement historique (intégrité seule) — la protection s'active en la
  demandant. 6 tests, dont celui de l'attaque visée : garder une signature
  valide et changer ce qu'elle couvre.
  Reste à faire, dit explicitement : un garde au **runtime** qui refuse
  d'activer `hot_load` sur un store incapable d'authentifier. Aujourd'hui
  l'application est une règle d'exploitation, pas encore un refus.
- **Soft delete, pour de vrai.** Le README promettait « Built-in soft delete
  support » ; `DataService::delete` était un DELETE dur et `get`/`list`/`search`
  ne regardaient jamais `deleted_at`. Le contrat est désormais écrit **une fois**
  au lieu de neuf :
  - `Entity::set_deleted_at(Option<DateTime<Utc>>) -> bool`, avec un défaut
    `false`. Les entités engendrées répondent `true` ; un `Entity` écrit à la main
    sans champ `deleted_at` garde `false`, donc l'appelant distingue « marqué » de
    « ce type ne peut pas l'enregistrer ». Un défaut qui prétendrait réussir
    serait pire que pas de suppression douce du tout.
  - `SoftDeleting<S>`, décorateur de `DataService<T>` : `delete` marque,
    `get`/`list`/`search` cachent, et `restore` / `purge` /
    `get_including_deleted` / `list_including_deleted` rendent les échappatoires
    explicites. `delete_reporting` dit si la suppression a été `Soft`, `Hard` (le
    type ne porte pas la marque : le DELETE d'avant s'applique) ou `AlreadyGone`.
    Une seconde suppression ne déplace pas l'horodatage de la première.
  - `SoftDeleteFetcher` / `SoftDeleteCreator` sur les surfaces JSON — celles que
    GraphQL, gRPC, les routes de liens et le WebSocket traversent réellement.
    `list_query` reçoit `deleted_at IS NULL` **injecté dans le filtre**, pour que
    le backend qui pousse la requête garde un `total` exact et des pages
    correctes ; filtrer le résultat après coup rétrécirait la page et mentirait
    sur le compte.
  - `ServerBuilder::with_soft_delete()` **opt-in**. L'activer change le sens des
    données existantes : une ligne dont `deleted_at` servait de simple drapeau
    cesse d'être visible, et `delete` ne supprime plus. En faire le défaut est une
    décision de version majeure, pas un correctif glissé.
  - Une application qui écrit ses handlers REST (le framework ne voit pas ces
    appels) obtient le même contrat en enveloppant son store :
    `SoftDeleting::new(service)`.
  9 tests nomment le comportement : marqué-pas-supprimé, restauration, purge,
  horodatage idempotent, identifiant inconnu, repli `Hard` sur un type sans
  champ, `fetch` qui répond « not found » sur une ligne marquée, page pleine
  malgré des lignes cachées, et filtre injecté en `AND` sans écraser celui de
  l'appelant.

- **`basculer.sh` — la bascule générée, avec retour arrière ÉCRIT.** Le plan produit désormais le script de la migration : il installe l'unité, la démarre, **attend la santé**, n'arrête l'ancienne (`this-rs-gateway.service`) qu'**après** que la nouvelle ait répondu, et **relance l'ancienne si la nouvelle ne devient pas saine** — l'état d'avant est *rendu*, pas seulement décrit. Il conserve l'unité existante (`*.avant-bascule`), refuse de démarrer si le binaire ou la déclaration manquent (« rien n'a été touché »), et **ne touche jamais** les chemins des clés ni du store d'identités : les renommer ferait générer une nouvelle paire Ed25519 et déconnecterait tout le monde. `--sec` affiche ce qu'il ferait sans rien exécuter.
  - **Répété les deux chemins** sur la machine de production : nominal (200 sur `/health`, ancienne arrêtée après, service rattaché en 401) et **retour arrière forcé** (port occupé → `ÉCHEC` nommé, nouvelle unité arrêtée, ancienne relancée, code 1).
  - **Corrigé (artefact) : l'en-tête passait avant le `#!/bin/sh`** — le script ne s'exécutait donc pas directement. Un artefact qu'on ne peut pas lancer tel quel n'est pas déployable ; le shebang est la première ligne, et un test l'exige.
  - **Corrigé (mode à sec) : il annonçait un `ÉCHEC` et un retour arrière qui n'avaient pas eu lieu.** Un mode d'essai qui crie au loup apprend à ignorer les cris : il n'attend plus une santé que rien n'a démarré.
- **Le client du proxy a un délai de CONNEXION (5 s).** Un amont injoignable échoue en cinq secondes au lieu de retenir la connexion du client indéfiniment. Aucun délai **total**, délibérément : il tuerait un flux légitime (SSE) au bout de N secondes — la passerelle est transparente, elle ne décide pas combien de temps un flux vit.
- **Constat de terrain corrigé** : `192.168.1.103` — que je désignais comme « n3 », une autre machine — **est la machine de travail elle-même** (`hostname` = `n3`, `enp2s0` porte cette adresse, `MainPID` identique en local et par `ssh`). La production tourne donc en unité utilisateur **locale** : la bascule est un geste local, sans étape distante. Les mesures « à distance » restent valides (elles étaient en lecture seule), mais la distinction poste/n3 était fausse.
- **Le proxy transmet le corps en flux, il ne le tamponne plus.** `reponse.bytes()` attendait la fin du corps : un projet qui parle **SSE** (ou tout flux long) se serait **figé** à travers la passerelle, sans erreur levée — le rattachement aurait paru cassé et rien ne l'aurait dit. Mesuré : TTFB **0,005 s** à travers la passerelle contre **0,701 s** au total, avec un amont SSE réel qui n'écrit son second événement qu'à 700 ms. `reqwest/stream` ajouté, verrouillé par un test qui lit la réponse en **TCP brut** (donc incrémentalement, comme un navigateur).
  - Ce test a d'ailleurs corrigé **mon propre test** : il lisait en bloquant dans un `#[tokio::test]` mono-thread, donc il affamait l'amont qu'il avait lui-même lancé — la passerelle attendait une réponse que le test empêchait de produire. `flavor = "multi_thread"` est nécessaire, et c'est écrit dans le fichier.
- **Limite mesurée et documentée : le proxy ne porte pas WebSocket.** Une demande d'`Upgrade` traverse et rend un `200` ordinaire, jamais un `101` : le proxy est un client HTTP, il ne peut pas tunneliser une connexion mise à niveau. Un projet qui parle WebSocket se rattache en `forward_auth` (Caddy joint le projet en direct et porte le WebSocket nativement), pas en `via_gateway`.
- **Le binaire s'appelle `this-gateway`** (unité `this-gateway.service`, `src/bin/this-gateway.rs`) — nom court, cohérent avec `this-host`. L'unité déployée sur n3 s'appelle encore `this-rs-gateway.service` : le **prévol le signale** (`unite` → `ATTENTION`, et `port` → « tenu par la passerelle sous son ANCIEN nom : c'est un redémarrage ») au lieu d'annoncer une première installation. Les chemins qui portent des **données** ne changent pas (`~/.config/this-rs-gateway/cles`, `~/.local/share/this-rs-gateway/identites.obrain`) : les renommer ferait générer une nouvelle paire Ed25519 et **déconnecterait tout le monde**. `prevol --unite NOM` permet de viser un autre nom.
- **Deux défauts trouvés par une répétition avec un vrai Caddy** — et que `caddy adapt` ne pouvait pas voir, puisqu'ils sont *exécutables*, pas syntaxiques :
  - **`forward_auth` : aucune route ne menait au login.** `forward_auth` s'appliquait à tout, `/auth/token` compris : un navigateur n'obtenait **jamais** son cookie de session — une garde sans porte d'entrée n'est pas une garde, c'est une fermeture. Le bloc porte désormais `@passerelle path /auth/* /auth /health /healthz` → passerelle, **avant** la porte.
  - **`via_gateway` : la racine du site allait au 404 de la passerelle.** `/` n'est pas une route de la passerelle (elle sert `/stores/…`, `/services/…`, `/auth/…`, `/health`) : la page d'accueil d'un site exposé était un 404, la garde fonctionnant par ailleurs. Le bloc **préfixe** maintenant vers le montage du service (`rewrite * /services/<nom>{uri}`).
  - Les directives sont enveloppées dans un `route { }` : Caddy réordonne les directives nues, et ici **l'ordre est porteur de sens**. Les deux défauts sont verrouillés par des tests, et la répétition est mesurée dans `docs/passerelle-rattachement.md` §8 (401 sans jeton, login 200, 200 avec cookie, 403 sur le refus déclaré, 401 sur un cookie forgé, dans **les deux modes**).
- **Rattachement déclaratif : `this-gateway --config deploy.yaml`** — un fichier remplace la ligne `ExecStart` interminable de l'unité systemd. Il déclare les **bases** (`stores:`) et les **projets existants** (`services:`), avec `addr`, `keys`, `issuer`, `identites`. Les options de ligne de commande restent acceptées en complément (un scalaire du CLI gagne, les `--store` s'ajoutent). `deny_unknown_fields` : une faute de frappe **refuse le démarrage**, comme un `upstream` sans `http(s)`, un `mount` réservé (`/auth/…`, `/stores/…`), `anonymous: true` **et** `tenant:` ensemble, ou un `deny` sans `/`.
- **`this-gateway prevol` — constater avant de déployer, sans rien modifier.** Le **même** script tourne en local (`bash -s`) ou sur la cible (`ssh … bash -s`) : la distance ne change pas ce qu'on vérifie. Deux constats se lisent avant tous les autres — **`cles`** (une paire Ed25519 absente ferait qu'un redémarrage en génère une nouvelle et **invalide tous les jetons émis**) et **`identites`** (store absent : les comptes seraient à recréer, plus personne ne se connecte). Puis `binaire`, `store:<nom>`, `port` (libre / tenu par la passerelle = redémarrage / tenu par autre chose = `MANQUE`), `unite` (encore pilotée par la ligne de commande ?), `service:<nom>` (code HTTP de l'amont vu depuis la cible), `chaine` (`cargo`), `moteur` (checkout obrain), `tunnel:<hôte>` (clé acceptée en `BatchMode`). Sortie **1** dès qu'un constat est `MANQUE` — un prévol vert veut dire quelque chose. `--json` pour une machine.
- **Corrigé (prévol) : « port libre » annoncé devant un service en marche.** Le motif de détection du port était ancré avec un espace, donc ne matchait rien — un constat faux vaut moins que pas de constat. Le motif est désormais ancré en fin d'adresse, et deux tests locaux verrouillent les deux cas : port déjà tenu (`MANQUE`, sortie non nulle) et prévol tout-vrai (sortie 0, aucun `MANQUE`).
- **`this-gateway plan` — le plan de déploiement et ses artefacts.** Le générateur **n'exécute rien** : il écrit des fichiers relus par un opérateur, chacun portant son état (« préparé, non déployé »), et un `RUNBOOK.md` avec l'ordre des gestes, les vérifications (codes attendus : 401 sans jeton, 200 avec, 403 sur un refus déclaré) et le retrait. `plan --config … --out DIR` écrit l'unité systemd utilisateur (`ExecStart=… --config <déclaration>` — la ligne interminable disparaît, aucun mot de passe n'y entre, `LimitNOFILE` y est posé), les blocs Caddy des deux chemins (`<hôte>.caddy` à ajouter au Caddyfile existant, et la variante hôte complète), les unités de tunnel, le plan DNS (réutilise `this::dns::desired_records` : A/AAAA/CNAME seulement, jamais MX/TXT/NS/SRV) ; `--json` publie le plan (`deployed: false`) sans rien écrire.
- **Deux façons d'exposer un site rattaché, explicites.** `via_gateway` (défaut) : tout passe par la passerelle — **une seule route**, aucune décision de sécurité dans Caddy. `forward_auth` : Caddy joint le projet en direct mais interroge d'abord `/auth/verify` (`copy_headers x-this-subject x-this-tenant x-this-roles`), **et** repose les refus déclarés en `respond … 403`. Dans les deux cas **le tunnel joint la passerelle**, jamais chaque projet : un seul chemin à connaître, et atteindre un projet n'ouvre plus un second tunnel.
- **Les artefacts Caddy sont validés par un vrai binaire Caddy** (v2.11.4) : `caddy adapt` sort en 0 **sans aucun avertissement** et `caddy fmt --diff` ne trouve aucun écart — un fichier généré qui commence par un avertissement de formatage apprend à ignorer les avertissements. La configuration adaptée contient bien `forward_auth` → `/auth/verify`, les deux `reverse_proxy` et le refus 403.
- **Une exposition incomplète refuse la génération** : `expose` sans `acme_email`, sans `gateway` ou sans site, site pointant un `service` non déclaré, `mode` inconnu, hôte avec un schéma, `tunnel: true` sans `tunnel_host`, `record_type` hors des types gérés, deux sites pour le même hôte.
- **Un projet existant se rattache par HTTP, sous la garde** (`services:`, feature `proxy`). Le projet n'est pas réécrit : la passerelle le joint et le remet sous sa garde — **gardé par défaut** (jeton requis), `tenant:` pour le réserver à un tenant, `anonymous: true` pour l'ouvrir en **lecture seule** (jamais d'écriture anonyme, même déclaré ouvert). Il reçoit l'identité **vérifiée** en en-têtes (`x-this-subject`, `x-this-tenant`, `x-this-roles` — les mêmes noms que `/auth/verify`), et un en-tête d'identité **envoyé par le client est écrasé** : sinon n'importe qui choisirait son tenant. Les en-têtes hop-by-hop, `host` et `content-length` ne traversent pas ; corps borné à 8 Mio ; les redirections de l'amont ne sont pas suivies (une redirection traversante sortirait du périmètre gardé).
- **Le refus déclaré, borné à ce qu'il écrit** : `deny: ["/api/query"]` refuse `/api/query` et `/api/query/plan`, **jamais** `/api/querylog`. C'est la sortie prévue pour le viz, dont `/api/query` accepte aujourd'hui des requêtes **sans authentification**.
- **Corrigé (rattachement) : la racine d'un service monté répondait 404.** Un `nest` axum ne fait pas correspondre `/préfixe/` (slash final) à son fallback — or c'est l'URL qu'un navigateur demande pour un site : la page d'accueil d'un service rattaché répondait 404 alors que tout le reste fonctionnait. Les deux formes (`/services/viz` et `/services/viz/`) sont désormais montées explicitement.
- `docs/passerelle-rattachement.md` : le fichier de déclaration, le modèle de garde, la portée des refus, les en-têtes d'identité et leurs conditions de confiance, et les commandes de vérification. Mesure du 2026-09-14 contre le viz de n3 : **401 sans jeton, 200 avec** (le tableau de bord, 986 octets), **403 sur `/api/query`** — alors qu'en direct il est public et accepte un `POST /api/query` sans authentification.
- `tests/passerelle_rattachement.rs` (2 tests, gateway **réel** en sous-processus, amont sur port éphémère) : transmission à l'amont avec chemin dépréfixé et requête préservée, identité vérifiée reçue, en-tête forgé écrasé, refus borné, service `anonymous: true` lisible en GET mais jamais en POST, et sept déclarations invalides qui doivent refuser le démarrage.
- **`proxy` (feature)** : `[dep:reqwest]`. Au passage, `push` et `powerdns` utilisaient la feature implicite `reqwest`, qui disparaît dès qu'on écrit `dep:reqwest` — corrigés en `dep:reqwest`. (`GET|POST`, `src/server/exposure/rest/auth_routes.rs`). Sans elle, un projet qui existe déjà ne peut pas être mis sous la garde du gateway : `forward_auth` de Caddy n'a **rien** à qui demander, et il ne reste que deux issues — rendre le projet public, ou réécrire son authentification. Ce qu'elle vérifie, dans cet ordre : signature EdDSA, échéance, **émetteur** (`iss` — une signature valide ne dit pas *qui* a signé), puis **révocation** par `jti` (sinon `POST /auth/revoke` serait décoratif sur le seul chemin qui garde un projet non réécrit). Elle lit le jeton dans `Authorization: Bearer` **ou** dans le cookie `this_token`, et rend l'identité en en-têtes (`x-this-subject`, `x-this-tenant`, `x-this-roles`) que `forward_auth` recopie au projet rattaché. 5 tests, dont l'émetteur étranger et le jeton révoqué.
- **`/auth/verify` — la porte qu'un proxy interroge** (`GET|POST`, `src/server/exposure/rest/auth_routes.rs`). Sans elle, un projet qui existe déjà ne peut pas être mis sous la garde du gateway : `forward_auth` de Caddy n'a **rien** à qui demander, et il ne reste que deux issues — rendre le projet public, ou réécrire son authentification. Ce qu'elle vérifie, dans cet ordre : signature EdDSA, échéance, **émetteur** (`iss` — une signature valide ne dit pas *qui* a signé), puis **révocation** par `jti` (sinon `POST /auth/revoke` serait décoratif sur le seul chemin qui garde un projet non réécrit). Elle lit le jeton dans `Authorization: Bearer` **ou** dans le cookie `this_token`, et rend l'identité en en-têtes (`x-this-subject`, `x-this-tenant`, `x-this-roles`) que `forward_auth` recopie au projet rattaché. 5 tests, dont l'émetteur étranger et le jeton révoqué.
- **Le cookie de session rend la structure utilisable depuis un navigateur** (`this::server::middleware::auth`). `POST /auth/token` pose `this_token` (`HttpOnly`, `SameSite=Lax`, `Max-Age` = durée du jeton d'accès, `Secure` **seulement** si `X-Forwarded-Proto: https`), et `cookie_vers_en_tete` — monté **le plus à l'extérieur**, donc avant l'authentification — traduit le cookie en en-tête. Elle **ne vérifie rien** : la confiance reste [`AuthProvider`], une seule implémentation, jamais deux. Un cookie forgé est refusé comme un jeton forgé (verrouillé par la matrice HTTP de `tests/passerelle_identites.rs`, sur un gateway réel).
- **Les deux lignes d'évolution sont réunifiées.** `this-rs-passerelle` (le checkout déployé sur n3) était une **copie** du crate : 169 fichiers identiques, 4 ajoutés (`src/bin/gateway.rs`, `src/storage/annuaire_identites.rs`, `src/storage/tenantcat.rs`, `tests/passerelle_identites.rs`) et 5 modifiés. Ces apports sont désormais **dans ce dépôt** : la passerelle IAM est un binaire de this-rs (`[[bin]] this-gateway`, `required-features = ["obrain", "wami"]`), avec l'annuaire d'identités persisté (argon2id, `dep:argon2`) et le catalogue tenant (`substrate.tenantcat`). Les dépendances obrain pointent vers `banc-obrain-j4` — le moteur que la production utilise. Ses 2 tests d'intégration passent ici.
- **`this-host` — a deployment host driven by configuration, on which existing projects are attached.** One binary, one `deploy.yaml`, and N attached projects — each with its own base, identity mapping, policies and exposure, mounted under its own prefix:
  ```sh
  this-host --config deploy.yaml --dry-run   # the plan, without opening a single base
  this-host --config deploy.yaml             # the structure, in service
  curl -s localhost:8080/ | jq               # the plan the structure publishes
  ```
  - **`read_only: true` is the default** for an attached base: attaching a live base does not open it for writing. `read_only: false` must be written, and the plan warns that the write lease is then taken (a second writer is refused).
  - **The plan (`GET /`, `--dry-run`) publishes what is attached AND what is not.** `inspected: false` means no base was opened. It publishes paths and facts — never the contents of a declared file (a policy string cannot leak through the plan), and it names the three things the structure deliberately does not do: entity CRUD routes (they need a Rust `EntityDescriptor`), reverse proxying (the framework *describes* the proxy and renders a `Caddyfile`; it does not drive it), and IAM materialisation in a read-only base.
  - **Fail-closed at load, not at the first request**: `bind` that is not `IP:port`, no attachment, name/mount duplicated or reserved (`/`, `/health`, `/healthz`), two attachments on one base, an `exposure`/`policies`/`auth` file declared and absent, an unreadable `server.yaml` (parsed at load), an unknown identity placeholder, `auth:` without the `wami` feature, and **any unknown key** (`deny_unknown_fields`: `authorisation:` does not pass).
  - **Identities are mapped in the project's own vocabulary** (`principal: "account:{user_id}"`, `scope: "org:{tenant_id}"`), with the known placeholders being exactly what `AuthContext` carries; a value missing for the current context leaves the policy **unevaluable — therefore refused**.
  - **A coupling made visible instead of discovered**: since abstention became a refusal, `enforce` without a declared `graph.policy` answers **403 on `/graph*`** — the plan says so, names the remedy, and a test locks both the 403 and the explanation. And a base opened read-only cannot receive materialised IAM decisions (`perm:` is settled by a decision *in that base*), so `enforce` + `graph.policy` + `read_only: true` is not satisfiable by this host alone — published as a warning.
  - `this::deploy` (`DeploymentConfig`, `Attachment`, `Plan`) plus `src/bin/this-host.rs`; `tests/deploy_host.rs` (8 tests, two of them gated on `obrain` and attaching a base written by another tool, read-only — the node count does not move) and 12 unit tests for validation and the plan. See `docs/hote-de-deploiement.md`.

- **A benchmark suite for the granular-rights hot path, and the three optimisations it found.** `cargo bench --features obrain --bench scope_bench` measures permission matching (by number of permissions), scope construction, the multi-scale descent with and without a scope, the store shape, and the per-request chain (context → decision → scope). No `criterion`: the harness is explicit (warm-up, N rounds, median **and** minimum, rounds published), because this repo builds offline and an order of magnitude is enough to see an `O(n)` where a direct comparison belongs.
  - **What it fixed**: `may_read_node` allocated three `String` per question (called once per node and per relation) — now compares `&str` directly, with a **differential test** proving the allocating and allocation-free paths decide identically (an optimisation that changed an authorisation would be the worst possible trade). Scope construction was re-done per request (7.7 µs for 67 permissions) — now cached, keyed by `(principal, scope, decision epoch)`, because the epoch is monotone and a cache ignoring it would serve a **revoked** right: a test requires exactly that. And each node was read **twice** (once to check its label, once to describe it) — the labels are now reused. Measured: refusal matching ×1.5, granted matching ×2, unrestricted short-circuit ×2.5, `scope_for` −16%, filtered descent −8% (ratio ×1.65 → ×1.44).
  - **Two hypotheses the measurement refuted**, kept in the docs: the cycle check in `Vec::contains` looked like the hotspot (replacing it with a set changed nothing: the cost was in the store reads), and the filtered relief looked twice as fast (it was scheduling noise; the real parity is ×0.99).
  - `tests/scope_budgets.rs` is the **guard-rail**: it asserts **ratios**, never absolute durations (a microsecond threshold would go false on a slower machine and end up being loosened instead of fixed), with deliberately wide budgets so it catches a change of order — a quadratic match, a filtering blow-up — not a 20% jitter.
- **The interface and the rights now speak the same language, end to end.** A Canvas describes what it shows as a **scale** and a **subject**; a graph read asked for a depth and an identity. `GET /graph/hierarchy/self?echelle=canvas` closes the loop: the read starts **from the subject the user is looking at**, **at the scale displayed**, with no translation on their side — and the caller's **IAM decision caps it** (an interface asking `noeud` where the right stops at `groupe` gets **403**, with `finest` telling it how far the right goes). The state is **re-read on every request**, so changing the scale changes the read, and nothing is ever invented: no canvas mounted → `501`, no subject declared → `404`, no identity → `401`, an ambiguous subject (two nodes sharing a name) → `409` — never "starting from nowhere". The framework does not know the interface's implementation: it declares the `CanvasState` contract (`scale_of`, `subject_of`) and the application implements it, so the interface can grow (faces, panels, a richer subject) without the graph read changing. `cargo run --features obrain --example canvas_inference` walks the five steps on the real router.
- **Granular rights are now applied PER REQUEST.** Declaring `graph.policy` arms both halves: the policy decides *who may read the graph* (403 otherwise), and a scope resolver derived from the caller's **materialised IAM decision** decides *what that reader sees* — label by label, relation type by relation type, scale by scale. The identity mapping is the **authorisation middleware's own**, never a second one (two mappings would give one person two authorisations). The default is refusal: no context, no decision, or an unreadable decision all yield an empty scope. **Masking does not leak**: a node hidden by its label is **counted**; a relation whose type is unreadable is **neither traversed nor counted** (its number would describe a structure outside the scope — the reader is told only that some exist); and a node's child count goes through the scope, so a parent never announces what it hides. Wire your own with `GraphState::with_scope_resolver`, or use `IamScopeResolver` with the application's mapping.
- **The interface's scales become a rights vocabulary.** A Canvas describes what it shows as a scale of descent — `cosmos`, `monde`, `groupe`, `noeud` — and the framework now speaks the same language instead of inventing a second one: `echelle:read:groupe` (alias `scale`, with `monde`/`world`, `groupe`/`group`, `noeud`/`node`). **A scale right is a CAP**: `echelle:read:groupe` grants cosmos, monde and groupe — not the detail of a node — so one grants *how far* a principal may descend rather than an isolated step. `Scale::descent()` is the single place that turns an intention into a depth and a per-level cap. `GET /graph/hierarchy/{id}?echelle=groupe` drives the read directly; an unknown scale is **refused with the list of valid ones**, never silently defaulted. The scales are published both in the inference manifest and in `iam.vocabulary`.
- **Granular rights over what knowledge WEAVES.** Permissions are now structured — `famille:action[:cible]` — so a principal can be granted exactly what it needs: `node:read:Page` (one label), `edge:read:CITES` (one relation type), **`edge:create:CITES`** (the right to *weave* that relation), `space:use:lab`, `node:*:Page` (every action of a family on one label), down to `*` for compatibility. `this::storage::permission` carries the grammar, a `ReadScope` built from an IAM decision's permissions, and the matching rule: **weaving is granted separately from reading** (`edge:read:CITES` lets you read relations, not create them), **a permission without a target does not cover a targeted request** (`node:read` does not grant `node:read:Page`), and **what is not recognised grants nothing** (`node:read:` is refused, never widened).
  - The **multi-scale view** and the **relief** honour a read scope: only nodes whose label is readable appear, a relation whose type is not readable is **not even traversed**, and only readable labels and edge types are published. What is masked is **counted** (`hidden`, `hidden_labels`, `hidden_edge_types`) and explained in a note — the masking is visible, never inferred, and a reader always knows something was withheld and how much.
  - The **vocabulary is published** with the IAM contract (`GET /graph → iam.vocabulary` and `iam.matching`): a consumer does not have to read the framework's source to know how to write a granular right.
  - HONEST SCOPE: the filtering is implemented and tested at the library level (`describe_scoped`, `describe_store_scoped`); **the HTTP handler does not yet resolve the caller's scope**, so scoping is not automatic per request. That is the next step, stated in `docs/droits-granulaires.md`.
- **An inference engine can read the base UNDER IAM.** The reads an inference engine actually uses — the relief, the multi-scale view, the identity contracts — used to **abstain** (no entity route, so no policy attached, only the authentication layer). Declaring `graph.policy` in `config/server.yaml` (e.g. `perm:graph:read`) makes them **judged like any other route**: a caller without the permission gets **403**, and a `perm:` policy is settled by the **materialised IAM decision** — the same indexed path as the rest of the application. Without the setting nothing changes: the relief stays descriptive and public.
- **The relief publishes the inference manifest** (`GET /graph → inference`): how to authenticate, the identity mapping, the reads in the order one discovers them — each with what it returns and **why** to call it — the bounds that apply (`depth` ≤ 32, `limit` ≤ 1000, `total`/`truncated` per level, cycles signalled), the authorization regime, and the calling rules (never enumerate the whole graph; stop when `children` is 0 or `truncated` is true). A model reads the protocol instead of guessing it.
- **The relief now publishes the SHAPE of the store**, not only the engine's capabilities: node and edge totals, every label with its node count (most populated first), every edge type with its count, the property-key catalogue, and the declared indexes — all **introspected** from the live database (`all_labels`, `node_count_by_label`, `edge_counts_by_type`, `all_property_keys`, `list_indexes`), never from a hand-kept list. What a backend cannot introspect is published **empty**, never estimated. `/graph/hierarchy/{id}` is also listed in the published surface map.
- **Multi-scale view (`GET /graph/hierarchy/{id}`)** — see the subgroups of subgroups of subgroups, one bounded level at a time. Each call takes `depth` and a per-level `limit` (clamped to 32 and 1000), publishes `children` for every node shown (so you know what is below without loading it), `total` and `truncated` per level (a cut is never silent), and a `drill_down` address to continue from any node. Cycles are **reported, never followed**: a self-referencing graph cannot make the view loop. Traversal is by **adjacency**, filtered by containment edge type — the cost follows what is *shown*, not the size of the database, and only displayed nodes are descended. `?format=outline` renders the same view as indented text — the form a model reads best — with the address to ask for more at every unfinished branch: that is how an inference engine walks the graph step by step. See `docs/multi-echelle.md`.
- **PowerDNS delegation and a domain/exposure harness.** The exposure chain now runs end to end: the declaration serves **DNS** (PowerDNS), **TLS/routing** (Caddy) and **the application** (this-rs), from ONE list — `domains.sites`.
  - `this::dns` — a **pure reconcile plan** (creates / updates / deletes / untouched) that touches **only A, AAAA and CNAME** records of the declared hosts, inside the declared zone. Never MX/TXT/NS/SRV: a framework reconciling "its" records must not be able to erase a domain's mail. Deletion requires `prune: true`; by default an unmanaged leftover is *reported*, not removed. `plan` is a pure function: it is reviewable and testable without a network.
  - `this::dns::powerdns` (feature `powerdns`, reusing the existing optional `reqwest`) — reads a zone, applies a plan (`REPLACE`/`DELETE` rrsets), rectifies, and creates a zone **only** when nameservers are given and the zone is absent (never recreating an existing one). The API key is read from the environment named by `api_key_env`, **never** from the versioned config, and never appears in a log or an error. A refused change is an **error**, never a silent success.
  - `examples/domain_harness.rs` — the micro-harness: read the declaration, print the `Caddyfile` and the desired DNS records (no network); `--plan-dns` to compute the gap against a live server; `--apply-dns` to write it. `--json` for a machine.
- **Exposure configuration: CORS, served domains, and Caddyfile delegation** (`config/server.yaml`, `ServerBuilder::with_server_config_file` / `with_cors` / `with_domains` / `delegate_to_caddy`). Nothing is enabled by default: no CORS layer, no domain guard, no proxy description — the framework does not invent a deployment's domains. See `docs/domaines-cors-caddy.md`.
  - **Domains**: a closed `allowed` list (any other `Host` is refused **421**), one-level `*.` wildcards, `trust_forwarded_host` for a trusted proxy, and a domain can designate the **tenant** (`tenants`, `subdomain_base`) — the domain now takes precedence over the token's claims, so a token from another tenant cannot change tenant by assertion.
  - **CORS**: closed origin list, methods/headers/expose/credentials/max-age; a preflight passes **without a token** because the CORS layer is the outermost one (verified: `a_preflight_passes_without_a_token_even_when_authentication_is_installed`). Impossible configurations (no origin while enabled, `*` with credentials) fail at **build time**.
  - **Caddyfile delegation**: `host.caddyfile()` and `cargo run --example caddyfile -- config/server.yaml` render a `Caddyfile` **from the same configuration** (one site block per served host, upstream, ACME email, `tls internal|off`, security headers, `extra_directives` escape hatch). This is a description the operator applies, not automation: this-rs does not drive Caddy, and the file says who sets CORS (the application, so two layers never contradict each other).
  - `ServerHost::exposure()` publishes **counts and facts, never the lists**: an operator who wants the values reads their configuration.
- **Fixed (behaviour, high impact): the policies were evaluated BEFORE authentication.** In axum the last layer applied is the outermost, and the authorization layer was applied last — so it ran first, saw `Anonymous`, and refused every non-public route to a caller holding a valid token. Fail-closed, so not a leak, but an application that worked accused its own policies. Verified by `tests/chain_order.rs` (an authenticated caller was 403) and fixed: application order is now policies → tenant → auth → domain → CORS, i.e. execution CORS → domain → auth → tenant → policies.
- **Fixed: `CorsConfig`'s programmatic `Default` differed from its YAML default** (empty method/header lists in code, usual lists in YAML) — two defaults for one type. A test now pins them equal.

- **Adoption by an existing project** — the framework now has a documented, tested migration path (see `docs/adoption-projet-existant.md`): branch the store, **observe** the traffic, make the IAM native to your own identities, then arm.
  - `ServerBuilder::authorization_report_only()` — denials are computed, logged and **published in the response** (`x-this-rs-authz: observed-deny` plus `x-this-rs-authz-policy` / `x-this-rs-authz-scope`) but nothing is blocked. This is how a running service adopts policy enforcement without being broken by it.
  - `ServerBuilder::with_principal_mapping(...)` — the application supplies `AuthContext -> (principal, scope)`, so materialised IAM decisions apply to **its** identity model (`account:…`/`org:…`, API key/project, subject/workspace) instead of this-rs's. Without a mapping a foreign identity is **refused, not guessed** (fail-closed, measured).
  - `with_obrain_store()` is now genuinely one call: if no `LinkService` is provided, the obrain link service is attached automatically — plugging a store no longer fails on `LinkService is required`, a requirement unrelated to what the caller asked for.
  - `Module::get_entity_fetcher` / `get_entity_creator` default to `None` (they exist only for the GraphQL and link-by-id surfaces). They were mandatory, which forced every module — and every project adopting this-rs — to write two empty methods just to compile.
- **Engine-agnostic entity identity** (`obrain` feature, `this::core::identity` + `this::storage::obrain_identity`) — the *same entity whatever the engine* wrote it: the `_uuid`/`_data` convention first, then derived identity (uuid v8) for stores with flat properties. Measured on real bases: **0 resolved by convention / 39 by derived identity** on aletheia's `entity.obrain`, **1,553,071** on the Linux kernel graph. IDs are recomputable by a third party (`canonical_bytes_hex`), and `tests/identity_conformance.rs` locks the non-regression: a store written by this-rs yields **exactly** the same identifiers as before.
- **Write fencing and epochs** (`this::storage::writer_lease`) — a second writer is **refused**, including *in the same process* (obrain returns an existing lock part, so two `ObrainDB::open()` of one directory both succeed). Checked at operation **entry**, not at commit: obrain writes the WAL before the mmap mutation. A stale writer can no longer write but can still read; the epoch only ever grows. Frame format frozen by test (128 bytes, `THISLSE1`, CRC32).
- **Durable ordered journal** (`this::events::log_obrain`) — `EventLog` over obrain's journal zone: re-sorted and de-duplicated on read (the engine returns *physical* order), idempotent by `seq`, durable across reopen, per-consumer positions, replicas carrying their source positions.
- **Policy enforcement, armed by default** (`this::server::middleware::authorization`) — declared `auth:` policies are now **applied**. Route → entity → operation → policy resolution, fail-closed (an unreadable policy denies), abstention on unknown routes (never an invented policy), `403` on refusal with `{scope, policy, origin, reason}`. Opt out explicitly with `ServerBuilder::without_authorization()` (logged as a warning). **Breaking for deployments that relied on open access** — which is the point: the default must be safe.
- **Materialised IAM decisions** (`this::storage::iam`) — the decision is an indexed property node per (principal, scope): **7.96 µs** against 115.25 µs by traversal (**×14**), batched writes **×20** cheaper than one commit per principal. Policies spelled `perm:<permission>` are answered by that decision, composed with the existing vocabulary.
- **Turn-key obrain attachment** — `ServerBuilder::with_obrain_store(store)`: one call wires the relief (`GET /graph`), identity, the IAM plan, policy enforcement and — on a writable store — the write lease. Fencing is **fail-closed at construction**: if the lease cannot be taken, `build_host()` fails with the shard named and the escape hatch (`without_write_fencing()`). A read-only store never fences.
- **`GraphBackend` — the interface switch** (`this::storage::GraphBackend`) — one object-safe trait implemented by **both** `obrain_engine::ObrainDB` and `ObrainStore`, so a consumer's graph code runs unchanged on either (`pages(store.db())` / `pages(&obrain_store)`) and gains identity, IAM, fencing and journal by switching implementation.
- **Self-describing relief** — `GET /graph` publishes identity, lease, journal and IAM state, and **says what is missing** ("fencing NOT armed", "no transport") instead of looking complete; `GET /graph/identity` publishes the identity chain and a bounded `?counts=true`.
- **Measured latency contract** (`examples/latency_contract`) — in-process **230 ns** (hot lease check) to **5.77 µs** (IAM decision); HTTP **63.75 µs** to **184.94 µs**; journal append **2.90 ms** (durability, not a hot path).
- **`this-vite` frontend hosting** (`frontend` feature, `this::server::frontend`) — the API process can serve the project SPA itself, reusing this-vite serving rules (statics/ETag/304/MIME/SPA fallback) for both dev and embedded production assets; dev mode adds the this-vite hot-reload loop, browser capture and the `/__dev` AI command bridge (`DevState`), activated via `SERVE_FRONTEND`/`THIS_*` env vars (`attach_from_env`). **Cache guarantee: zero-stale** — hashed assets (`/assets/`, `/s/`) are immutable (1 yr); all other files revalidate on every request (`max-age=0, must-revalidate`), with ETag/304 avoiding payload when unchanged. Disk mode uses `mtime+size` ETags, embedded mode (rust-embed) uses FNV-1a content hashing — a changed file always produces a new ETag. 12 tests lock the cache contract. **Renommage `vite-rs` → `this-vite`** : le crate s'appelle désormais `this-vite` (0.0.1, publié sur crates.io) et le code s'écrit `this_vite::`. C'est un changement **cassant** pour qui active la feature `frontend` : l'ancien nom `vite-rs` n'existe plus comme dépendance.
- **Obrain engine re-coupled to this-rs/obrain (banc-obrain) checkout** — the durable cognitive graph engine (substrate + `EveryCommit` fsync WAL); `delete_by_entity` now ends in a WAL commit, and reopen-persistence tests cover data, links, search, post-reopen mutations and batch deletes.

### Fixed
- **`solve_constraints` : une requête acceptée pouvait épuiser la mémoire de l'hôte** (`this-inert-generator`, `constraints`). Un compteur séquentiel s'écrit en `n × k` cellules, avant que le budget de recherche commence : `at_most 1000` sur 4 000 faits prenait plus de 1,5 Go, `at_least 2000` avec `minimize` abattait le processus. Un grand compte est désormais écrit par moitiés, ou additionné par la recherche elle-même au-delà de 60 000 littéraux écrits, l'objectif partage un seul compteur entre toutes ses bornes, et une requête encore trop grande est refusée **avant** d'être écrite, en nommant ce qui pèse le plus. Effet de bord utile : l'optimisation repart de la valeur la moins chère de chaque littéral et trouve de meilleures solutions à budget égal.
- **`solve_constraints` : onze choix tous différents pour dix valeurs répondaient `UNKNOWN`.** L'argument d'appariement ne passait que par le vérificateur du Harnais, borné à 96 variables. Au-delà, il est mené sur la requête elle-même et son certificat (des choix distincts, moins de valeurs qu'eux) est recompté à part : `hall-count` dans la réponse structurée.
- **`solve_constraints` : « NO OTHER SOLUTION, proved » était faux avec un objectif.** Les autres solutions ne sont cherchées que parmi les aussi bonnes. La réponse dit maintenant `NO OTHER SOLUTION AS GOOD` et porte `no_other.cost_at_most`, sauf si la preuve n'a pas eu besoin de la borne.
- **`cognitive_entry::Ledger::effets` revenait à zéro après un rejeu refusé** : chaque commande écrasait le compte au lieu de s'y ajouter.
- **Un lien est le même depuis ses deux bouts** (routes de liens REST). `POST /{cible}/{id}/{route retour}/{source}` enregistrait le lien **à l'envers** en répondant 201, et la fiche de départ ne le montrait pas ; `PUT` et `DELETE` par la route retour répondaient 404 sur un lien qui existe. Les trois suivent maintenant le sens déclaré, comme la lecture et la création d'une entité liée. Un lien introuvable répond `this.entity.not_found` aussi au `PUT` (c'était `this.transport.not_found`). **À vérifier chez soi** : des liens posés par une route retour avant ce correctif sont à l'envers dans la base.
- **Une page de liens ne lit que les entités de la page.** Toutes les entités liées étaient lues une par une avant de couper : 1 000 liens, 1 000 lectures pour en montrer 20. Le filtre, le tri et la coupe passent d'abord ; seule une requête qui regarde un champ d'une entité liée (`target.amount`) les lit toutes. L'ordre est dit, du plus récent au plus ancien : `InMemoryLinkService` n'en promettait aucun, et deux pages pouvaient montrer le même lien.
- **`sort` et les comparaisons de `filter` valent pour les liens**, comme le guide le promettait. `sort` était ignoré sans le dire, et `{"target.amount>": 100}` rendait une liste vide. Les listes de liens passent par le moteur de requête des autres listes ; un tri illisible est une erreur 400.
- **Un chemin imbriqué suit le lien que sa route nomme.** En remontant un lien, le type du lien était passé à la place du type de l'entité, que les magasins ignorent : tout lien vers la même entité convenait. `/cars/{id}/owners/{conducteur}/…` passait donc pour un simple conducteur, et une liste atteinte par une route retour mêlait des liens d'autres types. Un identifiant nul au milieu du chemin n'est plus sauté. `direction` y dit `Forward` ou `Reverse`, plus `Some(Forward)`.
- **Un chemin imbriqué ne fait plus semblant d'écrire.** Le repli du routeur répondait à toute méthode par une lecture : `DELETE /users/{id}/cars/{id}/garages/{id}` rendait 200 avec le lien, sans rien supprimer. Hors `GET` et `HEAD`, la réponse est 405. `handle_nested_path_post`, qui n'est monté par aucun routeur, rattachait la nouvelle entité à l'identifiant nul : il la rattache à l'avant-dernière du chemin, dans le bon sens.
- **Dix-huit familles du pont d'appareil étaient mortes dans le binaire** (`tauri-plugin-this-device`). `famillesLiees` listait des `#selector(...)` « pour forcer l'éditeur de liens » : un `#selector` produit une **chaîne**, pas une référence au symbole, donc le dead-strip retirait chaque objet de famille et le pont répondait `No command captureStatus found for plugin this-device`. Caméra, contacts, photothèque, fichiers, calendrier, HealthKit, Face ID, parole, NFC, réseau local, activité motrice, notifications, Live Activity, presse-papiers, localisation, état système : injoignables. Mesuré sur un iPhone 16 Pro. Chaque fichier de famille porte désormais une `final class Famille<Nom>` vide, référencée par `ThisDevicePlugin.famillesAncrees` (référencer une classe garde l'objet qui la définit), la liste est lue par `listCommands` — un vrai usage, donc l'optimiseur ne peut pas la retirer, et `commands()` cesse d'échouer — et trois règles de `tests/swift_parity.rs` empêchent le défaut de revenir.
- **Vingt arguments requis par le décodeur natif manquaient au pont** (`this-platform`, `tauri-plugin-this-device`) : `notificationsPost` (id, title, body), `notificationsCancel` (id), `notificationsSchedule` (id, in_ms), `calendarCreateEvent` (start_ms, end_ms), `filesWrite` (data_base64), `speechTranscribeFile` (locale, max_seconds), `localNetworkResolve` (service_type), `bluetoothWrite` (characteristic, data_base64), `faceIdConfirm` (reason)… Le décodeur Swift est strict, et le pont traduisait son échec en `internal` : un code qui accuse le pont alors qu'un argument manquait, et que l'appelant ne pouvait pas deviner. Mesuré sur un iPhone (`Key 'reason' not found`). Ce qui n'a pas de défaut honnête reste **nommé, jamais inventé** (un `reason` de Face ID s'affiche à la personne ; un identifiant de notification ne se devine pas, la réponse ne le rend pas) ; ce que l'appareil seul sait devient facultatif côté natif (`locale` → `Locale.current`). `tests/args_parity.rs` lit les `.swift` réels, extrait de chaque `Decodable` les clés non optionnelles sans défaut et exige que chacune soit remplie ou nommée.
- **Les mutations de lien que le schéma GraphQL publie font ce qu'il annonce** (`link{Cible}To{Source}`, `unlink{Cible}From{Source}`). Elles étaient lues dans l'autre sens : `linkInvoiceToOrder` échouait (« No link configuration found for invoice -> order »), sauf avec `linkType`, où le lien était enregistré **à l'envers** et sous la politique de l'entité au lieu de celle du lien (**contournement** d'un `create` ou d'un `delete` déclaré sur le lien). `sourceId` est l'entité nommée en premier et `targetId` la seconde, comme le guide le montre ; le lien garde son sens déclaré. Les noms dans le sens du lien (`linkOrderToInvoice`), que les essais utilisaient et que le schéma ne publie pas, restent acceptés. Un nom d'entité qui contient `To` ou `From` (`Tool`, `Token`) ne casse plus la lecture. **Plus strict** : un `linkType` qui ne joint pas les deux entités nommées est refusé au lieu d'être enregistré. **À vérifier chez soi** : les liens posés par ces mutations avec `linkType` sont à l'envers dans la base.
- **`faceIdStatus` ne rendait pas le champ que le pont lit.** Il répondait `{"kind":"face_id_biometry","biometry":…}` ; `perform` ne lit que `state`, donc `Request::Status { FaceId }` répondait toujours `unsupported` — sur un iPhone 16 Pro Max, qui a un Face ID. Il rend maintenant `state` **et** `biometry`, et `tests/swift_parity.rs` exige, pour chaque méthode que `status_method` nomme, qu'elle écrive `state` (ou construise une réponse typée dont le champ s'appelle `state`, ou délègue à un lecteur qui rend un `Reply`).
- **Les Live Activities exigeaient ce que le contrat ne réclamait pas.** `LiveActivityArgs` déclare tous ses champs facultatifs, mais le natif refuse sans `titre` (`titre_absent`) et sans `id` (`id_absent`) : `missing_args` ne nommait rien, et un `liveActivityUpdate {id}` nu faisait un aller-retour pour rien. `liveActivityStart` → `titre`, `liveActivityUpdate` → `id` + `titre`, `liveActivityEnd` → `id`.
- **La borne basse du paquet iOS était fausse** : `.iOS(.v15)`, et non 14. Les objets du crate Rust sont compilés pour iOS 15.0 ; un hôte qui annonce 14.0 se lie en 14.0 et le lieur le dit. En pratique, à 14.0 le binaire embarque `libswift_Concurrency.dylib` (concurrence rétro-déployée) sans `libswiftCore.dylib` et **meurt au lancement** sur un iPhone réel — mesuré, en debug comme en release.
- **`clipboardRead` est une méthode interactive depuis iOS 16** : `UIPasteboard` affiche la demande de collage. Mesuré à 6 ms sur iOS 18.6 et 10 002 ms (délai du pont) sur les simulateurs iOS 26. Le banc la classait lecture et laissait donc une boîte de dialogue sur l'écran de quelqu'un à chaque balayage.

- **Le harnais ne se bloquait plus en silence, et la boucle tient ses propres bornes** (`this-agent`, `this-harness`). Changements additifs : aucune API ni aucun champ filaire renommé.
  - Le harnais tient sa place avec une garde. Une future de `send()` lâchée en cours de run (écran démonté, page suspendue) le laissait définitivement occupé : plus aucun envoi ne partait, sans erreur. La garde rend la place, et l'arrêt se dit (`Stop::Interrupted`, qui existait mais n'était produit par personne).
  - Le puits d'événements est réentrant. Un rappel qui réagissait à `Stopped` en réutilisant la poignée (`enqueue`) paniquait en `RefCell already borrowed` ; il passe maintenant par une file d'émission.
  - Le budget de temps compte les tours du modèle, plus seulement les outils. Mesuré : 10 ms de budget laissaient partir 40 appels de 20 ms avant que le plafond de tours n'arrête tout. `Limits::default()` borne donc vraiment 15 minutes.
  - La boucle tient sa propre ceinture. Une `Policy` branchée qui rendait toujours `Continue` n'était arrêtée par rien, car `max_tours` vivait dans la politique par défaut ; la boucle applique désormais `max_tours` et le budget elle-même.
  - L'annulation atteint les outils. `Toolbox::call_with_cancel` (méthode par défaut : aucune rupture pour les implémentations existantes) permet à un outil qui attend de s'arrêter ; le harnais l'appelle.
  - Le code d'une panne dans `Event::Stopped` vient de `Code::as_str()`, la même source que serde ; sinon la même chose avait deux noms sur le fil.
- **Compiled output was tracked.** `.gitignore` only carried `/target/`, a pattern anchored at the repository root, so `crates/this-client-web/target/` was never matched. 554 of the 1 006 tracked files were build artifacts. The pattern is now `target/` and the files left the index; a build no longer re-adds anything.

- **Une entité ne peut plus s'approprier une route du framework.** `ModuleDescriptor::check`
  refusait un pluriel vide ou dupliqué, mais pas un pluriel déjà servi à la racine :
  `RESERVED_ROUTE_SEGMENTS` (`crates/this-descriptor/src/check.rs`) nomme les neuf segments que
  le framework occupe (`_this`, `auth`, `events`, `graph`, `health`, `healthz`, `notifications`,
  `tenants`, `ui`) et `check` les refuse avec `this.descriptor.reserved_plural`. Avant, une entité
  dont le pluriel valait `graph` ou `health` faisait **paniquer axum au montage** (deux routes
  identiques, même méthode) au lieu de produire un `ContractError` ; `ui`, `events`, `tenants` et
  `notifications` ne paniquaient pas mais **masquaient** en silence la route du framework
  (`/events/stream` l'emportant sur `/events/{id}`). Le refus arrive au build, avec le chemin de
  l'entité fautive. Un hôte qui ajoute une route racine doit inscrire son segment dans la même
  livraison — les routes ajoutées sous `/_this` n'ont rien à déclarer.
  **Portée du changement** : un module qui déclarait `graph` ou `health` ne démarrait déjà pas
  (panic au montage) ; la seule régression possible est un module qui déclarait `ui`, `events`,
  `tenants` ou `notifications` et « fonctionnait » en masquant une route du framework — il est
  désormais refusé au build. Aucun module du dépôt n'est dans ce cas.
- **Le pont Leptos est vérifié sur sa cible.** La CI contrôlait `this-descriptor` en wasm32 avec
  `--features yaml,pattern` seulement ; la feature `leptos` (donc `impl FromServerFnError`,
  `server_fn`) n'y passait jamais, alors que le CHANGELOG annonçait « y compris en wasm32 ».
  `ci.yml` ajoute `cargo check --target wasm32-unknown-unknown --features leptos`. Vérifié
  localement : compile, sans avertissement (deux imports de `lock.rs` réservés au lecteur YAML
  sont désormais sous `#[cfg(feature = "yaml")]`, ce qui supprime le bruit sur les builds sans
  `yaml`).

- **Les deux trous du contrat d'entité relevés par l'atlas : `service_from_host` en `unimplemented!`, et `impl_entity_multi_tenant!` qui n'active rien.** (`src/entities/macros.rs`)
  - **`service_from_host` : une panique devient un refus qui dit quoi écrire.** Les deux macros (`impl_data_entity!`, `impl_link_entity!`) engendraient `unimplemented!("service_from_host must be implemented by user")` : un processus qui meurt sans laisser de trace exploitable, alors que la signature **promet** un `Result`. Elles rendent désormais une erreur qui **nomme le type** fautif et le geste à écrire (`impl Entity for X`, ou aucun service par entité — `type Service = ()`). Le framework n'appelle jamais cette fonction (aucun site d'appel hors tests) : c'est l'application qui la lit, et elle lit mieux une erreur qu'un `panic`. Deux tests la verrouillent, pour l'entité **et** pour le lien.
  - **`impl_entity_multi_tenant!` promettait ce qu'elle ne peut pas tenir.** Sa documentation affirmait « ajoute un override de `Entity::tenant_id()` » : c'est **faux** (un `impl` de trait séparé n'existe pas en Rust stable, et le `impl Entity` appartient à `impl_data_entity!`), et le commentaire intérieur du code le disait déjà — la doc, elle, mentait. La macro lit le champ, rien de plus ; le **framework** lit le trait, dont le défaut est `None`. La documentation dit maintenant exactement cela, avec l'override à écrire, et un test **consigne l'écart** (`test_multi_tenant_macro_lit_le_champ_mais_pas_le_trait`) : il tombera le jour où la macro câblera réellement le trait — c'est la doc qu'il faudra réécrire alors, pas le test qu'il faudra faire taire.
  - Au passage, une imprécision de ma propre entrée sur `deleted_at` est corrigée : le **geste** de suppression douce existe (`soft_delete()` / `restore()` sur les entités engendrées par macro) — c'est la couche de données qui ne filtre rien (`delete` est un DELETE dur).
- **`deleted_at` : le contrat n'était pas « faux », il était INCONNU — et le voici mesuré, verrouillé pour les neuf backends.** L'atlas relevait « écrit mais jamais filtré, et `delete` est un DELETE dur ». Vrai, et pire que ça : **trois backends nomment la colonne** (postgres, mysql, dynamodb), **six ne la nomment jamais** (lmdb, mongodb, neo4j, scylladb, obrain…) — pour ceux-là, le champ ne survit que si leur sérialisation le transporte. Autrement dit, personne ne savait si la même requête rendait le même résultat selon le moteur.
  - Le banc partagé porte désormais le contrat : `test_soft_deleted_entity_is_still_listed_the_current_contract` (`tests/storage_harness/data_service_tests.rs`) — `deleted_at` est **persisté et rendu**, et `get`/`list` **ne le filtrent pas**. Le framework ne supprime jamais en douceur (`delete` est dur) : `deleted_at` est une convention de l'**application**, informative, et cacher ce qui est marqué revient à l'appelant (`Entity::is_deleted`). Le contrat des neuf backends est écrit noir sur blanc dans `Entity::deleted_at` (`src/core/entity.rs`).
  - **Ce test n'est pas un blanc-seing, c'est un garde** : il fait tomber tout backend qui se mettrait à filtrer **seul**. Pour de vraies suppressions douces, il faut **retourner ce test** et changer les backends **ensemble** — décision qui appartient au produit, pas à un correctif glissé.
  - **Ce qui a été mesuré, et ce qui ne l'a pas été** : in-memory, lmdb et obrain (les trois backends qui tournent **sans Docker**) passent ; postgres, mysql, mongodb, neo4j, dynamodb et scylladb **n'ont pas pu être exercés ici** (pas de Docker dans cet environnement). Le test est justement la garde qui le dira à leur prochaine exécution — et il nomme ce qu'il vérifie.
- **Le flux d'événements gRPC était fail-OPEN : une requête sans portée recevait les événements de TOUS les locataires.** `extract_tenant_id` rendait `Option<Uuid>` : l'`AuthContext` d'abord (qu'aucun interceptor ne pose côté gRPC), puis l'en-tête `x-tenant-id`. Et `None` n'était **pas** un refus : la garde de filtrage (`if let Some(conn_tenant) = tenant_id && …`) ne s'appliquait simplement pas, si bien que le flux non scopé voyait tout — pour qui savait ouvrir un canal HTTP/2. L'atlas le disait « fail-closed lu dans le code, exercé par aucun test » ; il n'était, en vérité, **pas appliqué du tout**. La portée est désormais décidée **avant** d'ouvrir quoi que ce soit (`portee_du_flux`, `src/server/exposure/grpc/event_service.rs`), et l'absence de portée est un `PermissionDenied` qui nomme la raison **et** le remède.
  - Une identité avec locataire scope le flux, et elle **prime** sur l'en-tête — un client ne choisit pas son locataire quand un jeton en désigne un. Un `Admin` authentifié (sans locataire) voit tout, **explicitement** : c'est toute la différence entre « tout le monde voit tout » et « l'administrateur voit tout ». L'en-tête `x-tenant-id` bien formé reste le geste déclaré ; mal formé, il ne vaut rien (donc refus, jamais « tout »).
  - Le refus est jugé **avant** la disponibilité de l'`EventBus` : un serveur mal configuré ne doit pas faire passer un refus pour une panne, sinon on apprend à relire les refus comme des incidents.
  - **Exercé, pas seulement écrit** : six tests unitaires sur la résolution (dont « anonyme sans en-tête → refus », « l'identité prime sur l'en-tête », « en-tête mal formé → refus »), un test au niveau du **service** (le refus est câblé, et il précède la vérification du bus), et un test d'**intégration sur un serveur gRPC réel** (`un_flux_d_evenements_sans_portee_est_refuse`, `tests/grpc_integration.rs` — 27/27). Trois tests existants qui s'abonnaient **sans portée** mesuraient le comportement fail-open : ils présentent maintenant une identité (utilisateur pour un flux scopé, administrateur pour le « tout »), et le disent.
  - **Ce qui reste ouvert, et qui est écrit au point qui décide** : l'en-tête `x-tenant-id` est un **choix du client**, pas une preuve — le middleware HTTP (`server/middleware/tenant.rs`) lui accorde la même confiance **et la lui accorde avant l'identité**, sans jamais confronter la valeur réclamée au jeton. Un utilisateur du locataire A peut donc y désigner le locataire B. Le fermer demande de trancher une politique d'ensemble (en-tête honoré seulement pour un administrateur, ou seulement derrière une option déclarée) : le constat est posé dans `tenant.rs`, pas glissé sous le tapis.
- **`LinkAuthConfig` — la politique par TYPE DE LIEN — était déclarée, documentée, testée… et appliquée par PERSONNE.** Elle permet d'écrire « lire les factures d'une commande » là où l'entité ne sait dire que « lire les commandes » ; la décision se prenait pourtant sur la **forme du chemin**, avec l'`EntityAuthConfig` de l'entité source. `AppState::get_link_auth_policy` calculait bien la politique par opération… et n'avait **aucun appelant de production**. Une politique déclarée et jamais appliquée est pire qu'une politique absente : elle donne l'assurance d'un réglage qui n'a pas eu lieu. Le middleware consulte désormais le type de lien **avant** l'entité source, quand le chemin nomme une route de lien déclarée (`declared_link_policy`, `src/server/middleware/authorization.rs`).
  - La résolution est celle du **routeur lui-même** (`LinkRouteRegistry` : le couple `(type d'entité, nom de route)`, dans un sens ou dans l'autre) — donc on ne devine rien, et une route de lien déclarée pour **une autre entité source** ne décide pas ici. Le `3ᵉ` segment n'est lu comme nom de route que pour les opérations de lien : `POST /{entité}/{id}/{cible}` crée une entité liée, son `3ᵉ` segment est un pluriel d'entité.
  - **Sans `auth` sur le lien, rien ne change** : la politique de l'entité reste seule, puis le défaut du framework. C'est ce qui rend ce correctif sans effet de bord sur les configurations existantes — et un test le verrouille (`sans_auth_sur_le_lien_la_politique_de_l_entite_reste_seule`), comme il verrouille qu'une politique de lien **ne déborde pas** sur les autres routes de la même entité.
  - La traduction « opération → politique » n'existe plus qu'à **un** endroit (`LinkAuthConfig::policy_for`), et `AppState::get_link_auth_policy` y délègue. Au passage, une opération **hors vocabulaire** rendait `"authenticated"` — une politique **inventée**, indistinguable d'un `authenticated` délibéré ; elle rend maintenant `None` (le test qui affirmait l'ancien contrat a été corrigé avec sa raison).
  - Ce qui **reste** non couvert, et qui est dit ici plutôt que tu : `LinkAuthConfig::get` vise « obtenir un lien par identifiant » (`GET /links/{id}`), une route qui **ne porte pas le type de lien** dans son chemin — aucune politique par type n'y est donc résoluble. Six tests verrouillent l'ensemble dans `authorization.rs`.
- **Le schéma Postgres n'était appliqué par AUCUN code de production.** Les deux migrations (`migrations/001_create_entities.up.sql`, `002_create_links.up.sql`) vivaient dans le dépôt comme un **document** : le seul `sqlx::migrate!` du dépôt était dans un test (`tests/postgres_tests.rs`), pendant que MySQL et ScyllaDB réécrivaient le même schéma en dur, chacun de son côté. Autrement dit, trois définitions du même contrat et **aucun lien entre elles** : la première divergence se serait découverte en production, une colonne absente à la fois. Le paquet fournit désormais **le geste**, comme il le faisait déjà pour MySQL et ScyllaDB — `this::storage::postgres::ensure_schema(&pool)` — avec le même nom, le même contrat (idempotent, rejouable à chaque démarrage) et le même refus du silence : l'échec est **rendu**, pas journalisé, parce qu'une base au schéma incomplet doit arrêter le démarrage plutôt que produire des requêtes qui échouent une par une. **Rien n'est créé au démarrage pour autant** : ouvrir une base est une décision d'application, la modifier en est une seconde, et un framework qui migre la base de son hôte lui retire cette décision. Voir [`docs/schema-et-migrations.md`](docs/schema-et-migrations.md).
  - `tests/postgres_tests.rs` passe désormais par **le geste du paquet** et non par un `sqlx::migrate!` recopié : recopier mesurait le SQL, pas le code qui l'applique.
  - **`tests/schema_migrations.rs` (neuf) tient le lien sans Docker** — donc dans n'importe quelle CI : toute colonne écrite par `postgres.rs` existe dans les migrations ; MySQL déclare les mêmes colonnes que la référence Postgres ; toute colonne écrite par `mysql.rs` existe dans son DDL. Ces tests **nomment ce qu'ils ne couvrent pas** : les types ne sont pas comparés (`UUID` contre `CHAR(36)`, `JSONB` contre `JSON`), et ScyllaDB n'est pas aligné — son DDL ne porte ni `tenant_id` ni `deleted_at`, donc ni confinement par locataire ni effacement doux. Cet écart est **consigné par un test qui tombera le jour où il sera comblé**, pour forcer la mise à jour au lieu de laisser une exception silencieuse.
- **Le portail de poussée (`clippy --lib --tests --all-features -D warnings`) refusait l'arbre : sept constats.** Le pre-push lance `cargo fmt --check` ET ce clippy : un arbre qui ne les passe pas **n'est pas poussable**, et un correctif qui ne peut pas partir ne vaut pas mieux qu'un correctif absent. `cargo fmt` a d'abord été repassé (17 emplacements, 7 fichiers), puis les sept constats traités — dont deux qui n'étaient pas de la forme mais du **sens** :
  - `storage/permission.rs` : la règle « `held == "*"` couvre la demande » liait `wanted` sans jamais le lire. La corriger en `Some(_)` **changeait la règle** — une permission sans cible aurait cessé de couvrir une demande sans cible ; le test `the_allocating_and_allocating_free_paths_agree` l'a refusé, et c'est lui qui a raison. Le motif est `_`, et la raison est écrite sur place.
  - `core/auth/sts.rs` + `bin/this-gateway.rs` : `set_annuaire` pose l'annuaire **une fois** et rend `false` si un autre était déjà posé — auquel cas le nouveau serait ignoré **en silence**, et la passerelle authentifierait contre un annuaire qui n'est pas le sien. Le test **exige** désormais le constat (`assert!`), et le binaire **s'arrête** (`anyhow::ensure!`) au lieu d'ignorer la réponse.
  - Les cinq autres : `push.rs` (`mem::take` au lieu de `drain(..).collect()`), `dynamodb.rs` (`into_iter()` redondant), `storage_harness/integration/mod.rs` (`sort_by_key`), et deux chemins `async-graphql` **non branchés** (`dynamic_schema.rs`, `schema.rs`) marqués morts **en le disant** — l'`allow` est un constat sur un chemin que personne ne monte, pas une excuse ; il tombera avec le `vec![]` du stub `list_entities`.
- **La bascule ne pouvait pas réussir : son ORDRE était impossible.** `basculer.sh` démarrait la nouvelle unité **en laissant l'ancienne tourner**, puis n'arrêtait l'ancienne qu'après la santé — pour éviter toute coupure. Mesuré avec deux passerelles réelles et **un seul** store d'identités : la seconde ne démarre pas — `substrate … is already open by another process (exclusive lock on substrate.meta refused)`. Le store d'identités s'ouvre en **verrou exclusif**, donc deux passerelles ne peuvent pas coexister : la santé ne venait jamais, et le script déclenchait un **retour arrière à chaque bascule**. L'ordre est désormais **arrêter l'ancienne, puis démarrer la nouvelle**, et la raison est écrite dans l'artefact (sans elle, la prochaine relecture le « corrigera » en ordre sans coupure). La coupure est réelle mais brève : **0,2 s** jusqu'à `/health` quand les bases sont chaudes, **jusqu'à 3,3 s à froid**, mesuré avec la déclaration de production (4 bases + viz). Deux gardes : `deux_passerelles_ne_partagent_pas_le_store_didentites` (deux passerelles réelles, `tests/passerelle_identites.rs` — il tombera le jour où la coexistence devient possible, et il faudra alors *reposer* l'ordre sans coupure) et, dans le test de l'artefact, l'ordre des gestes **et** la présence de la raison.
- **`basculer.sh` n'était pas exécutable — deux défauts dans le même artefact, et le test qui manquait.** Le générateur produisait un script que le shell **refuse** :
  - **La commande d'installation n'était pas du shell valide.** La ligne était `faire "cp -f \"$(dirname \"$0\")/$UNITE\" …"` — or `faire` **ré-exécute son argument avec `sh -c`** : la substitution imbriquée y arrivait mal échappée, et `sh` répondait `Syntax error: Unterminated quoted string`. La bascule échouait à son **premier** geste. Le répertoire du script est maintenant calculé sur une ligne à part (`ICI=$(dirname "$0")`), et la commande reçoit ses deux chemins entre guillemets — vérifié : `sh -n -c` passe.
  - **Le binaire par défaut s'écrivait `%h/projects/…`** — un spécificateur **systemd**, que le **shell** ne développe pas. `[ -x "$BIN" ]` portait donc sur un chemin littéralement nommé `%h/…` : `basculer.sh` répondait `REFUS … rien n'a été touché` sur **toute** machine, et `prevol` annonçait `binaire MANQUE` là où le binaire était installé. Le défaut est désormais **absolu** (résolu depuis `HOME`).
  - **Le test ne pouvait pas les voir** : il lisait le **texte** du script (shebang, mots-clés, absence de `rm -rf`) sans jamais demander au shell s'il était lisible — le shebang avait déjà été pris en défaut une fois, la syntaxe l'a été une seconde. Il exécute maintenant `sh -n basculer.sh`, puis relit **chaque commande** du mode à sec avec `sh -n -c` : c'est là que l'échappement se joue. Pour que la sortie soit analysable, les commandes du mode à sec portent `[à sec]` et les **décisions** `(à sec)` — un préfixe unique pour les deux rendait la vérification automatique impossible.
  - **Conséquence sur ce qui a été rapporté** : les répétitions de bascule (« nominal » et « retour arrière forcé ») n'ont pas pu être produites par **ce** générateur avec ses options par défaut — `plan --config … --out DIR`, la commande documentée, écrivait un script qui refusait de démarrer. Elles ont été obtenues avec un `--bin` explicite ou par une version antérieure du générateur.
- **Une déclaration écrite comme la documentation ne démarrait pas : le `~` n'était pas développé.** Le schéma documenté écrit `keys: ~/.config/…` (`docs/passerelle-rattachement.md` §1) ; le chargeur prenait le `~` **au pied de la lettre**. Un opérateur qui suivait la documentation obtenait cinq `MANQUE` au prévol **et** une passerelle qui refuse de démarrer (« store déclaré et absent »), sans que rien ne nomme le `~`. Le développement se fait maintenant dans le **seul point de lecture** — donc le binaire *et* le prévol (qui génère son script depuis la déclaration parsée) voient la même chose, par construction. `~/` **initial seulement** : `~autre` n'est pas deviné, et sans `HOME` la déclaration est refusée plutôt que lue avec un `~` littéral qui désignerait un répertoire nommé `~`. Quatre tests dans `src/bin/this-gateway.rs` (le binaire n'en avait **aucun**). La documentation dit désormais, dans le même souffle, qu'un `~` est accepté **et** qu'on écrit des chemins **absolus** en production : une déclaration en `~` rendrait le **retour arrière** impossible, puisque l'ancien binaire la refuse.
- **Déploiement préparé, RIEN de déployé.** Déclaration `~/.config/this-rs-gateway/deploy.yaml` (les 4 bases en service + le viz rattaché), plan et artefacts dans `~/sauvegardes-bascule-v3/plan-2026-09-14/` (`this-gateway.service`, `basculer.sh`, `RUNBOOK.md`), binaire stagé `~/sauvegardes-bascule-v3/this-gateway.v4-j4-20260914` (reconstruit depuis ce dépôt, `obrain,wami,proxy`). `prevol` : **exit 0, aucun `MANQUE`**, une seule `ATTENTION` — le nom d'unité, attendu (la bascule renomme). Rien n'a été installé, rien n'a été redémarré : la bascule reste un geste d'exploitation, avec son retour arrière écrit.
- **Un refus de lecture de graphe dit maintenant POURQUOI, et nomme le remède.** La raison était la générique — « `graph` n'est le pluriel d'aucune entité enregistrée » — qui envoie chercher une **entité** manquante là où il manque une **politique**. Un opérateur qui cherche au mauvais endroit finit par désarmer la couche pour faire taire le symptôme. Le motif porte désormais la cause et l'issue : « lectures de graphe (`/graph…`) : aucune `graph.policy` déclarée — l'abstention est un refus. Pour les ouvrir délibérément, déclarez `security.graph.policy` (`public`, `authenticated`, `perm:graph:read`, `role:…`) ; pour les ouvrir sans garde, désarmez l'autorisation. » Deux tests exigent que le corps du 403 contienne `graph.policy` (unité : `src/graph/routes.rs` ; HTTP : `tests/iam_http_perimeter.rs`) — un motif qu'on ne peut pas réécrire en silence.
- **Constat de production (RIEN n'a été modifié) : la passerelle qui tourne n'est pas celle que ce CHANGELOG décrit.** L'unité `this-rs-gateway.service` (PID 3560386, démarrée le 2026-09-14 à 12:31, seule instance, port 8144) exécute `~/sauvegardes-bascule-v3/this-rs-gateway.v3-j4`, écrit à **10:55**. Ce binaire ne contient **aucune** des briques du rattachement : `strings` y trouve `/auth/verify` **0**, `x-this-subject` **0**, `/services/` **0**, `anonymous` **0**, `--config` **0**, `prevol` **0**, `plan` **0** — seul `/stores/` y est (`10`). Le binaire fraîchement construit depuis ce dépôt (`target/debug/this-gateway`, 14:48) les porte tous (`6 / 4 / 9 / 6 / 8 / 93 / 5`). Vérifié en ligne : `GET http://192.168.1.103:8144/auth/verify` rend **404**, alors que le RUNBOOK que le binaire courant génère exige **401** sans jeton. **Conséquence** : la production sert les stores obrain en lecture seule (STS, IAM, `/stores/{nom}`) — et **rien** du rattachement de projet. Les mesures de `docs/passerelle-rattachement.md` §8 (401 sans jeton, 200 avec, 403 sur le refus déclaré) ont donc été prises sur un binaire **local**, jamais sur celui qui tourne. Aucun redémarrage, aucune reconstruction n'a été tenté : remplacer le binaire en service est un geste d'exploitation (reconstruire depuis ce dépôt puis `plan` + `basculer.sh`, qui attend la santé et **rend** l'état d'avant en cas d'échec).
- **Vérification étendue à la configuration passerelle.** `--features obrain` seul ne construit pas les suites de la passerelle (elles exigent `wami`, et `proxy` pour le rattachement) : elles n'avaient donc **jamais été exécutées** dans cette passe. `cargo test --features obrain,wami,proxy` → **1 443 verts, 0 rouge**, dont `passerelle_identites` (2), `passerelle_rattachement` (11, gateway réel en sous-processus) et les 4 tests neufs du chargeur de déclaration dans le binaire. Trois configurations vérifiées : `obrain` (1 376), `obrain,wami,proxy` (1 443), défaut (1 005).
- **Un test de la passerelle échouait selon la CHARGE, pas selon le code.** `le_prevol_reconnait_la_passerelle_sous_son_ancien_nom` attendait que son propre stub tienne le port, mais sortait de sa boucle d'attente **au bout de 10 s sans regarder** si le stub l'avait pris : en suite complète, le prévol voyait un port **libre** et le test accusait le prévol d'un défaut inexistant. Il vérifie maintenant que le port est tenu (20 s) et **nomme l'environnement** comme cause s'il ne l'est pas — un échec doit dire sa cause, sinon il apprend à ignorer les rouges. Vérifié : 3 passes consécutives des deux suites passerelle, 13/13 vertes à chaque fois.
- **`cargo doc -D warnings` repasse — deux liens fautifs, préexistants.** `src/dns/powerdns.rs` liait `DnsPlan` par un **lien court** alors que l'import n'existe que sous la feature `powerdns` : introuvable sans elle, **redondant** avec elle — un lien qui ne tient que dans une configuration de features ne tient pas, il s'écrit maintenant en **chemin complet** (`super::DnsPlan`, en parallèle de `super::plan` juste à côté). `src/deploy/mod.rs` portait une cible explicite identique à son label. `RUSTDOCFLAGS="-D warnings" cargo doc -p this-rs --no-deps` passe **avec `--features powerdns,obrain`** et **sans feature** (le `--all-features` n'a pas été rejoué : il demande le checkout `vite-rs`).
- **La suite `--features obrain` repasse à zéro rouge : 1 376 verts, 0 échec.** Les 14 rouges n'étaient pas des défauts de code mais **trois causes distinctes**, dont treize assertions écrites **avant** le correctif `abstention = refus` (2026-09-13) et jamais mises à jour. Elles attendaient `200` là où la couche rend désormais `403 deny_abstain`.
  - **`src/graph/routes.rs`** — les deux tests de **montage** désarment la couche, parce que le statut ne prouve plus rien : armée, une route *montée* sans `graph.policy` et une route *absente* rendent le même 403. Deux tests neufs verrouillent le contrat à cet endroit : `graph_reads_are_refused_when_no_policy_is_declared` (`/graph`, `/graph/identity`, `/graph/spaces` → 403 + `deny_abstain`) et `declaring_a_graph_policy_serves_the_identity_contract` — **le remède est réel**, pas seulement documenté.
  - **`tests/iam_http_perimeter.rs`** — `an_unknown_route_is_never_refused_by_the_authorization_layer` affirmait l'ancien contrat **dans son nom** ; il devient `an_abstention_is_a_refusal_on_the_real_router` (`/health` 200 comme seul chemin public déclaré ; `/graph`, `/custom/ping`, `/graph/identity`, pluriel inconnu → 403, chacun **nommé**). Les tests qui **lisent** le relief et le contrat d'identité le font désormais **sous la couche armée**, avec `graph.policy: authenticated` et un contexte (`with_graph_policy`) : c'est le parcours réel d'un consommateur, et un anonyme reste refusé. `no_graph_surface_exists_when_no_store_is_attached` observe l'absence de route avec la couche **retirée** — le repli du routeur de liens répond `400 Invalid path format`, ce qui est nommé dans le test plutôt que confondu avec un 404.
  - **`tests/native_integration.rs`** — `one_call_wires_obrain_identity_iam_and_enforcement` vérifie les **deux temps** du chemin clé en main : sans politique déclarée, 403 ; politique déclarée + identité, 200.
  - **`tests/origin_surface.rs`** — le banc de la surface *origine* (domaines, CORS, `X-Forwarded-Host`) **désarme** l'autorisation : armée, elle refusait `/whoami` avant le garde de domaine — ces quatre tests mesuraient l'autorisation au lieu du domaine.
  - **Deux commentaires faux, corrigés à la source** : `ServerSecurityConfig::graph` annonçait « sans politique, elles restent descriptives et publiques » ; `RestExposure::build_router` annonçait « ARMÉE EXPLICITEMENT, jamais par défaut » alors que `ServerHost::authorize` vaut `true`. Un commentaire qui contredit le champ coûte des tests écrits sur le mauvais contrat. `docs/integration-consommateurs.md` §3 ter dit maintenant le contrat réel **et le remède déclaratif** : `graph.policy: "public"` pour un relief observable sans droits — public **par déclaration**, plus par accident.
- **Un `cargo test` par défaut ne compilait plus.** `tests/scope_budgets.rs` nommait `this::graph::*` sans `#![cfg(feature = "obrain")]`, et `examples/weave_pilot.rs` / `examples/weave_bench.rs` parlaient obrain sans `required-features` : la cible ne se construisait pas du tout, donc l'affirmation « 788 verts sans obrain » était devenue fausse — elle ne mesurait rien. Les deux exemples sont déclarés dans `Cargo.toml` pour porter la contrainte, le garde-fou de budgets est gaté. **1 001 tests verts sans la feature.**
- **`tests/obrain_in_process.rs` visait une base que le moteur ne peut plus ouvrir.** `/mnt/obrain/mig/runtime-dev.obrain` est en **format substrat 1**, le moteur (`banc-obrain-j4`) exige **3** — et une ouverture **lecture seule** ne migre jamais : la migration n'a lieu qu'à l'ouverture **exclusive** (`obrain-substrate/src/file.rs`). Le test choisit désormais sa base (`THIS_OBRAIN_TEST_STORE`, sinon la base vivante du harnais en format 3, sinon la copie de migration) et **nomme chaque candidat écarté avec sa raison** : un test qui saute en silence ne vaut pas mieux qu'un test absent. Re-mesuré sur la base vivante (`429 717` nœuds, format 3) : ouverture **692,8 ms**, lecture de propriété **5 664 ns** (2 000/2 000 nœuds avec la clé `name`), `MATCH (n) RETURN count(n)` **1 356 µs** — la borne (< 50 µs) tient, et la leçon d'origine reste consignée.

### Documentation
- **`docs/appareil.md` porte ce qui est mesuré, et ne promet plus le reste** : les défauts trouvés sur un appareil et les contrôles qui les tiennent fermés (ancres de l'éditeur de liens, parité des arguments, `state` des méthodes d'état, borne iOS 15), le banc et ce qu'il refuse d'exercer, les deux réglages d'hôte que le gabarit Tauri n'écrit pas (`ALWAYS_EMBED_SWIFT_STANDARD_LIBRARIES`, `IPHONEOS_DEPLOYMENT_TARGET: 15.0`), et une section « Limites connues » qui nomme les méthodes interactives et les écritures restant à mesurer. `tools/banc-appareil/README.md` donne les commandes, les états du rapport et l'accord des permissions de simulateur (`simctl privacy grant`, après l'installation).

- **Alignement sur le code** (aucun changement de comportement) :
  - « No N+1 queries » retiré du README, de `docs/architecture/ARCHITECTURE.md`, de `docs/guides/ENRICHED_LINKS.md` et de `docs/changes/LATEST_CHANGES.md`. L'enrichissement des liens (`src/links/handlers.rs`, `enrich_links_with_entities`) récupère les entités liées une par une, en séquence, sans regroupement : les entités sont incluses dans la réponse, mais le coût est d'un accès par entité.
  - Suppression : le `DELETE` REST est un **hard delete** par défaut. Le soft delete est opt-in : `ServerBuilder::with_soft_delete()` couvre GraphQL, gRPC, les routes de liens et WebSocket, pas les handlers REST écrits par l'application, qui obtiennent le contrat avec `SoftDeleting::new(service)`. `soft_delete()` / `restore()` sur les entités ne modifient que `deleted_at`.
  - Mode `authorization_report_only()` : les décisions sont calculées, journalisées et publiées (`x-this-rs-authz`), mais rien n'est bloqué. Avertissement ajouté dans le README et `docs/adoption-projet-existant.md`.
  - Backend Obrain : la feature `obrain` dépend de chemins locaux (`../../banc-obrain-j4/...`, `Cargo.toml`) ; il n'est pas installable seul.

### Security
- **Une politique déclarée sur un lien pouvait être contournée sur REST** (autorisation, `Authorization`). Quatre chemins servaient ce que la politique du lien refusait. gRPC n'était pas concerné ; en GraphQL, seules les mutations de lien typées l'étaient, pour une autre raison (voir *Fixed*).
  - **Le nom de route encodé.** Le routeur décode un segment, l'autorisation le lisait brut : `GET /diagnoses/{id}/treatment%73` n'empruntait aucun lien déclaré, retombait sur la politique de l'entité, et servait `treatments`. Les segments sont décodés avant d'être jugés.
  - **Le chemin imbriqué.** `/patients/{id}/diagnoses/{id}/treatments` n'était jugé que sur son premier lien. Chaque saut l'est maintenant, exactement comme la route courte qu'il vaut.
  - **`get` d'un lien** n'était lu par personne sur REST : un lien seul était jugé par `list`. Il doit satisfaire les deux.
  - **Créer une entité liée** (`POST /patients/{id}/diagnoses`) ne demandait que la création de l'entité ; la politique `create` du lien, sinon `create_link` de l'entité de départ, est demandée aussi, comme en GraphQL.

  **Changement de comportement, plus strict** : une requête refusée ici l'était déjà par la route courte, par GraphQL ou par gRPC. Un lien qui déclare `auth` sans dire `get` prend le défaut, `authenticated`. Et un moins strict : `POST /{entité}/{id}/{route}` quand la route n'est pas le pluriel de la cible (`/users/{id}/cars-owned`) était refusé à tous, administrateur compris ; il est jugé sur l'entité où la route mène.
- **gRPC : l'en-tête `x-tenant-id` seul n'ouvre plus de flux d'événements.**
  `portee_du_flux` (`src/server/exposure/grpc/event_service.rs`) acceptait un
  en-tête bien formé comme portée du flux quand aucune identité n'était posée :
  c'était le **dernier endroit où le client choisissait son locataire**, côté
  gRPC, après la fermeture du HTTP (`46a80ba`). Un appelant sans identité
  ouvrait un flux sur le locataire qu'il nommait et lisait ses événements.
  La cause était qu'aucune identité n'était résolue sur ce chemin quand la
  surface n'était pas armée (`identity_layer` ne tourne qu'avec `enforce`). La
  portée passe désormais par `identity::context_of`, l'accesseur par appel, qui
  lit l'`AuthContext` posé par la couche **ou** les métadonnées `authorization`
  directement. Sans identité : `PermissionDenied`, avec le remède nommé.
  Un locataire n'est plus jamais une déclaration.
- **`x-tenant-id` retiré des en-têtes CORS par défaut** (`config/server.rs`). Il
  n'accordait plus rien qu'un jeton ne donne déjà ; le laisser dans
  `allow_headers` maintenait ouverte une porte qu'on venait de fermer. Aucun
  effet sur un client non-navigateur (CORS ne concerne que les navigateurs).
- **Le client ne choisit plus son locataire.** `tenant_resolver_middleware`
  (`src/server/middleware/tenant.rs`) lisait `x-tenant-id` **avant** `AuthContext`,
  puis `?tenant_id=`, sans jamais confronter la valeur réclamée au jeton. Un
  utilisateur authentifié du locataire A qui envoyait `X-Tenant-Id: <locataire B>`
  recevait un `TenantContext` de B — la valeur dont les gestionnaires en aval se
  servent pour filtrer leurs lectures. L'en-tête est de plus dans `allow_headers`
  (`config/server.rs`), donc un navigateur pouvait l'envoyer ; le paramètre de
  requête, lui, ne demandait **aucune identité**. Le middleware est auto-monté dès
  qu'un provider d'authentification est présent : la faille était dans la
  configuration par défaut.
  Désormais le jeton prime ; une valeur **contraire** est un refus
  `this.auth.forbidden` (403, `reason: tenant_mismatch`) et une valeur sans
  identité derrière elle aussi (403, `reason: tenant_without_identity`) — le refus
  n'écho pas le locataire demandé. Seule exception : `AuthContext::Admin`, qui peut
  désigner un locataire (l'usage « impersonation » visé à l'origine, cette fois
  vérifié). 4 tests de régression nomment l'attaque, dont un qui vérifie que le
  corps du refus ne révèle pas le locataire visé.
  **Rupture pour un déploiement qui s'appuyait sur l'en-tête** sans identité ou
  avec un locataire différent du jeton : c'est exactement le comportement qui
  laissait passer d'un locataire à l'autre.

- **Audit of the authorization chain — every path of every protocol.** The resolver only judged the shapes it "expected"; the router serves more, and everything else **abstained**, i.e. was not judged at all. Measured and fixed:
  - **`/notifications/{user_id}/…` and `/device-tokens/{user_id}` were an IDOR.** They are not entity routes (so no `auth:` policy attached) and took the user id **from the path**, with no comparison to the caller: any caller could read, delete and mute another user's notifications, read and rewrite their preferences, and register or delete their **device tokens** — i.e. hijack their push notifications. None of these routes had a test. A single guard layer now runs on the whole router: no context → **401**, another user → **403**, self / admin / service → allowed (documented). Twelve routes, one guard, impossible to forget on a route added later.
  - **Four link shapes were served but not judged**: `POST /{entity}/{id}/{target}` (which **creates a linked entity**), and `GET|POST|PUT|DELETE /{src}/{id}/{route}/{target}` (4 segments, where the resolver expected 5), plus every deep path served by the link router's **fallback**. A client could therefore create an entity, or create/update/delete links, without any policy being consulted. Now: any read under an entity (`>= 3 segments`) is `list_links`, `POST` at 3 segments is judged by the **target** entity's `create` (creating an invoice is an invoice creation, not an order operation), writes at `>= 4` are `create_link`/`update_link`/`delete_link`. New operation `update_link` in `EntityAuthConfig` (`#[serde(default)]`: existing configs keep working).
  - **GraphQL, gRPC and WebSocket bypassed every policy.** `GraphQLExposure::build_router` mounted a query+**mutation** executor with no authorization at all, and `ServerBuilder::build_with_grpc()` — a framework shortcut — built REST (enforced) and gRPC (not enforced) into one router, silently. These surfaces are not resolved by route, so no policy can attach: the framework now **refuses to mount them while policies are armed**, and an application that accepts the risk says so in its code (`build_router_unenforced`, `build_router_no_fallback_unenforced`, `build_with_grpc_unenforced`), logged as a warning at every mount.
  - **The frontend is a surface too, and the last one to escape the layers.** It is served by a **fallback** (`Frontend::attach` → `fallback_service`), so it appears in no `.route(…)` inventory, and whether the auth/authz layers see it depends on the **order** they are applied. Measured: `api.layer(mw)` then `attach` → the fallback answers **200 without the layer seeing the request**; `attach` then `layer(mw)` → the layer sees it. Attaching last — the natural order, "build my API, then plug the frontend" — therefore serves the SPA **and `/__dev`** outside authentication. Static assets are harmless; `/__dev` runs the rebuild command. Documented at the call site with the measurement, and locked by `tests/frontend_surface.rs`.
  - **The command bridge is now CLOSED by default.** `THIS_DEV=true` used to be enough to open `/__dev/command*`, which executes the rebuild command on HTTP request — a deployment inheriting that variable exposed it. Opening it now requires `THIS_DEV_COMMANDS=true` (or `1`/`yes`/`on`), and the opening is logged as a warning.
  - The framework adds **no CORS layer of its own** (asserted by test): that policy belongs to the application, and the framework must not let a deployment believe it is protected — or exposed — by something it did not write.
  - **The relief publishes the surface map** (`surfaces`), now including `frontend` and `dev_bridge`:: each surface, the paths it serves, whether it enforces policies, by what mechanism, and what protects it otherwise — plus the explicit opt-in required. `enforces_policies: false` is published, not hidden.
- **Tests that encoded the gaps were updated, deliberately** (`shapes_outside_the_contract_abstain`, `every_abstention_carries_an_actionable_reason`, the notification handler tests which called the routes with no identity at all): they asserted the old, unsafe contract. `tests/policy_surfaces.rs` (9 tests) replaces them with the corrected contract, including the invariant that **no read shape of a registered entity abstains any more**, at any depth.
- **Security test suites** (`tests/security_iam.rs`, 24 tests · `tests/security_durability.rs`, 11) — each test names the attack it models: privilege escalation through policy composition (`any:not:admin_only` authorises everyone *except* admins), route bypass (path traversal, method-override header, HEAD as a side door), decision capture (key collision, neighbouring tenant, neighbouring **space**, replay after invalidation), identity collisions (length-ambiguous names, Unicode normalisation) and the trust boundary itself (`documented_limit_*` tests assert what an attacker with store write access CAN do, so it is known rather than assumed).
- **Fixed — IAM lookups were not scoped to the active space.** `principal_node` and `acl_node` queried the **root** index: in a named space, a decision from another space could answer. (An earlier claim of mine that this was fixed was wrong — the replacement never matched the multi-line calls. The security suite is what caught it.)
- **Fixed — the ACL key separator was not injective.** Names containing the US separator (0x1F) collided (`("a\u{1f}b","c")` and `("a","b\u{1f}c")` produced the same key, so one decision overwrote the other). Identity parts containing control characters, or empty, are now **refused** — fail-closed, and reachable through a custom principal mapping.
- **Hardened — a duplicated ACL key makes the decision ambiguous, and an ambiguous decision is refused** rather than resolved by index order (an attacker adding a node could otherwise flip it).
- **Des modules stockés ne peuvent plus s'ouvrir au public par une négation.** Une politique `not(public)` — ou toute composition qui **admet l'anonyme** par une négation — est désormais **refusée** à l'analyse d'un module chargé à chaud : une double négation suffisait à transformer « tout sauf public » en « tout », y compris sans identité. Le **nesting** des politiques est par ailleurs **borné** (au-delà, refus), pour qu'une politique pathologique ne devienne pas un coût de calcul. `tests/security_adversarial.rs` (908 lignes) nomme chaque attaque modélisée.

### Removed — `tenant.resolver` ne promet plus une politique inexistante
- `TenantResolver::Header` et `::Subdomain` (`src/config/auth.rs`) étaient
  déclarés, désérialisables et testés, mais **lus par aucun code** : écrire
  `tenant.resolver: header` ne changeait rien et ne le disait pas. `Header`
  nommait précisément la politique que le correctif de sécurité ci-dessus refuse
  (un client qui choisit son locataire), et `Subdomain` décrit le locataire d'un
  domaine servi, posé par le garde de domaine (`middleware::origin`) avant que ce
  résolveur ne s'exécute. Les deux variantes sont retirées ; seule `jwt_claim`
  est acceptée, la source réelle étant le jeton. **Rupture assumée** : une
  configuration qui écrit `resolver: header` ou `resolver: subdomain` ne démarre
  plus, et le message d'erreur nomme la valeur attendue. Les tests qui
  verrouillaient les variantes mortes ont été **réécrits, pas supprimés** : ils
  exigent désormais le refus, et échouent si une variante revient.
- **Deux commentaires décrivaient l'état d'avant le correctif**, ils sont remis
  au vrai. `middleware/tenant.rs` annonçait un montage conditionné par
  `auth.tenant_resolver: true` — clé inexistante, le montage suit la présence
  d'un provider d'authentification. `grpc/event_service.rs` affirmait que le
  middleware HTTP accordait à l'en-tête « la même confiance, sans rien
  confronter ».
- **Ce qui reste ouvert est dit, pas masqué** : côté gRPC, l'en-tête
  `x-tenant-id` seul ouvre toujours un flux sur le locataire qu'il nomme, faute
  d'interceptor d'identité tonic au dépôt. Le remède est nommé dans le fichier ;
  le fermer est une décision de politique, pas un correctif glissé.

### Added — module-descriptor
- **`ModuleDescriptor`** (crate `this-descriptor`, `default = []`, compatible wasm32) : un module est décrit une fois (entités, champs, validateurs, transformations, filtres typés, liens, politiques, erreurs, messages fr/en) et le descripteur pilote REST, GraphQL, gRPC et WebSocket. Même payload invalide = même code (`this.validation.positive`) sur les trois protocoles ; 422 / `INVALID_ARGUMENT` / `BAD_USER_INPUT`.
- **Filtres et tris typés** (`?filter=`, `?sort=`, arguments GraphQL, métadonnées gRPC `this-filter` / `this-sort`) vérifiés contre le descripteur ; un filtre mal formé ou interdit est une erreur typée, jamais ignorée.
- **Politiques** évaluées par un évaluateur unique sur REST, GraphQL, gRPC et WebSocket ; jeton inconnu = erreur.
- **Identité WebSocket / graphql-ws protégée contre le détournement cross-site (CSWSH)** : quand l'identité vient du cookie de session `this_token`, le handshake exige une `Origin` listée dans `security.websocket_origins` — liste vide, `Origin` absente ou hors liste = refus `this.auth.forbidden` (403). Un jeton explicite (`Authorization`, sous-protocole, `access_token`) n'est pas concerné ; `*` désarme le contrôle explicitement.
- **Modules au runtime** (`with_module_runtime`) : un module déclaratif (entités, champs, validateurs, filtres, politiques, messages) est chargé depuis un `ModuleStore` (VFS) et servi **au runtime**. Deux portées distinctes, à ne pas confondre : le **routage** des modules chargés à chaud est monté **côté REST seulement** (GraphQL / gRPC / WS ne les servent pas), alors que l'**export de schéma** (`/_this/sdl`, `.proto`, JSON Schema, OpenAPI) les **inclut**, puisqu'il décrit le catalogue entier.
- **Chargement à chaud fermé par défaut** (`RuntimeOptions::hot_load_enabled`, `runtime.rs`) : `load` / `replace` / `unload` et l'interface d'administration répondent `this.module.hot_load_disabled` tant que l'hôte ne l'ouvre pas explicitement. Un admin compromis ne peut donc pas injecter entités et politiques sur un déploiement qui n'a rien demandé.
- **`ModuleSource::Wasm`** (`loader.rs`) : en plus des sources compilées et stockées, un module peut être désigné par une source WASM (`wami::statements` fournit la couche de capacités). Le bac à sable lui-même reste hors de ce lot (voir Track 4).
- **`descriptor.lock`** (`DescriptorLock`, crate `this-descriptor`) : les tags proto sont assignés une fois à partir de 16 (1..5 réservés aux champs de base), écrits dans `descriptor.lock`, et **jamais déplacés ni réutilisés** — `check` refuse un tag déplacé ou repris (`this.descriptor.tag_moved`), `apply` écrit les tags et les tags réservés.
- **`this.descriptor.declared_twice`** : une facette redéclarée entre la macro et `descriptor/module.yaml` est une **erreur au démarrage**, pas une égalité surveillée. Voir `docs/rfc/module-descriptor.md` §2.
- **`examples/descriptor_api`** : un module décrit complet servi et interrogé en REST, GraphQL et gRPC (`cargo test --example descriptor_api --features graphql,grpc`).
- **Guide de migration** : [`docs/migration/module-descriptor.md`](docs/migration/module-descriptor.md).
- `EntityFetcher::list_query_max_rows()` et l'erreur `this.query.too_large`. La poussée native de `ListQuery` (`filter` / `sort` exécutés par le backend, pas en mémoire) est implémentée pour **postgres** et **in-memory** ; un backend qui ne la surcharge pas retombe sur le `list_query` par défaut, borné et filtré en mémoire.

### Changed — module-descriptor (non additif)
- `impl_data_entity_validated!` : une opération inconnue (`creat:`) est une `compile_error!` ; elle était ignorée en silence.
- `ExtractorError` est `#[non_exhaustive]` et porte `Contract(Box<ContractError>)` : un `match` exhaustif externe doit ajouter un bras `_`.
- `Module::descriptor()`, `AuthProvider::extract_context_from_metadata` / `extract_context_from_handshake`, `EntityFetcher::list_query` : nouvelles méthodes avec valeur par défaut (additif).
- `EntityFetcher::list_query` par défaut est **borné** : au plus `list_query_max_rows()` lignes (10 000, `THIS_LIST_QUERY_MAX_ROWS`), au-delà `this.query.too_large` (400). Un backend qui sait pousser la requête surcharge `list_query`.
- Corps d'erreur HTTP : `code`, `kind`, `message_key`, `fields`, `message` et clés RFC 9457 ajoutés (`error` / `errors` conservés).

### Tests — module-descriptor
- Les binaires adossés à un conteneur (`postgres_tests`, `mysql_tests`, `neo4j_tests`) sont sérialisés par un verrou de processus (`tests/storage_harness`) et, sous nextest, par le groupe `container-db` de `.config/nextest.toml` ; ils ne dépendent plus de `-- --test-threads=1` (neo4j échouait 18 tests sur 41 au nombre de threads par défaut).
- `chain_aletheia` (3 tests rouges sur la base) : cause racine documentée dans la note PO « chain_aletheia : cause racine » (l'abstention d'autorisation est un refus depuis b5f9bcb, y compris pour les sites frontend).

> ### ✅ LES DEUX LIGNES SONT RÉUNIFIÉES ICI — `this-rs-passerelle` n'est plus la ligne
>
> **2026-10-01.** L'avertissement qui précédait celui-ci (« cet arbre n'est plus
> la ligne de la passerelle ») datait du 15/09 et **n'est plus vrai** : les
> apports de `this-rs-passerelle` sont rentrés **dans ce dépôt** — binaire
> `this-gateway`, annuaire d'identités persisté (argon2id), catalogue tenant,
> rattachement déclaratif (`--config`), `prevol`, `plan`, `basculer.sh`,
> `/auth/verify`, cookie de session, exposition Caddy — et ses suites y sont
> vertes : `cargo test --features obrain,wami,proxy`, dont
> `passerelle_identites` et `passerelle_rattachement` (gateway **réel** en
> sous-processus).
>
> Ce qui reste vrai de l'avertissement d'origine, et qu'il faut garder en tête :
> **la production n'exécute pas le binaire de cet arbre.** Mesuré le 2026-10-01
> (lecture seule, `192.168.1.103:8144` — voir
> [`docs/atlas/rattachement-passerelle.mmd`](docs/atlas/rattachement-passerelle.mmd)) :
> l'unité `this-rs-gateway.service` tourne un binaire construit hors de cet
> arbre, **pilotée par la ligne de commande** et non par `--config`, et **aucun
> service n'est monté** (l'`ExecStart` ne porte que des `--store`). Basculer
> reste donc un geste d'exploitation : `plan`, puis `basculer.sh`, qui rend
> l'état d'avant si la nouvelle ne devient pas saine.

### Integration
- **Consumer contract** — three ways to integrate the stack into another program (the obrain Dashboard, a harness, an application), each independent of the others: as a **library** (`this::storage::{Iam, AclStamp, GraphBackend, ObrainStore}`, re-exported so no deep paths are needed), over **HTTP** (`GET /graph`), or through **obrain alone**. See `docs/integration-consommateurs.md`.
- **The relief now publishes the IAM data contract**: schema version, decision count (active space), the property the enforcement actually reads (`acl_perms_blob`), and the labels, properties and edges with their meaning and a `written` flag — `true` when the framework writes it, `false` when it only reads it if present. A consumer no longer has to read framework source to know what it may rely on.
- **`ObrainStore::check_write` is public**: a program that writes through its own path (a dashboard in write mode, a migration tool, a job) must be able to honour the write lease. It was `pub(crate)`, so the fence could not be respected by anyone outside the crate.
- **Documentation is warning-free**: `RUSTDOCFLAGS="-D warnings" cargo doc -p this-rs --no-deps` passes with and without `--all-features` — 14 defects fixed (links broken by module-declaration site resolution, links from public documentation to private items, a bare URL). The module docs no longer depend on where they are declared.
- `tests/consumer_contract.rs` (8 tests) plays the role of an external program: it reads a decision through the public API, asks the hot-path question, opens a store **read-only** without taking the write lease, **reads the decisions with obrain alone** (no `Iam` type — the proof the data is not captive), discovers decisions by label, checks the published contract over HTTP, and enforces its own policies on its own router.

### Performance
- **IAM hot path: 6.15 µs → 2.37 µs per authorised request (×2.6)**, measured. The hot path no longer builds a full `AclStamp` — roles, scope, principal and a **SHA-256 digest** — to answer a membership question: `Iam::allows(principal, scope, permission)` does one index lookup, **one** property read and a string scan. Permissions are additionally stored in a hot-path form (`acl_perms_blob`), and permissions containing a control character are refused at materialisation, so one permission cannot impersonate another.
- `stamp_of` reads its seven fields through the engine's `get_node_property` ("without loading all properties") and `node_has_label`, instead of materialising the node and rebuilding a B-tree with allocated `String` keys: **4.52 µs → 2.88 µs**. The full decision follows: 4.12 → 3.23 µs.
- **Fixed (security):** `stamp_of` read through the **root** session, so in a named space a node could be missing (fail-closed but wrong) or the id could designate a *different node of the same number* in the root. It now reads through the active space — the same scoping as `acl_node` — and a security test locks it.
- `GraphBackend::node_property` no longer reads every property to return one (it called `node_properties().get(key)`); it uses the engine's direct `Node::get_property`. A generic win for every facade consumer.
- **Not optimised, on purpose**: route resolution plus a vocabulary policy costs ~240 ns, i.e. 0.5% of a ~45 µs HTTP request. A pre-parsed route table would add a second referential to maintain for half a percent.
- **Write path**: the IAM is never consulted on writes (verified: no `iam()` reference in `src/storage/obrain.rs` or `src/core/service.rs`); the only added cost is the write lease — **0.01%** of a journal append (210 ns vs 1.91 ms), now printed by the latency contract.

### Planned
Cette liste ne contient que ce qui n'est **pas** livré. ScyllaDB, PostgreSQL, les subscriptions GraphQL, l'exposition gRPC et le sink webhook figuraient ici alors qu'ils sont dans le dépôt depuis plusieurs versions (`src/storage/scylladb.rs`, `src/storage/postgres.rs`, `src/server/exposure/graphql/subscription_handler.rs`, `src/server/exposure/grpc/`, `src/config/sinks.rs`) : ils ont été retirés de cette liste.

- **Publication de ce crate sur crates.io** : suspendue. Le manifeste déclare les six crates `obrain-*` en dépendances `path` optionnelles ; or crates.io est immuable et n'accueillera obrain qu'à sa vraie `0.0.1`, donc `cargo package` refuse de packager tant qu'elles figurent là (dépendance optionnelle absente du registre = `no matching package found`). Préalable : sortir l'intégration obrain dans un crate frère (`publish = false`).
- **Signature des modules stockés** : requise avant toute activation du chargement à chaud en production — un module stocké non signé donne à un admin compromis le pouvoir d'injecter entités, politiques et transformations. Le code livre la suite nommée ; `hot_load` reste **fermé par défaut** d'ici là. Liste blanche de modules comprise.
- **Service gRPC typé par entité** : le `.proto` dérivé du descripteur porte des tags stables et vérifiés (`descriptor.lock`), mais le service réellement servi reste `google.protobuf.Struct`, ce qui limite la précision des `i64`/`u64`/décimaux sur le fil.
- **Bac à sable WASM des modules** (Track 4 : `this-skill-sdk`, `this-skill-runtime`, WAMI) : `ModuleSource::Wasm` et `wami::statements` existent ; l'exécution sandboxée, les limites de ressources et le linker des handles non.
- **Intégration Leptos** : le **pont d'erreur** existe déjà — `impl FromServerFnError for ContractError` vit dans `crates/this-descriptor/src/leptos.rs` (feature `leptos`, dépendance optionnelle `server_fn`), avec le format de fil complet et la table de statuts ; la CI le compile et le teste via `cargo test -p this-descriptor --all-features`, y compris en wasm32. Ce qui **n'existe pas**, c'est le reste : aucun crate `this-leptos`, aucune vue, aucun island, aucun module UI. Le framework ne dépend pas de Leptos, et une dépendance `this-descriptor/leptos` n'est pas activée par `all` — c'est un choix, pas un oubli (décision : Leptos reste hors du framework, un crate optionnel en expérimentation).
- **Pluriels i18n** : les catalogues portent fr/en par clé ; les règles de pluralisation (Fluent) ne sont pas retenues pour ce lot.

---

## [0.0.6] - 2025-01-29

### Added - GraphQL API Support 🎉

#### Core GraphQL Features
- **Dynamic GraphQL Schema Generation** - Automatic schema from entity definitions
- **Specific Entity Types** - Each entity gets its own GraphQL type (`Order`, `Invoice`, `Payment`)
- **Full CRUD Operations** - Complete Create, Read, Update, Delete via GraphQL
- **Automatic Relations** - Relations discovered from `links.yaml` configuration
- **Nested Query Support** - Query entities with their relations recursively

#### GraphQL Endpoints
- `POST /graphql` - Main GraphQL endpoint
- `GET /graphql/playground` - Interactive GraphQL playground
- `GET /graphql/schema` - SDL schema introspection endpoint

#### GraphQL Queries
- List queries with pagination (`orders(limit: Int, offset: Int)`)
- Single entity queries (`order(id: ID!)`)
- Automatic relation resolution (`order.invoices`, `invoice.payments`)

#### GraphQL Mutations
- CRUD mutations (`createOrder`, `updateOrder`, `deleteOrder`)
- Specialized link mutations (`createInvoiceForOrder`, `linkPaymentToInvoice`)
- Generic link mutations (`createLink`, `deleteLink`)

#### Implementation Details
- **Custom GraphQL Executor** - Runtime query execution with dynamic field resolution
- **Schema Generator** - Dynamically creates SDL from entities and links
- **Modular Architecture** - Executor split into 6 sub-modules for maintainability:
  - `core.rs` - Main executor orchestration
  - `query_executor.rs` - Query resolution logic
  - `mutation_executor.rs` - Mutation resolution logic
  - `link_mutations.rs` - Link-specific mutations
  - `field_resolver.rs` - Field and relation resolution
  - `utils.rs` - Utility functions

#### Multi-Protocol Architecture
- **ServerHost** - Transport-agnostic core for multi-protocol support
- **Exposure Modules** - Separate modules for REST and GraphQL
- **RestExposure** - REST API exposure implementation
- **GraphQLExposure** - GraphQL API exposure implementation
- Feature flag `graphql` for optional GraphQL support

### Changed
- **ServerBuilder** - Added `build_host()` method for transport-agnostic host creation
- **EntityFetcher trait** - Added `get_sample_entity()` and `list_as_json()` for schema introspection
- **EntityCreator trait** - Added `update_from_json()` and `delete()` for full CRUD support

### Documentation
- New comprehensive [GraphQL Guide](docs/guides/GRAPHQL.md)
- New [GraphQL Implementation](docs/architecture/GRAPHQL_IMPLEMENTATION.md) architecture doc
- Updated [README](README.md) with GraphQL examples
- Updated [microservice example](examples/microservice/) with GraphQL support
- New [GraphQL microservice README](examples/microservice/README_GRAPHQL.md)

### Dependencies
- Added `graphql-parser = "0.4"` for custom executor
- Added `futures = "0.3"` for async recursion
- Updated `async-graphql = "7"` and `async-graphql-axum = "7"`

---

## [0.0.5] - 2024-12-15

### Added - Validation and Filtering

#### Validation System
- **`impl_data_entity_validated!` Macro** - Extended entity macro with validation support
- **`Validated<T>` Extractor** - Axum extractor for automatic validation
- **Reusable Validators**:
  - `required` - Field must be present and non-empty
  - `optional` - Field is optional
  - `positive` - Numeric field must be > 0
  - `string_length(min, max)` - String length constraints
  - `max_value(n)` - Maximum numeric value
  - `in_list([...])` - Value must be in list
  - `date_format(format)` - Date string format validation

#### Filtering System
- **Reusable Filters**:
  - `trim` - Remove leading/trailing whitespace
  - `uppercase` - Convert to uppercase
  - `lowercase` - Convert to lowercase
  - `round_decimals(n)` - Round to n decimal places

#### Operation-Specific Rules
- Different validation/filter rules for `create` vs `update` operations
- Declarative syntax in entity macros

### Documentation
- New [Validation and Filtering Guide](docs/guides/VALIDATION_AND_FILTERING.md)
- Updated [Getting Started](docs/guides/GETTING_STARTED.md) with validation examples
- Updated [Quick Start](docs/guides/QUICK_START.md) with validation examples

---

## [0.0.4] - 2024-11-20

### Added - Pagination and Query Filtering

#### Generic Pagination
- **Automatic pagination** for all list endpoints
- Query parameters: `?limit=20&offset=0`
- `PaginatedResponse<T>` with metadata:
  - `total` - Total number of items
  - `limit` - Items per page
  - `offset` - Current offset
  - `has_more` - Boolean flag for more pages

#### Query Filtering
- **QueryableStore trait** for filterable storage
- Generic query filtering system
- Support for common filter operations

### Documentation
- New [Pagination and Filtering Guide](docs/guides/PAGINATION_AND_FILTERING.md)
- Updated API documentation with pagination examples

---

## [0.0.3] - 2024-11-01

### Added - DynamoDB Support

#### Storage Backend
- **DynamoDBLinkService** - AWS DynamoDB backend for links
- **DynamoDB feature flag** - Optional dependency
- Configuration via AWS SDK

#### Features
- Efficient link queries using DynamoDB secondary indices
- Support for link metadata
- Batch operations for performance

### Changed
- Made storage backends optional via feature flags
- Default to `in-memory` storage

### Documentation
- Added DynamoDB setup guide
- Updated architecture documentation with storage layer

---

## [0.0.2] - 2024-10-25

### Added

#### Macro System
- **`impl_data_entity!` Macro** - Generate complete Data entities with zero boilerplate
- **`impl_link_entity!` Macro** - Generate custom Link entities
- **Helper macros**: `entity_fields!`, `data_fields!`, `link_fields!`
- 97% reduction in entity definition code

#### Entity Creation System
- **EntityCreator trait** - Dynamically create entities
- **Two ways to create links**:
  1. Link existing entities: `POST /{source}/{id}/{route}/{target_id}`
  2. Create entity + link: `POST /{source}/{id}/{route}` with entity data
- Auto-enriched responses with full entity data

#### Entity Features
- **Built-in soft delete** - `soft_delete()` and `restore()` methods
- **Automatic timestamps** - `created_at`, `updated_at` auto-managed
- **Status management** - `set_status()` with timestamp update
- **Type safety** - Entity type enforcement via macros

#### Auto-Routing
- **ServerBuilder** - Fluent API for building servers
- **Auto-route generation** - 88% code reduction (340 → 40 lines)
- **EntityRegistry** - Automatic CRUD route creation
- **Module system** - Group related entities with configuration

### Changed

#### Breaking Changes
- **Removed multi-tenancy** - Simplified architecture without `tenant_id`
- **New entity hierarchy** - `Entity` → `Data` / `Link` trait hierarchy
- **Updated Module trait** - Added `register_entities()` and entity fetcher/creator methods
- **Simplified service APIs** - Removed tenant_id from all operations

### Removed
- Multi-tenancy support (can be implemented at application level if needed)
- Tenant-scoped queries and operations
- `tenant_id` field from all entities

### Documentation
- Complete rewrite of all documentation
- New [Quick Start Guide](docs/guides/QUICK_START.md)
- New [Getting Started Guide](docs/guides/GETTING_STARTED.md)
- Updated [Architecture Documentation](docs/architecture/ARCHITECTURE.md)
- New [ServerBuilder Implementation Guide](docs/architecture/SERVER_BUILDER_IMPLEMENTATION.md)

### Migration Guide

#### Entities
```rust
// Old (v0.0.1)
struct Order {
    id: Uuid,
    tenant_id: Uuid,  // ❌ Removed
    name: String,
    amount: f64,
}

// New (v0.0.2)
impl_data_entity!(Order, "order", ["name"], {
    amount: f64,
});
// ✅ tenant_id removed, macro generates all boilerplate
```

#### Services
```rust
// Old (v0.0.1)
service.create(&tenant_id, order).await?;
service.get(&tenant_id, &id).await?;

// New (v0.0.2)
service.create(order).await?;
service.get(&id).await?;
// ✅ No more tenant_id parameter
```

---

## [0.0.1] - 2024-10-22

### Added - Initial Release

#### Core Framework
- Generic entity and relationship management framework
- Bidirectional link navigation
- YAML-based configuration for links
- Auto-pluralization system
- Flexible relationships between entities
- In-memory storage implementation

#### Multi-Tenancy (Removed in v0.0.2)
- Multi-tenant support with tenant isolation
- Tenant-scoped queries and operations

#### API Features
- Auto-generated CRUD routes for entities
- Link enrichment with full entity data
- Contextual link fetching (forward/reverse/direct)

#### Core Components
- `EntityDescriptor` trait for route generation
- `Module` trait for grouping entities
- `LinkService` for relationship management
- `EntityFetcher` for dynamic entity loading

#### Examples
- `simple_api` - Basic CRUD example
- `full_api` - Complete API with all features
- `microservice` - Billing microservice example

#### Documentation
- Comprehensive README with examples
- Architecture documentation
- Getting started guide
- API documentation
- Link enrichment guide
- Multi-level navigation guide

---

## Version Comparison Summary

| Version | Key Feature | Impact |
|---------|-------------|--------|
| **0.0.6** | 🆕 **GraphQL Support** | Multi-protocol APIs (REST + GraphQL) |
| 0.0.5 | Validation & Filtering | Automatic data validation |
| 0.0.4 | Pagination | Generic pagination for lists |
| 0.0.3 | DynamoDB Support | Production storage backend |
| 0.0.2 | Macro System + Auto-Routing | 97% less boilerplate |
| 0.0.1 | Initial Release | Core framework |

---

[Unreleased]: https://github.com/triviere/this-rs/compare/v0.0.6...HEAD
[0.0.6]: https://github.com/triviere/this-rs/compare/v0.0.5...v0.0.6
[0.0.5]: https://github.com/triviere/this-rs/compare/v0.0.4...v0.0.5
[0.0.4]: https://github.com/triviere/this-rs/compare/v0.0.3...v0.0.4
[0.0.3]: https://github.com/triviere/this-rs/compare/v0.0.2...v0.0.3
[0.0.2]: https://github.com/triviere/this-rs/compare/v0.0.1...v0.0.2
[0.0.1]: https://github.com/triviere/this-rs/releases/tag/v0.0.1
