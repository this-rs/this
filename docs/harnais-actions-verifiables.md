# HARNESS-V : contrôler avant l'effet, sans inventer la preuve

Plan PO : `23c4d349-45f1-4f1a-b451-aec25294050c`.
RFC V1 : `2e96fefb-63db-4fa6-8878-816642134ebe`.

## Frontière architecturale

Les capacités et garanties réutilisables appartiennent au harness de This.
Atelier n'en est qu'une composition de référence : aucune règle du contrôle
ci-dessous n'a besoin d'un écran, d'un nom de module Atelier ou d'Obrain.
Le stockage, les outils et les vérifications propres à l'environnement restent
branchés par des ports ; cela ne justifie pas une seconde boucle d'agent.

## V1 : une garde composable, pas une nouvelle autorité

`GuardedToolbox` enveloppe un `Toolbox` avec un `ToolGuard` fourni explicitement
par l'hôte. La garde examine l'appel avant son transfert à la boîte intérieure.
Elle rend `Ok(())` pour continuer ou `Err(motif)` pour refuser, y compris si un
contrôle préalable a échoué. Un refus est un `Outcome::refused`, pas un succès
accompagné d'un avertissement. Son motif sera visible : ne jamais y mettre de secret.

Les trois entrées, `call`, `call_with_cancel` et `call_with_context`, passent par
la même garde. L'annulation avant l'entrée ou avant le transfert interdit l'effet.
Elle rend une issue `failed`, conformément au contrat d'annulation des outils,
et non un refus d'autorité.
Le contexte de livraison d'un appel original reste celui de cet appel : l'index
et l'origine opaque ne sont ni fabriqués ni sérialisés. Un appel sans contexte
reste sans contexte ; notamment, un sous-appel de recette n'acquiert pas l'origine
de la réponse qui a demandé la recette.

Les paramètres, le nom et l'identifiant de l'appel ne sont pas réécrits en V1.
Une réécriture générique pourrait changer la cible après un contrôle d'autorisation
et faire diverger l'appel demandé de celui réellement exécuté.

Le décorateur relaie les specs, déclarations, grants dynamiques et le **même**
registre partagé des identifiants lus. Il ne crée ni permission ni registre
concurrent. Dans `Harness`, la porte d'autorisation existante s'applique toujours.
`Ok(())` signifie uniquement que cette garde n'a pas opposé de refus : ce n'est
ni un consentement humain ni une preuve que l'effet attendu a eu lieu.
Les grants du harnais sont lus avant la garde. Une révocation survenue pendant
son attente n'est pas automatiquement relue par ce décorateur : la délégation
des grants dynamiques ne promet pas une révocation instantanée intra-appel.

### Composition et périmètre de la garantie

```text
Harness -> contrôle des outils offerts et des grants -> GuardedToolbox -> outil
                                                       | refus : aucun appel intérieur
```

La garde doit être posée à la frontière des effets que l'hôte veut contrôler.
Envelopper seulement une macro extérieure ne rend pas ses appels internes
magiquement visibles : pour une recette, placer la boîte gardée **sous**
`CatalogToolbox`, à la place de son outillage effectif. Même principe pour
un exécuteur composé. Toutes les voies d'accès à l'effet doivent utiliser cette
boîte ; conserver et utiliser un accès non gardé permet de la contourner.

Deux compositions différentes peuvent donc partager le même mécanisme : un
outillage simple ou plusieurs boîtes routées par `Toolboxes`. Ni l'une ni l'autre
n'exige de logique fonctionnelle propre à Atelier.

### Ce qu'une garde de provenance peut vérifier

Une implémentation d'hôte peut exiger une origine de type attendu, résoudre une
référence source dans le périmètre autorisé, puis refuser si cette résolution
échoue. La seule présence de `DeliveryOrigin` n'atteste rien : le cœur ne lit pas
son contenu, et un préfixe dans les arguments n'est pas cette origine.

Le décorateur ne persiste pas la provenance. Il ne remplace ni les assertions
sourcées et versionnées de la mémoire conversationnelle, ni leurs vérifications
de source, ni les garanties du stockage.

### Annulation, délais et isolation

Dans `Harness::run_tool`, le plafond d'appel et l'annulation existants englobent
la boîte gardée. Un appel direct au décorateur ne reçoit pas pour autant un
minuteur : ne pas annoncer un timeout qui n'a pas été installé.
Une garde qui bloque synchroniquement ou un build `panic=abort` ne sont pas
transformés en exécution isolée par un décorateur asynchrone.

### Ce qui reste explicitement hors garantie

- Les moteurs qui exécutent leurs outils eux-mêmes pendant `Transport::stream`
  (famille A) ne passent pas par ce décorateur : leur porte exige une qualification
  propre.
- Les effets atteints par une boîte non enveloppée ou un autre client ne sont
  pas contrôlés par cette garde.
- Le `Recorder` existant reste un journal au mieux au niveau du port ; son
  implémentation peut être durable sans être append-only ou immuable.
- Un acquittement d'outil n'est pas une transaction avec un effet distant.
  Un résultat inconnu reste inconnu : pas de rejeu aveugle.
- Cette garde n'est ni un boot obligatoire, ni une promotion automatique de
  protocole, ni un graphe général de causalité.

## V1 : preuve pure et étapes inconnues

`Step.inconnu` décrit un résultat non acquitté. Les fonctions publiques du module
`this_agent::evidence` doivent protéger elles-mêmes cette frontière : une étape
inconnue ne doit ni prouver une écriture ni blanchir un refus ou un échec antérieur,
même si ses empreintes sont incohérentes et différentes.

La portée du correctif est l'API pure : `Run::verdict` filtrait déjà les étapes
inconnues avant de consulter cette preuve. La contre-épreuve n'établit donc pas
un faux succès dans une app déployée. Aucun champ sérialisé ni variante publique
n'est ajouté pour corriger cette frontière.

## Qualification

La qualification distingue code compilé, tests exécutés et app branchée.
Mesuré le 03/12/2026 sur un worktree isolé issu de `be8e3d9c`, avec Rust
`1.100.0 (0ef1bc386 2026-11-09)` sur macOS aarch64 :

| Vérification | Résultat et portée |
|---|---|
| Référence avant modifications : `this-harness --lib` | 236 tests réussis |
| Contre-tests de preuve avant correction | 6 échecs attendus, contrôle positif réussi |
| Revue indépendante de la première correction | 2 régressions reproduites puis corrigées avant livraison |
| Contre-tests de preuve après correction finale | 9 réussis |
| Suite native `this-agent` et `this-harness`, doctests compris | **1 163 réussis, 0 échec, 4 ignorés**, 69 résumés ; sortie cargo 0 |
| Nouveau banc de composition | 14 tests réussis, y compris les sous-appels de `CatalogToolbox` |
| Mutation : refus de garde remplacé par transfert à l'outil | Test de refus rouge ; source restaurée au même SHA-256 ; suite finale verte |
| Compilation `wasm32-unknown-unknown` du harness | Réussie |
| Compilation wasm du nouveau banc | Réussie ; **pas d'exécution navigateur** |

Commandes de qualification, avec le compilateur explicite ci-dessus et des
répertoires de compilation séparés pour natif et wasm :

```sh
cargo test --locked --offline -p this-agent -p this-harness -- --test-threads=1
cargo check --locked --offline --target wasm32-unknown-unknown -p this-harness --lib
cargo check --locked --offline --target wasm32-unknown-unknown -p this-harness --test guarded_toolbox
```

Le dépôt ne versionne pas son `Cargo.lock`. Un verrou local a été généré hors
ligne avant la référence, puis conservé inchangé pour ces commandes : SHA-256
`efab6b09f5e3e245b995f8e3db72008530b0cebc74bb2c12d573ef3f49b723a2`.
Ces résultats qualifient cette résolution, pas toute résolution future.

Journal natif final : `/private/tmp/harness-v-native-final.log`, SHA-256
`6e28eb285b261a65c71f6dc795d7c5ccdb1c3f6db109c3efdacf4a6b1d1ba905`.
Les autres journaux et le relais de coordination sont référencés dans le plan PO.
Les trois fichiers implémentation/banc qualifiés sont :

- `evidence.rs` : `1514652a8efb0d969b2a2a35c6654e4bc35177ec023481f8f1c8b25573c3bdc0` ;
- `guard.rs` : `69f89db6e60ee1ab2cd3348dbd1159019120a1d3b58b86963ca5a7c1b8314861` ;
- `guarded_toolbox.rs` : `42d27d4543bb8adaf9d10a24355ffc34f7931530e74542136bd52b19d28151de`.

Cette livraison ne qualifie ni un provider réel, ni un moteur de famille A, ni
l'Atelier installé. Aucune app n'a été activée ou déployée. Un test Rust nu
compilé pour wasm ne constitue pas un test exécuté dans un navigateur.

## Suite du programme, non livrée par V1

Contrats complets d'action et reçus de preuve ; dépendances et révision des
connaissances ; réflexivité opérationnelle et reprise revalidée ; protocoles
évalués, bornés et réversibles. Chaque incrément doit partir d'un manque
reproduit, réutiliser les contrats déjà présents et préserver les droits humains.
