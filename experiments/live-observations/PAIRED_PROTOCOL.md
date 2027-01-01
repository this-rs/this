# Épreuve supplémentaire de qualification conjointe

Gel avant acquisition et exécution. Cette expérience suit le constat sur les
trois cas réservés de la première étude. Les deux modèles encore ouverts dans
le bras fixe y donnaient les mêmes transferts. Les nouvelles entrées sont
construites pour tester cette faiblesse. Aucun changement de la première étude.

## Interventions

Les quatre lignes de [paired-inputs.jsonl](paired-inputs.jsonl) fixent quatre
coupons distincts. Pour chaque lot, réinitialiser le coupon à chaque pas et
produire quatre objets dans l'ordre suivant, décalé circulairement à droite
de 0, 1, 2 et 3 positions respectivement selon le lot.

1. Petite réserve
2. Grande réserve
3. Petite réserve avec perméabilité nulle
4. Grande réserve avec succion nulle

Les deux derniers sont des contrôles négatifs. Aucun tirage. Paramètres et
résolutions de `this-3d-monitor` à `5277b5902b1c7121adec0b06c2505c63a7b9674e`.
Observer le transfert en nL, vérifier le code entier par la racine positive de
d(x+d) = DΔt, plafonnée par le liquide disponible et les pores libres, arrondie
au nL le plus proche. Cette référence analytique du pas discret ne participe
à aucune sélection. Elle ne qualifie ni la loi continue ni un matériau réel.

Sur le premier lot, le front initial vaut 500 µm et DΔt vaut 60 000 µm².
Le déplacement libre de 100 µm correspond à 1 000 nL. Prévisions analytiques
de transfert de 700 et 1 000 nL pour les deux réserves. Les différences
attendues des sept modèles dans l'ordre de la première étude valent
0, 3 600, 1 749, 1 072, 300, 383, 0 nL. La revue porte sur le couple ordonné
de codes et ses deux preuves et non sur sa seule différence.

## Critères et budgets communs

* Pour chaque lot et chaque bras, rejouer le diagnostic poreux des objets
  1 à 7 de [3d.jsonl](captures/3d.jsonl). Mêmes sept fonctions de `uptake`
  dans `src/inputs.rs`, même ordre, politiques Adaptive et Fixed, λ = 1.
  Trois achats au plus à une unité chacun, deux tranches de 1 000 000 de
  pas par achat. Pas de transfert du crédit entre lots.
* Engager les quatre prévisions par consensus des survivants avant de lire
  les codes réservés. Pour les deux bras, le planificateur natif dispose
  d'une tranche de 1 000 000 de pas et de deux lectures unitaires au plus
  pour isoler le singleton contre tous ses rivaux. Sans plan, conserver
  l'abstention. Aucun tri supplémentaire par le banc.
* Mesurer achats et tranches réservées, plans proposés, rivaux écartés,
  qualifications, prévisions exactes, fausses et abstentions sur les quatre
  cas de chaque lot. Un plan acceptable doit être de cardinalité minimale
  parmi les sous-ensembles de taille 1 et 2, vérifiée indépendamment.
  Une qualification requiert deux codes exacts corroborés, leur distinction
  conjointe et une relecture liée aux mêmes reçus. La revue ne rachète rien.
* L'audit postérieur consomme un budget distinct d'au plus quatre lectures
  par bras et par lot. Réutiliser les reçus de la revue. Les oracles,
  la génération amont et le rejeu sont hors du coût d'acquisition en ligne.
* Contrôles distincts hors comparaison sur le premier lot adaptatif.
  Avec une seule unité de lecture disponible, exiger l'absence de plan.
  Contrôler le refus d'une revue incomplète ou sans référence. Retirer
  successivement dans deux rejeux indépendants chaque appui de la revue
  par expiration. Vérifier la révocation, l'historique et l'autre appui.
  Injecter dans une exécution séparée une erreur de prévision de +1 nL
  du modèle implicite sur tous les objets réservés et attendre un
  contre-exemple. Les mesures de ce contrôle restent intactes.

Chaque bras ne diffère initialement que par sa politique d'apprentissage.
Le contraste porte sur l'ensemble de la procédure. Aucun avantage général
de temps, de précision ou de coût ne sera inféré de ces quatre lots construits.
