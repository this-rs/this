# Lot C — Raccordement du Learning au contrat natif #418

Étude + préparation, AUCUNE implémentation concurrente. Livrable consommable :
inventaire des primitives #418, mapping précis du témoin Beta-Bernoulli
(6286bc78) vers le contrat natif, contrats manquants nommés.

Références relues (source nommable, pas de mémoire) :
- Contrat #418 : `obrain-db` `origin/main` = `e4d2c1a9` (merge « Révision
  cognitive cohérente … (#418) »). Fichiers : `crates/obrain-cognitive/src/engram/{observation.rs, bridge.rs, manager.rs}`,
  `crates/obrain-substrate/src/writer.rs`.
- Témoin : `this-rs/_wt-learning-persistant` HEAD `6286bc78`
  (`tests/temoin_learning_persistant.rs`), obrain épinglé `7a795370`
  (`this/Cargo.toml:126-144`).
- Garanties transactionnelles du principal : `a5447cc6` (worktree
  `_wt/obrain-334-lot-d`, branche `feat/334-lot-d`), qui ajoute
  `crates/obrain-substrate/src/store.rs` (+3950 lignes) et `writer.rs` (+268).

---

## 1. Inventaire consommable des primitives #418

Tout vit dans `crates/obrain-cognitive/src/engram/` (crate `obrain-cognitive`),
**non atteignable depuis `this`** (n'est pas une dépendance de `this`, et
`obrain-engine` ne re-exporte pas ces types).

### 1.1 Identité et contenu (observation.rs)

| Symbole | Ligne | Signature (abrégée) | Rôle |
|---|---|---|---|
| `OBSERVATION_DEFINITION_VERSION` | 76 | `pub const …: u32 = 2` | version de la représentation canonique |
| `ObservationId` | 83 | `pub struct ObservationId(pub [u8; 16])` + `from_u128`/`as_u128`/`Display` | identité LOGIQUE d'événement, **contenu-indépendante** |
| `ObservationDefinition` | 107 | `version`, `new_nodes: Vec<NodeId>`, `prediction_error_bits: u64` + `new`/`canonical_nodes`/`canonical_bytes`/`fingerprint` | définition canonique versionnée du CONTENU (preuve d'égalité par octets) |
| `SourceRevision` | 180 | `pub struct SourceRevision(pub u64)` | révision attendue de la connaissance source (appartient à la tentative) |
| `ResultingState` | 187 | `ensemble: Vec<(NodeId,f64)>`, `strength`, `recall_count` + `canonical_bytes`/`from_canonical_bytes` | état canonique PERSISTANT résultant de la transformation |

### 1.2 Issues (observation.rs)

| Symbole | Ligne | Variantes |
|---|---|---|
| `ObservationOutcome` | 239 | `Applied` / `Replayed` / `IdentityConflict` / `RevisionConflict` / `RecordedNotMaterialized` / `Formed` / `AlreadyFormed` / `FormationPending` / `Abandoned` / `Indeterminate` |
| `LedgerOutcome` | 301 | `Applied` / `AlreadyApplied` / `IdentityConflict` / `PreconditionFailed` / `Abandoned` / `Indeterminate` |
| `AbandonOutcome` | 329 | `Abandoned` / `AlreadyApplied` |
| `ResolvedState` | 342 | `NotApplied` / `Applied` / `Abandoned` |

### 1.3 La frontière : primitive GÉNÉRIQUE du substrat (observation.rs)

`pub trait AtomicEventLedger: Send + Sync` (ligne 386) — octets opaques, **aucun
type cognitif**. Six méthodes :

```rust
fn resource_revision(&self, resource_id: &[u8]) -> Result<u64, String>;
fn resource_state(&self, resource_id: &[u8]) -> Result<Option<(Vec<u8>, u64)>, String>;
fn apply_event(&self, event_id: &[u8;16], resource_id: &[u8], definition: &[u8],
               precondition_revision: u64, resulting_state: &[u8],
               resulting_revision: u64) -> Result<LedgerOutcome, String>;
fn resolve(&self, event_id: &[u8;16]) -> Result<ResolvedState, String>;
fn abandon(&self, event_id: &[u8;16]) -> Result<AbandonOutcome, String>;
fn complete_formation(&self, event_id: &[u8;16]) -> Result<bool, String>;
```

Les cinq propriétés exigées (SÉPARÉMENT, doc ligne 395-412) : ATOMICITÉ,
ISOLATION, VISIBILITÉ, DURABILITÉ, RÉCUPÉRATION (`resolve` tranche un
indéterminé ; une réservation seule ne suffit pas).

`CognitiveObservationAdapter<L: AtomicEventLedger>` (ligne 469) : sérialise
`ObservationId`/`ObservationDefinition`/`ResultingState` vers la primitive et
interprète les issues — `new`, `apply_formation`, `apply`, `complete_formation`,
`resolve`, `abandon`. Préfixes d'effet : `0x01` révision, `0x02` formation DONE,
`0x03` formation PENDING (lignes 512-516).

`InMemoryAtomicEventLedger` (ligne 663) : **implémentation de référence
volatile, PAS une implémentation de production** (doc ligne 51).

### 1.4 Le pont (bridge.rs)

`EngramObservationBridge` (ligne 61) — `MutationListener` qui traduit chaque
événement de mutation en co-activation. `observe(&self, event, observation_id:
Option<ObservationId>) -> BridgeObservation` (ligne 194) :
- `observation_id = None` → FORMATION simple (`record_activation`), aucune
  identité forcée ;
- `observation_id = Some(id)` + voie expérimentale activée → RÉVISION identifiée
  via `revise_with_id`, sinon FORMATION identifiée (réservation puis activation).

`BridgeObservation` (ligne 310) : `Ignored` / `ActivationRecorded` /
`FormationSucceeded` / `Revised(ObservationOutcome)` / `Replayed` /
`Ambiguous` / `Failed`.

La voie `experimental_revision` est **désactivée par défaut** (`with_experimental_revision`,
ligne 84-91) : sans opt-in, le pont fait UNIQUEMENT de la formation.

### 1.5 Le manager (manager.rs)

| Symbole | Ligne | Rôle |
|---|---|---|
| `EngramRevision` | 102 | `engram_id`, `revision`, `members`, `signature` — résultat d'une révision cohérente |
| `RevisionError` | 116 | `EngramAbsent` / `InvalidObservation` / `ValidationFailed` / `PersistenceFailed` / `RetryExhausted` |
| `with_observation_ledger` | 157 | injecter la primitive durable (défaut : `InMemoryAtomicEventLedger`, ligne 150) |
| `observation_revision` | 165 | révision courante connue du registre (à passer en `source_revision`) |
| `revise` | 367 | révision SANS identité (reconsolidation + signature + index, `set_engram_state`) |
| `catch_up_store` | 449 | répare une matérialisation en retard sur l'état ENREGISTRÉ au registre |
| `revise_with_id` | 504 | révision AVEC identité : `apply` atomique (check-and-set identité+révision) |

`revise_with_id` (signature exacte, ligne 504) :

```rust
pub fn revise_with_id(
    &self,
    observation_id: ObservationId,
    engram_id: EngramId,
    new_nodes: &[NodeId],
    prediction_error: f64,
    source_revision: SourceRevision,
) -> Result<(ObservationOutcome, Option<EngramRevision>), RevisionError>
```

### 1.6 Ce que le substrat DOIT fournir (écart 7a795370 ↔ a5447cc6)

Primitives qui manquent à `7a795370` et n'existent que dans `a5447cc6`
(`crates/obrain-substrate/src/writer.rs` de lot-d) :

| Primitive | lot-d (a5447cc6) | 7a795370 |
|---|---|---|
| `set_engram_state(id, members, weights)` — membres+poids en UN record WAL-first indivisible | writer.rs:2694 | **absent** (seul `set_engram_members` membres-seuls, writer.rs:2657) |
| `read_engram_state(id) -> Option<EngramState>` — lecture cohérente membres+poids sous un verrou | writer.rs:2768 | **absent** (seul `engram_members`) |
| `publier_si_precondition_intacte` / `publier_deux_proprietes_atomiquement` / `resoudre_reference` / `reference_tentative` / `EffetResolu` | store.rs (lot-d) | **absents** |

---

## 2. Mapping précis témoin Beta-Bernoulli → contrat natif #418

Le témoin (`tests/temoin_learning_persistant.rs`, `ApprisNatif`) est un
**contrôle Beta-Bernoulli** : sa LOI (Thompson sur les comptes `succes`/`echecs`)
vit entièrement dans `this-harness`. Le contrat #418, lui, porte la **discipline
transactionnelle d'identité d'observation**, PAS la loi. Le mapping porte donc
sur la *publication* de l'observation, pas sur la loi de décision.

| Écriture générique du témoin | Équivalent natif #418 | Statut du mapping |
|---|---|---|
| `cle(scope, id)` = identité textuelle `"{len}:{scope}|{len}:{id}"` | `ObservationId` (`[u8;16]`, `from_u128`) — l'`id: u128` de `Decision` encode l'événement, le `scope` la ressource | **MAPPABLE** (le `u128` du cycle `Attribution` est l'identité logique ; `scope`/`base` = `resource`) |
| Dédup manuelle par identité : `relire_engram(evenement)` puis `panic!` sur contenu incompatible | `apply_event` → `Replayed` (même id+déf) / `IdentityConflict` (même id, déf ≠) / `RevisionConflict` (précondition) | **REMPLACÉ** (le `panic!` du témoin devient une issue typée) |
| `check_write()` (fencing de bail, `writer_lease`) AVANT toute écriture | précondition atomique de `apply_event` (identité + `precondition_revision` sous la même unité) | **COMPLÉMENTAIRE, pas équivalent** : le fencing est un contrôle d'entrée d'écrivain ; la précondition #418 est applicative (révision). Les deux doivent coexister. |
| `set_edge_property(succes)` / `set_edge_property(echecs)` — read-modify-write NON atomique des compteurs synapse | `apply_event` (check-and-set atomique sur révision) sur la ressource du bras | **NON COUVERT aujourd'hui** : le témoin écrit des compteurs d'ARMES (bandit), pas un état d'engramme. #418 révise des ENGRAMMES (membres+poids). Voir contrats manquants. |
| `create_node("engram")` + `set_node_property` (classe/provider/modele/resultat/autorite/generation/estampille/base) | `ObservationDefinition` (contenu canonique : nœuds + erreur) + effet `ResultingState` (préfixe cible + état) | **PARTIELLEMENT** : `ObservationDefinition` ne porte que `new_nodes`+`prediction_error` ; la PROVENANCE du témoin (autorite, generation, estampille, base) n'est PAS un champ du contrat #418. |
| `create_node`/`create_edge` (graphe générique, auto-commit par appel) | `EngramStore::mutate` + `set_engram_state` (persistance membres+poids atomique sous verrou) | **NON SUBSTITUABLE tel quel** : le témoin (7a795370) n'a pas `set_engram_state` ; il n'y a pas de publication atomique multi-écritures. |
| `Attribution::{record,recevoir,reserver,confirmer}` + `indetermine`/`resoudre` | `ResolvedState` / `resolve` / `FormationPending` / `complete_formation` (réservation → activation → confirmation) | **MAPPABLE** : la machine d'état du cycle `Attribution` a un homologue exact dans `ObservationOutcome` (réservation PENDING, rejeu, abandon, indéterminé → `resolve`). |

### Ce qui reste de la LOI harness (et qui doit le rester)

- Le scoreur Thompson (`beta_draw` sur `ArmStats{alpha,beta}`) : loi de décision
  du harness, **pas** un objet du contrat #418.
- Les comptes `succes`/`echecs` = le contrôle Beta-Bernoulli : c'est la LOI du
  harness ; #418 ne les connaît pas (il traite des engrammes, pas des bras).
- L'écriture d'engramme avec PROVENANCE (autorite/generation/estampille/base) :
  propre au harness ; à conserver, mais à faire passer par un primitif atomique
  si on veut la même garantie d'atomicité que #418.

---

## 3. Contrats manquants (nommés)

1. **`AtomicEventLedger` adossé au substrat** : le contrat #418 définit la
   primitive GÉNÉRIQUE (`AtomicEventLedger`), mais `origin/main` ne fournit que
   `InMemoryAtomicEventLedger` (volatile) + 2 implémentations de test. Le
   `EngramManager` démarre sur le mock (`manager.rs:150`). **MANQUE** : une
   implémentation de production de `AtomicEventLedger` au-dessus du substrat
   (WAL-first, `apply_event` atomique). C'est la condition du « pont durable ».

2. **Garanties transactionnelles 7a795370 → a5447cc6** : le témoin épingle
   `7a795370`, qui n'a ni `set_engram_state` (membres+poids indivisibles) ni
   `read_engram_state`, ni `publier_si_precondition_intacte`. **MANQUE** : le
   bump du pin `this/Cargo.toml:126-144` vers la révision porteuse de ces
   garanties, et l'exposition de ces primitives à travers `this::storage::obrain`.

3. **Publication atomique multi-écritures pour la PROVENANCE** : le témoin écrit
   1 nœud classe + 1 nœud bras + 1 nœud engramme + 1 arête synapse + propriétés,
   en auto-commit par appel. `publier_deux_proprietes_atomiquement` (lot-d) ne
   couvre que deux propriétés ; il n'existe **aucun** équivalent « un événement =
   un lot atomique de créations nœud+arête+propriétés ». **MANQUE** : une unité
   atomique qui porte l'engramme + sa provenance + les compteurs, ou l'acceptation
   explicite d'une sémantique non-atomique documentée.

4. **`CognitiveEngine` / lois cognitives non exposées à `this`** : rappel déjà
   documenté (inventaire 89d169d7) — `obrain-cognitive` n'est pas une dépendance
   de `this`, et `obrain-engine` ne re-exporte pas `CognitiveEngine`. **MANQUE** :
   le re-export du trait (ou la dépendance), pour que le pont `bridge::observe`
   et `revise_with_id` soient appelables depuis `this` sans réimplémenter la loi.

5. **Le pont `observe` lui-même** : `EngramObservationBridge::observe` est un
   `MutationListener` du crate `obrain-cognitive`, sous `#[cfg(feature = "engram")]`.
   Pour que le harness le branche, il faut exposer un constructeur (manager +
   ledger durable + opt-in `experimental_revision`) accessible depuis `this`.
   **MANQUE** : le point de câblage harness → `observe` (aucun aujourd'hui).

---

## 4. Bornes respectées (auto-contrôle)

- **Aucune loi cognitive concurrente** : rien n'est développé ici ; le témoin
  reste Beta-Bernoulli (loi harness), la loi cognitive reste dans obrain.
- **Aucun registre d'observations concurrent** : pas de nouveau stockage ;
  l'inventaire constate que #418 fournit déjà `AtomicEventLedger` (à adosser),
  et que `Attribution` (harness) reste le seul registre de cycle.
- **Aucune transaction GQL générique qualifiée de publication conditionnelle
  native** : le témoin (`create_node`/`set_node_property`/`create_edge`/
  `set_edge_property`) est explicitement une écriture générique NON atomique ;
  la publication conditionnelle native (`apply_event`, `publier_si_precondition_intacte`)
  n'est PAS prouvée sur `7a795370` (elle exige `a5447cc6`). Le mapping le
  distingue formellement (§ 2, ligne « NON SUBSTITUABLE tel quel »).

## 5. Préservation

`c8fec53d`, `6286bc78` : intacts (étude seule, aucun commit). Aucune
modification de `Attribution` ni du moteur. Ce document + la note PO associée
sont les seuls livrables.
