# Transfert supplémentaire sur le jeu Sauvetage

Après la comparaison figée à `0106fc5`, essai additionnel séparé, avec les
mêmes six mécanismes de niveau et sans adaptation des seuils. Ne pas inclure
cette mesure dans les dix prévisions initiales.

Le document de jeu antérieur aux PR est
`this-game/runtime/test/fixtures/corps/sauvetage.json`, SHA-256
`0077d0247fe2e6fab63fb448d0c877d8321c26c7e5ec708eb042437ddbc6036a`.
Exécuter le document complet, puis le même document avec seulement le niveau
moyen abaissé de 1 375 mm, graine 31 et commandes neutres. Observer la mer aux
coordonnées initiales de bouee-1, pendant 120 ticks. Le mécanisme retenu sur
les cinq paires de sélection doit prédire la variation de hauteur de la
nouvelle scène avant acquisition. Examiner aussi hauteur, étendue et horloge
avec le même oracle discrétisé. Tolérance nulle sur les codes publiés. Un
désaccord, une absence ou une abstention doit rester visible.
