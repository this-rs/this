# Vague 2.4 — Raccordement T3, arbitrage des chemins, démarrage à froid

> **PIN EXPÉRIMENTAL — NE PAS FUSIONNER TEL QUEL.** La branche `exp/t3-consommateur`
> épingle obrain à `c00d221b` (`exp/t3-registre`) et ajoute la feature `observations`.
> C'est un **worktree d'expérimentation**, pas une livraison : la montée de pin vers
> une branche de travail obrain ne va pas en production (règle de la note de
> plan : « jamais réactiver la cognition en production avant validation »).

**Branche** `exp/t3-consommateur` · **worktree** `/Users/triviere/projects/this-rs/_wt-t3-consommateur`
**Base** `50b2851a` (`origin/main`, #388) · **T3 épinglé** `c00d221b` (`origin/exp/t3-registre`)
**Toolchain** 1.100.0 (1.100.0-aarch64-apple-darwin)

Ce document ne propose **aucune loi cognitive**. Il constate ce que le code fait,
arbitre ce que deux documents contradictoires laissaient ouvert, et démontre la
chaîne de démarrage à froid par des témoins qui échouent quand la propriété manque.

---

## 1. Le worktree consommateur (MESURÉ)

### 1.1 Ce qui a été changé dans le manifeste

| changement | avant | après |
|---|---|---|
| épinglage obrain (6 crates) | `7a79537075e7…` | `c00d221b06b3…` |
| `obrain-cognitive` | **absent** des dépendances | dépendance directe, optionnelle, `default-features = false`, `features = ["engram", "substrate"]` |
| feature qui l'apporte | — | `observations = ["obrain", "dep:obrain-cognitive"]` |
| alias `obrain-cognitive = ["obrain"]` | alias mort | **inchangé**, reste un alias |

`c00d221b` descend de `7a795370` (156 commits d'écart, RELU : `git merge-base
--is-ancestor`). Le bump est donc monotone : le consommateur voit *plus* d'obrain,
pas un autre obrain. Il embarque au passage `09d83148` (format V4, qualifié vert),
`b825c40c` (T4 énergétique) et `97639157` (#418, révision transactionnelle).

### 1.2 Ce que ça donne

```sh
cargo check -p this-rs --features obrain,objects-toolbox,observations
```

**MESURÉ** : `Finished dev profile … in 52.54s`, **0 erreur** (journal
`bench/t3/check-consommateur.log`). Aucune rupture d'API d'obrain entre
`7a795370` et `c00d221b` n'a atteint le code de `this-rs`.

Le seul avertissement de manifeste restant (`unused dependency
tracing-subscriber`) est **antérieur** à cette vague. L'avertissement `unused
dependency obrain-cognitive` a disparu dès que la dépendance a été **nommée dans
`src/`** (§2) — c'est la raison d'être de la couture.

### 1.3 Pourquoi une couture et pas un `use` dans un test

La feature `obrain-cognitive` de `this-rs` est un **alias de compatibilité** qui
n'apporte rien (`Cargo.toml`, commentaire au-dessus de la feature) : le crate
cognitif d'obrain n'était pas une dépendance. Un `use obrain_cognitive::…`
uniquement dans `tests/` ne compte pas, pour `cargo`, comme un usage du crate
(`unused_crate_dependencies` est par cible). `src/observations.rs` est donc
l'endroit où l'export est *réellement* consommé.

---

## 2. Les exports et signatures réellement nécessaires (RELU au SHA `c00d221b`)

### 2.1 Ce que le consommateur utilise

| chemin | signature | usage |
|---|---|---|
| `engram::SubstrateAtomicEventLedger` | `new(Arc<SubstrateStore>)` | le registre |
| | `apply_event(&[u8;16], &[u8], &[u8], u64, &[u8], u64) -> Result<LedgerOutcome, String>` | la bascule atomique |
| | `apply_avec_reference(…) -> Result<(LedgerOutcome, Option<ReferenceTentative>), String>` | réponse perdue → `resoudre_reference` |
| | `resolve_on(&[u8], &[u8;16]) -> Result<ResolvedState, String>` | état indéterminé, **scopé** |
| | `abandon_on(&[u8], &[u8;16]) -> Result<AbandonOutcome, String>` | abandon, **scopé** |
| | `resource_revision`, `resource_state` | rattrapage d'un store en retard |
| `engram::ObservationId` | `from_u128(u128)` / `as_u128()` | identité logique ⇄ `u128` |
| `engram::LedgerOutcome` | `Applied`, `AlreadyApplied{state, revision}`, `IdentityConflict{recorded_definition}`, `PreconditionFailed{current_revision}`, `Abandoned`, `Indeterminate` | six issues distinctes |
| `engram::ResolvedState` / `AbandonOutcome` | | résolution |
| `obrain_substrate::{SubstrateStore, ReferenceTentative}` | | ressource et preuve native |

`this::observations` ré-exporte ces noms et ajoute **trois** fonctions :
`ObservationLedger::from_store`, `observation_identity(u128)`, `resource_of_node(u64)`.

### 2.2 Ce que le consommateur NE peut PAS utiliser tel quel (relevé, non contourné)

1. **`AtomicEventLedger::resolve` / `abandon` / `complete_formation` sont
   SANS ressource** et rendent une erreur NOMMÉE sur le registre durable
   (`observation_substrate.rs:415-436`). L'autorité native est par-nœud. Le
   consommateur doit employer `resolve_on` / `abandon_on`. **Il manque
   `complete_formation_on`** : la transition PENDING → DONE d'une formation n'a
   aucun chemin durable.
2. **`CognitiveObservationAdapter::apply_formation` réserve en PENDING** et ne
   peut donc jamais atteindre `AlreadyFormed` sur ce registre, puisque la seule
   porte de sortie (`complete_formation`) est l'erreur ci-dessus. Constaté, pas
   contourné en silence.
3. **`ObservationDefinition` décrit une observation d'ENGRAMME** (ensemble de
   `NodeId` + erreur de prédiction). Elle n'a **pas de place** pour le contenu
   d'une observation de ROUTAGE (vecteur, paire, issue). Le registre étant
   générique par construction (« tout est octets opaques », `observation.rs:340`),
   le consommateur fournit **son** encodage versionné (`t3/harness-obs/v1`) et
   n'emprunte pas l'adaptateur cognitif, qui reste juste pour les engrammes.
4. **La ressource doit EXISTER avant `apply_event`** (`observation_substrate.rs`
   : « ressource inexistante » est un refus nommé). L'identité et l'effet restent
   atomiques entre eux ; l'existence du nœud est une étape antérieure, donc un
   crash entre les deux laisse un nœud sans identité — état que le consommateur
   doit savoir interpréter (nœud orphelin, pas observation appliquée).
5. **Une application = UN nœud** (limite 1, déclarée en tête du fichier amont) :
   aucune atomicité multi-ressources.
6. **Le registre durable déduplique PAR RESSOURCE, pas par identité.** Le même
   `K` sur une seconde ressource est appliqué une seconde fois (`Applied`), alors
   que le registre volatil de référence refuse (`AlreadyApplied`, ou
   `IdentityConflict` si la charge diffère). Les deux DIVERGENT : c'est mesuré au
   §3.5, pas transféré d'un autre SHA.

### 2.3 Ce que T3 ferme, et que le L3 déclarait ouvert

`tests/l3_persistance.rs:6-11` écrivait : « la séquence lire-puis-écrire n'est pas
atomique : deux écrivains simultanés… peuvent produire zéro ou deux écritures.
Une garantie réelle demanderait une contrainte d'unicité (ou un upsert
transactionnel) côté Obrain. » — `apply_event` **est** ce check-and-set atomique
sur (identité, révision attendue). C'est le gain opérationnel de T3 pour ce
consommateur, et il est démontré au §4 (rejeu sans seconde application).

---

## 3. L'arbitrage des quatre grandeurs

Elles étaient mélangées dans deux champs et trois accesseurs. Le tableau les
sépare ; chaque ligne est RELUE dans le code au SHA de la base.

| grandeur | type et source | ce qu'elle identifie | ce qu'elle n'est PAS |
|---|---|---|---|
| **clé de routage** | `TurnSignature::arm_key() -> String` (`signature.rs:166`), ou `CLASSE_INCONNUE` | la FAMILLE DE BRAS lue par le scoreur | une identité : `from_chat` rend **toujours** `Chat(General)` (`signature.rs:176-193`), donc `chat.general` est une **constante** ; `repr.unknown` est partagé par tout ce qui n'a pas de connaissance |
| **classe cognitive** | `Classification::class: Option<LearnedClass>` (`cognition.rs:169`) | une connaissance **constituée** (prototype enregistré) | une clé de lecture : `None` est un état de plein droit |
| **identité d'attribution** | `Decision::class_key() -> Option<String>` (`decide.rs:163-172`) | la classe à laquelle une observation est **imputée** | la clé lue ; elle vaut `None` dès qu'aucune connaissance n'est constituée |
| **identité logique d'observation** | `ObservationId([u8;16])` (`observation.rs:87-107`) | l'ÉVÉNEMENT d'observation, **indépendant du contenu** | une tentative : un rejeu de la même identité est la MÊME observation. Ni `Decision::id` (u128, identifie une DÉCISION), ni une empreinte |

### 3.1 La correspondance avec `K` (instruction persistante du lot A)

`ObservationId::from_u128` / `as_u128` : l'espace de valeurs est `u128`, comme
`K`. `this::observations::observation_identity(k: u128)` **encode** — il n'alloue
rien, ne tronque rien, n'utilise ni `pid` ni compteur. L'allocation et sa
persistance appartiennent à l'autorité qui possède le `u128`, et
`apply_event` écrit l'identité **dans la même bascule** que l'effet : « persistée
avant publication » est donc vrai par construction, pas par convention.

**Arbitrage reçu, et tenu** : `ObservationId` est l'identité canonique **dans son
domaine d'autorité** ; **la ressource ne fait pas implicitement partie de `K`**, et
`K = u128` est la **représentation**, pas l'autorité de domaine. Ce n'est pas une
garde de style : c'est mesurable, et c'est mesuré au §3.5.

**Statut de l'autorité de `K` — NON QUALIFIÉE (audit G)** : ce contrat ne suppose
à aucun moment qu'une identité durable est déjà qualifiée. `AutoriteK` est un
compteur sur chemin de fichier, sans domaine d'autorité ni verrou d'allocation
atomique. `this::observations` n'alloue rien et n'est pas une autorité : c'est un
encodage, en attente de l'implémentation corrigée (une seule sera fournie).

### 3.2 La contradiction qui reste ouverte (déléguée, pas tranchée par moi)

`Decision.cognitive_class` porte deux définitions incompatibles dans deux
documents du même crate :

* champ (`decide.rs:156-160`) : « la classe **effective** … celle que le scoreur a
  réellement lue pour ses bras ; `None` uniquement hors du cycle : `record` peut
  alors retomber sur `signature.arm_key()` » ;
* accesseur (`decide.rs:163-172`) : « `class_key()` = l'identité cognitive
  **constituée** … `None` = aucune connaissance constituée : `record` ne doit RIEN
  attribuer (jamais un repli sur `signature.arm_key()`) ».

Les deux ne peuvent pas être vrais d'un seul champ. **J'ai retenu l'accesseur**,
parce que c'est le seul des deux qui ne fabrique pas d'identité, et j'ai rendu le
champ cohérent avec lui (§3.3). La question de savoir s'il faut *deux* champs
(clé lue / identité d'attribution) revient à l'auteur de #387 : je ne l'ai pas
tranchée en ajoutant un champ.

### 3.3 Ce que l'arbitrage a changé dans le code (3 endroits, tous démontrés)

| # | fichier | avant | après | témoin |
|---|---|---|---|---|
| A | `decide.rs:432` | `cognitive_class = Some(request.class_key())` — repli sur `arm_key()` | `= request.class.clone()` — la classe DÉCLARÉE, sinon `None` | `decide_hors_cycle_sans_classe_declaree_n_attribue_rien` |
| B | `decide.rs::class_key()` | `cognitive_class.clone()` | filtre la sentinelle : `repr.unknown` n'est jamais une identité | `la_sentinelle_n_est_jamais_une_identite_meme_declaree` |
| C | `router.rs` | assignation dans la SEULE branche « servi » | assignation **une fois, avant `verdict()`** (les trois branches) | `consultatif_…`, `depasse_…` |

Aucune de ces trois modifications n'ajoute de règle cognitive : B lit la
définition de `CLASSE_INCONNUE` (« l'absence de représentation », `cognition.rs:26-28`),
A retire un repli que la doc de l'accesseur interdisait déjà, C déplace une
assignation.

### 3.4 Les deux chemins opérationnels, arbitrés

| chemin | ce que c'est | ce que ça n'est pas | conséquence |
|---|---|---|---|
| `from_chat` → `Chat(General)` | une **métadonnée de compatibilité constante** (le texte ne déduit plus rien depuis #387 : aucun lexique) | une classe cognitive | `arm_key()` reste lisible comme clé de bras neutre ; **jamais** comme identité d'attribution |
| `decide()` hors cycle, `class: None` | une décision dont l'appelant n'a **déclaré aucune** classe | une décision attribuable par défaut | `cognitive_class = None` ⇒ `record` n'attribue rien. Un hôte qui veut attribuer **déclare** `request.class` |

**Rupture assumée** : un hôte qui appelait `decide()` directement et comptait sur
le repli `arm_key()` perd son attribution — et c'est correct : il aurait appris
dans `chat.general`, une classe jamais constituée. Aucune migration silencieuse :
il doit poser `request.class`.

### 3.5 Identité et DOMAINE — la contre-épreuve inter-ressources (MESURÉ au pin)

`tests/t3_identite_domaine.rs`, sur `c00d221b`. La définition est tenue
**constante** partout où c'est le sens de la mesure : sur B, C1 et C2, la seule
variable est la ressource.

| cas | registre | situation | issue MESURÉE |
|---|---|---|---|
| A | durable | même `K`, même ressource, même définition | `Applied` puis `AlreadyApplied{1}` |
| B | durable | même `K`, **autre** ressource, même définition | `Applied` puis **`Applied`** |
| C1 | volatil | même `K`, autre ressource, même définition | `Applied` puis `AlreadyApplied` |
| C2 | volatil | même `K`, autre ressource, définition ≠ | `IdentityConflict` |
| D | durable | un `K` par opération, chacun sur sa ressource | `Applied` ×2, rejeux idempotents |

Trois lectures, toutes nécessaires :

1. **B ≠ C1/C2 : les deux registres divergent** sur « même `K`, autre ressource ».
   Côté durable la ressource porte la révision 1 ; côté volatil elle est à 0 —
   même situation, deux états, et c'est le durable qui est la référence.
2. **C2 le montre en creux** : le volatil juge l'identité **et le contenu** là où
   seule l'identité est en cause. Un registre qui répond `IdentityConflict` pour
   une ressource où rien n'a été appliqué ne peut pas servir de référence
   d'identité.
3. **Ni l'un ni l'autre ne fait de `K` une unicité globale**, parce que `K` ne
   porte pas son domaine. Un `K` adresse **une** ressource dans **un** domaine ;
   le réutiliser ailleurs est une violation de contrat que le durable **ne
   détecte pas**.

**Deux domaines, distincts, dont la liaison reste à établir** : le domaine
d'autorité LOGIQUE des observations (celui où `ObservationId` est canonique) n'est
pas le domaine backend PHYSIQUE Obrain (le magasin lié par `from_store`). Le lien
contractuel entre les deux n'est pas établi ici : `from_store` lie un registre à
UN magasin sans déduire le domaine logique, et `observation_identity` ne rattache
`K` à aucun backend. Aucune autorité concurrente, aucun registre cognitif n'est
créé par cette vague.

**Corollaire, non tranché ici** : la correspondance `K → ressource` doit être
durable et rejouable. Si un essai recrée un nœud après un crash survenu avant
l'application, le même `K` s'appliquera sur deux ressources — le cas B. On ne peut
pas dériver la ressource de `K` (le magasin alloue les identifiants ; mon témoin
de démarrage à froid a exactement cette fenêtre), et tenir un index `K → ressource`
serait un second registre. Le choix appartient à l'autorité de domaine, avec le
contrat T3 — je ne l'ai pas inventé.

---

## 4. Le témoin de démarrage à froid (DÉMONTRÉ)

`tests/demarrage_a_froid.rs` — un seul test, sept étapes, 0,6 s.

```
représentation inconnue → repli → résultat → formation native
      → persistance → rappel → influence sur la décision suivante
```

| étape | ce qui est exigé | ce qui est mesuré |
|---|---|---|
| représentation inconnue | `classer(repr, &[], 0.95, 1000)` → `class: None`, `formation: Some`, `Uncertainty::Formed(0.0)` | aucun prototype persisté au départ |
| repli | le routeur lit les bras de `repr.unknown` et **applique** `a/m1` | `d1.applied == true`, `used == a/m1` |
| **aucune attribution fictive** | `d1.class_key() == None`, `record` n'insère rien | `attributions == 0` ; le résultat du tour 1 n'a **pas** de classe |
| formation native | la proposition vient de `classer`, pas du test | `formation.vector ==` représentation observée |
| persistance | nœud prototype + identité appliquée, puis `commit_wal`, magasin **fermé** | `LedgerOutcome::Applied`, `revision == 1`, 1 prototype |
| identité durable | le rejeu de la MÊME identité ne forme pas deux fois | `AlreadyApplied{revision: 1}`, toujours **1** prototype |
| rappel | magasin **rouvert**, apprenant **neuf**, prototypes relus du graphe | `class == Some("repr.c0")`, `Established`, `revision == 1` |
| influence | même pool, même signature, seule la CLASSE a changé | `used == b/m2` (contre `a/m1` au tour 1), `class_key() == Some("repr.c0")` |
| Beta-Bernoulli | les `alpha`/`beta` semés sont **identiques** après toute la chaîne | comparaison bras par bras, `n` inclus |

### 4.1 Les contre-épreuves (les témoins échouent quand la propriété manque)

| mutation | résultat |
|---|---|
| seuil de rappel porté à `1.01` (le prototype n'est jamais rejoint) | **ÉCHEC** : `left: None, right: Some("repr.c0")` — « rappel : la représentation rejoint la connaissance constituée » |
| bras de `repr.c0` retirés (connaissance rappelée, aucun bras semé) | **ÉCHEC** : `left: ("a","m1"), right: ("b","m2")` — « le choix a CHANGÉ » |
| base intacte `50b2851a`, témoins d'attribution | **4 échecs** : `Some("repr.unknown")` (consultatif, dépassé, sentinelle) et `Some("chat.general")` (hors cycle) |

La troisième ligne est la plus importante : elle établit que les quatre témoins
d'attribution **mesurent** le défaut, et que les trois contrôles positifs
(servi sans connaissance, servi avec connaissance, `decide` avec classe déclarée)
passent **sur les deux arbres** — ils ne sont pas des faux positifs.

---

## 5. Ce qui n'a PAS été fait, et pourquoi

* **Aucune loi cognitive concurrente** : le classeur est `cognition::classer`,
  appelé tel quel (vecteurs + prototypes, seuil et quantification en paramètres).
  La seule « règle » ajoutée par le témoin est l'encodage du consommateur, et il
  est versionné et préfixé comme un encodage, pas comme une sémantique.
* **Aucune allocation d'identité nouvelle, aucune autorité concurrente** : `k`
  est fourni par le test (une CONSTANTE de banc, pas un `K` qualifié) ; le module
  encode, il n'alloue pas. Le **domaine** de `K` est *mesuré* (§3.5) : `K` ne le
  porte pas, le durable ne détecte pas sa réutilisation, et — audit G — `AutoriteK`
  (compteur sur chemin de fichier) n'est pas une identité durable qualifiée.
  J'attends l'implémentation corrigée unique ; je n'en fabrique pas une, et je ne
  crée ni registre cognitif ni autorité.
* **Aucun second registre** : le nœud prototype **est** la ressource ; son
  identité est une propriété du même nœud substrat.
* **La matrice transactionnelle complète et T6** ne sont pas touchés.
* **L'optimisation physique (remappage Hilbert / compaction) est HORS périmètre**
  de ce témoin : c'est l'étage 6 de la chaîne Learning natif, celui qui est ROUGE
  au SHA consolidé du principal (`bulk_sort_by_hilbert` repermute les membres sans
  remapper la zone des poids ni son empreinte → `EmpreinteDivergente` → quarantaine
  d'une connaissance valide, note `3ae9f1d2`, cause `f04e3170`). Aucun
  contournement dans le harness ; le témoin futur devra composer les six étages
  SANS perte de connaissance, sur le SHA consolidé.

---

## 6. Non-régression (MESURÉ)

| suite | commande | résultat | journal |
|---|---|---|---|
| `cargo check` consommateur | `-p this-rs --features obrain,objects-toolbox,observations` | **0 erreur**, 52,54 s | `check-consommateur.log` |
| `this-harness` complet | `cargo test -p this-harness` | **727 passés, 0 échec** (55 cibles, doctests inclus) | `harness-full-apres.log` |
| attribution | `--test chemins_attribution` | **7 passés** | `chemins-attribution-apres.log` |
| intégrité + L3 | `--test integrite_obrain --test l3_routeur --test l3_persistance` | **13 passés** (8 + 1 + 4) | `l3-apres.log` |
| L4 natif | `--test l4_routeur_natif` | **4 passés**, 3,21 s — dont `une_identite_inconnue_panique_au_lieu_de_s_assimiler` | `l4-apres.log` |
| L4a | `--test l4_transfert_relationnel` | **1 passé**, 505,56 s | `l4-apres.log` |
| démarrage à froid | `--test demarrage_a_froid` | **1 passé**, 0,21 s | `demarrage-a-froid.log` |
| identité / domaine | `--test t3_identite_domaine` | **1 passé** (5 cas A/B/C1/C2/D) | `identite-domaine.log` |
| `cargo fmt --check` | `-p this-harness -p this-rs` | **vert** | — |
| `cargo clippy --all-targets` | `-p this-harness -p this-rs` + features | **0 avertissement introduit** (seul reste `unused dependency tracing-subscriber`, **antérieur**) | `clippy.log` |

Le L4a a été exécuté **en entier** parce que `record` lit `d.class_key()` : c'est la
suite que l'arbitrage pouvait casser. 505,56 s pour 1 test, comme attendu.

---

## 7. Registre épistémique

| terme | contenu |
|---|---|
| **Démontré** | 4 échecs sur base intacte (attribution) ; 2 échecs sur contre-mutation (rappel, influence) ; rejeu `AlreadyApplied{1}` sans second prototype ; `alpha`/`beta` inchangés |
| **Mesuré** | `cargo check` 52,54 s, 0 erreur ; témoin de démarrage à froid 0,61 s ; 156 commits entre `7a795370` et `c00d221b` |
| **Relu** | `signature.rs:166,176-193` ; `cognition.rs:26-28,127,169-199,251-330` ; `decide.rs:110-114,156-172,432` ; `router.rs:868-872,984` ; `observation.rs:87-107,355-435` ; `observation_substrate.rs:79-105,145-160,163,281,312,358-436` ; `l3_persistance.rs:6-11` |
| **Interprété** | le gain de T3 *pour ce consommateur* est de fermer la fenêtre lire-puis-écrire du L3 (aucune mesure de concurrence n'a été exécutée ici) |
| **Non qualifié** | la décision sur la correspondance durable `K → ressource` ; l'atomicité multi-ressources ; `complete_formation_on` (n'existe pas) ; le comportement d'un hôte externe qui appelait `decide()` directement. Le **domaine de `K`** n'est plus dans cette ligne : il est mesuré au §3.5 |
