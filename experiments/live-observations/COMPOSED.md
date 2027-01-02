# Quand le solveur a besoin de plusieurs observations

Cette extension de [#731](https://github.com/this-rs/this/pull/731) conserve
le moniteur `this.monitor/1`, la composition de #722/#726 et le journal de
#728. Les engagements, la sélection, la révision et le retrait s’exécutent en
Rust. L’hôte fournit les hypothèses primitives, les stimuli, la signification
des prédictions et les références. Il reste responsable de leur indépendance,
de la provenance des captures et de l’autorisation des instruments.

## Ce qui change

| Question | Épreuve | Conclusion locale |
|---|---|---|
| Deux observations peuvent-elles distinguer ce qu’aucune ne distingue seule ? | [16 cas simulés, quatre lots](PAIRED.md) | Le plan prouvé coûte deux par lot. Sur le moteur initial, deux écarts empêchent deux qualifications. |
| Peut-on proposer une hypothèse manquante ? | [Révision sur observations connues](REVISION_PROTOCOL.md) | La règle minimum des deux mécanismes est engendrée, mise en concurrence, éprouvée puis retirée. |
| L’absence de lecture budgétaire indique-t-elle une absence de clarification ? | [12 tours Iris](CLARIFICATION.md) | Deux actes distincts demandent le projet visé. Quatre prévisions réservées concordent. |
| Que se passe-t-il si deux mesures sont incompatibles ? | [Test natif](../../crates/this-inert-generator/tests/instruments.rs) | Le plan passe de deux lectures coûtant deux à une lecture coûtant trois, ou s’abstient si le plafond reste à deux. |
| Que vaut l’expérience antérieure ? | [138 essais synthétiques, trois politiques](../meta-rhizome/TRANSFER.md) | Sept gains et trois pertes face à l’adaptatif local sur la série principale. Les deux contrôles sont à égalité en agrégé. |

## Contrat de revue conjointe

1. Appeler [`diagnose_series`](../../crates/this-inert-generator/src/descent/instrument/diagnosis.rs)
   puis `forecast` sur des objets réservés distincts avant de lire l’un d’eux.
   Les positions de prévision, les identifiants de reçus et les indices
   d’événements du journal désignent trois espaces différents.
2. Appeler [`plan_review(id, unités, tranche)`](../../crates/this-inert-generator/src/descent/instrument/diagnosis/group.rs)
   ou `plan_review_constrained` avec des exclusions de positions triées.
   Une exclusion interdit d’acheter tous les éléments de ce groupe ensemble.
   Pour chaque rival du catalogue initial, au moins une position achetée
   doit prédire un code différent de celui du candidat unique. Chaque
   position devient un choix binaire de `Problem`. `Session::solve` minimise
   la somme des coûts, y compris face aux exclusions d’ordre supérieur.
   De 1 à 32 objets, 2 à 32 modèles et 256 exclusions au plus.
3. La tranche est débitée du budget global de pas. Seul un optimum prouvé
   compatible avec les unités encore disponibles et le plafond demandé rend
   un plan non vide. Les autres issues sont explicites dans `group.plan`
   (`OverBudget`, `Indistinguishable`, `Incompatible`, `Unproved`). Un
   candidat ambigu n’ouvre aucune revue. Le plan verrouille les prévisions.
   Il n’immobilise aucune unité. L’hôte paie chaque `observe` au moment de
   l’exécution et gère l’exclusivité physique des actions.
4. Appeler `challenge` avec une référence ponctuelle indépendante puis
   `review_group` avec les identifiants dans l’ordre exact du plan. Cette
   revue réutilise les reçus sans les refacturer. Une référence contradictoire
   invalide une mesure. Une mesure fiable qui dément la prévision réfute
   l’hypothèse. Les codes ordonnés et l’empreinte des preuves, de la révision,
   des prévisions et du certificat lient un événement `Journal::review`.
   Les ports d’un instrument brut gardent leur contrainte d’origine commune.
5. Les champs optionnels `group` et `revision` apparaissent dans la vue.
   Un diagnostic peut rester `Conditional` tout en portant `qualified: true`
   pour cette revue, dans ce catalogue. Aucune promotion de production.
   L’expiration, une correction contradictoire ou le remplacement d’un appui
   atteint les dépendants. Un événement `Revoke` retire toute qualification
   encore active dans le journal propriétaire. Les reçus restent inchangés.
   Le rejeu hors ligne avec `audit_group` compare le plan, les liens et
   l’événement avec un journal restauré. Il suppose un instantané de
   confiance et ne confère aucun droit d’exécution.

La sélection est globale pour un ensemble fini de contrôles d’un diagnostic.
L’arbitrage en temps réel entre rendu, physique, parole et calcul des scènes
reste à éprouver. Les compteurs de preuve ne mesurent ni la latence ni le
coût des capteurs. Les tranches réservées sont distinguées du travail exécuté.

## Révision après contradiction

[`revise_bounds`](../../crates/this-inert-generator/src/descent/instrument/diagnosis/revision.rs)
requiert une même requête sur un axe scalaire ordonné, des appuis exacts
corroborés et une famille primitive contredite. L’hôte autorise cette
grammaire explicitement. Les modes catégoriels en sont exclus par contrat.
Le moniteur énumère minimum et maximum de deux colonnes, sur un niveau.
Chaque composition retenue explique tous les points alors qu’aucune
primitive n’y suffit. Aucun coefficient libre. La taille cumulée du
catalogue est plafonnée à 32. Cette énumération bornée reste hors du
compteur des pas de résolution.

Dans le [témoin](examples/revision.rs), le pas sans limite de réserve
prévoit 5 000 nL et le moteur donne 1 700 nL. Le journal conserve la
contradiction. Une révision distincte propose `min-v1(0,1)`, départ de
l’apprentissage sans qualification. Les nouvelles lectures portent sur
des objets distincts. Chaque prévision se construit à partir des deux
colonnes primitives. La revue d’une révision passe obligatoirement par
`plan_review` et `review_group`, même avec un seul appui. Le lot 3 sert
à départager, le lot 1 à vérifier. Au total six lectures et sept millions
de pas réservés. L’expiration de la toute première mesure retire aussi la
qualification de la révision 2. Voir le [résultat](revision-result.json).
Les cas étaient connus à l’écriture de l’essai. La synthèse générale
d’une nouvelle loi physique reste hors de portée de ce test.

## Réemploi et reprise

Avec un moniteur, emprunter `monitor.transfer_credit(&[id])`. Les preuves
de découverte, de formation et de revue sont réservées. Deux donneurs
partageant une seule lecture sont refusés. Un journal de groupe détaché
ne peut entrer par `TransferCredit::from_qualified`. L’emprunt empêche
une modification simultanée du propriétaire. À son terme, reconstruire
le crédit sur l’état courant. Une archive ancienne n’est jamais une
autorité de fraîcheur. L’hôte garde le contrôle des copies et des sources
externes. Le [banc de transfert](../meta-rhizome/TRANSFER.md) teste le
départage sur des études synthétiques indépendamment du banc de capteurs.

OBrain relit les événements du journal sans crédit importé (schéma 1),
y compris la revue conjointe. La vue complète contient les liens externes,
les références et la preuve de découverte. Conserver cette vue avec le
journal. La révision OBrain d’archive est distincte de la version de
l’hypothèse. Un journal cible avec crédit (schéma 2) exige ses journaux
sources et `restore_with_credit`. La reprise en mémoire est testée.
Le [contrat OBrain](../meta-rhizome/OBRAIN.md) prend aussi en charge ce
schéma par `resume_with_credit`. La [campagne inter-moteurs](../meta-rhizome/peer/README.md)
éprouve la reprise d’une cible créditée après interruption.

## Reproduire

Depuis la racine, avec des répertoires de sortie neufs et les dépendances
verrouillées en cache, définir `CARGO_NET_OFFLINE=true` pour le mode hors ligne.

```sh
cargo test --locked -p this-inert-generator --features composition,harness --test instruments --test research
cargo test --locked --manifest-path experiments/live-observations/Cargo.toml --all-targets
bash experiments/live-observations/review.sh /tmp/this-revues
cargo run --locked --manifest-path experiments/meta-rhizome/Cargo.toml --example transfer_credit > /tmp/credit.jsonl
cmp experiments/meta-rhizome/transfer-results.jsonl /tmp/credit.jsonl
```

[review.sh](review.sh) compare les sorties exactes et les liens OBrain
sur huit vues. La CI de This utilise les captures 3D enregistrées et
exécute les tours Iris. Le [rejeu à quatre dépôts](README.md) régénère
les scènes initiales, vérifie aussi la pagination Atelier et les projections
3D et Game sur ces huit vues. Game ne reçoit aucune ligne 3D par erreur.
La génération des deux séries poreuses supplémentaires à leurs révisions
respectives est décrite dans [PAIRED.md](PAIRED.md). Ces contrôles
d’intégration ne qualifient ni les applications complètes ni leurs interfaces
graphiques.
