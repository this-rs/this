# Limites de la politique de #735

Expérience complémentaire sur la politique existante, définie **après**
la campagne de 24 triplets. Aucun ajustement, nouvel apprentissage sur les
cibles, changement de seuil ou promotion. La calibration doit reproduire
les preuves historiques de #734. Le banc fini ne lit aucun des 432 paquets
réservés de #735.

## Question

Dans cette famille de cinq classes ordinales, énumérer les cas où la
répartition et le transfert changent la capacité à isoler une classe.
Tester en particulier si l'avantage disparaît lorsque toutes les sondes
répondent et si différer une seconde lecture peut nuire quand la première
indisponibilité est temporaire.

## Domaine fini

Conserver le contrat natif des trois facteurs, ses sondes binaires de coût
un et ses six achats, les trois rotations et le renversement du catalogue.
Chaque ordre utilise les mêmes trois bras adaptatifs de #735, local,
allocation seule et complet. Le journal choisit avant chaque réponse.
Les réponses sont déterministes. Une sonde de rang k, de 0 à 3, vaut 1
si la classe cachée dépasse k. Un refus est débité et retire la sonde,
sans supprimer d'hypothèse.

| Scénario | Disponibilité de Brain | États par ordre |
|---|---|---:|
| available | Toutes les sondes répondent | 5 × 5 × 5 |
| permanent | Chaque sonde Brain est refusée, classe inobservable | 1 × 5 × 5 |
| transient | Seul le premier achat Brain est refusé | 5 × 5 × 5 |

Les deux autres facteurs répondent toujours. Dans la dernière ligne,
la défaillance dépend du rang d'achat sur Brain, quelle que soit la sonde.
Le solveur ignore le scénario. L'objectif et les adresses de sondes ne
contiennent ni l'état caché ni le profil de refus.

## Mesures

Vérifier la couverture des 1 650 situations appariées, la non-anticipation
à préfixe égal et l'ensemble des modèles survivants après chaque plan.
Comparer les singletons par facteur entre le bras complet et chacun des
deux autres. Compter séparément chaque gain et chaque perte, y compris si
un gain sur un autre facteur compense la perte. Contrôler l'identité des
plans sans refus. Publier le condensat des trajectoires et les témoins
de perte. Les effectifs décrivent un ensemble fini sans distribution
postulée. Ils ne mesurent aucune fréquence de panne en exploitation.

Les réponses synthétiques vérifient la logique de sélection. Aucun audit
de grandeur, de requête inédite ou de moteur ne leur est attribué.
Les validations indépendantes et la reprise OBrain restent mesurées
séparément dans la [campagne sur producteurs](../README.md).
