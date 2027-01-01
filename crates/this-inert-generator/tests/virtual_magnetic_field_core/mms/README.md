# Comparaison de Maxwell sur les observations des quatre sondes MMS

**La comparaison physique reste partielle.** Les mesures permettent de confronter les opérateurs locaux de la PR 681 aux champs d’un plasma spatial. L’écart de Faraday dépasse largement la variation magnétique observée, et la densité de charge nécessaire au contrôle de Gauss électrique est sous la résolution des moments de particules. Ce rejeu ne qualifie ni la réponse d’un matériau, ni un fantôme IRM, ni l’inversion de données cliniques.

## Mesures et sélection du 16 octobre 2015

Le [Science Data Center MMS](https://lasp.colorado.edu/mms/sdc/public/) diffuse les vingt fichiers de niveau 2 identifiés dans [sha256.json](sha256.json). L’intervalle commun va du 16 octobre 2015 à 13 h 05 min 30 s UTC jusqu’à 13 h 07 min 30 s. Il entoure la [traversée de la magnétopause étudiée par Burch et al.](https://doi.org/10.1126/science.aaf2939). Les quatre sondes sont espacées de 11,27 à 15,53 km.

| Produit | Grandeurs retenues en axes GSE | Cadence | Sélection |
| --- | --- | --- | --- |
| EDP DCE v2.2.0 | Eₓ, Eᵧ, E_z en mV/m, sondes dans le plan et sur l’axe | 8 192 Hz | qualité 3 et masque 0 |
| FGM v4.18.1 sur MMS1, v4.18.0 sur MMS2–4 | Bₓ, Bᵧ, B_z en nT | 128 Hz | indicateur 0 et gamme basse |
| MEC v2.0.2 | positions en km, vitesses en km/s | 30 s | éphémérides, aucun champ modélisé |
| FPI DES et DIS v3.3.0 | densités et vitesses électroniques et ioniques | 30 et 150 ms | indicateurs d’erreur nuls |

Les fichiers DCE 3D contiennent le champ axial issu des sondes. Le produit DCE2D qui reconstruit une composante sous l’hypothèse E·B = 0 est exclu. Les étalonnages croisés EDP avec FPI et EDI limitent l’indépendance expérimentale.

[prepare.py](prepare.py) contrôle les empreintes, les unités, les temps TT2000, les bornes des variables et les indicateurs. Il recentre les temps de début d’accumulation FPI de 15 et 75 ms. Il intègre les interpolants linéaires sur les mêmes intervalles, sans extrapolation. Chaque différence temporelle est la variation entre les deux bornes divisée par la durée. Une mesure invalide utilisée dans l’intégrale ou à une borne exclut l’intervalle du contrôle concerné, tout comme une lacune dépassant 1,1 période ou 31 s pour MEC.

Les intervalles de 300 ms couvrent deux intégrations ioniques et dix électroniques en durée. Sur 400 intervalles, 313 ont des champs valides aux quatre sommets et 254 ont aussi les moments de particules. Certaines fenêtres proches de la traversée sont rejetées. Les intervalles contigus ne sont pas statistiquement indépendants.

## Calcul et résultats

Python calcule les gradients par pseudo-inverse des quatre positions centrées, sans imposer de contrainte de divergence. Le conditionnement maximal vaut 1,47. Quatre points déterminent un champ affine sans degré de liberté pour estimer sa courbure. Le [calcul Rust](replay.rs) reconstruit séparément les gradients par les vecteurs réciproques du tétraèdre et les projette sur les arêtes et faces du maillage de Yee existant. Seul le voisinage intérieur intervient. On extrait les dérivées locales après un pas de calcul à nombre de Courant 0,5 avec une unité de longueur par cellule de 1 km et une unité de champ de 1 nT. La série de 300 ms ne sert jamais de pas d’intégration de Yee. Il n’y a aucune simulation de propagation entre satellites.

Les chiffres suivants sont des racines des moyennes des normes au carré, notées RMS. Les rapports divisent deux RMS calculées sur les mêmes fenêtres. Ils n’expriment aucune probabilité de validité.

| Loi | Mesure principale à 300 ms | Interprétation |
| --- | --- | --- |
| Gauss magnétique | RMS(div B) = 0,0171 nT/km, RMS(∇B) = 0,1867 nT/km en norme de Frobenius | Rapport de 9,16 %. La résolution spatiale et les erreurs intersondes limitent la conclusion. |
| Faraday | RMS(dB/dt) = 10,28 nT/s, RMS(dB/dt + rot E) = 237,28 nT/s | L’écart vaut 23,08 fois le signal. L’inversion du signe donne 237,46 nT/s. Le signe ne se distingue guère ici. |
| Ampère-Maxwell | RMS(rot B / μ₀) = 160,56 nA/m², écart à J + ε₀ dE/dt de 75,52 nA/m² | Accord partiel avec un écart relatif de 47,04 %. Le courant de déplacement vaut 0,000082 nA/m² RMS, trop faible pour isoler ce terme. |
| Gauss électrique | ε₀ div E / e donne 7,74 × 10⁻⁶ cm⁻³ RMS contre 0,933 cm⁻³ pour nᵢ − nₑ | L’échelle des erreurs statistiques de densité atteint déjà 0,167 cm⁻³. La charge nette ne peut pas être résolue ici. |

Le courant utilise la moyenne des flux e(nᵢvᵢ − nₑvₑ) avec des ions supposés simplement chargés. On ne force pas la quasi-neutralité. La soustraction du terme de rotation fourni par FPI donne 59,76 % d’écart pour DES seul et 55,08 % pour DES et DIS. Ce filtrage peut retirer du signal physique. Le diagnostic de densité est la RMS de la moyenne intersondes des erreurs de densité ionique et électronique combinées en quadrature, sans prétendre fournir un intervalle de confiance.

| Durée | Champs valides | Avec FPI | Gauss B / gradient | Faraday / variation de B | Ampère / courant issu de B |
| --- | ---: | ---: | ---: | ---: | ---: |
| 150 ms | 674 / 800 | 553 | 11,40 % | 24,54 | 50,42 % |
| 300 ms | 313 / 400 | 254 | 9,16 % | 23,08 | 47,04 % |
| 600 ms | 139 / 200 | 107 | 7,17 % | 25,35 | 47,23 % |

### Courant sous hypothèse de quasi-neutralité

[Le second calcul](current.rs) repart des [1 016 relevés sonde-fenêtre](current.csv) des mêmes 254 fenêtres. On forme séparément pour chaque espèce s le flux moyen Fₛ = ⟨nₛ vₛ⟩ et la densité moyenne Nₛ = ⟨nₛ⟩. Le calcul principal utilise e(Fᵢ − Fₑ). Si les deux espèces partagent une densité N, on peut aussi estimer le courant par e N (Fᵢ/Nᵢ − Fₑ/Nₑ). Le choix de N s’applique localement avant la moyenne entre sondes. Le courant de déplacement reste inclus. Aucun gain ni décalage temporel n’est ajusté.

| Densités utilisées | Écart RMS relatif à rot B / μ₀ |
|---|---:|
| Flux mesurés séparément | 47,04 % |
| Densité électronique | 33,31 % |
| Densité ionique | 34,84 % |
| Moyenne des deux densités | 33,92 % |

Avec N = Nₑ, le résidu vaut 53,49 nA/m² RMS. Les cinq blocs chronologiques de 24 s, comprenant respectivement 26, 42, 64, 59 et 63 fenêtres complètes, donnent 32,68 %, 35,99 %, 40,80 %, 32,24 % et 34,28 %. Chacun améliore le résultat brut de son bloc. Ces comparaisons explorent la sensibilité aux densités mesurées. **La quasi-neutralité supposée ne peut pas servir de vérification de Gauss électrique.**

### Durée d’intégration sur un support identique

[Le test Rust](current.rs) regroupe les fenêtres consécutives du même segment de mesures. Les 34 segments sont découpés à partir de leur début. On garde 55 groupes complets de 1,2 s et on recalcule chaque échelle sur ces mêmes 66 s, sans traverser de lacune. Les données sont moyennées par sonde avant de recalculer les gradients et les courants. [Le contrôle Python](integration.py) repart des CDF par intervalles de 150 ms et fournit aussi Faraday.

| Durée | Fenêtres | Ampère brut | Ampère avec Nₑ | Résidu avec Nₑ en nA/m² | Faraday / signal |
|---:|---:|---:|---:|---:|---:|
| 150 ms | 440 | 49,71 % | 37,32 % | 63,24 | 16,77 |
| 300 ms | 220 | 47,52 % | 32,75 % | 53,06 | 13,58 |
| 600 ms | 110 | 48,74 % | 31,26 % | 46,66 | 14,80 |
| 1 200 ms | 55 | 49,82 % | 27,64 % | 37,29 | 16,52 |

Le lissage atténue aussi le signal de référence. Le rapport d’Ampère avec les sources brutes et celui de Faraday se dégradent entre 300 et 1 200 ms. En conservant les 254 fenêtres initiales avec pondération des groupes incomplets par leur durée, le rapport d’Ampère avec Nₑ atteint 28,5 % à la durée cible de 1,2 s. Les 77 groupes incluent alors 22 groupes plus courts.

### Limites instrumentales

L’analyse principale approxime un référentiel commun en translation avec les sondes. GSE précise les axes. Pour l’hypothèse alternative d’un champ électrique déjà terrestre, on retire (u·∇)B de la dérivée mesurée le long du barycentre de vitesse u. Le rapport de Faraday passe de 23,08 à 22,96. La correction analogue pour le courant de déplacement vaut 1,27 × 10⁻⁶ nA/m² RMS.

À titre de sensibilité, le facteur géométrique maximal de 0,3683 km⁻¹ est la somme des normes des vecteurs réciproques. Avec les valeurs indicatives du [guide EDP, §4.2](https://lasp.colorado.edu/mms/sdc/public/datasets/fields/EDP_Data_Products_Guide_v1.3.pdf) de 0,5 mV/m par axe du plan de rotation et 1 mV/m sur l’axe, une majoration triangulaire conditionnelle atteint 451 nT/s pour rot E. Pour les estimations préliminaires du champ TEXT des CDF FGM de 0,1 nT dans le plan et 0,15 nT sur l’axe, elle atteint 60,4 nA/m² pour rot B / μ₀. Ces ordres de grandeur ne sont ni des seuils d’acceptation, ni des écarts-types mesurés. Les effets de calibration, de synchronisation et de structure sous la maille restent à séparer.

Voir le [manuel de calibration MMS](https://doi.org/10.48322/vshd-sv21), notamment les sections 4.5.7.7, 8.2.3, 8.4 et 11.4.3, et les [limites de la méthode à quatre sondes](https://doi.org/10.1029/2021JA029538).

## Deux autres traversées et intégrales de surface

[Le second jeu](sha256-20151104.json) commence le 4 novembre 2015 à 04 h 57 min 40 s UTC et dure 108 s. [Le troisième](sha256-20170711.json) commence le 11 juillet 2017 à 22 h 33 min 30 s UTC et dure 120 s. Il recouvre [la traversée de la queue magnétique étudiée par Torbert et al.](https://doi.org/10.1126/science.aat2998). Chaque manifeste donne les versions exactes des vingt fichiers. La sélection conserve les exigences instrumentales du premier cas.

À 300 ms, le contrôle de divergence magnétique peut utiliser les quatre magnétomètres même lorsque E ou les particules sont indisponibles. La colonne Gauss B ci-dessous prend donc toutes les fenêtres magnétométriques valides. La comparaison initiale sur les 313 fenêtres communes du 16 octobre reste inchangée. Les rapports de Faraday et d’Ampère sont exprimés en multiples du signal de référence.

| Date | B seul | Gauss B / gradient | E et B | Faraday 3D | Avec particules | Ampère 3D |
|---|---:|---:|---:|---:|---:|---:|
| 16 oct. 2015 | 400 | 9,72 % | 313 | 23,084 | 254 | 0,470 |
| 4 nov. 2015 | 360 | 14,56 % | 258 | 5,273 | 0 | — |
| 11 juil. 2017 | 400 | 11,96 % | 0 | — | 0 | — |

Le 4 novembre, les mesures électroniques de MMS4 sont toutes signalées par le bit 0 de DES. Le 11 juillet, MMS4 porte le bit 8 de l’EDP (configuration asymétrique, qualité au plus 2). Sur cette traversée l’abscisse GSE sort aussi du domaine de validité publié pour la position MEC. On utilise les positions définitives fournies avec FGM, dans leur domaine de validité et aux temps `Epoch_state`. Les vitesses restent celles de MEC. Le rapport `magnetic_only` compare aussi le courant déduit de B à celui des particules lorsqu’ils sont disponibles, en omettant explicitement le déplacement. Une grandeur indisponible apparaît comme `null` dans le JSON.

**Contrôle normal sur trois sondes.** Pour chaque face on intègre E et B sur les trois arêtes orientées par la règle du trapèze, puis on divise par l’aire. Les dérivées et le courant sont projetés suivant la normale et moyennés sur les trois sommets. On utilise un triangle figé dans le repère commun à chaque fenêtre. Les résultats des quatre faces sont dans `metrics.json`. Le test Rust reprend systématiquement la face MMS1–2–3. Il prolonge le champ linéairement dans le plan, avec dérivée normale nulle, et évalue le rotationnel par Yee. Sa composante normale est indépendante du prolongement. Aucune valeur de la quatrième sonde n’intervient dans ce calcul.

| Date | Fenêtres E et B | Faraday normal | Avec particules | Ampère normal |
|---|---:|---:|---:|---:|
| 16 oct. 2015 | 324 | 22,929 | 265 | 0,533 |
| 4 nov. 2015 | 290 | 2,507 | 181 | 0,775 |
| 11 juil. 2017 | 315 | 28,464 | 123 | 0,438 |

Les contrôles sur une face testent une composante. Ils ne remplacent ni les trois composantes vectorielles, ni une mesure de charge dans un volume fermé. Sur les quatre faces du premier événement, Faraday varie de 20,20 à 25,97 fois la variation observée. Retirer une sonde ne suffit donc pas à expliquer le défaut.

## Cinq pics magnétiques du 4 novembre 2015

[Le test hors ligne](peaks.rs) lit [20 lignes de mesures complexes](peaks.csv) issues de [44 CDF](sha256-peaks.json). Les cinq fenêtres de deux secondes ont été retenues sur B et la géométrie avant comparaison avec E. Sur les 38 épisodes FGM du jour, 2 037 fenêtres à secondes UTC paires sont exploitables avec conditionnement inférieur à 3. On classe les pics de dB/dt moyen entre 1 et 30 Hz, après retrait de tendance affine et pondération de Hann. On exige une étendue des phases intersondes de 0,3 à 1 radian, un rapport norme de la moyenne sur moyenne des normes des amplitudes complexes de B supérieur à 0,95 et une longueur d’onde apparente supérieure à six fois la distance maximale entre sondes. Les cinq pics les plus intenses parmi les 616 admissibles sont tous conservés. Cette sélection exploratoire favorise les fortes variations de B.

[Le programme](peaks.py) repart des cinq dates et fréquences fixées et conserve 1 113 intervalles de 1/128 s sur 1 280 après contrôle commun. Pour E, B et ΔB/Δt, on applique la même projection complexe à la fréquence sélectionnée, avec retrait de moyenne pondérée et fenêtre de Hann renormalisée sur les intervalles valides. La géométrie utilisée par Rust est celle des positions moyennes sur ces intervalles. Le calcul du rotationnel avant projection avec géométrie variable donne également 1,373 à trois décimales.

| Début UTC | Hz | Intervalles | Écart direct | Onde plane avec k issu de E | Onde plane avec k issu de B |
|---|---:|---:|---:|---:|---:|
| 05 h 03 min 12 s | 1 | 239 | 0,651 | 0,416 | 0,241 |
| 04 h 35 min 06 s | 1 | 218 | 0,669 | 0,709 | 0,531 |
| 04 h 38 min 56 s | 1,5 | 256 | 1,762 | 0,924 | 0,468 |
| 06 h 11 min 58 s | 2 | 204 | 2,470 | 1,795 | 0,684 |
| 08 h 06 min 22 s | 1 | 196 | 1,047 | 0,726 | 0,589 |
| **Normes cumulées** | | **1 113** | **1,373** | **0,935** | **0,499** |
| Signe inversé | | | 2,435 | 2,296 | 1,974 |

Le calcul direct repose sur les différences spatiales de E. Sous l’hypothèse supplémentaire d’une seule onde plane, le gradient de la phase relative à la moyenne fournit k, puis ∂ᵢEⱼ = i kᵢ Eⱼ. Le dernier modèle réutilise B pour déterminer k et perd donc l’indépendance vis-à-vis de la dérivée à prédire. **Le signe de Faraday est favorisé, la fermeture quantitative reste insuffisante.** Les trois colonnes portent sur les mêmes cinq pics. Elles ne corrigent pas le résultat sur le 16 octobre. Le rapport de divergence magnétique au gradient sur ces cinq pics vaut 9,28 %.

Les [deux expériences sur bobines](../coils/README.md) apportent un contrôle séparé des amplitudes dans des géométries connues.

## Interpolation entre sondes

[Le programme Rust](spatial.rs) lit [1 364 lignes](spatial.csv) extraites de [140 CDF](sha256-spatial.json) du 4 novembre 2015. Les deux premiers groupes de cinq pics sont sélectionnés sur B. Les sept autres épisodes sont distincts et couvrent 246 fenêtres de deux secondes sans recouvrement, entre 07 h 19 et 08 h UTC. On conserve 55 940 intervalles de 1/128 s sur 62 976 avec un masque de qualité commun aux quatre sondes. Les épisodes appartiennent tous à la même journée.

On masque chaque sonde à tour de rôle. Les trois autres déterminent la fréquence dominante de la moyenne de ΔB/Δt entre 1 et 30 Hz après retrait d’une tendance affine et pondération de Hann. À cette fréquence, on projette E, B et D = ΔB/Δt sur les mêmes intervalles valides. Une fenêtre peut nécessiter plusieurs fréquences selon la sonde masquée. Les bits 1, 2, 4 et 8 de la colonne `targets` indiquent les sondes à prédire pour chaque fréquence. Chaque couple fenêtre et cible intervient une seule fois.

Sous l’hypothèse locale d’une onde de phase exp(iωt + i k·r), on estime un vecteur réel k par minimisation de Σ ‖Dⱼ + i 1 000 k × Eⱼ‖² sur les trois sondes voisines. Les positions sont en km, E en mV/m, D en nT/s et k en rad/km. Le test refuse les systèmes singuliers. On prédit D à la position r de la cible par la moyenne des Dⱼ exp(i k·(r − rⱼ)). Pour le témoin magnétique, les phases de B déterminent la partie tangentielle de k et on minimise Σ |k·Bⱼ|² pour sa composante normale. Pour les sept autres épisodes, la cible fournit sa position et ses indicateurs de validité. Sa mesure de D sert au calcul de l’erreur après prédiction.

| Groupe | Cibles | Moyenne des voisins | Phases de B | Avec Faraday | Signe de k inversé |
|---|---:|---:|---:|---:|---:|
| Cinq pics initiaux | 20 | 30,37 % | 29,12 % | 23,79 % | 42,45 % |
| Cinq autres pics | 20 | 30,50 % | 32,70 % | 29,47 % | 45,43 % |
| Sept épisodes distincts | 984 | 60,93 % | 54,03 % | 52,32 % | 74,08 % |

L’erreur divise la norme des différences complexes cumulées par la norme des mesures cibles. Les quatre prédictions d’une fenêtre partagent des données. Dans un second calcul par décomposition en valeurs singulières avec interpolation cubique de l’orbite et moyenne des valeurs de B aux deux bornes, le témoin magnétique donne 54,04 % et l’inversion 52,32 %. L’inversion améliore la moyenne simple dans les sept épisodes et le témoin magnétique dans quatre. **La prédiction repose toujours sur le signal magnétique des voisins.**

### Raffinement spatial sur les trois voisines

[La descente récursive](refine.rs) part de l’estimation de k par Faraday. Au niveau j de 0 à 15, elle essaie les 27 corrections obtenues avec −δ, 0 ou +δ sur chaque axe, avec δ = 1/(R 2ʲ) et R la distance quadratique moyenne des trois voisines à leur centre en km. Elle conserve k en cas d’égalité avec le meilleur coût. Le solveur vérifie chaque optimum local et le test rejette une descente interrompue. Le minimum continu global n’est pas garanti.

Au résidu quadratique de Faraday sur les trois voisines s’ajoute la dispersion de leurs D après compensation de phase. La variante transversale ajoute R² Σ |k·Dⱼ|² pour pénaliser une divergence magnétique incompatible avec l’onde plane. Chaque terme a la même unité. Les valeurs de champ de la sonde masquée n’interviennent dans aucun choix. Sa position sert ensuite au transfert. Les chiffres indiquent l’erreur relative cumulée sur les mêmes 984 cibles.

| Niveaux | Sans pénalité transversale | Avec pénalité transversale |
|---:|---:|---:|
| 0 | 52,3239 % | 52,3239 % |
| 1 | 52,3239 % | 52,3239 % |
| 2 | 52,3164 % | 52,3155 % |
| 4 | 52,5630 % | 52,4351 % |
| 8 | 52,3982 % | 52,1573 % |
| 16 | 52,3894 % | 52,1537 % |

Avec transversalité, cinq épisodes sur sept s’améliorent. Le gain agrégé de 0,1702 point est faible. Le coût sur les voisines peut baisser alors que l’erreur sur la cible monte. Cette comparaison exploratoire réutilise les épisodes connus et n’apporte pas de nouvelle mesure indépendante de Faraday.

### Contrôle direct aux mêmes fréquences

Les quatre sondes permettent en parallèle une estimation affine de rot E et de div B au barycentre, sans ajustement d’onde. Pour chaque fenêtre, on pondère les carrés à chaque fréquence par le nombre de cibles correspondant, soit un poids total de quatre. On compare −rot E à la moyenne des D mesurés, avec les mêmes conventions que pour les cinq pics initiaux. Le rapport magnétique divise la norme de div B par celle du gradient de B.

| Groupe | Résidu de Faraday / signal | Signe inversé | Divergence magnétique / gradient |
|---|---:|---:|---:|
| Cinq pics initiaux | 1,373 | 2,435 | 9,28 % |
| Cinq autres pics | 1,418 | 2,264 | 10,82 % |
| Sept épisodes distincts | 2,655 | 3,423 | 17,59 % |

Ce contrôle porte sur une dérivée au barycentre et le précédent sur l’interpolation vers une sonde. Leurs dénominateurs et leurs observables diffèrent. **Sur les sept épisodes, le résidu direct dépasse le signal même avec le bon signe.**

### Faraday à partir de E avec un épisode entier réservé

Sur les 246 fenêtres précédentes, on note D la moyenne des quatre ΔB/Δt et F le terme −rot E obtenu par le pas de Yee. Le rapport est ‖F − D‖ / ‖D‖. Les normes portent sur les vecteurs complexes concaténés avec la pondération précédente. Une prédiction nulle donne 100 %. Les valeurs RMS ci-dessous concernent les coefficients spectraux.

**Le résidu direct reste à 265,50 %.** La norme RMS de F atteint 160,26 nT/s pour 55,35 nT/s observés. Le cosinus réel du produit hermitien global vaut 0,403. En décomposant séparément chaque couple fenêtre-fréquence, la somme pondérée des carrés des différences de normes représente 61,3 % de l’erreur quadratique. Direction et phase expliquent le reste. La sortie Y en axes GSE porte 56,8 % de l’erreur quadratique. Les quatre sommets déterminent le gradient affine sans renseigner la courbure entre eux. Les données ne séparent pas une structure spatiale non résolue d’une erreur différentielle des instruments.

[Le test Rust](faraday.rs) conserve cette référence et ajuste un estimateur de D. À fréquence fixée, la prédiction reçoit uniquement E et les positions. Pour les pics, la sélection de fréquence utilise toujours les mesures magnétiques. Le contrôle à 2 Hz supprime cette dépendance. Chaque comparaison conserve le masque commun, la fenêtre de Hann, la phase et le dénominateur de référence correspondants.

Avec m la moyenne des quatre E, P la moyenne de leurs normes au carré, Gᵢ le vecteur réciproque du sommet i et W = diag(1, 1, 0,5), on calcule

```text
Q = ‖m‖² / P
k = Σ Gᵢ Im(Eᵢ · conj(m)) / P
F(W) = −1 000 Σ Gᵢ × (W Eᵢ)
D̂ = √(f / 1 Hz) [−1 000 i (a eₓ + b k) × (W m) + c Q F(W)]
```

Q mesure la part commune aux quatre champs électriques. La direction X en GSE, l’atténuation de Z et la dépendance en fréquence sont des hypothèses empiriques explorées sur les sept épisodes de 07 h. Le facteur 1 000 convertit les mV/m par km en nT/s. Le poids a est en km⁻¹, b et c sont sans dimension. Ces poids ne sont pas des constantes de Maxwell ni un étalonnage des capteurs. Le premier terme peut prédire une variation même pour quatre E identiques, car il suppose une phase de propagation entre les sondes.

La descente native part de zéro. À chacun des 16 niveaux elle vérifie le meilleur des 27 déplacements locaux, sous contrainte de poids positifs ou nuls. Les pas initiaux de 0,01 km⁻¹, 0,2 et 0,2 diminuent de moitié à chaque niveau. Le coût est la somme pondérée des normes au carré de D̂ − D sur les seuls épisodes d’apprentissage. [Le calcul NumPy](faraday.py) utilise une pseudo-inverse spatiale, rejoue les grilles et compare le dernier point aux moindres carrés continus. Les niveaux raffinent les paramètres. La résolution des instruments reste la même.

| Données du 4 novembre 2015 | Brut | Gain scalaire seul | Niveau 1 | Niveau 4 | Niveau 8 | Niveau 16 | Signe opposé au niveau 16 |
|---|---:|---:|---:|---:|---:|---:|---:|
| 07 h, pics, un épisode sur sept réservé à tour de rôle | 265,50 % | 92,80 % | 79,52 % | 75,55 % | 75,36 % | 75,36 % | 151,75 % |
| 05 h, pics, sept autres épisodes | 206,02 % | 88,19 % | 73,27 % | 72,89 % | 73,13 % | 73,13 % | 149,50 % |
| 05 h, 2 Hz, mêmes fenêtres | 328,18 % | 96,42 % | 95,59 % | 91,32 % | 90,95 % | 90,96 % | 140,48 % |

Les sept épisodes de 05 h excluent le cas historique de 05 h 02. Les fichiers FGM avaient déjà servi à explorer les pics. Les mesures électriques de ces épisodes ont été ajoutées pour ce contrôle. Les 251 fenêtres ont 57 329 intervalles valides sur 64 256. On applique à ces deux projections de [holdout.csv](holdout.csv) les mêmes poids issus de 07 h, soit 0,0114221191 km⁻¹, 0,167694092 et 0,116168213. Le gain scalaire de référence vaut 0,139200.

Aux pics de 05 h, le cosinus passe de 0,502 à 0,685 et la norme prédite de 237 % à 62 % de la norme observée. L’atténuation contribue donc fortement à la baisse d’erreur. Le modèle bat le gain simple sur six épisodes sur sept. À 2 Hz, deux épisodes sur sept dépassent encore 100 %. Les résultats par épisode et par tranche de Q de largeur 0,25 sont fournis par `faraday.py`.

### Cinq bandes de fréquence sans sélection sur B

Les 59 fréquences de 1 à 30 Hz par pas de 0,5 Hz sont maintenant toutes utilisées dans chaque fenêtre. Les cinq bandes commencent à 1, 2, 4, 8 et 16 Hz. Les bornes supérieures sont exclues sauf 30 Hz. Les bins voisins ne constituent pas des répétitions indépendantes. [Le calcul de préparation](bands.py) conserve dans [bands.csv](bands.csv) les quinze produits scalaires réels distincts entre D, F et les trois termes de base par épisode et par bande. Cette compression préserve la fonction de coût quadratique pour tout triplet de poids.

La dégradation du modèle des pics à haute fréquence sur les épisodes de 05 h a motivé une seconde estimation. Le solveur refait ses 16 niveaux séparément sur chacune des cinq bandes des sept épisodes de 07 h. Les épisodes de 05 h font donc partie de l’exploration pour cette variante. Trois autres épisodes de 06 h sont réservés au contrôle final, sans ajustement sur leurs mesures.

| Toutes fréquences | Couples fenêtre-fréquence | Brut | Gain par bande | Poids des pics | Poids par bande | Poids par bande, signe opposé |
|---|---:|---:|---:|---:|---:|---:|
| 05 h, 251 fenêtres | 14 809 | 401,09 % | 95,99 % | 103,25 % | 89,22 % | 121,17 % |
| 06 h, 90 fenêtres | 5 310 | 470,33 % | 94,93 % | 111,12 % | 88,74 % | 127,45 % |

À 06 h, les fichiers commencent à 06 h 13 min 00 s, 06 h 20 min 14 s et 06 h 27 min 14 s. Pour couvrir le début de l’EDP de MMS2, la première série démarre un pas de 1/128 s après 06 h 13 min 04 s. Les 90 fenêtres conservent 20 413 intervalles communs sur 23 040. L’amplitude prédite vaut 45,4 % de celle observée. Dans la bande de 16 à 30 Hz, l’erreur atteint 99,80 % et l’amplitude tombe à 8,6 %. La prédiction apporte alors très peu d’information par rapport à zéro. **Les gains prédictifs ne démontrent pas la fermeture physique de Faraday.** Les trois groupes proviennent du même jour et aucun modèle de bruit étalonné ne permet de fixer un seuil d’accord.

### Gradients spatiaux de E sans calibrage sur B

[Le rejeu Rust](gradient.rs) repart des six différences de E entre satellites, pour chaque composante réelle et imaginaire. Il minimise la somme des carrés des écarts sur les arêtes. Les trois contrastes orthogonaux des quatre sommets forment une base du gradient affine sur un tétraèdre non aplati. Le pas initial vaut la moitié de l’étendue des quatre valeurs de la composante. Le solveur examine 27 déplacements locaux à chacun des 16 niveaux et divise le pas par deux. Aucune valeur magnétique n’intervient dans ce coût. Le pas de Yee donne ensuite −rot E, comparé à la dérivée de B. Aux pics, la sélection des fréquences reprend les triplets magnétiques du calcul initial.

| Niveau sur les 246 fenêtres d’origine | Écart du gradient à la solution affine | Résidu direct de Faraday |
|---:|---:|---:|
| 1 | 73,6937 % | 380,7751 % |
| 4 | 8,3800 % | 268,9248 % |
| 8 | 0,5253 % | 265,6186 % |
| 16 | 0,00198 % | 265,4984 % |
| Solution affine exacte | 0 % | 265,4978 % |

Les six arêtes contiennent trois différences indépendantes par composante. Un champ affine compatible avec les quatre mesures a un unique gradient. Ajouter des points interpolés ne fournit aucune observation de la courbure. Le contrôle direct reste inchangé à la précision du calcul.

**Hypothèse de phase commune.** On teste séparément une estimation du gradient qui suppose un même vecteur de retard spatial s, en s/km, dans chaque épisode et chaque bande. Le calcul utilise les 59 fréquences fixes, y compris pour estimer s aux pics. Soient G le gradient affine complexe, m le champ électrique moyen, P la moyenne des quatre normes électriques au carré et ω = 2πf. La fonction de coût additionne sur les fenêtres et fréquences de la bande les quatre écarts ‖G − iω s ⊗ Eⱼ‖² / (4ω²P). Sa partie variable est

```text
q = Im(G conj(m)) / (ω P)
L(s) = n ‖s‖² − 2 s · Σ q
G_phase = iω s ⊗ m
```

Le pas initial vaut la RMS des n vecteurs q. Les 16 niveaux utilisent uniquement ces statistiques électriques. Le rotationnel du gradient de phase est comparé aux mêmes D sans multiplicateur, décalage temporel ou correction instrumentale. Ce gradient peut s’écarter des différences électriques mesurées. Ainsi un champ affine réel variable en amplitude sans variation de phase donne s nul même si le véritable rotationnel est non nul.

Sur les 246 fenêtres d’origine, cette hypothèse donne **87,06 %** d’erreur aux pics. La norme prédite atteint 44,72 % de la norme de D et le cosinus vaut 0,494. Cette baisse provient en grande partie de l’atténuation. Elle ne modifie pas le résultat du contrôle direct.

### Vérification sur cinq dates

Les nouvelles dates du 1ᵉʳ décembre 2015, du 1ᵉʳ février et du 1ᵉʳ avril 2016 ont été choisies avant le calcul des écarts. Elles apportent deux segments de 60 s chacune, sélectionnés sur la couverture, les indicateurs instrumentaux et la géométrie. Ces six segments conservent 41 450 intervalles sur 46 080. Le 4 novembre regroupe ici les 17 épisodes et la traversée de 04 h 57. La ligne ne se limite donc pas aux 246 fenêtres initiales.

| Date UTC | Fenêtres | D aux pics, nT/s RMS | Résidu brut aux pics, nT/s RMS | Direct aux pics | Phase aux pics | Phase, 1 à 30 Hz |
|---|---:|---:|---:|---:|---:|---:|
| 16/10/2015 | 60 | 8,90 | 147,87 | 1 662,00 % | 151,73 % | 143,79 % |
| 04/11/2015 | 641 | 58,92 | 135,45 | 229,88 % | 85,83 % | 93,37 % |
| 01/12/2015 | 60 | 2,56 | 210,64 | 8 231,29 % | 233,56 % | 249,72 % |
| 01/02/2016 | 60 | 1,16 | 17,51 | 1 506,29 % | 152,44 % | 142,01 % |
| 01/04/2016 | 60 | 0,41 | 4,95 | 1 216,81 % | 100,24 % | 249,60 % |

Les faibles variations de B rendent les écarts relatifs très sensibles au dénominateur. Une prédiction nulle atteint 100 %. Seul le 4 novembre fait mieux sur ces deux supports avec l’hypothèse de phase commune. La convergence des gradients sur les arêtes est vérifiée sur les cinq dates. **Aucune réduction du résidu direct par raffinement seul n’est démontrée.**

[Le script](gradient.py) réutilise les 140 fichiers des bandes et [80 CDF complémentaires](sha256-gradient.json). Il produit les [sommes électriques et produits scalaires pour les scores](gradient.csv). Chaque ligne du même épisode et de la même bande conserve les mêmes statistiques électriques, quelle que soit la sélection pour le score. Le test lit les poids relatifs aux pics seulement après avoir calculé le gradient de phase. Pour le contrôle facultatif sur les 1 429 couples fenêtre-fréquence, l’option `--edges` fournit les positions, E et la moyenne des dérivées mesurées sur les quatre sondes.

## Reproduction depuis la racine du dépôt

Le programme de préparation a été vérifié avec Python 3.12, NumPy 2.3.5 et cdflib 1.3.17. L’option explicite `--download` récupère les CDF manquants via curl, environ 213 Mio. Sans cette option, il lit uniquement les fichiers locaux. Les tests Rust ne font aucun appel réseau.

```sh
dir=crates/this-inert-generator/tests/virtual_magnetic_field_core/mms
python3 -m venv target/mms-env
target/mms-env/bin/python -m pip install numpy==2.3.5 cdflib==1.3.17
target/mms-env/bin/python "$dir/prepare.py" target/mms-cdf target/mms-out --download
MMS_681_CSV="$PWD/target/mms-out/mms.csv" cargo test --release -p this-inert-generator \
  --test virtual_magnetic_field_core maxwell::mms -- --include-ignored --skip replay_all_measured_edges --nocapture
```

Le fichier `mms.csv` conserve les 1 600 lignes sonde-fenêtre, les drapeaux et des cellules vides pour les mesures rejetées. `diagnostics.csv` expose les écarts par fenêtre et `metrics.json` les trois durées d’intégration. Le test Rust vérifie l’empreinte du tableau, les effectifs et les écarts calculés en Python. **Un test vert signifie que les écarts sont reproduits. Il ne valide pas les quatre lois sur ces données.**

Pour la validation de la chaîne d’imagerie, il manque une expérience contrôlée sur le même objet avec les champs E et B vectoriels synchronisés, des conditions aux limites et sources documentées, des incertitudes de calibration et une acquisition indépendante permettant de contrôler la reconstruction.

Pour les deux autres traversées, relancer le même programme avec le sélecteur d’événement et un dossier de sortie distinct. Le test Rust identifie chaque tableau par son empreinte et contrôle les nombres de fenêtres, y compris les comparaisons indisponibles. Les tests de laboratoire et des cinq pics s’exécutent par défaut sans réseau. Les téléchargements suivants sont facultatifs.

```sh
target/mms-env/bin/python -B "$dir/test_prepare.py"
for event in 20151104 20170711; do
  target/mms-env/bin/python "$dir/prepare.py" target/mms-cdf "target/$event" --event "$event" --download
  MMS_681_CSV="$PWD/target/$event/mms.csv" cargo test --release -p this-inert-generator \
    --test virtual_magnetic_field_core maxwell::mms -- --include-ignored --skip replay_all_measured_edges --nocapture
done
target/mms-env/bin/python -B "$dir/peaks.py" target/mms-cdf target/peaks.csv --download
cmp target/peaks.csv "$dir/peaks.csv"
target/mms-env/bin/python -B "$dir/current.py" target/mms-cdf target/current.csv
cmp target/current.csv "$dir/current.csv"
target/mms-env/bin/python -B "$dir/integration.py" target/mms-cdf --out target/integration.csv
target/mms-env/bin/python -B "$dir/spatial.py" target/mms-cdf target/spatial.csv --download
cmp target/spatial.csv "$dir/spatial.csv"
target/mms-env/bin/python -B "$dir/spatial.py" target/mms-cdf target/holdout.csv --holdout --download
cmp target/holdout.csv "$dir/holdout.csv"
target/mms-env/bin/python -B "$dir/faraday.py" > target/niveaux.csv
target/mms-env/bin/python -B "$dir/bands.py" target/mms-cdf target/bands.csv --download
target/mms-env/bin/python - target/bands.csv "$dir/bands.csv" <<'PYTHON'
import csv, sys
import numpy as np
a, b = [list(csv.reader(open(p))) for p in sys.argv[1:]]
assert a[0] == b[0] and len(a) == len(b) == 86
for r, s in zip(a[1:], b[1:]):
    assert r[:5] == s[:5]
    np.testing.assert_allclose(np.array(r[5:], float), np.array(s[5:], float), rtol=1e-8, atol=1e-4)
PYTHON
target/mms-env/bin/python -B "$dir/gradient.py" target/mms-cdf target/gradient.csv --edges target/edges.csv --download
MMS_GRADIENT_CSV="$PWD/target/edges.csv" cargo test --release -p this-inert-generator \
  --test virtual_magnetic_field_core replay_all_measured_edges -- --ignored --nocapture
```

## Provenance et crédits MMS

Cette analyse indépendante dérive des données de niveau 2 des quatre satellites de la mission NASA Magnetospheric Multiscale. Nous remercions les équipes MMS-SMART, les équipes de développement et d’opérations scientifiques, le [Science Data Center de l’Université du Colorado](https://lasp.colorado.edu/mms/sdc/public/) pour l’accès aux fichiers CDF et les équipes instrumentales suivantes.

- FGM — C.T. Russell, W. Magnes, H. Wei, K.R. Bromund, F. Plaschke, D. Fischer, R.J. Strangeway, H.K. Leinweber, H.U. Eichelberger, B.G. Huang, G. Lu, J.L. Burch.
- EDP — R.E. Ergun, P.-A. Lindqvist, R.B. Torbert, N. Ahmadi, D.B. Graham, J.L. Burch.
- FPI DES et DIS — D.J. Gershman, B.L. Giles, C.J. Pollock, T.E. Moore, J.L. Burch.
- MEC — M.G. Henderson, S.K. Morley, J.L. Burch.

Les [règles d’utilisation de MMS](https://lasp.colorado.edu/mms/sdc/public/about/) demandent de signaler les limites et les versions utilisées et de distinguer les produits dérivés des produits officiels. Les fiches NASA SPASE des vingt collections indiquent [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) pour les données diffusées par le Space Physics Data Facility de la NASA. Les DOI ci-dessous identifient les collections. Le nom de fichier versionné et son empreinte SHA-256 identifient chaque extrait du catalogue [MMS SDC](https://lasp.colorado.edu/mms/sdc/public/about/how-to/).

| Produit L2 | MMS1 | MMS2 | MMS3 | MMS4 |
|---|---|---|---|---|
| FGM | [pj0n-m695](https://doi.org/10.48322/pj0n-m695) | [ggx2-zg64](https://doi.org/10.48322/ggx2-zg64) | [y55w-eb74](https://doi.org/10.48322/y55w-eb74) | [257w-3j79](https://doi.org/10.48322/257w-3j79) |
| EDP | [rxbn-r719](https://doi.org/10.48322/rxbn-r719) | [pktt-ww31](https://doi.org/10.48322/pktt-ww31) | [zn13-qd40](https://doi.org/10.48322/zn13-qd40) | [zpw3-4w58](https://doi.org/10.48322/zpw3-4w58) |
| DES | [6172-zw20](https://doi.org/10.48322/6172-zw20) | [tryj-n584](https://doi.org/10.48322/tryj-n584) | [8ypa-ba28](https://doi.org/10.48322/8ypa-ba28) | [20ws-ge68](https://doi.org/10.48322/20ws-ge68) |
| DIS | [qggf-vr83](https://doi.org/10.48322/qggf-vr83) | [8az2-0h04](https://doi.org/10.48322/8az2-0h04) | [abk8-1g31](https://doi.org/10.48322/abk8-1g31) | [vchg-7r51](https://doi.org/10.48322/vchg-7r51) |
| MEC | [kte7-4922](https://doi.org/10.48322/kte7-4922) | [d8h8-nv79](https://doi.org/10.48322/d8h8-nv79) | [jbnc-zj48](https://doi.org/10.48322/jbnc-zj48) | [552n-er81](https://doi.org/10.48322/552n-er81) |
