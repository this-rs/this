# Garanties runtime du harnais — inventaire des preuves (issue #285)

Ce document confronte ce que `this-harness` **annonce** en matière de garanties
d'exécution (annulation, bornes temporelles, isolation, supervision) à ce qui est
**réellement exécuté** par les tests et la CI. Il ne propose aucun changement : c'est
un inventaire. Une garantie qui n'est vérifiée que par une compilation `wasm32` n'est
pas une garantie d'exécution, et ce document le dit là où c'est le cas.

Mesuré sur `docs/harness-contrats` (parent `origin/main` = `bd387e8`), puis re-vérifié
sur la branche d'intégration `fix/285-profils-runtime` (tête `b34e6de`). Chemins relatifs
à la racine du dépôt ; `session.rs` désigne `crates/this-harness/src/session.rs`,
`ports.rs` désigne `crates/this-harness/src/ports.rs`, `ci.yml` désigne
`.github/workflows/ci.yml`.

**Mise à jour (24/11).** Sur cette base, trois cases ont bougé : (c) la dégradation sans
minuteur est désormais **signalée** à l'exécution (`ProfilRuntime::exiger` sur le chemin de
`send`, testé par `profil_delai.rs`) ; (e) le temps **monotone** est distingué des dates
civiles (`Clock::now_mono_ms`, testé par `temps_monotone.rs`) ; (b) la « fermeture de page »
est déclarée non testable en l'état (raison précise au §3). La case (f) reste hors périmètre
du crate. Le §1 et le §2 reflètent l'état antérieur à ces corrections ; les verdicts du §3
font foi.

**Mise à jour du 28 décembre 2026.** Les sections 1 et 2 conservent les chiffres
de l’inventaire initial. Les sections 3 et 5 décrivent les six scénarios partagés
actuels et leur exécution sur un `LocalSet` Tokio.

Le point de départ vérifié : les 26 fichiers de `crates/this-harness/tests/` portent
**280** `#[test]` (comptés par `grep -rc`), et **aucun** n'est gaté par un
`#[cfg(target_arch = "wasm32")]` ni par `wasm-bindgen-test` (grep nul sur le dossier
`tests/`). Ils tournent donc tous en natif. Le détail de ce constat est au §2.

---

## 1. Les quatre profils de capacités runtime de l'hôte

Le harnais ne fait aucune entrée/sortie lui-même (`lib.rs:1-11`) : tout ce qui touche au
monde passe par un port. Quatre capacités sont exigées de l'hôte, avec des degrés
d'exigence différents.

### 1.1 Timer (horloge monotone + `sleep`)

**Ce que le cœur exige.** Une `Clock` avec deux méthodes : `now_ms()` (« maintenant », en
millisecondes) et `sleep(ms)` (une attente), plus un `nonce()` (`session.rs:108-126`).
Sans `sleep` réel, les chiens de garde ne peuvent pas être armés : la doc du trait le
dit explicitement — « les chiens de garde sont alors éteints et les relances partent sans
délai » (`session.rs:111-113`).

**Ce qu'un hôte peut ne pas fournir.** Un `sleep` qui rend `None`. C'est le cas de la
cible wasm32 : `SystemClock::sleep` y rend `None` (`session.rs:160-163`), car le crate
n'embarque pas `wasm-bindgen-futures` (`session.rs:145-146`). Un hôte wasm qui veut la
borne temporelle injecte sa propre horloge (`setTimeout`) par `Harness::with_clock`
(`session.rs:1046`, `session.rs:146`).

**Ce qui se dégrade alors.** Sans minuteur, la borne de **temps** n'existe pas : un port
qui pend retient le tour jusqu'à l'annulation, et un `settle` qui pend (non coupé par
l'annulation, puisqu'un run annulé doit lui aussi être rendu) retient `Stopped`. C'est la
limite documentée dans `docs/harnais-mode-auto.md:401-407`, qui renvoie à la même limite
portée par `Recorder` (`RECORDER_TIMEOUT_MS`, `session.rs:426`). L'annulation, elle,
reste fonctionnelle **sans** minuteur : `Cancel::cancel` réveille les attentes
(`ports.rs:34-37`), testé par `mode_auto.rs::l_annulation_coupe_un_routeur_qui_pend`.

**Garantie annoncée mais inapplicable.** La borne temporelle (`Limits::budget_ms`,
`silence_ms`, `no_progress_ms`, `tool_timeout_ms`) est **silencieusement dégradée** en
l'absence de minuteur, pas refusée. Un hôte wasm qui oublie `with_clock` obtient un
harnais qui *semble* borné (les `Limits` sont là) alors qu'aucune borne de temps ne
sonne. La dégradation est documentée, mais rien ne la **signale** à l'exécution : c'est
un défaut de la garantie « le budget est une fin » (`lib.rs:32`) sur ce profil.

### 1.2 Annulation coopérative

**Ce que le cœur exige.** Un transport et des outils qui consultent le drapeau `Cancel`
pendant leurs attentes. `Transport::stream` reçoit `cancel` (`ports.rs:134-139`),
`Toolbox::call_with_cancel` le reçoit aussi (`ports.rs:250-260`). Un transport qui
l'ignore n'est « pas faux, seulement plus lent à s'arrêter » (`ports.rs:131-133`).

**Ce qu'un hôte peut ne pas fournir.** Un transport qui n'écoute pas `cancel` du tout
(sourd). Le harnais le traite : après `INTERRUPT_GRACE_MS` (10 s, `session.rs:47`), le
tour est abandonné et le dit. Testé par
`garde.rs::un_transport_sourd_a_l_annulation_est_abandonne_apres_la_grace`.

**Ce qui se dégrade alors.** Rien de caché : l'abandon est nommé (`Stop::Interrupted`).
La seule dégradation est le délai (la grâce), pas l'absence d'arrêt.

**Garantie annoncée mais inapplicable.** Les deux ports de **préparation** — le hook de
contexte (`TurnContext::before_turn`, `session.rs:141`) et le compacteur
(`Compactor::compact`, `ports.rs:278`) — **n'avaient pas de paramètre `cancel`** au
moment de cet inventaire : un hook ou un compacteur qui ne rend jamais la main retenait
le run même après `interrupt()`. C'est exactement le ticket #291, corrigé en parallèle :
voir §4.

### 1.3 Isolation des outils

**Ce que le cœur exige.** Une part de `Toolbox` qui **panique** ne doit pas faire tomber
le routage des autres. `part_specs` et `part_declarations` enveloppent les appels dans
`catch_unwind` et rendent une liste vide sur panique (`ports.rs:317-331`). Un enregistreur
qui panique n'arrête pas le run (`guarded`, `session.rs:427-434`).

**Ce qu'un hôte peut ne pas fournir / ce que le cœur ne peut pas borner.** Deux cas sont
**explicitement documentés comme non couverts** (`ports.rs:320-322`, `session.rs:430-434`) :
1. une part qui **boucle sans fin** dans `specs()` — la méthode est synchrone, rien ne
   peut la borner ;
2. un build `panic = "abort"` (wasm32 inclus), où la panique n'est pas rattrapable.

**Ce qui se dégrade alors.** Sur `panic = "abort"`, la panique d'une part **tue le
processus** : aucune frontière ne la contient. Il n'existe **aucun test** de ce cas (et
il ne peut pas y en avoir un qui survive au crash). Le repli documentaire est honnête
mais ce n'est pas une frontière d'isolation : c'est une exclusion déclarée.

### 1.4 Supervision (chiens de garde)

**Ce que le cœur exige.** Trois bornes de temps par tour (silence, sans-progrès, plafond
d'outil) et une borne de budget de run, plus le budget de contexte. Constantes :
`SILENCE_MS` (120 s, `session.rs:50`), `NO_PROGRESS_MS` (10 min, `session.rs:68`),
`TOOL_TIMEOUT_MS` (5 min, `session.rs:79`), `WATCH_TICK_MS` (1 s, `session.rs:98`).
En natif, un fil dédié (`this-harness-timer`) tient les échéances et réveille
(`session.rs:170-238`).

**Ce qu'un hôte peut ne pas fournir.** Le minuteur lui-même (wasm32, cf. §1.1).

**Ce qui se dégrade alors.** La supervision temporelle est éteinte ; seuls restent la
borne de tours, la borne de contexte (synchrone) et l'annulation.

---

## 2. Inventaire : ce qui est réellement EXÉCUTÉ

Trois sources confrontées : les 26 fichiers de tests, le workflow CI, et ce qui n'est
couvert nulle part.

### 2.1 Les tests d'intégration : 26 fichiers, 280 tests, tous natifs, tous en exécuteur monofil

Les 26 fichiers de `crates/this-harness/tests/` (280 `#[test]` au total) tournent dans un
**exécuteur monofil `!Send`** : `futures::executor::block_on`, présent dans 23 des 26
fichiers (grep `block_on`). Ce n'est **pas** un `LocalSet` tokio — le crate n'a aucune
dépendance tokio (`crates/this-harness/Cargo.toml:32-36` ne liste que `futures` et
`this-llm-providers` en dev). La mention `LocalSet` n'existe qu'en commentaire, pour dire
qu'un serveur *pourrait* y envelopper la boucle (`ports.rs:122-125`) : **aucun test ne
vérifie cet hébergement serveur sous `LocalSet`**.

Une tranche minimale de cette suite (5 scénarios, `tests/commun/mod.rs`) est désormais
aussi exécutée dans un navigateur par `tests/navigateur.rs` (`wasm-bindgen-test`, voir
§5) ; le reste de la suite (le gros des 280 tests) reste natif seulement.

La seule exception à « tout est natif » est un test **unitaire** natif-only dans
`session.rs` : `un_reveil_qui_panique_ne_tue_pas_le_minuteur` (`session.rs:3186`),
gaté `#[cfg(not(target_arch = "wasm32"))]`, qui vérifie que le fil du minuteur survit à
un réveil qui panique. Il tourne sous `cargo test --lib`, jamais en wasm (mais rien ne
tourne en wasm de toute façon).

### 2.2 Ce que la CI exécute réellement

| Garantie | Exécutée où | Preuve |
|---|---|---|
| Boucle, annulation, relance, file, arrêt nommé | natif (Linux, `block_on`) | `ci.yml:135` `cargo test --features ${{ matrix.features }} --test '*' -- --test-threads=1` ; tests `scenario.rs`, `garde.rs`, `gardes.rs` |
| Chiens de garde (silence, sans-progrès, plafond outil, budget temps) | natif, horloge factice + **une** exécution horloge système réelle | `garde.rs::un_flux_muet_est_interrompu_en_disant_pourquoi`, `garde.rs::un_outil_qui_depasse_son_plafond_rend_delai_depasse`, `garde.rs::l_horloge_du_systeme_arme_vraiment_la_garde` (celle-ci sans `FakeClock`, elle arme le fil natif) |
| Routage mode Auto (pool/settle/record qui pendent, annulation, horloge figée) | natif | `mode_auto.rs::un_pool_qui_pend_ne_bloque_pas_le_tour`, `mode_auto.rs::un_settle_qui_pend_ne_retient_ni_stopped_ni_busy`, `mode_auto.rs::l_annulation_coupe_un_routeur_qui_pend`, `mode_auto.rs::une_horloge_figee_ne_gele_pas_le_routeur` |
| Isolation par panique (specs/declarations/enregistreur/outil) | natif | `residus.rs::a_part_whose_specs_panic_does_not_block_the_others`, `residus.rs::a_panicking_recorder_does_not_stop_the_run`, `robustesse.rs::un_outil_qui_panique_ne_laisse_pas_un_fil_invalide` |
| Bornes dégénérées, transport muet en boucle, run lâché pendant l'enregistreur | natif | `robustesse.rs::des_bornes_degenerees_se_terminent_en_disant_leur_arret`, `robustesse.rs::un_transport_muet_en_boucle_est_borne`, `robustesse.rs::un_run_lache_pendant_l_enregistreur_dit_quand_meme_son_arret` (horloge `NoTimer`) |
| Tests **unitaires** du crate (dont le minuteur natif) | natif (Linux, macOS, Windows) | `ci.yml:132` `cargo test --lib …` ; `ci.yml:553` `cargo test --lib --features all,wami` (cross-platform) |
| Compilation **wasm32** du harnais | **seulement compilée** (jamais exécutée) | `ci.yml:688` `cargo check -p this-agent -p this-harness --target wasm32-unknown-unknown` ; `ci.yml:734` `cargo check -p this-harness --target wasm32-unknown-unknown --no-default-features` ; lint de liste noire `ci.yml:92` (`scripts/lint-harness-portability.rs`, qui bannit `std::process`, `std::fs`, `std::net`, `std::thread`, `std::time::SystemTime`… `lint-harness-portability.rs:22-33`) |
| Tests d'intégration sur **macOS/Windows** | **absents** (Linux seulement) | `ci.yml:556-557` `if: runner.os == 'Linux'` avant `cargo test … --test '*'` ; sur macOS/Windows seul `--lib` tourne (`ci.yml:553`) |
| Exécution dans un **navigateur** (`wasm-bindgen-test`) | **5 scénarios partagés** (job `wasm32_browser`) | `tests/navigateur.rs` ; scénarios dans `tests/commun/mod.rs`, aussi appelés en natif par `robustesse.rs`. Voir §5 pour ce que cela prouve et ne prouve pas |

### 2.3 Ce qui n'est couvert nulle part

- L'arrêt effectif des **processus enfants** côté adaptateur natif (voir §3, case f).
- Le comportement du harnais quand la **page est fermée** en pleine exécution (voir §3,
  case b).
- `panic = "abort"` et la boucle synchrone infinie dans `specs()` (documentés non couverts,
  jamais exécutés — voir §1.3).
- L'hébergement serveur sous `LocalSet` tokio (mentionné en commentaire, jamais testé).

---

## 3. Les six cases d'acceptation du ticket

| # | Case d'acceptation | Verdict | Preuve / manque |
|---|---|---|---|
| a | Même suite comportementale en navigateur WASM et en natif `LocalSet` | **vérifié sur les six scénarios partagés** | `tests/navigateur.rs` et `tests/po_localset.rs::shared_wasm_fixtures_on_native_localset` exécutent les mêmes fonctions de `tests/commun/mod.rs` (voir §5). Les autres tests natifs ont leur propre périmètre. |
| b | Tests transport muet, Recorder/settle suspendu, interruption, fermeture de page, nouvelle requête après arrêt | **preuve, sauf « fermeture de page »** | transport muet : `garde.rs::un_flux_muet_est_interrompu_en_disant_pourquoi` et `robustesse.rs::un_transport_muet_en_boucle_est_borne` ; Recorder suspendu : `residus.rs::a_silent_recorder_delays_the_run_by_a_bounded_time`, `robustesse.rs::un_run_lache_pendant_l_enregistreur_dit_quand_meme_son_arret` ; settle suspendu : `mode_auto.rs::un_settle_qui_pend_ne_retient_ni_stopped_ni_busy` ; interruption : `scenario.rs::interrupt_arrete_le_run_et_le_dit`, `garde.rs::un_transport_sourd_a_l_annulation_est_abandonne_apres_la_grace` ; nouvelle requête après arrêt : `residus.rs::an_interrupt_between_two_runs_is_ignored_and_does_not_poison_the_next_one`, `scenario.rs::un_message_tenu_part_au_tour_suivant`. **Fermeture de page : non testable en l'état.** `wasm-bindgen-test` (`run_in_browser`, `tests/navigateur.rs`) n'offre aucun moyen de fermer/décharger la page en cours de test puis d'asserter : une page fermée détruit l'instance wasm, rien ne peut observer la suite. Le comportement qui compte — la future `send` lâchée quand l'hôte cesse de la poller — est couvert nativement par `gardes.rs::une_future_abandonnee_rend_la_place_et_le_dit` et `gardes.rs::une_future_lachee_pendant_un_outil_laisse_un_fil_valide`. |
| c | Hôte sans timer : garantie dégradée explicite **ou** refus du profil | **preuve (dégradée explicite, signalée à l'exécution)** | Décision enregistrée (24/11) : dégradée **explicite** — le run continue, et un `Hint` dit que le délai n'est pas appliqué. `ProfilRuntime::exiger(Besoin::Delai)` est évalué sur le chemin réel de `send_with_images` (`session.rs`) d'après `Clock::has_timer()` ; `SystemClock::has_timer` = `cfg!(not(wasm32))`. Testé par `profil_delai.rs::sans_minuteur_le_delai_non_applique_est_signale_et_le_run_continue` et `avec_minuteur_aucun_signal_de_delai_non_applique`. Le refus du profil (option B du ticket) n'est pas retenu : refuser chaque run d'un hôte wasm casserait tout ; la garantie dégradée est dite, jamais un délai annoncé mais inapplicable. |
| d | `panic=abort` et outils synchrones bloquants : frontière d'isolation **ou** documentés non couverts | **preuve (documentés non couverts) ; frontière limitée** | Documenté : `ports.rs:320-322` (boucle synchrone infinie non bornable, `panic=abort` non rattrapable) et `session.rs:430-434` (idem pour l'enregistreur). Frontière d'isolation par `catch_unwind` **testée** : `residus.rs::a_part_whose_specs_panic_does_not_block_the_others`, `robustesse.rs::un_outil_qui_panique_ne_laisse_pas_un_fil_invalide`. Mais il n'existe **aucune** frontière réelle pour `panic=abort` ni pour la boucle synchrone : c'est de la documentation, pas une isolation. |
| e | Temps monotone distingué des dates civiles + horloge simulée en tests | **corrigé (24/11)** | `Clock::now_mono_ms()` (natif : `Instant` via `lib.rs::mono_now_ms` ; défaut du trait = `now_ms`, pour ne casser aucune horloge) est désormais la source de **toute** la comptabilité des bornes — budget, silence, sans-progrès, plafond d'outil, échéances (`session.rs`). `now_ms()` reste civile (epoch) et ne sert plus qu'à **dater** (`at_ms`, `session.rs:3378`). Testé par `temps_monotone.rs::un_saut_d_horloge_civile_ne_declenche_pas_la_garde_de_silence` et `…_n_epuise_pas_le_budget` : une horloge à deux aiguilles dont l'heure civile bondit de 1 000 s en plein run ne coupe ni n'épuise rien (le monotone n'a avancé que de 100 ms). Preuve par mutation : rebrancher `watch` ou `run_started`/`horloge` sur `now_ms()` tue les tests. |
| f | Arrêt effectif des processus enfants côté adaptateur natif | **hors périmètre du crate** | Aucun adaptateur de processus enfant dans le crate : grep `child\|process\|spawn\|kill` sur `src/` ne trouve que le fil du minuteur (`session.rs:194`) et le thread de test (`session.rs:3204`). Le harnais ne fait aucune I/O (`lib.rs:1-11`) : la future se termine, mais rien ne garantit qu'un sous-processus lancé par un outil de l'hôte est tué. L'arrêt des descendants appartient à l'adaptateur natif de l'hôte (futur/tokio), pas à la boucle — le ticket l'admet (« côté adaptateur natif »). |

---

## 5. Ce que la suite navigateur prouve / ne prouve pas

Les six scénarios de `crates/this-harness/tests/commun/mod.rs` tournent dans trois contextes.

- En natif, `tests/robustesse.rs` les appelle directement.
- Dans `tests/po_localset.rs`, chaque scénario est lancé par `spawn_local` sur un
  `LocalSet` Tokio. Le test vérifie sur quel fil il s’exécute.
- Dans Chrome sans interface, `tests/navigateur.rs` les appelle via `wasm-bindgen-test`.

Pour vérifier les deux chemins natifs et lire le nom de chaque scénario sur le serveur,
lancer `cargo test -p this-harness --test robustesse --test po_localset -- --nocapture`.

Lancement local avec
`wasm-bindgen-test-runner` de la version exacte de `wasm-bindgen` du `Cargo.lock`,
Chrome et un chromedriver compatible :
`CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=wasm-bindgen-test-runner cargo test -p this-harness --target wasm32-unknown-unknown --test navigateur`.
Configurer `CHROMEDRIVER` si nécessaire. En CI : job `wasm32_browser`.

Cinq scénarios couvrent la boucle. Un transport muet s’arrête après un tour et trois
relances. Le fil reste valide après mille appels d’outils en un tour. Une interruption
avant le lancement laisse le tour suivant démarrer. Une interruption pendant un outil
permet un nouveau `send`. Enfin, la boucle rend la main lorsque le run est abandonné
pendant un `Recorder::stopped` suspendu.

Le sixième scénario, `les_rejeux_rup_sont_independants`, vérifie un certificat RUP,
change le signe d’un littéral dans une prémisse et attend un refus. Après restauration
de la prémisse, le même certificat doit être accepté. Cette vérification appelle
`verify_witness` directement. Elle ne mesure ni le temps de recherche ni les allocations.

**Prouvé** : la logique de la boucle (arrêt nommé, un seul `Stopped`, place rendue,
drapeau d'annulation remis à zéro, fil valide) s'exécute et donne le même résultat une
fois compilée en wasm32 et pilotée dans un navigateur, avec un exécuteur à sondage borné.

**Non prouvé** (ne pas le déduire de la suite navigateur) :

- **Aucun minuteur réel** : les scénarios utilisent une horloge factice ou `NoTimer`
  (`sleep` rend `None`). Les chiens de garde temporels (silence, sans-progrès, plafond
  d'outil, budget) et `RECORDER_TIMEOUT_MS` ne sont pas exercés dans le navigateur ; un
  hôte qui branche `setTimeout` via `with_clock` n'est pas testé.
- **Pas de `panic=abort`** ni de rattrapage de panique : `catch_unwind` n'existe pas sur
  wasm32 (une panique y est fatale), donc les scénarios d'isolation par panique
  (`un_outil_qui_panique…`, `un_puits_qui_panique…`) restent natifs seulement.
- **Pas d'arrêt de processus enfants** : le harnais n'en lance aucun ; la case (f) de
  l'issue reste non couverte, natif seulement par nature.
- La fermeture de la page en cours d’exécution reste hors du test.
- Les six scénarios communs ne couvrent pas toute la suite native, en particulier le
  mode Auto et la suspension de `settle`. Les deux sessions simultanées et la reprise
  d’un instantané sont testées séparément dans `po_localset.rs`, en natif.
- Un seul navigateur (Chrome) ; ni Firefox ni Safari.

---

## 4. Renvoi : l'annulation des ports de préparation (#291)

Le cas « hook de contexte / compacteur qui ne rend jamais la main » du §1.2 est corrigé
en parallèle sur la branche `fix/harness-budget-interrupt`, commit
`c3ba56e` (« fix(harness): borner et rendre annulables turn_context et compact (#291) »).
La correction ne change pas la signature des traits : elle enveloppe l'attente dans une
course `race(port, cut(clock, ROUTER_TIMEOUT_MS, cancel))` pour `turn_context` et
`compact`, et relit l'annulation juste après, arrêtant le run en `Interrupted` avant le
transport. Ce document la cite comme **preuve en cours** de l'annulation coopérative des
ports de préparation, sans la dupliquer : le détail des tests vit sur cette branche
(`robustesse_ports.rs`).

---

## 5. Fan-out : exécution par lots d'outils en lecture (#524)

### Principe

Quand le modèle demande plusieurs outils dont les effets déclarés sont tous `Read` ou
`Note` (c'est-à-dire `parallel_safe`), le harnais les regroupe dans un lot et les exécute
en concurrence coopérative — un seul thread, `join_all` borné par `Limits::max_parallel`
(défaut 4). Les outils en écriture (`Write`, `Exec`, `Network`) ou sans déclaration
forment toujours un lot de taille 1 (chemin séquentiel inchangé).

Le regroupement est une **fonction pure** (`batches::plan_batches`) : elle reçoit les
appels et les spécifications enrichies, et rend des lots ordonnés. Les règles de découpe :

1. Un outil non `parallel_safe` forme toujours un lot de taille 1.
2. Des appels consécutifs `parallel_safe` sont groupés dans le même lot.
3. Si un appel `parallel_safe` référence l'`id` d'un appel antérieur du même lot dans
   ses arguments (dépendance de données), le lot est coupé avant lui.

### Garanties

| Garantie                      | Comment c'est prouvé                               |
|-------------------------------|-----------------------------------------------------|
| Ordre des `ToolResult`        | `ordre_des_tool_result_est_celui_du_modele` (4 lectures) |
| Fil valide (chaque id a sa réponse) | `fil_valide_apres_lot_parallele` + `annulation_pendant_lot_laisse_fil_valide` |
| Pas de `RefCell` à travers un `.await` | Revue du code ; `execute_prepared` documente l'invariant |
| Empreinte cohérente           | `lot_de_lectures_stable_pas_de_hint` / `lot_de_lectures_etat_change_emet_un_hint` |
| Mélange séquentiel/parallèle  | `melange_ecriture_lectures_ecriture` (W-R-R-W → 3 lots) |
| Lot de 1 = chemin inchangé   | `lot_de_taille_1_chemin_sequentiel` + 967 tests existants inchangés |
| wasm32                        | `cargo check --target wasm32-unknown-unknown` passe |

### Phases d'un lot > 1

```
 Phase 1 — préparer (séquentiel)      gate + intention pour CHAQUE appel
 Phase 2 — exécuter (parallèle)       join_all par tranches de max_parallel
 Phase 3 — finaliser (séquentiel)     ToolResult + étape, dans l'ordre du modèle
```

L'empreinte du lot est vérifiée après Phase 3 : si le `before` du premier appel diffère
du `after` du dernier, un `Hint { kind: Other }` signale le changement sans casser le run.

### Mesure : un tour à 4 lectures

Avec l'horloge simulée (`FakeClock`) et un outillage en mémoire, 4 lectures parallèles
dans un lot prennent **< 10 ms** wall-clock. L'entrelacement coopératif est visible dans
le fait que les 4 `ToolUse` sont émis séquentiellement (Phase 1), puis les 4 `call()`
sont lancés dans le même `join_all` (Phase 2), et les 4 `ToolResult` sont émis dans
l'ordre (Phase 3). En I/O réelle (réseau, disque), le gain vient de l'entrelacement des
points de suspension : pendant qu'un outil attend sa réponse réseau, le scheduler coopératif
avance les autres. Un lot de 4 lectures réseau de 100 ms chacune prendrait ~100 ms au lieu
de ~400 ms séquentielles.

### Fichiers de preuve

- `crates/this-harness/src/batches.rs` — 17 tests unitaires de `plan_batches`
- `crates/this-harness/tests/batches_paralleles.rs` — 7 tests d'intégration
- `crates/this-harness/src/session.rs` — boucle par lots dans `pump`, lignes ~2858-3066
