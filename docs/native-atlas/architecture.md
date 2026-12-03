# Architecture native cible — proposition, pas réécriture

Relevé documentaire du **3 décembre 2026**. RFC PO `f187b271-62ff-4b09-ba41-f70f67a6db56`.
Le code existant et ses révisions sont inventoriés dans [code.md](code.md).
Les API et contraintes de distribution sont sourcées dans [apple.md](apple.md) et [platforms.md](platforms.md).

## 1. Quatre rôles, pas une application complète par écran

| Rôle | Exemples | Code à porter | Ce qu’on ne suppose pas |
|---|---|---|---|
| **Hôte** | Atelier iOS/Android/Mac/Windows/Linux, service serveur/edge | cœur Rust, stockage, ports moteur/outils, broker de permissions, adaptateur OS | un hôte mobile ne dispose ni du shell desktop ni d’une exécution permanente |
| **Compagnon** | Watch/Wear, TV, XR, autre poste | état compact, intents/actions, transport authentifié ; autonomie optionnelle | proximité/appairage ≠ droits du téléphone ; autonomie ≠ duplication automatique du cerveau |
| **Surface/extension** | widget, complication, Live Activity, CarPlay, notification, share extension | projection native minimale et actions bornées vers l’hôte | WebView, timer permanent, base RW ou secret fournisseur ne sont pas acquis |
| **Passerelle/périphérique** | MCU, BLE, série/USB, robotique, automate, capteur MQTT | protocole typé, identité, schéma/limites, accusé de résultat observé | le LLM n’est jamais la boucle de sûreté ni le pilote temps réel |

Le choix complet/compagnon se fait **par produit et contexte**, pas par logo d’OS.
Une montre autonome peut porter des tâches limitées ; cela ne justifie pas un clone du runtime mobile.

## 2. Les coutures à conserver

```mermaid
flowchart TB
    S[Surfaces natives et UI Atelier] --> P[Projection compacte + intents typés]
    P --> H[Hôte : cycle de vie, sessions, approbations]
    H --> C[this-harness : Transport, Toolbox, Recorder, Cancel]
    H --> B[Broker de capacités : lieu / geste / moteur / droit / preuve]
    B --> A[Adaptateurs natifs : Swift, Kotlin, WinRT, D-Bus]
    B --> R[Appareil distant : maillage authentifié et consenti]
    A --> O[API OS + permissions OS + matériel]
    C --> G[Journal et graphe existants : _harness / _run / _step]
    B --> G
```

**Existant à réutiliser :**

- `this-platform::{capability,device_bridge,desktop_consent}` : vocabulaire, méthodes, porte ;
- `this-harness::ports` : `Transport`, `Toolbox`, `Permission`, `Recorder`, `Cancel`, composition des toolboxes ;
- `this-agent::{surface,graph,evidence,approval,untrusted}` : carte, composition/journal, cloison et preuves ;
- `this-device-tauri::{consent,mobile,macos,linux,families,listen}` et Swift : adaptateur et implémentations déjà écrites ;
- `this-vfs`, signatures/admission et trust : pas de deuxième chaîne de confiance ;
- `this-mesh`, `this-atrium` et services pairs : ne pas inventer un autre transport de flotte ;
- PO plans/tâches/étapes/délégation, `this-module-plan` et `plan-store` : ces deux derniers exposent des primitives de domaine, **pas** une preuve de parité complète avec le scheduler PO ;
- `src/storage/{harness_graph,writer_lease}.rs` : journal et écrivain unique du store ;
- Atelier `SourcesCode` : corpus Git/hash existant, à étendre plutôt qu’à contourner.

`this-harness/src/ports.rs` utilise `#[async_trait(?Send)]` ; `Cancel` porte du `Rc`.
Pour un serveur multithread, garder la session dans un worker/`LocalSet` et communiquer par messages.
Ajouter `Send + Sync` partout casserait le consommateur wasm ; partager la boucle sous un gros mutex n’est pas un modèle de concurrence.

## 3. Le registre de support est une donnée structurée

La clé de qualification minimale est :

`opération × plateforme × version OS/SDK × matériel × contexte d’exécution × canal de distribution`.

Il faut séparer au moins cinq axes :

1. **déclaration** : contrat et schémas présents ;
2. **implémentation** : absente / scaffold / stub / partielle / implémentée ;
3. **éligibilité** : API/matériel/contexte/entitlement/distribution compatibles ;
4. **autorisation instantanée** : non demandée / pending / inconnue ou non observable / refusée / limitée / accordée / révoquée ;
5. **preuve** : revue source / compile / tests hôte / émulateur / matériel / distribution, chacune datée et révisionnée.

HealthKit ne permet pas de déduire le refus de lecture : zéro résultat ou succès de la demande ne prouve ni accord ni refus ; conserver provenance et état non observable.
Un `Status::Live`, un sélecteur Swift ou un build vert ne remplace aucun de ces axes.
Le relevé `imageGenerate` illustre pourquoi : un pont qui répond `not_supported_yet` est joignable, mais ne génère pas d’image.
Le moteur image reste dans son plan existant ; la correction urgente est de ne pas présenter le scaffold comme une capacité disponible.

### Contrat de méthode à enrichir sans casser l’ABI existante

Champs proposés : `operation_id`, `api_version`, schémas d’arguments/résultat/erreurs,
capacité/effet (`read`, `write`, `exec`, `network`), contextes autorisés, paramètres de portée,
`requires_ui`, possibilité d’annuler, timeout d’exécution distinct du temps de décision humaine,
plafonds octets/fréquence/durée, mode one-shot/stream, schéma de probe.

Générer DTO/enums et tests de parité Rust/Swift/Kotlin depuis ce contrat est utile.
Générer automatiquement une implémentation ou un consentement à partir d’un nom d’API ne l’est pas.
Migration additive : lecteurs anciens, méthodes inconnues, champs nouveaux et erreurs inconnues doivent rester définis.

## 4. Services natifs, pas dépendance Tauri universelle

### Apple

Conserver le pont Tauri iOS et le lien Swift statique macOS ; extraire progressivement les services
réellement partagés derrière une bibliothèque Swift signée et un adaptateur fin.
Un second consommateur (extension ou banc sans WebView) doit justifier chaque extraction.
Ne pas rebaptiser tout le code en une série de crates avant d’avoir établi ces frontières.

Les apps watchOS/tvOS/visionOS et l’extension WidgetKit portent leur UI SwiftUI/SDK propre et un
modèle compact. CarPlay est une scène de l’app iOS à templates `CP*` rendus par le système, pas une app SwiftUI autonome.
Le support Tauri de l’app iOS/macOS n’est pas une preuve de support de ces surfaces.

### Android

Créer une vraie bibliothèque de services Kotlin et un adaptateur Tauri/JNI/ActivityResult.
Utiliser le framework natif approprié à la surface (Compose lorsque retenu, ProtoLayout pour certaines Tiles) ;
l’UI HTML existante peut rester dans l’app principale.
Séparer `Activity`, service, tâche différée et contexte sans UI. WorkManager ne remplace pas un service audio,
et un foreground service ne garantit pas une exécution illimitée.

### Desktop et serveur

Linux : séparer protocole D-Bus/portails, présence des services et UI Tauri. Windows : séparer session
interactive WinRT/Win32 et service. macOS : séparer app, éventuel helper et permissions TCC correspondantes.
Un serveur sans display n’a pas un « bureau caché » : seules ses capacités sans UI sont annoncées.
Le binaire headless ne doit pas embarquer GTK/WebKit pour charger le harness.

### FFI et flux

- IDs de requête/session/stream explicites, buffers possédés et libération documentée ; aucun panic à travers l’ABI ;
- thread-affinity MainActor/UI ou COM respectée ; appel bloquant hors boucle de tour ;
- annulation propagée jusqu’à l’opération native et arrêt à la révocation/fermeture ;
- files bornées, backpressure, politique d’abandon et compteur de pertes pour audio/vidéo/capteurs ;
- gros médias dans magasin d’artefacts : handle/hash/type/taille/TTL, pas de base64 dans le graphe ni le contexte LLM ;
- une réussite réseau n’est pas une preuve de mutation physique ; lire un accusé/état observable lorsque nécessaire.

## 5. Cycle de vie avant multiplication des surfaces

L’hôte conserve la session et ses tâches bornées. Une surface est un **lecteur d’une projection**,
avec des actions minimales, pas une nouvelle autorité ni un nouvel écrivain du même store mmap.

Exemple Apple : l’app projette un snapshot borné dans un conteneur App Group autorisé ; le widget lit
ce snapshot et déclenche un intent typé ; le broker revalide l’action. Le processus d’exécution de l’intent
doit être déclaré : généralement l’extension pour un widget, l’app pour certains protocoles comme `LiveActivityIntent`.
Si l’hôte n’est pas vivant ou le broker inaccessible, conserver une demande durable ou refuser explicitement, sans effet implicite.
APNs/ActivityKit servent à mettre à jour
l’état présenté selon leurs contraintes. Une extension n’ouvre pas la base principale en RW.
Un App Group n’autorise pas par lui-même la lecture de tous les secrets : partager le minimum.

Exemple Wear/Watch compagnon dépendant : transporte état/version/expiration et ID d’action ; sans son téléphone,
affiche l’ancienneté et accepte seulement les actions dont le produit a spécifié le mode déconnecté.
Une Watch indépendante peut joindre directement son serveur : absence d’iPhone ne signifie pas absence de réseau.
Sur watchOS, réutiliser identité et protocole logique, pas aveuglément le transport Rust : adapter via `URLSession`,
car les sockets BSD ne sont pas prises en charge et le réseau bas niveau est restreint. Valider sur montre réelle.
Réception différée et doublons font partie du cas nominal.

États à tester : foreground, inactive, background, suspended, process killed, extension sans UI,
session verrouillée, headless, batterie faible, thermique, espace disque épuisé, hors ligne et retour réseau.
Checkpoint puis resync/re-subscribe idempotent ; aucun rejeu aveugle d’une écriture déjà possiblement exécutée.
Une primitive BackgroundTasks récente peut prolonger un travail éligible : elle n’est ni daemon permanent
ni promesse que le scheduler accordera le temps demandé. Voir [Apple](apple.md).

## 6. Les cinq portes sont indépendantes

`consentement personne ∩ politique hôte/module ∩ droits OS ∩ éligibilité surface ∩ distribution`.

- Les permissions se relisent au moment d’agir ; une note du graphe n’accorde aucun droit.
- Le lieu cible et le moteur doivent être nommés avant envoi de données : déplacer une action vers le Mac/DGX n’est pas neutre.
- Pas d’héritage automatique iPhone → Watch, app → widget, utilisateur → service, pair → pair.
- Une requête sensible sans contexte UI devient refus/pending nommé, pas une permission forcée.
- Une boîte de décision humaine n’est pas un capteur lent : son attente n’utilise pas le timeout de capture.
- Toute action native venant d’un module téléchargé repasse par admission, portée et consentement appropriés.

**Distribution Apple :** le modèle wasm/modules téléchargés et l’accès à une API native doivent être
qualifiés contre App Review 2.5.2 et 4.7 pour le produit/canal réel. Lorsque le logiciel hébergé relève de 4.7,
4.7.2 exige permission préalable Apple pour exposer les APIs natives ; 4.7.3 exige consentement explicite à chaque
partage de données/permissions vers chaque logiciel. **Gate bloquant** tant que ces exigences ne sont pas satisfaites ;
les accords internes ne les remplacent pas. 4.7 n’est pas une autorisation générale de livrer un plugin natif arbitraire. Voir [règles officielles](https://developer.apple.com/app-store/review/guidelines/).
Android/Google Play, firmware et stores TV ont leurs propres gates, documentés dans [platforms.md](platforms.md).
Alternative distribution, entreprise ou installation locale ne signifient pas « plus aucune règle ».

La voiture mérite un produit restreint : le guide Apple courant décrit une catégorie conversationnelle vocale
à entitlement ; Android Auto et AAOS gardent des catégories et conditions de publication distinctes.
Ce n’est ni une raison de tout exclure, ni une permission d’afficher un IDE/chat arbitraire en conduite.

## 7. Le code à ajouter, famille par famille

| Famille | Noyau commun conservé | Delta natif / système | Delta UI/projection | Qualification indispensable |
|---|---|---|---|---|
| iPhone/iPad | harness, graphe, VFS, provider, droits | finir stubs retenus, audio/image selon plans existants, reprise, permissions | iPad multi-fenêtre, clavier/accessibilité, App Intents | appareil + signature + révocation/process kill |
| macOS | idem | services manquants, capture/AX/helpers sous gates | menu/tray/fenêtres/URL/drag-drop | TCC, sandbox/notarisation, session verrouillée |
| Android | idem Rust | vrai Kotlin plugin, Manifest, service/lifecycle, JNI | retour/prédictif, grands écrans/foldables | appareil+Doze+process death+release |
| Linux desktop | idem | portails/PipeWire/BlueZ/GeoClue selon service | GNOME/KDE Wayland/X11 | service absent, sandbox, révocation |
| Linux serveur | ports sans UI | runner headless, service/config sécurisés, observabilité | API/CLI distante facultative | reprise/crash, non-root, quotas |
| Windows | idem | WinRT/Win32/COM, capture/audio/notifications et service séparé | desktop Win/WebView2, shell integration | x64/ARM64 retenus, sessions, signature |
| Widgets/Live Activities | état compact | snapshots/App Group/APNs et intents | WidgetKit/ActivityKit | tailles/expiry/push/tokens/extension signée |
| Watch/Wear | état/actions/version | connectivity ou réseau autonome limité | SwiftUI/Compose, complications/Tiles | offline, énergie, sans téléphone |
| Auto/AAOS/CarPlay | services audio/commandes bornées | session audio, categories/entitlements | templates autorisés | simulateur + véhicule + publication |
| TV/XR | ports nécessaires ou compagnon | SDK/transport/input spécifiques | 10-foot, télécommande, spatial | cible distincte, accessibilité et matériel |
| Embedded Linux | host headless | sysroot/image/stockage/watchdog/OTA | aucune ou kiosque distinct | coupure courant, RAM/thermique, rollback |
| MCU/RTOS/IoT | contrat protocole, pas runtime complet | firmware/passerelle/mTLS ou auth adaptée | dashboard côté hôte | panne lien/courant et sûreté matérielle |

Ces lignes sont des **unités de responsabilité**, pas « un crate pour chaque ligne ».
Le [backlog](backlog.md) porte les lots et les chemins candidats. Les targets facultatives exigent
un produit, un mainteneur et un banc avant d’engager une implémentation large.

## 8. Optimiser sur des mesures, pas sur le volume de code

Mesurer séparément : démarrage à froid/chaud, latence tool-call et annulation, débit et pertes audio/vidéo,
RSS/heap, stockage/WAL, CPU/GPU/NPU, batterie/thermique, nombre de réveils et trafic réseau.
Comparer même OS/SDK/matériel/build/distribution et même scénario. Les seuils restent à fixer par le pilote
du produit : inventer des millisecondes universelles n’améliore pas la conception.

Les « dizaines de milliers de lignes manquantes » ne sont **pas mesurées**.
Un comptage des lignes actuelles n’est pas une estimation du delta ; dimensionner après un premier vertical
slice par adaptateur. Réduire les duplications par contrat/codegen/services partagés peut réduire fortement ce delta.

## 9. Porte de sortie d’un lot

Un lot n’est fini que si contrat/parité, comportement, refus/révocation, lifecycle, packaging et preuve sont cohérents.
Rapport : SHA avant/après, diff, tests exacts et contexte, artefacts hachés, limites et prochaine action.
Une revue indépendante peut contredire le récit de l’agent. La fermeture de tâche reste dans PO ;
une qualification matériel ne naît pas d’une phrase finale ni d’un `Status::Live`.
