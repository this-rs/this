# Protocole gelé du transfert de crédit, v1

Avant toute exécution comparative. Aucun réglage après lecture des résultats.
Domaines synthétiques finis. Le contrat de transfert porte sur cinq positions
ordinales, dans l’ordre `slot0` à `slot4`, de portée `Parameter`. Ni les
valeurs des mesures, ni les identifiants des cas, ni la position gagnante ne
sont copiés dans les prédictions d’une autre étude.

## Données

- Sources. Huit études adaptatives indépendantes de seuil de pression.
  Positions cachées 0, 0, 1, 1, 1, 2, 3, 4. Quatre essais possibles, un par
  coupure 1, 2, 3, 4. À la coupure k le pressostat s'ouvre si le seuil en
  kPa est strictement sous 10k. Le seuil caché vaut 5 + 10 × position.
  Mesurer jusqu'au singleton, au plus trois acquisitions. Un autre capteur
  fournit la pression de déclenchement exacte en Pa, hors du catalogue
  d'acquisition. Qualifier chaque source séparément via Journal::review.
  Permutations alternées [1,2,3,4] et [4,3,2,1].
- Cibles. Nouvelle famille de lots de cinq pièces, avec une seule pièce
  fautive. Une sonde de groupe indique la présence d'un défaut dans les
  k premières. L'oracle compte les défauts sur le masque concret, les cinq
  candidats prédisent chacun par comparaison ordinale. Oracle réservé
  distinct par somme pondérée du masque avec poids 1, 2, 4, 8, 16.
  Chaque lot a ses propres identifiants de mesure et de contrôle. Série
  principale des positions cachées 0, 0, 0, 1, 1, 1, 2, 3, 4, puis contrôle
  symétrique 0, 1, 2, 3, 4 puis dérive miroir de la série principale (4−i).
  Pour chaque cas conserver les deux permutations des sources. Aucune
  réutilisation d'un résultat cible, même entre permutations.
- Pas de générateur aléatoire. Les répétitions ne valent pas réplications
  statistiques. L’asymétrie est une condition d’essai explicite.

## Trois bras, mêmes critères

Chaque bras dispose du même historique source, même prix de collecte pour
les trois. Les deux premiers l'ignorent. Fixed classe les partitions une
fois. Adaptive utilise le journal local. Adaptive avec mémoire ajoute
uniquement un départage des ex æquo de la fonction de coût native. À
portée, vocabulaire ordonné, masque vivant, partition canonique, état de
raffinement, présence de greffe et prix égaux, ce départage minimise
20 − floor(Σ floor(20 × éliminés / vivants) / Σ coûts) sur les expériences
sources actives de facteurs indépendamment qualifiés. Coût neutre 10 en
l'absence de correspondance. Aucun exemple issu d'un journal déjà crédité.
Aucune modification de la preuve de projection ou des critères de revue.

Budget cible de deux acquisitions, une unité chacune, λ = 1, deux tranches
de 1 000 000 pas par acquisition avec autant de vérifications. Même épreuve
réservée par cas et par bras après la recherche. Les relectures hors ligne
et le contrôle final sont communs et distincts du budget d'acquisition.
Une découverte exige un singleton correct et une revue indépendante réussie.
Rapporter tous les cas, les erreurs, les abstentions, les associations
méthodes/sondes et leur coût, le rapport unités/découvertes (indéfini si
aucune), les pas et vérifications natifs. Conserver les trois séries séparées.
Vérifier l’identité des journaux sources, leurs qualifications et la reprise.
Comptabiliser séparément le coût historique et signaler toute régression.
Aucune prétention de supériorité générale, de vitesse ou de causalité.
