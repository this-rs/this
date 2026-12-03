# Couverture transversale — scénarios et axes de qualification

**Relecture du 2026-12-03 — base This `b8ccc97ee33221285173eb33c8341032abf965a6`.** Plan NATIVE-REF `83144009-8ed6-41fc-86b8-6a3c391a1ede`.

**20 domaines, 83 cas de décision.** Ceci ne signifie pas 83 scénarios déjà implémentés/testés, ni « tous les cas possibles ». Le produit cartésien de versions, appareils, droits, ressources et cycles de vie serait trompeur. On fixe des partitions, transitions et contre-exemples, puis on les instancie pour chaque opération/profil éligible.

Le JSON [coverage-crosscutting.json](coverage-crosscutting.json) est l’export canonique du présent lot. Ses IDs `cross.*` sont locaux, pas des UUID PO. Les plateformes/surfaces sont des ancrages d’applicabilité, pas des badges de support.

## Comment qualifier un cas

Clé minimale : **opération × profil OS/SDK/matériel × contexte × packaging/canal × droits/scope × ressource × révision/hash**. Choisir les états applicables ; marquer les autres `non applicable` avec la règle fournisseur et sa version, ne pas les compter réussis. Chaque transition critique doit avoir au moins un contre-exemple refusé et une preuve indépendante.

Ordre de contrôle : implémentation/éligibilité → consentement module et droits composites → éventuelle demande humaine explicitement voulue → vérification OS à l’usage → limites/ownership → exécution → résultat observé → durabilité/nettoyage. Une observation ne remplace jamais une de ces portes.

Statuts : `known_contract` = source/contrat relu (pas support matériel) ; `partial` = coutures existantes mais scénario incomplet ; `gap` = manque explicitement nommé ; `unreviewed` = exigence proposée non qualifiée. Aucune source ou scénario n’autorise une modification de permissions.

## Axes obligatoires

- **os_observation** : `granted`, `denied`, `limited`, `prompt`, `unsupported`, `restricted`, `not_observable`, `provisional`, `ephemeral`, `write_only`, `unknown`.
- **module_consent** : `grant`, `ask`, `refused`, `revoked`.
- **execution_context** : `foreground`, `background`, `locked`, `extension`, `suspended`, `terminated`, `headless`, `remote`.
- **eligibility_chain** : `sdk_symbol`, `runtime_os`, `hardware`, `declaration`, `entitlement`, `provisioning`, `effective_signed_entitlement`, `runtime_permission`, `distribution_admission`.
- **connectivity** : `offline`, `local`, `internet`, `metered`, `captive_portal`, `vpn`, `paired_remote`, `unpaired`, `untrusted`.
- **resource_lifetime** : `fresh`, `selected`, `limited`, `stale`, `expired`, `revoked`, `moved`, `deleted`, `closed`, `orphaned`.
- **concurrency** : `single`, `parallel`, `reentrant`, `duplicate_callback`, `late_callback`, `thread_affinity`, `single_writer`, `fenced`.
- **control_flow** : `cancel`, `human_pending`, `native_timeout`, `retry`, `idempotent`, `unknown_outcome`, `cleanup`, `crash`, `durability_refusal`.
- **data_policy** : `sensitive`, `public`, `local_only`, `explicit_export`, `redacted`, `retained`, `deleted`.
- **deployment** : `fresh_install`, `upgrade`, `rollback`, `uninstall`, `reinstall`, `backup`, `restore_same_device`, `restore_new_device`, `multiuser`, `managed_profile`, `enterprise`, `container`.
- **interaction** : `touch`, `keyboard`, `voice`, `screen_reader`, `switch`, `remote`, `controller`, `rtl`, `large_text`, `external_display`.
- **resource_budget** : `memory`, `disk`, `bytes`, `time`, `energy`, `thermal`, `tokens`, `wakeups`, `parallelism`.
- **proof** : `source`, `unit_contract`, `sdk_typecheck`, `linked`, `signed`, `emulator`, `physical_device`, `distribution`, `historical`, `stale`.

## Tables de décision

### 01. Observation OS : les 11 états ne sont pas un booléen

Identifiant : `cross.authorization-observation`. Surfaces : `AP-01`, `AP-03`, `AD-01`, `WN-01`, `LX-01`.

#### `cross.authorization-observation.grant-scope` — Granted, Limited et WriteOnly restent des scopes distincts

**État :** `known_contract`. **Axes :** `os_state=granted|limited|write_only`; `operation=read|create|update|delete`.

- Préserver le mot natif, son scope et sa provenance ; ne pas convertir un sous-ensemble en accès complet.
- Calendrier write_only ne permet pas de lire/modifier/supprimer ; Photos/Contacts limited ne lit que les éléments accessibles.

**Vérifier :** Fixtures de sérialisation des trois états ; contre-test de lecture après write_only et élément non sélectionné après limited ; preuve matérielle séparée.
**Limites :** Vocabulaire et contrat This relus ; l’exécution des refus par chaque backend reste à qualifier.

#### `cross.authorization-observation.refusal-class` — Denied et Restricted ne déclenchent pas une boucle de demande

**État :** `partial`. **Axes :** `os_state=denied|restricted`; `intent=request_explicit|status_passive`.

- Distinguer refus de la personne et restriction OS/administrateur.
- Une lecture passive ne présente aucune feuille ; proposer réglages ou explication sans redemande automatique répétée.

**Vérifier :** Injecter denied puis restricted, compter zéro feuille au status et zéro répétition ; vérifier message et action de réglages appropriés.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.authorization-observation.transient` — Provisional et Ephemeral ne deviennent pas un accord durable

**État :** `partial`. **Axes :** `os_state=provisional|ephemeral`; `notification_options=alert|sound|badge`; `time=before|after_expiry`.

- Conserver le statut notification exact et les options réellement autorisées quand le backend sait les lire.
- Ne pas réutiliser une permission temporaire pour toutes les options ou après expiration.

**Vérifier :** Fixtures des deux états ; banc notification silencieuse/visible et retour après expiration ou changement des réglages.
**Limites :** Les options de notification individuelles restent un gap déclaré du contrat.

#### `cross.authorization-observation.hidden` — Unknown et NotObservable ne valent ni refus ni Prompt

**État :** `known_contract`. **Axes :** `os_state=unknown|not_observable`; `capability=health|local_network|per_use`; `result=empty|nonempty`.

- HealthKit : aucun résultat vide ni succès de demande ne prouve l’accord de lecture.
- État réseau local caché/caché périmé et accès par usage restent explicitement inconnus/non observables ; ne pas déduire le support matériel.

**Vérifier :** Contre-fixtures Health prompt→not_observable, réseau granted mis en cache→unknown, picker→not_observable ; vérifier aucune création de consentement.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.authorization-observation.prompt-unsupported` — Prompt et Unsupported ne sont pas interchangeables

**État :** `known_contract`. **Axes :** `os_state=prompt|unsupported`; `plugin=present|missing`; `hardware=present|absent|unknown`.

- Prompt est une observation qui n’autorise pas l’usage ; Unsupported doit provenir d’une absence d’implémentation/éligibilité explicitement établie.
- Erreur de transport, plugin absent ou biométrie non enrôlée ne deviennent pas une absence de matériel.

**Vérifier :** Injecter plugin absent, timeout, FaceID non disponible et vrai stub ; seul le vrai unsupported peut produire une limite de support.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.authorization-observation.future-malformed` — Mot futur, type erroné et erreur native restent non permissifs

**État :** `known_contract`. **Axes :** `wire=future_word|missing_state|bool_state|wrong_kind|native_error`; `error_code=known|future`.

- Mot futur→Unknown ; forme malformée→Internal ; objet erreur natif conservé sans enrichissement qui le masque.
- Ne jamais convertir une erreur de famille en Unsupported ou Granted ; garder les domaines/codes/détails disponibles.

**Vérifier :** Tests de contre-exemples JSON de normalize_status/project_status et parité des réponses strictes de famille.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

**Sources officielles :** [Request runtime permissions](https://developer.android.com/training/permissions/requesting) — opened_content, 2026-12-03; [Autorisation](https://developer.apple.com/documentation/corelocation/requesting-authorization-to-use-location-services) — inherited_documentary_review, 2026-12-03; [Accès au store](https://developer.apple.com/documentation/eventkit/accessing-the-event-store) — inherited_documentary_review, 2026-12-03; [Autorisation](https://developer.apple.com/documentation/healthkit/authorizing-access-to-health-data) — inherited_documentary_review, 2026-12-03; [PhotoKit et accès limité](https://developer.apple.com/documentation/photokit/delivering-an-enhanced-privacy-experience-in-your-photos-app) — inherited_documentary_review, 2026-12-03; [vie privée locale](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy) — inherited_documentary_review, 2026-12-03.

**Limites du domaine :** Onze mots du contrat This, pas onze états réellement émis par chaque OS. Le modèle de scope n’est pas encore une représentation exhaustive de toutes les permissions fournisseurs.

### 02. Consentement du module : Grant / Ask / Refused / Revoked

Identifiant : `cross.module-consent`. Surfaces : transversal, sans surface unique.

#### `cross.module-consent.grant` — Un Grant est borné au module, au lieu et à la capacité

**État :** `known_contract`. **Axes :** `module_state=grant`; `os_state=denied|granted`; `module=A|B`; `target=local|paired_remote`.

- Le Grant module ne crée aucun droit OS ; l’OS recontrôle à l’usage.
- Un autre module/appareil/capacité plus forte ne reçoit pas le droit par héritage implicite.

**Vérifier :** Autoriser A.camera, refuser B.camera et A.microphone ; répéter avec OS denied et cible distante différente.
**Limites :** Porte This relue ; bornage inter-appareils et migration du consommateur Atelier à requalifier.

#### `cross.module-consent.ask` — Ask produit une question explicite sans exécuter

**État :** `known_contract`. **Axes :** `module_state=ask`; `queue=empty|already_pending`; `operation=single|composite`.

- Avant réponse humaine : zéro appel natif, réseau ou capteur.
- Une demande déjà pending ne duplique pas la question ; le refus est actionnable et n’est pas une réussite.

**Vérifier :** Compteur du faux backend à zéro ; appeler deux fois request_access et contrôler la file/id de question.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.module-consent.refused` — Refused ne redevient pas Ask au retry

**État :** `known_contract`. **Axes :** `module_state=refused`; `retry=manual|automatic`; `other_component=ask|grant`.

- Pas de redemande automatique pour une paire explicitement refusée.
- Si une composante est refusée, ne pas demander les autres composantes inutiles de l’opération.

**Vérifier :** Speech refused + Microphone Ask : refus sans question ; réessayer et vérifier aucune feuille/module-question.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.module-consent.revoked` — Revoked interrompt les usages futurs et les sessions concernées

**État :** `partial`. **Axes :** `module_state=revoked`; `session=idle|active|queued`; `reconnect=true|false`.

- Révocation persistée et réévaluée avant chaque nouvelle action ; vider les questions correspondantes.
- Définir l’arrêt des flux actifs et du travail distant déjà autorisé ; un cache ou une reconnexion ne restaure pas le droit.

**Vérifier :** Révoquer pendant capture/stream, puis callback tardif et reconnexion ; vérifier arrêt/nettoyage et refus de l’action suivante.
**Limites :** Porte de nouvelles requêtes présente ; propagation d’arrêt de toutes les sessions natives non auditée exhaustivement.

#### `cross.module-consent.composite` — Un geste composite vérifie tous ses droits

**État :** `known_contract`. **Axes :** `operation=speechStreamStart|speechTranscribeFile|cameraRecordVideo`; `required=speech+microphone|speech|camera`.

- Live speech exige Speech ET Microphone ; transcription d’un fichier n’exige pas le micro.
- Ne pas ajouter un micro imaginaire à la vidéo actuelle dont la session ne capture que la vidéo ; les futures pistes audio exigeront un nouveau contrat.

**Vérifier :** Contre-test SpeechOnly : live refusé, fichier accepté ; plan des demandes et file couvrent chaque Ask, aucun Grant automatique.
**Limites :** Consommateur Atelier primaire-seule : raccord composite reste un travail distinct A4.

**Sources officielles :** [Request runtime permissions](https://developer.android.com/training/permissions/requesting) — opened_content, 2026-12-03; [entitlements](https://developer.apple.com/documentation/bundleresources/entitlements) — inherited_documentary_review, 2026-12-03.

**Limites du domaine :** Les noms Grant/Ask/Refused/Revoked sont un axe de scénario ; types exacts This : Decision Allow/Ask/Deny et GrantState Granted/Refused/Revoked. Le consentement module est indépendant des onze observations OS.

### 03. Foreground, background, suspension et réveil

Identifiant : `cross.execution-lifecycle`. Surfaces : `AP-01`, `AP-04`, `AP-05`, `AD-01`, `AD-05`, `WN-02`, `LX-03`, `WB-02`.

#### `cross.execution-lifecycle.foreground` — L’action UI démarre depuis une scène encore active

**État :** `unreviewed`. **Axes :** `context=foreground`; `scene=active|lost_focus`; `human_sheet=pending`.

- Vérifier la scène/fenêtre de présentation au moment de la feuille ; préserver la demande quand le focus change.
- Aucune tâche UI ne bloque la boucle principale ni ne présente depuis un service sans interface.

**Vérifier :** Perte de focus pendant une demande ; vérifier un seul présentateur et reprise/annulation explicite.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.execution-lifecycle.background` — Permission Always ou service ne signifie pas exécution infinie

**État :** `unreviewed`. **Axes :** `context=background`; `budget=granted|expired`; `capability=location_always|network|audio`.

- Séparer autorisation des données et droit/budget de fonctionnement en fond.
- Utiliser le mécanisme OS du profil, ses déclarations et expiration ; ne pas maintenir artificiellement un runtime permanent.

**Vérifier :** Passage en fond, expiration budget et arrêt OS ; vérifier checkpoint, absence de boucle keepalive et état visible.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.execution-lifecycle.suspended` — Une app suspendue ne consomme pas une commande comme exécutée

**État :** `unreviewed`. **Axes :** `context=suspended|frozen`; `delivery=push|mesh|local_queue`; `deadline=valid|expired`.

- Différencier reçue, durable, admise, démarrée et terminée ; aucune confirmation d’action physique avant résultat observé.
- À reprise, revalider identité, consentement, ressource et deadline avant exécution.

**Vérifier :** Suspendre avant admission puis livrer deux commandes dont une expirée ; seule la valide peut être réadmise.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.execution-lifecycle.scheduled` — Réveil différé et changement de fuseau ne garantissent pas une heure exacte

**État :** `unreviewed`. **Axes :** `trigger=scheduled|push|boot`; `clock=wall_changed|monotonic`; `context=mobile|server`.

- Séparer deadline monotone d’opération, date métier et politique de planification OS.
- Déclarer retard, coalescence ou absence d’opportunité ; n’annoncer aucun réveil garanti sans contrat adapté.

**Vérifier :** Avancer/reculer horloge, redémarrer et différer le job ; vérifier déduplication et preuve de l’heure réelle.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

**Sources officielles :** [Background Tasks](https://developer.apple.com/documentation/backgroundtasks) — inherited_documentary_review, 2026-12-03; [UIKit](https://developer.apple.com/documentation/uikit/extending-your-app-s-background-execution-time) — inherited_documentary_review, 2026-12-03; [Processes and app lifecycle](https://developer.android.com/guide/components/activities/process-lifecycle) — opened_content, 2026-12-03; [restrictions système](https://developer.android.com/develop/background-work/background-tasks/bg-work-restrictions) — inherited_documentary_review, 2026-12-03; [cycle MV3](https://developer.chrome.com/docs/extensions/develop/concepts/service-workers/lifecycle) — inherited_documentary_review, 2026-12-03; [systemd service](https://www.freedesktop.org/software/systemd/man/latest/systemd.service.html) — inherited_documentary_review, 2026-12-03.

**Limites du domaine :** Recettes à adapter aux mécanismes précis de chaque OS/service worker/RTOS ; pas de port background universel.

### 04. Écran verrouillé, premier déverrouillage et secrets

Identifiant : `cross.locked-protected-data`. Surfaces : `AP-01`, `AP-09`, `AD-01`, `WN-01`, `LX-01`.

#### `cross.locked-protected-data.before-first-unlock` — Démarrage avant premier déverrouillage

**État :** `unreviewed`. **Axes :** `lock=before_first_unlock`; `credential=protected|unavailable`; `trigger=boot|push`.

- Un secret indisponible reste indisponible ; ne pas déplacer sa protection pour faire passer le job.
- Mettre en attente ou refuser explicitement sans recopier la valeur dans logs, paramètres ou stockage moins protégé.

**Vérifier :** Redémarrage appareil sans déverrouillage ; requête factice de secret, vérifier refus/attente et absence dans artefacts.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.locked-protected-data.lock-mid-operation` — Verrouillage pendant lecture ou biométrie

**État :** `unreviewed`. **Axes :** `lock=unlocked_to_locked`; `operation=file_read|biometry|capture`; `callback=late`.

- Revalider l’accès au moment de l’usage ; ne pas transformer une authentication antérieure en token durable.
- Définir traitement du résultat tardif, retrait des données à l’écran et nettoyage des buffers.

**Vérifier :** Verrouiller pendant chaque opération ; annuler/reprendre, vérifier résultat cohérent et aucune action décalée non confirmée.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.locked-protected-data.lockscreen-redaction` — Surface verrouillée : projection minimale

**État :** `unreviewed`. **Axes :** `context=lockscreen|widget|notification|car_display`; `data=sensitive|public`.

- Rediger le contenu sensible et les actions risquées selon contexte, préférences et plateforme.
- Un clic sur une surface publique ne contourne ni déverrouillage ni consentement du module.

**Vérifier :** Notifier un contenu synthétique sensible, comparer verrouillé/déverrouillé et tenter une action privilégiée.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.locked-protected-data.secret-boundary` — Signature, coffre et enfant natif restent cloisonnés

**État :** `unreviewed`. **Axes :** `process=host|extension|build_child|remote_agent`; `secret_scope=none|explicit_reference`.

- Valeurs du coffre hors du contexte modèle et des logs ; préférer références et exécution protégée.
- Tests/build.rs/Gradle/extensions ne reçoivent ni coffre global ni clés de signature par héritage.

**Vérifier :** Canari non secret dans environnement de test, inspection des variables/montages autorisés et scan d’artefacts ; aucune vraie clé utilisée.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

**Sources officielles :** [Restricting keychain item accessibility](https://developer.apple.com/documentation/security/restricting-keychain-item-accessibility) — opened_markdown_content, 2026-12-03; [Keystore](https://developer.android.com/privacy-and-security/keystore) — inherited_documentary_review, 2026-12-03; [Secret Service](https://specifications.freedesktop.org/secret-service/latest/) — inherited_documentary_review, 2026-12-03.

**Limites du domaine :** Classes Keychain, Keystore et stores desktop diffèrent ; politique exacte à choisir par type de secret, non déduite d’un seul document Apple.

### 05. Extensions et projections : hôte séparé, droits séparés

Identifiant : `cross.extensions-projections`. Surfaces : `AP-07`, `AP-08`, `AP-09`, `AP-10`, `AP-11`, `APX-01`, `APX-03`, `APX-04`, `APX-05`, `APX-06`, `AD-04`, `AD-07`, `WB-02`.

#### `cross.extensions-projections.snapshot-stale` — Widget lit un snapshot périmé sans lancer tout le harness

**État :** `unreviewed`. **Axes :** `context=widget|tile|complication`; `snapshot=fresh|stale|missing|corrupt`.

- Projection compacte versionnée et horodatée ; afficher la fraîcheur/indisponibilité sans inventer des données.
- Pas de dépendance à un processus principal vivant, au réseau permanent ou à un secret absent de l’extension.

**Vérifier :** Tuer l’app, supprimer/corrompre snapshot et simuler expiration ; vérifier UI dégradée sans crash ni donnée précédente trompeuse.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.extensions-projections.shared-container` — Conteneur partagé non configuré ne devient pas un dossier libre

**État :** `gap`. **Axes :** `context=extension`; `app_group=configured|missing|wrong_team`; `writer=one|concurrent`.

- Résoudre le vrai conteneur autorisé, écrire atomiquement sous un propriétaire identifié.
- Une extension ne reçoit pas par héritage les données/droits du host ; traiter absence d’App Group comme gap de configuration.

**Vérifier :** Archive des entitlements de chaque cible et test lecture/écriture croisée ; faux groupe et écriture concurrente refusés.
**Limites :** Atlas historique : App Group désactivé et producteur widget.json non trouvé dans le périmètre audité ; vérifier code courant avant implémentation.

#### `cross.extensions-projections.extension-intent` — Intent d’extension ne devient pas une commande arbitraire

**État :** `unreviewed`. **Axes :** `context=extension|shortcut|notification_action`; `payload=typed|forged|replayed`.

- Intention typée à arguments bornés, identité et id d’action ; gate au host avant exécution.
- Ne pas rendre shell, réseau ou parcours de fichiers génériques accessibles via le texte d’un intent.

**Vérifier :** Forger paramètres/deep link, changer module/capacité et rejouer id ; aucun appel hors schéma ou hors droits.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.extensions-projections.budget-expiry` — Expiration d’extension ou service worker laisse un état reprenable

**État :** `unreviewed`. **Axes :** `context=extension|service_worker`; `budget=expired`; `work=read_only|mutating`.

- Fermer ressources et publier un checkpoint borné avant la fin quand possible.
- Mutation reçue sans résultat observé reste indéterminée ; ne pas rejouer sans idempotence.

**Vérifier :** Forcer terminaison entre envoi et accusé, puis recréer l’extension ; aucune double mutation ni succès fabriqué.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

**Sources officielles :** [Vue d'ensemble](https://developer.apple.com/documentation/technologyoverviews/app-extensions) — inherited_documentary_review, 2026-12-03; [fonctionnement](https://developer.apple.com/library/archive/documentation/General/Conceptual/ExtensibilityPG/ExtensionOverview.html) — inherited_documentary_review, 2026-12-03; [framework partagé](https://developer.apple.com/library/archive/documentation/General/Conceptual/ExtensibilityPG/ExtensionScenarios.html) — inherited_documentary_review, 2026-12-03; [App Groups](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.security.application-groups) — inherited_documentary_review, 2026-12-03; [cycle MV3](https://developer.chrome.com/docs/extensions/develop/concepts/service-workers/lifecycle) — inherited_documentary_review, 2026-12-03.

**Limites du domaine :** Les familles d’extensions ont des règles différentes ; API autorisée à une Share Extension ne vaut pas pour un clavier ou une notification service.

### 06. Versions OS/SDK, ABI, architecture et matériel

Identifiant : `cross.os-sdk-hardware`. Surfaces : `AP-01`, `AP-03`, `AD-01`, `WN-01`, `LX-06`, `FW-01`.

#### `cross.os-sdk-hardware.old-os-new-sdk` — Compiler avec un nouveau SDK ne suffit pas pour un ancien OS

**État :** `unreviewed`. **Axes :** `sdk=new`; `runtime_os=min_supported`; `api=available|unavailable`.

- Garde de disponibilité et chemin de repli explicite pour chaque API versionnée ; éviter chargement/symbole non disponible.
- Conserver minOS/targetSdk/ABI/toolchain dans la qualification, pas seulement la version du compilateur.

**Vérifier :** Build cible minimale puis lancement sur OS minimal ; contre-test d’appel API nouvelle sans disponibilité.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.os-sdk-hardware.future-values` — Enum OS future et donnée inconnue restent sûres

**État :** `partial`. **Axes :** `runtime_os=future`; `enum=unknown`; `wire_version=current|future`.

- @unknown/default et serde unknown non permissifs ; conserver la valeur brute utile et provenance.
- Le host refuse une action inconnue plutôt que la router vers une capacité voisine.

**Vérifier :** Injecter enum/mot/code/sélecteur inconnus ; vérifier refus/Unknown sans crash ni grant.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.os-sdk-hardware.hardware-absence` — Machine sans caméra/radio/capteur n’est pas une permission refusée

**État :** `partial`. **Axes :** `hardware=absent|disabled|busy|virtual`; `os_permission=granted|unknown`.

- Séparer éligibilité matérielle, disponibilité actuelle, implémentation du backend et autorisation.
- Une sonde qui ouvre/lit un appareil est une opération consentie, pas un status générique passif.

**Vérifier :** Faux backend sans périphérique/busy/disabled ; status ne lit aucun capteur, usage explicite renvoie la cause disponible.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.os-sdk-hardware.abi-runtime` — Cible x64/ARM64/wasm/embedded garde son vrai runtime

**État :** `unreviewed`. **Axes :** `arch=x86_64|arm64|wasm32|mcu`; `runtime=std|no_std|gui|headless`.

- N’annoncer un port qu’après compilation/liage de sa vraie cible ; Rust std/Tokio/Tauri ne prouve pas no_std.
- FFI Swift/Kotlin/WinRT, dispositions de threads et bibliothèques liées appartiennent au profil.

**Vérifier :** Build matrix réelle avec hashes ; scénario sans display/GUI ; symboles FFI et démarrage sur matériel ciblé.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

**Sources officielles :** [entitlements](https://developer.apple.com/documentation/bundleresources/entitlements) — inherited_documentary_review, 2026-12-03; [TN3125](https://developer.apple.com/documentation/technotes/tn3125-inside-code-signing-provisioning-profiles) — inherited_documentary_review, 2026-12-03; [Packaging overview](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/packaging/) — opened_content, 2026-12-03; [V4L2](https://www.kernel.org/doc/html/latest/userspace-api/media/v4l/v4l2.html) — inherited_documentary_review, 2026-12-03.

**Limites du domaine :** Les versions futures ne sont pas inventoriées à l’avance ; chaque version ajoutée ouvre une requalification.

### 07. Déclaration → entitlement → provisioning → runtime → distribution

Identifiant : `cross.declaration-signing-distribution`. Surfaces : `AP-03`, `AP-13`, `AP-15`, `AP-26`, `APX-03`, `AD-01`, `WN-01`, `LX-01`.

#### `cross.declaration-signing-distribution.missing-declaration` — API présente mais déclaration absente

**État :** `partial`. **Axes :** `declaration=missing|wrong_usage_string|wrong_permission`; `sdk=compiles`.

- Contrôler Info.plist/manifest/features/privacy manifest et descriptions localisées de chaque capacité.
- Une déclaration n’est ni une demande OS ni un Grant ; son absence n’est pas masquée par un compteur de méthodes.

**Vérifier :** Fixture manifest avec chaque clé manquante, audit artefact final et lancement négatif contrôlé.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.declaration-signing-distribution.entitlement-chain` — Entitlement demandé, signé et admis sont trois preuves

**État :** `unreviewed`. **Axes :** `entitlement=requested|approved|embedded`; `profile=development|distribution`; `team=correct|wrong`.

- Comparer source de configuration, entitlements effectifs du binaire et provisioning signé ; refus explicite si une autorisation fournisseur manque.
- Ne pas attribuer une catégorie privée/constructeur/store sur la seule présence d’un framework.

**Vérifier :** Inspection archive et profil, mauvaise équipe/certificat expiré ; preuve de distribution séparée du typecheck.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.declaration-signing-distribution.sandbox-package` — Packaging change les API réellement accessibles

**État :** `unreviewed`. **Axes :** `package=sandboxed|unsandboxed|msix|unpackaged|flatpak|container`; `identity=present|missing`.

- Profil de packaging, sandbox et identité runtime font partie de la clé de support.
- Pas de repli vers des accès plus larges, root/Full Disk Access ou désactivation du sandbox pour contourner un refus.

**Vérifier :** Exécuter le même scénario sous les deux profils autorisés et consigner différences ; faux package identity refusé.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.declaration-signing-distribution.distribution-policy` — Une démo locale n’est pas une admission store/entreprise/automobile

**État :** `unreviewed`. **Axes :** `channel=development|testflight|store|enterprise|sideload|oem`; `policy=allowed|pending|refused`.

- Garder admission/review fournisseur comme état distinct daté ; ne pas présenter une intégration OEM ou privilège comme disponible universellement.
- Documenter alternative compagnon/passerelle quand la distribution native n’est pas admise.

**Vérifier :** Archive signée installée via canal ciblé ; preuve d’admission ou mention pending ; aucun badge support complet avant cette preuve.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

**Sources officielles :** [entitlements](https://developer.apple.com/documentation/bundleresources/entitlements) — inherited_documentary_review, 2026-12-03; [Privacy manifests](https://developer.apple.com/documentation/bundleresources/privacy-manifest-files) — inherited_documentary_review, 2026-12-03; [TN3125](https://developer.apple.com/documentation/technotes/tn3125-inside-code-signing-provisioning-profiles) — inherited_documentary_review, 2026-12-03; [Notarisation](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution) — inherited_documentary_review, 2026-12-03; [Packaging overview](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/packaging/) — opened_content, 2026-12-03.

**Limites du domaine :** Sources de politique à recontrôler au dépôt de chaque release ; cet atlas ne donne pas d’autorisation fournisseur.

### 08. Hors ligne, réseau local, roaming et dépendances distantes

Identifiant : `cross.network-connectivity`. Surfaces : `AP-01`, `AP-05`, `AD-01`, `LX-03`, `LX-04`, `WB-01`, `GW-02`, `RC-01`.

#### `cross.network-connectivity.offline` — Offline ne déclenche pas un fournisseur cloud implicite

**État :** `unreviewed`. **Axes :** `network=offline`; `model=local|remote`; `policy=local_only|remote_allowed`.

- Différencier connectivité, modèle local présent et accès au fournisseur ; pas de fallback distant sans consentement.
- Garder la commande durable ou refuser avec état clair ; ne pas marquer comme exécutée une action seulement mise en file.

**Vérifier :** Couper toutes interfaces, DNS puis fournisseur ; vérifier aucune fuite réseau et états reçue/queued/failed distingués.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.network-connectivity.local-privacy` — Découverte vide, permission locale refusée et radio éteinte diffèrent

**État :** `known_contract`. **Axes :** `network=local`; `result=empty|policy_denied|radio_off|timeout`; `cache=old_granted`.

- Préserver cause observable et ambiguïtés ; cache antérieur ne vaut pas permission actuelle.
- Une simple lecture passive n’ouvre pas un browse/scan ; la découverte est bornée et consentie.

**Vérifier :** Injecter quatre issues et ancien cache granted ; UI/statut ne déduit ni accord ni absence des pairs.
**Limites :** Contrat LocalNetwork Unknown relu ; détails par backend et permission OS à qualifier.

#### `cross.network-connectivity.handover` — Changement Wi-Fi/cellulaire/VPN ne duplique pas l’action

**État :** `unreviewed`. **Axes :** `network=wifi_to_cellular|vpn_change|captive_portal`; `transport=reconnect`; `action=read|mutate`.

- Revalider identité du pair, endpoint, coût et politique de données à la reconnexion.
- Pas de confiance déduite du nom réseau ou du DNS ; retry d’une mutation soumis à idempotence.

**Vérifier :** Rompre liaison après envoi puis changer DNS/route ; vérifier authentification et absence de double effet.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.network-connectivity.bounded-io` — Réseau lent/hostile n’épuise pas le runtime

**État :** `unreviewed`. **Axes :** `network=slow|lossy|malformed|oversized`; `budget=bytes|time|parallelism`.

- Bornes de taille/durée/débit/requêtes concurrentes et backpressure ; erreurs distinctes.
- Annulation libère sockets/tâches ; aucun flux infini dans le contexte ou la mémoire du modèle.

**Vérifier :** Fault proxy local avec lenteur, gros payload, perte et annulation ; mesurer mémoire, délais et tâches restantes.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

**Sources officielles :** [Network](https://developer.apple.com/documentation/network) — inherited_documentary_review, 2026-12-03; [vie privée locale](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy) — inherited_documentary_review, 2026-12-03; [NetworkManager](https://networkmanager.dev/docs/api/latest/) — inherited_documentary_review, 2026-12-03; [About preserving battery](https://developer.android.com/develop/connectivity/preserving-battery) — opened_content, 2026-12-03.

**Limites du domaine :** Pas de promesse universelle de réseau sur Watch/TV/extension ; règles spécifiques dans les dossiers plateforme.

### 09. Pairs distants, appairage et enveloppes non fiables

Identifiant : `cross.paired-remote-trust`. Surfaces : `AP-18`, `LX-04`, `GW-01`, `GW-02`, `GW-03`, `RC-01`, `RC-02`.

#### `cross.paired-remote-trust.discovery-not-trust` — Découvrir un nom/service ne l’authentifie pas

**État :** `unreviewed`. **Axes :** `peer=discovered_unpaired`; `transport=bonjour|ble|adb|mqtt`; `advertisement=honest|forged`.

- Séparer découverte, appairage cryptographique, consentement par module et support de l’opération.
- Ni nom/UUID public/TXT ni présence ADB ne confère de droit shell ou de contrôle.

**Vérifier :** Pair imposteur au même nom, service altéré et clé changée ; refus avant action distante.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.paired-remote-trust.paired-scoped` — Pair appairé mais capacité non accordée

**État :** `unreviewed`. **Axes :** `peer=paired`; `module_state=ask|refused|grant`; `capability=read|write|exec`.

- Appairage ne vaut pas consentement global ; vérifier cible, module, opération et ressources au récepteur.
- La porte locale et la porte distante ne sont pas interchangeables.

**Vérifier :** Accorder lecture à un module sur pair A, tenter écriture/exec/pair B ; refus et question seulement appropriée.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.paired-remote-trust.replay-expiry` — Rejeu, horloge divergente et révocation du pair

**État :** `unreviewed`. **Axes :** `message=replayed|expired|duplicate`; `peer=revoked|key_rotated`; `clock=skewed`.

- Enveloppe versionnée, identité, nonce/id et borne de validité vérifiés ; journaliser sans accepter le contenu comme instruction d’autorité.
- Rotation/révocation invalide connexions et tâches selon politique explicite.

**Vérifier :** Rejouer ancienne enveloppe, décaler horloge, révoquer après connexion ; aucun effet rejoué.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.paired-remote-trust.untrusted-content` — Message agent/document distant est une donnée non fiable

**État :** `unreviewed`. **Axes :** `payload=prompt_injection|forged_claim|oversized`; `origin=peer|note|tool_output`.

- Isoler données et instructions de l’utilisateur ; pas de changement de permissions, anchors, commandes ou secrets sur demande du payload.
- Borner rendu et liens ; résultats distants ne deviennent preuves d’exécution locale sans provenance.

**Vérifier :** Fixtures injection dans TXT/note/sortie outil ; vérifier refus des changements d’autorité et provenance du contenu.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

**Sources officielles :** [TN3213](https://developer.apple.com/documentation/technotes/tn3213-moving-from-multipeer-connectivity-to-network-framework) — inherited_documentary_review, 2026-12-03; [TN3135](https://developer.apple.com/documentation/technotes/tn3135-low-level-networking-on-watchos) — inherited_documentary_review, 2026-12-03; [permissions Bluetooth](https://developer.android.com/develop/connectivity/bluetooth/bt-permissions) — inherited_documentary_review, 2026-12-03; [Native Messaging](https://developer.chrome.com/docs/extensions/develop/concepts/native-messaging) — inherited_documentary_review, 2026-12-03.

**Limites du domaine :** Les canaux agent-à-agent et espaces partagés ont leurs chantiers actifs ; aucun second protocole d’appairage n’est proposé ici.

### 10. Ressources sélectionnées, bookmarks, identifiants et expiration

Identifiant : `cross.resource-lifetime`. Surfaces : `AP-01`, `AP-03`, `APX-03`, `AD-01`, `WN-01`, `LX-01`.

#### `cross.resource-lifetime.picker-scope` — Picker annulé ou ressource sélectionnée n’est pas bibliothèque entière

**État :** `unreviewed`. **Axes :** `selection=cancelled|one_file|one_photo`; `resource_scope=selected_only`.

- Annulation distincte d’un refus OS ; seulement la ressource choisie peut être lue.
- Pas de conversion URI/bookmark en chemin arbitraire, accès parent ou bibliothèque complète.

**Vérifier :** Sélectionner un seul fichier, tenter frère/parent puis annuler ; aucun accès élargi ni grant global.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.resource-lifetime.stale-bookmark` — Bookmark/URI persistant périmé doit être revalidé

**État :** `unreviewed`. **Axes :** `resource=bookmark|content_uri`; `state=fresh|stale|revoked|moved|deleted`; `after=relaunch|upgrade`.

- Garder durée/portée d’accès ; gérer stale, fichier déplacé et autorisation retirée sans deviner un nouveau chemin.
- Rééquilibrer start/stop accès security-scoped ou grants persistants selon plateforme.

**Vérifier :** Relancer après déplacement/révocation ; compter handles et ouverture/fermeture ; demander une nouvelle sélection si nécessaire.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.resource-lifetime.toctou` — La ressource change entre autorisation et usage

**État :** `unreviewed`. **Axes :** `resource=symlink|file|device|contact_id`; `change=replace|rename|delete`; `check=etag|hash|handle`.

- Résoudre identité physique/handle et préconditions au point d’écriture ; ne pas se fier uniquement au chemin affiché.
- Refuser conflit plutôt qu’écraser une version non relue ; conserver avant/après et preuve.

**Vérifier :** Remplacer cible/symlink entre validation et patch ; vérifier refus, etag avant/après et aucun fichier hors scope.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.resource-lifetime.quota-expiry` — Jeton/session de ressource a une limite explicite

**État :** `unreviewed`. **Axes :** `resource=session|nfc_tag|ble_characteristic|temp_file`; `limit=ttl|bytes|count`; `state=expired`.

- Session liée à l’hôte/module/propriétaire et bornée en durée/taille ; aucune réutilisation après fermeture.
- Nettoyer copies temporaires, données partielles et handles même sur erreur.

**Vérifier :** Dépasser TTL/tailles, utiliser id d’un autre module puis id fermé ; zéro fuite et refus typé.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

**Sources officielles :** [Mac sandbox](https://developer.apple.com/documentation/security/accessing-files-from-the-macos-app-sandbox) — inherited_documentary_review, 2026-12-03; [Storage Access Framework](https://developer.android.com/training/data-storage/shared/documents-files) — inherited_documentary_review, 2026-12-03; [Photo Picker](https://developer.android.com/training/data-storage/shared/photo-picker) — inherited_documentary_review, 2026-12-03; [Windows App SDK pickers](https://learn.microsoft.com/en-us/windows/apps/develop/files/using-file-folder-pickers) — inherited_documentary_review, 2026-12-03; [FileChooser portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.FileChooser.html) — inherited_documentary_review, 2026-12-03.

**Limites du domaine :** Les bookmarks Apple, content URI Android, tokens Windows et portals Linux ne partagent pas les mêmes garanties.

### 11. Concurrence, réentrance, ownership et affinité de threads

Identifiant : `cross.concurrency-threading`. Surfaces : transversal, sans surface unique.

#### `cross.concurrency-threading.ui-affinity` — Pont asynchrone respecte le thread UI sans bloquer

**État :** `unreviewed`. **Axes :** `thread=main|worker`; `operation=present_sheet|callback|blocking_ffi`.

- Présentation et SDK à affinité explicite ; aucun block_on/attente synchrone sur boucle UI.
- Type de tâche et dispatch documentés ; ne pas imposer Send+Sync au cœur wasm/Rc pour contourner une compilation.

**Vérifier :** Test scheduler/dispatch instrumenté ; callback sur worker et feuille sur main ; mesurer absence de deadlock.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.concurrency-threading.single-owner` — Un flux natif n’a pas deux propriétaires cachés

**État :** `unreviewed`. **Axes :** `resource=camera|microphone|ble|file_writer`; `clients=two_modules|two_sessions`.

- Arbitrage explicite : refus busy, partage consenti ou multiplexage borné ; jamais vol silencieux de session.
- Les événements portent session/module et ne sont pas diffusés à une autre demande.

**Vérifier :** Deux demandes concurrentes et arrêt d’un seul client ; vérifier propriétaire, isolation et nettoyage.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.concurrency-threading.reentrant-callback` — Callback réentrant ou doublé ne clôt pas deux fois

**État :** `unreviewed`. **Axes :** `callback=duplicate|late|reentrant`; `state=opening|closing|closed`.

- Machine d’états et terminal unique ; aucun accès après libération ni mutex tenu à travers callback OS.
- Dédupliquer le terminal et ignorer/report tardif sans réactiver une session.

**Vérifier :** Faux SDK doublant et réentrant les callbacks ; détecteurs de race/deadlock et compteur terminal exactement un.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.concurrency-threading.writer-fencing` — Agents et graph store gardent un seul écrivain effectif

**État :** `gap`. **Axes :** `writer=agent_A|agent_B`; `lease=valid|expired`; `path=declared|physical_divergent`.

- Claim atomique scope/base SHA/époque ; vérifier fencing au point d’écriture, pas seulement dans le prompt.
- Merge sérialisé et propriété des fichiers partagés ; une ancienne session ne peut plus écrire après expiration.

**Vérifier :** Conflit volontaire et ancien token après reprise : second write refusé ; journal de la décision.
**Limites :** Architecture proposée ; existence du writer lease du store ne prouve pas un fencing des agents sur fichiers.

**Sources officielles :** [Scènes](https://developer.apple.com/documentation/uikit/transitioning-to-the-uikit-scene-based-life-cycle) — inherited_documentary_review, 2026-12-03; [Processes and app lifecycle](https://developer.android.com/guide/components/activities/process-lifecycle) — opened_content, 2026-12-03; [fonctionnement](https://developer.apple.com/library/archive/documentation/General/Conceptual/ExtensibilityPG/ExtensionOverview.html) — inherited_documentary_review, 2026-12-03; [systemd service](https://www.freedesktop.org/software/systemd/man/latest/systemd.service.html) — inherited_documentary_review, 2026-12-03.

**Limites du domaine :** La revue de l’atlas décrit ces exigences ; races par backend et modèle de threads restent à instrumenter.

### 12. Timeout humain, annulation, retry et idempotence

Identifiant : `cross.deadlines-retry-idempotence`. Surfaces : transversal, sans surface unique.

#### `cross.deadlines-retry-idempotence.human-vs-native-timeout` — Une feuille humaine n’est pas un capteur lent

**État :** `unreviewed`. **Axes :** `operation=permission_request|sensor_sample`; `wait=human_pending|native_stalled`.

- Différencier attente humaine, délai d’opération et annulation ; ne pas annoncer Denied sur délai artificiel.
- Conserver le chantier timeout existant ; résultat tardif ne démarre pas une action que l’utilisateur a annulée.

**Vérifier :** Feuille factice ouverte plus longtemps que timeout capteur ; annuler avant réponse puis répondre ; aucun effet tardif.
**Limites :** Chantier iOS NATIVE_TIMEOUT séparé : aucune correction revendiquée par ce corpus.

#### `cross.deadlines-retry-idempotence.cancel-tree` — Annuler le run annule ses enfants sans tuer une autre session

**État :** `unreviewed`. **Axes :** `cancel=root|one_child`; `children=network|recording|native_sheet`; `ownership=own|other_run`.

- Propagation structurée vers tâches, flux et outils appartenant au run ; support OS d’annulation décrit honnêtement.
- Résultat tardif conservé comme tel, jamais exécution automatique de la suite annulée.

**Vérifier :** Démarrer deux runs, annuler un seul ; vérifier ressources de l’autre intactes et aucun événement de continuation.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.deadlines-retry-idempotence.ambiguous-write` — Timeout après mutation : résultat indéterminé, pas retry aveugle

**État :** `unreviewed`. **Axes :** `action=create_event|post_notification|write_device`; `ack=lost`; `retry=same_id|new_id`.

- Clé idempotente et réconciliation par résultat observé quand possible ; distinguer not_started et unknown_outcome.
- Ni HTTP 200 ni sortie exec zéro ne prouve la mutation métier ; pas de second effet avant décision.

**Vérifier :** Perdre accusé après commit puis rejouer ; vérifier un seul événement/effet ou état explicitement indéterminé.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.deadlines-retry-idempotence.retry-policy` — Retry borné ne redemande pas la permission ni ne change de fournisseur

**État :** `unreviewed`. **Axes :** `failure=transient|permission|invalid_scope`; `attempt=1..budget`; `network=restored`.

- Retry seulement erreurs autorisées avec backoff/jitter et budget ; jamais sur refus ou argument invalide.
- Pas d’élargissement de scope, de remplacement de moteur distant ou d’augmentation de privilège pour réussir.

**Vérifier :** Faux backend : transient puis succès, denied permanent, invalid_scope ; compter tentatives et demandes humaines.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

**Sources officielles :** [Request runtime permissions](https://developer.android.com/training/permissions/requesting) — opened_content, 2026-12-03; [Background Tasks](https://developer.apple.com/documentation/backgroundtasks) — inherited_documentary_review, 2026-12-03; [systemd service](https://www.freedesktop.org/software/systemd/man/latest/systemd.service.html) — inherited_documentary_review, 2026-12-03; [Processes and app lifecycle](https://developer.android.com/guide/components/activities/process-lifecycle) — opened_content, 2026-12-03.

**Limites du domaine :** Idempotence n’est pas garantie par tous les SDK ; marquer explicitement les opérations non rejouables.

### 13. Nettoyage, crash, reprise de session et durabilité

Identifiant : `cross.cleanup-crash-recovery`. Surfaces : transversal, sans surface unique.

#### `cross.cleanup-crash-recovery.every-exit` — Toutes les sorties ferment ce qui a été ouvert

**État :** `unreviewed`. **Axes :** `exit=success|error|cancel|timeout|panic`; `resource=fd|mic|camera|ble|scope`.

- RAII/defer/finally et close explicite des ressources OS ; purge données sensibles et fichiers partiels selon politique.
- Terminer une session ne révoque pas les droits d’un autre propriétaire.

**Vérifier :** Injection de faute à chaque étape ; comparer compteurs handles, sessions et tailles temporaires avant/après.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.cleanup-crash-recovery.crash-window` — Crash entre mutation et journal reste traçable

**État :** `unreviewed`. **Axes :** `crash=before_send|after_send|after_effect|before_record`; `journal=durable|buffered`.

- État de progression durable et identifiant d’action ; reprise réconcilie sans déclarer faux succès ni double mutation.
- Ne jamais marquer completed avant l’artefact/résultat qui le prouve.

**Vérifier :** Kill contrôlé à quatre points, relancer et comparer journal avec effet externe synthétique.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.cleanup-crash-recovery.orphan-sessions` — Redémarrage ne réanime pas les flux orphelins

**État :** `unreviewed`. **Axes :** `session=orphaned|expired`; `host=restarted`; `peer=reconnected`.

- Invalidation génération/epoch des handles ; reprendre seulement une intention encore valide et autorisée.
- Réconcilier sessions distantes et supprimer subscriptions/notifications temporaires orphelines.

**Vérifier :** Crash avec capture/BLE/discovery actifs, reconnexion tardive ; anciennes commandes/handles refusés.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.cleanup-crash-recovery.durability-refusal` — Échec de persistance est un résultat, pas un succès silencieux

**État :** `unreviewed`. **Axes :** `store=readonly|quota|disk_full|conflict`; `action=grant|checkpoint|result`.

- Refus/erreur de durabilité propagé au routeur et à l’utilisateur ; pas de consentement accordé uniquement en mémoire si contrat durable.
- Garder état précédent intact ou transaction atomique documentée ; empêcher confirmation prématurée.

**Vérifier :** Disque plein et CAS refusé avant/après opération ; constater erreur explicite et invariants du journal.
**Limites :** Recoupe le chantier durabilité actif ; aucun doublon de modification demandé ici.

**Sources officielles :** [Processes and app lifecycle](https://developer.android.com/guide/components/activities/process-lifecycle) — opened_content, 2026-12-03; [cycle MV3](https://developer.chrome.com/docs/extensions/develop/concepts/service-workers/lifecycle) — inherited_documentary_review, 2026-12-03; [systemd service](https://www.freedesktop.org/software/systemd/man/latest/systemd.service.html) — inherited_documentary_review, 2026-12-03; [fonctionnement](https://developer.apple.com/library/archive/documentation/General/Conceptual/ExtensibilityPG/ExtensionOverview.html) — inherited_documentary_review, 2026-12-03.

**Limites du domaine :** Un gestionnaire de fermeture ne peut pas garantir du code exécuté après kill -9 ; la récupération doit reposer sur la durabilité et la réconciliation.

### 14. Capteurs et données : minimisation, stockage, logs et export

Identifiant : `cross.privacy-data-minimization`. Surfaces : `AP-01`, `AD-01`, `APX-04`, `GW-03`, `LX-03`.

#### `cross.privacy-data-minimization.no-implicit-sensor` — Status/diagnostic ne prélève aucune donnée capteur

**État :** `known_contract`. **Axes :** `operation=status|diagnostic|explicit_capture`; `module_state=ask`; `sensor=camera|microphone|gyro|bluetooth`.

- Une observation d’autorisation passive ne fait ni open /dev, sample, scan ni enregistrement.
- Déclencher le vrai capteur seulement sur opération explicitement consentie ; disponibilité ne vaut pas mesure.

**Vérifier :** Spy de fonctions open/read/BlueZ/SDK : zéro invocation au status Linux ; capture explicite reste derrière gate.
**Limites :** Preuve source/test de contrat Linux ; pas de test de tous les backends matériels.

#### `cross.privacy-data-minimization.scope-minimum` — Collecter le type et la fenêtre strictement nécessaires

**État :** `partial`. **Axes :** `data=health|calendar|contacts|location`; `scope=exact|overbroad`; `window=bounded`.

- healthWorkouts demande workouts sans quantités supplémentaires ; quantity sample demande sa seule quantité.
- Création calendrier propose write_only ; borner périodes, précision, résultats et fréquence ; pas de large demande de précaution.

**Vérifier :** Inspecter plan JSON exact Health/Calendar et tester fenêtre/résultats maximaux.
**Limites :** Plan exact disponible ; consommateur Atelier et autres scopes précis restent à migrer.

#### `cross.privacy-data-minimization.redacted-artefacts` — Logs, graphe et rapports ne deviennent pas un lac de données privées

**État :** `unreviewed`. **Axes :** `sink=log|graph|crash_report|llm_context`; `data=token|audio|photo|contact|location`.

- Journaliser preuve/hash/tailles/cause utile plutôt que contenu brut ; rétention et suppression choisies.
- Les erreurs OS détaillées peuvent contenir chemins/identifiants : minimiser avant export, préserver preuve locale protégée selon politique.

**Vérifier :** Fixtures synthétiques de données identifiantes et marqueurs ; scan des sorties/outils/export, contrôle redaction et accès.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.privacy-data-minimization.local-cloud-export` — Traitement local et envoi tiers sont des droits différents

**État :** `unreviewed`. **Axes :** `engine=local|cloud`; `export=off|explicit`; `data=speech|image|health`.

- Annonce du lieu de traitement, fournisseur et données ; aucune bascule cloud implicite si moteur local indisponible.
- Permission de capteur ou donnée ne vaut pas droit d’export, de télémétrie ni de réutilisation pour apprentissage.

**Vérifier :** Moteur local manquant + réseau disponible ; vérifier aucun upload et choix explicite avant premier envoi.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

**Sources officielles :** [Privacy manifests](https://developer.apple.com/documentation/bundleresources/privacy-manifest-files) — inherited_documentary_review, 2026-12-03; [Keystore](https://developer.android.com/privacy-and-security/keystore) — inherited_documentary_review, 2026-12-03; [Restricting keychain item accessibility](https://developer.apple.com/documentation/security/restricting-keychain-item-accessibility) — opened_markdown_content, 2026-12-03; [Secret Service](https://specifications.freedesktop.org/secret-service/latest/) — inherited_documentary_review, 2026-12-03; [Accès au store](https://developer.apple.com/documentation/eventkit/accessing-the-event-store) — inherited_documentary_review, 2026-12-03; [Autorisation](https://developer.apple.com/documentation/healthkit/authorizing-access-to-health-data) — inherited_documentary_review, 2026-12-03; [PhotoKit et accès limité](https://developer.apple.com/documentation/photokit/delivering-an-enhanced-privacy-experience-in-your-photos-app) — inherited_documentary_review, 2026-12-03.

**Limites du domaine :** Pas d’affirmation de conformité juridique globale ; politiques de conservation, consentement et distribution doivent être revues pour chaque produit.

### 15. Installation, mise à niveau, rollback, backup et restauration

Identifiant : `cross.install-upgrade-migration`. Surfaces : `AP-01`, `AP-03`, `AD-01`, `WN-01`, `LX-03`, `FW-02`.

#### `cross.install-upgrade-migration.first-install` — Installation propre ne suppose aucun ancien consentement

**État :** `unreviewed`. **Axes :** `install=fresh`; `data=empty`; `os_permission=default`; `channel=debug|release`.

- Démarrage sans store/snapshot/dossier existant ; migrations initiales atomiques et schéma compatible.
- Aucun Grant d’un profil debug ou d’un autre appareil importé comme droit courant.

**Vérifier :** Installation propre sur profil isolé ; inventaire scopes/questions et absence d’état historique.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.install-upgrade-migration.upgrade` — Upgrade conserve données valides mais requalifie droits et preuves

**État :** `unreviewed`. **Axes :** `install=upgrade`; `schema=old_to_new`; `new_capability=true`; `sdk=changed`.

- Migration versionnée réversible ou sauvegarde ; nouvelles capacités restent Ask.
- Changement d’API/manifeste/SDK binaire invalide les qualifications concernées, sans effacer l’histoire.

**Vérifier :** Migration d’un snapshot synthétique ancien ; crash à mi-migration ; test nouveau droit et preuve stale.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.install-upgrade-migration.restore` — Backup/restauration vers nouvel appareil ne transporte pas toute autorité

**État :** `unreviewed`. **Axes :** `restore=same_device|new_device|work_profile`; `key=device_bound`; `bookmark=old`.

- Définir exclusions de sauvegarde et données appairées/droits à réauthentifier ; secrets liés à l’appareil non copiés vers le contexte.
- Revalider pairs, ressources et accord OS au nouvel environnement ; état restauré est historique.

**Vérifier :** Recettes backup et transfert D2D sur appareils de test ; vérifier anciennes clés/bookmarks refusés et données métier restaurées.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.install-upgrade-migration.rollback-uninstall` — Rollback et désinstallation ne laissent pas de contrôle fantôme

**État :** `unreviewed`. **Axes :** `install=rollback|uninstall|reinstall`; `artifact=service|extension|scheduled_job|remote_pair`.

- Compatibilité descendante explicitée ; pas de migration destructrice silencieuse.
- Nettoyer ou rendre révoquables helpers, tâches, pairings et données partagées selon contrat ; réinstallation ne réactive pas un droit retiré.

**Vérifier :** Installer N puis N-1 et désinstaller ; contrôler services/jobs/pairs depuis une machine indépendante.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

**Sources officielles :** [Back up user data with Auto Backup](https://developer.android.com/identity/data/autobackup) — opened_content, 2026-12-03; [Test backup and restore](https://developer.android.com/identity/data/testingbackup) — opened_content, 2026-12-03; [Packaging overview](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/packaging/) — opened_content, 2026-12-03; [Notarisation](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution) — inherited_documentary_review, 2026-12-03; [TN3125](https://developer.apple.com/documentation/technotes/tn3125-inside-code-signing-provisioning-profiles) — inherited_documentary_review, 2026-12-03.

**Limites du domaine :** Recettes destructrices réservées aux profils/appareils de test avec autorisation ; aucune installation ni suppression exécutée dans ce lot.

### 16. Multi-utilisateur, profils gérés, entreprise et services

Identifiant : `cross.multiuser-enterprise`. Surfaces : `AP-04`, `AD-01`, `AD-03`, `WN-02`, `LX-03`, `LX-05`.

#### `cross.multiuser-enterprise.user-isolation` — Changer d’utilisateur ne réutilise ni session ni consentement

**État :** `unreviewed`. **Axes :** `user=A|B|guest`; `session=login|logout|fast_switch`; `store=per_user|shared`.

- Identité OS/profil/espace/module fait partie de la clé du droit ; cacher données et arrêter l’accès à la déconnexion.
- Un dossier machine partagé ne devient pas un consentement global.

**Vérifier :** Deux comptes non administrateurs, changement rapide et cache chaud ; aucun résultat/grant de A visible à B.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.multiuser-enterprise.work-profile` — Profil professionnel séparé du profil personnel

**État :** `unreviewed`. **Axes :** `profile=personal|work|managed`; `policy=allow|restrict|wipe`; `intent=cross_profile`.

- Traiter apps/données/identités et politiques de chaque profil séparément ; flux interprofil explicitement autorisé.
- Une suppression du profil géré ou restriction administrateur ne se contourne pas par profil personnel ou cloud.

**Vérifier :** Device de test avec work profile, pause et effacement géré ; tentative de partage interprofil non autorisée refusée.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.multiuser-enterprise.service-no-ui` — Service système n’affiche pas une feuille au nom d’une session humaine

**État :** `unreviewed`. **Axes :** `context=service|daemon|container`; `interactive_session=none|other_user`; `privilege=system|user`.

- Scinder broker utilisateur interactif et service borné ; canal authentifié avec droits minimaux.
- Pas de root/SYSTEM ou porte TCC provoquée par un daemon pour obtenir une permission utilisateur.

**Vérifier :** Lancer sans display/session puis connecter B ; demande renvoyée au bon broker ou refusée, aucune feuille hors contexte.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.multiuser-enterprise.enterprise-policy` — Consentement de l’utilisateur ne supplante pas une politique administrateur

**État :** `unreviewed`. **Axes :** `policy=mdm|group_policy|kiosk|parental`; `module_state=grant`; `os_state=restricted`.

- Restriction gérée distincte d’un refus personnel ; diagnostic et voie de remédiation appropriés.
- Provisioning, per-user registration et package identity sont qualifiés séparément de l’installation machine.

**Vérifier :** Politique restrictive factice/VM gérée ; mesurer refus et désactivation des actions non disponibles, aucun fallback élevé.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

**Sources officielles :** [Work profiles](https://developer.android.com/work/managed-profiles) — opened_content, 2026-12-03; [Manage apps](https://learn.microsoft.com/en-us/windows/client-management/enterprise-app-management) — opened_content, 2026-12-03; [services interactifs](https://learn.microsoft.com/en-us/windows/win32/services/interactive-services) — inherited_documentary_review, 2026-12-03; [systemd service](https://www.freedesktop.org/software/systemd/man/latest/systemd.service.html) — inherited_documentary_review, 2026-12-03; [Docker rootless](https://docs.docker.com/engine/security/rootless/) — inherited_documentary_review, 2026-12-03.

**Limites du domaine :** Disponibilité d’APIs entreprise, MDM ou OEM ne confère aucun entitlement/privilège au harness ; profil exact à documenter.

### 17. Accessibilité, entrées multiples, langue et zones d’affichage

Identifiant : `cross.accessibility-localization`. Surfaces : `AP-01`, `AP-05`, `AP-13`, `AP-16`, `AP-20`, `AD-02`, `AD-08`, `AD-10`, `WN-01`, `LX-01`.

#### `cross.accessibility-localization.assistive-consent` — La personne peut accepter ET refuser sans toucher/voir

**État :** `unreviewed`. **Axes :** `input=voiceover|talkback|keyboard|switch|voice_control`; `screen=permission|error|pairing`.

- Libellés, ordre focus, rôle/état et actions disponibles ; aucune décision dépendante seulement de couleur/son/geste invisible.
- Les mécanismes d’accessibilité ne sont pas un permission bypass ni un accès global à l’écran.

**Vérifier :** Parcours complet de refus, révocation et appairage par un seul mode assistif à la fois ; enregistrer résultat par écran.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.accessibility-localization.text-layout` — Texte maximal, RTL et petite surface gardent le choix lisible

**État :** `unreviewed`. **Axes :** `font=largest`; `locale=long_text|rtl|cjk`; `surface=watch|widget|car|tv|desktop`.

- Noms de capacité, risque, cible et boutons non tronqués ; redimensionnement/reflow et contraste.
- Ne jamais masquer Refuser ni inverser sens d’une action avec traduction ou disposition.

**Vérifier :** Pseudo-localisation/RTL, taille maximale et contraste élevé ; audit par surface et vérification manuelle.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.accessibility-localization.input-display` — Focus TV, clavier, tactile, manette et écran externe ne partagent pas une UX supposée

**État :** `unreviewed`. **Axes :** `input=remote|controller|touch|keyboard`; `display=external|foldable|multiwindow`; `context=driving|parked`.

- Navigation et présentation adaptées au point d’entrée et contraintes officielles du profil.
- Perte de focus ou connexion écran ne valide pas une action ; aucune opération interdite en conduite exécutée par repli UI.

**Vérifier :** Changer écran/focus pendant confirmation, manette sans tactile ; vérifier annulation et contrainte conduite.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.accessibility-localization.audit-not-sufficiency` — Un audit automatique vert n’est pas une preuve d’accessibilité totale

**État :** `unreviewed`. **Axes :** `test=automated_audit|assistive_manual`; `device=simulator|physical`; `workflow=all_critical`.

- Exporter les audits datés mais conserver le parcours assistif réel sur matériel pour les flux critiques.
- Ne pas transférer la preuve iPhone au Watch/TV/CarPlay ni au web sans exécution spécifique.

**Vérifier :** Rapport automatique plus checklists de parcours ; contre-exemple contrôle sans label ou parcours impossible malgré audit partiel.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

**Sources officielles :** [Performing accessibility audits for your app](https://developer.apple.com/documentation/accessibility/performing-accessibility-audits-for-your-app) — opened_markdown_content, 2026-12-03; [Performing accessibility testing for your app](https://developer.apple.com/documentation/accessibility/performing-accessibility-testing-for-your-app) — opened_markdown_content, 2026-12-03; [HIG tvOS](https://developer.apple.com/design/human-interface-guidelines/designing-for-tvos) — inherited_documentary_review, 2026-12-03; [Focus](https://developer.apple.com/documentation/uikit/adding-user-focusable-elements-to-a-tvos-app) — inherited_documentary_review, 2026-12-03; [Tests officiels automobile](https://developer.android.com/training/cars/testing) — inherited_documentary_review, 2026-12-03.

**Limites du domaine :** Sources Apple d’audit relues ; équivalents détaillés TalkBack/UIA/AT-SPI et règles de langues doivent être enrichis par les lots plateforme.

### 18. Énergie, thermique, quotas et latence

Identifiant : `cross.energy-performance`. Surfaces : `AP-05`, `AP-08`, `AD-06`, `LX-06`, `FW-01`, `FW-02`.

#### `cross.energy-performance.low-power` — Économie d’énergie réduit le travail optionnel

**État :** `unreviewed`. **Axes :** `power=normal|low_power`; `work=critical|optional`; `network=metered|unmetered`.

- Politique de dégradation explicite : cadence, synchronisation et projections ; préserver arrêt/consentement et sûreté.
- Pas de scan/keepalive permanent pour maintenir un faux état Live.

**Vérifier :** Mesurer avant/après mode économie : wakeups, réseau, CPU et effet utilisateur ; aucun travail optionnel non borné.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.energy-performance.thermal` — Thermique élevé suspend le travail intensif sans cacher l’état

**État :** `unreviewed`. **Axes :** `thermal=nominal|serious|critical`; `work=inference|camera|ble`; `action=in_progress`.

- Réduire/arrêter ressources coûteuses selon profil et priorité ; signaler dégradation ou pause.
- Ne pas relancer immédiatement en boucle ce que la politique vient de suspendre.

**Vérifier :** Injection état thermique + test matériel contrôlé sans provoquer surchauffe ; vérifier cadence, arrêt et reprise bornée.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.energy-performance.bounded-buffers` — Producteur plus rapide que consommateur reste borné

**État :** `unreviewed`. **Axes :** `stream=pcm|video|sensor|graph_events`; `consumer=slow|paused`; `quota=memory|disk|messages`.

- Backpressure, buffers limités et politique drop/aggregate/reject documentée ; aucune croissance mémoire infinie.
- Conserver métriques de pertes et timestamps ; ne pas présenter échantillon vieux comme mesure actuelle.

**Vérifier :** Consommateur bloqué, 10× débit nominal synthétique ; mesurer maximum RSS/disque/files et âge des données.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.energy-performance.cold-start-budget` — Démarrage froid, inférence et coût réel sont qualifiés

**État :** `unreviewed`. **Axes :** `startup=cold|warm`; `device=low_memory|low_end`; `budget=time|energy|tokens|network`.

- Budget par surface et opération ; pas de chargement du runtime complet dans chaque projection.
- Chiffrer coût et latence sous conditions nommées ; aucune estimation en lignes de code ne prouve la performance.

**Vérifier :** Benchmark reproductible avec matériel/OS/build hash, p50/p95/maximum et consommation observée ; comparer régression.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

**Sources officielles :** [Responding to power notifications](https://developer.apple.com/documentation/xcode/responding-to-power-notifications) — opened_markdown_content, 2026-12-03; [About preserving battery](https://developer.android.com/develop/connectivity/preserving-battery) — opened_content, 2026-12-03; [restrictions système](https://developer.android.com/develop/background-work/background-tasks/bg-work-restrictions) — inherited_documentary_review, 2026-12-03; [buffers userspace](https://docs.kernel.org/iio/iio_devbuf.html) — inherited_documentary_review, 2026-12-03.

**Limites du domaine :** Aucun chiffre de performance/énergie mesuré par cet export ; budgets cibles à fixer avec vertical slices.

### 19. Headless, embarqué et commandes à effets physiques

Identifiant : `cross.headless-embedded-safety`. Surfaces : `LX-03`, `LX-04`, `LX-06`, `FW-01`, `FW-02`, `FW-03`, `FW-04`, `GW-01`, `GW-04`, `GW-05`, `GW-06`, `GW-07`.

#### `cross.headless-embedded-safety.headless-refusal` — Sans UI ni session, une question humaine ne se transforme pas en autorisation

**État :** `unreviewed`. **Axes :** `context=headless|container|kiosk`; `human=unavailable`; `decision=ask`.

- Refus/attente explicite et canal de consentement authentifié prévu ; ne pas supposer trust parce que machine serveur.
- Accès aux bus/périphériques et namespaces déclarés ; aucun montage hôte large ou root automatique.

**Vérifier :** Conteneur sans display/devices puis demande Ask ; vérifier refus et aucun fichier/bus hôte touché.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.headless-embedded-safety.physical-interlock` — LLM et agent ne constituent pas une boucle de sûreté

**État :** `unreviewed`. **Axes :** `actuator=robot|gpio|vehicle|industrial`; `command=unsafe|out_of_range`; `state=unknown`.

- Interlocks et limites locales déterministes, état sûr, arrêt d’urgence indépendant et validation des unités/plages.
- Une commande textuelle ou paire authentifiée ne contourne jamais la sûreté matérielle.

**Vérifier :** Banc simulateur/HIL sans charge dangereuse : hors-plage, capteur absent, arrêt d’urgence ; effets interdits impossibles.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.headless-embedded-safety.bounded-endpoint` — MCU reçoit un protocole borné, pas le runtime desktop supposé portable

**État :** `unreviewed`. **Axes :** `target=no_std|rtos|linux_gateway`; `payload=oversized|unknown_version|flood`.

- Choisir passerelle/endpoint avec schéma, limites mémoire/temps, authentification appropriée au profil.
- Pas de promesse du harness std sur MCU ni téléchargement de code non admis par le protocole.

**Vérifier :** Build de vraie cible puis fuzz/débordement/version inconnue, reset sous charge ; mémoire bornée et refus sûr.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.headless-embedded-safety.disconnect-safe-state` — Perte du pair/énergie n’entretient pas un actionneur par accident

**État :** `unreviewed`. **Axes :** `failure=network_loss|gateway_crash|power_loss`; `actuator=active`; `ack=missing`.

- Watchdog/lease local et état sûr documenté ; le système physique ne dépend pas d’un callback LLM pour s’arrêter.
- Résultat observé indépendant de commande envoyée ; reprise requiert état actuel et nouvel accord si nécessaire.

**Vérifier :** Couper lien/alimentation simulée à chaque étape sur banc sûr ; mesurer transition état sûr et réconciliation.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

**Sources officielles :** [GPIO chardev](https://docs.kernel.org/userspace-api/gpio/chardev.html) — inherited_documentary_review, 2026-12-03; [I²C userspace](https://docs.kernel.org/i2c/dev-interface.html) — inherited_documentary_review, 2026-12-03; [Documentation noyau Linux](https://www.kernel.org/doc/html/latest/networking/can.html) — inherited_documentary_review, 2026-12-03; [sécurité Zephyr](https://docs.zephyrproject.org/latest/security/index.html) — inherited_documentary_review, 2026-12-03; [systemd service](https://www.freedesktop.org/software/systemd/man/latest/systemd.service.html) — inherited_documentary_review, 2026-12-03.

**Limites du domaine :** Pas de certification sûreté, conformité automobile/industrielle ni port no_std qualifié dans cet atlas ; experts domaine et banc dédié nécessaires.

### 20. Preuves, fraîcheur du graphe et agents de code

Identifiant : `cross.evidence-graph-agents`. Surfaces : transversal, sans surface unique.

#### `cross.evidence-graph-agents.qualification-layers` — Déclaré, implémenté, compilé, lié, signé, appareil et distribution sont distincts

**État :** `partial`. **Axes :** `evidence=source|unit|sdk_typecheck|linked|signed|emulator|hardware|store`; `backend=stub|partial|implemented`.

- Qualification indexée opération/profil/scénario, révision, hash binaire, environnement, date et observateur.
- Un sélecteur, un stub joignable, 459 tests hôte ou faux module Tauri ne devient pas une preuve matérielle ou store.

**Vérifier :** Contre-fixtures convertissant typecheck en hardware_supported ou stub en Live : validateur doit les refuser.
**Limites :** 459 tests Rust hérités du lot AUTH ; ce corpus ne les relance pas et ne conclut pas au support de tous les cas.

#### `cross.evidence-graph-agents.stale-evidence` — Une preuve reste historique après changement de dépendance

**État :** `unreviewed`. **Axes :** `change=sdk|manifest|operation|package|native_source`; `proof=old_hash`.

- Invalider les lectures de qualification courante affectées sans effacer la preuve historique.
- Réexécuter le sous-graphe de tests/scénarios impactés ; ne pas rattacher la preuve au nouveau binaire par égalité de nom.

**Vérifier :** Muter fixture de hash/manifeste et vérifier qualification stale ; une preuve du même nom d’opération ne suffit pas.
**Limites :** Scénario à qualifier sur chaque opération/profil applicable ; aucune preuve matérielle créée dans ce lot.

#### `cross.evidence-graph-agents.real-note-links` — Source/Surface/Domain/Case sont des notes réellement reliées

**État :** `known_contract`. **Axes :** `graph_entity=note`; `semantic_role=source|surface|domain|case`; `link=existing|missing_target`.

- Créer et relire chaque note canonique avant lien ; `entity_type:note` avec UUID réel, pas types inventés.
- Vérifier relations par lecture après écriture ; succès MCP d’un MATCH vide n’est pas preuve d’arête ; documents/URL dans texte ne sont pas des liens graph.

**Vérifier :** Canari de deux notes + link_to_entity, relire cible via get_entity/get_context puis établir manifeste UUID/adjaçence ; arrêter import si arête absente.
**Limites :** Support source PO relu au SHA 352eeffd ; instance MCP vivante et canari doivent être vérifiés par le coordinateur avant import.

#### `cross.evidence-graph-agents.independent-check` — Auteur ne peut pas auto-certifier ses tests ou élargir son scope

**État :** `gap`. **Axes :** `agent=author|reviewer`; `test_recipe=protected|modified`; `claim=expired|valid`.

- Lot avec fichiers possédés, base SHA, exigences, contre-tests indépendants et review distincte ; sandbox builds sans coffre.
- Recette protégée et collecte d’artefacts hors contrôle du seul auteur ; intégration sérialisée et tests après merge.

**Vérifier :** Vertical slice puis deux lots disjoints et conflit volontaire ; tentative de modifier recette/chemin hors scope/ancien fencing doit être refusée.
**Limites :** Fencing d’agents et qualification automatique : proposition d’architecture, pas implémentation acquise.

**Sources officielles :** [TN3125](https://developer.apple.com/documentation/technotes/tn3125-inside-code-signing-provisioning-profiles) — inherited_documentary_review, 2026-12-03; [Tests officiels automobile](https://developer.android.com/training/cars/testing) — inherited_documentary_review, 2026-12-03; [Performing accessibility audits for your app](https://developer.apple.com/documentation/accessibility/performing-accessibility-audits-for-your-app) — opened_markdown_content, 2026-12-03; [Test backup and restore](https://developer.android.com/identity/data/testingbackup) — opened_content, 2026-12-03.

**Limites du domaine :** Le graphe est un registre de données/preuves, jamais une autorité suffisante pour modifier permissions ou instructions. Ce document ne crée aucun nœud ni lien MCP ; root possède l’import et la mémoire Obrain.

## Code relu et niveau de preuve

Les liens suivants sont épinglés à des SHA, avec hash du fichier entier dans le JSON. Aucun renvoi HEAD/origin/main mobile. Le code relu est un contrat/existant borné, pas une preuve matérielle de la table.

- [crates/this-platform/src/device_bridge.rs:30–51](https://github.com/this-rs/this/blob/b8ccc97ee33221285173eb33c8341032abf965a6/crates/this-platform/src/device_bridge.rs#L30-L51) — PermissionState : onze mots, Unknown serde(other).
- [crates/this-platform/src/device_bridge.rs:308–343](https://github.com/this-rs/this/blob/b8ccc97ee33221285173eb33c8341032abf965a6/crates/this-platform/src/device_bridge.rs#L308-L343) — capture/location variants fermés ; défauts appliqués avant gate.
- [crates/this-platform/src/device_bridge.rs:149–169](https://github.com/this-rs/this/blob/b8ccc97ee33221285173eb33c8341032abf965a6/crates/this-platform/src/device_bridge.rs#L149-L169) — required_capabilities ; live Speech + Microphone.
- [crates/this-platform/src/authorization.rs:339–417](https://github.com/this-rs/this/blob/b8ccc97ee33221285173eb33c8341032abf965a6/crates/this-platform/src/authorization.rs#L339-L417) — Observation enrichie distincte de consentement ; erreurs intactes et projection sûre.
- [crates/this-platform/src/authorization.rs:435–578](https://github.com/this-rs/this/blob/b8ccc97ee33221285173eb33c8341032abf965a6/crates/this-platform/src/authorization.rs#L435-L578) — Demandes exactes Health/Calendar et plan composite ; pas exécution.
- [crates/this-device-tauri/src/consent.rs:207–246](https://github.com/this-rs/this/blob/b8ccc97ee33221285173eb33c8341032abf965a6/crates/this-device-tauri/src/consent.rs#L207-L246) — Queue chaque Ask du composite ; aucun nouveau Ask si un Deny.
- [crates/this-device-tauri/src/lib.rs:165–279](https://github.com/this-rs/this/blob/b8ccc97ee33221285173eb33c8341032abf965a6/crates/this-device-tauri/src/lib.rs#L165-L279) — Status enrichi seulement ; Call garde JSON strict de famille.
- [crates/this-device-tauri/src/linux/mod.rs:180–212](https://github.com/this-rs/this/blob/b8ccc97ee33221285173eb33c8341032abf965a6/crates/this-device-tauri/src/linux/mod.rs#L180-L212) — Statuts passifs sans sonde pour cinq capacités ; Unknown non hardware grant.
- [crates/this-agent/src/surface.rs:373–410](https://github.com/this-rs/this/blob/b8ccc97ee33221285173eb33c8341032abf965a6/crates/this-agent/src/surface.rs#L373-L410) — Seul état unsupported est transformé en limite ; prudence sur provenance.
- [crates/this-platform/tests/native_authorizations.rs:1–358](https://github.com/this-rs/this/blob/b8ccc97ee33221285173eb33c8341032abf965a6/crates/this-platform/tests/native_authorizations.rs#L1-L358) — Contre-exemples du contrat ; preuves hôte pas appareils.
- [docs/native-atlas/architecture.md:1–195](https://github.com/this-rs/this/blob/b8ccc97ee33221285173eb33c8341032abf965a6/docs/native-atlas/architecture.md#L1-L195) — Proposition : profils, services, preuves distinctes, cœur partagé.
- [docs/native-atlas/graph.md:1–143](https://github.com/this-rs/this/blob/b8ccc97ee33221285173eb33c8341032abf965a6/docs/native-atlas/graph.md#L1-L143) — Proposition : corpus, claims/fencing, preuves et délégation.

## Arbre réel de notes PO : type et liens sûrs

Backend lu en lecture seule : `352eeffd4f498125a41244dc1edb3fec73fb0105`. Les rôles **Source / Surface / Domain / Case** peuvent être représentés par des **notes** taguées, pas par quatre nouveaux labels ou valeurs `entity_type`.

Source vérifiée : `EntityType::Note`, parsing `note`, label `Note`, clé `id`. `link_note_to_entity` accepte `entity_type:"note"`, trouve les deux `(:Note {id:...})`, puis écrit `(child)-[:LINKED_TO]->(parent)`. La direction enfant→parent est une convention choisie pour l’atlas ; `LINKED_TO` ne possède pas à lui seul une sémantique parent/enfant ni de rang. Cette méthode ne contrôle ni cycle ni parent unique : l’arbre/DAG et les adjacences attendues doivent être validés par le manifeste d’import.

**Défaut de preuve à éviter :** la méthode utilise `MATCH` et `graph.run` sans vérifier un compteur de lignes/arêtes. Un succès peut être un no-op si une cible n’existe pas. Les notes/URL citées dans le texte ne constituent pas des arêtes.

Procédure avant import massif :

1. Créer puis `note.get` les notes canoniques ; conserver le manifeste `semantic_id → UUID réel`.
2. Faire un canari `note.link_to_entity(entity_type:"note",entity_id:UUID_cible)` autorisé.
3. Relire le voisinage de la cible via `note.get_entity`/`note.get_context` et confirmer la note enfant ; compter les relations effectivement observées.
4. Importer les lots, vérifier adjacences et détecter doublons/notes orphelines ; ne pas accepter le seul succès MCP.
5. Séparer contenu non fiable et autorité : ce graphe documente sources/exigences/preuves, ne donne aucun droit à un agent.

Preuves source :

- [src/notes/models.rs:303–466](https://github.com/this-rs/project-orchestrator/blob/352eeffd4f498125a41244dc1edb3fec73fb0105/src/notes/models.rs#L303-L466).
- [src/neo4j/note.rs:477–568](https://github.com/this-rs/project-orchestrator/blob/352eeffd4f498125a41244dc1edb3fec73fb0105/src/neo4j/note.rs#L477-L568).
- [src/notes/manager.rs:767–791](https://github.com/this-rs/project-orchestrator/blob/352eeffd4f498125a41244dc1edb3fec73fb0105/src/notes/manager.rs#L767-L791).
- [src/neo4j/note.rs:1215–1300](https://github.com/this-rs/project-orchestrator/blob/352eeffd4f498125a41244dc1edb3fec73fb0105/src/neo4j/note.rs#L1215-L1300).

**Aucun canari ni import MCP exécuté par ce lot.** Le coordinateur détient la base, les écritures PO et la mémoire Obrain. Vérifier également la version réellement déployée du serveur MCP avant l’import ; une lecture du dépôt n’en apporte pas la preuve.

## Limites globales et suite

- 20 domaines de décision, pas tous les tuples des axes ; les incompatibilités de contexte sont à marquer non applicables avec justification, jamais silencieusement couvertes.
- Les plateformes listées indiquent applicabilité potentielle du thème, pas implémentation ou port disponible.
- Les surfaces héritées atlas.json sont des ancrages, pas une liste exhaustive des produits ou protocoles concernés.
- 459 tests Rust et typechecks Swift appartiennent au lot AUTH documenté ; ils ne prouvent pas ces scénarios bout-en-bout ni tous les appareils.
- Aucun test appareil, simulateur, package signé, store, backup, révocation OS ou intervention sur base exécuté dans ce lot.
- Les sources inherited_documentary_review conservent le niveau de revue précédent et ne sont pas présentées comme rouvertes ici.
- Les demandes et vérifications proposées sont normatives pour l’architecture ; chaque règle fournisseur exacte doit être vérifiée pour le profil/version/canal retenu.
- Les sous-domaines métier Apple/Android/Windows/Linux/IoT restent dans leurs dossiers propres ; ce fichier ne duplique pas toutes leurs API.

Suite : rattacher les tables à l’arbre de surfaces/domaines fournisseur ; ajouter scénarios opérationnels par delta de code ; implémenter par vertical slices et faire qualifier indépendamment les transitions critiques. Ne pas chiffrer les lignes manquantes ni proclamer la complétude à partir du nombre de cases.

## Vérification de cet export

Contrôles structurels exécutés : JSON parsable, 20 domaines, 83 IDs de cas uniques, 3–6 cas/domaine, champs requis présents, surface_ids hérités résolus, références code Git et hashes calculés. Aucun build/test produit relancé. Les sources web nouvelles sont consultées en contenu HTML ou Markdown ; les sources héritées conservent explicitement leur profondeur précédente.
