# Jusqu'où la réserve améliore-t-elle la recherche à coût égal ?

La double réserve valide **275 classes contre 233** pour le local de #740 avec les
mêmes 1 728 appels, contrôles inclus. Les 42 gains concernent 10 triplets, sous
plusieurs ordres. La comparaison point par point ne perd aucune distinction,
qualification ou prévision correcte du local. Le local qui sait également lire
la portée du refus atteint déjà les mêmes 275 classes et les mêmes prévisions.
L'avantage en qualité provient donc du certificat et de la réaffectation des
lectures. On ne démontre aucun gain de qualité propre au transfert appris.
L'avantage supplémentaire mesuré du solveur porte sur le nombre de pas de preuve
une fois la préparation amortie. Aucune promotion.

## Mesures et portée

Les 24 triplets associent trois lots gelés avant leur acquisition. La révision
du crédit, le panel historique, les prix et les seuils restent ceux de #735.
Pour chaque triplet on reproduit les six ordres de #740. Les ordres et les
questions sur un même objet sont dépendants. Les classes comptent le nombre
de seuils atteints parmi quatre. Un singleton exige ensuite un contrôle numérique
indépendant de la sélection. La prévision d'une question inédite exige le même
code sur l'intervalle entier. Les six prévisions et classes sont engagées avant
tout contrôle. Chaque plan paie six lectures, refus compris, puis six contrôles,
et réserve douze millions de pas pour les achats.

| Source et contrat | Entrée effectivement exécutée | Limite |
|---|---|---|
| [This Brain et Iris](../../../live-observations/FRESH.md) | Tour initial, question, contrainte admise et projection vérifiée contre annotation en centimes | 8 objectifs sans montant, 9 montants explicites non admis, 7 exploitables |
| [This-3D #513](https://github.com/this-rs/this-3d/pull/513) • `f6eedc3` | Absorption d'un coupon horizontal, bilan des volumes et référence numérique en nL | Paramètres simulés, aucune mesure matérielle en laboratoire |
| [Game #146](https://github.com/this-rs/this-game/pull/146) • `cddfabe` | Excursion verticale de bouées et radeaux de Sauvetage en mm, graine 71 et calcul de référence distinct | Un document et un phénomène, aucune qualification du jeu entier |

Les 432 trames et leurs provenances passent par le moniteur. Les contextes
d'achat du solveur restent des adresses opaques. Le pilote compare chaque
appel connecté à la trame gelée après sélection. La portée n'est révélée
qu'après le premier achat refusé. Un préfixe de dialogue immuable sans contrainte
numérique admise rend toutes ses questions de plafond indisponibles pour cet
essai. Un nouvel état après clarification exige une nouvelle preuve. Une panne
ordinaire ne possède pas cette propriété. Les 9 erreurs d'admission du producteur
restent visibles malgré l'absence d'erreur sur les réponses vérifiables.

## Comparaisons appariées

| Bras | Brain | 3D | Game | Validées | Prévisions justes | Refus d'achat | Pas d'achat | Vérifications d'achat |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Local de #740 | 29 | 104 | 100 | 233 | 228 | 204 | 2 032 540 | 499 533 |
| Réserve v1 | 29 | 104 | 100 | 233 | 228 | 204 | 10 220 514 | 3 655 933 |
| Réduction seule | 29 | 104 | 100 | 233 | 228 | 204 | 722 302 | 292 093 |
| Réduction et portée, témoin historique protégé | 29 | 122 | 126 | 277 | 235 | 102 | 843 592 | 309 038 |
| Local averti | 29 | 124 | 122 | 275 | 234 | 102 | 1 801 478 | 477 730 |
| Double réserve | 29 | 124 | 122 | 275 | 234 | 102 | 835 356 | 306 614 |

Par bras, ajouter 204 refus de contrôle. Sur 432 couples plan-moteur, 102
sont sans mesure de référence, tous Brain. Les 330 restants comptent pour la
double réserve 55 abstentions de classe et 96 de prévision, sans réponse fausse
ni conflit. Le coût en appels par classe validée passe de 1 728/233 à 1 728/275.
Les 57 réductions strictes d'ambiguïté apportent 20 classes 3D, 22 Game et
6 prévisions Game supplémentaires face au local historique.

Le [premier essai](PROTOCOL.md) à 277 validations perd deux distinctions 3D
par rapport au local averti. Au cas 2 en rotation 0 directe, Brain refuse le
seuil de 40 €. L'essai prend ensuite trois mesures Game et deux 3D, laissant
les classes 3 et 4 possibles en 3D. La double réserve mesure Game à 250 puis
80 mm, puis la 3D à 800, 1 600 et 3 200 nL. Elle isole la classe 3 en 3D.
Même correction au cas 14. Le [second essai](DUAL.md) impose les deux inclusions.
Par rapport à la variante intermédiaire, il renonce à quatre qualifications
Game aux cas 4, 5, 6 et 19 dans cet ordre et à une prévision Game. Les deux
locaux n'avaient pas ces résultats. Les 24 triplets ont servi au diagnostic
avant la correction et ne constituent plus un nouveau test aveugle de celle-ci.

## Coût de préparation et réutilisation

| Six tables hors ligne | Achats virtuels | Pas | Vérifications | Partitions |
|---|---:|---:|---:|---:|
| Réserve v1 | 2 420 | 4 649 454 | 1 045 102 | 896 400 |
| Réduction seule ou avec portée | 2 420 | 2 981 699 | 814 043 | 896 400 |
| Double réserve | 2 764 | 3 353 699 | 938 473 | 955 800 |

Sur 144 plans, la double réserve consomme donc 4 189 055 pas avec préparation,
contre 14 869 968 en v1, soit 71,8 % de moins. À ce volume, les deux locaux
coûtent encore moins de pas au total. Les tables ne sont pas facturées au
budget de mesures. Les compteurs natifs n'incluent ni le calcul des masques,
les copies des preuves, les producteurs, la calibration, les six contrôles,
la vérification externe ni OBrain.

Le [test de réutilisation](SCALE.md) associe différemment les mêmes 72 objets
en 264 triplets, chacun exécuté sous les six ordres. Le cumul de pas est
inférieur à celui du local historique au troisième lot de 144 plans, puis à
celui du local averti au quatrième. Les vérifications passent sous les deux
témoins au sixième. Ces seuils décrivent les lots mesurés. On ne les extrapole
pas à un volume ou un domaine arbitraire.

| 1 584 plans par bras, préparation comprise | Brain | 3D | Game | Classes | Prévisions | Appels | Pas | Vérifications |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Local | 324 | 1 142 | 1 084 | 2 550 | 2 444 | 19 008 | 22 346 034 | 5 484 418 |
| Local averti | 324 | 1 376 | 1 345 | 3 045 | 2 563 | 19 008 | 19 881 196 | 5 246 377 |
| Double réserve | 324 | 1 376 | 1 345 | 3 045 | 2 563 | 19 008 | 12 599 523 | 4 309 318 |

À résultats égaux face au local averti, −36,6 % de pas et −17,9 % de
vérifications, préparation incluse. Aucune perte point par point dans les onze
lots. **Pas d'accélération murale démontrée.** Un relevé de la boucle de recherche
sur captures, en microsecondes avec Rust 1.101.0 et le profil de `check.sh`,
donne 7 115 114 pour le local, 5 576 436 pour le local averti et 6 761 222 pour
la double réserve, plus 4 246 959 pour préparer les tables. Mesures par
`Instant` sous charge variable, hors contrôles et sauvegarde des journaux.
Le script rapporte les durées à chaque exécution sans leur imposer une empreinte.

## Contrats, reprise et reproduction

Le [contrat Rust](../viability/CONDITIONAL.md) précise les branches et les
responsabilités de l'hôte. Le test fini explore 300 mondes par ordre dans le
mode double. On retrouve les 275 situations d'origine et 25 indisponibilités
avec certificat. Les 1 800 couples monde-ordre gardent les exclusions dues.
Face au local initial, les certificats apportent 36 singletons supplémentaires
sur chaque axe physique. Aucune distinction de plus que le local averti.
Ce calcul de possibilités ne fait aucune hypothèse de fréquence.

```bash
cd experiments/meta-rhizome
export CARGO_PROFILE_DEV_DEBUG=0
bash allocation/fresh/check.sh "$(mktemp -d)/qualification"
```

Le script repart du panel historique, recalcule la calibration, exécute les
journaux, tue les deux processus après trois achats durables, rouvre OBrain,
rejoue les plans, vérifie les alternatives et compare les [empreintes](RECEIPTS).
La reprise double du cas 1, rotation 1 directe, restaure les sondes 3, 4 et 5
puis acquiert 7, 6 et 0. La révision 2 de 38 117 octets reproduit le journal
ininterrompu. Le calcul du plan et la vérification à la reprise restent natifs.
Les vérificateurs Rust indépendants reconstruisent les coûts, les projections, les
préfixes et les comparaisons. Ils ne pilotent aucun achat.

Pour le complément connecté, fournir dans `THIS_FRESH_DRIVERS` les exécutables
`brain`, `3d` et `game` des trois révisions, compilés séparément avec
`cargo build --locked --example capacity` dans `experiments/live-observations`,
`cargo build --locked -p this-3d-monitor --example capacity` et
`cargo build --locked -p this-game-partie --features monitor --example capacity`.
Relancer le script vers un répertoire neuf. Les [72 plans connectés](LIVE)
couvrent chaque triplet en ordre direct et rotation index modulo 3, pour le
local initial et les deux variantes exploitant la portée. Les 864 appels natifs
ont reproduit les journaux sur captures octet pour octet. Les autres ordres
sont vérifiés sur les reçus gelés.
