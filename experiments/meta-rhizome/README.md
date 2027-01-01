# Méta-rhizome de recherche de This

Le journal est dans [descent::research](../../crates/this-inert-generator/src/descent/research.rs),
sous la feature existante `composition`. Ce répertoire contient l'évaluateur externe
et l'adaptateur [OBrain](OBRAIN.md). Aucun changement du solveur par défaut.

[Campagne Brain, This-3D et Game](peer/README.md) sous budget commun,
avec reprises OBrain et mesures par moteur. Sur ce banc, le transfert de
crédit perd cinq qualifications face à la stratégie adaptative locale.

La [qualification du transfert conditionnel](allocation/README.md)
réutilise ces journaux pour calibrer les décisions et évalue 72 nouveaux
contextes. Les gains sont concentrés sur les plans avec refus de mesure.

## Reproduire

Depuis ce répertoire, avec Rust stable et accès aux dépendances du verrou.

```sh
cargo fmt --check
cargo clippy --locked --all-targets --features obrain --no-deps -- -D warnings
cargo test --locked --features obrain
cargo run --locked > /tmp/observed.jsonl
cmp results.jsonl /tmp/observed.jsonl
cargo run --locked -- --full > /tmp/proofs.jsonl
cargo run --locked -- --revision > /tmp/revision.json
cd ../..
cargo test -p this-inert-generator --features composition,harness --test research
cargo test -p this-inert-generator --features composition,harness --lib descent::research
```

[Protocole](PROTOCOL.md), [fluides](src/fluids.rs) et [dialogue](src/dialogue.rs)
gelés au commit `a40725e` avant la première comparaison. Les tests de cohérence
des jeux ont vérifié au préalable l'identifiabilité des familles. Ce sont des
cas publics écrits par les auteurs du banc. Le solveur ne voit aucun cas réservé
et ne reçoit qu'une étiquette d'entraînement par acquisition. Les prédictions
des candidats sont calculées par l'hôte. Le coût unitaire mesure un appel à
l'oracle. La génération des tables, le rejeu hors ligne et le stockage sont
hors compteurs. Le premier essai technique de reprise a épuisé la preuve sur
16 alternatives. Le quotient par signatures a résolu ce problème sans changer
les plafonds ni les données.

## Mesures

[48 lignes brutes](results.jsonl), huit permutations par domaine et stratégie.
Chaque entrée de `trace` donne l'indice dans le tableau train avant permutation,
les méthodes, le nombre de candidats avant et après. `InOrder` lit le préfixe
mélangé sans remise. `Fixed` classe une fois les partitions initiales. L'égalité
des plafonds porte sur les observations, les pas et les vérifications, sans
égalisation artificielle du travail effectivement dépensé.

| Banc et stratégie | Facteurs touchés | Découvertes validées | Unités / découverte | Corrects réservés | Erreurs | Abstentions | Ambiguïté finale | Révisions | Pas | Vérifications |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Fluides adaptative | 48/48 | 48 | 56/48 | 240/240 | 0 | 0 | 0 | 56 | 350051 | 84224 |
| Fluides fixe | 24/48 | 24 | 56/24 | 130/240 | 0 | 110 | 56 | 24 | 1277873 | 62336 |
| Fluides aléatoire | 42/48 | 29 | 56/29 | 165/240 | 0 | 75 | 33 | 41 | 1294036 | 62720 |
| Dialogue adaptative | 8/8 | 8 | 32/8 | 96/96 | 0 | 0 | 0 | 24 | 121899 | 31600 |
| Dialogue fixe | 8/8 | 0 | indéfini | 88/96 | 0 | 8 | 8 | 16 | 559640 | 29216 |
| Dialogue aléatoire | 8/8 | 4 | 32/4 | 73/96 | 0 | 23 | 6 | 22 | 564831 | 23924 |

Une découverte est un facteur réduit à l'unique modèle compatible avec
l'oracle exhaustif entraînement et réserve. Une réponse peut être unanime
avant d'avoir distingué ce modèle. L'ambiguïté est la somme des candidats en
excès sur un par facteur. Chaque révision change l'ensemble vivant. Aucune
perte de singleton dans les trois bras sur ces données cohérentes. Les six
facteurs physiques et l'unique lecteur sont comptés huit fois. Les huit
permutations ne sont pas huit mondes indépendants. La stratégie adaptative
réduit ici les abstentions, elle utilise plus de vérifications. Aucune preuve
de gain en temps, ni de supériorité sur toute politique fixe. Les requêtes
logiques de sélection ne portent pas sur le même espace dans les trois bras.

Les traces adaptatives contiennent 80 diversifications, 64 réfutations et
24 spécialisations. Les tests séparés font intervenir unification, raffinement
et transfert. Le témoin de crédit empirique change le choix entre deux
facteurs intacts après calibration sur un troisième. Le comparatif mesure
l'adaptation complète, sans attribuer son gain au seul crédit appris.

## Domaine des oracles

- Les cinq spécimens sont synthétiques. Les constantes matière et le marqueur
  de polymère sont fournis, la question est de sélectionner leurs lois d'usage.
  Le réservoir et la continuité supposent un liquide incompressible. Les
  balances de poids, de pression capillaire sur une sphère et de cisaillement
  plan isolent densité, tension et viscosité. L'inverse de la loi de contrainte
  génère les taux. L'eau, l'huile et le miel idéalisés sont newtoniens dans
  ces conditions. La gomme et l'émulsion réservée ont une contrainte
  proportionnelle à la racine du taux. Neuf réglages discrets, aucune CFD.
- Le lecteur combine deux choix possibles pour chacun des quatre mécanismes
  de rôle, unicité, correction et orientation. Les annotations d'événements
  sont distinctes de l'interpréteur lexical. Sur la graine 1, trois exemples
  réduisent les 16 lecteurs à 4, puis 2, puis 1. Le quatrième met ce lecteur
  à l'épreuve. Deux scènes réservées inversent les interlocuteurs et changent
  les objets. Une référence ambiguë demande une précision. Après « le vert »,
  le lecteur propose le déplacement du cube 41 de −7 à −6. Grammaire fermée
  et positions entières, sans action exécutée.
- [Injection de panne](src/revision.rs), hors comparaison et réserve. Le canal
  fautif donne 1920 mPa pour la gomme, la mesure indépendante donne 480 mPa.
  La loi linéaire précédemment unique est suspendue. Le retrait motivé du
  canal laisse le modèle à branche polymère, le bilan du réservoir et ses
  identifiants restent intacts. Le journal est rechargé de part et d'autre.

Voir le [schéma et les interfaces hôtes](../../docs/meta-rhizome.md).
