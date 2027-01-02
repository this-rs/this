# V2 · décision de transfert et budget par facteur

Gel avant acquisition et mise au point. Données de développement limitées
à la campagne de #734. Aucun ajustement à partir des 72 nouveaux contextes,
même si le test échoue. Aucun donneur tiré du nouveau lot. Les scénarios
sont construits pour les moteurs. Les 4 seuils par domaine sont inchangés.

- This Brain, 24 projets inédits avec plafond annoté. Montants puis requêtes
  inédites permutés séparément par le générateur Python Random(734024).
- This-3D, lot gelé en 6dbe330, 24 coupons. Game, lot gelé en 9807206,
  24 situations. Garder les références et la résolution de #734.
- Triplet i de 0 à 23. Même index i dans chaque moteur, rotation à gauche
  de i modulo 3 depuis Brain, 3D, Game. Refaire en inversant les deux axes
  (ordre des facteurs et des coupures). 48 plans par bras, 144 évaluations.
  Les ordres sont dépendants. Ne pas traiter les 144 comme indépendantes.
- Comparer ordre initial, fixe, adaptatif local, transfert systématique de
  #734, allocation apprise sans transfert et décision de transfert avec
  allocation apprise. Même Study, coût unitaire 1, lambda 1, 6 achats
  communs maximum, 12 tranches de 1 000 000 pas, autant de vérifications,
  plus 6 audits obligatoires par plan. Garder les refus, dépenses et erreurs.
  Comptabiliser l'apprentissage à part. Exposer les prévisions des trois
  facteurs avant d'acheter leurs contrôles numérique et inédit. Garder
  la revue native et l'abstention en cas d'ambiguïté de #734.
- Critère conjoint sur les deux ordres, par moteur. Classes qualifiées
  Game strictement au-dessus du local et au moins au niveau du transfert
  systématique. Classes Brain et 3D au moins au niveau local. Pour chaque
  moteur, réussites sur requête inédite au moins au niveau local. Zéro
  erreur du candidat et aucun conflit supplémentaire. Rapporter aussi
  les pertes individuelles, les résultats séparés par ordre et l'écart
  au gain historique de Game (+3 sur 24). Aucune promotion automatique.
- Rejouer depuis OBrain après interruption entre les achats 3 et 4 du cas
  zéro en ordre direct. Exiger égalité du journal final et du résultat.
  Geler la politique et ses données sources avant les premières captures.
