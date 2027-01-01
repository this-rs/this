# Vérification sur les instruments

Complément exploratoire décidé après l'énumération [finie](finite-summary.json).
Celle-ci indique notamment une perte possible en 3D lorsque Brain refuse
durablement et que les deux classes physiques sont élevées. Le cas 15 remplit
ces conditions. Toute comparaison des ordres ici est postérieure aux résultats
primaires de #735.

- Rejouer les 24 triplets sur les trois rotations et leurs inverses.
  Garder les mêmes mesures, les mêmes seuils, les six achats et les six
  contrôles. Aucun refus injecté. Conserver les journaux des trois bras.
- Vérifier l'identité des deux ordres d'origine avec les résultats publiés.
  Séparer les quatre autres ordres. Comparer les classes qualifiées et
  les réponses inédites, avec gains et pertes au niveau du facteur.
  Une répétition ne constitue pas un nouveau cas.
- Pour chaque ordre, vérifier que les achats et hypothèses restantes
  correspondent à l'état fini équivalent. N'utiliser les classes réservées
  pour cette correspondance qu'après la clôture des journaux.
- Rejouer aussi par appels directs des exécutables les trois bras sur
  les cas 6 et 15 en ordre direct d'origine, puis le cas 15 avec la 3D en tête
  du catalogue. Comparer résultats et journaux octet par octet. Toute perte
  doit rester visible. Aucun réajustement ni changement de politique.
