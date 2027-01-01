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

## Reproduction

```sh
cargo test --release -p this-inert-generator --test virtual_magnetic_field_core maxwell::coils -- --nocapture
```

Le contrôle optionnel du graphique nécessite NumPy, Pillow et `pdfimages` de Poppler. Les versions utilisées sont 2.3.5, 13.0.0 et 25.03.0. Le script contrôle le SHA-256 du PDF avant extraction.

```sh
curl -fL https://pmc-oa-opendata.s3.amazonaws.com/PMC9332757.1/PMC9332757.1.pdf -o target/kim.pdf
python3 crates/this-inert-generator/tests/virtual_magnetic_field_core/coils/digitize.py target/kim.pdf
```
