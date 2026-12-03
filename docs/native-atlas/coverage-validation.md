# NATIVE-REF — validation du registre et de sa persistance

**Vérifié par MCP le 3 décembre 2026 à 18:57 UTC — référentiel fini conservé, monde natif ouvert.**

Plan : `83144009-8ed6-41fc-86b8-6a3c391a1ede`. Projet PO de profil **work** :
`93ac9bec-46e2-4683-b79e-e474c1202e0e`. Base source :
`b8ccc97ee33221285173eb33c8341032abf965a6`.

Ce rapport sépare **validation locale**, **préparation physique**, **persistance MCP**, **relecture des liens**
et **qualification native**. Un résultat d’une colonne ne vaut pas résultat des autres. Le coordinateur
complète les sections réservées avec les réponses et relectures réellement observées ; aucun UUID ou succès
d’import n’est anticipé ici.

## 1. Périmètre fini retenu

| Objet du registre | Nombre | Sens et limites |
|---|---:|---|
| Sources normalisées | **385** | fiches et provenances complètes, niveaux de consultation distincts ; pas archives intégrales des sites |
| Surfaces | **77** | profils/surfaces/protocoles typés ; pas 77 backends natifs |
| Capacités / opérations This | **22 / 85** | contrat historique, pas ensemble universel des API fournisseurs |
| Obligations surface × capacité | **1 694** | cellules à auditer par profil, pas implémentations |
| Domaines / cas | **110 / 481** | exigences, inconnues et recettes de vérification conservées |
| Entrées de catalogues épinglés | **1 105** | 1 016 noms AOSP + 7 W3C Permissions + 82 Permissions Policy |
| Dettes ouvertes | **42** | périmètres non clos, tâches réelles et sources d’ancrage, aucune qualification runtime |
| Tâches de raffinement | **154** | 110 domaines + 2 tâches de catalogue + 42 dettes |
| Objets logiques | **2 325** | identité stable, contenu et arêtes logiques conservés |
| Documents canoniques persistés | **237** | documents canoniques relus ; 8 notes d’index supplémentaires, 245 notes au total |
| Qualifications natives nouvelles | **0** | aucun appareil, consentement, signature, distribution ou appel natif qualifié par ce registre |

Le manifeste AOSP conserve **1 018 déclarations pour 1 016 noms et 16 groupes**, dont deux noms à variantes
conditionnelles. Les **82 fonctionnalités Permissions Policy ne sont pas 82 demandes runtime**.
Voir les révisions, conditions et limites dans [coverage-catalogs.json](coverage-catalogs.json).

## 2. Validation logique locale — résultats établis

| Vérification | État au relevé | Preuve / frontière |
|---|---|---|
| Construction du registre avec verrou obligatoire | **PASS** | 2 325 objets logiques, 1 694 cellules ; exécution locale sans MCP |
| Validation stricte du registre et des rattachements de tâches | **PASS** | comparaison JSON canonique stricte, ensembles/payloads/arêtes attendus, UUID de tâches |
| Tests indépendants du registre | **59/59 PASS**, **204,908 s** | [log conservé](proofs/coverage-registry-tests.txt) |
| Verrou SHA256 et résumé fini | **Contrôlés** | 13 fichiers d’entrée ; compteurs et empreinte de l’ensemble des clés |
| Tests indépendants du stockage physique | **39/39 PASS**, **15,618 s** | [log conservé](proofs/coverage-storage-layout-tests.txt) ; total indépendant : 98 tests |

Les contre-tests couvrent notamment pertes de domaines/cas/sources/entrées/variantes/tâches/dettes,
altérations de payloads/arêtes, `true` contre `1`, formes invalides, claims runtime ajoutés, verrou absent
ou malformé et mutations des octets de chaque entrée réellement lue. Un JSON rejoué contre ses seules
entrées tronquées ne suffit pas ; le verrou gelé et les attentes indépendantes sont nécessaires.

Le verrou [coverage-input-lock.json](coverage-input-lock.json) n’est pas régénéré par `build` ou `validate`.
La commande `lock-inputs` est un **outil explicite de revue/gel**, jamais une réparation automatique ni
une preuve de complétude. Une modification légitime nécessite revue des nouvelles entrées, de leurs
compteurs/ensembles et des tests avant de publier le verrou renouvelé.

## 3. Modèle logique et stockage physique — contrat à vérifier

Les notes PO sont des notes ordinaires typées par leur contenu et leurs tags, pas des labels de graphe
inventés. Chaque objet logique possède un parent unique hors racine ; les références sources/surfaces/tâches
s’ajoutent au classement. Voir [coverage-model.md](coverage-model.md).

La correspondance de persistance associe chaque **clé logique à un UUID observé + JSON Pointer résolu**.
Les objets regroupés doivent être reconstructibles exactement depuis les corps relus : une liste de titres,
un résumé ou un pointeur sans objet complet ne suffit pas. Le regroupement physique ne supprime pas les
2 325 objets logiques et ne fabrique pas un UUID par objet inline.

Les arêtes internes restent des **données JSON**. Les liens **Note → Note / Note → Task** effectivement
matérialisés au niveau des documents doivent être comptés et relus séparément. La présence d’une arête
dans l’inventaire ne prouve pas sa création dans Neo4j. Une préparation de 237 documents n’est pas un import.

## 4. Persistance MCP et relecture — établies

- **237 documents canoniques + 8 index = 245 notes** présentes dans le projet de connaissance. **2 325 clés → UUID réellement observé + JSON Pointer résolu**, index également relu en base.
- **245/245 corps, UUID et projets relus exactement**. Les réponses MCP élidées n’ont jamais été comparées à un résumé : récupération des artefacts complets avec `validate.read`.
- **1 394 liens canoniques** relus dans les `anchors` sortantes des 237 notes, ensembles attendus/existants identiques ; maximum 69 par note. Les projections entrantes supérieures à 100 éléments étaient élidées par budget, donc non utilisées comme preuve complète.
- **440 arêtes logiques internes** restent JSON, pas des relations Neo4j inventées. **8 liens index→racine** et **3 liens racine→plans/ressource** contrôlés séparément.
- **154 tâches de raffinement créées et relues** ; les **173 UUID de tâches référencés**, nouveaux et historiques, existent réellement.
- Réconciliation finale : **0 note manquante, 0 UUID dupliqué, 0 création ou lien supplémentaire nécessaire**. C’est une réconciliation sans écritures, pas une affirmation de nombre d’insertions retourné par `MERGE`.

Preuves machine : [coverage-import.json](coverage-import.json), [coverage-validation.json](coverage-validation.json). Racine PO : `e037d33e-b059-4b7a-873e-76eb70169c41` ; plan : `83144009-8ed6-41fc-86b8-6a3c391a1ede`.

### Refus conservé, sans désactiver le filtre

Un agrégat public a reçu HTTP500 et a été confirmé absent. Deux reproductions indépendantes des regex du backend relu détectent uniquement H4 : un candidat de 24 257 caractères traverse plusieurs records, aucun des 23 records isolés ne matche H1–H7. La cause serveur reste une inférence (pas de log serveur consulté). Le [layout explicite](coverage-storage-layout.json) sépare uniquement ces records, **sans changer leurs payloads, sans encoder de secret, sans désactiver le scanner**. Un secret réel ne doit jamais être fragmenté pour le persister. Les 23 notes séparées ont été relues intégralement.

### CI : ajout local, non exécution distante

`.github/workflows/native-coverage.yml` : `actionlint` PASS, commandes de validation locales PASS, 98 tests indépendants PASS. Compare aussi les 11 noms des états natifs, avec contre-exemple de remplacement à nombre constant. Aucun réseau catalogue, outil de permission ou écriture MCP dans les tests. La branche n’est pas encore poussée/fusionnée, le workflow n’a pas tourné sur GitHub et n’est pas configuré comme check requis. Le verrou ne se régénère jamais en CI.

## 5. Reproduction locale avec Python 3.13

Depuis la racine du dépôt contenant ces documents, sans réseau ni appel de permission :

```sh
python3.13 docs/native-atlas/coverage_registry.py build --output /private/tmp/native-coverage-inventory.json
python3.13 docs/native-atlas/coverage_registry.py validate --output /private/tmp/native-coverage-inventory.json
python3.13 -m unittest discover -s docs/native-atlas -p 'test_coverage*.py' -v
python3.13 docs/native-atlas/coverage_storage.py --existing docs/native-atlas/coverage-storage-existing.json --output /private/tmp/native-coverage-storage-plan.json
```

Le stockage lit `docs/native-atlas/coverage-inventory.json`, pas l’export temporaire des premières commandes.
Le fichier `--existing` doit contenir les correspondances issues de réponses MCP réellement observées,
pas des UUID inventés pour exécuter la commande. Le résultat préparé reste local : aucun de ces scripts
ne réalise l’import PO.

**Uniquement après revue indépendante des entrées modifiées**, renouveler explicitement le verrou :

```sh
python3.13 docs/native-atlas/coverage_registry.py lock-inputs
```

Ne jamais lancer cette dernière commande pour faire disparaître un échec de hash ou de compteurs sans
en comprendre la cause. Relancer ensuite les validations et l’audit indépendant sur le gel publié.

## 6. Limites non levées

`open_world: true` et `runtime_qualified: false` restent intentionnels. Les **42 dettes** de
[coverage-open-debts.json](coverage-open-debts.json) couvrent notamment les catalogues complets d’API et
d’entitlements Apple/Windows, les variantes OS/SDK, modules Android/OEM, politiques Linux, profils/protocoles,
certification, programmes privés, matériel et distribution. Leur présence fournit des prochaines actions,
pas leur résolution ni une fermeture de tout l’univers natif.

Le graphe n’est ni une autorité de permission ni une preuve de support. Sources documentaires, tests de
contrat, typechecks SDK, builds liés/signés, simulateurs, appareils physiques et admission de distribution
restent des niveaux de preuve distincts. Aucune permission n’est demandée, aucun droit n’est élargi et
aucune qualification native supplémentaire ne découle de cet inventaire ou de son import.
