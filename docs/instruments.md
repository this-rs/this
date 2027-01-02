# Observer une descente et ses produits

Voir les [revues conjointes et les révisions sous budget](../experiments/live-observations/COMPOSED.md).

Le module Rust [descent::instrument](../crates/this-inert-generator/src/descent/instrument.rs)
est livré sous la feature `composition` de `this-inert-generator`. Le catalogue
et le budget ont un propriétaire, `Monitor`. Le [journal de recherche](meta-rhizome.md)
de #728 garde la sélection des expériences et la preuve de ses choix. Le
moniteur lui fournit des opérateurs et des reçus. Il ne propose aucun autre
algorithme de recherche.

Le [banc et ses résultats](../experiments/instruments/README.md) sont
reproductibles hors des applications. Aucun outil réseau, modèle de langage,
pilote graphique ou magasin OBrain ne conditionne le raisonnement natif.

Le [raccordement et son rejeu sur quatre dépôts](../experiments/live-observations/README.md)
documentent les extensions à #729. Les limites de l’audit d’origine ci-dessous
s’appliquent au banc initial.

## Audit ciblé

Base de lecture de This `9637d92` (#728), incluant #726 (`a4712fe`) et
#722 (`14cfd3c`). Les révisions externes et les conversions physiques sont
détaillées dans les fiches liées ci-dessous.

| Surface | Ce qui existe et ce que le témoin en fait | Limite |
|---|---|---|
| [Noyau CDCL](../crates/this-inert-generator/src/cdcl_open.rs), [descente](../crates/this-inert-generator/src/descent.rs) et [composition](../crates/this-inert-generator/src/descent/composition.rs) | `Metrics`, bornes, témoins, `Work`, `Report::evidence` et `verify`. Rejeu à froid et lecture effective de quatre compteurs d'une demande [physique](../experiments/physics). | La preuve de conclusion seule accepte une modification de `work.checks`. Le test de falsification impose en plus une nouvelle résolution avec égalité du rapport. Les compteurs de cache chaud et le temps machine restent hors contrat. |
| [Recherche](../crates/this-inert-generator/src/descent/research.rs) et [causes de This Agent](../crates/this-agent/src/cause.rs) | `Journal::step` pour chaque achat. Contrôle croisé de tous les modèles avec `standing` sur les observations du même objet. | Deux vérifications logiques sur les mêmes signatures. Elles ne prouvent pas que le catalogue de causes est complet. |
| [Capacités](../crates/this-descriptor/src/capabilities.rs) et [surface](../crates/this-agent/src/surface.rs) | Le port d'exécution utilise `Capability`. Le registre utilisateur décrit ce qui est `Live` ou `Missing`. | La présence d'un outil ne lui confère aucun droit. L'hôte doit authentifier et limiter l'accès. |
| Harnais [catalogue](../crates/this-harness/src/catalogue.rs), [admission](../crates/this-harness/src/resource_admission.rs), [qualification](../crates/this-harness/src/qualification.rs), [durabilité](../crates/this-harness/src/durable.rs) | `Toolbox`, `ToolSpec`, `Declaration::reads`, `Outcome` réellement exercés. Recettes versionnées, estimations, mesures et baux restent les mécanismes de l'hôte. | Une exécution terminée ne valide pas l'objectif. Pas de réservation physique de RAM ou de CPU par ce moniteur, ni de publication durable implicite. |
| This Brain et Iris | [Horloge](../crates/this-brain/src/clock.rs) exécutée. `CapturedTime` à 50 Hz est projeté exactement à 8 kHz. [Capteurs](../crates/this-brain/src/cognitive_native/sensors.rs), [introspection](../crates/this-brain/src/cognitive_native/introspection.rs), [épisodes vérifiés](../crates/this-brain/src/cognitive_native/capability_learning.rs) et [reçu de tour](../crates/this-brain/src/cognitive_native/turn_receipt.rs) relus. | Un résumé technique et le manifeste Iris de [cognitive_native](../crates/this-brain/src/cognitive_native.rs) ne prouvent aucune perception sémantique. Pas d'activation dans la conversation. |
| [Acoustique #702](../crates/this-audio-diagnostics) | RMS et spectrogramme calculés, partitions provisoires et refus testés. Voir [voix et dialogue](../experiments/instruments/VOICE.md). | Code de deux symboles et dialogues annotés distincts. Aucune écoute humaine, transcription libre ou naturalité mesurée. |
| [This-3D et This Game](../experiments/instruments/MATERIAL.md) | `porous::Patch::advance` et inventaire vérifiés sur sept coupons. Bilans de dépôt et stockage, Weber et réflectance du banc. Interfaces film, bassin, réseau, optique, vagues et décor inventoriées. | L'écume, une hauteur de vague ou un paramètre de pluie ne mesurent aucun transfert de masse. Pas d'essai de jeu ni de validation générale du rendu. |
| [Géométrie et Atelier](../experiments/instruments/SKIN.md) | Contrôles sur quads étalonnés. Lecture des primitives surface, relief, textures et de l'outil Atelier de séries et de journalisation. | Pas d'extraction des pores sur un avatar, de mesure de surface courbe ni d'écriture dans Atelier. |
| [OBrain](../experiments/meta-rhizome/OBRAIN.md), révision `b238f84` | `obrain-engine/src/metrics.rs` compte opérations et latences. Le [test de persistance](../experiments/meta-rhizome/tests/instrument.rs) réutilise `Archive`, transaction, WAL et reprise du journal avec la même empreinte source. | Les compteurs de stockage n'attestent aucune qualité. Le test porte sur le journal et un magasin temporaire. Pas de restauration automatique de tout le moniteur ni de ses fonctions Rust. |

## Bouture métrique et cycle de vie

Les types publics constituent le contrat en mémoire. Les identifiants
`Key(id, version)` ont une version positive. Toute modification du sens, de
la résolution, de la calibration ou du code requiert une nouvelle version.
Deux versions peuvent coexister. Une clé installée est immuable.

```text
Instrument(key, schema, domain, excludes, operator, parameter[min,max],
           input_ports[Axis], output: Axis, kind, uncertainty, cost, max_age_ticks)
Axis(phenomenon, unit, scale, resolution)
Stamp(object: Key, context, stream, epoch, capture, tick, hz)
Origin(stamp, schema, digest)
Request(instrument: Key, parameter, parents[receipt_id])
Receipt(origin, request, executed_at, cost, reading: Raw | refusal, proof, lineage)
Raw(value, uncertainty, kind)
Goal(objective: Key, instrument: Key, output, acceptable[min,max])
Reference(source: Key, origin, request, output, interval[min,max])
Inquiry(objective: Key, causes[], tests[Request + predictions[]],
        policy, lambda, units, steps, slice)
```

1. L'hôte fige les objectifs dans `Monitor::new`, un par version
   d'instrument. Il enregistre des fonctions pures avec `register_typed`
   pour décoder une entrée Serde, ou `register` avec validation de la charge
   JSON par l'adaptateur. Le nom de schéma seul ne vérifie pas le contenu.
   Les noyaux voient la capture, le paramètre et les valeurs des ports.
   Ils ne reçoivent ni seuil ni référence. Une fermeture Rust est du code
   de confiance. L'interface ne fournit aucune isolation de code hostile.
2. `publish` associe une capture au flux, au contexte et à la révision.
   Une révision plus récente du même objet retire les anciens appuis.
   L'horloge ne recule pas dans une époque. `advance` est explicite et local
   à l'objet. L'âge maximal est inclusif. L'hôte fait progresser toutes les
   horloges concernées avant lecture. Aucune inférence sur le temps civil.
3. `discover(schema)` présente les capacités, y compris inconnues ou
   refusées. Seul `Allowed` autorise une lecture locale. `observe` vérifie
   l'identité, la version, les bornes, l'âge, les ports et le crédit. Un
   objet absent ou obsolète est une erreur d'adressage. Sur une capture
   connue le refus avant appel produit un reçu à coût nul. Après entrée dans
   l'opérateur, erreur de décodage incluse, le coût entier est débité.
4. Un port lit un reçu antérieur de la même capture et du même axe, unité
   et échelle comprises. Un code vaut `resolution / scale` unités. Les
   seuils et rayons sont exprimés en codes entiers. Un calcul sur un parent
   estimé ou de rayon non nul doit être déclaré estimé. La borne du composé
   est la responsabilité du producteur, sans propagation statistique
   automatique. Les validations de port empêchent les cycles et le mélange
   de révisions. Le [test des dépendances](../crates/this-inert-generator/tests/instruments.rs)
   illustre deux ports, un parent partagé et un retrait transitif.
5. `verify(id, allowance)` relit l'opérateur et chaque ascendant distinct
   une fois. Le SHA-256 lie les données, le contrat, l'appel, l'heure, la
   lecture et les preuves parentes. Cette empreinte ne signe aucune origine.
   L'audit à la demande dispose de son propre crédit, hors acquisition.
   `publish_report` réserve deux fois l'allocation native pour vérifier et
   reproduire un rapport à froid avant de publier ses compteurs réservés.
6. `challenge` confronte une référence authentifiée par l'hôte à la même
   capture, requête et unité. Une identité de source différente est
   nécessaire et insuffisante pour garantir l'indépendance expérimentale.
   Les intervalles doivent garder une intersection commune, y compris sur
   les répétitions d'une même lecture. Une contradiction invalide la lignée,
   ses descendants et leurs diagnostics. Les refus et anciennes valeurs
   restent visibles. Répéter la même lecture ne rétablit aucun droit.
7. `decision` n'accorde `Pass` qu'à une mesure valide dont tout l'intervalle
   et au moins une référence concordante sont contenus dans l'objectif.
   Une lecture corroborée entièrement hors limite vaut `Reject`, y compris
   pour un veto de précaution sur un indice. Sinon `Hold`. Une estimation ne
   certifie jamais la propriété visée. Aucun score n'agrège les contrôles.

## Diagnostic, preuves et consommateurs

[diagnose](../crates/this-inert-generator/src/descent/instrument/diagnosis.rs)
compile les requêtes admissibles en `Study`. Chaque prédiction concerne le
**code affiché** sous une hypothèse. Si le bruit autorise plusieurs codes,
l'hôte doit fournir un modèle de lecture adéquat ou s'abstenir. Aucune
probabilité n'est déduite d'un rayon. La politique de #728 choisit en fonction
de la plus grande classe résiduelle, des collisions, du coût et du crédit des
méthodes. Chaque tour réserve deux tranches natives pour le choix et la
projection, même en cas d'échec. Les plafonds locaux sont bornés par les
soldes du moniteur. Les coûts des acquisitions et les compteurs d'effort
effectif restent distincts des réservations.

`explain` expose exclusions, méthodes, limites, tests absents ou bloqués et
observations qui sépareraient encore les hypothèses, avec coût et disponibilité
budgétaire. L'identification reste conditionnelle au catalogue. Une lecture
incompatible peut éliminer toutes les causes. Une trace périmée ou en échec
n'a plus de vainqueur actif. `journal` fournit directement le `Journal` de
#728 avec `Sample.source = Receipt.proof`. `replay` restaure ses preuves et
contrôle la liaison de chaque résultat au reçu. Pour auditer aussi les mesures,
appeler `verify` sur chaque reçu d'appui. Une archive historique ne réactive
aucun diagnostic retiré.

`view()` sérialise **this.monitor/1**. Le même instantané contient `tools`,
`goals`, `clocks`, `initial`, `units_left`, `steps_left`, `rows`, `receipts`,
`references`, `native_reports` et `diagnoses`. Un indice de reçu est local à
l'instance du moniteur. Conserver aussi l'origine et l'empreinte pour toute
jointure interprocessus. Une ligne inconnue représente une capacité inscrite
sans appel pour la capture. Elle n'a ni valeur ni numéro de reçu. Les
contrats hors catalogue ne sont pas inventoriés implicitement.

- **Brain et Iris** peuvent lire cette projection par le
  [Toolbox](../crates/this-inert-generator/src/descent/instrument/tool.rs)
  optionnel `MonitorTool(&monitor)` avec les features `composition,harness`.
  L'appel `inspect_measurements` accepte seulement `{}`. L'hôte choisit le
  périmètre visible et protège les métadonnées et les traces avant exposition.
- **This-3D et Game** doivent publier les captures avec le même pas physique,
  conserver les unités, relier les deux extrémités d'un transfert et distinguer
  les observations absentes. Une valeur déduite d'un rendu reste un indice.
- **Atelier** peut grouper les lignes par objet, révision, opérateur et
  époque en conservant les preuves. La [vue HTML](../experiments/instruments/src/render.rs)
  projette ce même JSON en lecture seule. Elle n'exécute aucun contrôle et
  n'autorise aucune promotion.

Ces points décrivent un raccordement côté hôte. Seuls le port du harnais,
le banc Rust, les primitives citées et la relecture locale sont exercés ici.
Un déploiement partagé exige un propriétaire vivant du budget et des horloges,
une politique de diffusion et la conservation des captures sources pour les
audits ultérieurs.
