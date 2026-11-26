# Manifeste expérimental L7 — confiance absolue (masse variable) vs pertinence relative

## Révisions
- Banc : `a19d79d5` (banc natif A..H)
- Préenregistrement : `4ace4514` (H14–H16 + ablation Δ_i + données brutes, AVANT exécution)
- Correctif : `f1257625` (définition de l'abstention + arrondi signé)
- Base L6 : `1114af5a` (préservée octet pour octet)

## Paramètres mesurés
- `THETA_ABST = -0.25` (const, ligne 281) : seuil de porte dure de G — `g = 0` si `C_abs < θ`, sinon `g = exp(C_abs)`.
  **Distinct de la porte moyenne** : θ est un SEUIL fixe de coupure ; la « porte moyenne » est la masse exploitée moyenne sur les tours (mesure agrégée, pas un paramètre).
- 18 scénarios × 8 politiques × 3 graines = 432 magasins + 66 épisodes d'ablation = 498 magasins, 119 520 tours.
- Comparaisons appariées : mêmes graines/aléas entre politiques (le monde phase 0 et les tirages ne dépendent que du scénario et de la graine).

## Hypothèses préenregistrées (4ace4514), critères numériques et verdicts
- **H14** (S4 = Concurrentes) : l'utile pèse plus que la trompeuse.
  Critère : `marg[Concurrentes]["un"] > marg[Concurrentes]["deux"] && marg[Concurrentes]["un"] > marg_hasard["un"]` → **confirmée** (un +0.62 / deux −0.46).
- **H15** (S6 = Redondantes) : les redondantes sont interchangeables.
  Critère : `|marg[Redondantes]["un"] − marg[Redondantes]["quatre"]| ≤ 0.10` → **confirmée** (Δ=0, divergence 0 %).
- **H16** (S1 = Utile) : l'abstention mord et coûte.
  Critère : `abstentions(G, Utile) > 0 && perte_abstention[Utile] > 0` → **réfutée** (perte nulle sur S1/S14 ; sur S17 la médiane appariée G−E vaut **+0.642**, contre +0.37 pour l'ancien estimateur « différence de médianes » — l'estimateur apparié est le correct, mesuré sur les 432 lignes individuelles).

## Verdict global
16 hypothèses, 4 réfutées : H7 (récupération trop lente), H8 (multi-horizon sans effet), H12 (retard nuisible), H16 (abstention ne mord pas sur S1).

## Témoin discriminant S8
Seule G (porte DURE, `g = 0` quand `C_abs < THETA_ABST = −0.25`) retourne le transfert négatif (Δregret/A −0.58). La porte lisse (D/E/F/H, `g = exp(C_abs)` sans coupure) ne protège pas contre la trompeuse globale.
**Correction du récit de délégation** : le résumé « porte dure 0.75 / porte lisse 0.88 » est IMPRÉCIS. `THETA_ABST = −0.25` est le SEUL seuil de porte (constante, ligne 281). `0.88` est une valeur θ du MONDE (probabilité de succès du meilleur bras, table PHASE0 ligne 149), pas une porte. `0.75` n'apparaît nulle part dans le code. La « porte moyenne » (masse exploitée moyenne) est une MESURE agrégée, distincte du paramètre θ.

## Impact de f1257625 sur le préenregistrement
1. `fmt_signe` : instrumental (arrondi signé + NaN → « — »), ne change aucun verdict.
2. Garde `masse_variable()` sur le compteur d'abstentions : redéfinit « abstention = politique qui POURRAIT transférer et s'y refuse ». A (sans transfert) n'est plus comptée (240 → 0). **Modification de définition du mesuré** — toute hypothèse énoncée en abstention absolue serait affectée ; H16 porte sur G (qui a `masse_variable`), donc son critère n'est PAS affecté par cette garde.

## Bornes
- Δ_i mesure une contribution EXPÉRIMENTALE (ablation), pas une capacité native d'estimation en ligne.
- La supériorité de G n'est PAS généralisée au-delà des 8 politiques testées.

## Données brutes
Imprimées par `--nocapture` (432 lignes par graine), **non archivées dans un fichier versionné** (stdout de la session de délégation). Déterministes et reproductibles depuis le code committé.
