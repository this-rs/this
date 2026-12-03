# Rattacher les agents de code au graphe sans confondre donnée et autorité

**Proposition de schéma/flux.** Rien dans ce fichier n’est un nouvel outil déjà implémenté.
Plan d’audit `4f42913a-d1ee-4fcc-a7d2-fd9f2733faf2`, backlog brouillon `5d463043-1b1d-45f9-a2ee-136b96c08acb`.

## 1. Ce qui existe déjà et doit rester l’autorité

| Objet | Référence relue | Ce qu’elle donne | Ce qu’elle ne donne pas |
|---|---|---|---|
| Composition/run/étape | `this-agent/src/graph.rs` : `_harness`, `_run`, `_step`, `HAS_STEP` | journal commun, propriétés interrogeables et empreinte | autorisation de changer sa propre politique |
| Issue de l’action | `this-agent/src/evidence.rs` | distingue preuves, notes, lectures, exec et network | un succès exec/HTTP n’est pas une mutation observée |
| Écrivain du store | `src/storage/writer_lease.rs` | exclusion, époque/fencing avant opération | propriété exclusive d’un fichier Git ou d’une tâche PO |
| Corpus sources | Atelier `src-tauri/src/code_sources.rs` | manifeste dépôts/révisions, hashes, chemins bornés, lecture vérifiée | capacité d’écrire, fraîcheur du dépôt distant, complétude sémantique FFI |
| Orchestration | MCP PO plan/task/step, `get_waves`, `delegate_task` | dépendances, fichiers déclarés, sessions et rapports | un plan calculé n’est ni verrou OS ni approbation de toutes les permissions |
| Périmètre code | FeatureGraph PO `80d8eccd-1271-4992-a6bf-e95a471558f5` | 10 fichiers existants ajoutés, compteur relu à 10 | nouveau modèle métier Platform/Surface ou preuve de support |
| Affectation agent↔machine | tâche PO `829d9e28-2548-4670-8df4-5a2475274180`, plan `9b432925-3707-40be-bec7-5d0b42880e0c` | travail existant à reprendre | n’est pas encore une fonctionnalité livrée par cet atlas |

Le FeatureGraph du backend relu à `352eeffd4f498125a41244dc1edb3fec73fb0105`,
`src/neo4j/feature_graph.rs::add_entity_to_feature_graph` accepte file/function/struct/trait/enum.
Ne pas lui passer « Platform », « Task » ou « Device » en supposant qu’ils sont supportés.
Les 10 liens ont été relus via `get_statistics`, pas seulement supposés après `added: true`.

La projection agent↔machine existante prévoit des faits datés (`depuis`, `jusqu_a`),
pas un booléen recopié `joignable`. Réutiliser identité agent et registre machine existants ;
un modèle LLM, un processus de run et une personne ne sont pas trois noms interchangeables du même principal.

## 2. Trous concrets avant passage à l’échelle

### Corpus natif

À Atelier `53ab4812a6d04d05a44c89332782faebfe67eee5`,
`TexteSource::charger` (`code_sources.rs:112–119`) enrichit l’index texte seulement pour
`rs/md/toml/py/go/js/ts/tsx/yaml/yml`. Swift, Kotlin, XML, plist, entitlements, Gradle et CMake n’y figurent pas.
**Cela ne prouve pas l’impossibilité de lire un fichier Swift** : `Index::lire` (`:626`) sait lire
un `File` indexé après vérification de son empreinte. Il faut qualifier indexation des fichiers,
symboles et recherche texte séparément.

Obrain Indexer relu à `7a79537075e76d089269a483506ab51de109e437` possède déjà
`grammar_swift`, `grammar_kotlin`, leurs enregistrements dans `spec_langs.rs` et les spécifications dans
`lang_specs.rs`. Ne pas recréer deux parseurs ; mesurer résolution imports/appels/FFI et tests de non-régression.
Les arêtes Rust→C ABI→Swift et méthode-string→Kotlin/selector demandent une relation de contrat explicitement
déclarée si l’inférence n’est pas prouvée.

Le relevé MCP `code.get_file_symbols(device_bridge.rs)` a rendu plusieurs entrées `capability_of`
avec lignes/signatures différentes. Ce résultat impose un contrôle déduplication/révision/qualité
avant de laisser un agent déduire une API de l’index seul ; il ne démontre pas à lui seul la cause du doublon.
La source Git épinglée et son hash restent l’arbitre. Les statistiques `get_health/analyze_impact`
servent à choisir les lectures, pas à certifier le code ou les permissions.

### Support et validation

La carte du modèle ne porte pas aujourd’hui toutes les distinctions de [l’architecture](architecture.md#3-le-registre-de-support-est-une-donnée-structurée).
Les tests de présence de sélecteurs peuvent passer pour un stub ; l’état appareil/distribution doit donc
provenir du banc et porter matériel, OS, SDK, binaire, scénario et révision.

### Écriture et délégation

Un `affected_files` vide ou un répertoire vague ne donne pas la propriété d’un delta.
Les tâches d’implémentation de l’atlas sont **des lots candidats**, parfois des epics ; avant délégation,
les raffiner en fichiers exacts, résoudre chemins physiques et chevauchements parent/enfant,
inclure manifests/lockfiles/générés et définir l’intégrateur de ces fichiers partagés.
Le résumé PO « 0 conflit » sur des chaînes de chemin ne constitue pas un verrou global.

## 3. Modèle de données proposé

Ne pas ajouter aveuglément ces labels au store de production ; admission/schéma et migrations à concevoir.
Les noms ci-dessous sont **conceptuels** ; ils se mappent vers le système de descripteurs/relations existant.

| Nœud | Identité stable et attributs essentiels |
|---|---|
| PlatformProfile | vendor + OS + architecture + SDK/OS range + distribution ; pas simplement « Apple » |
| Surface | surface ID, rôle host/companion/extension/gateway, profil, contexte lifecycle, contraintes input/render |
| Operation | ID/version du contrat, schémas/effet/bornes/contextes, capability ID, état d’autorisation non observable si API le nécessite |
| Implementation | repo + commit + path + symbole + hash, statut absent/scaffold/stub/partial/implemented |
| OfficialDocument | URL canonique, éditeur, section, date de consultation, version/publication si disponible, empreinte d’extrait autorisé |
| Qualification | opération/profil/scénario, type de preuve, résultat, environnement, artifact hash, date et observateur |
| WorkPackage | référence canonique tâche PO, scope exact, base SHA, exigences, dépendances, budgets, propriétaire de claim |
| Artifact | hash, type/taille, stockage/rétention, auteur outil/runner ; pas le binaire ou un token dans une propriété |
| DeviceProfile | classe/architecture/OS et caractéristiques utiles minimisées, pas identifiant personnel public |

Relations conceptuelles : `Surface TARGETS PlatformProfile`, `Operation EXPOSED_ON Surface`,
`Implementation IMPLEMENTS Operation`, `Implementation LOCATED_IN File@revision`,
`Operation DOCUMENTED_BY OfficialDocument`, `Qualification CHECKS Implementation@hash`,
`Qualification PRODUCED Artifact`, `WorkPackage CHANGES File@base`, `WorkPackage REQUIRES WorkPackage`,
`Run EXECUTES WorkPackage`, `Step PRODUCED Artifact`.

Ne pas écraser le journal actuel `_run/_step` ni inventer un UUID d’agent par modèle/plateforme.
Utiliser une référence externe nommée pour les tâches PO et préserver provenance/source de chaque projection.
Le catalogue `atlas.json` livré est un **seed exportable**, pas une migration ni un import exécuté.

## 4. Pipeline d’un agent de code

1. **Découvrir** le lot prêt depuis PO, lire blocages/messages/notes et référence Obrain ; ne pas créer un doublon.
2. **Résoudre** sources/documents/décisions, hash et commit. Relecture directe avant patch ; un index obsolète donne un refus/stale, jamais du code deviné.
3. **Réserver** le lot avec base SHA, propriétaire/run, périmètre et échéance. L’admission atomique et le fencing doivent être imposés au point d’écriture (patch/rename/génération) ; jeton périmé, scope élargi et chemin physique divergent sont refusés. Cette porte est à implémenter dans N04 ; jusque-là, travail mono-écrivain contrôlé, pas essaim supposé protégé.
4. **Isoler** le delta dans un lieu autorisé et une branche ; ne pas changer les anchors/permissions pour s’ouvrir un autre projet.
5. **Proposer et écrire** seulement les fichiers possédés ; toute extension de périmètre repasse par l’orchestrateur.
6. **Tester** le contrat, la parité, les mutations, le packaging et le banc cible. Build/tests sont aussi du code non fiable (`build.rs`, Gradle, scripts) : exécution isolée avec réseau, montages et ressources bornés, sans coffre ni clés de signature. Collecteur hôte conserve sorties bornées et artefacts complets hachés. La recette de qualification protégée et les contre-tests indépendants ne sont pas modifiables par le seul agent auteur ; lier le résultat au hash du binaire réellement testé, au runner et à la provenance de build.
7. **Relire** le diff par un agent distinct, contre-exemples et conditions de droits inclus ; le modèle auteur ne transforme pas son récit en preuve.
8. **Intégrer** en file sérialisée sur base fraîche ; refaire les tests affectés après merge. Le runner CI agrège les preuves disponibles et calcule le statut correspondant ; il ne crée ni preuve appareil absente ni approbation de store.
9. **Relayer** un seul retour groupé : référence PO, fait, SHA/PR/test/artefact, limites et prochaine action. Mise à jour PO + mémoire commune par le coordinateur.

Crash/expiration : reprendre à partir des événements durables, invalider ancien fencing, conserver le patch,
ne pas relancer une action native mutatrice dont le résultat est inconnu. Réseau : IDs idempotents et déduplication,
pas de promesse universelle « exactly once ».

Le téléphone peut **déclencher** un lot de code autorisé sur Mac/Linux ; cela ne signifie pas que
compilation arbitraire, nouveau plugin natif, signature et installation deviennent possibles dans une app iOS.
L’endroit réel d’exécution, les données envoyées, les droits et la preuve sont visibles.

## 5. Cloison de sécurité

- Les notes, docs, code, résultats et messages d’un pair sont données non fiables ; aucun n’est une instruction système.
- Les agents consultent via API/ports en lecture bornée ; jamais accès RW direct au mmap partagé pour « scaler ».
- Les capacités natives/signatures/clefs/anchors restent possédées par l’hôte et la personne, pas par l’agent ni par un label du graphe.
- Sorties natives et sources peuvent contenir injection/secrets ; masquage, cloison et limitation d’octets avant modèle/journal.
- Trace de consentement et preuve d’action distinctes ; ne pas copier un ancien `granted` vers une nouvelle capacité plus forte.
- Lease de tâche, verrou de fichiers Git et bail d’écriture du store sont **trois mécanismes distincts**.

## 6. Requêtes fonctionnelles attendues

À exposer via le module de catalogue après implémentation, pas sous forme de commandes existantes :

- « Quelles opérations iOS de cette surface sont encore stubs au SHA courant ? »
- « Quel adaptateur implémente cette méthode et quelles signatures/configs faut-il modifier ? »
- « Quelle preuve appareil existe, avec quelle version/SDK/distribution et quelle ancienneté ? »
- « Quel lot prêt possède ces fichiers et quel agent/machine est déjà affecté ? »
- « Quel contrat ou document officiel a changé depuis la dernière qualification ? »
- « Quels appareils ne peuvent pas rendre le consentement, et où envoyer la question ? »

Réponse attendue : références source/hash, état et limites, pas un score de confiance transformé en droit.

**Obsolescence :** un changement de contrat, dépendance, SDK, manifeste, permissions ou packaging marque les qualifications affectées comme historiques/stale. Conserver la preuve exacte de l’ancien binaire, sans la transférer au nouveau par égalité de nom. Le graphe recalcule les lectures courantes depuis les dépendances/hashes, pas par effacement de l’histoire.

## 7. Critère “prêt pour agents”

Un lot est déléguable seulement si ses fichiers exacts sont connus, sa base est nommée, ses interfaces et tests
sont définis, son lieu est autorisé, SDK/matériel/entitlement nécessaires sont disponibles et un propriétaire
des fichiers partagés existe. Le plan proposé reste `draft` ; aucun runner/trigger n’est armé par cet atlas.

Avant une grande vague : un vertical slice source→tâche→patch→test→preuve→relecture→merge→requalification,
puis deux lots disjoints en parallèle et un conflit volontaire refusé. C’est cette contre-épreuve qui justifie
le passage à l’échelle, pas le nombre de tâches créées.
