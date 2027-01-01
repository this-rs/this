# Champ et induction sur deux montages indépendants

Le [test Rust](replay.rs) passe par le rotationnel de `Mesh::step`. Il évalue le potentiel vecteur par ampère de deux enroulements circulaires minces dans l’air, avec 128 segments par tour. Il place −A/Δx sur les arêtes d’un plan intérieur, puis divise l’incrément magnétique par le nombre de Courant. On obtient le flux par ampère en sommant les contributions des faces. Le décalage temporel de Yee n’est pas assimilé à la durée des rampes. La source est quasi statique, sans modélisation de l’électronique, des matériaux ou du rayonnement.

Les deux prédictions directes utilisent les dimensions et les excitations publiées, sans gain ni offset ajusté. Les tests comparent les erreurs aux valeurs de référence pour détecter les régressions numériques. Une incertitude de mesure ou une précision garantie ne se déduit pas de ces tolérances.

## 31 mesures du champ axial

S. Kim, M. Cho, S. Im, J. Yun et J. Nam, [*Electrical Optimization Method Based on a Novel Arrangement of the Magnetic Navigation System with Gradient and Uniform Saddle Coils*](https://doi.org/10.3390/s22155603), Sensors 22, 5603 (2022), [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). [Le tableau](kim_hc.csv) est une adaptation numérique du panneau HC de la figure 7. Les auteurs décrivent un gaussmètre F. W. Bell 8030 et une excitation de 1 A. [Le script de numérisation](digitize.py) détecte les anneaux bleus en soustrayant le canal vert du bleu. Les axes et la courbe rouge théorique ne contribuent pas au signal retenu.

- Les 31 abscisses vont de −150 à +150 mm. Les marqueurs détectés s’écartent de 0,43 mm au plus de la grille de 10 mm. Un pixel représente 7,77 µT en ordonnée. La précision des décimales du fichier sert à la reproduction du calcul. Les mesures d’origine et leur budget d’incertitude complet restent indisponibles.
- Les tables 1 et 2 donnent 448 spires et un rayon construit de 262,3 mm. On suppose l’espacement égal à ce rayon, selon la géométrie de Helmholtz de l’équation 3. L’espacement réel n’est pas mesuré séparément. Les coefficients correctifs de la publication ne sont pas utilisés.
- Avec des faces de 1 mm, le calcul diffère de la formule axiale de Biot et Savart de moins de 2 nT sur les 31 points. Un contrôle hors centre vérifie la convergence quand le pas passe de 8 à 1 mm.

| Espacement supposé | Écart RMS | Écart RMS / RMS mesurée | Maximum absolu | Biais calcul − mesure |
|---|---:|---:|---:|---:|
| 262,3 mm | 11,94 µT | 0,799 % | 28,09 µT | +8,87 µT |
| 249,8 mm, rayon de conception | 38,76 µT | 2,592 % | 46,66 µT | +37,88 µT |

**Test inverse distinct.** Pour une réponse b par ampère et les mesures y d’une région, on estime I = Σby / Σb². On évalue ensuite I b sur la région complémentaire. Les 11 points centraux (|x| ≤ 50 mm) donnent 0,99921 A et une erreur de 0,920 % sur les 20 points extérieurs. Le partage inverse donne 0,99126 A et 0,830 % sur les 11 points centraux. Le courant annoncé vaut 1 A. Les deux régions partagent la géométrie et l’étalonnage du même appareil.

## Cinq rampes de courant et cinq tensions induites

J. Müther et A. Schultheiss, [LMU München, TP MAG IV, 2026](https://github.com/aleschultheiss/p2_praktikum/blob/91034a426136dca0134c2097afed933fed094aac/03_MAG/MAG.tex#L297-L720). Le compte rendu étudiant donne les lectures manuelles du [tracé courant et tension](https://github.com/aleschultheiss/p2_praktikum/blob/91034a426136dca0134c2097afed933fed094aac/03_MAG/Images/unnamed-4.jpg). SHA-256 de MAG.tex `17e6e24a4d65016af3aea25761ed25d36f2b819d1ba6b3b7293e294da18598ca`.

Le courant est mesuré par shunt de 0,150 Ω. Les bobines excitatrices ont 528 spires et un rayon moyen de 139,5 mm. La réceptrice fixe au centre a 82 800 spires de 23,5 cm². Le calcul principal intègre sur un carré de même aire découpé en 16 × 16 faces. Pour le [contour circulaire du schéma p. 7](https://github.com/aleschultheiss/p2_praktikum/blob/91034a426136dca0134c2097afed933fed094aac/03_MAG/PDFs/VorbereitungMAG.pdf#page=7), la circulation directe 2πr Aφ permet un contrôle de forme indépendant du maillage.

| Δt en s | ΔI en mA | Tension lue en mV | M ΔI / Δt en mV |
|---:|---:|---:|---:|
| 4 | 66,5 | 10 | 11,01 |
| 5 | 200 | 25 | 26,48 |
| 1 | 66,5 | 40 | 44,03 |
| 5 | 466,5 | 58 | 61,77 |
| 3 | 333,5 | 71 | 73,60 |

L’inductance mutuelle M atteint 0,662054 H pour le carré, 0,662076 H pour le cercle et 0,662221 H avec le champ central supposé uniforme. L’écart relatif en norme L² vaut **6,135 %** pour le carré et **6,138 %** pour le cercle. Les cinq prédictions dépassent les observations, de 2,58 mV en moyenne. La forme du contour n’explique donc pas ce biais.

Le rapport indique des incertitudes de lecture de 1 mV et 0,05 s, de 0,002 Ω sur le shunt et de 0,4 mm sur le rayon. Les erreurs de géométrie et d’étalonnage peuvent affecter les cinq essais ensemble. Les tableaux ne fournissent que les modules des tensions. Le test porte sur l’induction intégrée et le modèle des bobines conjointement. Il ne dispose ni du champ B mesuré séparément sur ce montage, ni d’une carte locale de E. Les [observations simultanées E et B de MMS](../mms/README.md) sont indépendantes de ces montages.

## Calibration par le solveur

[Le test inverse](inverse.rs) utilise le solveur CDCL de la branche. Une seule valeur est permise par paramètre. Les contraintes éliminent les combinaisons incompatibles avec les données d’apprentissage. Une recherche dichotomique détermine le plus petit seuil admissible. Le test vérifie chaque modèle et chaque preuve de réfutation RUP. Il exclut ensuite la combinaison retenue et exige une réfutation au même seuil pour établir l’unicité. Un problème impossible, ambigu ou sans preuve vérifiée entraîne un refus. Ces garanties portent sur le catalogue fini et les coûts arrondis.

### Champ axial

Le courant reste fixé à 1 A et le nombre de spires à 448. On fait varier le rayon effectif R et l’espacement d entre 249,8 et 274,8 mm, intervalle centré sur le rayon publié avec pour demi-largeur l’écart à la conception. Le centre c peut varier d’un demi-pas du relevé de part et d’autre de zéro. Un pas de 0,5 mm sur chaque axe donne 54 621 triplets. Ce sont des choix de modélisation.

Pour chaque bloc retiré, le solveur minimise l’erreur RMS de la formule axiale sur les autres points, arrondie par excès au centième de nT. L’erreur absolue de chaque point d’apprentissage doit aussi rester sous un pixel, soit 7,77 µT. Ce plafond numérique dépend du graphique. Il ne donne aucune incertitude sur le gaussmètre. Le calcul du potentiel vecteur et son rotationnel de Yee prédisent ensuite les points réservés. On cumule les carrés sur les 31 positions, chacune prédite une fois par découpage.

| Positions retirées en mm | R, d, c effectifs en mm | Écart RMS sur le bloc en µT |
|---|---|---:|
| −150 à −100 | 269,3 / 257,3 / 4 | 5,42 |
| −90 à −40 | 268,3 / 257,8 / 3 | 1,98 |
| −30 à +30 | 267,8 / 259,3 / 3 | 5,15 |
| +40 à +90 | 268,3 / 257,8 / 3 | 2,92 |
| +100 à +150 | 269,8 / 256,8 / 1,5 | 6,74 |
| −150 à −60 | 269,3 / 257,3 / 4 | 4,25 |
| −50 à +50 | 267,8 / 259,8 / 3 | 5,50 |
| +60 à +150 | 273,8 / 253,3 / −2,5 | 18,62 |

Avec cinq blocs, l’écart relatif descend de 0,799 % à **0,320 %** et le maximum de 28,09 à 15,06 µT. Avec trois blocs plus larges, l’écart atteint **0,758 %** et le maximum monte à 35,26 µT. La calibration dégrade donc la pire prédiction dans ce deuxième cas.

Avec R fixé à 262,3 mm, le solveur réfute les huit problèmes au plafond d’un pixel pour ce CSV. Le cas le plus proche ne dépasse le plafond que de 0,016 pixel. Si on retire les dix premières mesures, un espacement hors grille de 263,0 mm et un décalage de −3 mm donnent déjà 0,982 pixel à rayon fixé. Le test vérifie ce contre-exemple. Sur neuf variantes de numérisation des anneaux bleus (rayons de 3,38, 3,63 et 3,88 pixels croisés avec des largeurs de 0,40, 0,55 et 0,70 pixel), deux rendent aussi ce bloc compatible sur la grille. Les écarts relatifs avec rayon libre vont de 0,315 à 0,323 % sur cinq blocs et de 0,693 à 0,781 % sur trois. Ces variations ne couvrent que la lecture de la figure. Les rayons effectifs absorbent les erreurs du modèle et du relevé. Ils ne mesurent pas la géométrie réelle. Les choix de grille, de plafond et de partitions sont exploratoires. Les blocs réutilisent le même montage et ne remplacent pas une deuxième expérience.

### Prédiction par les bornes du catalogue

Une seconde prédiction conserve tous les triplets qui respectent le plafond d’un pixel sur le seul apprentissage. Ils sont 79, 23, 39, 23 et 233 pour les cinq blocs et 105, 53 et 360 pour les trois blocs. Après énumération, on bloque ces triplets dans la formule et on vérifie la preuve de réfutation du solveur. Cela contrôle l’exhaustivité sur la grille. Si on omet la première exclusion, le solveur doit retrouver exactement le triplet omis.

Pour chaque position réservée, le rotationnel de Yee donne le champ de chaque triplet. Le milieu (Bₘᵢₙ + Bₘₐₓ)/2 minimise la plus grande distance absolue aux prédictions à cette position. Un profil de milieux peut ne correspondre à aucune géométrie unique. Cette méthode a été explorée après examen des premiers résultats. Une validation externe reste nécessaire.

| Prédiction | Écart relatif RMS | Maximum absolu | Lectures dans les bornes |
|---|---:|---:|---:|
| Directe à 262,3 mm | 0,799 % | 28,09 µT | — |
| Milieu, cinq blocs | **0,250 %** | 11,47 µT | 25 / 31 |
| Milieu, trois blocs | **0,436 %** | 18,41 µT | 29 / 31 |

La demi-largeur médiane vaut 6,03 µT sur cinq blocs et 9,22 µT sur trois. Les intervalles ne couvrent que les prédictions du modèle, sans incertitude sur une nouvelle lecture. Plusieurs mesures tombent en dehors. Les neuf variantes de numérisation donnent de 0,237 à 0,285 % et de 0,420 à 0,517 % respectivement. Ces résultats ne garantissent pas la précision d’une mesure future.

### Raffinement des trois paramètres

[La recherche par octants](scales.rs) implémente `Scales` sur les indices entiers de la grille fine. Chaque bloc se divise en huit boîtes disjointes. La question posée au solveur maximise le nombre de boîtes conservées. Une boîte devient interdite si, pour au moins une lecture d’apprentissage, tout son intervalle de champ est incompatible avec le plafond. Un mauvais résultat au centre de la boîte ne suffit jamais à l’éliminer.

Pour une spire, à facteur constant près, B = R² / (R² + z²)³ᐟ² décroît avec |z|. À distance fixée, le maximum en rayon se situe en √2 |z| ou à la borne la plus proche. Le minimum est à l’une des deux bornes. On somme les deux intervalles et on les élargit de 10⁻¹⁰ mT de chaque côté pour les arrondis. Ce calcul en virgule flottante est contrôlé numériquement. Le solveur vérifie les choix discrets conditionnellement à ces bornes. Toute coupure, question laissée de côté ou optimalité locale non vérifiée empêche l’émission d’un résultat.

On examine point par point les boîtes conservées d’au plus 1 024 triplets. Chaque sous-grille est obtenue par divisibilité des trois indices. Les effectifs admissibles et les écarts relatifs sont vérifiés par un second calcul NumPy qui filtre sur trois positions puis applique tous les critères d’apprentissage. Les cinq pas couvrent exactement les mêmes bornes, les mêmes lectures et les mêmes partitions.

| Pas en mm | Taille de grille | Milieu, 5 blocs | Médiane, 5 blocs | Milieu, 3 blocs | Médiane, 3 blocs |
|---:|---:|---:|---:|---:|---:|
| 0,5 | 54 621 | 0,2503 % | 0,2535 % | 0,4359 % | 0,3292 % |
| 0,25 | 418 241 | 0,2555 % | 0,2571 % | 0,4944 % | 0,3267 % |
| 0,125 | 3 272 481 | 0,2581 % | 0,2569 % | 0,4945 % | 0,3307 % |
| 0,0625 | 25 888 961 | 0,2606 % | 0,2571 % | 0,5126 % | 0,3318 % |
| 0,03125 | 205 953 921 | 0,2611 % | 0,2573 % | 0,5167 % | 0,3326 % |

Ces chiffres utilisent la formule axiale. Le contrôle par circulation sur une face de 1 mm modifie les médianes de moins de 1,02 nT. La médiane donne un poids égal à chaque triplet compatible dans ces coordonnées. Elle change si l’on modifie la paramétrisation ou le seuil. Elle a été examinée après les extrêmes sur les mêmes lectures. À 0,0625 mm, les neuf numérisations du graphique donnent 0,241 à 0,276 % sur cinq blocs et 0,327 à 0,345 % sur trois avec la médiane. Le pas plus fin précise la sensibilité de la prédiction au catalogue. Il n’améliore pas systématiquement l’accord expérimental.

### Induction

On réserve une rampe et on estime M sur les quatre autres parmi 201 valeurs de 0,550 à 0,750 H par pas de 0,001 H. Le solveur minimise le plus grand écart absolu divisé par √(1² + (M σ)²) en mV, par pas de 10⁻⁶. Les erreurs de pente σ publiées valent respectivement 1,7, 1,5, 8, 2,1 et 4 mA/s. La pondération ne corrige aucune erreur commune du shunt.

| Tension réservée en mV | M estimée en H | Tension prédite en mV |
|---:|---:|---:|
| 10 | 0,629 | 10,457 |
| 25 | 0,629 | 25,160 |
| 40 | 0,629 | 41,829 |
| 58 | 0,630 | 58,779 |
| 71 | 0,618 | 68,701 |

L’écart relatif cumulé descend de 6,135 % à **2,971 %**. L’ajustement d’une inductance commune ne permet pas de séparer les erreurs de géométrie et de mesure.

## Reproduction

```sh
cargo test --release -p this-inert-generator --test virtual_magnetic_field_core maxwell::coils -- --nocapture
```

Le contrôle optionnel du graphique nécessite NumPy, Pillow et `pdfimages` de Poppler. Les versions utilisées sont 2.3.5, 13.0.0 et 25.03.0. Le script contrôle le SHA-256 du PDF avant extraction.

```sh
curl -fL https://pmc-oa-opendata.s3.amazonaws.com/PMC9332757.1/PMC9332757.1.pdf -o target/kim.pdf
python3 crates/this-inert-generator/tests/virtual_magnetic_field_core/coils/digitize.py target/kim.pdf
```
