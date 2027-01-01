# Deux réserves pour éprouver une loi d’absorption

Le [protocole](PAIRED_PROTOCOL.md) et les [quatre lots imposés](paired-inputs.jsonl)
ont été gelés au commit `711eebc` avant la première acquisition. Cette épreuve
vient après le constat d’ambiguïté du [premier banc](README.md). Elle en reprend
les sept premières captures poreuses, le catalogue et les fonctions de
[prévision](src/inputs.rs) sans modifier les réserves initiales.

## Pourquoi deux mesures

Dans ce catalogue, le transfert implicite avec alimentation finie est le
minimum des prédictions de deux rivaux, le remplissage instantané limité
par le stock et le pas implicite alimenté sans limite. Même après arrondi
monotone au nL, il coïncide avec au moins un rival sur chaque cas isolé.
Chaque ligne du tableau représente deux pas indépendants depuis le même
état initial du premier coupon.

| Mécanisme | Réserve 700 nL | Réserve 4 300 nL |
|---|---:|---:|
| Bloqué | 0 | 0 |
| Instantané | 700 | 4 300 |
| Front initial supposé sec | 700 | 2 449 |
| Viscosité forcée à 1 mPa·s | 700 | 1 772 |
| Implicite | 700 | 1 000 |
| Continu | 700 | 1 083 |
| Alimentation illimitée | 1 000 | 1 000 |

Les deux codes (700, 1 000) distinguent le pas implicite des six rivaux.
Le banc ne fournit jamais cette paire au planificateur. Il présente quatre
objets par lot, dont deux témoins à transfert nul, en faisant varier leur
ordre. Après engagement des quatre prévisions et sélection native, un
contrôle indépendant énumère tous les sous-ensembles de taille autorisée
pour vérifier la cardinalité minimale du choix. Chaque nouvelle étude
reprend l’apprentissage depuis zéro. Les quatre répétitions du même préfixe
ne constituent pas quatre entraînements statistiquement indépendants.

## Rejouer sans le moteur externe

Depuis `experiments/live-observations`, utiliser un répertoire de sortie neuf.

```sh
cargo test --locked --example paired
cargo run --locked --example paired -- /tmp/paired > /tmp/paired-results.jsonl
cmp paired-results.jsonl /tmp/paired-results.jsonl
```

[Le banc](examples/paired.rs) lit les [captures primaires](captures/paired.jsonl).
`monitor.json` et `withdrawn.json` exposent la revue du premier lot avant et
après expiration de la première pièce. Chacun porte les cinq mêmes reçus
acquis avant l’audit des leurres. Les vues `conflict-2.json` et
`conflict-4.json` conservent les désaccords primaires. Les indices d’objet
du plan commencent à zéro dans le lot. Les indices des reçus sont locaux
à chaque moniteur. La revue relit les reçus déjà facturés.

## Régénérer les données et comparer une autre version

Placer le dépôt `this-3d` à côté du dépôt `this`. Ce [producteur autonome](paired-producer/src/main.rs)
importe le moteur local par chemin. Son registre d’entrées est identique à
celui du protocole. Il appelle `this_3d_monitor::capture`, qui exerce
`Patch::advance_observed`, puis calcule séparément une référence analytique
en nL. Dans le banc, la référence est détachée avant publication au moniteur.

```sh
test "$(git -C ../../../this-3d rev-parse HEAD)" = 5277b5902b1c7121adec0b06c2505c63a7b9674e
test -z "$(git -C ../../../this-3d status --porcelain)"
cargo run --locked --manifest-path paired-producer/Cargo.toml > /tmp/primary.jsonl
cmp captures/paired.jsonl /tmp/primary.jsonl
```

Pour une contre-épreuve, archiver la révision distincte et passer le nouveau
flux en second argument. Conserver les données de départ et les deux
répertoires de résultats séparément. Le banc refuse de changer le nombre
ou l’ordre des captures, les entrées, les horloges, les canaux et les références.
La provenance du dépôt reste à contrôler par l’hôte. Le second flux peut
changer uniquement les valeurs entières des lectures.

```sh
git -C ../../../this-3d rev-parse HEAD
cargo run --locked --manifest-path paired-producer/Cargo.toml > /tmp/alternate.jsonl
cargo run --locked --example paired -- /tmp/alternate /tmp/alternate.jsonl
```

## Deux conflits de la série primaire

À la révision `5277b59`, les captures 6 et 16 indiquent un transfert nul
pour les réserves limitantes de 525 et 300 nL. Leurs références analytiques
prévoient le débit de la réserve entière. Dans `Patch::advance`, le calcul
en mètres cubes de `(absorbé + disponible) − absorbé` donne un montant
supérieur à la réserve de 1,034×10⁻²⁵ et 2,068×10⁻²⁵ m³ respectivement.
La garde refuse donc le transfert complet. La conservation du volume total
reste exacte dans cet état inchangé. Elle ne suffit pas à valider la réponse.

La contestation par une référence exacte invalide le reçu litigieux.
La qualification composée doit alors rester bloquée. Une autre épreuve
injecte un décalage d’un nL dans les prévisions seules. Une mesure valide y
réfute le modèle proposé. Cette distinction permet de séparer un défaut
du producteur et une hypothèse contredite par un appui fiable.

## Résultat primaire sur `5277b59`

[Résultats détaillés](paired-results.jsonl). Les deux bras ont le même
plafond de trois achats d’entraînement puis deux achats de revue par lot.
Ils paient chacun 28 lectures au total en incluant l’audit des cas restants.

| Bras | Prévisions exactes | Écarts observés | Abstentions | Lots qualifiés | Achats entraînement + revue + audit | Pas natifs | Vérifications |
|---|---:|---:|---:|---:|---|---:|---:|
| Adaptatif | 14 | 2 | 0 | 2/4 | 12 + 8 + 8 | 56 939 | 32 460 |
| Fixe | 12 | 0 | 4 | 0/4 | 12 + 0 + 16 | 58 856 | 30 336 |

Les compteurs incluent le choix des mesures et du plan, hors calcul des
producteurs, contrôle externe et rejeu. Les réservations atteignent 28 et
24 millions de pas respectivement. Le bras fixe conserve deux modèles qui
divergent sur chaque faible réserve. Il s’abstient donc quatre fois et ne
déclenche aucune revue. Deux des abstentions évitent précisément les deux
conflits vus à l’audit. Les deux écarts du bras adaptatif correspondent à
ces conflits. Aucun taux de succès physique général ne découle de cet écart.

Sur les lots 1 à 4, la sélection adaptative achète les positions (0,1),
(1,2), (2,3) et (0,3). Le coût minimal prouvé vaut deux dans chaque lot.
Les lots 1 et 3 sont qualifiés, les lots 2 et 4 restent conditionnels.
Le contrôle à une unité ne finance aucun plan. Sur le premier lot,
l’expiration du reçu 3 ou du reçu 4 révoque la qualification, laisse
l’autre lecture vérifiable et conserve les deux preuves historiques.

## Contre-épreuve sur la correction de This-3D

Dans un second arbre propre, le même producteur utilise
[`6ac89e230f707651278f93ad586b12e9219f1af8`](https://github.com/this-rs/this-3d/pull/510).
Le solde crédité arrondi au-delà du disponible est ramené à son prédécesseur
représentable. Le reliquat demeure dans la réserve. Les [captures corrigées](captures/paired-corrected.jsonl)
changent uniquement les lectures des objets 06 et 16. Les versions
d’objets et les horloges sont identiques dans les deux séries isolées.
La révision Git de production est une information d’archive externe.
Ne pas réunir ces flux sous une seule identité de scène.

```sh
test "$(git -C ../../../this-3d rev-parse HEAD)" = 6ac89e230f707651278f93ad586b12e9219f1af8
test -z "$(git -C ../../../this-3d status --porcelain)"
cargo run --locked --manifest-path paired-producer/Cargo.toml > /tmp/corrected.jsonl
cmp captures/paired-corrected.jsonl /tmp/corrected.jsonl
cargo run --locked --example paired -- /tmp/paired-after /tmp/corrected.jsonl > /tmp/after.jsonl
cmp paired-corrected-results.jsonl /tmp/after.jsonl
```

[Résultats corrigés](paired-corrected-results.jsonl). Même nombre de pas,
de vérifications et de lectures que dans le tableau primaire. L’adaptatif
obtient 16 accords sur 16 et 4 qualifications sur 4. Le fixe conserve 12
accords, 4 abstentions et 0 qualification. Ce rejeu mesure la réparation
sur les deux cas qui l’ont motivée. Il ne constitue pas un nouveau jeu
réservé indépendant.
