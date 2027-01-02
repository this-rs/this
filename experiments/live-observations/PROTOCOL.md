# Transfert de mécanismes sur des exécutions inédites

Gel avant acquisition et comparaison. Ne pas ajuster les hypothèses, les cas
ou les critères d'après les mesures. Aucune graine supplémentaire. Les cas
réservés ne participent ni à la sélection ni au crédit des méthodes.

| Source et paramètres gelés | Sélection | Réserve indépendante | Grandeur prédite |
|---|---|---|---|
| This-3D `a072d523a242348287aacdb73305a97f9c48bf36`, inputs.ndjson | 1–7 | 8–10 | transfert en nL après un pas |
| This Game `80f3ce907b7cb2e6c56a47f48da8edefd1fdc764`, cases.rs | 1–5 | 6–8 | variation de hauteur en mm après changement du niveau |
| Brain et Iris, [demandes](turns.json) | 1–6 | 7–10 | compatibilité d'un montant en centimes avec un plafond, contexte initial neuf par paire |

Chaque hypothèse calcule sa prévision à partir des entrées seules. Aucun
tableau de signatures de sorties et aucune prédiction issue de l'oracle.

* Pores. Comparer transfert nul, instantané à la capacité, premier pas depuis
  un front sec, viscosité forcée à 1 mPa·s, pas implicite, intégration
  continue et alimentation illimitée. Tenir compte de la saturation, arrondir
  le volume au nL le plus proche.
* Jeu. Comparer déplacement nul, changement imposé, inversion, valeur absolue,
  saturation à ±1 m et confusion avec le niveau final. L'écart entre deux
  parties avec la même houle doit isoler le niveau.
* Dialogue. Comparer absence de plafond, rejet systématique, comparaison
  stricte, inclusive, troncature à l'euro et refus de choisir entre deux
  projets non désignés. Code 1 pour compatible, 0 pour rejet et 2 pour
  ambiguïté explicite. Hors grammaire ou résultat inexploitable, relever
  l'absence de réponse exploitable. L'oracle compare des entiers et vérifie
  la portée. Les trois comparateurs numériques simples prennent le premier
  projet. Le dernier applique la comparaison inclusive aux projets uniques.

Deux bras de #728, adaptatif et fixe, λ = 1. Par domaine et par bras,
au plus trois acquisitions à une unité chacune, deux tranches natives de
1 000 000 de pas et autant de vérifications chacune par acquisition. Arrêt
à une hypothèse, à la contradiction, au refus ou à épuisement. Figement de
toutes les prévisions par consensus des survivants avant lecture des sorties
réservées. Comparaison exacte au code mesuré et à la référence indépendante.
Rapporter prévisions correctes, erreurs, abstentions, refus et désaccords
des oracles séparément. Les vérifications supplémentaires et le coût de
génération amont sont hors budget et doivent rester visibles.

Contrôles négatifs distincts. Refaire le diagnostic poreux sur les vrais
transferts en omettant les mécanismes visqueux, avec seulement les modèles
nul et instantané. Attendre la suspension sur une lecture hors modèle. Tester
aussi l'expiration d'un appui, la conservation de l'historique et l'identité
des reçus communs entre hôtes. Aucun succès global ne découle d'une réussite
de transport. Ne revendiquer ni données de terrain ni validation humaine.
