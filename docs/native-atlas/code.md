# Audit natif This / Atelier / harness — lecture seule, 03/12/2026

Référence PO : plan `4f42913a-d1ee-4fcc-a7d2-fd9f2733faf2`, tâche A0 `92ae6642-833d-42b8-9b13-cc7c6ea837ab`.

## Registre et limites

- **RELU** : sources Git, manifeste, dispatch, contrats, tests et CI ci-dessous. **MESURÉ** : extraction statique des listes et sélecteurs, sans build complet ni appareil.
- Aucun iPhone, Apple Watch, appareil Android, simulateur, archive signée, serveur Linux ou Windows n'a été exercé pendant cet audit. Les commentaires historiques d'une mesure sur appareil ne sont **pas** une qualification actuelle.
- Aucun produit, `.git`, statut de clôture PO ou chat existant n'a été modifié. Les livrables sont dans `/private/tmp`.
- `HEAD` n'est pas `main`. Les chemins/lignes sans autre précision sont ceux du `HEAD` du dépôt concerné. Le JSON fournit pour chaque opération la révision exacte, le chemin, la ligne et le SHA-256 du fichier. Ne pas appliquer ces lignes à une autre révision.

### Révisions relues

| Dépôt | Checkout HEAD | `origin/main` local, non rafraîchi |
|---|---|---|
| `this` | `08b78a374dae9c9d594b411e8942d23bd2a20c9e`, `fix/mcp-nonce-stable` | `be8e3d9c0b5c7768d5271f0b67bdfeadaf4591e9` |
| `atelier` | `53ab4812a6d04d05a44c89332782faebfe67eee5` | `cfd730b1d87cf2ed33eef333b9adf0470f76baa4` |
| dépôt séparé `this-harness` | `a64988910247512e2a287959121ff0fcd94f2dc7`, commit du 19/11 | non utilisé comme vérité du produit |

`atelier` a **1 commit propre contre 25 commits propres d'origin/main** (`git rev-list --left-right --count HEAD...origin/main`). Les changements locaux de questions shell actionnables ne sont pas dans l'origin/main relu : ne pas les déclarer livrés sur main. Le checkout `atelier/this` est un symlink vers `/Users/triviere/projects/this-rs/this` ; `src-tauri/this` n'existe pas. Les dépendances `path = "../this/..."` de `src-tauri/Cargo.toml` passent donc par ce symlink.

## 1. Résultat central : contrat ≠ sélecteur ≠ implémentation ≠ disponible sur ce build

| Compteur statique | This HEAD | This `origin/main` |
|---|---:|---:|
| `Capability::ALL` | 21 | **22** |
| `device_bridge::METHODS` | 81 | **85** |
| sélecteurs iOS `@objc public func` | 92 | **96** |
| méthodes du contrat déclarées côté iOS | 81 | 85 |
| méthodes iOS ayant une logique native, non qualifiée runtime | 81 | **81** |
| méthodes iOS qui sont des stubs inconditionnels | 0 | **4** |
| branches macOS vers une logique de famille, hors stubs | 62 | **65** |
| chemin macOS supplémentaire `Request::Status` | 1 | 1 |
| stubs macOS inconditionnels | 0 | **1** |
| méthodes de famille Linux dans `SUPPORTED` | 7 | 7 |
| capacités du sous-chemin Linux `Request::Status` | 4 | 4 |

**Ces comptes ne sont pas des nombres de fonctionnalités utilisables** : une méthode peut demander un droit, refuser faute de matériel, nécessiter un entitlement absent, ou ne servir que l'état d'une permission. `status` est un chemin typé particulier et non une garantie de statut pour toutes les capacités.

### Stubs prouvés de `this@be8e3d9`

- `ios/Sources/camera_mic.swift:192–199` : `microphoneStreamStart`, `microphoneStreamRead`, `microphoneStreamStop` rendent **toujours** `unsupported`. Le PCM continu est porté sur Mac, pas sur iPhone ; le flux Speech iOS existant reste un autre chemin.
- `ios/Sources/image.swift:34–36` : `imageGenerate` décode les arguments puis rend **toujours** `not_supported_yet`, sans inférence.
- `macos/Sources/image.swift:12–13` : `MacImage.generate` rend **toujours** `not_supported_yet`.
- Pourtant `this-agent/src/surface.rs:1009–1014` annonce `device.image_generation` en `Status::Live`. Le test de comptage `:1953–1957` assume explicitement « Live avec stub ». Cela contredit la définition publique de `Status::Live` (« tourne aujourd'hui »). Une parité de présence ne suffit pas à empêcher ce mensonge.

Le JSON compagnon donne la liste exhaustive des **85 noms**, des **22 capacités**, leur association fixe ou dépendante de `args.capability`, les arguments présents dans `missing_args`, et l'état statique iOS/Mac/Linux par méthode. `required_presence_args` n'est pas un schéma complet : types, alternatives (`shareItem`), limites et préconditions natives restent dans les familles et le Swift.

## 2. Architecture réellement en place

### Contrats purs : une bonne base, pas un catalogue complet de toutes les surfaces

- `this-platform/src/lib.rs:1–37` : séparation voulue entre **décision** (crate pur) et adaptation OS. `form.rs:8–17` connaît six OS/contextes : Mac, Windows, Linux, iOS, Android, Web. `FormFactor` (`:53–60`) connaît Desktop/Phone/Tablet/Watch/Web ; **Watch est réservé**, sans coquille cible.
- `this-agent/src/surface.rs:52–65` possède une **autre** énumération : Web/iOS/iPadOS/Mac/Windows/Linux/Android/watchOS/CarPlay/AndroidAuto. Elle mélange OS et surfaces de projection. Ni Wear OS, Android TV/Google TV, AAOS, tvOS, visionOS, Linux headless/embedded, bare-metal ou profils de kiosque ne sont modélisés.
- `this-platform/src/capability.rs` : clés Info.plist et permissions Android, mais pas de matrice complète de versions, entitlements, fonctions en arrière-plan, SKU matériels ou autorisations spéciales. Le modèle Android ne couvre que cinq permissions déclarées (notifications, caméra, micro, localisation, contacts) ; écrire des contacts, Bluetooth ou Health Connect n'est pas implémenté par la simple présence d'une colonne Android.
- `device_bridge.rs:144` (`METHODS`), `:275` (`capability_of`), `:370` (`status_request`), `:390` (`permission_request`), `:647` (`gate`) : le contrat connaît une opération, sa capacité, les arguments et le consentement, sans I/O.
- `this-platform/src/shell.rs:75–134` : événements de shell, cycle avant/arrière-plan, réseau, thème et commandes sérialisables. Ce ne sont pas des cibles WidgetKit/Watch/Auto.

### Le harnais reste portable ; les effets appartiennent aux hôtes

- `this-harness/src/ports.rs:259` : `Transport` ; `:475` : `Permission` ; `:493` : `Toolbox` ; `:589` : `Compactor` ; `:832` : `Recorder`. Traits `?Send`, annulation réveillable et contexte d'appel sont déjà présents : réutiliser ces ports plutôt qu'ajouter des appels Swift/Kotlin dans le harnais.
- `ports.rs:335+` : `ProfilRuntime` distingue garanties réelles de timeout, annulation et isolation ; le défaut est minimal. La compilation native ne doit pas être interprétée comme garantie de supervision.
- `scripts/lint-harness-portability.rs` interdit `std::{fs,net,process}`, API Tokio équivalentes, reqwest, etc. dans le code portable. **Exécuté pendant l'audit sur le checkout This : rc=0**, « aucune API de plateforme interdite ». La compilation du fichier avec `--test` exécute **0 test**, et ne constitue donc pas une suite réussie de comportement.
- `this-harness/Cargo.toml` contient `std`, serde, Rc, et des dépendances wasm ciblées. Cela prouve une architecture native/wasm, **pas** `no_std`/RTOS/bare-metal.

### Le dépôt séparé `this-harness` n'est pas la dépendance actuelle de l'Atelier

- Le dépôt séparé contient six crates extraits, figés au commit initial du 19/11. Son README affirme une consommation via tag, mais son `MOVE.md` décrit encore la migration.
- La preuve de consommation est `atelier/src-tauri/Cargo.toml:49–67` : `this-agent`, `this-harness`, `this-exec`, `this-platform`, `tauri-plugin-this-device` pointent **vers `atelier/this/crates`**, donc le monorepo This local. La CI Atelier fixe `THIS_FRAMEWORK_REV` dans `.github/workflows/ci.yml` (HEAD : `fc11908ec5a072886b6a880de9da25bc755aff62`).
- Toute vague d'agents doit d'abord fixer **le dépôt autoritatif et la révision cible**. Ne pas créer une implémentation neuve dans le dépôt extrait puis supposer qu'Atelier l'utilise.

## 3. Couverture par famille de cibles, sur nos sources

| Famille | Présent | Non prouvé / manque |
|---|---|---|
| iPhone/iPad | plugin Tauri → Swift ; 21 capacités ayant de la logique native ; caméra/photo/vidéo, micro fichier, Speech fichier+flux, BLE GATT, fichiers, contacts/calendrier, santé lecture, NFC, localisation, notifications, ActivityKit | disponibilité matérielle et permissions à mesurer ; HealthKit/NFC déclarés indisponibles par l'hôte ; pas de PCM continu iOS ; génération image stub |
| macOS | FFI C Rust→Swift, bibliothèque statique construite par `build.rs`; photo/vidéo/micro, BLE GATT, localisation+flux, contacts/calendrier, photos/fichiers, partage, notifications, Speech fichier ; PCM continu ajouté sur origin/main | pas de Speech flux dans dispatch ; Health/NFC/CoreMotion/Live Activity refusés ; image stub ; aucun test matériel présent dans cet audit |
| Linux desktop | backend Rust BlueZ/GeoClue2/IIO/portail, 7 méthodes de famille et 4 statuts | capture réelle photo/vidéo/micro **absente** ; BLE GATT au-delà du scan refusé ; pas de notifications/clipboard/fichiers/biométrie/parole/appareil complets |
| Linux server/headless | harnais portable, providers et contrats VFS/exec existants | pas de cible produit explicitement séparée du desktop pour le device ; plugin device dépend de Tauri et ses bibliothèques GTK/WebKit même sans WebView par défaut |
| Android téléphone/tablette | OS reconnu par shell/contrat, permissions partielles de manifeste | **aucun backend device Android**, aucun `.kt`/`.java` suivi dans This ou Atelier HEAD ; `call_native` rend `not_supported` hors iOS/Mac/Linux ; pas de projet `gen/android` dans l'arbre relu |
| Windows | OS/shell générique reconnus ; tests du cœur en matrice CI | **aucun backend device Win32/WinRT** ; pas de job device Windows ; tuer les descendants du shell n'est pas implémenté hors Unix |
| Apple Watch | `FormFactor::Watch` réservé et entrée `watch` Missing | aucun projet watchOS, WatchConnectivity, complication/watch widget ou test associé dans les fichiers suivis audités |
| CarPlay | entrée `carplay` Missing dans carte | aucun target/delegate/template CarPlay suivi ; éligibilité de la catégorie et entitlement à vérifier dans la documentation officielle actuelle, pas à déduire d'anciens tableaux |
| Widgets iOS / écran verrouillé | vrai target extension Xcode, WidgetKit et vues SwiftUI | App Group désactivé ; lecture `widget.json` sans producteur trouvé dans les sources ; pas un widget de module déjà fonctionnel |
| Live Activity / Dynamic Island | implémentation ActivityKit du plugin + voie propre Atelier Rust/FFI/Swift + extension qui peint les régions | duplication des types/appels à gérer ; pas de push distant ; pas une preuve d'exécution ou de persistance illimitée en arrière-plan |
| App Intents / Siri / Shortcuts | entrée `intents` Missing | aucun `import AppIntents` ou cible associée suivi dans les arbres audités |
| Android Auto / AAOS / Android TV / Wear OS | AndroidAuto nommé dans carte, Missing | aucune cible native implémentée ; TV, Wear OS et AAOS non modélisés distinctement |
| Linux embarqué / SBC / kiosque | réutilisation possible des contrats/ports sur un OS disposant de std et services | pas de profil BSP/HAL, DRM/KMS/Wayland kiosk, GPIO/I2C/SPI/CAN/serial, gestion alimentation/OTA explicitement implémenté dans les crates device audités |
| MCU / RTOS / bare metal | aucune cible du périmètre audité | ne pas annoncer le harnais actuel compilable tel quel ; définir un agent déporté/transport avec sous-ensemble de commandes plutôt qu'un portage `no_std` supposé |
| tvOS / visionOS / console / autres OS | aucune cible native trouvée dans le périmètre | surfaces et politiques de distribution à documenter avant toute estimation |

**Absence bornée** : « aucun » ci-dessus concerne les fichiers suivis de This/Atelier et le dépôt extrait inspectés, pas tous les worktrees historiques, tous les dépôts personnels ni les fichiers générés non suivis.

### Linux, exactement

`this-device-tauri/src/linux/mod.rs:130–143` :
`bluetoothState`, `bluetoothScan`, `captureStatus`, `captureRequest`, `locationRequest`, `locationSample`, `gyroscopeSample`.

`:157–172` : capture photo/vidéo/micro, activité motrice et sept opérations BLE GATT sont explicitement refusées. `:176–181` : les statuts supportés sont gyroscope/Bluetooth/caméra/micro. Une socket PipeWire trouvée n'est pas une acquisition audio fonctionnelle.

### Deux incohérences supplémentaires de la carte

1. `this-agent/src/surface.rs:666–671` annonce `file.pick` Live sur Windows/Linux/Android, avec les commandes `filesPick / filesRead / photosPick`, alors que ces commandes sont refusées sur ces backends. Le test de parité porte les entrées `device.*`, pas cette entrée générique. Il faut relier **chaque opération annoncée**, quel que soit son préfixe, à un backend/profil réel.
2. `:680–685` annonce encore « aucun pont natif » sur Linux, malgré le backend Linux partiel qui suit. Ne pas masquer cette contradiction sous un compteur de `Live`.

### Connexion distante : déjà davantage que des runtimes locaux

La question « se connecter à un device » exige **trois relations différentes** dans le graphe : exécuter le harnais sur l’appareil, projeter une surface compagnon, et contrôler/interroger un appareil distant. Ne pas conclure de « pas de runtime Android TV » que « aucune découverte TV ».

- `atelier/src-tauri/src/decouverte.rs:265–282`, `:349–421` : découverte mDNS réelle des téléviseurs par `_googlecast._tcp` et `_androidtvremote2._tcp`, dédoublonnée, bornée à 16, avec IPv4. `tele_decouvrir` est enregistré comme commande (`lib.rs:2056`) et le front `src/appareil.rs:633–685` l’utilise pour ces deux types. Le TXT modèle est **déclaratif**, pas une preuve d’identité ou d’autorisation de contrôle. Aucun échange Cast/Remote v2 n’est implémenté par cette seule découverte.
- `this-device-tauri/src/families/local_network.rs:29–66` et `this-platform/src/device_bridge.rs` : découverte Bonjour pour types ADB/ADB-TLS, Cast, Android TV, HTTP et Atelier. Trouver un service n’accorde aucune permission.
- `this-exec/src/classe.rs:615–622`, `:752–770` : `adb` est une commande de classe réseau pour `devices/connect/disconnect/pair/pull…`, soumise au grant du shell et à la présence du programme. `shell`, `exec-out`, `exec-in`, `root`, `unroot`, `remount`, `install`, `uninstall` montent à **Privilege non accordable**. Donc pas de promesse « l’agent peut déjà installer ou lancer du code sur la TV via ADB ». La référence `sony_telecommande` dans un commentaire de découverte n’atteste pas qu’une télécommande est chargée ou disponible ici.
- `this-mesh/src/lib.rs:1–8` : protocole de maillage signé, porte identité/signature/rejeu ; `atelier/src-tauri/src/services_appareil.rs:1–26` : exposition distante de position arrondie, presse-papiers borné, dépôt de fichier et transfert de modules, sous décision humaine **sur l’appareil destinataire**. C’est du code existant à réutiliser ; ce n’est ni une autorité de déployer du code ni une équivalence avec l’ensemble des opérations du pont local.

Le JSON compagnon est volontairement un registre **du pont local**. Ces chemins distants doivent être des opérations distinctes, liées au transport et à l’autorité du destinataire, dans le registre global du coordinateur.

## 4. Extensions Apple réellement présentes : les séparer du pont

- `atelier/src-tauri/gen/apple/project.yml:29–63` : target `atelier_widget`, extension iOS 17 ; `:65+` : app iOS avec dépendance d'extension. Pas de Watch/CarPlay/App Intents.
- `Widget/AtelierWidget.swift:48–63` : lit `widget.json` via `group.dev.thisrs.atelier`, avec états d'absence explicites ; `:76–82` : timeline `.never` ; `:124–134` : widget small/medium/accessoryRectangular/accessoryInline.
- `project.yml:42–59` et `:115–149` : App Group et entitlements HealthKit/NFC commentés, signature wildcard documentée. **RELU**, pas vérification du profil réellement signé aujourd'hui.
- Recherche de `widget.json`/`reloadAllTimelines` dans `src-tauri/src` : aucun producteur trouvé. L'extension sait peindre un fichier, mais le pipeline graph → état partagé → rechargement n'est pas livré dans ces sources.
- `Widget/AtelierWidget.swift:193+` : vraie `ActivityConfiguration` et régions Dynamic Island. `gen/apple/atelier_native_iOS/LiveActivity.swift:36+` : sessions d'activité par genre. `src-tauri/src/live_activity.rs:121+` : `start/update/end/nettoyer`, voie C FFI `:195+`. Nettoyage des activités héritées au lancement, et supervision distincte du tour, déjà conçus.
- `src-tauri/src/live_activity.rs:351–379` : test qui compare les champs du ContentState entre **app et widget**. Il ne couvre pas la troisième struct homonyme `this-device-tauri/ios/Sources/live_activity.swift:43–50`, qui n'a pas le champ optionnel `etapes` présent dans l'Atelier. C'est une dette de schéma/compatibilité à tester, **pas** une casse runtime démontrée par cet audit.
- `docs/modules-et-harnais.md:21` dit justement que Widget/LockWidget/Activity/Island sont déclarables mais que l'extension ne lit pas encore les vues des modules.

## 5. Shell / agent de code : ne pas confondre processus borné et sandbox OS

- `this-exec/src/lib.rs:1–106` : contrat pur, `Executeur`, trois moteurs déclarés Natif/Wasm/Distant, classes et droits, VFS séparé du montage hôte, protections R1/R2/R3. À réutiliser comme socle de l'agent de code.
- `atelier/src-tauri/src/shell_exec.rs:1–35` : exécuteur natif existant, programme/args séparés, sans PTY ni `sh -c`, limites de temps/octets/débit/classe/droit/cwd ; `:270` : `env_clear`, seulement PATH/LANG/HOME hérités.
- `:281–285` / `:441–447` : groupe de processus et SIGKILL Unix. `:450–454` : **hors Unix la fonction de suppression du groupe est vide** ; `Child::kill` ne garantit pas de tuer les petits-enfants. Prévoir Job Objects sur Windows et tests de descendants.
- `:73–85` / `:120+` : delta disque **observé**, empreinte taille+mtime, 2 000 fichiers / profondeur 12, répertoires ignorés. Ce n'est pas un delta cryptographique, une preuve de modification complète ni une frontière d'accès OS.
- Un `cwd` confiné ne constitue pas à lui seul un bac à sable de processus. Les classes, chemins contrôlés et grants réduisent la surface, mais aucune preuve de confinement OS général n'est produite ici. Avant de multiplier les agents de code, spécifier les garanties réellement offertes par moteur/OS, notamment descendants, symlinks, accès hors racine et processus qui lisent leurs propres configurations.
- HEAD Atelier expose `shell_questions`, `shell_repondre_question`, `shell_programmes_accordes` (`lib.rs:1892–1894`) et crée des questions actionnables. Ces trois commandes sont **absentes** d'origin/main relu : les traiter comme le lot en cours, ne pas recréer le travail ni supposer qu'il est consolidé.

## 6. Documentation locale utile, et péremption constatée

| Source locale | Utilité / limite |
|---|---|
| `this/docs/appareil.md` | architecture contrat/porte/carte, erreurs, setup signé, banc ; annonce 81 méthodes/21 capacités, tableau Mac sous-évalue capture/GATT/flux déjà présents ; section dictée continue devenue périmée par Speech flux |
| `this/docs/capacites-appareil.md` | grand catalogue d'API et de propositions ; très utile comme **liste de recherche**, pas matrice mesurée actuelle ; ses notes « Mac statut seul », « BLE scan seul » et « notifications poster/annuler » sont dépassées par le code relu |
| `this/docs/modules-et-harnais.md` | distingue vues déclarables et rendu effectif par processus compagnon |
| `this/docs/harnais-capacites-moteurs.md`, `harnais-autorisations.md`, `harnais-garanties-runtime.md`, `harnais-catalogue-outils.md` | contrats de moteur, autorisations, garanties et outils ; ne prouvent pas le support d'une cible native |
| `this/docs/portabilite-livraison.md`, `publication-et-disposition.md`, `integration-consommateurs.md` | frontière de livraison/consommation à relier au graphe |
| `this/docs/maillage.md`, `passerelle-rattachement.md` | transport/rattachement, à ne pas confondre avec accès matériel |
| `this/crates/this-device-tauri/MICROPHONE-STREAM.md` (`origin/main` seulement) | contrat PCM Mac ; pas un flux PCM universel |
| `atelier/src-tauri/gen/apple/project.yml`, `Widget/*.swift`, `atelier_native_iOS/LiveActivity.swift` | sources de vérité des cibles et exigences de build iOS, aujourd'hui plus précises que le catalogue global |
| `atelier/docs/noyau-mesures.md` | contexte de mesures noyau ; pas une matrice de recette de tous les devices |
| dépôt extrait `this-harness/{README.md,MOVE.md}` | intention d'extraction ; consommation réelle à vérifier dans les manifests, pas dans le seul README |

Aucun lien officiel n'a été recherché par ce sous-audit : l'inventaire des documentations fabricants est un autre livrable du coordinateur. Ne pas reprendre les affirmations OS temporelles de ces vieux tableaux sans cette vérification.

## 7. Tests et CI existants : ce qu'ils prouvent, ce qu'ils ne prouvent pas

### Garde-fous à conserver

`this-device-tauri/tests/` : `swift_parity.rs` (méthodes/ancres/familles), `args_parity.rs` (arguments Swift ↔ contrats), `surface_parity.rs` (carte device ↔ contrat ↔ dispatch Mac), `system_state_parity.rs`, `linux_surface.rs`. `origin/main` ajoute `microphone_stream.rs` et les probes PCM.

- `swift_parity` exige la présence de sélecteurs, **pas l'existence d'une implémentation non-stub** ; `imageGenerate` en est la contre-preuve concrète.
- Les tests de parité sortent par retour anticipé quand leurs sources Swift ne sont pas lisibles (`swift_parity.rs:49+`, `surface_parity.rs:185+`) ; il faut que l'artefact de CI atteste qu'elles étaient présentes et le contrôle exécuté.
- `src/banc.rs` est sous feature `banc`. Le plan couvre le contrat ; le balayage évite exprès demandes système, interactions et écritures. Un balayage sans défaut ne prouve donc pas qu'une photo, une écriture calendrier, du NFC ou une Live Activity ont réussi.
- `listCommands` lit les classes d'ancrage : utile pour détecter les familles réellement liées, mais **ce n'est pas la liste des opérations réussies**. Les commentaires de `ThisDevicePlugin.swift:26–44` conservent le défaut historique de dead-strip observé le 13/11.

### Couverture de CI relue (pas des runs consultés)

- This `.github/workflows/ci.yml:568+` : cœur multi-OS. `:97–106` : PR ordinaire = Ubuntu seulement et **pas de Swift** ; Swift revient sur main ou label `run-full-matrix` (hors cas durabilité).
- `:644–686` : job Mac `swift_ios`, `swiftc -typecheck` **seulement les fichiers sans `import Tauri`**, puis tests du plugin sur Mac. Les sélecteurs Tauri iOS et le lien final app/extension ne sont donc pas type-vérifiés par ce seul appel Swift.
- `:693–722` : job Linux plugin, dépendances GTK/WebKit et `cargo test --features banc` ; tests sans périphérique/bus réels.
- Atelier CI : wasm + coquille Linux/obrain + couverture. Aucun job de build/signature/installation iOS complet, aucun job Android, aucun banc matériel Watch/TV/Auto/Windows repéré.
- La CI du dépôt séparé this-harness compile/teste native et wasm, mais cela ne valide ni le plugin ni l'Atelier qui consomme le monorepo.

## 8. Découpage proposé avant les dizaines de milliers de lignes

**Proposition d'architecture, pas décision ni implémentation.** Ne pas estimer le manque en lignes ; estimer des opérations et les obligations de preuve par profil.

### A. Réparer d'abord la vérité opérationnelle du graphe

1. Garder `Platform` (OS), `FormFactor` et une **surface d'exécution/extension** distincts ; séparer Android Auto projeté d'AAOS embarqué, phone de TV/Wear, Linux desktop de headless/kiosque/embedded. Ne pas ajouter tous ces noms à une seule enum fourre-tout.
2. Modéliser l'opération avec ses **conditions** : API/OS min, backend, profil de build, entitlement/permission, matériel, droit applicatif, durée/énergie/arrière-plan, sensibilité, annulation, schéma/limites, version de protocole et preuves datées.
3. États distincts : spécifié, déclaré, stub, code présent, compilé pour la cible, lié dans l'app, signé/configuré, exécuté en simulateur, exécuté sur appareil, disponible à l'appel. `Live` booléen ne suffit plus.
4. Générer carte/documentation/squelettes de tests depuis les opérations existantes ou leur catalogue enrichi, **sans créer une seconde liste à la main**. Tester toutes les commandes annoncées, pas seulement celles préfixées `device.`.
5. Lier opérations et tâches aux symboles/fichiers existants et à leur commit ; importer d'abord le JSON de cet audit en tant que **preuve statique**, jamais comme attestation de runtime.

### B. Ne pas porter toute la pile Tauri vers chaque device

- Garder `this-harness` et `this-agent` purs ; les ports existants couvrent décision/routage/outils/preuve.
- Garder le contrat de capacités/consentement indépendant de Tauri. Extraire les backends Linux/Windows/headless derrière un port d'appareil indépendant du `AppHandle`, avec un adaptateur Tauri mince. Cela rend un serveur ou SBC exploitable sans GTK/WebKit.
- Ajouter un backend Android Kotlin/JNI/tauri-plugin de manière verticale par familles : contrat+schéma → permission → appel natif → erreurs → tests → manifeste/version → carte, jamais « catalogue complet » puis implémentations au hasard.
- Chaque app/extension Watch/Widget/TV et chaque scène/service CarPlay/Auto a un **cycle de vie/profil de sécurité distinct** (CarPlay est une scène iOS, pas un binaire autonome) avec état borné et protocole vers l'hôte. Le graphe/harnais principal pilote une projection ; il ne charge pas du code arbitraire dans l'extension.
- Prévoir le matériel embarqué comme sous-ensemble de capacités + transport authentifié/consenti. MCU = agent périphérique, pas promesse d'embarquer le harnais std complet.

### C. Préparer l'agent code lié au graphe

- Réutiliser l'indexeur et les langages déjà disponibles. Le coordinateur a vérifié Swift/Kotlin dans Obrain-indexer ; le défaut consommateur `atelier/src-tauri/src/code_sources.rs:111–117` est une **liste blanche d'enrichissement texte** qui exclut Swift/Kotlin/XML/plist, pas l'impossibilité générale de lire un fichier indexé.
- Avant délégation : fichier/symbole/entité graphe, `revision`+hash/etag, source documentaire datée, port/capacité et dépendances, propriétaire d'écriture, commande exacte de vérification, preuve attendue. Un sous-agent ne marque pas « implémenté » parce qu'il a ajouté un stub.
- Trois tranches initiales indépendantes possibles : (1) vérité de catalogue/états+tests, (2) pipeline widget App Group+état graph, (3) backend Android d'une famille minimale. Les changements communs de contrats et l'extension des schémas restent **un seul écrivain**, puis vagues par `affected_files` disjoints.
- Une tâche plateforme se ferme seulement avec la chaîne contrat → implémentation → build ciblé → packaging/manifeste → recette. L'absence de machine/entitlement est un état de qualification manquante, pas un succès de compilation générique.

### D. Lots manquants concrets, sans doublonner les chantiers actifs

1. Corriger la carte et les stubs Live (`image_generation`, `file.pick`, message Linux) ; introduire une parité de **sémantique de support**.
2. Normaliser schémas ActivityKit, qualifier voie plugin vs voie propre Atelier ; producteur/widget App Group + rechargement + tests d'archive.
3. Inventaire de build/runtime des nouveaux profils ; Android natif et ses cibles dérivées ; Windows device/Job Objects ; Linux capture/notifications/clipboard/GATT ; chacun en incréments verticaux.
4. Renforcer le moteur d'agent code et ses preuves OS : delta cryptographique/etags, limites de confinement explicitement déclarées, annulation et descendants, attributs de provenance, capture/sandbox des sorties. **Le lot de questions shell HEAD est déjà en cours : ne pas le recréer.**
5. CI iOS selectors+SPM+lien app+extension et build Android ; matrice de recettes par famille matérielle, avec données de test dédiées et consentement explicite. Pas d'accès automatique aux contacts/photos/santé d'une personne pour fabriquer un voyant vert.

## 9. Reproduction et artefacts

- [`scan_operations.py`](scan_operations.py) : extracteur lecture seule utilisant `git show` sur les **SHA immuables** `08b78a374dae9c9d594b411e8942d23bd2a20c9e` et `be8e3d9c0b5c7768d5271f0b67bdfeadaf4591e9` ; aucune opération réseau, aucun checkout. Invocation : `python3.13 docs/native-atlas/scan_operations.py --repo /chemin/vers/this --output /private/tmp/native-atlas-code-reproduit.json`. Les stubs sont reconnus par vérification étroite de leur corps source, jamais par un alias `HEAD`/`origin/main` mouvant. Le JSON initial conserve les étiquettes de snapshot de l'audit et leurs SHA exacts ; une reproduction utilise le SHA comme `ref` et ajoute `snapshot_label`.
- [`operations.json`](operations.json) : schéma `native-atlas-code-audit/v1`, snapshots, compteurs, 85 opérations principales, références de source et stubs distingués.
- Assertions statiques de l'extracteur : association capability totale ; chaque nom du contrat déclaré côté iOS ; extraction littérale des arguments requis. Ces assertions ne sont pas des tests matériels.
- **Limite méthodologique** : extraction par expressions régulières et heuristiques ciblées, pas analyse sémantique de toutes les familles. « Logique native présente, non qualifiée » signifie présence de sélecteur/dispatch recoupée par la lecture des sources, pas preuve automatique que tous les chemins exécutent une fonctionnalité réelle. Une évolution de syntaxe peut rendre l'extraction incomplète ; les compteurs ne remplacent ni revue de code ni recette.
- Lint réellement exécuté : `/Users/triviere/.rustup/toolchains/1.95.0-aarch64-apple-darwin/bin/rustc -O scripts/lint-harness-portability.rs -o /private/tmp/native-atlas-lint && /private/tmp/native-atlas-lint crates/this-harness/src` → **rc=0**. Le `rustc` du PATH n'avait pas de toolchain configurée ; aucun changement de configuration n'a été fait.

**Conclusion** : il y a déjà un noyau portable, des contrats et plusieurs milliers de lignes natives utiles. Le manque n'est pas « tout refaire en natif » : c'est rendre chaque opération vraie et qualifiée pour un profil précis, compléter les backends et projections absents, puis donner aux agents de code cette carte vérifiable plutôt qu'une enum de plateformes et un compteur de méthodes.
