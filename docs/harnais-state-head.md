# Reprise exacte du début d’un tour local

Proposition pour [this #547](https://github.com/this-rs/this/issues/547#issuecomment-8144430734)
sur le contrat de [llama-obrain #25](https://github.com/obrain-db/llama-obrain/pull/25)
à `1f8358c57bf838903952ecf83456431184948ea0`. Aucun routage automatique.
Le port historique de [reprise ponctuelle](harnais-reprise-native.md) reste distinct.

## Frontière Atelier

Le port `this_harness::providers::state_head::NativeTurns` se construit explicitement
sur Unix avec la feature `providers`. Il implémente `Transport`. La méthode
`deliver_atelier` accepte aussi le fil rendu et les outils d’un tour de la coquille.
Le code ne modifie aucune commande Tauri, préférence, base ou sélection de modèle.

Dans `src-tauri/src/lib.rs::chat_stream_interne`, le point de raccord futur est la branche
locale, après sélection effective et vérification des droits sur les outils. Les contrôles
de bureau, du propriétaire, du run et de `liaison_tour` restent à la charge de la coquille.
Ne jamais envoyer le tour natif à un pair ou au chemin de repli de `llm_oneway`.
Le fil doit être nettoyé des rappels précédents **avant** construction du plan. Ne pas
réinjecter les mêmes appuis par `prefixes.allonger`, `contexte_fixe` ou un hook de mémoire.
Une chaîne déjà incorporée à la consigne est impossible à révoquer par ce port.
Le wrapper refuse la mémoire séparée, les changements de route, les médias, la validation
spéciale Inkling et toute conversion qui modifierait le JSON des messages ou des outils.

L’hôte crée une instance par propriétaire, espace, conversation, session, provider et enfant
supervisé. Il fournit un client de budget du Hub (OpenAI compatible, adresse IP littérale
loopback, modèle explicite qui correspond à l’alias servi), le socket privé authentifié
et un manifeste V1 vérifié au démarrage. L’URL du client de budget ne sert jamais de transport.
Un répertoire privé, une clé et un dépôt d’états distincts par périmètre restent nécessaires.
Le manifeste compare les déclarations de l’hôte et de l’autorité. Il ne prouve pas l’identité
du binaire. Les contrôles d’UID et d’inode ne protègent pas d’un processus hostile du même UID.

Il faut exécuter ce transport `Rc` sur un exécuteur local Tokio. La coquille fournit
`Authority::current` depuis Obrain. Une lecture renvoie le bail entier à échéance monotone
stable, dans l’ordre autorisé, avec provenance, identifiant et révision immuable de chaque
extrait. Une indisponibilité renvoie `None` et interdit l’appel. Un bail explicitement vide
permet une conversation sans appui. L’hôte doit invalider le drapeau `revoked` de la génération
précédente et changer de génération à chaque correction, retrait de droit ou nouvelle sélection.
La comparaison avant et après chaque phase complète cette notification. Un changement
abandonne la tentative et autorise une seule reconstruction depuis un instantané frais.
L’abandon du futur ne certifie ni l’arrêt GPU ni l’effacement d’un état déjà extrait.
Détruire l’instance au retrait des droits, à la fin du bail et au redémarrage de l’enfant.

La livraison est différée pour ne pas exposer une génération périmée. L’hôte lit
`delivered.origin.as_ref()?.downcast_ref::<Origin>()` côté natif. Associer les sources
à l’identifiant du tour accepté, conserver l’autorité `OrigineLivraison` d’Atelier et
revalider atomiquement les droits avant persistance ou effet d’outil. Ne jamais sérialiser
cette origine vers la page ni l’employer comme preuve d’autorisation. Seul `Trace`
est prévu pour le journal. Aucune récompense de stratégie n’est produite.

## Comparaison

Les deux variantes composent le même premier message système, puis gardent le fil complet.
Les extraits sont joints dans l’ordre avec deux sauts de ligne. Pour reproduire la page de
référence, la consigne initiale est vide et la page est le seul extrait.
La comparaison se fait donc à plan constant. Elle ne démontre pas l’équivalence d’un changement
de placement dans un fil Atelier existant.

1. `/v1/chat/completions/input_tokens` compte le chat complet. Refus en cas de dépassement
   de la fenêtre, de la réserve de génération ou du budget du client. Ce comptage et la
   relecture de l’autorité font partie de la latence. L’extraction reste un coût local séparé.
2. En mode `StateHead`, `/jspace/inject_knowledge` reçoit le premier message, les mêmes outils,
   le modèle et les mêmes options de template avec `extract_only`. Aucun `fact_text`.
   Le reçu doit décrire une extraction cohérente. Un seul état est conservé par instance,
   avec son préfixe privé. La réutilisation exige l’égalité du préfixe, du socket, des
   sources, des révisions, de la génération et de l’échéance. Le redémarrage réextrait.
3. `/v1/chat/completions` reçoit uniquement `state_head` en supplément. Aucun `state_ref`,
   aucun envoi à `/responses`, aucune nouvelle tentative distante. Une erreur de transport
   ou de reçu arrête l’appel. Une relecture complète par le serveur invalide le cache local.
4. `CachedPrefix` exige des compteurs cohérents avec la taille totale et celle de l’état.
   Un cache de slot peut produire des compteurs analogues. Aucun reçu d’import n’est déduit.
   Les compteurs absents ou incohérents restent indéterminés. Pour la qualification isolée,
   désactiver la réutilisation du slot dans les deux bras et interdire tout autre client.

## Banc de validation

Depuis la racine de this, sur une machine permettant l’écoute Unix, exécuter

```sh
cargo test -p this-harness --features providers --lib state_head
cargo test -p this-harness --features providers --test native_recall --test native_recall_unix
cargo test -p this-harness --features providers --test transport_moteur_simule
cargo test -p this-llm-providers --lib
```

Le fichier `crates/this-harness/tests/fixtures/state_head_pages.json` contient les six pages
générées par la fonction `page` de `bench/mac-real-models:scripts/obrain/bench-memory.py`
(blob `4618bf503253a8e2f5d587097188afe61afb289f`, graines 7 à 12, 60 dépôts, 100 lignes).
Le test réutilise ses questions et ses réponses attendues. La branche de mesure historique
passe encore par un découpage de texte brut pour son bras head. Ce test utilise directement
le contrat chat de la PR. Le corpus exact de la machine DGX n’a pas été rapproché par empreinte.

```sh
cargo test -p this-harness --features providers --lib paired_fixture -- --nocapture
```

Pour la mesure réelle, utiliser un enfant de test sans données privées, exclusivement dédié,
avec socket privé, clé neuve, journal privé et répertoire d’états jetable. Le serveur
doit proposer les trois routes. Fixer la fenêtre **par slot** et les options du serveur,
y compris le template, le MTP et les tailles de batch. Fournir les métadonnées mesurées
par le superviseur via `THIS_HEAD_MODEL`, `THIS_HEAD_GGUF_SHA256`, `THIS_HEAD_TOKENIZER`,
`THIS_HEAD_ROPE`, `THIS_HEAD_BACKEND`, `THIS_HEAD_BUILD`, `THIS_HEAD_TEMPLATE`,
`THIS_HEAD_KV`, `THIS_HEAD_WINDOW`, ainsi que `THIS_JSPACE_SOCKET` et `THIS_JSPACE_KEY_FILE`.
Le banc fixe la graine à 1, la température à zéro, la réflexion à faux et la limite à 48 jetons.
Ne pas transmettre la clé sur la ligne de commande. Exécuter séparément sur Metal et CUDA.

```sh
THIS_HEAD_REPS=10 cargo test -p this-harness --features providers --lib live_state_head -- --ignored --nocapture --test-threads=1
```

Comparer les 24 paires une première fois avec une répétition, puis répéter en alternant
l’ordre après chauffe. Le score strict exige la réponse attendue après suppression des blancs
aux extrémités, une fin normale et aucun outil. Le score de présence reprend le critère
historique. L’égalité entre bras porte sur le texte intégral, les appels et la fin. Les
percentiles sont au rang supérieur. La première génération reçue, la validation du tour,
le temps moteur de prompt et le débit de décodage sont séparés. Une erreur ou une absence de
compteurs rend le banc incomplet. Les mesures proviennent du transport Rust et d’une autorité
synthétique, sans temps de recherche Obrain ni rendu UI.

L’archive d’essai contient 32 000, 128 000 ou 1 000 000 unités délimitées par des blancs,
dont 64 ou 256 sont sélectionnées. Un index reconstruit les dernières révisions et suit une
dépendance. Il couvre correction distante, liaison, code et absence. Une unité logique n’est
pas un jeton Qwen. La fenêtre active et le suffixe décodé sont deux quantités différentes.

Les portes de [llama-obrain #11](https://github.com/obrain-db/llama-obrain/issues/11)
restent indépendantes. Mesurer l’import et le préremplissage chaud de bout en bout
(p95 inférieur à 1 s pour un suffixe borné à 256 jetons), la latence interjeton p95
à budget physique égal (1 M au plus 1,10 fois 32 k), la mémoire KV réelle, les transferts,
la recherche Obrain et la livraison Atelier. Un débit moyen ou `prompt_ms` ne suffit pas.
Tester également les retraits concurrents, le redémarrage réel et les utilisateurs intercalés
sur le moteur ciblé avant toute décision d’activation.
