# Iris • budgets sur de nouveaux objectifs

Le lot est figé dans [brain.json](../meta-rhizome/allocation/fresh/cases/brain.json)
avant les essais. Son SHA-256 vaut
`750ed264dea942aae3df14a6ac7c345ae17356ed8df82f598d84176f251d3771`.
Chaque formulation ouvre une seule conversation vide. Les quatre seuils
inclusifs restent 20, 40, 80 et 160 euros. La sonde 4 contrôle le plafond
en centimes. La sonde 5 interroge un seuil inédit. Chaque sonde repart du
même état, sans intégrer les questions précédentes.

```sh
cd experiments/live-observations
cargo run --locked --example capacity -- --fresh
cargo run --locked --example capacity -- --fresh 1 4
cargo test --locked --example capacity
```

Sans option et avec `--holdout`, les anciens producteurs gardent leurs
formats respectifs. Le nouveau flux contient une ligne par paire
`(cas, sonde)`, en ordre croissant, avec objet et flux `brain/fresh-i-p`.

## Condition liée à la version de l’état

`frame.input.gate` contient `version` égal à `brain/prior-budget/1`,
`prefix` égal à la tête du tour initial vérifié et `numeric` égal au
nombre de contraintes budgétaires numériques admises. La fonction
`gate` prend uniquement le tour initial natif, avant de former la
question. Elle vérifie la projection, la tête, le caractère initial
de l’épisode et la correspondance des contraintes avec les directives.
Elle accepte ici un seul objectif composite, une proposition de projet,
une demande de précision ou de réparation. Les trois derniers actes
n'admettent aucune directive de contrainte dans ce contrat. Les autres
structures et les budgets multiples interrompent la capture.

Pour un état initial fixé dont `numeric == 0`, la branche qui construit
la lecture renvoie toujours une absence, indépendamment du montant et du
type de sonde. Le tour et le capteur Iris sont quand même exécutés.
Une réponse binaire ou un plafond contredisant cette absence interrompt
la capture. Les six lignes doivent partager la même preuve et le même
préfixe, et leurs lectures doivent être vides. Un nouvel état après
clarification exige une autre preuve. La preuve repose sur un producteur
natif de confiance et sur la reproduction du tour. Elle ne s’étend pas
aux refus temporaires, aux autres capteurs ou au dialogue libre.

L’annotation externe `cap` est en centimes ou vaut `null` lorsqu’aucun
montant n’est fourni. La valeur de transport `oracle = 0` en cas de
`null` est réservée aux paquets sans lecture. Elle ne désigne aucun
plafond et n’entre jamais dans une comparaison. Un montant écrit mais
non admis garde son annotation. Le sélecteur ne doit apprendre la portée
du refus qu’après paiement de la première lecture refusée. Ni le texte
initial, ni le montant, ni les oracles ne sont des entrées de sélection.

## Portée de la mesure

Parmi les 24 formulations, 8 ne donnent aucun plafond chiffré, 9
contiennent un montant mais conduisent à une demande de clarification
sans contrainte admise et 7 produisent un plafond exploitable. Les
144 paquets comprennent donc 102 refus et 42 réponses conformes.
L’absence concerne l’état admis par le moteur. Ces résultats ne
démontrent ni une compréhension générale des budgets ni une absence
de montant dans les neuf énoncés mal interprétés. Les six sondes d’une
formulation ne constituent pas six échantillons indépendants.
