# Une tolérance commune pour plusieurs zones

Ce complément à #724 réutilise [les lois d'indice](src/registry.rs), [le matériau](src/material.rs) et la composition native de #722. [Le code](src/transfer.rs) qualifie une réduction de modèle par zone. La position des zones est fournie par l’hôte. Il n'y a pas de maillage dynamique ni de propagation entre zones.

## Contrat et loi de passage

Une `Frame` contient 1 à 8 canaux indépendants de longueur 1 m, stationnaires sur Δt entre 10⁻⁶ et 1 s. Chaque zone fournit une puissance entrante P en W, la densité entière de 1 à 128 interactions/m et le milieu. Le nombre d'interactions est N = densité × longueur. La densité décrit des rencontres physiques. Elle ne sert pas à compter les triangles du rendu. Le calcul accepte P = 0 ou 10⁻²⁵⁰ à 10⁶ W. La borne basse évite de publier une incertitude arrondie à zéro pour un flux sous-normal.

Pour une fraction de sortie T, les ports portent PT et P(1−T). Le bilan en joules intègre chaque port sur Δt. À l'échelle supérieure, sommer les puissances, puis les énergies. Si une fraction moyenne est requise, utiliser Σ(PT)/ΣP pour ΣP > 0, en gardant les milieux et les destinations distincts. Aucune moyenne arithmétique des indices. Éviter de compter une même énergie comme entrée indépendante de deux zones.

La demande impose Σᵢ |δPᵢ| ≤ ε en sortie. Utiliser des valeurs absolues empêche une erreur de signe opposé de masquer la première. Par conservation, le même majorant vaut séparément pour le second port. Les deux flux sont corrélés. Pour la zone i, la politique donne à chaque modèle une offre

    Bᵢ = Pᵢ [ Nᵢ Sᵢ (Uᵢ + Aᵢ + η) + η ],    η = 10⁻¹²
    Σ Bᵢ ≤ ε,    |δE_sortie| ≤ Δt Σ Bᵢ.

U borne l'incertitude d'entrée, A l'approximation locale et S la sensibilité par interaction. η est une marge numérique testée, sans preuve formelle de l'arrondi. Les milieux, le flux d'entrée, le nombre de contacts et Δt sont supposés correctement spécifiés. Un biais dans ces hypothèses sort de la garantie. Si même les modèles fins dépassent ε, il faut revoir les mesures, le domaine ou la tolérance. La précision ne se crée pas en augmentant un budget.

## 1. De l'indice à la puissance optique

Polarisation isotrope, milieu non magnétique transparent, propagation normale incohérente. Alternance vide et même diélectrique, sans absorption. Les phases sont perdues. Pas de prédiction d'interférences, de diffraction ni de résonance. Le contrat de #724 fournit x = N_mol α/(3ε₀) dans [l,h] ⊂ [0,0.05]. N_mol est la densité moléculaire en m⁻³, distincte de N.

- Modèle fin dans **cette approximation constitutive** de [Lorentz](https://doi.org/10.1002/andp.18802450406), n(x) = √((1+2x)/(1−x)). Le noyau prend le milieu de l'intervalle d'indices.
- Réduction diluée n₀(x) = 1 + 3x/2 au centre des x. Sur ce domaine, n′ ≤ 2 et |n″| ≤ 4 donnent U = h−l et A = 2h² pour le modèle dilué, A = 0 pour le fin. Ces bornes évitent d'évaluer n exact pour choisir la méthode.

Chaque face réfléchit la fraction R = ((n−1)/(n+1))² par les relations de Fresnel à incidence normale. Pour deux blocs réciproques sans pertes, la série des retours internes donne T₁₂ = T₁T₂/(1−R₁R₂). Ainsi 1/T₁₂−1 = (1/T₁−1)+(1/T₂−1). La réduction de N interfaces conserve les puissances aux bords avec

    r = R/(1−R) = (n−1)²/(4n),     T = 1/(1+Nr).

La dérivée absolue de T est N(1−1/n²)/(4(1+Nr)²) ≤ 0.04 N dans le domaine, d'où S = 0.04. L'[oracle](tests/support/oracle.rs) inverse la relation constitutive par 54 dichotomies et accumule la réflexion face par face, sans la formule réduite. Omettre les retours, permuter les ports ou remplacer 96 interfaces par une seule est détecté. La permutation conserve pourtant l'énergie.

## 2. Transfert à des contacts thermiques passifs

Autre famille synthétique, avec cinq zones, des puissances, densités et paramètres différents. L'excès de puissance advectée est P = débit massique × chaleur massique × (T_entrée−T_bain) ≥ 0. Le bain est à température imposée. Sur chaque contact identique, la variation de l'excès normalisé θ vérifie dθ/ds = −uθ, 0 ≤ s ≤ 1. u = conductance / débit de capacité thermique est un nombre d'unités de transfert par contact dans [l,h] ⊂ [0,0.05].

    uₘ = (l+h)/2,     T_fin = exp(−Nuₘ),     T_effectif = (1−uₘ)ᴺ.

La réduction correspond à un pas d'Euler par contact. Sur [0,1], |aᴺ−bᴺ| ≤ N|a−b| par factorisation. Comme 0 ≤ exp(−u)−(1−u) ≤ u²/2 et |d exp(−u)/du| ≤ 1, prendre S = 1, U = (h−l)/2 et A = h²/2 pour Euler, zéro pour la solution exponentielle. À échange total Nu constant, la borne de troncature décroît en 1/N. Le test double N de 8 à 128 et exige un rapport des erreurs entre 1.99 et 2.04. Ajouter des interactions identiques à u fixé constitue une autre expérience.

L'oracle intègre l'équation différentielle par RK4, 32 sous-pas par contact. Le calcul et les tests partagent avec l'optique la règle de budget, la norme, la tolérance et les contrôles de bilan. Seuls changent les opérateurs, les bornes locales et les données. Ce transfert est démontré pour ces deux familles, sans validation expérimentale d'un matériau ou d'un échangeur.

## Sélection, budget et réemploi

`Bank::advance` construit un seul `Problem`. Une partie par zone choisit entre deux variantes, puis un port commun intègre les flux. Les inégalités sur les sommes deviennent des exclusions minimales des ensembles de choix grossiers dont la borne dépasse ε. Leur validité vient de B_fin ≤ B_effectif. La compilation parcourt au plus 2⁸ masques sans optimiser les coûts. Cette borne empêche toute extrapolation à un monde entier. Un oracle exhaustif de test contrôle séparément le coût minimal pour les offres déclarées.

`Session::solve` de #722 optimise le coût, vérifie les usages et projette la proposition « au moins une zone doit être raffinée ». `Certain("refined")` signifie qu'aucune affectation entièrement grossière ne respecte les **bornes déclarées**. La projection ne prouve ni l'unicité des zones choisies ni la vérité de l'équation. Dans les deux exemples, l'oracle confirme aussi que le tout grossier échoue en erreur réelle.

Pour z zones et un budget global G, le tarif structurel H = z(8+4+2ᶻ) couvre l'admission, la consultation bornée du cache, la construction et le bilan. Réserver R = min(plafond noyaux, 5z) et donner à #722 s = ⌊(G−H−R)/2⌋ pas, plus s contrôles. Refus avant construction si la réserve ne tient pas. La facture est H + proposition + recherche + preuve + contrôles + noyaux exécutés. Elle reste ≤ G. Un noyau coûte 2 ou 5 unités selon le niveau, une lecture qualifiée coûte 1. Ces tarifs sont des hypothèses déterministes et ne mesurent ni des cycles ni un gain de temps. La construction native bornée relève du forfait. L'audit à froid et les oracles sont des appels séparés.

Le coût optimal est comparé au plafond commun **avant** de lancer les noyaux. Aucun résultat partiel n'est publié en cas de refus, d'incertitude du solveur ou d'absence de preuve d'optimalité. Le cache physique conserve le dernier pas réussi et compare par zone l'identifiant, la révision, le milieu et sa provenance, la puissance, la densité et la méthode. Il est distinct du cache de plans de #722. Une nouvelle tolérance réévalue toutes les bornes. Un changement de durée peut conserver un flux stationnaire, jamais son ancienne énergie. `Receipt::verify` vérifie le problème et le plan natifs, la comptabilité et le résultat recalculé à froid, lectures incluses. Les compteurs et l'origine des lectures ne constituent pas une attestation externe.

## Mesures reproductibles

Depuis ce dossier, exécuter `cargo test --release --locked --test transfer -- --nocapture`. Le script [qualify.sh](qualify.sh) rejoue deux fois le test `metrics` et compare les lignes numériques de `transfer.txt`. Le [test](tests/transfer.rs) fixe ε = 2 mW, Δt = 0.25 s, G = 2 000 000, plafond des noyaux = 40. Les témoins tout grossier et tout fin s'obtiennent en changeant seulement ε à 1 W et 10⁻⁸ W. Les coûts globaux comprennent donc des preuves différentes.

| Cas | Erreur L1 tout grossier | Erreur adaptative / borne | Zones fines | Coût noyaux adaptatif / tout fin | Coût global adaptatif / tout fin |
|---|---:|---:|---|---:|---:|
| Optique | 2.228637 mW | 0.180359 / 1.280000 mW | 3, 4 sur 4 | 14 / 20 | 3563 / 3680 |
| Thermique | 5.650553 mW | 1.219902 / 1.269800 mW | 1, 4 sur 5 | 16 / 25 | 3985 / 4139 |

| Cas | Entrée J | Sortie J | Oracle sortie J | Second port J | Résidu absolu J |
|---|---:|---:|---:|---:|---:|
| Optique | 1 | 0.9719230893 | 0.9718779997 | 0.0280769107 | 2.78 × 10⁻¹⁷ |
| Thermique | 1.2125 | 0.9539929587 | 0.9542979341 | 0.2585070413 | 1.11 × 10⁻¹⁶ |

Sur répétition, 4/4 puis 5/5 lectures qualifiées, coûts globaux 3443 et 3841. Après modification de la seule révision de la zone 2, 3/4 puis 4/5 lectures, coûts 3444 et 3842. Les preuves dominent ici le tarif total. Les contrôles incluent également deux zones individuellement admissibles qui dépassent ensemble ε, un refus après épuisement, une incertitude incompressible et un balayage de 200 demandes sur les deux familles. Cinq de ces demandes exigent 10⁻¹⁰ W pour 128 contacts thermiques, sous le plancher numérique de 1.29 × 10⁻¹⁰ W. Le refus y est attendu.

## Interfaces à exposer après revue

- **État partagé** — l'hôte associe le pas et l'identité spatiale à `Frame`, `Zone` et `Medium`. Il conserve les sources, la bande optique, les intervalles et les révisions. Le lecteur consomme `Balance` en W, `Transfer` en J et les deux `Offer` par zone. Il peut demander une meilleure observation si le plancher dépasse ε. Rejeter toute révision devenue obsolète avant application atomique des flux.
- **Optique 3D** — le [contrat SceneV2](https://github.com/this-rs/this-3d/blob/07c073fc851797b4f25e66dcfb5f8c4d5fa072d2/docs/hybrid-optics.md) peut recevoir un indice dans son domaine. Ne pas recopier T dans le paramètre de transmission qui précède le calcul de Fresnel. Un indice monochromatique ne fixe pas un spectre RGB. Le rendu ne mesure pas des joules.
- **Bilans 3D** — le [réseau de This-3D](https://github.com/this-rs/this-3d/blob/07c073fc851797b4f25e66dcfb5f8c4d5fa072d2/crates/lattice/src/network.rs) échange des quantités. Pour la chaleur, les deux banques reçoivent des écritures opposées de Δt × P_détournée en J. Déclarer les apports extérieurs et contrôler le sens vers le bain. Un hôte de jeu peut consommer le même reçu à la frontière d'un pas sans résoudre les particules des objets.
- **Frontière de preuve** — le calcul d'indice alimente réellement la propagation scalaire et les deux familles alimentent le bilan. Aucune exécution du Maxwell de #681, aucune inférence chimique, aucun branchement des clients. La compatibilité de code de #722 ne qualifie pas ces couplages. Aucune hypothèse de théorie M n'intervient.
