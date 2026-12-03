# Autorisations Apple — validation du pont Swift

Référence : plan AUTH `38fefb1c-335b-40dc-8a11-130e78b46378`, lot natif `310740b3`. Mesure du 03/12/2026.

## Changements bornés

- Vocabulaire `Etat` commun iOS/macOS aligné sur `PermissionState` : `granted`, `denied`, `limited`, `prompt`, `unsupported`, `restricted`, `not_observable`, `provisional`, `ephemeral`, `write_only`, `unknown`.
- Contacts iOS 18 : `limited` reste distinct et ouvre seulement les lectures des contacts sélectionnés. La création exige toujours `.authorized`.
- EventKit : `write_only` permet uniquement la création ; lectures, modification et suppression exigent toujours le plein accès. `calendarRequest({access: "full" | "write_only"})` demande le scope explicite ; l'omission garde `full`. Un ancien macOS ne transforme pas `write_only` en demande pleine.
- HealthKit : `healthRequest({quantities: [...], workouts?: boolean})` ajoute le type workout seulement avec `workouts: true`. `quantities: []` est alors valable. `toShare` reste vide. Les états de lecture et le retour de la demande sont `not_observable`, jamais une déduction du statut d'écriture ou du succès de la feuille.
- Notifications : `provisional` et `ephemeral` ne deviennent plus `granted`. Les gardes post/schedule acceptent exactement `granted`, `provisional`, `ephemeral` ; les limites de présentation et de durée restent celles du système.
- Réseau local : l'état passif est `unknown`, sans lancement de navigateur et sans transformation d'un historique de browse en accord courant. Sur macOS, un browse en échec/attente `kDNSServiceErr_PolicyDenied` répond `not_authorized`, une seule fois ; il n'est pas remplacé par un succès vide différé.
- Localisation macOS : When In Use et Always sont fonctionnellement équivalents ; un accord When In Use n'est pas présenté comme un upgrade iOS en attente, et le garde stream accepte aussi les deux états. Les restrictions connues et les valeurs inconnues des autres mappings restent distinctes d'un refus humain ou d'une invitation à demander.

## Reproduction sans dialogue système

```sh
python3 docs/native-atlas/check_authorization_mappings.py --output-dir /private/tmp/this-auth-mappings
# Optionnel, sur un Mac avec Xcode et le SDK iPhone :
python3 docs/native-atlas/check_authorization_mappings.py --sdk-typecheck --output-dir /private/tmp/this-auth-sdk
```

Le premier mode extrait les corps réels des mappers et de `healthRequest`/`healthStatus`, ainsi que les structures d'arguments, puis compile un programme Swift avec **enums et stores simulés**. Il vérifie 89 assertions de valeur et 20 gardes structurelles de source, y compris les inconnues futures. Il n'appelle aucune autorisation Apple. Les empreintes SHA-256 des sources, le programme généré et les sorties complètes sont gardés dans `--output-dir`.

Le second mode ajoute, explicitement en **mode Swift 5**, le typecheck du module macOS complet, cible `arm64-apple-macosx13.0`, et celui de l'arbre iOS complet, cible `arm64-apple-ios13.0`. L'arbre iOS utilise le fixture **FAUX Tauri**, `crates/this-device-tauri/tests/fixtures/native_authorization_tauri_stub.swift`, seulement pour résoudre les symboles Tauri pendant la vérification des appels Apple. Ce n'est ni un lien, ni un build Tauri/SPM réel, ni un résultat d'autorisation sur appareil. Aucun framework Apple n'est simulé dans ces typechecks SDK.

Mesuré avec les SDK Xcode 26.2 : les deux typechecks réussissent. Les gates Contacts `.limited` (iOS 18) et Notifications `.ephemeral` (iOS 14) sont traitées avant un fallback `default → unknown` pour conserver l'exhaustivité de l'ancien déploiement. Les autres switches conservent leurs `@unknown default → unknown`. Les diagnostics macOS restants concernent le switch EventKit pré-macOS 14 et l'ancienne méthode Core Location dépréciée ; ils ne changent pas le résultat du typecheck Swift 5.

Les 22 fichiers Swift modifiés ont été comparés à leur état de départ : aucune déclaration ni aucun appel de timeout, aucune valeur `browseSeconds` n'a changé. Le chantier de timeout des méthodes `…Request` reste séparé.

## Rectification SDK — équivalence fonctionnelle ≠ expression disponible

Lors de la relecture finale, un premier correctif du garde stream a comparé `status == .authorizedWhenInUse`. Le typecheck **réel** du SDK macOS 26.2 l'a refusé : `'authorizedWhenInUse' is unavailable in macOS` (ancien emplacement `macos/Sources/location.swift:342`). Le probe avec enums simulés passait pourtant ses 89 assertions : il ne vérifie pas les annotations de disponibilité Apple.

La documentation Apple établit l'équivalence fonctionnelle de When In Use et Always sur macOS ; elle ne permet pas de déduire qu'une valeur d'enum est utilisable en expression dans le SDK. Le garde utilise désormais un `switch`, comme le chemin `sample` déjà présent : Swift admet la correspondance du cas transplateforme dans le switch, mais refuse sa construction/comparaison directe sur macOS. Le mapper et le garde restent fermés pour toute autre valeur. Le résultat SDK après ce correctif doit être vérifié séparément du résultat simulé, et un typecheck iOS avec Tauri factice ne devient jamais une intégration réelle.

## Ce que ces tests ne prouvent pas / reste à faire

- Pas de dialogue TCC, pas de test sur appareil physique, de révocation dans Réglages, de sandbox/entitlement effectif, de binaire signé ou de distribution.
- Pas de test du véritable paquet Tauri ni de liaison iOS ; seul le build normal avec ses dépendances et la validation matérielle peuvent les établir.
- `NSLocationUsageDescription` est requis sur macOS : les clés iOS ne le remplacent pas. Le manifeste hôte doit le fournir ; le code Swift ne peut pas le créer au runtime.
- La précision de localisation (full/reduced), la portée Photos `readWrite`/`addOnly`, les politiques d'arrière-plan et les prérequis d'entitlements ne sont pas ajoutés par ce correctif. Ils restent des dimensions distinctes à porter explicitement.
- HealthKit ne révèle pas les accords de lecture par type : une réponse vide reste ambiguë, même après une demande réussie.
- Biométrie et NFC restent des opérations par usage ; aucune authentification réussie ni disponibilité matérielle ne devient ici un accord durable.
- Le résultat d'un browse réseau local est celui de l'opération, pas un accord global. Le mapping fin des erreurs de resolve/advertise reste hors de ce lot.
- L'observation historique iOS du réseau local peut toujours exister dans UserDefaults ; elle n'est jamais consommée par le statut passif.

## Sources officielles ciblées

- [Contacts — accès au store](https://developer.apple.com/documentation/contacts/accessing-the-contact-store).
- [EventKit — accès au store](https://developer.apple.com/documentation/eventkit/accessing-the-event-store).
- [HealthKit — autoriser l'accès](https://developer.apple.com/documentation/healthkit/authorizing-access-to-health-data).
- [Notifications — UNAuthorizationStatus](https://developer.apple.com/documentation/usernotifications/unauthorizationstatus).
- [Réseau local — TN3179](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy).
- [Core Location — demander l'autorisation](https://developer.apple.com/documentation/corelocation/requesting-authorization-to-use-location-services).
