# Comparaison de Maxwell sur les observations des quatre sondes MMS

**La comparaison physique reste partielle.** Les mesures permettent de confronter les opérateurs locaux de la PR 681 aux champs d’un plasma spatial. L’écart de Faraday dépasse largement la variation magnétique observée, et la densité de charge nécessaire au contrôle de Gauss électrique est sous la résolution des moments de particules. Ce rejeu ne qualifie ni la réponse d’un matériau, ni un fantôme IRM, ni l’inversion de données cliniques.

## Mesures et sélection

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

### Limites instrumentales

L’analyse principale approxime un référentiel commun en translation avec les sondes. GSE précise les axes. Pour l’hypothèse alternative d’un champ électrique déjà terrestre, on retire (u·∇)B de la dérivée mesurée le long du barycentre de vitesse u. Le rapport de Faraday passe de 23,08 à 22,96. La correction analogue pour le courant de déplacement vaut 1,27 × 10⁻⁶ nA/m² RMS.

À titre de sensibilité, le facteur géométrique maximal de 0,3683 km⁻¹ est la somme des normes des vecteurs réciproques. Avec les valeurs indicatives du [guide EDP, §4.2](https://lasp.colorado.edu/mms/sdc/public/datasets/fields/EDP_Data_Products_Guide_v1.3.pdf) de 0,5 mV/m par axe du plan de rotation et 1 mV/m sur l’axe, une majoration triangulaire conditionnelle atteint 451 nT/s pour rot E. Pour les estimations préliminaires du champ TEXT des CDF FGM de 0,1 nT dans le plan et 0,15 nT sur l’axe, elle atteint 60,4 nA/m² pour rot B / μ₀. Ces ordres de grandeur ne sont ni des seuils d’acceptation, ni des écarts-types mesurés. Les effets de calibration, de synchronisation et de structure sous la maille restent à séparer.

Voir le [manuel de calibration MMS](https://doi.org/10.48322/vshd-sv21), notamment les sections 4.5.7.7, 8.2.3, 8.4 et 11.4.3, et les [limites de la méthode à quatre sondes](https://doi.org/10.1029/2021JA029538).

## Reproduction depuis la racine du dépôt

Le programme de préparation a été vérifié avec Python 3.12, NumPy 2.3.5 et cdflib 1.3.17. L’option explicite `--download` récupère les CDF manquants via curl, environ 213 Mio. Sans cette option, il lit uniquement les fichiers locaux. Les tests Rust ne font aucun appel réseau.

```sh
dir=crates/this-inert-generator/tests/virtual_magnetic_field_core/mms
python3 -m venv target/mms-env
target/mms-env/bin/python -m pip install numpy==2.3.5 cdflib==1.3.17
target/mms-env/bin/python "$dir/prepare.py" target/mms-cdf target/mms-out --download
MMS_681_CSV="$PWD/target/mms-out/mms.csv" cargo test --release -p this-inert-generator \
  --test virtual_magnetic_field_core maxwell::mms -- --include-ignored --nocapture
```

Le fichier `mms.csv` conserve les 1 600 lignes sonde-fenêtre, les drapeaux et des cellules vides pour les mesures rejetées. `diagnostics.csv` expose les écarts par fenêtre et `metrics.json` les trois durées d’intégration. Le test Rust vérifie l’empreinte du tableau, les effectifs et les écarts calculés en Python. **Un test vert signifie que les écarts sont reproduits. Il ne valide pas les quatre lois sur ces données.**

Pour la validation de la chaîne d’imagerie, il manque une expérience contrôlée sur le même objet avec les champs E et B vectoriels synchronisés, des conditions aux limites et sources documentées, des incertitudes de calibration et une acquisition indépendante permettant de contrôler la reconstruction.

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
