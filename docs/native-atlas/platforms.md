# Atlas documentaire natif — Android, Windows, Linux, web, edge et écosystèmes tiers

**Référence :** plan PO `4f42913a-d1ee-4fcc-a7d2-fd9f2733faf2`, tâche A2 `3f67256e-703e-4dd5-8ae1-7e76ae894360`. **Relevé documentaire : 03/12/2026.** Ce livrable est une contribution documentaire ; il ne certifie **aucune implémentation du dépôt**. Les chemins et noms de modules proposés ci-dessous sont une **architecture candidate**, à raccorder à l'audit réel du coordinateur, pas des fichiers prétendument existants. Aucun produit ni `.git` modifié.

## 1. Modèle de couverture : ne pas confondre connexion, exécution et surface

**Proposition d'architecture**, déduite des contrats de plateformes : classer séparément quatre rôles. Un même appareil peut porter plusieurs rôles, mais une compilation Rust réussie ne valide ni le cycle de vie, ni la distribution, ni les permissions.

| Rôle | Responsabilité | Exemples |
|---|---|---|
| **Host** | Boucle du harnais, sessions, journal durable, réseau, stockage, budget et outils explicitement autorisés | Desktop ; serveur ; Linux edge suffisamment doté ; application mobile pendant les périodes d'exécution réellement accordées |
| **Companion** | Appairage, authentification, synchronisation bornée, demandes d'actions vers un host ; cache local | Montre ; TV ; téléphone qui pilote un host distant ; casque ou lunettes |
| **Surface** | Projection d'un état réduit et actions prédéfinies ; aucun agent général ni shell autonome | Widget ; Tile ; complication ; notification ; écran automobile |
| **Gateway / endpoint** | Adaptation d'un protocole et télémétrie ; validation des messages et capacités très limitées | MCU ; équipement BLE/USB ; passerelle Matter ; ROS 2 / OPC UA |

Le support officiel général de **Tauri 2** vise Linux, macOS, Windows, Android et iOS. Il n'est pas une promesse de support de Wear OS, AAOS, TV, XR, MCU, BSD ou de toutes les extensions d'un OS. Les intégrations mobiles peuvent utiliser Kotlin/Java et Swift via les plugins. [Tauri — plateformes](https://v2.tauri.app/), [plugins mobiles](https://v2.tauri.app/develop/plugins/develop-mobile/).

**Conséquence proposée :** garder le noyau Rust et les contrats de capacité partagés ; conserver Tauri/Leptos pour les vues déjà adaptées ; coder les services, extensions, widgets et surfaces contraints dans le framework natif requis. Ne pas réécrire toute l'interface en natif sans besoin mesuré. Les WebViews sont différentes : WebView2 sous Windows, Android System WebView, WebKit/WKWebView sur Apple, WebKitGTK sous Linux ; tester les moteurs réellement livrés. [Tauri — moteurs](https://v2.tauri.app/reference/webview-versions/).

## 2. Android : familles, surfaces et code cible

| Famille / surface | Contrat officiel important | Rôle et code cible proposés | Preuve à exiger |
|---|---|---|---|
| Téléphone / tablette | Application Android ; fenêtre et ressources ne signifient pas processus toujours vivant | Host mobile borné ou companion ; `android-core` Kotlin + bibliothèque Rust/JNI + coque Tauri si appropriée | APK/AAB signé, tests UI et permissions, restauration après mort du processus, réseau coupé, compte verrouillé |
| Pliable, tablette, écran externe, desktop windowing | Redimensionnement et entrées précises : fenêtres multiples, clavier, souris/trackpad, import/export système ; changement de configuration n'est pas changement d'identité | Même application adaptative ; état de session hors vue ; adaptateurs taille/posture/entrée plutôt qu'un fork par appareil | Redimensionner, plier/déplier, rotation, multi-fenêtre, clavier, stylet ; conserver brouillons et opérations |
| ChromeOS | Les applications Android tournent dans des fenêtres libres ; adaptation navigation et input nécessaire | Cible Android adaptative **distincte** de la PWA ChromeOS et d'un host Linux ; ne pas supposer l'accès à l'hôte ChromeOS | Chromebook réel + émulateur ; suspension, fenêtres, fichiers fournis par picker, absence de capteur |
| AppWidget classique / Glance | Widget = vue hébergée par une autre application ; Glance utilise le runtime Compose, mais ne se mélange pas directement aux composants Compose UI ordinaires | Surface Kotlin dédiée `widget-provider`, état condensé en cache, actions typées vers l'app | Launcher réel, tailles, widget retiré/réajouté, update sans app ouverte, état obsolète visible |
| Tâche différable / synchronisation | Choisir l'API selon le travail ; WorkManager ne contourne pas les restrictions de service au premier plan | Adaptateur `BackgroundScheduler`, journal d'outbox durable, reprise/idempotence ; ne pas promettre un socket/agent permanent | Doze, économie batterie, restrictions utilisateur/OEM, quota, reboot, annulation et retry |
| Foreground service | Service visible ; types appropriés, permissions et restrictions d'amorçage ; micro/caméra ne peuvent pas être ouverts librement depuis l'arrière-plan | Service Kotlin correspondant à un **usage autorisé réel**, lié à une session ; arrêt explicite et notification | App en arrière-plan, retrait permission, démarrage refusé, arrêt par l'utilisateur, absence de boucle de relance |
| Notifications | Permission runtime pour les notifications non exemptées ; la notification de service reste un contrat à traiter | `NotificationAdapter` avec canaux, activation/deep link, message minimal, pas de secrets sur écran verrouillé | Refus/accord/retrait ; notification cliquée après process death ; action rejouée ou expirée |
| BLE / périphérique compagnon | Scan, annonce et connexion ont des autorisations distinctes ; vérifier la disponibilité ; CDM fournit une UI d'appairage | `BluetoothAdapter` / `PairingAdapter` Kotlin ; identité applicative indépendante du nom radio | Refus, révocation, appareil imposteur, déconnexion/reconnexion, scan borné |
| USB host | Support matériel non garanti ; énumération puis permission avant communication ; permission peut être liée au branchement | `UsbAdapter`, filtre et interfaces autorisées, timeouts I/O, hot-unplug | Appareil réel ; retrait pendant opération ; mauvais VID/PID/interface ; aucune ouverture générique de tous les périphériques |
| Keystore | Clés non exportables et restrictions d'usage possibles ; matériel sécurisé dépend de l'appareil et de l'algorithme | `KeyHandle` opaque ; pas de secret dans messages interagents, logs ou graphe ; enveloppe de stockage chiffrée | Reboot/verrouillage ; changement biométrique ; absence StrongBox ; clés invalidées ; désinstallation |

Sources primaires : [qualité desktop Android](https://developer.android.com/develop/adaptive-apps/quality-guidelines/adaptive-app-quality/experiences/desktop), [ChromeOS adaptatif](https://developer.android.com/develop/adaptive-apps/guides/chromeos/build-adaptive-apps-for-chromeos), [AppWidgets](https://developer.android.com/develop/ui/views/appwidgets/overview), [Glance](https://developer.android.com/develop/ui/compose/glance), [limites Glance/RemoteViews](https://developer.android.com/develop/ui/compose/glance/build-ui), [travail en arrière-plan](https://developer.android.com/develop/background-work/background-tasks), [restrictions système](https://developer.android.com/develop/background-work/background-tasks/bg-work-restrictions), [types FGS](https://developer.android.com/develop/background-work/services/fgs/service-types), [permission notifications](https://developer.android.com/develop/ui/compose/notifications/notification-permission), [permissions Bluetooth](https://developer.android.com/develop/connectivity/bluetooth/bt-permissions), [USB host](https://developer.android.com/develop/connectivity/usb/host), [Keystore](https://developer.android.com/privacy-and-security/keystore), [NDK et JNI](https://developer.android.com/ndk/guides).

La compilation native Android suppose ABI, packaging Gradle et intégration JNI ; le NDK n'accorde pas les permissions Android. **Inférence pour le harnais :** valider séparément `core` Rust, bibliothèques liées, thread/UI dispatcher, fermeture/reprise et transport réseau. Un binaire desktop compilé ARM n'est pas une application Android complète.

### 2.1 Wear OS : application ≠ Tile ≠ complication

| Surface | Règle documentaire | Implémentation candidate |
|---|---|---|
| App Wear OS | Peut être autonome, non autonome ou hybride ; l'expérience doit être pensée batterie et hors ligne | Module Kotlin/Compose for Wear OS séparé ; companion/hybride par défaut, pas un host général permanent |
| Tile | Rendu distant déclaratif par ProtoLayout/Tiles, pas Compose UI ; éviter réseau fréquent ou tâches longues dans le TileService | `TileService` lisant un snapshot local ; actualisation via ordonnanceur ; une action ouvre l'app ou envoie une commande bornée |
| Complication | Le fournisseur livre des données typées ; le cadran décide de l'affichage | `ComplicationDataSourceService` ; texte/progression/sensibilité/période de validité ; ne pas développer un cadran juste pour publier une complication |
| Health Services | APIs dédiées : passif, mesure courte, exercice ; MeasureClient n'est pas prévu pour capture en fond | Adaptateur opt-in séparé ; minimisation/rétention des données de santé ; aucune inférence médicale automatisée |
| Data Layer | Canal montre ↔ téléphone Android apparié via Google Play services ; package et signature identiques ; trajet peut passer par les serveurs Google | Transport dédié appairé, pas substitut du maillage universel ; séparer sync cloud et commande strictement montre/téléphone ; pas de socket BLE improvisée |

Sources : [architecture Wear OS et test matériel](https://developer.android.com/training/wearables/get-started/creating), [Tiles](https://developer.android.com/training/wearables/tiles), [complications](https://developer.android.com/training/wearables/complications), [Health Services](https://developer.android.com/health-and-fitness/health-services), [Data Layer et sécurité](https://developer.android.com/training/wearables/data/overview).

**Tests nécessaires proposés :** petite/grande montre ronde, ambient, perte du téléphone, LTE/Wi-Fi/Bluetooth, économie batterie, retrait des autorisations capteur, permissions distinctes, cache obsolète et redémarrage. Le simulateur n'atteste pas l'autonomie ni les capteurs physiques.

### 2.2 Automobile : admissibilité avant code

Android Auto est **projeté depuis le téléphone** ; AAOS est une application **installée sur le système embarqué de la voiture**. Les catégories et voies de publication sont limitées et différentes. La table officielle relue le 03/12/2026 liste :

| Usage | Catégories / plateformes relues |
|---|---|
| Conduite ou stationnement | Audio, navigation, POI, IoT, météo : Android Auto et AAOS |
| Communication | Notifications de messagerie : Android Auto ; messagerie et appels par templates : Android Auto, voies d'essai limitées/labs |
| Stationnement | Jeux : Android Auto et AAOS ; vidéo : AAOS, avec transition audio limitée si admissible ; navigateur : AAOS, labs/voie interne |

Ne pas transformer un chat agent polyvalent en catégorie autorisée par déclaration cosmétique. **Choix proposé :** surface de statut/audio/commande simple uniquement lorsqu'un cas d'usage correspond honnêtement à une catégorie ; aucune exécution shell ni commande véhicule critique exposée. Revalider la catégorie, le territoire et la voie de distribution au moment du lot. [Table officielle catégories et disponibilité](https://developer.android.com/training/cars), [publication](https://developer.android.com/training/cars/distribute).

**Code candidat :** `CarAppService`/Session et templates Car App Library pour catégories correspondantes ; intégration media/session pour audio ; module/manifest AAOS propre ; Android Auto branché sur les services de l'app téléphone. **CI/matériel :** Desktop Head Unit pour Auto, émulateur AAOS, matériels puis transitions driving/parked, session sans Activity et connexion absente ; qualification Google Play indépendante du test technique. [Tests officiels automobile](https://developer.android.com/training/cars/testing).

### 2.3 Android TV / Google TV et Android XR

- **Android TV / Google TV :** architecture Android, mais interface à distance, focus et accessibilité TV, contraintes mémoire et distribution TV propres. Proposer un companion/dash de suivi et médias, pas l'interface mobile simplement agrandie ; module TV Kotlin/Compose TV et manifeste/launcher propres. Tests télécommande/D-pad, retour, focus, absence tactile, reprise, faible mémoire et réseau. [Android TV](https://developer.android.com/training/tv).
- **Android XR :** distinguer application Android 2D compatible, expérience spatialisée casque/lunettes XR reliées, et expérience augmentée sur lunettes audio/affichage. SDK et permissions de perception spécifiques ; aucune assimilation à Tauri officiellement supporté. [Android XR](https://developer.android.com/develop/xr).
- **OpenXR :** API d'application vers un runtime XR (poses, entrées, rendu et cycle XR), **pas un OS ni un protocole de maillage d'agents**. Un adaptateur OpenXR doit détecter runtime/extensions et exposer seulement les données consenties ; les facultés vendor restent à qualifier. [Khronos OpenXR](https://www.khronos.org/openxr/).

## 3. Windows : desktop, serveur et service ne sont pas un seul hôte

| Cible / intégration | Documentation et distinction | Architecture candidate |
|---|---|---|
| Desktop Windows x64/ARM64 | WinUI 3 est le framework UI natif du Windows App SDK ; on peut adopter des APIs Windows App SDK sans remplacer tout le shell existant | Garder coque Tauri/WebView2 si elle répond au besoin ; `windows-platform` Rust pour les APIs et petit composant C++/C# si une API l'exige ; WinUI seulement pour surfaces qui le justifient |
| Packaging | Packagé MSIX, identité avec fichiers externes et non packagé sont trois modèles ; identité requise pour certaines intégrations | Décider **par produit** avant de créer associations/share/startup/push ; manifests et installateur testés ; ne pas dire « MSIX = sandbox AppContainer » |
| WebView2 | Runtime et canal de mise à jour à distribuer/qualifier | Ne pas mettre les secrets dans la page ; allowlist des navigations et commandes IPC ; runtime de test identifié |
| Notifications | Locales Windows App SDK possibles avec/sans package ; push en fond/COM a des conditions d'identité supplémentaires ; apps élevées non supportées pour notifications d'app | Agent utilisateur non élevé pour notifications, activation vérifiée et actions idempotentes ; service système séparé |
| WAM | Broker d'authentification Windows pour comptes Microsoft/Entra via MSAL ; pas un coffre universel pour tous fournisseurs | Adaptateur optionnel d'identité ; navigateur système/OAuth pour autres fournisseurs ; ne pas forcer une dépendance WAM dans le noyau |
| Secrets | DPAPI protège généralement pour le même compte et la même machine ; option machine a une portée différente | Handles/références de secret ; séparation comptes utilisateur/service ; pas de copie aveugle d'un blob DPAPI entre machines |
| Service / Windows Server | Un service n'est pas l'interface interactive de la session utilisateur ; éviter les services interactifs | Host Rust headless sous compte de moindre privilège ; IPC authentifié vers agent de session ; aucun WebView ni consentement simulé en session 0 |
| IPC | Named pipes font l'objet de contrôles de sécurité et peuvent être joignables au-delà du poste selon configuration | DACL restrictive, vérification identité client, local-only explicite ; ne pas ouvrir un simple pipe global anonyme d'autorisation |
| Capture / automatisation UI | Picker système pour Windows.Graphics.Capture ; UI Automation est une API d'accessibilité/test, pas droit universel | Capacité distincte capture/inspection/action ; respect session et utilisateur ; pas de contournement UAC/desktop sécurisé |

Sources : [frameworks Windows](https://learn.microsoft.com/en-au/windows/apps/get-started/windows-developer-faq), [packaging et identité](https://learn.microsoft.com/en-us/windows/apps/get-started/intro-pack-dep-proc), [déploiement Windows App SDK](https://learn.microsoft.com/en-us/windows/apps/windows-app-sdk/deployment-architecture), [WebView2](https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/webview2), [notifications](https://learn.microsoft.com/en-us/windows/apps/develop/notifications/), [limite élévation](https://learn.microsoft.com/en-us/windows/apps/windows-app-sdk/notifications/app-notifications/app-notifications-quickstart), [WAM](https://learn.microsoft.com/en-us/windows/apps/develop/security/web-account-manager), [DPAPI](https://learn.microsoft.com/en-us/windows/win32/SecCrypto/example-c-program-using-cryptprotectdata), [services interactifs](https://learn.microsoft.com/en-us/windows/win32/services/interactive-services), [named pipes](https://learn.microsoft.com/en-us/windows/win32/ipc/named-pipes), [capture](https://learn.microsoft.com/en-us/windows/apps/develop/media-authoring-processing/screen-capture), [UI Automation](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-uiautomationoverview).

**Qualification proposée :** matrice Windows x64/ARM64, utilisateur normal/service, packagé/non packagé choisi, démarrage sans session interactive, veille/reprise, compte déconnecté, offline, migration de stockage et mise à jour signée. Windows Server Core/headless doit qualifier le binaire sans dépendance graphique, pas hériter du statut desktop. Le support MSIX des services varie par version serveur ; les services par utilisateur ne sont pas pris en charge par MSIX selon le guide de préparation. [MSIX plateformes](https://learn.microsoft.com/windows/msix/supported-platforms), [préparer MSIX](https://learn.microsoft.com/windows/msix/desktop/desktop-to-uwp-prepare).

## 4. Linux : une famille de services et de sessions, pas un « driver Linux »

| Profil | APIs / différences à cartographier | Code et preuves proposés |
|---|---|---|
| Desktop Wayland | Le compositor arbitre la session ; ScreenCast/RemoteDesktop exposent leurs propres sessions, dialogue et périphériques accordés | `linux-desktop` : D-Bus + portails ; capture PipeWire et input via l'API accordée ; vérifier versions/interfaces/backend à runtime |
| Desktop X11 / XWayland | API graphique distincte ; une vue XWayland ne garantit pas accès global aux fenêtres Wayland | Backend explicitement séparé ; mêmes politiques applicatives même si le serveur X autorise techniquement davantage ; ne pas dégrader vers X11 pour contourner un refus |
| GNOME/KDE/autres | Portail disponible ≠ tous backends implémentent toutes les interfaces | Probe de capacité ; statut unsupported/unavailable/prompt/denied ; tests GNOME et KDE au minimum, compositeur additionnel selon parc |
| Média / caméra | PipeWire et son gestionnaire de session peuvent exposer seulement les objets accordés par portail et révoquer les accès | Gestion des file descriptors/session, retrait autorisation, périphérique retiré ; aucun accès direct forcé au daemon |
| BLE | BlueZ expose Adapter, Device, Agent, GATT et autres APIs D-Bus | `linux-bluetooth` ciblé ; policy/pairing agent séparés ; matériel et daemon détectés |
| Réseau | NetworkManager expose état/profils/API D-Bus mais n'est pas garanti sur chaque distribution/serveur | Backend optionnel ; lecture état séparée de modification connexion ; ne pas rendre NetworkManager obligatoire au noyau |
| Secrets desktop | Secret Service est une API D-Bus avec collections/verrouillage/prompts ; dépend d'un service présent dans la session | Adaptateur de coffre desktop ; absence/verrouillage explicites ; ne pas prétendre avoir un keyring déverrouillé sur un serveur |
| Host headless / server | Pas d'écran, portail, session user, batterie ou Bluetooth supposés ; systemd supervise les services quand utilisé | Binaire Rust sans GTK/WebKit ; adaptateur lifecycle/service, readiness, shutdown, outbox, diagnostics ; paquet `.deb`/`.rpm` ou tarball selon politique |
| Conteneur / cluster | Un conteneur ne donne pas les capacités du host ; rootless/user namespaces ne remplacent pas la politique de l'application | Profil réseau/stockage seul par défaut ; pas de `/dev`, socket Docker, bus système ni répertoire personnel monté globalement ; ressources bornées |
| Linux edge / appliance | glibc/musl, arch, pilotes et image OS influencent la viabilité | D'abord host headless ; interface locale optionnelle ; test cible réel et image complète, pas seulement cargo cross-check |

Sources : [Wayland](https://wayland.freedesktop.org/docs/html/), [D-Bus](https://wiki.freedesktop.org/Software/dbus/), [XDG Desktop Portal](https://flatpak.github.io/xdg-desktop-portal/docs/), [ScreenCast](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.ScreenCast.html), [RemoteDesktop](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.RemoteDesktop.html), [PipeWire contrôle par portail](https://docs.pipewire.org/page_portal.html), [BlueZ](https://bluez.readthedocs.io/en/latest/), [NetworkManager](https://networkmanager.dev/docs/api/latest/), [Secret Service](https://specifications.freedesktop.org/secret-service/latest/), [systemd service](https://www.freedesktop.org/software/systemd/man/latest/systemd.service.html), [durcissement/exécution systemd](https://www.freedesktop.org/software/systemd/man/latest/systemd.exec.html), [Docker rootless](https://docs.docker.com/engine/security/rootless/).

**Packaging desktop :** Tauri documente Debian, RPM, AppImage, Flathub et Snapcraft ; cela ne prouve pas une compatibilité identique avec chaque sandbox et daemon. Construire sur la base ABI choisie, tester dépendances système/WebKitGTK, portails et signature/update. [Distribution Tauri](https://v2.tauri.app/distribute/), [prérequis Linux](https://v2.tauri.app/start/prerequisites/).

**BSD / autres Unix :** qualifier le host Rust headless d'abord. La table Rust distingue cibles avec tests, cibles construites et cibles sans builds officiels ; FreeBSD/NetBSD/OpenBSD ne sont pas un même niveau de garantie. Pas de « port Linux » par remplacement de chaîne : système de services, APIs réseau, Bluetooth, coffre, libc et disponibilité de chaque dépendance à vérifier. Ne pas annoncer Tauri officiellement équivalent au groupe de cinq plateformes sur la seule présence de `cfg` BSD. [Table officielle Rust](https://doc.rust-lang.org/rustc/platform-support.html).

## 5. Web/PWA et extensions de navigateur

- **PWA** : excellente surface ou companion multi-device : installation, cache, outbox locale, manifest, notifications et offline selon navigateur. Elle reste dans le modèle de sécurité et de cycle du navigateur. Les service workers sont réveillés pour événements et peuvent être terminés ; **pas un daemon agent garanti**. [PWA](https://developer.mozilla.org/en-US/docs/Web/Progressive_web_apps), [Service Worker](https://developer.mozilla.org/en-US/docs/Web/API/Service_Worker_API), [spécification W3C / lifetime](https://www.w3.org/TR/service-workers/).
- **Hardware web** : Web Bluetooth et WebUSB sont à disponibilité limitée ; secure context, picker/interaction humaine et matrice navigateur nécessaires. Web Serial est un autre transport, non un accès automatique à tous devices. Garder un adaptateur native gateway quand le navigateur ne dispose pas de l'API, sans pousser l'utilisateur à activer des flags expérimentaux comme mode de production. [Web Bluetooth](https://developer.mozilla.org/en-US/docs/Web/API/Web_Bluetooth_API), [WebUSB](https://developer.mozilla.org/en-US/docs/Web/API/WebUSB_API), [Web Serial Chrome](https://developer.chrome.com/docs/capabilities/serial), [sécurité WebUSB](https://developer.chrome.com/docs/capabilities/usb).
- **Extension navigateur / WebExtensions** : surface distincte de la PWA : content scripts, side panel, permissions d'origines, service worker et stores. L'accès au host natif passe par un host Native Messaging enregistré, pas un shell exposé à chaque page. Valider origine/expéditeur et payload, allowlist stricte d'extensions, messages bornés, aucun code arbitraire ; persister l'état face à la terminaison MV3. [Chrome Extensions](https://developer.chrome.com/docs/extensions), [Native Messaging](https://developer.chrome.com/docs/extensions/develop/concepts/native-messaging), [cycle MV3](https://developer.chrome.com/docs/extensions/develop/concepts/service-workers/lifecycle), [Firefox/WebExtensions](https://extensionworkshop.com/documentation/develop/).

**Tests proposés :** Chromium/Firefox/WebKit selon plateforme, mise à jour worker, cache vieux schéma, tab fermée, mode offline, révocation permission et stockage évincé, deux onglets concurrents ; extension desktop et Android Firefox qualifiées séparément. Ne pas extrapoler une extension Chrome desktop à Chrome Android ou Safari mobile.

## 6. Embarqué : hosted Linux et firmware sont deux chantiers

| Classe | Ce qui est officiellement disponible | Architecture candidate / intégration |
|---|---|---|
| Linux embarqué / SBC / gateway | Yocto fournit l'écosystème de construction, BSP, SDK et image ; Buildroot produit toolchain/rootfs/kernel/bootloader | Host Rust `std` sans UI en premier ; recette Yocto ou paquet Cargo Buildroot ; configuration figée, stockage et OTA par image ; UI optionnelle si budget matériel |
| Bare metal Rust | `no_std` utilise `core`, pas le runtime `std`, threads/FS/réseau/processus desktop ne sont pas acquis | Endpoint minimal ; codec et contrats éventuellement partagés en crate `no_std` ; pas un port du graphe/LLM/agent général |
| Zephyr | Support Rust via module externe `zephyr-lang-rust`, configuration et cibles limitées | Module endpoint Zephyr ; HAL et tâches RTOS ; qualifier toolchain/board exacts avant engagement |
| ESP-IDF | Framework officiel Espressif propre à chaque SoC ; Rust esp-rs sépare aussi offres bare-metal/RTOS | Endpoint ESP-IDF ou `esp-hal` selon contraintes ; ne pas confondre ESP-IDF et toutes cibles `no_std` ; bridge ABI si nécessaire |
| FreeRTOS | RTOS pour microcontrôleurs/petits microprocesseurs et bibliothèques associées | Endpoint C/Rust FFI, mémoire bornée et supervision ; support board/toolchain à qualifier ; ne pas annoncer un support Rust universel fourni par FreeRTOS |

Sources : [Yocto documentation](https://docs.yoctoproject.org/), [Buildroot manuel](https://buildroot.org/downloads/manual/manual.html), [Embedded Rust no_std](https://docs.rust-embedded.org/book/intro/no-std.html), [Zephyr Rust](https://docs.zephyrproject.org/latest/develop/languages/rust/index.html), [sécurité Zephyr](https://docs.zephyrproject.org/latest/security/index.html), [ESP-IDF](https://docs.espressif.com/projects/esp-idf/en/stable/esp32/), [esp-rs](https://docs.espressif.com/projects/rust/), [FreeRTOS](https://docs.freertos.org/).

**Contrat firmware proposé :** télémétrie horodatée avec unités et qualité, identité provisionnée, compteur anti-rejeu, retransmission bornée, commandes allowlistées et bornées, limites physiques maintenues hors LLM, mode dégradé sûr, journal et mise à jour signée/récupérable. Mesurer boot/RAM/flash/énergie/latence/reconnexion/endurance. Un test QEMU ne remplace ni RF, ni consommation, ni coupure d'alimentation pendant OTA sur board.

### 6.1 IoT / robotique / industrie : protocoles, pas OS supplémentaires

| Protocole / écosystème | Documentation primaire | Frontière proposée |
|---|---|---|
| Matter / Thread | [CSA spécifications](https://csa-iot.org/developer-resource/specifications-download-request/), [SDK et guides Matter](https://project-chip.github.io/connectedhomeip-doc/) | Adaptateur gateway/controller et permissions par device/cluster ; commissioning, fabric, attestation et ACL ; ne pas réimplémenter la pile entière en Rust par principe ; certification distincte |
| MQTT | [Standard OASIS MQTT](https://docs.oasis-open.org/mqtt/mqtt/v5.0/mqtt-v5.0.html) | Transport pub/sub, pas autorisation ; TLS/identités/ACL topics, schéma, limites et déduplication ; ne pas assimiler QoS transport et unicité d'un effet physique |
| BLE / GATT | [Bluetooth SIG specs et assigned numbers](https://www.bluetooth.com/specifications/specs/) | Adaptateur par profil/service ; appairage ne signifie pas droit d'agir ; privacy et sécurité au niveau application |
| USB / série | [libusb upstream](https://libusb.sourceforge.io/api-1.0/), [USB Android](https://developer.android.com/develop/connectivity/usb/host) | Gateway sélectionnant appareil/interface et protocole métier ; politique et lifecycle de débranchement ; libusb n'est ni un driver universel ni une permission universelle |
| CAN / SocketCAN | [Documentation noyau Linux](https://www.kernel.org/doc/html/latest/networking/can.html) | Observation/test isolé seulement par défaut ; réseau dédié/simulateur ; aucun accès brut véhicule/automate depuis un agent ; contrôle réel hors périmètre générique |
| ROS 2 / DDS-Security | [SROS 2 officiel](https://github.com/ros2/sros2) | Bridge de télémétrie et commandes métier bornées ; domaine/enclaves/permissions, tests simulation ; contrôle temps réel et arrêts d'urgence hors harnais |
| OPC UA | [Référence OPC Foundation](https://reference.opcfoundation.org/) | Client/gateway typé ; certificats, confiance, rôles, lecture et écriture séparées ; aucune exposition ouverte du graphe industriel |

**Kiosque, borne, signage, edge industriel, robotique, NAS et homelab sont des profils de déploiement**, à croiser avec OS + protocole + responsabilité, pas une couche d'OS artificiels. Android dédié implique DPC/administration et lock-task ; Windows propose Assigned Access ; on ne prend pas ces droits avec un simple plugin de l'application. [Android dédié](https://developer.android.com/work/dpc/dedicated-devices), [lock-task](https://developer.android.com/work/dpc/dedicated-devices/lock-task-mode), [Windows kiosque](https://learn.microsoft.com/en-us/windows/configuration/assigned-access/configure-single-app-kiosk).

## 7. Écosystèmes tiers : cartographier sans promettre un port natif

| Écosystème | Classification raisonnable | Source / réserve |
|---|---|---|
| Fire TV Fire OS | Android dérivé ; companion TV par app Android/HTML5/React Native ; dépendances Google non présumées | [Amazon Fire TV](https://developer.amazon.com/docs/fire-tv/get-started-with-fire-tv) |
| Fire TV Vega OS | **Branche distincte**, Linux et outillage Vega/React Native ; pas un APK Fire OS interchangeable | [Vega](https://developer.amazon.com/apps-and-games/vega), [guide officiel Vega 2026](https://developer.amazon.com/apps-and-games/blogs/2026/07/guide-to-building-for-fire-tv-on-vega-os) |
| Samsung TV / Tizen TV | Surface web `.wgt`, APIs Tizen/Samsung, signature et qualification modèles ; **pas paquet natif `.tpk`** | [Quick start](https://developer.samsung.com/smarttv/develop/getting-started/quick-start-guide.html), [FAQ native vs web](https://developer.samsung.com/smarttv/develop/faq/application-testing.html) |
| LG webOS TV | Surface web packagée ou hébergée, services JS / bus selon APIs autorisées ; ne pas confondre avec webOS Open Source Edition | [Architecture TV](https://webostv.developer.lge.com/discover), [types d'app](https://webostv.developer.lge.com/develop/getting-started/web-app-types) |
| HarmonyOS Huawei | SDK produit distinct : ArkTS/ArkUI, capacités NDK C/C++ et Node-API documentées ; companion/surface à qualifier avant host Rust | [HarmonyOS développement](https://developer.huawei.com/consumer/en/harmonyos/develop/), [NDK](https://developer.huawei.com/consumer/en/doc/harmonyos-guides-V13/ndk-development-overview-V13/). Pages très dynamiques : lecture indexée seulement pour certaines ; version SDK et appareil à requalifier |
| OpenHarmony | Écosystème ouvert distinct du produit Huawei ; paradigmes ArkTS/JS pour applications et profils mini/small/standard pour devices | [Docs application OpenHarmony](https://gitee.com/openharmony/docs/blob/master/en/application-dev/quick-start/start-overview.md), [devices](https://gitee.com/openharmony/docs/blob/master/en/device-dev/quick-start/quickstart-overview.md). Extraits indexés relus, ouverture complète refusée par l'outil ; aucun port annoncé |
| Consoles Nintendo / PlayStation / Xbox | Tier exploratoire, accès programmes/SDK/distribution et matériel spécifiques ; ne pas inférer un support du harnais de cibles Rust communautaires ou d'un navigateur inclus | [Nintendo Developer Portal](https://developer.nintendo.com/), [PlayStation Partners](https://partners.playstation.net/). Nintendo public relu ; PlayStation portail sans contenu lisible ; documentation Xbox GDK non relue dans cette passe |

Priorité proposée : support cœur desktop/server/mobile, puis surfaces réellement demandées ; tiers commerciaux seulement lorsqu'un utilisateur et un mode de distribution licite existent. Ne pas installer/rooter/déverrouiller un appareil pour rendre une case artificiellement verte.

## 8. Découpage de code et graphe pour exécution multiagents

**Proposition — à adapter aux crates réelles, sans créer de surarchitecture :**

```text
contracts/                 # identités, événements, capability/permission/result, schémas transport
runtime-host/              # boucle et persistance réutilisées, aucun import UI/SDK constructeur
platform-adapters/
  android/                 # JNI + Kotlin lifecycle, permissions, background, key handles
  windows/                 # Rust Win32/WinRT + façades ponctuelles C++/C# si nécessaires
  linux/                   # D-Bus, portals, PipeWire, BlueZ, network, secret backend
surfaces/
  android-widget/          # Glance/AppWidget snapshots
  wear/                    # app, Tile et complications indépendamment testables
  cars/                    # Auto services et AAOS packaging/category policy
  tv/                      # D-pad/focus, session limitée
  browser-extension/       # permissions d'origines + Native Messaging
gateways/
  matter/ mqtt/ ble/ usb/ ros2/ opcua/  # adaptateurs opt-in, pas tous liés au core
firmware/                  # endpoints no_std/RTOS, mémoire bornée ; schéma commun seulement
qualification/             # manifests, packaging, intégration OS, hardware matrix, budgets
```

Le graphe devrait relier **DeviceClass → OSProfile → RuntimeRole → Surface → Capability → NativeAPI → Adapter/File/Symbol → Permission/Policy → Test/Artifact → PackagingChannel**. Il faut pouvoir représenter une API disponible techniquement mais non autorisée, une extension absente du build, un appareil sans le capteur, un binaire compilé sans test matériel et un refus humain.

Champs utiles par cellule : identifiant stable, rôle, profil matériel/OS, statut `documented | designed | implemented | compiled | simulator_verified | hardware_verified | release_qualified`, `unsupported | unavailable | unknown` séparés des permissions `not_requested | pending | granted | denied | restricted | revoked`, source officielle, date de lecture, hypothèse, code réel au SHA, owner/lease, preuve CI, artefact et date d'expiration. **Ces noms ne remplacent pas les états/capacités existants ; les raccorder au modèle du dépôt.**

### Lots déléguables proposés

1. **Contrats transverses** : inventaire des rôles et capabilities, schémas et propagation d'erreur ; tests de conformité communs. Verrou d'API avant dispersion des agents.
2. **Android core** : cycle et permissions, puis background/notifications et Keystore ; tests instrumentés. Séparer lecture de permission et demande interactive ; pas de timeout I/O appliqué aveuglément aux dialogues humains.
3. **Linux desktop** : portails/PipeWire ; **Linux headless** : service sans GTK/WebKit ; lots indépendants si contrats figés.
4. **Windows desktop/service** : validation ABI/deployment ; agent de session non élevé et host headless séparés ; tests IPC et identité.
5. **Surfaces** : AppWidget, Wear, TV, automobile = lots autonomes chacun avec contrat snapshot/action, pas de copie de la boucle d'agent.
6. **Edge Linux** : une board pilote et une image reproductible avant multiplication des architectures.
7. **IoT/firmware** : une gateway + un endpoint de télémétrie de référence, sécurité et HIL ; extension protocole par protocole selon besoin.
8. **Tiers/XR** : qualification préalable de produit, SDK/licence/runtime et permissions avant estimation de code.

**Barre de sortie de chaque lot :** plan/tasks liés au graphe, propriétaire unique des fichiers, contrat versionné, refus testés, tests positifs et négatifs, consommation/latence mesurées si critique, paquet installable et désinstallable, secrets exclus du contexte et des artefacts, documentation des capacités absentes, preuve au SHA. Ne pas chiffrer des « dizaines de milliers de lignes manquantes » à partir de la seule liste d'APIs ; estimer des tranches verticales après un prototype et les multiplier seulement après mesures.

## 9. Limites explicites de cette passe

- **Aucune preuve de code courant** dans ce fichier : à joindre à l'audit des dépôts par le coordinateur. Le corpus ne dit pas ce que nous avons déjà implémenté.
- Pages officiellement relues ou extraits officiels indexés, pas une archive intégrale des docs. Les sources web sont mouvantes ; pas de minima OS globalement affirmés. Figer versions SDK/ABI/permissions sur chaque lot.
- Toute la réglementation, les règles de stores et les certifications ne sont pas auditées ici. Automobile/industrie/santé/robotique exigent leur qualification métier ; le harnais ne devient pas composant de sécurité critique par ajout d'un adaptateur.
- Matrice device réelle, budgets RAM/flash/batterie, lifecycle OEM Android, distributions Linux et matériels industriels exacts : à acquérir. Aucune durée ni autonomie inventée.
- Quelques URLs initiales ont échoué, remplacées par pages valides ou extraits indexés explicitement nommés. `docs.ros.org` a refusé la lecture automatisée ; la source amont officielle `ros2/sros2` a été relue. PlayStation et Xbox restent à qualifier ; pas de revendication d'exhaustivité licence/SDK.
