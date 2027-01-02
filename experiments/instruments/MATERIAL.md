# B — Dépôt d’eau et réflectance d’une surface

[Le banc Rust](src/material.rs) reçoit les mesures synthétiques d’un seul transfert terminé. Le nom de l’essai et les réponses de référence restent hors des entrées de mesure. Chaque appel coûte une lecture conventionnelle, sans équivalence en temps CPU. Les dix signatures de référence ont été calculées séparément des opérateurs. L’identification dans ce catalogue fini ne démontre ni l’unicité d’une cause dans la nature ni la validité d’un moteur de fluide.

## Montage analytique

Le support est connu. Les deux coupons sont initialement secs et le récipient d’eau est pesé par différence. On néglige l’évaporation et les gouttes encore en vol. L’eau est isotherme, de masse volumique 1 000 kg/m³ et de tension superficielle 72 mN/m. Les instruments idéaux donnent des mg entiers. Le domaine admet le repos et une impulsion de 12 mg à 600 ou 1 200 mm/s. Sur une longueur de référence de 1 mm, le nombre de Weber `ρ v² L / σ` vaut respectivement 0, 5 ou 20. Le collecteur de ce montage est étalonné à 0, 0 ou 2 mg d’éclaboussures sur ces points. Cette condition imposée ne prédit aucun seuil universel de fragmentation.

- La première balance mesure le dépôt reçu après l’impact. Son résidu est `dépôt + éclaboussures − entrée`.
- La seconde mesure la répartition finale. Son résidu est `film + pores + ruissellement + variation du bassin − dépôt`. Le film et le gain du bassin sont mutuellement exclusifs. Une erreur commune sur le dépôt peut s’annuler dans le total et reste détectable localement.
- À l’équilibre du témoin, les pores du bois retiennent au plus 6 mg. La bouée est imperméable et le bassin n’absorbe rien dans des pores. Un coupon retient jusqu’à 2 mg en film après absorption. L’excédent s’écoule. Le bassin conserve le dépôt. Le contrôle du drain utilise la prise mesurée dans les pores pour séparer les deux défauts.
- On isole la première réflexion à incidence normale depuis l’air. Avec `R = ((n − 1)/(n + 1))²`, les indices idéalisés du bois sec (3/2), du revêtement sec (8/5) et de l’eau (4/3) donnent 1/25, 9/169 et 1/49. Sur 207 025 impulsions d’énergie égale, cela donne 8 281, 11 025 et 4 225 retours. Un film continu présente l’interface de l’eau. La mesure publiée en ppm est arrondie au plus proche. La comparaison porte sur les impulsions entières avant arrondi. Diffusion interne, rugosité, interférences et variations spectrales restent hors modèle.

Toutes les valeurs sont exactes sur cette grille synthétique. L’incertitude nulle décrit ces compteurs discrets. Elle ne s’applique pas à une balance réelle. Les jauges négatives, absentes ou hors plage, un impact non étalonné et une image seule entraînent un refus.

| Contrôle | Dépôt, pores, film, drain, bassin, éclaboussures (mg) | Retour ou défaut attendu |
|---|---|---|
| Bois et bouée secs, eau calme | 0, 0, 0, 0, 0, 0 | 40 000, 53 254 et 20 408 ppm respectivement |
| Bois humide | 12, 6, 2, 4, 0, 0 | 20 408 ppm |
| Bouée humide | 12, 0, 2, 10, 0, 0 | 20 408 ppm |
| Éclaboussures sur le bassin | 10, 0, 0, 0, 10, 2 | 20 408 ppm |
| Bouée qui absorbe | 12, 3, 2, 7, 0, 0 | Deux bilans exacts, prise indue de 3 mg |
| Perte sur le bois | 12, 6, 1, 4, 0, 0 | Bilan de stockage à −1 mg |
| Éclaboussures omises | 12, 0, 0, 0, 12, 0 | Deux bilans exacts, déficit de 2 mg à Weber 20 |
| Optique sèche sur bois humide | 12, 6, 2, 4, 0, 0 | Excès de 4 056 impulsions |

Un film d’eau sur les deux coupons et la surface du bassin ont ici la même réflectance. La mesure optique seule laisse donc plusieurs hypothèses possibles. Les tests injectent aussi une erreur de dépôt et vérifient que des pixels 4K ou un nom de shader ne tiennent pas lieu de mesures.

## Contrôle croisé de l’absorption

[Le test Rust](src/uptake.rs) appelle directement `this_3d::porous::Patch` sur les sept enregistrements des solides. Le calcul externe ne fournit aucune étiquette au catalogue. Le dépôt alimente un réservoir initialement sans eau absorbée. Le coupon de 12 mm² × 1 mm possède 50 % de vide. La succion vaut 1 000 Pa, la viscosité 0,001 Pa·s et la perméabilité du bois 10⁻¹² m². Pour le premier pas d’Euler implicite d’une seconde, la profondeur libre au carré vaut 2×10⁻⁶ m². Le front atteint la butée de 1 mm si les 6 mg nécessaires sont disponibles. La bouée témoin a la même capacité géométrique et une perméabilité nulle. Elle ne reçoit rien.

Le test compare le transfert, le contenu des pores et le total du réservoir à 10⁻¹² mg près après conversion depuis les volumes flottants. Il vérifie qu’un deuxième pas n’ajoute rien et qu’une seule lecture de pores diverge, de +3 mg sur la bouée fautive. Cette tolérance de conversion reste propre au test. Elle ne change aucun seuil du diagnostic. Le branchement natif couvre l’imbibition des coupons. Les autres opérateurs utilisent le montage analytique décrit plus haut.

## Interfaces auditées

Lecture des sources par GitHub aux révisions indiquées. Les points d’intégration suivants supposent un adaptateur qui préserve provenance, unité, instant, limites et refus. Le banc ne lit aucune partie en cours.

**This Game** à [`a6e18e0f2c0b505bb3504ae305fa8565acae4efc`](https://github.com/this-rs/this-game/tree/a6e18e0f2c0b505bb3504ae305fa8565acae4efc).

- [`partie::mer::Mer`](https://github.com/this-rs/this-game/blob/a6e18e0f2c0b505bb3504ae305fa8565acae4efc/crates/partie/src/mer.rs) expose les trains de vagues et la hauteur en un point. [Le manifeste de partie](https://github.com/this-rs/this-game/blob/a6e18e0f2c0b505bb3504ae305fa8565acae4efc/crates/partie/Cargo.toml) épingle [`this_3d::swell` à `57b897b72fb1b0a7da7d8898298831884e5cbfa9`](https://github.com/this-rs/this-3d/blob/57b897b72fb1b0a7da7d8898298831884e5cbfa9/src/swell.rs). Ces 24 modes de Gerstner ne déferlent pas et n’interagissent pas avec les obstacles. La hauteur peut situer le contact avec une bouée. Elle ne donne aucun flux de dépôt.
- [`decor::Recette`](https://github.com/this-rs/this-game/blob/a6e18e0f2c0b505bb3504ae305fa8565acae4efc/crates/decor/src/lib.rs) expose les paramètres `mouille` et `pluie` dans [0,1]. [Les surfaces](https://github.com/this-rs/this-game/blob/a6e18e0f2c0b505bb3504ae305fa8565acae4efc/crates/decor/src/surfaces.rs) fournissent teinte, normale, rugosité et hauteur. Ces données peuvent guider le choix d’un essai. Elles n’attestent aucune masse absorbée.

**This-3D** à [`bb7fbc4f8fa1ca56383dd49f5d09d6e334a69ad8`](https://github.com/this-rs/this-3d/tree/bb7fbc4f8fa1ca56383dd49f5d09d6e334a69ad8).

| Interface candidate | Données et limite d’utilisation |
|---|---|
| [`porous::Patch::advance`](https://github.com/this-rs/this-3d/blob/bb7fbc4f8fa1ca56383dd49f5d09d6e334a69ad8/src/porous.rs) | Volume transféré, front et inventaire fini. Un coupon horizontal d’aire 12 mm², d’épaisseur 1 mm et de porosité disponible 1/2 offre 6 mm³. À densité fixée cela donne 6 mg. Une perméabilité nulle fournit le contrôle imperméable. |
| [`Film::ledger`](https://github.com/this-rs/this-3d/blob/bb7fbc4f8fa1ca56383dd49f5d09d6e334a69ad8/crates/liquid/src/film.rs#L1415) et [`Medium::ledger`](https://github.com/this-rs/this-3d/blob/bb7fbc4f8fa1ca56383dd49f5d09d6e334a69ad8/crates/liquid/src/medium.rs#L1496) | Différencier les compteurs en m³ entre deux états au même pas. Séparer sorties du bord, chutes dans les trous, échanges internes et séchage. Aucun de ces compteurs ne désigne à lui seul des gouttelettes projetées. |
| [`Soaking`](https://github.com/this-rs/this-3d/blob/bb7fbc4f8fa1ca56383dd49f5d09d6e334a69ad8/crates/liquid/src/liquids.rs#L548) et [`Network::advance`](https://github.com/this-rs/this-3d/blob/bb7fbc4f8fa1ca56383dd49f5d09d6e334a69ad8/crates/lattice/src/network.rs#L1034) | Coupler film et corps poreux sur des grilles compatibles. Le reçu distingue transferts par lien et résidus par participant. Un résidu absent reste inconnu. Compter une seule fois les échanges internes. |
| [`Water::advance`](https://github.com/this-rs/this-3d/blob/bb7fbc4f8fa1ca56383dd49f5d09d6e334a69ad8/crates/liquid/src/water.rs#L318) | Le bassin peut mesurer ses hauteurs et ses sorties cumulées. Les impulsions `Balance` sont divisées par la densité. L’eau peu profonde ne mesure pas un aérosol sortant. |
| [`ColorRenderer::sample_water`](https://github.com/this-rs/this-3d/blob/bb7fbc4f8fa1ca56383dd49f5d09d6e334a69ad8/crates/optics/src/color.rs#L36) et [interface optique](https://github.com/this-rs/this-3d/blob/bb7fbc4f8fa1ca56383dd49f5d09d6e334a69ad8/crates/optics/src/interface.rs) | Hauteur, vitesse verticale et normale de la dernière image rendue identifient un contexte. GGX, Smith et Schlick décrivent un autre contrat optique. Il faut une mesure indépendante du flux incident et réfléchi avant toute comparaison radiométrique. |

L’adaptation à ces moteurs devrait transporter les mesures du même intervalle et les incertitudes de conversion. Le passage m³ → mg pour l’eau de ce banc multiplie par 10⁹. Une limite numérique ou une mesure absente doit suspendre la conclusion concernée. Aucune parité de rendu, simulation de gerbe ni qualification d’un vrai bois n’est revendiquée.
