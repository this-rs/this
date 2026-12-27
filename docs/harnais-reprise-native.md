# Reprise native locale : première tranche de #547

Le port opt-in `this_harness::native_recall` (feature native `providers`)
utilise le point d'entrée `/jspace/inject_knowledge` de
[llama-obrain](https://github.com/obrain-db/llama-obrain/blob/4da667dc4a914c86191c8b28253dec5ebcc5f73b/tools/server/server-context.cpp#L8225-L8391).
Il ne change pas `ProviderTransport` ni les autres providers.

L'hôte apporte une preuve déjà sélectionnée dans Obrain et autorisée pour
l'identité, l'espace, la session et la révision du tour. La référence doit
désigner un état extrait par **son** moteur local compatible. Le port compare
cette liaison au résultat d'une lecture courante avant l'appel puis à sa fin.
Cette deuxième lecture empêche de rendre une réponse déjà périmée ; elle ne
rend pas atomique une écriture ultérieure, ni n'annule un appel déjà parti.
L'hôte qui publie un résultat après cette étape doit conserver la validation
au moment de la publication si son stockage le permet.

Cet appel ponctuel envoie seulement la référence, la question et la limite
de génération. La réponse doit déclarer `state_imported: true`, zéro appel et
zéro jeton décodé pour le préfixe, une longueur d'état positive et des temps
d'import/de suffixe renseignés. Une réponse HTTP 200 sans ce reçu n'est pas
une preuve. Un import confirmé ne prouve ni une qualité de rappel ni une
latence cible. Aucun appel réseau n'est déclenché par le modèle, aucune
permission n'est transmise, aucune relance texte ou distante n'est implicite.
Les adresses sont loopback uniquement, sans proxy ni redirection. Cela ne
remplace pas un service local de confiance et mono-propriétaire.

Validation : `cargo test -p this-harness --features providers --test native_recall`
utilise un vrai échange HTTP avec un moteur simulé et couvre le reçu,
les refus, l'isolation de la liaison et une correction avant retour.
Pour la qualification du moteur réel, fournir une adresse locale et la
composante hexadécimale d'une référence issue d'une extraction du moteur :

```sh
THIS_JSPACE_ADDR=127.0.0.1:8080 THIS_JSPACE_REF=… \
  cargo test -p this-harness --features providers --test native_recall \
  live_llama_obrain_receipt -- --ignored
```

Ce test ne journalise pas la question, le texte ni la référence. Toujours
utiliser un état et une question synthétiques. Extraire l’état sur le même
moteur : le SHA llama-obrain cité ci-dessus sait consommer une référence
seule, contrairement au build commun #4 (tête 6f3115e à la rédaction),
qui exige `fact_text`. Ne pas ajouter de texte pour faire passer ce test.
Cette tranche ne sélectionne
pas elle-même dans Obrain, n'intègre pas encore le port dans la boucle
automatique du harnais, et ne porte ni les masques par tête ni les banques KV
d'Obrain Chat. Ces points et la mesure d'archive longue restent distincts.

### Témoin d'un tour complet

Le correctif [llama-obrain #12](https://github.com/obrain-db/llama-obrain/pull/12)
permet la reprise réelle sur macOS : sans lui, le serveur relit son propre
état comme incompatible car il cherche l'identité de libllama dans procfs.

Compiler `cargo test -p this-harness --features providers --test native_recall_turn --no-run`
et reprendre le chemin du binaire « Executable » affiché par Cargo.
Depuis la racine :

```sh
cargo run --locked --manifest-path tools/maintenance/Cargo.toml --features recall \
  --bin qualify-native-recall-turn -- /chemin/llama-server \
  /chemin/Qwen2.5-0.5B-Instruct-Q4_K_M.gguf /chemin/obrain /chemin/binaire-native_recall_turn
```

Le lanceur Rust démarre un serveur loopback éphémère, extrait deux états et crée
un graphe jetable. Le test fait passer `Harness::send` par un transport
témoin qui lit la preuve dans Obrain et appelle le port natif. Il vérifie
la réponse attendue, les refus d'un espace différent et d'une preuve retirée
avant restitution, ainsi que l'absence de réponse partielle sur refus.
Ce transport ne sait traiter ni outils ni historique ; ce n'est pas
l'adaptateur d'Atelier et il ne rend pas la publication transactionnelle.
Le test est ignoré dans la CI ordinaire, jamais présenté comme exécuté
sans modèle et graphe réels.

### Transport Unix authentifié (hôte natif uniquement)

`PrivateUnixEndpoint::inspect` contrôle un socket et son parent canonique,
privés et appartenant à l'UID effectif du processus. Le client
`LocalJspace::new_authenticated_unix` recontrôle leur identité avant et après
le rappel ; le connecteur ne résout pas de DNS et ne peut pas basculer en TCP.
La clé d'autorisation n'entre ni dans la liaison de preuve ni dans les erreurs.
Le port d'essai TCP d'origine reste distinct et n'authentifie personne.

L'hôte supervisant son propre processus doit créer un répertoire privé neuf,
une nouvelle clé imprévisible et une génération liée au modèle exact. Sur
Unix, le moteur accepte une adresse en `.sock` avec `--host` et une clé dans
`--api-key-file`. Le socket seul n'atteste ni le binaire, ni le modèle, ni
l'isolation vis-à-vis d'un autre processus du même UID. Ne jamais utiliser un
socket, une clé ou une référence fournis par un modèle ou une WebView. Ne pas
réutiliser la configuration ordinaire de provider. Le port Unix seul permet
`extract` sur un fait déjà autorisé, minimisé et borné ; il n'accepte ni chemin,
ni option de persistance, ni données KV. Le reçu doit prouver le décodage du
fait et ne rend à l'hôte qu'une référence opaque.

Le serveur peut écrire l'état sous `kv-states` dans son répertoire de travail.
Le superviseur doit donc lui donner le répertoire privé neuf de la génération
comme cwd, borner le cache mémoire et disque (voir `OBRAIN_KV_STATES_MAX_BYTES`
et `OBRAIN_KV_DIR_MAX_BYTES` côté moteur), puis retirer les données de l'espace
privé après arrêt de l'enfant selon sa politique. Cela ne promet aucune
garantie d'effacement rétroactif ou de sérialisation des révocations.

Le test ignoré `native_recall_unix::live_qualified_unix_receipt` requiert une
instance jetable et l'état synthétique `blue` (voie par socket) :
`THIS_JSPACE_SOCKET` est le chemin canonique du socket, `THIS_JSPACE_KEY_FILE`
le fichier privé et `THIS_JSPACE_REF` la composante hexadécimale d'un état
extrait par la même instance. Il vérifie qu'une mauvaise clé est refusée et
que le client Rust restaure la bonne réponse avec un reçu natif sans décodage
du préfixe. Ni ces tests ni le transport ne déploient l'Atelier.

Le test ignoré `live_extract_then_restore_through_same_private_client` prend
seulement `THIS_JSPACE_SOCKET` et `THIS_JSPACE_KEY_FILE`. Il extrait lui-même
un fait synthétique via le port sécurisé avant reprise et ne dépend d'aucune
référence déjà extraite.
