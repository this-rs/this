# Atlas natif du harness

**État au 3 décembre 2026 — audit documentaire et statique, architecture proposée.**

L’objectif est de savoir **où le harness peut vivre**, quelles surfaces peuvent le représenter,
quels appareils il peut commander à distance, quel code existe réellement et comment répartir
les deltas entre agents sans dupliquer le cœur ni les permissions.

## Livrables

| Document | Contenu |
|---|---|
| [Audit du code](code.md) | This/Atelier/harness, révisions et chemins, compteurs, stubs, déclarations trompeuses, tests/CI et limites |
| [Apple](apple.md) | iPhone/iPad/Mac, Watch, widgets, Island/Live Activities, Siri/intents, CarPlay, TV/Vision, extensions/accessoires |
| [Capacités Apple](apple-capabilities.md) | API par domaine : contacts, calendrier/photos/speech, capteurs, NFC, accessoires, impression, partage et extensions privilégiées |
| [Android et autres plateformes](platforms.md) | Android/Wear/Auto/AAOS/TV/XR/ChromeOS, Windows, Linux desktop/server/edge, web/PWA, embarqué/RTOS, IoT et tiers |
| [Capacités Android/Windows/Linux](platform-capabilities.md) | Matrice API caméra/audio/localisation/données/fichiers/biométrie/clipboard/notifications/input/objets/bus |
| [Autorisations natives](authorizations.md) | Contrat This, scopes et gaps des 22 capacités / 85 méthodes ; observation native, consentement module, demandes ciblées et raccord réel au harness |
| [Architecture cible](architecture.md) | Cœur partagé, services natifs, adapters, projections, cycle de vie, gates et critères de qualification |
| [Graphe et agents de code](graph.md) | Ce qui existe, modèle proposé, corpus Swift/Kotlin, claims/fencing, preuves et délégation sûre |
| [Backlog](backlog.md) | 21 lots proposés et dépendancés, critères, périmètres candidats et raccords aux chantiers actifs |

Exports exploitables par les futurs outils de graphe :

- [atlas.json](atlas.json) : **77 entrées** de familles/surfaces/profils/protocoles, rôles et rattachement aux lots ;
- [operations.json](operations.json) : inventaire statique de **81 méthodes au checkout observé** et **85 à la référence main**, capacité/arguments/provenance/hash et état iOS/Mac/Linux par opération ;
- [authorizations.json](authorizations.json) : matrice des **22 capacités / 85 méthodes**, scopes/gaps et profils/provenances centralisés ; baseline statique séparée des deltas d’autorisation du chantier ;
- [sources.json](sources.json) : **285 références officielles/amont uniques** normalisées (URL sans slash final), profondeur de consultation conservée ;
- [sources-apple.json](sources-apple.json) et [sources-platforms.json](sources-platforms.json) : relevés documentaires originaux des agents ;
- [backlog.json](backlog.json) : export du plan proposé et références canoniques des tâches PO.

**Les 77 entrées ne sont pas 77 ports implémentés.** Elles mélangent volontairement profils OS,
surfaces et protocoles mais les typent séparément : ces objets ne doivent pas finir dans une seule enum `Platform`.
L’export `atlas.json` initial est un **seed**, pas une migration du graphe. Le chantier NATIVE-REF
ci-dessous conserve un inventaire logique élargi réellement persisté ; son état de vérification
ne doit pas être déduit de cet export historique.

## NATIVE-REF — couverture finie et conservation dans PO

Plan : `83144009-8ed6-41fc-86b8-6a3c391a1ede`. Projet PO **work** :
`93ac9bec-46e2-4683-b79e-e474c1202e0e`. Base documentaire/code :
`b8ccc97ee33221285173eb33c8341032abf965a6`. Relevé du **3 décembre 2026**.

| Ensemble logique conservé | Taille et portée |
|---|---|
| Sources normalisées | **385** fiches/provenances ; pas une archive intégrale de 385 sites |
| Surfaces × capacités | **77 × 22 = 1 694** obligations d’audit, pas des ports implémentés |
| Opérations historiques This | **85**, distinctes de toutes les API natives fournisseurs |
| Domaines / cas | **110 / 481**, avec exigences, inconnues et vérification attendue |
| Entrées de catalogues épinglés | **1 105** : **1 016 noms AOSP + 7 W3C Permissions + 82 Permissions Policy** ; ces dernières ne sont pas 82 prompts |
| Dettes ouvertes | **42**, chacune rattachée à une vraie tâche de raffinement |
| Tâches de raffinement référencées | **154 = 110 domaines + 2 catalogues + 42 dettes** |
| Inventaire / persistance vérifiée | **2 325 objets logiques**, **237 documents PO + 8 notes d’index**, corps et pointeurs relus ; pas 2 325 notes distinctes |
| Qualification native apportée par ce registre | **Zéro** : aucune permission, signature, installation ou exécution matérielle accordée/qualifiée |

Les données sont dans [coverage-inventory.json](coverage-inventory.json), les trois registres de domaines
([Apple](coverage-apple.json), [plateformes](coverage-platforms.json), [transverse](coverage-crosscutting.json)),
[coverage-catalogs.json](coverage-catalogs.json) et [coverage-open-debts.json](coverage-open-debts.json).
Le [modèle de couverture](coverage-model.md) décrit les notes PO ordinaires typées par données/tags,
l’arbre logique **enfant → parent**, les références sources/surfaces/tâches et la correspondance
**clé sémantique → UUID réel + JSON Pointer**. Des objets peuvent partager une note sans perdre leur contenu.
Une arête interne au JSON n’est pas une arête Neo4j créée : les liens physiques doivent être vérifiés séparément.

**Persistance et liens PO : vérification non achevée dans ce relevé.** Le coordinateur ajoutera les UUID,
compteurs physiques et résultats de relecture réellement observés dans
[coverage-validation.md](coverage-validation.md). La persistance est vérifiée : **2 325 objets**, **1 394 liens canoniques**, index complet en base, aucun UUID inventé pour les objets inline. Les **98 tests indépendants ont PASS** (59 registre + 39 stockage/layout). Les réponses élidées ont été relues via leurs artefacts intégraux. Aucune qualification native n’en découle.

Le [verrou des entrées](coverage-input-lock.json) impose les SHA256 des **13 fichiers d’entrée** et le résumé
de l’inventaire fini. `build` et `validate` le contrôlent obligatoirement et ne le régénèrent jamais.
Après une **revue indépendante explicite** des changements seulement, `lock-inputs` renouvelle ce gel :
ce n’est pas une garantie automatique de complétude, ni une commande à lancer pour masquer un échec.

```sh
python3.13 docs/native-atlas/coverage_registry.py build --output /private/tmp/native-coverage-inventory.json
python3.13 docs/native-atlas/coverage_registry.py validate --output /private/tmp/native-coverage-inventory.json
python3.13 -m unittest discover -s docs/native-atlas -p 'test_coverage*.py' -v
python3.13 docs/native-atlas/coverage_storage.py --existing docs/native-atlas/coverage-storage-existing.json --output /private/tmp/native-coverage-storage-plan.json
# Uniquement après revue indépendante des entrées modifiées :
python3.13 docs/native-atlas/coverage_registry.py lock-inputs
```

Le préparateur de stockage lit l’inventaire versionné du dossier, pas l’export `/private/tmp` des deux
premières commandes ; sa correspondance `--existing` doit provenir des UUID réellement observés par MCP,
jamais de valeurs inventées. Ces commandes locales n’écrivent pas dans PO.

Les catalogues d’API Apple/Windows, variantes OS/SDK, OEM, programmes privés, certifications et matériel
restent notamment des périmètres à inventorier/qualifier, explicités dans les **42 dettes**. Le monde est
ouvert : aucun de ces nombres n’établit une couverture universelle des API actuelles ou futures.

## Ce que l’on a effectivement

Référence principale : **This `be8e3d9c0b5c7768d5271f0b67bdfeadaf4591e9`**, valeur locale d’`origin/main`
au relevé, **sans `fetch`**. Checkout This observé : `08b78a374dae9c9d594b411e8942d23bd2a20c9e`.
Atelier observé : `53ab4812a6d04d05a44c89332782faebfe67eee5`, distinct de son `origin/main` local.
Les numéros de ligne ne valent que pour la révision indiquée ; l’audit n’affirme rien sur une branche distante non relue.

| Cible | Verdict borné à ces sources |
|---|---|
| iOS/iPadOS | Pont Swift réel ; 85 méthodes déclarées, dont **4 stubs inconditionnels**. Permissions/matériel/build signé à qualifier. |
| macOS | Rust↔Swift statique, dispatch de **65 méthodes vers des familles avec logique non qualifiée**, un chemin status séparé, **1 stub**. |
| Linux desktop | **7 méthodes de famille et 4 statuts** ; ce n’est ni capture audio complète ni parité iOS. |
| Android / Windows | OS et contrats présents, **pas de backend appareil natif dans le plugin audité**. Cela n’efface pas les possibilités de contrôle distant. |
| Widgets / Live Activities | Extension WidgetKit et Dynamic Island réelles ; App Group désactivé et producteur de snapshot widget non trouvé dans les sources suivies. |
| Watch / CarPlay / Wear / Auto / AAOS / TV / XR | Pas de cible native trouvée dans le périmètre suivi audité ; documentation et architecture candidates, pas absence universelle de faisabilité. |
| Serveur / embedded Linux | Cœur portable à composer sans dépendance UI ; profil produit et preuves à compléter. |
| MCU / RTOS | Le harness actuel utilise `std` ; passerelle/endpoint borné par défaut, pas port `no_std` présumé. |

Deux défauts prioritaires : `imageGenerate` est scaffoldé mais annoncé `Live` ; `file.pick` est annoncé sur des
backends qui n’exécutent pas les méthodes nommées. Les parités de présence ne suffisent pas.
Autre dépendance avant les agents : le corpus Atelier filtre Swift/Kotlin hors de l’enrichissement texte,
alors que les parseurs correspondants existent déjà dans Obrain. Voir [audit](code.md) et [graphe](graph.md).

## Direction recommandée

1. **Réparer la vérité du support et le corpus code**, puis figer le contrat et le banc.
2. **Conserver le cœur Rust** et extraire uniquement les services natifs partagés hors de l’adaptateur Tauri.
3. **Séparer hôte / compagnon / surface / passerelle** ; UI native spécifique là où le SDK l’exige, pas réécriture native systématique de toute l’app.
4. **Qualifier par opération et contexte** : code présent, compilé, lié/signé, testé en émulateur, testé sur matériel et admis à la distribution restent distincts.
5. **Déléguer par fichiers possédés et preuves indépendantes**, avec droits minimaux, build/tests isolés et intégration sérialisée des fichiers partagés.

Le nombre de lignes manquantes **n’est pas mesuré**. Faire un vertical slice par adaptateur avant chiffrage :
contrat/codegen et services partagés évitent justement de multiplier les mêmes milliers de lignes.

## Vérifications reproductibles

Depuis un clone This contenant les deux commits de référence, avec Python 3.13 :

```sh
python3.13 docs/native-atlas/validate_atlas.py --repo .
python3.13 docs/native-atlas/validate_authorizations.py --repo .
python3.13 docs/native-atlas/scan_operations.py --repo . --output /tmp/native-atlas-reproduced.json
```

Le premier contrôle cohérence JSON/références/DAG/chevauchements déclarés, liens locaux, provenance et hashes
des objets Git ; quatre contre-tests doivent être refusés. `scan_operations.py` réextrait les SHA fixes,
sans réseau ni checkout.
Le validateur d’autorisations confronte les ensembles exacts au `Capability`/Serde/`ALL` et aux `METHODS`
du code courant, résout les références sources/profils, contrôle scopes/gaps et qualifications ; ses quatre
fixtures négatives (doublon, méthode absente, profil et source inconnus) sont mutées en mémoire et refusées.
Il ne recalcule pas les hashes Git historiques et n’exécute aucun appel de permission ni test Cargo.
Ce sont des outils d’audit **regex/heuristiques**, pas un analyseur sémantique général ni un banc matériel.
Pour `validate_atlas.py`, sans `--repo`, seuls les contrôles internes sont exécutés, sans relire les objets Git.
`validate_authorizations.py` lit toujours le code courant du checkout contenant le script, ou celui de `--repo`.

Le lint de portabilité du harness a aussi été exécuté pendant l’audit : succès, aucune API de plateforme interdite.
**Aucun `cargo test` complet, appareil, simulateur, archive signée, store ni permission OS n’a été exercé pour cet atlas.**
La recette de validation documentaire est détaillée dans [validation.md](validation.md).

## État PO et suite

- Audit : plan `4f42913a-d1ee-4fcc-a7d2-fd9f2733faf2`.
- Architecture : RFC **proposée** `f187b271-62ff-4b09-ba41-f70f67a6db56`.
- Backlog : plan **draft** `5d463043-1b1d-45f9-a2ee-136b96c08acb`, aucun runner/trigger lancé.
- Périmètre code existant : FeatureGraph `80d8eccd-1271-4992-a6bf-e95a471558f5`, **10 fichiers**, liens relus par statistiques.

Les lots sont prêts pour **revue/raffinement**, pas tous pour écriture automatique : plusieurs restent des epics,
des chemins traversent plusieurs dépôts et les SDK/matériels/entitlements restent à acquérir ou confirmer.
La première vague utile est N00/N01, puis contrat/banc/claims avant tout essaim multi-plateforme.

## Limites de complétude

Cet atlas couvre les **familles et grandes surfaces** demandées et leurs points d’entrée documentaires ;
ce n’est pas une copie de toutes les documentations fabricants, de chaque API, SKU, distribution Linux,
firmware OEM ou SDK propriétaire. Certaines sources ont été lues par extrait officiel indexé ou portail,
et leur niveau de lecture est conservé. Pas d’archive immuable des pages ni de contrôle HTTP de tous les liens.
Les sources web et règles de distribution doivent être revalidées au démarrage de chaque lot.

Les décisions produit encore nécessaires : plateformes prioritaires, OS/SDK minima et architectures maintenues,
mode Store/installation locale/entreprise, Watch indépendante ou compagnon, compte/entitlement CarPlay,
modèle de publication des modules téléchargés, matrice matériel et budgets de consommation.
Ces décisions n’empêchent pas l’inventaire ; elles empêchent de promettre une implémentation déployable partout.

### Garde CI documentaire

`native-coverage.yml` vérifie le verrou sans le régénérer, compare les capacités/opérations et les 11 noms de `PermissionState` au Rust courant, reconstruit le stockage et exécute les 98 tests et contre-exemples. Workflow ajouté et linté localement, pas encore poussé/exécuté sur GitHub ni configuré comme check obligatoire. Les 42 dettes restent ouvertes ; ce garde ne démontre ni les API futures ni le comportement matériel.
