# Validation de l’atlas — portée exacte

Date : 03/12/2026. **Cette recette vérifie une documentation et son seed, pas les fonctionnalités natives.**

## Contrôles effectués

- Relecture This au checkout `08b78a377dae9c9d594b411e8942d23bd2a20c9e` et référence locale main `be8e3d9c0b5c7768d5271f0b67bdfeadaf4591e9`.
- Relecture Atelier `53ab4812a6d04d05a44c89332782faebfe67eee5`, son main local et ses manifests ; pas de `fetch`.
- Extraction des listes/dispatch/sélecteurs et relecture ciblée des stubs. Les noms « logique native présente » désignent une observation statique non qualifiée, pas toutes les branches d’exécution.
- Reproduction de l’extraction à SHA fixes dans le worktree isolé ; compteurs et états comparés à l’export initial.
- `validate_atlas.py --repo .` : JSON, références, 77 IDs de surfaces, 21 tâches, DAG acyclique, chevauchements de chemins exacts/parent-enfant ordonnés, liens Markdown locaux, hashes et lignes de 44 fichiers sources révisionnés.
- Quatre contre-tests en mémoire refusés : documentation présentée comme preuve runtime, dépendance cyclique, stub image masqué, qualification matériel inventée.
- Lint réellement exécuté par l’auditeur : `rustc -O scripts/lint-harness-portability.rs -o /private/tmp/native-atlas-lint` puis exécution sur `crates/this-harness/src` : rc=0. Le binaire de lint compilé avec `--test` n’exécutait aucun test ; il n’est pas compté comme une suite comportementale.
- Relectures indépendantes Apple et multi-plateforme de l’architecture et de la délégation ; corrections intégrées : CarPlay scène iOS, réseau Watch/URLSession, processus App Intent, état non observable HealthKit, gates de distribution, build/tests isolés, provenance binaire, invalidation des preuves et conflits latents de manifests/lockfiles.
- FeatureGraph PO : création, ajout de 10 fichiers existants, puis `get_statistics` relu à `entity_count: 10`.
- Plans PO : 4 tâches d’audit et 21 tâches **proposées** dans un plan séparé `draft` ; aucun `run`, `delegate_task` produit, trigger, push, déploiement ou appel de permission native.

## Rejouer

```sh
python3.13 docs/native-atlas/validate_atlas.py --repo .
python3.13 docs/native-atlas/scan_operations.py --repo . --output /tmp/native-atlas-reproduced.json
git diff --check
```

`scan_operations.py` utilise les deux commits littéraux du relevé. Il échoue si les objets Git ne sont pas présents,
plutôt que de substituer le main courant. Les libellés historiques HEAD/origin/main du JSON initial sont accompagnés
de leur SHA ; la reproduction utilise le SHA comme `ref` et un `snapshot_label`.
Comparaison pertinente : révision, capacités, opérations, arguments/provenance/états/compteurs ; pas le libellé de ref.

## Ce qui n’a pas été vérifié

- Ni builds/tests Cargo complets du produit ni interaction simulateur/matériel/GUI.
- Ni requête à contacts/photos/santé d’une personne, ni signature Apple/Windows, ni APNs/FCM réels.
- Ni validation de store, entitlement effectif, approbation Apple ou éligibilité véhicule.
- Ni calcul fiable du code manquant, charge d’exploitation ou performance d’une plateforme.
- Ni état d’une branche distante après le relevé, ni code présent dans tous les worktrees et dépôts possibles.
- Ni scan HTTP exhaustif ou archivage complet des 285 références. Le registre conserve consultation complète/extrait/portail quand disponible.
- Ni absence globale de conflits d’écriture : les périmètres candidats ne comprennent pas encore toutes les écritures induites par build/génération. L’intégrateur des fichiers partagés et l’admission atomique restent préalables au scale.

Les métriques du graphe PO ont servi à orienter les lectures ; elles ne certifient pas le contenu des sources,
la complétude du call graph FFI, la permission d’écrire un projet ni le fonctionnement sur appareil.
