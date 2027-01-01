# Physique de référence pour This — dépendances et ordre de qualification

## 1. Arbres audités et frontières

[This main](https://github.com/this-rs/this/tree/74b720c66b5cedbaf7e807f7620f8a2e57b7e667) au départ, commit `74b720c66b5cedbaf7e807f7620f8a2e57b7e667`, arbre `389683e3a0ca04a4ccb17433263f9a1cc060aabf`. Rust 2024 pour this-rs 0.0.10 et this-descriptor 0.0.1, Rust 2021 pour this-inert-generator 0.1.0. Les capacités de `this-descriptor/src/capabilities.rs` évaluent les politiques du front, celles de this-platform les permissions du système. Le catalogue du harnais concerne les outils. Aucun registre de lois physiques équivalent à celui de This-3D identifié sur cet arbre.

| Dépendance dans this-rs/this | Ce qu'elle qualifie | Réemploi et limite |
|---|---|---|
| [#679](https://github.com/this-rs/this/pull/679), intégré | `descent::{Question, Scales, Limits}`, refus remontant, recherche et preuve bornées | Budget global de pas distinct de la construction, de la relecture et du coût physique. Un meilleur plan prouvé concerne les coûts déclarés. |
| [#688](../experiments/recursive-boutures-witness), [#694](../experiments/scalable-boutures-witness), intégrés | Usages typés, dépendances versionnées, validation, invalidation, fermeture itérative, réouverture Obrain sur familles finies | Conserver le DAG et les révisions. Aucun catalogue universel ni droit d'exécuter des outils. |
| [#693](../experiments/cognitive-rhizome-bank), [#697](../experiments/active-boutures-witness), intégrés | Calibration séparée des faits, transfert réservé, choix de sonde sur famille synthétique, rejeu | Distinguer une observation, une pénalité et une exclusion. Aucune calibration transférée à une loi de la nature. |
| [#680](https://github.com/this-rs/this/blob/0a5134ae88852baf4ad111765166bd9e2de5cd06/crates/this-inert-generator/tests/material_scene_receipts.rs), ouvert | Membres, liaison matière et rugosité statiques, reçus relus avec `Answer::matches_theory` | Lier la propriété à sa source et révision. Une disponibilité ne donne aucune polarisabilité. |
| [#681](https://github.com/this-rs/this/blob/f761a36cd946c5f37d882472ff7e80f9a52667cf/crates/this-inert-generator/tests/virtual_magnetic_field_core/README.md), ouvert | Yee périodique homogène ε=μ=c=1, Δt<h/√3, Gauss, continuité, Poynting, sondes passives, inversion partielle | Témoin dans les tests. Les milieux dispersifs, interfaces et rétroaction restent ouverts. |
| [#722](composition-fractale.md), brouillon | `descent::composition`, ports, variantes, exclusions, projection par Theory, probe minimax, Session et Report | Dans le cumul, le solveur est celui du même arbre. Le témoin historique de #724 utilisait `abc1e6123e13073578e88f75a854cb8c0f107dcb` séparément. Hypothèses concurrentes, aucune exécution concurrente présumée. |

### This-3D et raccord optique

[This-3D 0.1.0](https://github.com/this-rs/this-3d/blob/07c073fc851797b4f25e66dcfb5f8c4d5fa072d2/Cargo.toml) à `07c073fc851797b4f25e66dcfb5f8c4d5fa072d2` épingle dans [son verrou](https://github.com/this-rs/this-3d/blob/07c073fc851797b4f25e66dcfb5f8c4d5fa072d2/Cargo.lock) this-inert-generator 0.1.0 à `0b4055e74e9425b2e986f4c369c59912f26b5b73`. [Cette version](https://github.com/this-rs/this/blob/0b4055e74e9425b2e986f4c369c59912f26b5b73/crates/this-inert-generator/src/lib.rs) expose `descent` et `resolve`, sans la composition de #722. [Surface](https://github.com/this-rs/this-3d/blob/07c073fc851797b4f25e66dcfb5f8c4d5fa072d2/crates/surface/src/lib.rs) emploie déjà `descent` par épaisseur, sur une géométrie donnée.

Le [registre This-3D](https://github.com/this-rs/this-3d/blob/07c073fc851797b4f25e66dcfb5f8c4d5fa072d2/docs/capabilities.json) (`this.capabilities/1`, 70 entrées) déclare `structures-materials` vérifié en Rust hors ligne, `clear-light` et `ray-tracing` pour le rendu, et `surface` expérimental. `coupling` couvre des bilans d’échange. Aucun de ces statuts ne qualifie une dynamique quantique ou relativiste.

Le raccord reste à qualifier séparément. Transmettre uniquement une propriété effective dans sa bande de validité, avec unités, incertitude et provenance. Pour [SceneV2](https://github.com/this-rs/this-3d/blob/07c073fc851797b4f25e66dcfb5f8c4d5fa072d2/docs/hybrid-optics.md), vérifier la conversion vers l’indice et l’atténuation sur une longueur en mètres. Contrôler les bilans et rejouer le témoin `liquid_light`. Les tests de This-3D n’ont pas été rejoués ici. Une image de synthèse n’est pas une observation indépendante.

## 2. Chemin critique

1. **P0.** Geler le contrat, la provenance, les unités et les domaines. Exiger un refus hors domaine, une réponse ouverte si le budget manque et le rejet d'un reçu périmé. Aucun changement de branche amont, de registre client ou de manifeste de production.
2. **P1.** En parallèle, vérifier une évolution à deux niveaux et des horloges inertielles, puis une géodésique circulaire sur métrique prescrite. Comparer à des oracles indépendants. Distinguer une erreur numérique, un postulat du modèle et une incompatibilité de mesure. Rejouer OPERA avant toute utilisation d'une observation pour éliminer une hypothèse.
3. **P2.** Réduire uniquement pour une observable nommée. État → populations → moyenne diagonale, ou propriété moléculaire fournie → loi constitutive → indice dans sa bande. Les deux chaînes sont distinctes. Un état à deux niveaux arbitraire ne détermine aucune propriété optique réelle. Bloquer les conversions implicites SI ↔ unités réduites. Requalifier tout changement de matériau, de calibration ou d'échelle.
4. **P3.** Tester le passage réseau → continuum pour un mode libre et la quantification d'un seul mode linéarisé. Toute prétention au-delà exige d'autres observables, une étude de coupure et une validation indépendante. La théorie M reste une question de recherche sans exécuteur.

## 3. Carte scientifique et oracles à exiger

| Domaine et statut physique | Hypothèses, calcul de référence et test qui peut échouer | Couplage encore ouvert |
|---|---|---|
| Quantique, cadre établi | ρ=(I+r·σ)/2, ‖r‖≤1. H=ℏωσz/2 constant et hermitien. L'évolution unitaire conserve trace, pureté et énergie. Mesure projective de σi, P(+)=(1+rᵢ)/2, variance 1−rᵢ². Vérifier ΔX ΔY≥abs(⟨Z⟩), précession analytique et convergence en pas. | Intrication entre sous-systèmes, instruments de mesure, couplage au bain et dissipation. Une projection sans lecture efface les cohérences, une lecture conditionne l'état. Oublier la phase préserve les moyennes diagonales ici seulement. |
| Matière et lumière, approximation | Une séparation électronique et nucléaire demande des échelles bien séparées. Exiger une polarisabilité isotrope réelle fournie, une densité, des incertitudes et une bande transparente. Lorentz–Lorenz, x=Nα/(3ε₀), (n²−1)/(n²+2)=x. Vérifier vide, monotonie, inverse et intervalle. | Calcul ab initio, résonances, absorption, anisotropie, corrélations denses et effets non locaux. Demander spectre et pertes avant extension. Aucune réaction chimique ni résolution Maxwell ajoutée. |
| Relativité restreinte, établie | Référentiels inertiels, β=v/c, intervalle (cΔt)²−Δx², orientation future et cône nul. Comparer l'horloge comobile à Δt√(1−β²), borner l'erreur de Δτ≈Δt. Une séparation spatiale ne porte pas de temps propre réel. | Les référentiels accélérés et la synchronisation expérimentale nécessitent d'autres données. |
| Relativité générale, solution particulière | Vide sphérique stationnaire, masse centrale fixe, particule test. Pour une orbite circulaire stable r>6GM/c², Ω²=GM/r³ en temps de Schwarzschild. Contracter la métrique avec la tangente, vérifier dτ/dt=√(1−3GM/(rc²)) et la limite faible. | Aucune intégration générale des équations d'Einstein, rétroaction, horizon ou métrique issue d'un rendu 3D. |
| Champs quantiques, cadre établi et réduction jouet | Un mode scalaire libre périodique vérifie ω²=m²+4 sin²(ka/2)/a² en unités naturelles sur réseau spatial. Tester la différence finie sur onde propre, la convergence quadratique vers m²+k² et le refus au-delà de Nyquist. | Une théorie effective exige k≪Λ, opérateurs autorisés, raccord des coefficients et erreur de troncature. Pas d'interaction, renormalisation numérique, production de particules ou vide complet. |
| Gravitation quantifiée, modèle jouet | Autour d'un fond plat fixé, une polarisation transverse sans trace libre se réduit à un oscillateur. Eₙ=ℏω(n+1/2) dans une boîte. Contrôler les espacements par l'algèbre des opérateurs d'échelle. | Ni observation de gravitons, ni quantification non perturbative de la géométrie. L'approximation perd les interactions et la rétroaction. |

**Horizon.** La gravité comme théorie effective permet des prédictions à basse énergie. Sa continuation ultraviolette reste ouverte. La supergravité à onze dimensions est une théorie classique supersymétrique construite mathématiquement. Son identification au régime de basse énergie de la théorie M est conjecturale. Les relations de dualité, la limite de couplage fort de type IIA avec une dimension supplémentaire, les objets étendus M2 et M5, le choix de compactification, la brisure de supersymétrie et les prédictions distinctives à quatre dimensions demandent des hypothèses supplémentaires. Aucune validation expérimentale générale de la théorie M. Ni une dualité dans un secteur contrôlé ni l'accord d'un oscillateur avec son oracle ne tranche ces problèmes.

### Sources primaires et portée

- [Schrödinger, 1926](https://doi.org/10.1002/andp.19263840404), [quatrième communication](https://doi.org/10.1002/andp.19263861802), [Born, 1926](https://doi.org/10.1007/BF01397477), [Robertson, 1929](https://doi.org/10.1103/PhysRev.34.163), [Bloch, 1946](https://doi.org/10.1103/PhysRev.70.460) pour les états, probabilités, incertitudes et précession.
- [Born et Oppenheimer, 1927](https://doi.org/10.1002/andp.19273892002), [Lorentz, 1880](https://doi.org/10.1002/andp.18802450406), [Yee, 1966](https://doi.org/10.1109/TAP.1966.1138693) pour les approximations moléculaires, la réfraction et le maillage de champ.
- [Einstein, 1905](https://doi.org/10.1002/andp.19053221004), [Einstein, 1916](https://doi.org/10.1002/andp.19163540702), [Schwarzschild, 1916, traduction](https://arxiv.org/abs/physics/9905030) pour les référentiels, la métrique et le vide sphérique.
- [Dirac, 1927](https://doi.org/10.1098/rspa.1927.0039), [Wilson, 1971](https://doi.org/10.1103/PhysRevB.4.3174), [Donoghue, 1994](https://arxiv.org/abs/gr-qc/9405057) pour les modes, l'échelle et la gravitation effective.
- [Parikh, Wilczek et Zahariade, équation (4)](https://arxiv.org/abs/2010.08205) pour la partie libre du mode tensoriel en boîte.
- [Cremmer, Julia et Scherk, 1978](https://doi.org/10.1016/0370-2693(78)90894-8), [Witten, 1995](https://arxiv.org/abs/hep-th/9503124), [Strominger, 1995](https://arxiv.org/abs/hep-th/9512059) pour la supergravité, les dualités et les branes.

## OPERA et LVD — réviser une inférence de mesure

On note Δt = TOF(c) − TOF(ν), en ns. Un signe positif correspond à une arrivée apparemment précoce. Pour les neutrinos relativistes du faisceau CNGS, Δt ≈ 0 est une hypothèse de référence à la résolution de ces expériences. Elle ne pose ni masse nulle ni égalité exacte des vitesses.

| Source primaire et échantillon | Écart publié (ns) | Δt (ns) | Stat. (ns) | Syst. (ns) | Δt / u calculé |
|---|---:|---:|---:|---:|---:|
| [OPERA, 22 septembre 2011, v1, conclusions](https://arxiv.org/abs/1109.4897v1), données 2009–2011 | +60,7 | +60,7 | 6,9 | 7,4 | +5,9993 |
| [OPERA, mai 2012, v2, équation (5.2)](https://arxiv.org/abs/1212.1276v2), neutrinos seuls | +0,6 | +0,6 | 0,4 | 3,0 | +0,1982 |
| [LVD, mai 2012, v2, équations (5) et (6)](https://arxiv.org/abs/1208.1392v2), 48 événements | +0,9 | −0,9 | 0,6 | 3,2 | −0,2764 |
| [LVD, même v2, « Note added in proof »](https://arxiv.org/pdf/1208.1392v2), délai CERN réétalonné | −0,3 | +0,3 | 0,6 | 3,2 | +0,0921 |

LVD définit son écart dans le sens inverse. Les deux lignes LVD décrivent les **mêmes événements**. Conserver les deux versions de l’étalonnage et n’utiliser que la dernière pour la comparaison révisée. OPERA 2012 est une nouvelle campagne, LVD un autre détecteur. Les deux utilisent le faisceau CNGS et partagent des sources d’erreur côté CERN. Aucune moyenne entre expériences sans covariance.

La dernière colonne fournit un contrôle numérique reproductible avec u = √(stat² + syst²), sous l’hypothèse de contributions non corrélées pour chaque résultat. Cette échelle indicative ignore tout biais inconnu. Elle ne donne aucune probabilité de validité d’une loi. LVD distingue plusieurs distributions d’erreur dans sa table I.

En 2011, l’écart met en tension la prédiction **et** l’hypothèse d’une chaîne de temps correctement étalonnée. Demander un étalonnage indépendant et une répétition sur un autre détecteur. Le [CERN, mises à jour des 23 février et 8 juin 2012](https://home.cern/fr/lexperience-opera-annonce-une-anomalie-dans-le-temps-de-vol-des-neutrinos-allant-du-cern-au-gran-sasso/) décrit deux effets de sens opposés, liés à l’oscillateur et à la connexion de la fibre optique. Le bilan de juin attribue l’anomalie à la chaîne optique et rapporte des résultats compatibles avec la limite lumineuse pour Borexino, ICARUS, LVD et OPERA. OPERA 2012 documente le suivi des deux effets (§2). Ces contrôles étayent la révision de l’étalonnage. À cette précision, les mesures de 2012 ne reproduisent pas l’avance de 2011. Conserver le constat initial et limiter la conclusion à ce régime. Le bilan du CERN synthétise les expériences et ne constitue pas un échantillon supplémentaire.

## 4. Ce qui constitue une observation

Les tests du [témoin Rust](../experiments/physics/README.md) comparent des calculs indépendants. Les expériences d'[Aspect, Dalibard et Roger](https://doi.org/10.1103/PhysRevLett.49.1804) sur les corrélations, de [Hafele et Keating](https://doi.org/10.1126/science.177.4044.168) sur les horloges et de [Fan et al.](https://doi.org/10.1103/PhysRevLett.130.071801) sur le moment magnétique de l'électron apportent des observations physiques dans des régimes précis. Leurs données ne sont pas entrées dans le témoin. En particulier, un spin isolé ne simule pas un test de Bell. Les seules valeurs expérimentales rejouées ici sont les écarts de temps publiés ci-dessus. Il n'y a pas de réanalyse des événements bruts.
