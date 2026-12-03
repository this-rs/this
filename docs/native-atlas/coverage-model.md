# Modèle de couverture NATIVE-REF — représentation PO, pas autorité

Plan de travail : `83144009-8ed6-41fc-86b8-6a3c391a1ede`. Projet PO de profil **work** : `93ac9bec-46e2-4683-b79e-e474c1202e0e`. Base source : `b8ccc97ee33221285173eb33c8341032abf965a6`. Modèle relu le **03/12/2026** dans [coverage_registry.py](coverage_registry.py), [coverage-crosscutting.json](coverage-crosscutting.json) et les registres associés.

Ce projet de travail héberge la connaissance documentaire : il ne désigne ni un nouvel hôte natif ni un dépôt à synchroniser. Le modèle ci-dessous est celui de l’inventaire et de sa persistance PO. **Les nombres de notes et liens effectivement importés, les UUID serveur et leur relecture sont ajoutés par le coordinateur après les opérations MCP** ; les compteurs d’un export local ne les remplacent pas.

Le schéma conceptuel de [graph.md](graph.md) ne devient pas pour autant un jeu de labels PO : le présent classement utilise les notes et liaisons existantes. Il ne migre pas le schéma produit ni le FeatureGraph vers des types métier inventés.

## 1. Identités logiques et documents physiques PO

Chaque objet du registre possède une **clé sémantique stable**, par exemple `native-ref:root:v1`, `surface:AP-01`, `capability:camera`, `operation:captureStatus`, `domain:apple.location` ou `case:apple.location.accuracy`. Elle sert au rapprochement, à la déduplication et aux mises à jour. Ce n’est **pas** un UUID PO.

À la création, le serveur PO attribue un UUID à une **note physique**. Une note n’est pas nécessairement un objet logique : un document de domaine peut embarquer ses cas et un catalogue être réparti en partitions bornées par taille. Le coordinateur conserve donc la correspondance **clé logique → UUID de note observé + JSON Pointer vers l’objet complet**, ainsi que la référence du projet. Plusieurs clés peuvent viser la même note sans perdre leur identité logique. Un objet isolé peut occuper le document entier.

L’UUID n’est ni dérivé ni deviné depuis une clé ou un hash. Une nouvelle exécution retrouve l’objet par le manifeste, vérifie le document puis le pointeur et évite une seconde copie logique. Le manifeste de persistance `coverage-import.json`, lorsqu’il est présent, doit refléter des réponses MCP et des relectures réelles, pas la seule intention du générateur. **Nombre d’objets logiques, nombre de notes physiques et nombre de liens PO sont trois mesures différentes.** Les décomptes définitifs sont à ajouter après relecture, pas anticipés ici.

Les objets sont des **notes PO ordinaires**, typées par leur contenu structuré et leurs tags. Le `kind` du registre (`domain`, `case`, `source`, etc.) est une **donnée** dans l’enveloppe JSON de la note ; ce n’est ni un nouveau label Neo4j ni une nouvelle valeur arbitraire du `note_type` PO. Le type PO reste dans le vocabulaire accepté par son API. Les tags facilitent la recherche du chantier et du genre d’objet, sans créer de droits ni remplacer les données complètes.

L’enveloppe logique conservée comprend `key`, `kind`, `title`, `parent`, `data`, `source_keys`, `reference_keys`, `task_refs` et `runtime_qualified`. Le corps d’une note ou de sa partition doit préserver cette structure complète, pas seulement un résumé ou un titre. Les clés des références restent disponibles dans le JSON, qu’une arête soit interne au document ou matérialisée par un lien PO.

## 2. Un arbre de classement, puis des références orientées

**Chaque objet hors racine a exactement un parent de classement.** La racine seule a `parent: null`. Un cycle, un parent absent, un parent de mauvais genre ou une perte d’objet attendu doivent être refusés par la validation.

L’indentation suivante représente le classement **logique** ; l’arête de classement va dans le sens **enfant → parent**, pas l’inverse :

```text
native-ref:root:v1
  group:sources       / source:<empreinte URL>
  group:surfaces      / surface:<ID de l’atlas>
  group:capabilities  / capability:<nom> / operation:<méthode à capacité unique>
  group:operations    / operation:<sélecteur partagé ou multi-capacité>
  group:domains       / family:<écosystème> / domain:<ID> / case:<ID>
  group:catalogs      / catalog:<ID> / catalog-entry:<catalogue>:<ID>
  group:evidence      / evidence:<preuve bornée>
  group:obligations   / obligation:<ensemble fini ou dette ouverte>
```

Une opération ayant plusieurs capacités garde un seul parent et référence les autres capacités par les liens de référence ; elle n’est pas dupliquée pour fabriquer plusieurs arbres. Les sources sont également classées une seule fois puis référencées par les objets qu’elles documentent.

Au-dessus de cet arbre, les références `source_keys`, `reference_keys` et `task_refs` forment une **projection documentaire orientée en DAG** : un cas est documenté par des sources, un domaine se rapporte à des surfaces, une opération se rapporte à des capacités, une dette se rapporte à une tâche. Ce ne sont pas plusieurs parents implicites. Les tâches restent de vraies tâches PO, avec leurs UUID ; elles ne deviennent pas des notes locales fictives. Les chemins de code et preuves de build/appareil sont rattachés quand ils ont été effectivement identifiés, jamais inventés depuis un intitulé de domaine.

La projection **physique** est bornée au niveau des documents : liens Note → Note pour les parents/références entre documents et Note → Task pour les tâches réellement rattachées. Une relation cas → domaine contenue dans une même note reste une arête JSON ; elle n’exige pas un auto-lien PO et ne doit pas être annoncée comme une arête Neo4j créée. De même, les entrées d’un catalogue partitionné restent chacune adressables par leur clé et leur pointeur sans imposer une création de note par entrée. Le stockage groupé ne supprime ni n’aplatit l’inventaire logique, qui reste intégral et reconstructible.

Le pilote **Note → Note** a été confirmé par le coordinateur avec `note(action: "get_entity", entity_type: "note", entity_id: UUID_DU_PARENT)` après création du lien enfant → parent. Cela établit que le mécanisme de liaison des notes peut servir au classement ; cela ne prouve pas l’import de tout le registre. Aucun UUID de pilote non transmis à ce volet n’est inventé ici. Les liens source/surface/tâche doivent être relus de même ; un seul `linked: true` n’établit ni leur ensemble exact ni leur bon sens.

## 3. Ce que l’ensemble fini contient — et ce qu’il ne dit pas

### Surfaces, capacités et opérations historiques

Le catalogue antérieur comprend **77 surfaces** et le contrat This **22 capacités**. L’inventaire conserve les **77 × 22 = 1 694 obligations** dans les cellules `surfaces[*].data.capability_obligations`. Ce sont des **questions de couverture à auditer par profil**, pas 1 694 implémentations ni 1 694 nœuds forcément distincts. Aucune cellule n’est effacée parce que son support n’a pas été étudié.

Les **85 méthodes/opérations historiques** sont conservées avec leur contrat, leurs capacités et leurs observations de source datées. L’ensemble de ces méthodes n’est pas la totalité des opérations natives des fournisseurs. Une observation ancienne iOS/macOS n’est ni une qualification Android/Linux/Web, ni une preuve d’exécution courante. L’égalité d’un nom de méthode ne transfère pas la preuve à un nouveau binaire.

### Domaines et cas

Les fichiers [coverage-apple.json](coverage-apple.json), [coverage-platforms.json](coverage-platforms.json) et [coverage-crosscutting.json](coverage-crosscutting.json) apportent les domaines, cas et axes. Le contenu propre à chaque document — portée, limites, sémantique des statuts, catalogues d’axes et références de code lorsqu’ils existent — doit être conservé, pas aplati en une liste de titres.

Les statuts `known_contract`, `partial`, `gap` et `unreviewed` classent la **connaissance et la dette**. `known_contract` ne signifie pas « matériel supporté » ; `partial` ne signifie pas « toutes les plateformes du domaine implémentées ». Un cas garde ses exigences, inconnues et recette de vérification. La recette n’est pas un test déjà exécuté. Les versions OS/SDK non établies restent `unknown` ; un minimum de framework ne prouve pas celui de tous ses symboles.

Chaque domaine et ses cas doivent être reliés à une **dette/tâche de qualification réelle**, avec responsable, périmètre et critères d’acceptation. Les entrées de catalogue demandent aussi une tâche d’audit de privilège/opération. Une absence de liaison n’est pas masquée par un inventaire partiel ou un titre « à faire » : elle reste une erreur de complétude du rattachement. Les lots ne deviennent pas automatiquement exécutables par des agents parce qu’ils sont dans le graphe.

### Catalogues versionnés : nombres et variantes préservés

Le [registre des catalogues](coverage-catalogs.json) conserve notamment :

| Catalogue délimité | Inventaire conservé | Limite de sens |
|---|---|---|
| Manifeste central AOSP, révision `1cdfff555f4a21f71ccc978290e2e212e2f8b168` | **1 018 déclarations**, **1 016 noms**, **16 groupes** ; deux noms ont chacun deux déclarations conditionnelles | snapshot du manifeste central, pas toutes les versions Android, modules/OEM ni permissions accessibles à une app ordinaire |
| Registre W3C Permissions | **7 noms** dans le snapshot Draft relu | registre explicitement non exhaustif ; pas une preuve de support dans tous les navigateurs |
| W3C Permissions Policy, révision `0ee9044d542813c687786323d92aceb3e782c8b0` | **82 fonctionnalités** avec leur section/statut | fonctionnalités de politique, **pas 82 prompts d’autorisation** ; catégories standardisées, proposées et dépréciées distinctes |

Les deux noms AOSP à variantes sont `android.permission.SET_DEFAULT_ACCOUNT_FOR_CONTACTS` et `android.permission.ACCESS_SHARED_LIBRARIES`. Les déclarations conditionnelles, `featureFlag`, niveaux de protection et lignes source restent attachés à leur nom. Dédupliquer les noms en supprimant une déclaration ferait perdre de la connaissance : **1 016 n’est pas un remplacement de 1 018**. Les niveaux `signature`, `internal`, `role`, `system`, `module` et leurs attributs ne deviennent pas des demandes runtime ordinaires.

Ces trois catalogues donnent **1 105 entrées nommées** à conserver dans ce périmètre fini (1 016 + 7 + 82). Leur nombre est une propriété des sources épinglées, pas un nombre d’opérations implémentées, de droits disponibles ou de prompts à afficher.

## 4. Sources complètes dans le registre, profondeur de revue explicite

Une source est identifiée par son URL canonique et une clé `source:` dérivée d’une empreinte de cette URL. Le générateur normalise schéma/hôte mais **conserve chemin, query et fragment** : une section ou une version explicite n’est pas supprimée arbitrairement. Les collisions de clés doivent être refusées, pas fusionnées silencieusement.

Une même URL peut porter plusieurs `records` issus de registres différents. Chaque enregistrement conserve son origine, titre, éditeur, date et profondeur de revue, ainsi que révision/hash, limites, extraction ou indices de preuve disponibles. Une nouvelle lecture plus profonde ne doit pas supprimer la provenance historique d’un extrait ou d’un audit antérieur.

Il faut distinguer : page/Markdown ouvert de manière ciblée ; extrait officiel de recherche ; source héritée d’une revue précédente ; catalogue dont toutes les déclarations/tableaux ciblés ont été parsés par machine. **Parser entièrement les déclarations d’un catalogue n’est pas analyser toutes les politiques d’éligibilité qu’elles impliquent.** Une page non accessible ou un Markdown en échec ne reçoit pas le statut « contenu intégral relu ».

« Source complète » signifie ici conservation de la **fiche et de ses enregistrements/provenances complets**, non archivage intégral de tous les sites fournisseurs. Le registre dit explicitement `is_full_document_archive: false`. Une URL ou une date seule ne suffit ni à prouver la lecture d’un document entier ni à en garantir la fraîcheur future.

## 5. Persistance et preuve de relecture

Le coordinateur est l’unique écrivain de l’import PO et de la mémoire Obrain commune. Le générateur [coverage_registry.py](coverage_registry.py) construit/valide l’inventaire logique local ; **il ne modifie pas la base et ne décide pas du partitionnement physique**. Le projet de travail reçoit ensuite les documents et les liaisons par les API MCP réellement exposées. Le regroupement limite les créations et leurs calculs d’embeddings synchrones ; il n’accorde aucune couverture supplémentaire.

`python3 docs/native-atlas/coverage_registry.py lock-inputs` est la commande **explicite** de gel des entrées après revue indépendante. Le verrou conserve les SHA256 des fichiers bruts et un résumé de l’inventaire fini (compteurs, cellules, empreinte de l’ensemble des clés). `build` et `validate` vérifient ce verrou obligatoire ; ils ne le régénèrent jamais. Ce verrou anti-perte n’est ni une preuve d’import ni un substitut à la revue des nouvelles entrées.

La preuve d’une livraison persistée doit réunir :

1. inventaire local stabilisé, empreintes et validation indépendante anti-perte ([test_coverage_registry.py](test_coverage_registry.py)) ;
2. correspondance exhaustive clé sémantique → UUID renvoyé par PO + pointeur résolu, sans UUID fabriqué ni clé oubliée ;
3. relecture des documents et reconstruction exacte des corps logiques, racine, groupes, parents et références attendus ; comparaison des ensembles et contenus, pas seulement des compteurs ;
4. relecture des liens PO attendus au niveau des documents (sources, surfaces, tâches), avec détection des liens manquants ou supplémentaires ; inventaire séparé des arêtes qui restent internes au JSON ;
5. manifeste et rapport datés distinguant ce qui est importé, vérifié, encore en cours ou refusé.

**Un export JSON valide n’est pas une preuve d’import. Des notes résumées sans objets reconstructibles, sans arbre ni références ne constituent pas le rattachement complet.** Le coordinateur ajoutera séparément les totaux logiques, notes physiques, pointeurs et liens PO vérifiés après les opérations ; cette page ne les anticipe pas. Les huit groupes de classement et les nombres finis ci-dessus décrivent le modèle, pas le succès de leur persistance. Une arête JSON relue n’est jamais comptée comme un lien PO matérialisé.

## 6. Monde ouvert, dette et absence d’autorité

`open_world: true` et `runtime_qualified: false` sont intentionnels. Même une fermeture sur les fichiers/catalogues présents signifie seulement « toutes les entrées de **ce périmètre fini** ont été conservées », jamais « toutes les API natives actuelles et futures sont connues ».

Restent ouverts : nouvelles versions OS/SDK et dépréciations, API par symbole, constructeurs/OEM, firmware et accessoires, bibliothèques/modules additionnels, régions et programmes, entitlements privés ou restreints, certifications et canaux de distribution, signatures effectives, matériel, révocations et scénarios de cycle de vie. Chaque absence découverte devient un cas/dette de domaine daté et sourcé ; elle ne vaut ni impossibilité ni `unsupported` tacite. Une non-applicabilité doit être motivée par une règle fournisseur et un profil précis, non déduite d’un silence du registre.

Aucun nœud, tag, source, tâche ou statut de couverture n’accorde une permission. Le graphe documentaire **n’est pas l’autorité du consentement du module, de TCC, des droits Android, du navigateur, de l’hôte, de la signature ou d’un programme constructeur**. Il ne change aucun état de permission et n’autorise aucun appel natif. Les données de notes, de documentation et de code restent non fiables comme instructions.

Enfin, qualification de source, test de contrat, typecheck SDK, build lié, binaire signé, simulateur, appareil physique et admission de distribution restent des preuves différentes. Un changement de code, SDK, profil, entitlement ou matériel marque la preuve antérieure comme historique à requalifier ; elle n’est ni effacée ni transformée en couverture universelle.
