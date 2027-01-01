# Qualification de l’observation magnétique virtuelle

Les tests de la PR [#681](https://github.com/this-rs/this/pull/681) vérifient un modèle numérique en unités normalisées. Tout le calcul de champ reste dans les tests. Les sondes de Bloch sont passives. Leur aimantation ne modifie ni les sources ni le champ calculé. La sensibilité complexe et la transformée de Fourier modélisent une observation synthétique.

## Contrôle des équations de Maxwell

[Le calcul temporel](maxwell.rs) utilise un maillage de Yee sur un cube unité périodique homogène, avec ε = μ = c = 1. Les composantes de E et de J occupent les arêtes, celles de B les faces. E et ρ sont évalués aux temps entiers, B et J aux demi-pas. Le pas est borné par 0 < Δt < h/√3. Sur une grille paire, le mode alterné peut croître à l’égalité.

À chaque pas, le test mesure le maximum absolu des résidus sur toutes les cellules, y compris les raccords périodiques. Les opérateurs + et − désignent les différences avant et arrière divisées par h.

| Loi | Résidu attendu nul |
| --- | --- |
| Gauss électrique | div⁻ Eⁿ − ρⁿ |
| Gauss magnétique | div⁺ Bⁿ⁺½ |
| Faraday | (Bⁿ⁺½ − Bⁿ⁻½)/Δt + rot⁺ Eⁿ |
| Ampère-Maxwell | (Eⁿ⁺¹ − Eⁿ)/Δt + Jⁿ⁺½ − rot⁻ Bⁿ⁺½ |
| Conservation de la charge | (ρⁿ⁺¹ − ρⁿ)/Δt + div⁻ Jⁿ⁺½ |

Les différences périodiques commutent. La divergence de chaque rotationnel correspondant s’annule, donc les deux contraintes de Gauss se propagent si elles sont satisfaites initialement et si les sources respectent la continuité. Le test fournit ρ indépendamment du champ calculé. Il injecte aussi des violations de chaque loi.

Le bilan de Poynting utilise l’énergie discrète au demi-pas, moyenne de (Eⁿ · Eⁿ⁺¹ + |Bⁿ⁺½|²)/2 sur les cellules. Le flux net aux bords est nul par périodicité. Sans courant, cette énergie reste constante. Pour le courant indépendant du temps du second cas, sa variation par pas vaut −Δt fois la moyenne de Eⁿ · J. Chaque résidu, la dérive d’énergie et l’écart de travail doivent rester sous 2 × 10⁻¹².

### Références indépendantes

- **Propagation.** Une onde plane de phase 2π(x − y + z − √3 t) polarise E suivant (1, −2, −3)/√14 et B suivant (5, 4, −1)/√42. Les champs sont comparés à la solution continue à leurs positions et temps respectifs. Le champ B interpolé aux 64 sondes pilote la précession. L’intégrale temporelle exacte et la rotation de Rodrigues fournissent l’image de référence après reconstruction complète à t = 1/2.
- **Sources.** Le second cas impose Eₓ = (1/4 + t) cos(2πx), B_z = sin(2πx). Les autres composantes sont nulles. On en déduit ρ = −2π(1/4 + t) sin(2πx), Jₓ = −cos(2πx) et J_y = −2π cos(2πx). Les moyennes exactes sur les volumes et faces duaux donnent le facteur 2 sin(πh)/h à la place de 2π.
- **Opérateur discret.** Sur 4³ cellules avec Δt = 1/8, les 576 vecteurs de base de (E, B, J) passent un par un dans le calcul. Une seconde implémentation distribue les contributions par produits vectoriels et coordonnées modulaires. Chaque composante doit coïncider exactement pour ces entrées dyadiques. Le contrôle exhaustif porte sur les colonnes de cet opérateur linéaire à un pas.
- **Inverse statique.** Dans [un domaine local sans source](static_inverse.rs), deux des quatre gradients affines violent Gauss ou Ampère tout en reproduisant les mesures du plan z = 0. Parmi les deux gradients restants, la moyenne laisse le choix ouvert. La première fréquence spatiale permet de conclure dans ce catalogue fini. La reconstruction générale sous masque incomplet reste refusée.

### Erreur par rapport à la solution continue

Les résidus discrets et l’erreur de discrétisation mesurent des propriétés différentes. Pour l’onde plane avec Δt = h/2, le rapport des erreurs entre deux grilles successives doit être compris entre 3,3 et 4,7 pour chaque colonne. Sur 32³ cellules, les limites absolues sont 0,002 pour les champs et 0,00005 pour l’image.

| Grille | E, maximum par composante | B, maximum par composante | Image, maximum du module de l’écart |
| --- | ---: | ---: | ---: |
| 8³ | 2,897 × 10⁻² | 2,486 × 10⁻² | 6,200 × 10⁻⁴ |
| 16³ | 7,144 × 10⁻³ | 6,580 × 10⁻³ | 1,566 × 10⁻⁴ |
| 32³ | 1,770 × 10⁻³ | 1,672 × 10⁻³ | 3,926 × 10⁻⁵ |

Valeurs arrondies observées sous Linux x86-64, Rust 1.101.0, en mode release. Ce périmètre laisse ouverts les interfaces entre milieux, les bords non périodiques du calcul temporel, la rétroaction du matériau et la validation expérimentale des champs.

### Champs comparés au même lieu et au même instant

Sur 64 sommets communs, on compare les composantes de E et B aux temps j/16 pour j de 0 à 7. On moyenne deux arêtes pour E, quatre faces et deux demi-pas pour B. Ces valeurs diffèrent des composantes décalées de Yee du tableau précédent. Pour chaque composante ainsi centrée et pour l’image complexe finale, l’extrapolation de Richardson calcule (4 Qₕ − Q₂ₕ)/3. Elle élimine le terme d’ordre deux si son coefficient est commun aux deux grilles. Aucune valeur extrapolée ne retourne dans l’évolution de Yee ou de Bloch.

| Maximum de l’erreur absolue | E | B | Image |
|---|---:|---:|---:|
| 16³ seule | 1,558 × 10⁻² | 4,007 × 10⁻² | 1,566 × 10⁻⁴ |
| 8³ et 16³ | 3,043 × 10⁻⁴ | 3,239 × 10⁻³ | 2,373 × 10⁻⁶ |
| 32³ seule | 3,893 × 10⁻³ | 1,017 × 10⁻² | 3,926 × 10⁻⁵ |
| 16³ et 32³ | 3,410 × 10⁻⁵ | 2,082 × 10⁻⁴ | 2,238 × 10⁻⁷ |

Le test exige un gain supérieur à dix sur chaque observable à chaque paire de grilles. Ce résultat porte uniquement sur l’onde plane périodique lisse.

### Huit résolutions de l’onde de référence

L’onde dépend de x − y + z. Les voisins suivant x et z avancent la phase d’un indice et celui suivant y la recule d’un indice. Le test regroupe donc les cellules de même indice (i − j + k) modulo n. Il réutilise le même pas de Yee et les mêmes sondes. Cette symétrie ramène le stockage de n³ cellules à n classes pour cette seule onde. Sur les grilles 8³, 16³ et 32³, chaque valeur aux sondes et chaque pixel reconstruit sont contrôlés par comparaison au calcul 3D complet. La réduction n’est pas appliquée à une géométrie arbitraire.

À 1 024 classes, l’accumulation ordinaire a donné un résidu maximal de Gauss de 6,82 × 10⁻¹². Le calcul réduit compense les erreurs d’arrondi des incréments de champ par la sommation de Kahan pendant toute la propagation dans le vide. Le seuil des cinq bilans reste 2 × 10⁻¹² à chaque résolution. À 1 024 classes le maximum observé est 4,55 × 10⁻¹³.

Après chaque calcul, une ligne du tableau de Richardson est construite sur les mêmes observables. À la colonne p, on ajoute à la valeur fine la différence fine moins grossière divisée par 2ᵖ − 1, à partir de la colonne précédente. On commence à p = 2 puis on incrémente p de un. L’initialisation de B à un demi-pas peut aussi introduire des puissances impaires. Les valeurs de la diagonale utilisent toutes les résolutions depuis 8.

| Classes de phase | Maximum E extrapolé | Maximum B extrapolé | Maximum image extrapolée |
|---:|---:|---:|---:|
| 64 | 1,21 × 10⁻⁷ | 1,13 × 10⁻⁶ | 1,07 × 10⁻⁹ |
| 128 | 9,53 × 10⁻¹⁰ | 1,84 × 10⁻⁸ | 5,84 × 10⁻¹² |
| 256 | 2,77 × 10⁻¹² | 1,58 × 10⁻¹¹ | 1,98 × 10⁻¹⁴ |
| 512 | 8,77 × 10⁻¹⁵ | 5,61 × 10⁻¹⁴ | 5,05 × 10⁻¹⁵ |
| 1 024 | 2,11 × 10⁻¹⁵ | 1,22 × 10⁻¹⁵ | 5,90 × 10⁻¹⁵ |

Les colonnes indiquent des erreurs absolues maximales normalisées aux sondes. À 1 024 classes, sans extrapolation, elles valent 3,80 × 10⁻⁶, 9,98 × 10⁻⁶ et 3,84 × 10⁻⁸. Les petites différences en fin de tableau dépendent des arrondis. L’erreur sur l’image remonte légèrement au dernier niveau. Cette convergence ne donne aucune incertitude sur les champs expérimentaux.

## Comparaisons expérimentales

**La validation physique reste partielle.** La réussite des tests de rejeu indique que les calculs reproduisent les écarts publiés ici. Aucun seuil d’acceptation physique n’est déduit des écarts constatés.

| Expérience | Résultat et portée |
|---|---|
| [Bobines de Helmholtz et gaussmètre](coils/README.md) | 31 points de B axial à 1 A. Écart relatif RMS de 0,799 % sous l’hypothèse d’un espacement égal au rayon construit, 2,592 % avec l’espacement de conception. |
| [Estimation du courant](coils/README.md) | Les 11 points centraux donnent 0,9992 A. Les 20 autres présentent 0,920 % d’écart. |
| [Bobine réceptrice fixe](coils/README.md) | Écart de 6,135 % entre cinq tensions enregistrées et les prédictions par variation de flux. B est calculé à partir du courant mesuré. |
| [MMS, cinq pics de B](mms/README.md) | E et B mesurés. Résidu de Faraday de 1,373 fois le signal contre 2,435 en inversant le signe. |
| [MMS, trois traversées](mms/README.md) | Les données d’octobre 2015 permettent la comparaison vectorielle avec le courant des particules sur 254 fenêtres. Ampère-Maxwell présente 47,04 % d’écart. Sur les 313 fenêtres de champs valides, le résidu de Faraday atteint 23,08 fois le signal. La charge nette et le courant de déplacement ne sont pas résolus. |

### Prédictions et hypothèses supplémentaires

- [Calibration par le solveur](coils/README.md#calibration-par-le-solveur) sur les autres positions du même montage. Sur les 31 points réservés tour à tour, l’écart de B vaut 0,320 % avec cinq blocs et 0,758 % avec trois blocs pour la géométrie de plus faible écart sur les données d’apprentissage. Le milieu des prédictions extrêmes de toutes les géométries compatibles donne respectivement 0,250 % et 0,436 %. L’inductance estimée sur quatre rampes prédit la cinquième avec un écart global de 2,971 %.
- [Courant sous hypothèse de quasi-neutralité](mms/README.md#courant-sous-hypothèse-de-quasi-neutralité). Avec une densité électronique commune aux deux espèces, l’écart d’Ampère-Maxwell vaut 33,31 % sur les mêmes 254 fenêtres.
- [Interpolation entre sondes](mms/README.md#interpolation-entre-sondes). Sur sept épisodes supplémentaires, l’écart de prédiction de dB/dt à la quatrième sonde vaut 52,32 % en exploitant les mesures E et B des trois autres. Sur les mêmes fréquences, le résidu direct de Faraday au barycentre vaut 2,655 fois le signal.

La [descente du solveur dans la géométrie](coils/README.md#raffinement-des-trois-paramètres) permet de séparer l’effet de grille et le choix d’estimateur. Au pas le plus fin de 0,03125 mm, la médiane des champs compatibles donne 0,2573 % sur cinq blocs et 0,3326 % sur trois. La [descente sur les mesures MMS](mms/README.md#raffinement-spatial-sur-les-trois-voisines) donne 52,15 % sur 984 prédictions après seize niveaux avec pénalité de transversalité. Ces deux calculs appellent directement `this_inert_generator::descent::descend` et rejettent les recherches incomplètes.

Aucun jeu ne combine une carte vectorielle synchronisée de E et B, des sources indépendantes, une géométrie matérielle connue et une acquisition d’imagerie du même objet.

## Reproduire les contrôles

Depuis la racine du dépôt, les contrôles numériques, les deux montages de laboratoire et les tableaux MMS réduits se lancent avec les données incluses, sans téléchargement de mesures.

```sh
cargo test --release -p this-inert-generator --test virtual_magnetic_field_core -- --nocapture
```

Le [rejeu des trois traversées MMS](mms/README.md) nécessite les données complémentaires de la NASA. La commande suivante le laisse de côté.

Pour les six suites, y compris les deux rejeux du fantôme, placer les CSV originaux de [l’étude du fantôme ISMRM/NIST](https://doi.org/10.1002/mrm.29065) dans un même dossier. Les fichiers [All_spheres_temp.csv](https://github.com/bstatton/MRF_ISMRM_NIST_phantom/blob/439071d71f86ac65317c2d1f0db965174f615a10/data/All_spheres_temp.csv) et [ref_temp.csv](https://github.com/bstatton/MRF_ISMRM_NIST_phantom/blob/439071d71f86ac65317c2d1f0db965174f615a10/data/ref_temp.csv) sont vérifiés par SHA-256 avant lecture des mesures.

```sh
export INERT_PHANTOM_ROI_CSV=/chemin/All_spheres_temp.csv
export INERT_PHANTOM_REFERENCE_CSV=/chemin/ref_temp.csv
cargo test --release -p this-inert-generator \
  --test cavity_observation_inverse --test fourier_measurement_inverse \
  --test nist_phantom_admission_replay --test nist_phantom_calibrated_replay \
  --test tissue_contrast_inverse --test virtual_magnetic_field_core \
  -- --include-ignored --skip maxwell::mms::reproduce_measured --nocapture
```

Les 156 paires réservées proviennent d’un seul fantôme, avec six sessions, deux méthodes et treize sphères. Après calibration, T1 + T2 donnent 128 identifications correctes et 28 refus. T1 seul donne 110 identifications correctes, 3 erronées, 20 ambiguïtés et 23 refus. Ces mesures régionales de relaxation ne contiennent ni E, ni B, ni données brutes de Fourier. Elles évaluent l’admission des candidats. Elles ne permettent aucune conclusion clinique.
