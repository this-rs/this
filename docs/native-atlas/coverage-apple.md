# Couverture Apple — taxonomie à matérialiser dans le graphe

Référence PO **NATIVE-REF `83144009-8ed6-41fc-86b8-6a3c391a1ede`**, base `b8ccc97e`, revue documentaire du **03/12/2026**. Livrable machine : [coverage-apple.json](coverage-apple.json).

**Ce qui est recensé :** 40 domaines, 194 cas stables, 142 URL officielles uniques ; plateformes et surfaces AP/APX existantes reliées. Ce n’est ni l’inventaire de toutes les API Apple, ni un taux de complétude, ni la qualification des appareils. Les **22 Capability / 85 méthodes** précédentes restent un sous-ensemble, pas la totalité du natif.

## Lecture honnête et import

- `known_contract` signifie contrat documentaire identifié, **pas** code prêt ; `partial` désigne uniquement une branche reliée aux éléments AUTH/atlas antérieurs. `gap` et `unreviewed` restent des objets à traiter, jamais `notApplicable` implicite.
- Chaque domaine possède un cas `.qualification` de statut `gap`. Les axes `sdk_min=unknown` et `os_min=unknown` sont conservés : le minimum d’un framework ne prouve pas celui de chaque symbole. Les plateformes d’un domaine sont la **matrice à examiner**, pas un claim de disponibilité uniforme (en particulier Mac Catalyst ≠ AppKit).
- `reused_prior_atlas_review_not_reopened_in_this_pass` préserve les sources des 285 références antérieures ; les nouvelles lectures indiquent `opened_markdown_*`, `opened_content_targeted` ou seulement `official_search_excerpt`. L’échec Markdown AppleEvents reste visible dans son niveau de revue ; aucune lecture intégrale fictive.
- Les `verification` sont des recettes **non exécutées**. Aucun build, signature, runtime, dialogue, profil, entitlement, store ou appareil n’a été modifié/testé par ce volet.
- Le coordinateur importe/rattache les domaines, cas, sources et surfaces dans PO ; ces IDs sémantiques ne sont pas des UUID PO. La livraison de ce JSON ne constitue pas à elle seule une preuve d’import : il faut conserver les identifiants réels et une relecture des objets importés. Aucun accès base ni import concurrent exécuté par cet agent.
- Les grammaires Swift/Kotlin et le registre de programmes existants sont réutilisés ; cette taxonomie ne crée pas un nouveau langage ou une permission globale.

## Registre

| Domaine | Cas | Statuts |
|---|---:|---|
| `apple.ios_host` — Hôte iPhone / iOS | 4 | gap:2, partial:2 |
| `apple.ipados_host` — Hôte iPadOS, fenêtres et périphériques | 4 | gap:4 |
| `apple.macos_host` — Hôte macOS, agents et services | 5 | gap:4, partial:1 |
| `apple.watchos_apps` — Apps Apple Watch autonomes et compagnons | 4 | gap:4 |
| `apple.watch_connectivity` — WatchConnectivity et cohérence inter-appareils | 4 | gap:4 |
| `apple.tvos` — tvOS, télécommande et Top Shelf | 4 | gap:4 |
| `apple.visionos` — visionOS natif, compatibilité et données spatiales | 5 | gap:5 |
| `apple.widgets_controls` — WidgetKit, complications, Smart Stack et contrôles | 4 | gap:4 |
| `apple.live_activities` — ActivityKit, Dynamic Island et projections | 4 | gap:3, partial:1 |
| `apple.app_intents` — App Intents, Siri, Shortcuts, Spotlight et Focus | 5 | gap:5 |
| `apple.carplay` — CarPlay ordinaire, widgets et Ultra | 5 | gap:5 |
| `apple.app_extensions` — Points d’extension applicatifs et processus | 5 | gap:4, unreviewed:1 |
| `apple.files_fileprovider` — Fichiers, ressources choisies et File Provider | 5 | gap:3, partial:2 |
| `apple.safari_extensions` — Safari Web Extensions et frontières navigateur | 4 | gap:3, unreviewed:1 |
| `apple.notifications` — Notifications locales, APNs et réglages fins | 5 | gap:4, partial:1 |
| `apple.calls_messages` — Appels, PushKit, LiveCommunicationKit et composition | 5 | gap:5 |
| `apple.background` — Arrière-plan, budget et ressources longues | 5 | gap:4, partial:1 |
| `apple.media_capture` — Audio, capture, routes et continuité caméra | 5 | gap:3, partial:2 |
| `apple.speech_ai` — Speech, synthèse vocale, Vision et modèles locaux | 6 | gap:2, partial:2, unreviewed:2 |
| `apple.contacts_eventkit` — Contacts, calendrier et rappels | 5 | gap:2, partial:3 |
| `apple.photos_media` — Photos, sélecteurs et bibliothèque musicale | 5 | gap:3, partial:2 |
| `apple.location` — Localisation, précision et événements géographiques | 5 | gap:3, partial:2 |
| `apple.health` — HealthKit, entraînements et données cliniques | 6 | gap:4, partial:2 |
| `apple.sensorkit` — SensorKit et recherche approuvée | 5 | gap:5 |
| `apple.motion_sensors` — Core Motion et capteurs embarqués | 5 | gap:2, partial:2, unreviewed:1 |
| `apple.nearby_nfc` — Nearby Interaction / UWB et Core NFC | 5 | gap:4, partial:1 |
| `apple.bluetooth_accessories` — BLE, appairage et accessoires externes | 5 | gap:4, partial:1 |
| `apple.wifi_local_network` — Réseau local, Bonjour, Wi-Fi et découverte | 5 | gap:4, partial:1 |
| `apple.home_matter` — HomeKit, Matter et domicile | 5 | gap:5 |
| `apple.macos_control_tcc` — macOS : Accessibility, Input Monitoring et Automation | 5 | gap:5 |
| `apple.macos_private_resources` — macOS : capture écran, audio et données protégées | 5 | gap:4, unreviewed:1 |
| `apple.sandbox_ipc` — Sandbox, Hardened Runtime et frontières de processus | 5 | gap:5 |
| `apple.system_extensions` — Network Extensions, DriverKit et Endpoint Security | 5 | gap:5 |
| `apple.identity_credentials` — Biométrie, Keychain, passkeys et fournisseurs | 5 | gap:4, partial:1 |
| `apple.cloud_continuity` — CloudKit, Continuité et SharePlay | 4 | gap:4 |
| `apple.screen_time` — Screen Time, Family Controls et Managed Settings | 5 | gap:5 |
| `apple.hardware_io` — Entrées, jeux, HID, impression et scanners | 5 | gap:5 |
| `apple.wallet_accessory_commerce` — Wallet, Find My, App Clips et commerce | 6 | gap:6 |
| `apple.signed_metadata` — Entitlements, profiles, ressources et privacy manifests | 5 | gap:4, partial:1 |
| `apple.distribution_management` — Distribution, signature, profils administrés et revue | 5 | gap:5 |

## Branches nouvelles ou fortement précisées

SensorKit (étude approuvée, pas santé générique), TCC macOS séparé par service, Input Monitoring vs Post Event, AppleEvents par cible, capture écran vs audio système vs micro, Full Disk Access vs ressources choisies, PPPC/MDM, call/push/LiveCommunicationKit/PTT, HomeKit vs Matter, Wi-Fi configuration vs information vs Aware/hotspot, Credential Provider, Screen Time et System/Network/Driver Extensions ont désormais des cas propres. Les protections les plus larges sont **hors besoin par défaut** : les inventorier ne demande pas de les obtenir.

## Limites et prochaine extension

Il reste à détailler par symboles les catalogues d’extensions, entitlements spécialisés/émergents, régions, SKU/accessoires, fournisseurs AR, services réseau et types de données de santé. Les docs Apple Support consultées peuvent décrire un OS plus récent que le SDK26.2 du précédent lot AUTH : aucune disponibilité locale n’en est déduite. Les sous-branches à découvrir seront ajoutées comme nouveaux cas stables, avec source et gap de qualification ; pas supprimées du graphe parce que non qualifiées. Le coordinateur tient la mémoire Obrain et doit rattacher les preuves AUTH existantes et les futurs chemins de code à ces cas réels.
