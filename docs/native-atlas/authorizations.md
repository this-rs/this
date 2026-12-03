# Autorisations natives → framework This → exposition au harness

Références : plan `38fefb1c-335b-40dc-8a11-130e78b46378`, audit `f6e973a8-b64d-47be-867a-f7b48f0a4b66`. Relecture et sources : **03/12/2026**. Complément de l’atlas, périmètre **22 capacités et 85 méthodes** du contrat `be8e3d9c0b5c7768d5271f0b67bdfeadaf4591e9`.

## Registre et portée

- **RELU :** catalogue, déclarations, routage, wrappers et tests purs. Les états de plateforme de la matrice ci-dessous sont une **baseline statique datée**, conservée dans `operations.json`, pas une exécution de chaque API. Les changements de ce chantier sont distingués plus bas.
- **NON MESURÉ ici :** permissions sur appareil, archive signée, révocation OS réelle, Linux desktop/headless matériel, Android et Windows. Ne jamais traduire `code` en « qualifié sur appareil ».
- Le JSON [authorizations.json](authorizations.json) contient exactement les 22 capacités et 85 méthodes, leur scope concret, les preuves de baseline par plateforme, les trous connus et les sources. Les profils de plateformes et identités de fichiers y sont centralisés et référencés, pas recopiés 85 fois. `operations.json` garde la preuve historique ; aucune des deux tables n’accorde de droit.
- Les documentations des OS ne sont pas des backends : le plugin étudié a des chemins iOS/macOS/Linux, **pas de backend Android/Windows/Web**. Le support général de Tauri ne comble pas ce trou.

## Une capacité n’est pas un booléen de permission

Séparer **consentement du module**, **déclaration et signature du build**, **autorisation native**, **disponibilité**, **portée** et **preuve de l’observation**. `granted` pour un type HealthKit en écriture ne prouve rien en lecture ; radio éteinte n’est pas refus d’autorisation ; Limited n’est pas Denied ; un sélecteur ne confère pas l’accès à tout le disque.

Le contrat enrichi `this-platform::authorization` reste pur et lisible par Rust/WASM : modèle par capacité×plateforme, portée/spécificités natives, nature de l’observation, décision de demande par opération. Les modèles sérialisés réels sont `persistent`, `scoped`, `read_not_observable`, `per_use`, `selected_resource`, `availability_only`, `not_implemented`; les observations sont `system_status`, `not_observable`, `per_use`, `availability`, `passive_unknown`, `not_implemented`. Les mots descriptifs de la matrice ne prétendent pas être tous des variantes de ces enums. Les variantes Restricted, Unknown, NotObservable, Provisional, Ephemeral et WriteOnly ne deviennent pas un `is_authorized()` universel. Une valeur inconnue n’est jamais convertie en grant ou faux Prompt. La portée doit rester visible. `device_bridge::required_capabilities(&Request)` et `gate` vérifient toutes les capacités nécessaires : `speechStreamStart` exige **Speech + Microphone**, `speechTranscribeFile` exige seulement Speech ; `cameraRecordVideo` ajoute actuellement seulement un input vidéo sur iOS/macOS, donc **aucun audio promis et aucun droit Microphone requis**.

**Révocation :** relire à l’usage, invalider une observation au changement de contexte/session, conserver le motif et l’origine du refus. Un cache ou un objet du graphe retourné au modèle n’est ni un jeton ni une source de grants. Ne pas redemander en boucle, lancer une demande en diagnostic ou forcer Réglages/TCC/polkit/groupes système.

## Matrice des 22 capacités

| Capacité | Modèle | Portée native | Trous ou garde-fous concrets |
|---|---|---|---|
| `notifications` | runtime | Autorisation notifications, livraison et options interruptives distinctes | Provisional, ephemeral, alert/sound/badge settings ; options de demande non entièrement exposées |
| `camera` | runtime | Droit vidéo, matériel et contexte de capture distincts | Restricted ; vidéo actuelle sans audio ; aucun probe implicite |
| `microphone` | runtime | Droit capture audio distinct de serveur/source et session | Linux socket seulement ; interruption et sessions ; flux iOS stub |
| `location` | runtime_scoped | When-in-use, précision, service et contexte | iOS précision réduite/fullAccuracy non remontées ; demande temporaire précision absente |
| `location_always` | runtime_scoped | iOS extension arrière-plan ; macOS niveaux équivalents | Deux clés iOS désormais déclarées ; background modes/précision distincts ; Linux Always absent |
| `clipboard` | per_use | Accès à l'usage, formats et contexte UI | Aucun statut global portable ; protection à l'usage à qualifier |
| `share` | per_use | UI de partage de la ressource fournie | Annulation ; accès à la ressource ; pas grant durable |
| `live_activity` | setting_and_availability | Réglage ActivityKit et activité détenue | Target extension/bundle ; budgets ; pas moteur permanent |
| `contacts` | runtime_scoped | Store accessible ou sous-ensemble sélectionné ; lire et créer séparés | Limited/Restricted ; future écriture Android non couverte READ_CONTACTS seul |
| `photos_pick` | resource_selection | Assets explicitement choisis dans le picker | Durée/handles/copies ; pas droit de bibliothèque |
| `photos` | runtime_scoped | Niveau PhotoKit readWrite actuel et sous-ensemble | Limited/Restricted ; addOnly pas exposé par la demande actuelle |
| `files_pick` | resource_selection | Fichiers/dossiers choisis ou conteneur app | Modes lecture/écriture, bookmarks/URI, durée, symlinks et révocation |
| `bluetooth` | runtime_and_process_access | Droit processus distinct de radio et scope scan/connect/GATT | Demandes implicites possibles à l'usage ; pairing ; Linux probe bus non grant |
| `gyroscope` | process_access | Accès au capteur et lecture du processus | Linux status lit des axes ; erreurs masquées ; pas permission utilisateur globale |
| `motion_activity` | runtime | Motion & Fitness, pas gyro brut | Disponibilité podomètre ; Restricted ; backends hors iOS absents |
| `calendar` | runtime_scoped | Événements full ou write_only, pas Rappels | Read/list/update/delete refusés si write_only ; clés usage selon niveau/SDK |
| `health` | read_not_observable | HealthKit read-only par types quantities et workouts | Lecture non observable ; entitlement/signature ; fin dialogue et liste vide ambiguës |
| `face_id` | per_use | Politique LocalAuthentication et biometry, évaluation ponctuelle | Type biométrie, enrollment/lockout ; pas droit durable ni Face ID universel |
| `speech` | runtime_scoped | Speech, locale/moteur, fichier ou live ; micro distinct | Restricted ; live composite ; on-device/support ; pas écoute par défaut |
| `image_generation` | not_implemented | Pas de backend fonctionnel dans la baseline | Stub not_supported_yet ; ni modèle ni droit implicite |
| `nfc` | per_use | Support readingAvailable et session read/write | Entitlements/profil/format/tag writable ; pas grant global |
| `local_network` | operation_observation | Statut passif Unknown ; résultat propre à chaque opération, pas grant durable | Aucune API passive générale ; historique non courant ; BonjourServices/allowlist/entitlements |

### Déclarations, OS, SDK et distribution

- Le paquet iOS déclare **15.0** dans `ios/Package.swift`. C’est une borne de configuration relue, pas une preuve de compilation fraîche ni une disponibilité de toutes les familles. Le code courant garde EventKit iOS17, ActivityKit iOS16.1, Contacts Limited iOS18 ; le calendrier macOS comporte une branche macOS14, le picker Photos macOS13. Toujours distinguer cible de déploiement, API SDK, garde runtime, matériel et profil signé.
- Les clés d’usage ne remplacent ni les **entitlements**, ni les profils/provisioning, ni les modes background. HealthKit/NFC/ActivityKit et un build sandboxé exigent leurs configurations propres. La table actuelle `PermissionKeys` n’est pas un compilateur complet d’entitlements. Ce chantier ajoute la clé Calendar write-only en plus de full, et les deux clés when-in-use/always pour LocationAlways ; le générateur par famille exige encore les textes des clés déclarées, il n’est pas un optimiseur par opération.
- **A7 — prérequis macOS Location :** l’app hôte doit fournir `NSLocationUsageDescription` dans son Info.plist. Ne pas réutiliser aveuglément `ios_usage` : le framework n’a pas de compilateur complet des clés d’usage macOS dans ce chantier, et cette note n’en simule pas un par une table partielle. Sur macOS, When in Use et Always sont fonctionnellement équivalents ; la garde du flux accepte désormais les deux, sans promesse de relancement/arrière-plan universel. [Core Location — niveaux et clés par plateforme](https://developer.apple.com/documentation/corelocation/requesting-authorization-to-use-location-services).
- Location : `when_in_use/always` et précision `full/reduced` sont deux axes. La précision autorisée et la demande temporaire fullAccuracy restent des **gaps nommés**, pas une fonction promise par un Granted.
- Notifications : options de demande et paramètres effectifs alert/sound/badge/provisional ne sont pas tous sélectionnables/exposés. Provisional est non interruptif ; Ephemeral est limité dans le temps. Planification réussie ne prouve pas affichage.
- Ressources fichiers : documenter handle/bookmark/URI, lecture/écriture, durée, résolution, sandbox, révocation, symlinks et ownership. `files_pick` est une famille de consentement, pas une autorité sur tous les chemins.
- Manifest Android actuel **partiel** : CAMERA, RECORD_AUDIO, FINE_LOCATION, POST_NOTIFICATIONS, READ_CONTACTS. L’absence de clé pour une autre famille ne veut pas dire aucune permission nécessaire. Règles COARSE/FINE/background, BLE scan/connect/advertise et SDK, read/write Contacts/Calendar, Health Connect et FGS restent à modéliser par opération/profil. Les pickers SAF/Photo ne nécessitent pas d’ajouter des droits de stockage globaux.
- Windows : aucun backend ici ; les états futurs DeniedBySystem/DeniedByUser/NotDeclaredByApp et le profil packaged/unpackaged doivent rester distincts. Aucune permission universelle Win32 à inventer.

## Matrice des 85 méthodes

Colonnes plateformes = **iOS / macOS / Linux**, baseline `be8e3d9` : `code` = logique native trouvée mais non qualifiée ; `partiel` = handler spécial/subset ; `stub` = méthode routée avec refus inconditionnel ; `refus` = absence ou refus explicite. Android/Windows/Web = **aucun backend natif dans ce plugin**, pour les 85 lignes. Le JSON donne le motif exact et le chemin/ligne de la preuve ; il ne marque pas toutes les lignes « verified ».

**Porte :** tous les Call restent soumis au consentement du module dérivé de la méthode. Seul `Request::Status` méta a l’exception de lecture ; un Call nommé `captureStatus` ne doit pas créer un contournement. Une inspection passive ne doit pas lire un capteur pour prétendre observer un droit.

| Méthode | Capacité | Opération et scope exact | Baseline iOS / macOS / Linux |
|---|---|---|---|
| `status` | `argument` | inspection — État d'une capacité nommée ; seul Request::Status évite le consentement module | code / partiel / partiel |
| `gyroscopeSample` | `gyroscope` | read — Un échantillon x/y/z borné ; accès processus et matériel IIO/CoreMotion | code / refus / code |
| `bluetoothScan` | `bluetooth` | read — Découverte BLE bornée, filtre services | code / code / code |
| `bluetoothState` | `bluetooth` | inspection — État radio powered_on/off/unknown et disponibilité | code / code / code |
| `bluetoothConnect` | `bluetooth` | write — Connexion à un périphérique désigné | code / code / refus |
| `bluetoothDisconnect` | `bluetooth` | write — Fin d'une connexion détenue | code / code / refus |
| `bluetoothServices` | `bluetooth` | read — Services du périphérique connecté | code / code / refus |
| `bluetoothRead` | `bluetooth` | read — Valeur d'une caractéristique GATT ciblée | code / code / refus |
| `bluetoothWrite` | `bluetooth` | write — Écriture bornée sur une caractéristique ciblée | code / code / refus |
| `bluetoothSubscribe` | `bluetooth` | stream_start — Notifications d'une caractéristique de la connexion | code / code / refus |
| `bluetoothNotifications` | `bluetooth` | read — Événements de la souscription détenue | code / code / refus |
| `captureStatus` | `argument` | inspection — État camera ou microphone ; capability obligatoire | code / code / code |
| `captureRequest` | `argument` | request — Demande camera ou microphone ; capability obligatoire | code / code / code |
| `cameraCapturePhoto` | `camera` | read — Photo bornée issue de la caméra autorisée | code / code / refus |
| `cameraRecordVideo` | `camera` | read — Capture vidéo bornée sans audio ; wrappers actuels avec input vidéo seulement | code / code / refus |
| `microphoneStart` | `microphone` | stream_start — Enregistrement micro de la session, fichier temporaire | code / code / refus |
| `microphoneStop` | `microphone` | stream_stop — Fin d'enregistrement de la session et fichier produit | code / code / refus |
| `microphoneStreamStart` | `microphone` | stream_start — Flux PCM micro de la session | stub / code / refus |
| `microphoneStreamRead` | `microphone` | read — Bloc du flux PCM détenu | stub / code / refus |
| `microphoneStreamStop` | `microphone` | stream_stop — Fin du flux PCM détenu | stub / code / refus |
| `notificationsStatus` | `notifications` | inspection — Autorisation et options de notification | code / code / refus |
| `notificationsRequest` | `notifications` | request — Autorisation notifications avec options natives fixes | code / code / refus |
| `notificationsPost` | `notifications` | write — Notification locale ciblée par identifiant | code / code / refus |
| `notificationsCancel` | `notifications` | write — Annulation d'une notification de notre app | code / code / refus |
| `notificationsSchedule` | `notifications` | write — Planification locale bornée avec identifiant | code / code / refus |
| `notificationsPending` | `notifications` | read — Demandes en attente de notre app | code / code / refus |
| `liveActivityStatus` | `live_activity` | inspection — Réglage ActivityKit disponible et activités autorisées | code / refus / refus |
| `liveActivityStart` | `live_activity` | write — Création d'une activité de notre app | code / refus / refus |
| `liveActivityUpdate` | `live_activity` | write — Mise à jour de notre activité identifiée | code / refus / refus |
| `liveActivityEnd` | `live_activity` | write — Fin de notre activité identifiée | code / refus / refus |
| `clipboardRead` | `clipboard` | read — Lecture presse-papiers selon formats supportés | code / code / refus |
| `clipboardWrite` | `clipboard` | write — Écriture dans le presse-papiers | code / code / refus |
| `shareText` | `share` | interactive — Feuille de partage du texte fourni | code / code / refus |
| `shareItem` | `share` | interactive — Partage d'une ressource fournie par notre app | code / code / refus |
| `contactsStatus` | `contacts` | inspection — État Contacts, dont sélection limitée si exposée | code / code / refus |
| `contactsRequest` | `contacts` | request — Demande Contacts contextualisée | code / code / refus |
| `contactsList` | `contacts` | read — Liste bornée des contacts accessibles | code / code / refus |
| `contactsGet` | `contacts` | read — Un contact accessible désigné | code / code / refus |
| `contactsSearch` | `contacts` | read — Recherche bornée parmi contacts accessibles | code / code / refus |
| `contactsCreate` | `contacts` | write — Création d'un contact | code / code / refus |
| `photosStatus` | `photos` | inspection — État PhotoKit pour le niveau readWrite actuel | code / code / refus |
| `photosRequest` | `photos` | request — Demande PhotoKit readWrite actuelle | code / code / refus |
| `photosPick` | `photos_pick` | interactive — Sélection par la personne d'assets précis | code / code / refus |
| `photosList` | `photos` | read — Métadonnées bornées d'assets autorisés | code / code / refus |
| `photosRead` | `photos` | read — Octets d'un asset autorisé et ciblé | code / code / refus |
| `filesPick` | `files_pick` | interactive — Sélection système de fichiers/dossiers | code / code / refus |
| `filesRead` | `files_pick` | read — Lecture d'une ressource autorisée par son handle/bookmark | code / code / refus |
| `filesWrite` | `files_pick` | write — Écriture dans un conteneur ou une ressource autorisée | code / code / refus |
| `calendarStatus` | `calendar` | inspection — État EventKit événements full/write_only/restricted | code / code / refus |
| `calendarRequest` | `calendar` | request — Demande access full ou write_only ; full legacy si champ absent | code / code / refus |
| `calendarEvents` | `calendar` | read — Lecture d'événements dans une fenêtre bornée | code / code / refus |
| `calendarCreateEvent` | `calendar` | write — Création d'un nouvel événement | code / code / refus |
| `calendarCalendars` | `calendar` | read — Liste des calendriers accessibles | code / code / refus |
| `calendarUpdateEvent` | `calendar` | write — Modification d'un événement existant ciblé | code / code / refus |
| `calendarDeleteEvent` | `calendar` | write — Suppression d'un événement existant ciblé | code / code / refus |
| `healthStatus` | `health` | inspection — Lecture HealthKit pour le type demandé, état non observable | code / refus / refus |
| `healthRequest` | `health` | request — Types quantities explicites et workouts facultatif false par défaut | code / refus / refus |
| `healthQuantitySample` | `health` | read — Échantillons bornés d'un des trois types listés | code / refus / refus |
| `healthWorkouts` | `health` | read — Séances bornées via type workout explicitement demandé | code / refus / refus |
| `faceIdStatus` | `face_id` | inspection — Capacité d'évaluer une politique LocalAuthentication et biometry | code / code / refus |
| `faceIdConfirm` | `face_id` | interactive — Évaluation ponctuelle avec raison fournie | code / code / refus |
| `speechStatus` | `speech` | inspection — Autorisation Speech et disponibilité/locale selon réponse native | code / code / refus |
| `speechRequest` | `speech` | request — Demande Speech contextualisée | code / code / refus |
| `speechTranscribeFile` | `speech` | read — Transcription d'un fichier audio accessible | code / code / refus |
| `speechStreamStart` | `speech` + `microphone` | stream_start — Reconnaissance live d'un micro explicitement autorisé | code / refus / refus |
| `speechStreamStop` | `speech` | stream_stop — Fin de notre session de reconnaissance live | code / refus / refus |
| `nfcStatus` | `nfc` | inspection — Disponibilité lecture NFC de l'appareil | code / refus / refus |
| `nfcReadOnce` | `nfc` | interactive — Session lecture d'une étiquette présentée | code / refus / refus |
| `nfcWrite` | `nfc` | interactive — Session écriture d'une étiquette présentée | code / refus / refus |
| `localNetworkStatus` | `local_network` | inspection — Statut passif Unknown ; historique de browse ne vaut pas droit actuel | code / code / refus |
| `localNetworkBrowse` | `local_network` | read — Browse Bonjour borné sur type autorisé | code / code / refus |
| `localNetworkResolve` | `local_network` | read — Résolution d'un service découvert et autorisé | code / code / refus |
| `localNetworkAdvertise` | `local_network` | write — Annonce de notre service dans une allowlist plus étroite | code / code / refus |
| `localNetworkUnadvertise` | `local_network` | write — Retrait d'une annonce détenue | code / code / refus |
| `locationRequest` | `argument` | request — Demande location ou location_always selon args | code / code / code |
| `locationStatus` | `argument` | inspection — Statut d'autorisation foreground/background | code / code / refus |
| `locationSample` | `location` | read — Une position bornée en contexte autorisé | code / code / code |
| `locationStreamStart` | `location` | stream_start — Flux de notre session de localisation | code / code / refus |
| `locationStreamStop` | `location` | stream_stop — Arrêt de notre flux de localisation | code / code / refus |
| `locationRecent` | `location` | read — Positions récentes de notre session, pas historique OS universel | code / code / refus |
| `motionActivityStatus` | `motion_activity` | inspection — État Motion & Fitness et disponibilité podomètre | code / refus / refus |
| `motionActivityRequest` | `motion_activity` | request — Demande Motion & Fitness dans son contexte | code / refus / refus |
| `motionStepsSample` | `motion_activity` | read — Nombre de pas dans une fenêtre bornée | code / refus / refus |
| `motionDistance` | `motion_activity` | read — Distance/étages disponibles du podomètre | code / refus / refus |
| `imageGenerate` | `image_generation` | write — Génération d'image ciblée, seulement si backend livré | stub / stub / refus |

## Chemin réel d’exposition et changements de ce chantier

Le raccord attendu n’est pas une table indépendante : **outil hôte → `Request::Status` → `answer()` → observation normalisée → résultat d’outil et panneau**, puis demande explicite par opération si elle existe. `perform()` typé ne doit pas convertir une erreur native ou un état inconnu en Unsupported. Les Call de familles conservent leurs réponses de données/erreurs ; attention aux décodeurs `deny_unknown_fields` avant toute annotation JSON.

L’hôte conserve le contrôle : `Toolbox::grants()`/`Consent` sont relus à chaque appel, `capability_of(method,args)` dérive la porte, et aucune observation retournée au modèle ne modifie les grants. `this-harness` reste indépendant de Tauri et de ses runtimes `?Send`. Une preuve d’intégration de l’adaptateur hôte qui appelle réellement `answer` est nécessaire avant d’annoncer « exposé à l’agent ».

Ajouts purs dans les types de familles :
- `health::RequestArgs` (alias `HealthRequestArgs`) ajoute `workouts: Option<bool>` : absence = false effectif, champ omis à la sérialisation si None. `checked_request` accepte `quantities: []` **uniquement avec workouts=true**, rejette scope vide, noms inconnus et champs/types invalides. Quantités et workouts restent **read-only**, aucun droit d’écriture ajouté. Fin du dialogue HealthKit ≠ accord et statut de lecture = **NotObservable**.
- `calendar::CalendarRequestArgs` ajoute `access: Option<CalendarAccess>` avec enum strict `full|write_only`. Absence conserve `{}` et le comportement full legacy ; le plan d’une création doit sélectionner le scope suffisant. WriteOnly reste distinct du refus et interdit **lecture/liste/mise à jour/suppression d’événements existants**. Ni ce type ni sa désérialisation n’accordent un accès.
- Le contrat `this-platform::authorization` est écrit : `contract(Capability, Platform)` rend le modèle, l’observation, les scopes et spécificités ; `normalize_status` annote seulement `answer(Request::Status)` avec `authorization {contract, native_state, authority: observation_only, revocation: recheck_at_use, grants_module_consent: false, request_guidance}` et conserve les erreurs. `project_status` garde les vraies erreurs au lieu de les convertir en Unsupported. `permission_requirements(Platform, &Request)` rend les plans composites `AuthorizationRequirement {capability, request}` ; `request_disposition(Platform, &Request)` rend un plan pur `Explicit|PerUse|NotRequired|NotImplemented|InvalidScope` : HealthWorkouts demande seulement workouts, HealthQuantitySample une quantité, CalendarCreateEvent write_only, les autres opérations calendrier full. **Aucune exécution automatique de demande.** Le coordonnateur porte les preuves de validation finales.
- `authorization.request_guidance` est un conseil de présentation conservateur (`unknown`, `not_observable`, `restricted_by_system`, etc.), **jamais** l’ordre d’ouvrir un dialogue ou Réglages, ni de retenter automatiquement.
- `prepare_native_args` sur le chemin Apple consomme désormais `health::checked_request` et `CalendarRequestArgs` stricts avant le transfert natif ; ces types ne restent pas une simple table documentaire.
- **Gap hôte explicite :** `Atelier::garantir_permission` n’est pas encore migré vers `request_disposition`. Le chemin framework est enrichi, mais son adoption complète par le harness n’est pas prouvée par cette table.

### Migration obligatoire du chemin Health legacy

La **syntaxe valide** historique `{"quantities":["step_count"]}` reste valide : omission de `workouts` = false et champ absent conservé. Mais les **défauts implicites** ont été volontairement resserrés : `permission_request(Health)` rend désormais **None**, car une famille ne fournit pas un scope honnête ; `complete_args("healthRequest", {})` n’invente plus trois quantités et `missing_args` exige `quantities`.

Un hôte utilisant l’ancien helper doit migrer vers `permission_requirements`/`request_disposition` à partir de l’opération réelle. **None ne signifie pas « aucun droit OS nécessaire ».** Une quantité demande son seul type ; une lecture workout demande exactement `{"quantities":[],"workouts":true}`. Une requête directe vide doit recevoir `missing_argument`, pas déclencher une demande large. Il s’agit d’un changement intentionnel de comportement respectueux de la vie privée, pas d’une compatibilité des anciens automatismes.

### Delta natif relu dans le worktree (distinct de la baseline)

Les wrappers Swift de ce chantier conservent Restricted et Unknown au lieu de les réduire à Denied/Prompt. Les notifications conservent Provisional/Ephemeral et leur permission de livraison limitée ; Contacts iOS conserve Limited et permet la lecture de la sélection ; Photos conserve Limited/Restricted. EventKit demande full ou write_only, conserve WriteOnly et ne l’accepte que pour créer. HealthKit rend NotObservable et accepte la demande workout-only read-only. LocalNetwork status rend désormais **Unknown passif sur iOS et macOS** : plus de constante Granted ni de cache interprété comme autorisation courante. Sur macOS LocationAlways n’introduit pas un niveau distinct ni une exécution arrière-plan garantie ; `MacLocationStream` accepte désormais WhenInUse ou Always, et `NSLocationUsageDescription` reste un prérequis du build hôte. La projection FaceId native Unsupported devient Unknown (avec native_state conservé), car lockout/enrollment ne prouvent pas absence matérielle. L’enum propre `photos::LibraryState` garde son périmètre et ajoute seulement Restricted et Unknown conservateur pour les états futurs. Ces constats sont des **diffs relus**, pas un résultat d’archive signée ou de demande sur appareil.

La matrice des 85 méthodes reste volontairement une baseline d’existence de code : ces nouveaux scopes/états n’ajoutent aucun backend Android/Windows et ne changent pas un stub de capture/flux en implémentation qualifiée. Les changements natifs courants et leurs fichiers figurent dans `capabilities[].worktree_delta` du JSON.

### Linux : pas de « grant » déduit d’une sonde

La baseline ouvrait `/dev/videoN`, vérifiait les métadonnées d’une socket audio, lisait des axes IIO et assimilait un adaptateur BlueZ visible à Granted. La disponibilité d’un service n’est pas l’autorisation d’utiliser ses opérations. Une socket présente ne prouve même pas un serveur ni une source micro. Portail présent ne prouve ni interface Camera, ni backend, ni microphone générique ; AccessCamera et OpenPipeWireRemote sont des appels distincts. GeoClue Request démarre réellement un client : pas une inspection passive ni une implémentation de Always. Timeout/IO/NotReady ne doivent pas faire disparaître une capacité comme matériellement absente.

Le chemin courant `Linux::status` ne fait désormais **aucune I/O** et rend Unknown pour gyro/Bluetooth/camera/microphone/location. Les probes restent dans les opérations de famille explicites et gated, pas dans l’inspection exemptée de consentement. Leur sémantique processus/service ne devient pas pour autant une autorisation OS universelle. Les contrats du lot ne justifient aucune élévation de privilèges.

## Tests et conditions de clôture

Contrôle documentaire reproductible, sans réseau, sans appel natif et sans écriture de fixtures :

```sh
python3 docs/native-atlas/validate_authorizations.py --repo .
```

Il compare les ensembles exacts aux enums Serde/`Capability::ALL` et `METHODS` du code courant,
résout sources/profils, contrôle scopes/gaps et qualifications structurées, et refuse quatre corruptions
en mémoire (capacité dupliquée, méthode absente, profil ou source inconnu). Il ne recalcule pas les
hashes Git historiques et n’est ni un parseur Rust général ni un banc d’autorisation sur appareil.

**Ajoutés dans les familles Health/Calendar et Photos** : formes typées legacy valides préservées si options absentes (**pas** les anciens defaults Health implicites), scopes explicites full/write_only, statut WriteOnly préservé, health workout-only et lecture NotObservable, scope vide/inconnu, mauvais types/champs refusés ; LibraryState Restricted et état futur → Unknown sans élargir aux états notifications/calendrier. **Relus** : parité catalogue/dispatch/carte, exceptions gate, structures JSON, bornes et erreurs. **Non exécutés par cet auteur :** Cargo et matériel ; l’outil MCP `validate` a refusé le cwd temporaire avant lancement. La qualification finale appartient au lot de vérification, pas à ce tableau.

La clôture exige :
1. JSON valide et ensembles exactement égaux à `Capability::ALL` (22) et `METHODS` (85), pas seulement les bons nombres ; source/portée/gap présents sur chaque méthode.
2. Fixtures Restricted/Unknown/NotObservable/Provisional/Ephemeral/WriteOnly/Limited, location portée/précision, caches révocables, erreurs/malformed/native futur ; erreurs préservées et aucun grant implicite.
3. Test **réel du raccord d’outil** : ce que le modèle lit comporte scope/provenance, ce qu’il tente reste gated ; une sortie JSON hostile ne fait jamais autorité.
4. Statut passif : aucun dialogue, Start GeoClue, StartDiscovery, ouverture caméra ni lecture gyro déclenché. Annulation/révocation nettoient les sessions détenues sans relancer de demande.
5. Wrapper natif : preserve détails avant projection, version SDK/gardes natives, entitlements et clés conformes au scope demandé. Tests Swift purs ne remplacent pas archive signée et appareil.
6. Bancs distincts : iOS/macOS avec signature réelle ; Linux desktop/portail/headless/conteneur et services/matériel ; Android/Windows restent **non implémentés** jusqu’à leurs lots dédiés.

## Sources officielles

Sources ciblées consultées le 03/12/2026 :
- [Notifications provisional et ephemeral](https://developer.apple.com/documentation/usernotifications/unauthorizationstatus/provisional) — `AUTHDOC-001`.
- [Photos autorisation Restricted/Limited](https://developer.apple.com/documentation/photos/phauthorizationstatus) — `AUTHDOC-002`.
- [EventKit niveaux fullAccess/writeOnly](https://developer.apple.com/documentation/eventkit/ekauthorizationstatus) — `AUTHDOC-003`.
- [HealthKit : statut écriture, lecture non observable](https://developer.apple.com/documentation/healthkit/hkhealthstore/authorizationstatus(for:)) — `AUTHDOC-004`.
- [TN3179 local network privacy](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy) — `AUTHDOC-005`.
- [XDG Camera AccessCamera/OpenPipeWireRemote](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Camera.html) — `AUTHDOC-006`.
- [PipeWire Portal Access Control](https://docs.pipewire.org/page_portal.html) — `AUTHDOC-007`.
- [V4L2 VIDIOC_QUERYCAP](https://www.kernel.org/doc/html/latest/userspace-api/media/v4l/vidioc-querycap.html) — `AUTHDOC-008`.
- [BlueZ Adapter API](https://bluez.readthedocs.io/en/latest/adapter-api/) — `AUTHDOC-009`.
- [GeoClue Client API](https://www.freedesktop.org/software/geoclue/docs/gdbus-org.freedesktop.GeoClue2.Client.html) — `AUTHDOC-010`.
- [Android runtime location permissions](https://developer.android.com/develop/sensors-and-location/location/permissions/runtime) — `AUTHDOC-011`.
- [Android Manifest.permission](https://developer.android.com/reference/android/Manifest.permission) — `AUTHDOC-012`.
- [Android Bluetooth permissions](https://developer.android.com/develop/connectivity/bluetooth/bt-permissions) — `AUTHDOC-013`.
- [Android Photo picker](https://developer.android.com/training/data-storage/shared/photo-picker) — `AUTHDOC-014`.
- [Android Storage Access Framework](https://developer.android.com/training/data-storage/shared/documents-files) — `AUTHDOC-015`.
- [Android foreground service types](https://developer.android.com/develop/background-work/services/fgs/service-types) — `AUTHDOC-016`.
- [Android request runtime permissions](https://developer.android.com/training/permissions/requesting) — `AUTHDOC-017`.
- [Windows AppCapabilityAccessStatus](https://learn.microsoft.com/en-us/uwp/api/windows.security.authorization.appcapabilityaccess.appcapabilityaccessstatus?view=winrt-26100) — `AUTHDOC-018`.
- [Core Location — autorisations équivalentes sur macOS et NSLocationUsageDescription](https://developer.apple.com/documentation/corelocation/requesting-authorization-to-use-location-services) — `AUTHDOC-019` (représentation Markdown officielle consultée).

Les API Apple complémentaires déjà consultées sont référencées par leurs IDs APDOC dans [sources-apple.json](sources-apple.json) : ActivityKit, AVFoundation, CoreLocation, CoreBluetooth, HealthKit, LocalAuthentication, Speech, CoreMotion et CoreNFC. L’index plus large reste [apple-capabilities.md](apple-capabilities.md) et [platform-capabilities.md](platform-capabilities.md). Aucune documentation ne vaut qualification d’un device/build/profil précis.

## Résultat consolidé du coordinateur

Voir [authorizations-validation.md](authorizations-validation.md) et [authorization-validation.json](authorization-validation.json) : 459 tests Rust réussis, typechecks Apple et limites explicites. Le plan reste en cours pour A4–A8 ; aucune qualification appareil ou adoption complète du harness n’est revendiquée.
