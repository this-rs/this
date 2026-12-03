# Backlog Native-Scale — PROPOSÉ, aucun run armé

Plan PO `5d463043-1b1d-45f9-a2ee-136b96c08acb` (`draft`), issu de l’audit `4f42913a-d1ee-4fcc-a7d2-fd9f2733faf2`.

Les chemins sont des **périmètres candidats**, souvent des répertoires ou epics, pas des claims prêts à écrire. Raffiner avant délégation. Les chemins `atelier/...` de l’architecture renvoient à un autre dépôt : le projet This ne donne pas automatiquement le droit de l’écrire.

## Ordre et portes

N00/N01 d’abord (vérité du support et corpus natif), puis N02/N19 (contrats et banc), puis N03/N04/N20 (cycle, claim/preuves et distribution). Les backends dépendent aussi de N04/N19/N20. Ensuite Apple/Android/Linux/Windows/headless, puis projections et périphériques.

Le calcul PO est un ordre de dépendances, **pas** une garantie d’absence de conflit réel : `Cargo.lock`, `Cargo.toml`, `build.rs`, `src/lib.rs`, générés et manifests partagés nécessitent un intégrateur exclusif. Les permissions/entitlements/matériel sont des préconditions externes, pas des tâches déclarées automatiquement résolues.

Les lots N15/N16/N18 sont des epics à découper par cible/protocole avant tout run. Les surfaces annexes Share/FileProvider/clavier/Safari/Native Messaging ont des unités dans les rapports, pas encore chacune une tâche d’implémentation atomique.

## Lots

### N00 — P0 — Vérité du support : contrat ≠ dispatcher ≠ implémentation
Tâche PO `ab9f0a13-623b-4cde-bf3d-0a68a1af2747` · dépendances : aucune.

Ajouter un état par opération et cible (implemented/stub/unsupported/unknown) distinct du consentement et de la qualification. Corriger les annonces Live trompeuses sans supprimer les méthodes prévues.

Fichiers/périmètres candidats :
- `/Users/triviere/projects/this-rs/this/crates/this-platform/src/device_bridge.rs`
- `/Users/triviere/projects/this-rs/this/crates/this-agent/src/surface.rs`
- `/Users/triviere/projects/this-rs/this/crates/this-device-tauri/tests`

Preuves de sortie :
- imageGenerate stub ne peut plus être annoncé comme génération disponible.
- microphoneStream* iOS stub est distinct du streaming macOS.
- Test de parité contrat/carte/dispatch et tests négatifs sur réponses stub.

### N01 — P0 — Corpus code natif vérifié, Swift/Kotlin et fichiers de plateforme
Tâche PO `de3f5380-e319-4612-abe8-cada862c32fc` · dépendances : aucune.

Étendre le corpus existant, pas créer un autre indexeur. Obrain possède déjà Swift/Kotlin. Qualifier couverture sémantique et FFI, index texte, configs plist/entitlements/XML/Gradle/CMake/DTS et sources binaires exclues.

Fichiers/périmètres candidats :
- `/Users/triviere/projects/this-rs/atelier/src-tauri/src/code_sources.rs`
- `/Users/triviere/projects/this-rs/atelier/src-tauri/src/code_sources/recherche.rs`
- `/Users/triviere/projects/this-rs/atelier/scripts`

Preuves de sortie :
- Corpus figé SHA et hash par fichier; stale/absent dit explicitement.
- Recherche puis lecture vérifiée d’un symbole Swift, Kotlin et Rust reliés au contrat.
- Symlink, chemin hors corpus, secrets/signatures et génération dérivée sont refusés ou exclus avec tests.

### N02 — P1 — Contrats natifs typés et génération des adaptateurs
Tâche PO `ce301e87-abf5-48f7-aa4f-241b832fcfe6` · dépendances : N00.

Enrichir contrat pur avec schémas request/result/errors, contextes, version/probe, cancel/stream IDs, bornes et artefacts. Générer enums/DTO Swift/Kotlin/Rust et parité, jamais implémentations ni droits.

Fichiers/périmètres candidats :
- `/Users/triviere/projects/this-rs/this/crates/this-platform/src/device_bridge.rs`
- `/Users/triviere/projects/this-rs/this/crates/this-platform/src/capability.rs`
- `/Users/triviere/projects/this-rs/this/crates/this-device-tauri/src/families`

Preuves de sortie :
- Contrat compile natif et wasm; aucune dépendance UI/OS ajoutée au cœur.
- Compatibilité version/arguments requis et erreurs inconnues testée.
- Binaire lourd = handle/hash/TTL, pas base64 dans graphe ou contexte LLM.

### N03 — P1 — Cycle de vie commun, reprise et permissions asynchrones
Tâche PO `6d39ab2e-c7dc-4b82-bb6d-c562e6e7aacd` · dépendances : N02.

Rattacher aux plans cycle de vie 1e9d0213/d4390ca3 et capacités 7935e443; ne pas créer un autre gestionnaire. Contextes foreground/background/extension/headless, checkpoint/reprise/cancel, questions dédupliquées, expiration des handles.

Fichiers/périmètres candidats :
- `/Users/triviere/projects/this-rs/this/crates/this-platform/src/lifecycle.rs`
- `/Users/triviere/projects/this-rs/this/crates/this-device-tauri/src/listen.rs`
- `/Users/triviere/projects/this-rs/atelier/src-tauri/src/services_appareil.rs`

Preuves de sortie :
- Prompt humain n’est pas tué par timeout capteur; refus/annulation/attente distingués.
- Suspend/reprise sans double appel mutateur ni doubles abonnements.
- Révocation coupe l’activité native et invalide tickets/handles; aucune UI forcée depuis extension.

### N04 — P1 — Qualification et rattachement agents↔code↔preuve
Tâche PO `1f023e8f-62da-4e36-bca7-5611f003620e` · dépendances : N01, N02.

Implémenter le schéma proposé par l’atlas sur identités et journal existants. Réutiliser la tâche 829d9e28 agent↔machine du plan 9b432925, PO tasks/steps et son délégateur. Le bail store n’est pas un verrou de fichiers; claim/révision et fencing par lot requis côté orchestration.

Fichiers/périmètres candidats :
- `/Users/triviere/projects/this-rs/this/crates/this-agent/src/graph.rs`
- `/Users/triviere/projects/this-rs/this/src/storage/harness_graph.rs`
- `/Users/triviere/projects/this-rs/this/src/storage/writer_lease.rs`
- `/Users/triviere/projects/this-rs/atelier/src-tauri/src/preuves.rs`

Preuves de sortie :
- Deux agents sur même fichier sont sérialisés ou refusés avant écriture.
- Agent ne peut pas se qualifier lui-même ni transformer donnée de graphe en permission.
- Résultats lient SHA initial/final, diff, outil, contexte SDK/OS et hash d’artefact; crash/reprise testés.
- Admission atomique obligatoire au point patch/rename/génération; mono-écrivain tant que la porte manque.
- Recette indépendante et résultat liés au hash du binaire testé et à la provenance du runner.
- Changement contrat/SDK/dépendances/manifeste invalide la qualification courante sans effacer l’ancienne.

### N05 — P1 — Services natifs Apple réutilisables hors Tauri
Tâche PO `ca5527c8-983a-4e85-ae64-82388ecd5a98` · dépendances : N02, N03, N04, N19, N20.

Extraire progressivement seulement les services partagés dans une bibliothèque signée; adaptateur Tauri reste client. Pas de nouveau crate tant que sa frontière et son second consommateur ne sont pas prouvés.

Fichiers/périmètres candidats :
- `/Users/triviere/projects/this-rs/this/crates/this-device-tauri/ios/Sources`
- `/Users/triviere/projects/this-rs/this/crates/this-device-tauri/macos/Sources`
- `/Users/triviere/projects/this-rs/this/crates/this-device-tauri/build.rs`

Preuves de sortie :
- Banc sans WebView appelle même service que Tauri.
- FFI async sans panic, ownership/libération/cancel/thread-affinity documentés et testés.
- Une permission ou un secret n’est jamais dupliqué dans une extension.

### N06 — P1 — iPhone/iPad : profondeur réelle et scénarios appareil
Tâche PO `21e11ab3-3b78-402a-b57b-623306650e12` · dépendances : N05.

Finir familles iOS/iPadOS ciblées, audio/image selon plans voix/image existants, lifecycle/tablet/multiwindow/accessibilité. Ne pas réimplémenter moteur vocal/image dans cet atlas.

Fichiers/périmètres candidats :
- `/Users/triviere/projects/this-rs/this/crates/this-device-tauri/ios/Sources`
- `/Users/triviere/projects/this-rs/this/tools/banc-appareil`
- `/Users/triviere/projects/this-rs/atelier/src-tauri/src/live_activity.rs`

Preuves de sortie :
- Tests permission accordée/refusée/limitée/révoquée et absence matérielle sur iPhone + iPad.
- Mesures streaming audio, stop et fermeture de session sans fuite.
- iOS packagé signé, extensions embarquées et entitlements réellement relus.

### N07 — P1 — macOS : services et contrôle bureau qualifiés
Tâche PO `2c82503f-a68d-4443-bb25-929961e0fb57` · dépendances : N05.

Compléter services Mac et réutiliser plans contrôle bureau 5cf5a408/5285466e et shell 7935e443. AX, ScreenCaptureKit, fichiers et automatisation sont permissions séparées.

Fichiers/périmètres candidats :
- `/Users/triviere/projects/this-rs/this/crates/this-device-tauri/macos/Sources`
- `/Users/triviere/projects/this-rs/atelier/src-tauri/src/shell_exec.rs`
- `/Users/triviere/projects/this-rs/atelier/src-tauri/src/device_consent.rs`

Preuves de sortie :
- Aucune porte TCC demandée au nom d’un autre binaire.
- Révocation/absence de session graphique/hors sandbox disent erreur précise.
- Tester arm64/x86_64 si cible maintenue, signature/notarisation et banc sans WebView.

### N08 — P1 — Android hôte : vrai adaptateur Kotlin/JNI
Tâche PO `cb9314c2-6994-405b-888f-5573ee9adb74` · dépendances : N02, N03, N04, N19, N20.

Remplacer le seul module Gradle sans plugin par un véritable adaptateur Android et bibliothèque de services; ajouter Manifest/permissions, ActivityResult, foreground service seulement légitime, ABI/SDK/NDK et lifecycle.

Fichiers/périmètres candidats :
- `/Users/triviere/projects/this-rs/this/crates/this-device-tauri/android`
- `/Users/triviere/projects/this-rs/this/crates/this-device-tauri/src/mobile.rs`
- `/Users/triviere/projects/this-rs/atelier/src-tauri/gen/android`

Preuves de sortie :
- Build debug+release signé de test sur émulateur et appareil ARM64.
- Permission runtime refusée/limitée, process death, Doze et background restrictions testés.
- Parité sur sous-ensemble déclaré; aucune annonce globale des 22 capacités.
- Force-stop, arrêt utilisateur, restrictions FGS et ABI/pages mémoire du paquet release qualifiés.

### N09 — P1 — Linux desktop : backend natif et portails
Tâche PO `ecdcc755-740d-4146-a9e2-805e21f7d7c7` · dépendances : N02, N03, N04, N19, N20.

Qualifier backend existant sous GNOME/KDE Wayland et X11; séparer détection service D-Bus/portail, PipeWire, BlueZ, GeoClue, IIO et politiques utilisateur.

Fichiers/périmètres candidats :
- `/Users/triviere/projects/this-rs/this/crates/this-device-tauri/src/linux`
- `/Users/triviere/projects/this-rs/this/crates/this-device-tauri/tests`

Preuves de sortie :
- Tests absence D-Bus/portal/périphérique et révocation session.
- Capture/remote desktop sous portail valide, pas contournement Wayland/X11 supposé équivalent.
- Paquet distribué et bac à sable Flatpak testés si retenus.
- Versions/interfaces et implémentation réelle du portail backend vérifiées à runtime.

### N10 — P2 — Windows desktop : backend et packaging
Tâche PO `297e324a-1795-452c-96bd-f58c9cef637e` · dépendances : N02, N03, N04, N19, N20.

Créer backend Windows après spike des APIs WinRT/Win32, UI Automation, capture et sessions. UI et service ne partagent pas droits ni session; pas d’héritage automatique depuis admin.

Fichiers/périmètres candidats :
- `/Users/triviere/projects/this-rs/this/crates/this-device-tauri/src/windows`
- `/Users/triviere/projects/this-rs/this/crates/this-device-tauri/Cargo.toml`
- `/Users/triviere/projects/this-rs/atelier/src-tauri/tauri.conf.json`

Preuves de sortie :
- Prototype capture/audio/notification/fichier et refus explicites.
- Session verrouillée/déconnectée et service Session 0 ne sont pas un bureau.
- CI Windows + machine réelle, x64/ARM64 selon cible et packaging signé.
- Packaging identity, notifications non élevées et IPC service↔session authentifié testés.

### N11 — P1 — Hôte headless Linux/server/edge sans Tauri
Tâche PO `cc4b4d0b-d305-4b8c-ada1-3d3065fe5b7f` · dépendances : N02, N03, N04, N19, N20.

Composer ports existants dans service headless optionnel, LocalSet si requis (!Send), persistence et transport réseau approuvé. Pas de dépendance WebKit/GTK pour le serveur, pas de fork du harness.

Fichiers/périmètres candidats :
- `/Users/triviere/projects/this-rs/this/crates/this-harness/src/ports.rs`
- `/Users/triviere/projects/this-rs/this/crates/this-llm-providers`
- `/Users/triviere/projects/this-rs/this/src/bin`
- `/Users/triviere/projects/this-rs/this/crates/this-mesh`

Preuves de sortie :
- Exécution/reprise/annulation testées dans processus sans display ni D-Bus.
- Service utilisateur/systemd et container non-root bornés CPU/RAM/IO.
- Auth, révocation, déduplication et reprise réseau sans replay mutateur aveugle.

### N12 — P2 — Surfaces Apple : widgets, App Intents, Live Activities
Tâche PO `925e0f38-bfb0-4db2-a38d-a72e3f5b5282` · dépendances : N06.

Réutiliser extension WidgetKit/ActivityKit existante; ajouter widget timeline/App Intents/projection OS minimale et canal App Group/push. Ne pas porter boucle complète ni clé de fournisseur dans widget.

Fichiers/périmètres candidats :
- `/Users/triviere/projects/this-rs/atelier/src-tauri/ios/AtelierWidgets`
- `/Users/triviere/projects/this-rs/atelier/src-tauri/ios`
- `/Users/triviere/projects/this-rs/this/crates/this-platform/src`

Preuves de sortie :
- Timeline stale/expiry/no-network et push dupliqué testés.
- Action sensible réévaluée dans l’hôte, jamais exécutée parce qu’un widget l’a affichée.
- Matrice tailles/accessibilité/lock screen/Dynamic Island et signature extension relue.

### N13 — P2 — Apple Watch : compagnon puis autonomie bornée
Tâche PO `e43a6704-977a-4bc0-9bdd-89e1e3031b99` · dépendances : N12.

Nouveau target SwiftUI watchOS, WatchConnectivity et projection état/action. Complications/Smart Stack réutilisent modèles compacts; autonomie réseau et permissions seulement après preuve des besoins.

Fichiers/périmètres candidats :
- `/Users/triviere/projects/this-rs/atelier/companions/watchos`

Preuves de sortie :
- Téléphone absent, montre hors ligne et synchronisation différée testés.
- Aucun secret fournisseur ou permission iPhone copié implicitement.
- Banc montre réelle + lifecycle/énergie et déduplication actions.

### N14 — P2 — CarPlay : assistant vocal admissible et templates
Tâche PO `0bf88fdb-dd3e-4081-810d-80225dca5b8b` · dépendances : N06.

Spike entitlement/catégorie voice-based conversational selon guide Apple relu 03/12/2026, disponibilité/OS et produit. Templates natifs et audio mains libres; Ultra/OEM reste chantier séparé.

Fichiers/périmètres candidats :
- `/Users/triviere/projects/this-rs/atelier/companions/carplay`

Preuves de sortie :
- Éligibilité et entitlement approuvables documentés avant implémentation étendue.
- Pas de chat/WebView arbitraire ni interface de code pendant conduite.
- Simulateur puis véhicule/équipement qualifié, interruption audio et refus sensibles.

### N15 — P2 — Android compagnons : Wear, Auto/AAOS, TV
Tâche PO `2165f3a5-6c8e-44bf-a7de-403661167c62` · dépendances : N08.

Scinder ensuite trois tâches/fichiers propriétaires : Wear Compose/Tiles/complications; Auto projection vs AAOS APK et catégories; TV Compose télécommande. Le regroupement est un epic à raffiner avant délégation.

Fichiers/périmètres candidats :
- `/Users/triviere/projects/this-rs/atelier/companions/android`

Preuves de sortie :
- Sous-tâches disjointes et critères par surface créés avant tout run.
- Auto/AAOS valide catégorie/distribution/conduite avant écrans.
- Wear sans téléphone, TV remote/10-foot et installation réelle testés.

### N16 — P3 — Cibles spatiales et TV Apple, tiers sous gate
Tâche PO `60e275be-e7f1-4bf7-b1cc-d8fb18cca92b` · dépendances : N05, N08.

Étude de faisabilité SwiftUI tvOS/visionOS et Android XR/OpenXR; Tauri ne vaut pas support de ces plateformes. Fire/Vega, Tizen, webOS, HarmonyOS, BSD et consoles ne deviennent des ports qu’après besoin confirmé/SDK/licence.

Fichiers/périmètres candidats :
- `/Users/triviere/projects/this-rs/atelier/companions/tvos`
- `/Users/triviere/projects/this-rs/atelier/companions/visionos`
- `/Users/triviere/projects/this-rs/atelier/companions/android-xr`

Preuves de sortie :
- Une cible = rapport de feasibility API/runtime/distribution et banc matériel.
- Cœur ou compagnon choisi sur budget mesuré; aucune compatibilité supposée.
- Pas de code vendor non maintenu ajouté sans propriétaire.

### N17 — P2 — Embarqué Linux : service embarquable reproductible
Tâche PO `598faa2f-c863-4ad3-a94c-b437b4359e5b` · dépendances : N11.

Hôte Linux ARM64/ARMv7 si retenu, cross-compile sysroot Yocto/Buildroot, storage durable, watchdog, A/B OTA signé et service sans display. SBC/Jetson/gateway distinct MCU.

Fichiers/périmètres candidats :
- `/Users/triviere/projects/this-rs/this/deploy/embedded-linux`
- `/Users/triviere/projects/this-rs/this/examples/embedded-host`

Preuves de sortie :
- Image reproductible et crash/power-loss du stockage testés.
- Budgets RAM/stockage/température et fonctionnement offline mesurés.
- Rollback OTA, identité device et révocation vérifiés sans secrets dans image.

### N18 — P3 — MCU/RTOS et équipements : passerelle de capacités bornée
Tâche PO `d8733381-eb86-49a8-980c-4d5143258757` · dépendances : N02, N11.

Spike Zephyr/ESP-IDF/FreeRTOS/no_std : pas de harness complet par défaut. Contrat capteur/action, passerelle authentifiée BLE/USB/MQTT/Matter/CAN/ROS2/OPC-UA selon besoin; boucle de sûreté hors LLM.

Fichiers/périmètres candidats :
- `/Users/triviere/projects/this-rs/this/examples/device-gateway`
- `/Users/triviere/projects/this-rs/this/protocols/device-gateway`

Preuves de sortie :
- Pas d’action physique critique sur décision directe du modèle.
- Contrainte mémoire/trames, replay, perte lien, watchdog et panne courant testés.
- Prioriser un protocole et un matériel réels; ne pas tout implémenter simultanément.

### N19 — P0 — Banc de qualification multi-cible et preuves vérifiables
Tâche PO `e85b371d-e5e6-4cc9-a45b-32af6ad604a9` · dépendances : N00, N01.

Étendre banc existant en matrice contract/host/integration/device/distribution et artefacts; concevoir avant les backends. Budgets latence/RSS/énergie/charge définis par pilote, pas inventés en chiffres.

Fichiers/périmètres candidats :
- `/Users/triviere/projects/this-rs/this/tools/banc-appareil`
- `/Users/triviere/projects/this-rs/this/crates/this-device-tauri/tests`
- `/Users/triviere/projects/this-rs/this/.github/workflows`

Preuves de sortie :
- Pipeline différencie compilation, test statique, émulateur et appareil réel.
- Une mutation cassant le natif ne peut passer grâce au seul test de sélecteurs.
- Rapports versionnés/rejouables et hash artefacts; matrice matériel à propriétaire explicite.
- Build.rs/Gradle/scripts exécutés isolés, réseau/montages/ressources bornés, sans secrets de signature.
- Recette protégée et contre-tests indépendants de l’auteur du patch; attestation des contrôles réellement exécutés, pas de skip silencieux.

### N20 — P0 — Admission et distribution des capacités natives
Tâche PO `037fce87-a552-4ddb-8ddb-ab52f4b23f76` · dépendances : N02.

Qualifier modules téléchargés/wasm et politique des stores; adaptateurs signés, déclaration privacy/entitlements, manifests/capabilities Tauri, révocation et migration permissions. App Review/Google Play sont des gates externes, pas paramètres du graphe.

Fichiers/périmètres candidats :
- `/Users/triviere/projects/this-rs/this/crates/this-vfs`
- `/Users/triviere/projects/this-rs/atelier/src-tauri/src/trust.rs`
- `/Users/triviere/projects/this-rs/this/docs/native-atlas`

Preuves de sortie :
- Logiciel individuel ne reçoit ni données ni permissions par simple installation d’un module.
- iOS App Review 2.5.2/4.7 et règles Play vérifiées pour le produit choisi.
- Aucun agent ne forge signature, élargit manifeste ou se donne accès en écrivant une note.
- Si le produit relève de 4.7: gate bloquant permission Apple 4.7.2 et consentement par partage/logiciel 4.7.3.

## Réutiliser les chantiers actifs, pas les dédoubler

| Chantier relu dans PO | Référence | Raccord |
|---|---|---|
| Capacités / shell / questions / permissions iOS | `7935e443-3d00-45a5-b6be-a50116768acd` | N03/N07/N20, pas nouveau gestionnaire de grants |
| Supervision et affectation agent↔machine | `9b432925-3707-40be-bec7-5d0b42880e0c` ; tâche `829d9e28-2548-4670-8df4-5a2475274180` | N04 réutilise identité et projection |
| Cycle de vie/surfaces et coque | `1e9d0213-6d42-48ae-a17f-ea238c534bc2` ; `d4390ca3-ba73-42c3-9338-d7596ead220e` | N03 reprend l’existant après requalification |
| Maillage Atelier | `0e00f1f9-44e6-4440-93d6-edd6fc8539e0` | N11/N18, pas protocole de pairs concurrent |
| Surfaces wasm/chat | `ecf9fb87-b658-4ee2-a202-705237f50eaf` | Différencier rendu web intégré et surfaces SDK OS |
| Voix/audio | `1fbdf47d-376a-4a48-9ce2-e89fdc2563e6` | N06/N14/N15 ne recréent pas la pipeline |
| Génération image | `174866e5-e508-4702-8052-a6d773b63d27` | N00 corrige annonce ; moteur reste dans son plan |
| EXEC-THIS | `d3ba4233-5f7e-4b19-aa98-5e9bf069b8dd` | Composition outillage, pas second runtime |
| Corpus sources Atelier | `fbc3ca09-0f62-43b4-9121-7eaa91d580a5` | N01 étend ce corpus et ses preuves |

## Coordination et dimensionnement

Sessions PO récentes consultées, dont propriétaires shell/voix/surfaces. Aucun chat existant sollicité sans autorisation spécifique ; trois sous-agents d’audit/documentation ont travaillé sur des fichiers distincts. Reprendre les derniers messages et la mémoire Obrain avant implémentation ; un relais groupé référence/fait/preuve/suite, pas une rafale.

Le volume de code manquant n’est pas estimé en lignes. Prendre un vertical slice natif et mesurer effort, tests, configuration, distribution, maintenance ; seulement ensuite décider combien de plateformes ouvrir en parallèle.
