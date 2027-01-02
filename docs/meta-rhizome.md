# Journal de recherche natif

Extensions pour le [transfert entre études](../experiments/meta-rhizome/TRANSFER.md) et les [revues conjointes](../experiments/live-observations/COMPOSED.md).

[Campagne Brain, This-3D et Game](../experiments/meta-rhizome/peer/README.md) sous budget commun,
avec reprises OBrain et mesures par moteur. Sur ce banc, le transfert de
crédit perd cinq qualifications face à la stratégie adaptative locale.

La [qualification du transfert conditionnel](../experiments/meta-rhizome/allocation/README.md)
réutilise ces journaux pour calibrer les décisions et évalue 72 nouveaux
contextes. Les gains sont concentrés sur les plans avec refus de mesure.

## Point d'intégration et audit

Branche dérivée du cumul #726 (`a4712fe`). Le diff Git du répertoire
`crates/this-inert-generator` entre #722 (`14cfd3c`) et ce cumul est vide.
Le cumul apporte en outre les consommateurs Brain et physique du même
solveur local. Voir [composition-fractale](composition-fractale.md).
Le module [descent::research](../crates/this-inert-generator/src/descent/research.rs)
est disponible avec la feature `composition`. Aucune activation implicite.

| Primitive relue | Usage ou limite |
|---|---|
| [Boutures récursives](../experiments/recursive-boutures-witness) et [DAG](../experiments/scalable-boutures-witness) | Témoins isolés sur anciennes révisions. On reprend l'identité versionnée, les dépendances, le rejet des cycles et le retrait transitif. Les usages sont ceux câblés par le solveur courant. |
| [Collecte active](../experiments/active-boutures-witness) et [banque cognitive](../experiments/cognitive-rhizome-bank) | Le pire résidu et les collisions n'exigent aucune distribution a priori. Le crédit entier de rendement reste séparé de la preuve logique. Aucune conversion des fréquences en probabilités. |
| [Composition](../crates/this-inert-generator/src/descent/composition.rs) | `Session::solve`, `Problem`, `Part`, `Variant`, `Port`, exclusions n-aires et `UsageDesc` vérifiés par `ModuleDescriptor::check_usages`. Le moteur choisit un plan en concurrence logique, sans exécuter de programme. Les passes à froid rendent les reçus indépendants d'un cache volatile. |
| [Preuves](../crates/this-inert-generator/src/descent/composition/proof.rs) | `Observation` et `Standing::Known` pour les mesures acceptées. Projection par `resolve::graph` et `Theory`. `Report::evidence` garde les justifications. `Report::verify` vérifie les appels lors de la restauration. Le plan optimal ne prouve pas l'unicité d'un choix. |
| [Physique](../experiments/physics) et [transfert](../experiments/fractal-transfer) | Unités, sources indépendantes, reçus à relire et refus d'une projection ambiguë. Le diagnostic de calibration appartient à l'hôte. Une identité de source différente ne prouve pas à elle seule l'indépendance. |
| [OBrain](../experiments/meta-rhizome/OBRAIN.md) | Substrat, transaction, graphe et WAL réels. Journal mono-écrivain dans un répertoire explicitement dédié. Aucun accès aux bases utilisateur. |

## Schéma v1

```text
Log(schema, Study, events[])
 Study(objective, revision, factors[], pool[], grafts[], policy, lambda, units, steps, slice)
 Factor(id, scope, models[])             identité = étude/révision/facteur/modèle
 Experiment(factor, context, predictions[model], cost)
 Graft(parent, model, child)             précondition de validité de l'enfant
 Sample(source, value)
 Acquire(probe, sample, cost, methods[], alternatives, selection, depends[],
         before[], after[], refuted[], projection, reuse, invalidated[])
 Certificate(steps, checks, plan, evidence)
 Review(test, sample, depends[], accepted, affected[])
 Revoke(factor, reason, affected[])
 Withdraw(index, reason, affected[], projection)
 Failed(reading?, cost, selection?, reason) | FailedWithdrawal(index, reason, error)
```

Indices à partir de zéro, locaux à un journal. Les positions des événements
sont immuables. La révision de l'étude fixe aussi les unités et l'ordre des
tables. Une autre révision nécessite une nouvelle étude. Une variante peut
désigner une composition, par exemple un quadruplet de mécanismes de lecture.
Les quatre portées Universal, Parameter, Regime et Unknown décrivent le
domaine de validité proposé par l'hôte. Une portée universelle reste relative
au catalogue, jamais déduite d'un seul succès. Les familles et les grammaires
sont déclarées, leur sélection est apprise.

## Politique et preuve

Les méthodes pures `*_v1` produisent des ensembles de sondages compatibles.
Le plan natif joint un opérateur, un second opérateur distinct ou l'identité
puis un sondage. Les ports transmettent la partition. Les exclusions compilent
l'intersection des propositions. Le transfert impose une contrainte ternaire
lorsqu'une précondition parent est requise. L'ordre des deux critères n'a pas
d'effet sémantique. Le solveur peut donc retenir un seul critère ou une paire
et en changer au prochain achat.

| Opérateur | Condition et opération sur la famille vivante |
|---|---|
| Diversify | Séparer au moins deux modèles par leurs résultats prédits. |
| Unify | Confronter un même mécanisme proposé comme invariant aux différents contextes du facteur partagé. |
| Specialize | Séparer les branches concurrentes d'une famille de régime. Le parent qualifié reste commun aux enfants. |
| Refute | Isoler au moins une alternative réfutable, ou vérifier le consensus sur un autre exemple. Une mesure hors catalogue suspend le facteur. |
| Transfer | Exiger tous les modèles parents indiqués et leur qualification courante. L'enfant consomme leurs références, ses observations restent locales. |
| Refine | Réinterroger un facteur déjà échantillonné dont les survivants restent séparables. |

Pour chaque expérience admissible, n est le nombre de candidats vivants,
b les tailles des classes de résultats prédits, w le maximum de b.
Le [coût à minimiser](../crates/this-inert-generator/src/descent/research/policy.rs) est

```text
floor(1000 w / n) + floor(100 sum(b²) / n²) + lambda C + P(m1) + P(m2)
P(m) = 20 - floor(sum(floor(20 éliminés / vivants_avant)) / sum(C))
```

Un résultat incohérent ne rapporte aucun crédit. Un opérateur sans historique
coûte 10, l'identité en seconde position 12. Les deux opérateurs partagent
le crédit d'une réussite, sans estimation causale de leurs contributions.
Le retrait d'une observation supprime le crédit des essais calculés avec ce
préfixe. Cette adaptation locale ne modifie ni les seuils du banc, ni les
étiquettes, ni la liste des opérateurs. Il n'y a pas de génération de code
ou de promotion globale automatique.

Chaque appel à `step` réserve deux tranches avant de lire l'oracle. La
première requête exige un optimum certifié. La projection logique de cette
requête concerne le premier port, elle peut rester ouverte même si le rang
est prouvé. La deuxième requête ne conserve que des classes prouvées. Deux
modèles qui prédisent la même signature pour toutes les observations
considérées appartiennent à la même classe. Les exclusions sont donc
constantes sur une classe. À l'ajout on partitionne les survivants de la
preuve précédente, au retrait on repart du catalogue entier et des autres
mesures. Une classe unique peut encore contenir plusieurs modèles.
`Impossible` donne un ensemble vide. Une preuve incomplète fait échouer
l'opération et consomme sa réservation. Les vérifications ont le même
plafond que les pas, selon le contrat natif. L'achat débite le prix exact
du sondage, même si la lecture est invalide. Les revues externes sont hors
budget de formation. Les limites structurelles sont 32 facteurs, 32 modèles
par facteur, 32 sondages, 256 greffes et 256 événements.

## Révision et réutilisation

- `Journal::new` valide les tables. `step` reçoit une fonction de lecture
  pure et bornée. Aucun accès à l'oracle avant la sélection. `predict` exige
  l'unanimité sur une table de même contrat. `None` impose une clarification,
  un nouvel essai ou un refus. Le client conserve la responsabilité des
  unités et des prédictions de la table fournie.
- `rounds` expose l'historique, `readings` les observations actives, `live`
  les modèles conditionnels, `qualified` la référence de revue active.
  `withdraw` reconstruit uniquement le facteur touché. Les autres lectures
  du même facteur restent des données indépendantes. Les résultats dérivés
  d'une qualification retirée sont suspendus transitivement, leurs anciennes
  versions restent rejouables. Les greffes vont d'un indice inférieur à un
  indice supérieur pour permettre ce parcours en une passe.
- `review` exige un singleton, un contexte inédit et une source distincte de
  la formation. Une qualification exige que le témoin externe distingue ce
  modèle de tous les autres. Une contradiction bloque sa requalification
  dans cette révision. `revoke` retire l'autorisation de réemploi. Le client
  doit authentifier l'oracle et préenregistrer les cas indépendants. La
  bibliothèque contrôle les données, elle ne certifie pas l'identité du
  producteur. Les qualifications ne donnent aucun droit d'action.
- `checkpoint` et `restore` rejouent les événements avec la même étude. Le
  rejeu compare les décisions, le travail, le câblage et les preuves. Une
  archive non authentifiée ne protège pas contre un remplacement intégral
  par une autre histoire cohérente. Conserver la tête hors du flux non fiable.

## Raccordement des clients

| Client | Contrat proposé, sans changement de son runtime |
|---|---|
| This Brain | Fournir le contexte de tours et les hypothèses de liaison. Conserver les acquisitions et les rectifications comme versions distinctes. Consommer seulement les projections non ambiguës et redemander les références manquantes. |
| This-3D | Déclarer les équations candidates, unités, régimes et intervalles de validité. Transformer les mesures en résultats discrets selon une résolution préannoncée. Vérifier séparément le maillage et les lois de conservation. |
| Game | Utiliser l'instantané versionné de scène et les entités comme contexte. Revérifier la scène et les droits avant toute commande. Un plan de recherche ne déplace rien. |
| Atelier | Afficher les alternatives, budgets, sources, identités, contre-exemples et motifs de retrait. Relier une revue indépendante au journal par son indice. Conserver les versions archivées en lecture seule. |

Seuls le solveur, le banc Rust et l'adaptateur optionnel sont raccordés ici.
[Mesures et protocole](../experiments/meta-rhizome/README.md).
