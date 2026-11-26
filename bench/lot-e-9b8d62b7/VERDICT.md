# Lot E — qualification post-fusion de `main` (9b8d62b7)

**Verdict : ACCEPTÉ SOUS RÉSERVE, avec un défaut de contrat DÉMONTRÉ et corrigé sur branche (main non touchée).**

Le SHA `9b8d62b711bfa64906cb38088ed874ee3b5b2a2e` est qualifié : les dix propriétés demandées
ont été **exécutées** (pas déduites de la CI), 10/10 vertes, plus 701 tests du crate `this-harness`
vertes. Le seul rouge observé sur l'arbre intact est **mon propre témoin**, qui démontre un écart
entre la promesse de `Decision::class_key()` et le comportement de deux branches de `TurnRouter::route`.

---

## 0. Discipline Git — les quatre vérifications (recopiées)

Dans le worktree isolé créé pour ce lot (`git worktree add … 9b8d62b7 --detach`) :

```
$ git rev-parse --show-toplevel   → /Users/triviere/projects/wt-lote-e
$ realpath .                      → /Users/triviere/projects/wt-lote-e
$ git rev-parse --abbrev-ref HEAD → HEAD          (détachée : aucun nom de branche)
$ git rev-parse HEAD              → 9b8d62b711bfa64906cb38088ed874ee3b5b2a2e
```

Dépôt principal (jamais modifié, jamais poussé) :
`/Users/triviere/projects/this-rs/this`, branche `feat/cognition-sans-mots-cles`, HEAD `dfc44a77`,
`git status --porcelain` vide à l'ouverture.

**Interdits respectés** : aucun `checkout -- .`, `restore`, `stash`, `clean`, `reset --hard`, aucun `push`.
Les seules écritures dans le dépôt principal ont été `git fetch --prune` (mise à jour des
références distantes : deux branches distantes déjà supprimées en amont ont été retirées du
suivi local) et `git worktree add`. Les commits de ce lot sont sur une branche dédiée, par
chemins explicites (§8). Journal : `git-verifications.log`.

**Constat à ne pas confondre avec mon lot** : pendant la qualification, le dépôt principal a
**bougé sous moi** — il était sur `feat/cognition-sans-mots-cles` (`dfc44a77`, arbre propre) à
l'ouverture, il est sur `chore/lot-g-convergence-ab` (`7e5732b9`, arbre sale : lots A/B en cours)
à la clôture. Ce n'est pas mon fait (je n'ai écrit aucun fichier de travail là-bas) : c'est un
autre écrivain. Mon worktree est isolé et n'en dépend pas ; `origin/main` est resté `9b8d62b7`.

---

## 1. Ce qui est qualifié, exactement

| objet | valeur |
|---|---|
| SHA qualifié | `9b8d62b711bfa64906cb38088ed874ee3b5b2a2e` (`origin/main`) |
| contenu | `#385` (`9b8d62b7`, banc obrain) empilé sur `#387` (`aa65d685b271c47b2ddf99d046e0080ce5d5e8aa`, squash) |
| outil | `rustc 1.100.0 (0ef1bc386 2026-11-09)` / `cargo 1.100.0 (3acc79c0c 2026-11-05)` |
| machine | Darwin 25.5.0, arm64 (Apple M-series) |
| `CARGO_TARGET_DIR` | `/Users/triviere/projects/_lote-e-target` (isolé, jamais partagé) |
| `Cargo.lock` | **non versionné** (`.gitignore:8`) — résolution locale, copie sauvée : `Cargo.lock.resolu.txt` (sha256 `87f5f890e81eb4002744643daedac9109fa0084e77e60b4eb8bab9ecf8d764ec`) |
| obrain épinglé | `7a79537075e76d089269a483506ab51de109e437` (git, `Cargo.toml:126-144`, cohérent dans le lock) |

**Résolu, pas supposé** : `Cargo.lock` étant ignoré, aucune qualification ne peut être transférée
d'un poste à l'autre sans comparer ce fichier. Il est archivé avec les journaux.

---

## 2. Les dix propriétés demandées — exécutées

Commande unique pour les quatre suites lourdes (L3, L3-persistance, L4 natif, L4a) :

```
cargo +1.100.0 test --features obrain,objects-toolbox \
  --test l3_persistance --test l3_routeur --test l4_routeur_natif --test l4_transfert_relationnel \
  -- --test-threads=1
```

| # | propriété | témoin exécuté | résultat |
|---|---|---|---|
| 1 | classification cognitive | `cognition::tests::*` (10 tests lib) | **ok** |
| 2 | propagation de la classe au scoreur | `la_representation_change_la_decision_a_capacites_identiques`, `l_attribution_suit_la_decision_pas_la_derniere_classe_consultee` | **ok** |
| 3 | décisions différentes à capacités identiques | idem (deux représentations, même pool, même capacités → deux classes) | **ok** |
| 4 | repli après quota | `un_refus_de_quota_de_modele_repart_sur_un_autre_modele_de_la_meme_instance`, `le_repli_reutilise_la_classe_de_la_decision_initiale`, `un_compte_epuise_ne_declenche_aucun_repli_de_modele`, `un_429_non_qualifie_n_est_jamais_pris_pour_un_quota` | **ok** |
| 5 | échec provider | `un_serveur_en_erreur_repart_ailleurs_et_le_message_suivant_ne_retombe_pas_dessus`, `une_panne_qui_n_est_pas_celle_du_modele_ne_change_pas_de_modele`, `un_texte_deja_montre_interdit_le_repli_d_un_modele_indisponible` | **ok** |
| 6 | absence de connaissance | `sans_representation_l_incertitude_est_dite_et_le_routeur_route_quand_meme`, `deux_formations_non_enregistrees_n_ecrivent_aucune_observation`, `controle_positif_une_identite_constituee_ecrit_une_observation` | **ok** |
| 7 | représentation invalide | `une_representation_invalide_n_est_jamais_apprise`, `quantification_zero_ne_forme_aucune_classe_commune`, `la_similarite_ne_deborde_pas_et_distingue_l_incomparable` | **ok** |
| 8 | **L2** | `apprentissage_l2.rs` — 7 tests | **ok** |
| 9 | **L3** | `l3_persistance.rs` (1) + `l3_routeur.rs` (4) | **ok** |
| 10 | **L4a** | `l4_transfert_relationnel.rs::l4a_qualification_transfert_et_recuperation` (1) | **ok** |

Détail des 10 tests obrain (arbre intact, `run-root-obrain.log`) :

```
l3_persistance   : ok. 1 passed; 0 failed   (0.37 s)
l3_routeur       : ok. 4 passed; 0 failed   (8.35 s)
l4_routeur_natif : ok. 4 passed; 0 failed   (6.57 s)   dont un « should panic » attendu
l4_transfert     : ok. 1 passed; 0 failed   (422.12 s)
EXIT_ROOT_TESTS=0
```

Re-mesuré après correctif (`run-root-obrain-apres.log`) : 10/10 vertes, `EXIT_ROOT_APRES=0`, L4a 315.58 s.

---

## 3. Suite complète du crate `this-harness` (701 vertes, 1 rouge : le témoin)

```
cargo +1.100.0 test -p this-harness --no-fail-fast -- --test-threads=1
```

| arbre | cibles | passed | failed | ignored | exit | journal |
|---|---|---|---|---|---|---|
| `9b8d62b7` intact + témoin | 54 | **701** | **1** (le témoin) | 3 (doc-tests) | **101** | `run-harness-full-pristine.log` |
| + correctif (§5) | 54 | **702** | **0** | 3 (doc-tests) | **0** | `run-harness-full-apres.log` |

`mode_auto.rs` (106 tests, dont les six du repli après quota et les quatre de panne fournisseur) :
**106 passed, 0 failed** dans les deux arbres.

---

## 4. Tests ignorés et features nécessaires (ce que la CI ne voit pas)

**Mesuré par lecture de `.github/workflows/ci.yml` au SHA qualifié**, pas par la CI passée :

1. **L3 / L4 ne tournent dans AUCUN job.** Les quatre fichiers portent
   `#![cfg(all(feature = "obrain", feature = "objects-toolbox"))]` (`tests/l3_routeur.rs:1`,
   `l3_persistance.rs`, `l4_routeur_natif.rs`, `l4_transfert_relationnel.rs`). Or :
   - le job `obrain` (l. 844-892) exécute seulement `cargo check -p this-rs --features obrain`
     et `cargo test -p this-rs --features obrain --lib storage::` — ni `objects-toolbox`, ni `--test`;
   - le job `coverage` (l. 310) exécute `cargo llvm-cov --workspace --features all,wami,this-module-harness/wasmi,this-harness/providers`
     — `all` **n'inclut pas** `obrain` (`Cargo.toml:239`) ;
   - le job `test` utilise `all,wami` sur le paquet racine.
   → **10 tests jamais exécutés par la CI** avant ce lot. Ils le sont ici pour la première fois.
2. `this-harness` : 3 fichiers compilent à **0 test** sans la feature `providers`
   (`catalogue_reel.rs:22`, `raccordement_transport.rs:25`, `transport_moteur_simule.rs:13` :
   `#![cfg(all(feature = "providers", not(target_arch = "wasm32")))]`). Ils tournent dans le job
   `coverage` qui passe `this-harness/providers`. **Non exécutés ici** (hors périmètre : ils exigent
   un moteur réel ou une socket locale) — dits « non qualifiés », pas « verts ».
3. `navigateur.rs` : `#![cfg(target_arch = "wasm32")]` → 0 test en natif, exécuté par le job
   `wasm32_browser`. Non qualifié ici.
4. `#[ignore]` réels dans le crate : `catalogue_reel.rs:203`, `raccordement_transport.rs:189/237/296/361`
   (raccordement réel opt-in) — invisibles sans `providers`, donc 0 « ignored » dans mes totaux.
5. 3 **doc-tests** ignorés (`conformance.rs:12`, `lib.rs:41`, `session.rs:1169`) : c'est le seul
   « ignored » des 54 cibles.

---

## 5. Défaut trouvé — DÉMONTRÉ, puis corrigé sur branche

### 5.1 L'écart

Deux promesses de `#387` doivent concorder :

* `cognition.rs`, `Classification::class_key()` : « `None` … jamais une classe commune
  d'apprentissage. Le consommateur (routeur, mémoire) doit propager `None` **sans le replier sur
  `repr.unknown`** pour l'attribution. »
* `decide.rs`, `Decision::class_key()` : « `None` = aucune connaissance constituée : `record` ne
  doit RIEN attribuer. »

Or `TurnRouter::route` (`router.rs`) réécrit `cognitive_class` **dans la seule branche « tour servi »**.
Les branches **consultative** (`honored == false`) et **dépassée** (`RouteWhy::Superseded`) rendent la
décision telle que `decide_free` l'a construite, et `decide_free` y a posé
`Some(request.class_key())` — c'est-à-dire la **clé de lecture des bras**, qui vaut `repr.unknown`
quand aucune connaissance n'est constituée.

### 5.2 Le témoin discriminant

`crates/this-harness/tests/lot_e_temoin_attribution.rs` (112 lignes) — contraste deux branches,
même routeur, même absence de connaissance (`MemoryLearning`, qui n'implémente pas `classify`) :

| test | arbre intact | arbre corrigé |
|---|---|---|
| `controle_positif_un_tour_servi_sans_connaissance_n_attribue_aucune_classe` | **ok** | ok |
| `temoin_un_tour_consultatif_sans_connaissance_n_attribue_aucune_classe` | **FAILED** | **ok** |

Message mesuré sur l'arbre intact (`run-temoin-attribution-avant.log`) :

```
branche consultative : aucune connaissance ne doit être attribuée, obtenu Some("repr.unknown")
(la clé neutre "repr.unknown" est une clé de LECTURE des bras, pas une identité)
test result: FAILED. 1 passed; 1 failed; 0 ignored ... EXIT_TEMOIN_AVANT=101
```

### 5.3 Portée réelle — pourquoi ce n'est PAS « critique » au sens opérationnel

**Relu** : aucun `Learning` de production n'attribue dans ces branches.
`MemoryLearning::record` journalise sans classer ; `Appris` (L2) et `ApprisObrain` (L3) n'insèrent
que si `d.used.is_some()` **et** `class_key()` est `Some` ; et la branche `Superseded` ne pose pas
d'état ouvert, donc `settle` n'y rend rien. Le repli après quota (`fall_back`) construit une décision
**jetable** (`QuotaFallback` ne porte que route/why/reason, `router.rs`) : elle n'est ni enregistrée
ni réglée — donc la clé `repr.unknown` n'y nourrit aucun bras.

C'est donc un **défaut de contrat public, latent** : il mord dès qu'un `Learning` décide sur
`record` seul, et il rend faux un commentaire que le prochain implémenteur lira.

### 5.4 Correctif minimal (une assignation déplacée)

```diff
         let current_eligible = decision.alternatives.iter()
             .any(|a| a.rejected.is_none() && same_pair(&a.pick, &current));
 
+        // L'identité cognitive est portée par la décision DÈS sa construction, avant
+        // toute branche de sortie. […] `None` = `record` n'attribue rien.
+        decision.cognitive_class = class.clone();
+
         let (why, apply) = self.verdict(
@@
                 decision.used = used;
-                // L'identité cognitive de l'attribution : `None` quand aucune
-                // connaissance n'est constituée …
-                decision.cognitive_class = class.clone();
```

Aucune autre ligne de production n'est touchée (`fix.patch`, 9 insertions / 4 suppressions).

### 5.5 Une contradiction que je NE tranche PAS

`decide()` est **public**. Appelé hors du cycle (`DecideRequest::class == None`), `decide_free`
pose `cognitive_class = Some(signature.arm_key())` — donc `class_key()` rend `Some("chat.general")`
pour une décision qui, par sa propre doc, « ne doit RIEN attribuer ». La doc du champ
(`decide.rs:150-156`) autorise explicitement ce repli de compatibilité ; la doc de `class_key()`
l'interdit. Les deux textes sont dans le même commit.

**Non corrigé, non qualifié** : trancher demande une décision d'architecture (la métadonnée de
compatibilité a-t-elle le droit de devenir une identité d'apprentissage ?). Ce n'est pas un
correctif « minimal » ; c'est une question à poser à l'auteur de `#387`. Aucun témoin ne mesure
de dommage aujourd'hui : je le signale comme **contradiction de documentation à trancher**.

---

## 6. Réserve de `#387` (« L3/L4 non qualifiés ») — levée

`#387` écrivait : « L3/L4 … clé encore sur les classes lexicales et leur `record` lit
`d.signature.arm_key()` — réparation en cours, pas terminée ».

**Mesuré faux au SHA qualifié** : `grep -rn "arm_key()" tests/*.rs` ne rend plus aucune lecture
d'attribution ; les quatre fichiers lisent `d.class_key()` (`l3_routeur.rs:373,501,681`,
`l4_routeur_natif.rs:458,516`), et les 10 tests passent. La réserve est **périmée** : elle décrit
un état antérieur au squash.

Ce qui reste vrai, et que je maintiens comme réserve **nouvelle** :

* `TurnSignature::from_chat` rend désormais **toujours** `TaskClass::Chat(ChatIntent::General)`
  (`signature.rs:169-186`). Un hôte qui n'implémente pas `Learning::classify` (aucun dans ce dépôt :
  seuls `NoLearning` et `MemoryLearning` existent, aucun ne le surcharge) route donc **toute**
  conversation sur la clé neutre `repr.unknown` et **n'attribue plus rien**.
  C'est le contrat voulu (« aucun lexique ne classe »), mais c'est un **changement de comportement
  silencieux** pour l'hôte externe : ses bras rangés sous `chat.debug`/`chat.explore` deviennent
  illisibles d'un coup, sans événement qui le dise. **Interprété** (le consommateur est hors dépôt).
* `tests/l3_routeur.rs:484` exige `class_key().expect("identité cognitive attendue")` : ce témoin
  dépend d'un `Learning` qui **constitue** une identité. Il ne dit rien du cas « aucune connaissance ».

---

## 7. Conservation de `#386` — vérifiée, pas supposée

`#386` (branche `feat/cognition-l2-l3`, head `45674c43af75dd9f3d6a838cef2adfc9e9f454c9`) est
**CLOSED**, pas fusionnée ; `#387` est un **squash**. L'ascendance ne prouve donc rien : j'ai comparé
le **contenu**.

```
git diff --stat 45674c43 9b8d62b7 -- <les 6 fichiers de #386>
 apprentissage_l2.rs          | 54 ++++--
 l3_routeur.rs                | 47 ++++-
 l4_routeur_natif.rs          | 258 ++++++++++++++++++++------
 3 files changed, 271 insertions(+), 88 deletions(-)
```

`routeur_cycle_vie.rs`, `l3_persistance.rs`, `l4_transfert_relationnel.rs` : **identiques**.
Sur les trois modifiés, la comparaison des **noms de tests** ne montre que des **ajouts** :

```
--- l4_routeur_natif.rs
> la_probabilite_latente_ne_depend_pas_du_nom_de_l_identite
> la_reproduction_est_exacte_sous_la_meme_graine
```

Comptage : `#386` = 7 + 2 + 1 + 4 + 1 + 1 = **16 tests** (15 annoncés dans le corps de PR + 1) ;
`9b8d62b7` = 7 + 2 + 1 + 4 + 4 + 1 = **19**. **Aucun test perdu, trois gagnés.** Conservation DÉMONTRÉE.

---

## 8. Livraison

Branche : `qualif/lot-e-9b8d62b7` (dans le worktree `/Users/triviere/projects/wt-lote-e`,
parent `9b8d62b7`). Commit : **`db5cc77e3d92c4ff3c9a6876ab859aa8d2dc7111`** (+ ce fichier).
`main` n'est pas modifiée ; **aucun push**.

Fichiers livrés (commits par chemin explicite) :

* `crates/this-harness/tests/lot_e_temoin_attribution.rs` — le témoin discriminant (2 tests).
* `crates/this-harness/src/routing/router.rs` — le correctif minimal (9+/4−), commenté.
* `bench/lot-e-9b8d62b7/` — journaux bruts, patch, lock résolu, ce verdict.

---

## 9. Registre épistémique

| affirmation | registre | source |
|---|---|---|
| les 10 tests L3/L4/L4a passent | **MESURÉ** | `run-root-obrain.log`, `-apres.log` (EXIT 0) |
| 701 tests du harness passent sur l'arbre intact, 1 échoue | **MESURÉ** | `run-harness-full-pristine.log` (EXIT 101) |
| 702 passent après correctif | **MESURÉ** | `run-harness-full-apres.log` (EXIT 0) |
| la branche consultative pose `Some("repr.unknown")` | **DÉMONTRÉ** | témoin qui échoue si le correctif manque, + contrôle positif vert |
| L2/L3/L4 ne tournent dans aucun job de CI | **RELU** | `ci.yml:310,844-892`, `Cargo.toml:239` |
| aucun `Learning` de production n'attribue dans ces branches | **RELU** | `router.rs:1536-1600`, `l3_routeur.rs:368-378` |
| `from_chat` rend toujours `chat.general` | **RELU** | `signature.rs:169-186` |
| l'hôte externe perdrait ses bras `chat.*` | **INTERPRÉTÉ** | conséquence de ce qui précède ; le consommateur n'est pas dans ce dépôt |
| la contradiction `decide()` hors cycle | **RELU** | `decide.rs:150-168`, `decide.rs:432` — **non tranchée** |
| `catalogue_reel`, `raccordement_transport`, `transport_moteur_simule` | **NON QUALIFIÉ** | exigent `--features providers` ; hors périmètre |
| `navigateur.rs` | **NON QUALIFIÉ** | exige wasm32 ; hors périmètre |

**Ce que je ne prétends pas** : que la CI aurait vu ce défaut (elle ne lance pas mon témoin) ;
que la refonte « sans dictionnaire » est validée scientifiquement (les hypothèses H1-H6 de L4a sont
**imprimées**, pas assertées — et trois sont RÉFUTÉES, ce que le test déclare explicitement comme
n'invalidant rien) ; que `#386` est fusionnée (elle est fermée).
