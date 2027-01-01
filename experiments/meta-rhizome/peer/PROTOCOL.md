# Protocole gelé · apprentissage entre trois moteurs v1

Avant mesure. Indices 0 à 5 donneurs par moteur, 6 à 17 cibles inédites.
Aucun retour de cible au crédit. Aucun ajustement après exécution.

* [Brain](cases/brain.json) · 18 préfixes neufs. Repartir du graphe vide et
  du préfixe par question. « Est-ce compatible avec X euros ? » aux quatre
  coupures en centimes. Réserver la lecture du plafond prouvé sur une demande
  à 1 euro et « À X euros, ça passe ? » au montant novel. Référence annotée
  indépendamment du parseur.
* [This-3D](cases/3d.json) · a5f4714, 18 coupons, transfert intégral en nL.
  Excès de liquide et autre volume réservés. Contrôle analytique et bilan.
* [Game](cases/game.json) · 45ca527, graine 71, débattement maximal des
  bouées puis des radeaux en mm. Valeur numérique et autre seuil réservés.
  Référence sur la houle et le comportement de la pièce.

Produire les 6 captures par cas, dont 4 (valeur numérique) et 5 (demande
nouvelle) réservées. Séparer coût des producteurs, archivage, rejeu et achats.
Le solveur voit les identifiants, le prix et la partition binaire sur les cinq
classes ordinales (nombre de coupures atteintes). Réponse 1 si la classe
dépasse l’indice de coupure, borne inférieure incluse. Ni paramètres cachés
ni références dans les choix. Avant les deux audits, engager la prévision
inédite seulement si toutes les valeurs encore possibles sont d’accord.

Chaque donneur adaptatif a jusqu’à 3 achats puis les 2 audits. Arrêt au
singleton. Coupures croissantes aux indices pairs, décroissantes aux impairs.
Banque commune facturée séparément. Seulement des sources qualifiées avec
appuis corroborés. Appliquer le départage de #733 à coût égal en excluant
les donneurs du moteur du facteur évalué (identifiant contrôlé par l’hôte).

12 triplets. Une étude par triplet, 3 facteurs concurrents, 12 sondes.
6 acquisitions partagées à prix un, 12 tranches de 1 000 000 pas et autant
de vérifications, lambda 1. Aucun quota par moteur. 6 lectures d’audit
obligatoires dans le bilan, plafond total de 12. Mêmes cas pour InOrder,
Fixed, Adaptive et Adaptive avec crédit des pairs. Pour le triplet local i,
décaler [brain,3d,game] de i vers la gauche. Entrelacer les facteurs par
coupure croissante. Refaire en ordre inverse sur les deux axes. Répétitions
non indépendantes. Aucun autre tirage.

Critère primaire par moteur, classe exacte isolée et qualifiée par revue
native du contrôle numérique. Conserver tous les conflits, refus, erreurs,
abstentions et régressions. Comparer plans, pas, contrôles et coût par
validation. Mesurer séparément la réponse inédite. Aucune promotion.

Persister les sources et études créditées dans OBrain. Interrompre un
processus après 3 achats durables du premier triplet crédité. Relancer
dans un nouveau processus. Exiger les mêmes journaux, choix, preuves,
dépenses et résultats à l’octet près sans racheter le préfixe. Refuser
les sources absentes ou substituées. Vérifier les sources en fin de campagne.
