# Banc transversal des instruments de This

Le [contrat côté solveur](../../docs/instruments.md) est partagé par
[les surfaces](SKIN.md), [les matières](MATERIAL.md) et [la voix et les actes](VOICE.md).
Le [protocole](PROTOCOL.md), les trois séries de cas, les instruments, les
signatures et les limites sont figés au commit `9283a2b` avant la comparaison.
Il n'y a aucun tirage aléatoire ni entraînement sur les sorties.

## Expérience de sélection

Chaque bras reçoit la même capture sous l'identité `blind`, les mêmes
hypothèses et le même tableau de prédictions. Le sélecteur ignore l'indice de
la bonne ligne et la charge brute. Il n'obtient que les observations achetées.
Trois appels au plus, une unité par appel et deux tranches natives de
1 000 000 de pas et autant de vérifications chacune par tour. L'ordre fixe
privilégie d'abord l'élimination garantie sur la famille initiale, puis les
paires séparées, puis l'ordre déclaré. L'adaptatif utilise le même journal
avec sa politique de séparation recalculée et λ = 1. Arrêt dès qu'une seule
hypothèse reste, que le catalogue est contredit ou que le budget ou un refus
interdit de poursuivre.

Les 28 objets réservés sont des témoins analytiques ou annotés. Les
signatures possibles, bonne ligne comprise, sont connues des deux politiques.
L'identification signifie que le seul modèle compatible est celui de la
construction indépendante du cas. Les références sont écrites séparément des
opérateurs, mais leur table de valeurs sert aussi de prédictions. Le banc
mesure l'isolement de défauts dans un catalogue fermé. Il ne teste pas
l'extrapolation vers des mécanismes inconnus.

| Domaine | Choix | Identifications | Abstentions | Appels | Pas effectifs | Vérifications natives |
|---|---|---:|---:|---:|---:|---:|
| Épiderme | Adaptatif | 5/9 | 4 | 21 | 47 656 | 18 805 |
| Épiderme | Fixe | 5/9 | 4 | 21 | 52 823 | 18 168 |
| Matières | Adaptatif | 10/10 | 0 | 23 | 95 743 | 41 219 |
| Matières | Fixe | 4/10 | 6 | 26 | 202 246 | 33 788 |
| Voix et actes | Adaptatif | 9/9 | 0 | 19 | 113 725 | 69 304 |
| Voix et actes | Fixe | 5/9 | 4 | 21 | 155 008 | 66 468 |
| Ensemble | Adaptatif | 24/28 | 4 | 63 | 257 124 | 129 328 |
| Ensemble | Fixe | 14/28 | 14 | 68 | 410 077 | 118 424 |

Les deux bras comptent zéro mauvaise identification, zéro contradiction et
zéro appel refusé dans cette comparaison. Le coût total par identification
est de 63/24 contre 68/14 appels, abstentions comprises. Les 24 identifications
adaptatives sont conditionnelles au catalogue. Quatre des 14 fixes dépendent
d'une estimation et gardent le statut `Estimated`. L'adaptatif identifie
seul 11 cas dont la fissure `crack`. Le fixe identifie seul `rough`, grâce
au contrôle de variation choisi en troisième position. Les vérifications
natives augmentent de 10 904 côté adaptatif. Aucune conclusion sur la latence
ou le coût réel d'un capteur physique ne découle de ces compteurs.

[results.jsonl](results.jsonl) donne chaque suite de lectures, le nombre de
candidats avant et après, les survivants, les compteurs et la décision.
`--full` ajoute les objets de preuve avec leurs alternatives. Le binaire
rejoue chaque journal, chaque acquisition et vérifie aussi la projection par
`this_agent::cause::standing`. Les relectures de contrôle sont hors budget
d'acquisition dans les deux bras.

## Expérience de qualification exhaustive

Chaque opérateur est exécuté sur chaque cas de son domaine indépendamment du
choix précédent. Les 255 codes lus concordent avec les références et sont
reproductibles. La concordance valide la lecture même quand l'objet mesuré
enfreint son objectif.

| Domaine | Lectures | Mesurées | Estimées | Conformes | Rejets locaux | En attente |
|---|---:|---:|---:|---:|---:|---:|
| Épiderme | 54 | 45 | 9 | 38 | 9 | 7 |
| Matières | 120 | 70 | 50 | 69 | 4 | 47 |
| Voix et actes | 81 | 72 | 9 | 52 | 25 | 4 |
| Ensemble | 255 | 187 | 68 | 159 | 38 | 58 |

- Le lissage abaisse la variation de 1 920 à 0 µm. La densité chute de
  750 à 0 millième de creux par mm² et déclenche un rejet. La grille
  conserve la densité mais le pic axial de 750 ‰ entraîne un veto.
- Une bouée absorbe indûment 3 mg tout en conservant la masse. Le test
  indépendant de perméabilité nulle avec This-3D confirme le défaut de la
  fixture. Sur le bois, le bilan de stockage détecte une perte de 1 mg.
- Un changement de source et un changement de canal peuvent produire le même
  signal reçu. Les contrôles source et trajet les départagent. La correction
  d'une référence et la vérification de l'état final demandent deux lectures
  différentes. La naturalité humaine reste inconnue.

## Témoins supplémentaires du moniteur

Le rapport d'orbite de #726 reproduit 0 pas de recherche, 0 de proposition,
71 de preuve et 172 vérifications. Le [contrôle d'approximation](src/approximation.rs)
fait varier une tolérance sur une séparation de composantes 5 m et 3 m.
Le code initial de 5 000 mm est compatible avec une approximation galiléenne
ou une mesure précise décalée de 1 000 mm. À tolérance serrée on lit 4 000
ou 5 000 mm selon le cas. La référence entière indépendante donne 4 000 mm.
Le test exerce les deux interventions et les reçus de diagnostic physiques.
Il s'agit d'une attribution dans ce modèle contrôlé.

L'instantané cumule 273 reçus et 28 lignes inconnues. Sur 301 lignes il
présente 198 mesures, 70 estimations, 28 inconnues, 4 invalidations et
1 refus de lecture périmée sans débit. Les 272 appels débités laissent 28
unités sur 300. Il reste 6 000 000 de pas sur 30 000 000 après réservations.
Le coût des producteurs externes, dont la préparation des rapports, reste
séparé. Le dépassement de l'âge de `live/skin` et la référence délibérément
contradictoire de `live/material` retirent ces deux diagnostics. Le journal
de `live/voice` reste identique et rejouable. Les quatre diagnostics du
moniteur sont distincts des 56 essais appariés.

## Reproduction

Depuis la racine du dépôt, après résolution initiale des dépendances Cargo
si le verrou de la racine est absent, exécuter les contrôles suivants.
Le banc indépendant possède son propre verrou. Sa dépendance de test This-3D
est épinglée. Aucun fichier de scène ou échantillon vocal privé n'est requis.

```sh
cargo fmt -p this-inert-generator --check
cargo clippy --locked -p this-inert-generator --features composition,harness --lib --test instruments -- -D warnings
cargo test --locked -p this-inert-generator --features composition,harness --test instruments
cargo test --locked -p this-audio-diagnostics
cargo test --locked --manifest-path experiments/meta-rhizome/Cargo.toml --features obrain
cd experiments/instruments
cargo fmt --check
cargo clippy --locked --all-targets --no-deps -- -D warnings
cargo test --locked
cargo run --locked > /tmp/this-readings.jsonl
cmp results.jsonl /tmp/this-readings.jsonl
cargo run --locked -- --full > /tmp/this-proofs.jsonl
cargo run --locked -- --monitor > /tmp/this-monitor.json
cargo run --locked -- --html > /tmp/observatoire-this.html
```

Le [workflow dédié](../../.github/workflows/native-instruments.yml)
conserve la révision, le compilateur, les empreintes des séries et les quatre
sorties. La [qualification du journal](../../.github/workflows/meta-rhizome.yml)
exerce aussi le test de persistance du reçu de mesure.
