# Apprendre d’un autre moteur sous un budget commun

**Décision sur ce banc · conserver la sélection adaptative locale.** Le
crédit transféré modifie 24 plans sur 24. Game gagne trois validations.
Brain et This-3D en perdent quatre chacun. Aucune promotion.

Les cas et critères ont été [gelés en `0fc98fb`](PROTOCOL.md) avant les
exécutions. La séparation en cinq classes est fournie au solveur. Il apprend
quelles partitions ont été instructives ailleurs et cherche quelle classe
décrit un cas inédit. Les cas sont hors des catalogues de #731 et #733.
Les mécanismes, la projection ordinale et les contextes sont conçus par
l’hôte. L’essai ne porte pas sur l’invention autonome d’un capteur ou d’une
nouvelle loi.

La [qualification du transfert conditionnel](../allocation/README.md)
réutilise ces journaux pour calibrer les décisions et évalue 72 nouveaux
contextes. Les gains sont concentrés sur les plans avec refus de mesure.

## Les entrées réellement exécutées

| Moteur | 6 contextes sources et 12 contextes réservés | Témoin |
|---|---|---|
| This Brain et Iris | 18 projets et leurs demandes de budget à partir d’un préfixe vérifié par le graphe. Le suivi inédit change le montant et la formulation. | Acte budgétaire natif, contrainte rationnelle en centimes et comparaison avec l’annotation du préfixe. |
| [This-3D #511](https://github.com/this-rs/this-3d/pull/511) | 18 coupons secs ou préhumectés. Variation de perméabilité, porosité, viscosité, volume et durée. | Évolution du `Patch`, conservation des inventaires et racine analytique du pas discret en nL. |
| [Game #144](https://github.com/this-rs/this-game/pull/144) | La scène Sauvetage joue à 60 Hz. Six bouées sources puis quatre radeaux sous trois conditions chacun. Graine 71, vent, cap, axes, durée et pièce imposés. | Débattement maximal après `Partie::pas`, trajectoire de contrôle intégrée séparément depuis les trains de houle, en mm. |

Les moteurs exécutent des scénarios construits pour la qualification. La référence de
Game partage le spectre et celle de 3D l’équation du pas. Les essais ne
valident pas le réalisme du rendu, la calibration physique, la qualité du
dialogue libre ou les interfaces applicatives.

[Les captures](packets) contiennent 324 appels unitaires aux producteurs
(54 contextes × 6). La mesure et la référence restent dans deux champs
distincts. Les 108 résultats de Game et les 108 résultats 3D concordent
avec les références. Dans Brain, 78 codes sont exploitables et 30 lectures
sont refusées. Un préfixe donneur (2) et quatre préfixes cibles (9, 11, 13,
14) ne fournissent pas l’acte budgétaire attendu. On conserve les 5 × 6
refus. L’accord des lectures disponibles n’établit rien pour ces refus.
La question numérique de contrôle emploie « 1 euro » au singulier. Une
première exécution avec « 1 euros » donnait les mêmes codes et refus.

## Ce qui circule dans le solveur

Le [producteur Brain](../../live-observations/examples/capacity.rs)
passe par `turn_observed`, l’instrument `iris.budget` et les preuves du
tour. Le [pont de campagne](../examples/peer_campaign/bank.rs) utilise
les mêmes `Frame`, `Monitor`, `observe`, `challenge` et `verify` pour les
trois domaines. Au chargement, la métrologie hors politique vérifie une
fois les 324 captures et produit `monitor.json`. L’empreinte de la vue
épingle la campagne entière. Un changement de vue exige une autre campagne.
L’empreinte sert d’identité et ne contribue à aucun coût.

Le [problème natif](../examples/peer_campaign/main.rs) est un seul
`Study` par triplet, avec trois facteurs, douze sondes et un seul budget
d’acquisition. La composition de #722 choisit les méthodes et une sonde
à chaque décision. Chaque facteur peut recevoir plus ou moins de deux
achats. Le candidat voit uniquement une partition, son prix et des
identifiants. Le rappel d’acquisition renvoie le code du reçu acheté et
son empreinte. En mode connecté, le producteur natif est rappelé après
sélection et sa sortie entière doit être identique à la capture épinglée.
Une divergence bloque la campagne. Les deux contrôles sortent après
engagement des prévisions des trois facteurs.

Avec [`Journal::step_observed`](../../../crates/this-inert-generator/src/descent/research.rs),
un refus payé retire seulement la sonde tentée. L’événement `Refused`
conserve la preuve du refus et le certificat de choix sans projeter de
valeur. `purchases()` comptabilise ces refus en plus des acquisitions
réussies de `rounds()`. Les échecs de résolution sont des erreurs du banc.
Une réponse inédite demande l’accord de toutes les valeurs encore
possibles, bornes inclusives en bas et exclusives en haut.

[`TransferCredit::from_peer_domains`](../../../crates/this-inert-generator/src/descent/research/credit.rs)
rejoue les donneurs qualifiés, chacun à un facteur. Le nom du facteur
désigne le moteur. Chaque option exclut ses propres donneurs avant
l’agrégation des gains du même type de partition. Le score de #733
départage seulement les égalités. Le mode d’exclusion est lié aux
empreintes de reprise. L’hôte authentifie les identités. Les décisions
d’un moteur restent susceptibles d’influencer les autres via le budget
partagé. Aucun résultat de cible ne devient un nouveau donneur.

17 donneurs sur 18 sont admissibles. Coût commun de constitution de la
banque, 42 lectures de recherche et 36 de contrôle, 54 531 pas et 14 373
vérifications. Le protocole garde aussi la trace du donneur refusé.

## Résultats primaires

[114 traces](runs.jsonl) · [tableaux et paires gagnées ou perdues](summary.json).
Les douze triplets sont présentés dans deux ordres, soit 72 évaluations
par bras sur 36 contextes cibles distincts. Ces ordres ne constituent pas
deux échantillons indépendants. Les 18 donneurs sont séparés.

| Sélection | Classes qualifiées / 72 | Abstentions de classe | Demandes inédites exactes / 72 | Abstentions inédites | Pas | Vérifications |
|---|---:|---:|---:|---:|---:|---:|
| Ordre du fichier | 24 | 40 | 37 | 27 | 702 055 | 34 868 |
| Fixe, partition initiale | 16 | 48 | 48 | 16 | 694 108 | 33 248 |
| Adaptative locale | 45 | 19 | 49 | 15 | 353 940 | 85 480 |
| Adaptative avec crédit des pairs | 40 | 24 | 45 | 19 | 356 949 | 88 461 |

Huit contrôles de classe et huit demandes inédites sont indisponibles par
bras, sur les mêmes préfixes. Les prédictions émises et contrôlables n’ont
aucune erreur observée. La baisse de couverture est une régression même
avec zéro erreur. Les 32 lectures refusées par bras, recherche et audits
compris, sont débitées. Ne pas les additionner aux 30 refus du banc initial.

Chaque bras utilise **144 achats + 144 audits**, soit six achats et six
audits par triplet. La réserve de recherche vaut 288 millions de pas par
bras. Elle est distincte du compteur de travail exécuté. Coût par classe
qualifiée incluant les audits, dans l’ordre du tableau, 288/24, 288/16,
288/45 et 288/40. Ajouter 78 lectures si la banque doit être constituée.
L’unité de budget est la lecture. Elles ne rendent pas le
coût CPU d’un tour de dialogue équivalent à celui d’un pas poreux.

| Moteur | Achats locaux → pairs | Classes locales → pairs sur 24 | Gains / pertes | Inédit local → pairs sur 24 |
|---|---:|---:|---:|---:|
| Brain | 50 → 49 | 13 → 9 | 1 / 5 | 15 → 13 |
| This-3D | 48 → 44 | 17 → 13 | 2 / 6 | 21 → 19 |
| Game | 46 → 51 | 15 → 18 | 5 / 2 | 13 → 13 |

Les pairs gagnent huit qualifications et en perdent treize. Sur les
demandes inédites, trois gains et sept pertes. Pour le premier triplet
(cas 6, ordre direct), le local achète trois lectures Brain, une en 3D
et deux dans Game. Les pairs achètent respectivement une, deux et trois.
Game garde la même classe, la 3D demeure ambiguë et Brain perd la classe 3.
Le solveur ne doit pas conclure de cet exemple que donner systématiquement
plus de budget à Brain serait préférable.

## Diagnostic exploratoire

[Protocole complémentaire](ABLATION.md) · [72 relectures](ablation.jsonl) ·
[matrices](ablation.json). Cette analyse a été définie **après** le résultat
principal. Pour chaque domaine, les lignes de `search_by_qualification`
indiquent moins, autant ou plus d’achats avec les pairs. Les colonnes donnent
perte, résultat inchangé et gain de qualification. Huit des treize pertes
coïncident avec moins d’achats. Les cinq autres surviennent à nombre égal.
Six des huit gains coïncident avec plus d’achats. L’allocation et le choix
de la coupure contribuent tous deux aux différences.

| Donneurs retirés | Plans modifiés / 24 | Classes / 72 | Inédit / 72 |
|---|---:|---:|---:|
| Aucun | 0 | 40 | 45 |
| Brain | 24 | 39 | 47 |
| This-3D | 16 | 42 | 44 |
| Game | 24 | 42 | 44 |

Aucune de ces variantes ne dépasse le local sur les deux issues. Le
retrait des donneurs Brain réduit les qualifications de Game de 18 à 11
et augmente celles de 3D de 13 à 17. Ce contraste dépend des autres
donneurs et de la compétition pour les six lectures. Ce n’est pas une
mesure isolée de la qualité intrinsèque de Brain.

## OBrain et interruption

Le [journal](../OBRAIN.md) conserve les 18 sources et les 24 études
créditées dans des magasins distincts. Le contrôle `pause` crée un 43e
magasin pour un autre passage du premier triplet. Après trois achats
validés et vidage du WAL, [le pilote](interrupt-rust/src/main.rs) attend le signal
`DURABLE`, tue ce seul processus par SIGKILL et démarre `resume`.
Ce processus recharge la banque épinglée et les sources depuis OBrain,
reconstruit le crédit et contrôle son empreinte. Les journaux JSON exportés
ne servent pas à décider de la suite. Les contrôles négatifs refusent la
restauration sans donneurs et la substitution de leur ordre.

Le [reçu](recovery.json) garde les indices de sondes 8, 3, 4 avant arrêt
puis 2, 5, 7 à la reprise. Avant reprise, trois achats et six millions
de pas encore disponibles. Après reprise, zéro et zéro. Les deux révisions
restent lisibles. Les 30 024 octets du journal final, décisions, preuves et
budget compris, correspondent au témoin continu. Les contrôles de reprise
ne constituent pas des observations supplémentaires du comparatif.

Périmètre éprouvé, interruption du processus entre deux achats à un point
durable, en mono-écrivain. Le test ne couvre ni une panne de courant,
ni une coupure entre un effet externe et sa validation, ni des révocations
concurrentes entre magasins. La reprise suppose le même banc figé et le
même propriétaire de confiance. L’activation de cette expérience ne change
pas les stratégies de production.

## Reproduire sous Linux

Depuis `experiments/meta-rhizome`, Rust stable, Bash et sha256sum.
Choisir des répertoires neufs. Le premier mode utilise les captures du dépôt.
Avec les dépendances en cache, définir `CARGO_NET_OFFLINE=true`.

```sh
bash peer/check.sh /tmp/peer-archive
```

Le second mode exige les deux dépôts propres aux révisions indiquées dans
[drivers.sh](drivers.sh). Il reproduit les 324 captures, puis appelle
chaque producteur pour les lectures demandées. Le diagnostic exploratoire
reste sur captures. Le script ne change pas de branche.

```sh
bash peer/drivers.sh /tmp/peer-bin /chemin/this-3d /chemin/this-game
THIS_PEER_DRIVERS=/tmp/peer-bin bash peer/check.sh /tmp/peer-connecte
diff -r /tmp/peer-archive/logs /tmp/peer-connecte/logs
```

La CI de This vérifie les campagnes sur captures et régénère les tours
Brain. Les producteurs Game et 3D sont testés dans leurs propres dépôts.
Les traces complètes, logiques et physiques, restent séparées des
résumés de qualification.
