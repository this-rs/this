# Validation du lot AUTH-NATIVE

Mesurée le **03/12/2026**, branche locale `feat/native-authorization-contract`, worktree isolé. Base atlas `1f9ab890f8cabb08593796c4dae2ad4de9bdca7c`, code initial `be8e3d9`. Ce rapport clôt le lot borné A0–A3, **pas le plan complet** `38fefb1c-335b-40dc-8a11-130e78b46378`.

## Résultats finaux observés

| Vérification | Résultat et portée |
|---|---|
| `cargo +1.95.0 test -p this-platform --locked --offline` | **107 unitaires +12 intégrations réussis**, aucun ignoré ; contrat pur, sans OS |
| `cargo +1.95.0 test --manifest-path crates/this-device-tauri/Cargo.toml --locked --offline --features banc` | **310 unitaires +30 intégrations réussis**, 1 exemple doc ignoré ; vrai build Rust/Tauri/macOS avec bibliothèque Swift native compilée |
| `check_authorization_mappings.py --sdk-typecheck` | **89 assertions simulées +20 contrôles structurels**, deux typechecks Apple réussis |
| `validate_authorizations.py` | Ensembles exacts **22 capacités /85 méthodes**, références cohérentes, **4 corruptions négatives refusées** |
| `validate_atlas.py --repo .` | 44 preuves historiques Git vérifiées ; 285 sources documentaires, 77 surfaces, 21 lots ; pas de contrôle HTTP de tous les liens |
| Gel des sources | **94 fichiers Rust/Swift inchangés** pendant la validation finale, empreintes dans [authorization-validation.json](authorization-validation.json) |
| Format/diff | `rustfmt --edition 2024 --check` sur les fichiers Rust du lot, `git diff --check` |

Total : **459 tests Rust réussis**, pas 459 autorisations ou scénarios appareil. Les tests incluent une exécution réelle des sept entrées de notifications **hors bundle**, où les gardes doivent refuser avant de joindre le centre système ; ils n'ouvrent pas un dialogue de permission. La suite Linux conditionnelle compte zéro test compilé sur cet hôte macOS, pas une réussite matérielle Linux.

Le vrai build macOS et le typecheck iOS ne sont pas la même preuve : iOS utilise le fixture **FAUX Tauri** uniquement pour résoudre ses symboles lors du typecheck de l'arbre Swift contre les vraies API Apple. Pas de lien réel Tauri/SPM iOS, de binaire signé ou d'appareil testé. SDK Xcode 26.2, compilateur Swift6.2.3 en **mode Swift5**, cibles macOS13/iOS13 ; la cible déclarée SPM iOS15 n'est pas changée. Voir [le protocole Swift](authorization-swift-validation.md).

## Contre-exemples couverts

- Restricted, Limited, WriteOnly, Provisional, Ephemeral et inconnus futurs : aucun rabattement vers Granted/Prompt.
- Erreurs natives conservées dans le JSON riche ; malformed/kind inconnu refusés, pas transformés en matériel Unsupported.
- HealthKit read caché par l'OS → NotObservable ; demande workout-only read-only, une quantité ciblée, aucun scope de trois quantités inventé si absent.
- Contacts Limited → lectures de la sélection, pas création implicite ; Calendar WriteOnly → création, jamais lecture/update/delete.
- Réseau local passif → Unknown, pas accord historique ; refus du browse Mac non remplacé par succès vide.
- FaceId indisponible → Unknown générique, pas preuve d'absence de matériel ; gestes biométriques restent par utilisation.
- Linux `Request::Status` ne sonde plus caméra/IIO/BlueZ/GeoClue ; les opérations explicites restent gated.
- Capture/location : seules les capacités de la bonne famille sont acceptées ; défauts autorisés complétés identiquement avant porte et appel.
- Speech live exige **Speech + Microphone**, y compris dans la file de questions ; fichier déjà détenu ne requiert pas le micro. Vidéo actuelle sans input audio : pas de droit micro inventé.
- Les familles JSON strictes ne reçoivent pas l'annotation du statut générique ; Photos conserve son enum restreint mais comprend Restricted/Unknown.

## Reproduction et incidents intermédiaires

Les commandes Cargo ont utilisé `RUSTC_WRAPPER=`, `CARGO_HOME=/Users/triviere/.cargo`, `RUSTUP_HOME=/Users/triviere/.rustup`, des targets séparés sous `/private/tmp` et `CLANG_MODULE_CACHE_PATH=/private/tmp/native-auth-cargo-clang-cache`. Les `Cargo.lock` sont ignorés par ce dépôt : les fichiers utilisés restent dans le worktree et leurs empreintes sont enregistrées, mais un clone neuf doit d'abord résoudre ses dépendances. Aucun lock ni manifeste produit n'a été changé pour forcer le résultat.

Le MCP `validate` a refusé le cwd temporaire (sa racine autorisée est leptos) ; validations shell bornées utilisées sans changer les permissions du MCP. Premier blocage cache Swift du sandbox : relance avec autorisation ciblée. Échecs intermédiaires **non comptés comme preuves vertes** : fixtures anciennes supposant Ephemeral inconnu ou Health sans scope ; une compilation pendant les dernières éditions Swift ; puis référence `authorizedWhenInUse` en expression interdite par le SDK macOS malgré un mock vert. Fixtures corrigées selon les nouveaux invariants, garde natif passé au switch, sources gelées et toutes les validations finales relancées. La rectification SDK reste documentée.

Les sorties complètes locales sont `/private/tmp/native-auth-platform-test.log`, `/private/tmp/native-auth-plugin-final.log` et `/private/tmp/auth-final-sdk-stable/`. Leurs empreintes et celles des sources sont conservées dans le JSON ; ces chemins temporaires ne sont pas un archivage distant.

## Suite obligatoire, pas une complétude revendiquée

- **A4** `940f21ea-2248-4567-8f5e-26b5366408f9` : adoption Atelier/harness, `garantir_permission`, attente de toutes les décisions composites, UI des11 états et preuve de bout en bout. Dépôt Atelier **non modifié**.
- **A5** `7c59df42-f184-47df-9880-2e6a3879eee3` : précision CoreLocation, options/réglages notifications, raisons biométriques.
- **A6** `399e8fe3-ee41-4062-b31b-0fe9131aaef7` : scopes et durée/révocation de ressources, bookmarks/URI, Photos addOnly.
- **A7** `6eefbc5d-7d6b-4eac-a15e-7046473d7b2b` : manifests/entitlements/version/packaging, dont **NSLocationUsageDescription macOS** ; table Android actuelle partielle.
- **A8** `131fab51-1ead-47c7-b722-60fe89166b68` : dialogues, refus, restrictions, révocation, reprise et profils signés sur appareils/services réels.

Android, Windows, Web et les surfaces compagnons de l'atlas ne deviennent pas des backends natifs par ce lot. Les notes/observations du graphe ne délivrent jamais de grant ; le nouvel index de code devra suivre l'intégration de la branche dans le dépôt principal. Aucun push, merge, déploiement, demande d'autorisation OS ou permission humaine forcée.
