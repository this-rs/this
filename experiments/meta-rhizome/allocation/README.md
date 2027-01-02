# Apprendre à répartir les mesures et à autoriser le transfert

**[Contre-épreuve sur six ordres](boundary/README.md).** Les chiffres
ci-dessous concernent les deux ordres gelés. Sur les quatre autres ordres,
le candidat perd deux validations 3D face au local, aux cas 15 et 21.
Sur les six ordres, l'allocation seule et le candidat atteignent chacun
292 validations, avec quatre gains Game et quatre pertes 3D dus au transfert.

**Le critère gelé est atteint.** À 576 lectures pour chaque stratégie,
le solveur passe de 88 à 99 classes qualifiées sur 144. Chaque classe
validée par l’adaptatif local reste validée sur le même cas dans le même
ordre. Les réussites inédites passent de 93 à 94, sans perte individuelle
face au local. La stratégie reste facultative. Aucune promotion.

**Limite principale.** Les onze validations supplémentaires se concentrent
sur les neuf triplets où Brain refuse de donner une mesure budgétaire.
Sur les quinze autres triplets, les trente plans sont identiques au local.
La répartition apprise explique dix des onze validations nettes. Dans cette
campagne, le transfert lui-même en apporte deux dans Game et coûte une
validation en 3D par rapport à la répartition seule.

[Protocole](PROTOCOL.md) · [Règles](POLICY.md) · [Calibration](calibration.json)
· [288 traces](runs.jsonl) · [Résultats et pertes appariées](summary.json)

## Chronologie et portée

1. Développement limité à la [campagne #734](../peer/README.md).
   Les indices 6 à 17 de ce banc deviennent des exemples de calibration.
   Aucun de ces indices historiques ne sert de test final.
2. [72 contextes](cases) et conditions de réussite gelés en `5b3eecf`.
   [This-3D #512](https://github.com/this-rs/this-3d/pull/512) a figé ses
   coupons en `6dbe330` et [Game #145](https://github.com/this-rs/this-game/pull/145)
   ses situations en `9807206`.
3. Règles de décision gelées en `a3d0d30` avant les captures. Les producteurs
   ont ensuite exécuté les 432 sondes. Code de sélection et preuves de
   calibration enregistrés en `f4ba731` et `173f285` avant le calcul des scores.
   Le premier passage a refusé la relecture du témoin allocation seule
   par le lecteur sans crédit. Tous les bras à crédit passent désormais
   par la reprise avec crédit. Les contrôles d’identité entre ordres ont
   aussi été renforcés. Aucun changement de règle, d’entrée ni de seuil.
4. Résultats primaires conservés en `0ec1769`. Une interruption supplémentaire
   sur le cas 15 a été choisie après ce résultat pour exercer la reprise
   après activation du transfert.

Les 24 projets Brain sont des dialogues construits sur un graphe neuf,
avec montants annotés, acte budgétaire instrumenté et contrôle rationnel en
centimes. Le préfixe et les formulations sont traités par le [producteur
natif](../../live-observations/examples/capacity.rs). Les 24 coupons 3D
emploient un bilan de volumes et une référence analytique du pas discret.
Le protocole des coupons annonçait deux secs et deux préhumectés par famille.
Le test a relevé trois secs et un préhumecté pour le feutre, l’inverse
pour le textile. Les entrées ont été conservées, soit 12 secs et 12
préhumectés au total. Les 24 situations Sauvetage emploient des commandes,
caps, durées et vents nouveaux sur huit bouées et quatre radeaux. Le moteur
exécute `Partie::pas` à 60 Hz. Le contrôle séparé partage le spectre de houle.

Ces tests portent sur de nouvelles entrées des moteurs natifs et sur une
famille connue de partitions. Ils ne mesurent ni la généralisation à une
nouvelle tâche cognitive, ni la fidélité physique sur le terrain, ni les
applications graphiques. Les références physiques partagent des hypothèses
avec les simulations. Les 432 [captures](packets) produisent 378 mesures
contrôlées et 54 refus de Brain, aucun conflit. Les refus proviennent des
préfixes 6, 7, 11, 12, 13, 15, 17, 19 et 21. Ils restent visibles et payés.

## API native

Le [module de calibration](../../../crates/this-inert-generator/src/descent/research/allocation.rs)
ajoute `Comparison`, `Challenge`, `TransferCredit::calibrated` et
`calibration_report` à l’interface de recherche existante. Utilisation
depuis un hôte authentifiant les sources et les contrôles indépendants.

```rust
let credit = TransferCredit::from_peer_domains(&donors)?
    .calibrated(&paired_trials, true)?;
journal.step_observed(Some(&credit), observe)?;
archive.append_with_credit(revision, &journal.checkpoint()?, &credit)?;
```

Le panneau contient de 1 à 64 blocs de deux comparaisons, ordre direct et
ordre inverse. Chaque comparaison conserve les journaux local et transféré
et une observation réservée par facteur, avec preuve et prévisions par
modèle. Une cellule qui traverse le seuil inédit produit `None`.
Le solveur rejoue les certificats, vérifie les contrats, le prix unitaire,
la concordance des mesures et des revues, les ordres et les identités.
Il écarte les blocs répétés ou dépendants, les historiques invalidés,
les sources absentes et les preuves réutilisées dans une autre fonction.
L’hôte garantit la signification des domaines, des unités et des références.
Le banc épingle en outre les empreintes des journaux de #734 et contrôle
l’identité des seuils. Ce premier contrat exclut les greffes et les tarifs
hétérogènes. Une incompatibilité échoue explicitement.

Le [choix natif](../../../crates/this-inert-generator/src/descent/research/policy.rs)
reste une composition certifiée. Les choix utiles passent avant les
nouvelles tentatives que l’historique a trouvées stériles. Un refus seul
n’écarte aucune hypothèse. Si les autres sondes utiles sont épuisées, la
tentative différée redevient possible. Les pairs ne départagent que des
solutions à coût local égal. Il faut une réussite historique suffisante,
une partition soutenue par un autre moteur et du budget libéré ou suffisant.
La borne de couverture suppose des réponses exploitables et des modèles
encore séparables. Elle ne prédit pas la disponibilité du capteur.

Le champ `allocation` de chaque candidat conserve la borne, le budget
restant, le report d’une tentative et les conditions du départage.
`applied` signifie qu’un crédit de partition participe au coût. Pour
mesurer l’effet sur le plan, comparer au témoin avec `calibrated(..., false)`.
Un coût local est multiplié par 22, le dernier terme vaut 0 à 20 avec
appui ou 21 sans appui. La pénalité de report de 50 000 domine la borne
maximale pour une lecture à prix un, y compris les deux opérateurs.
Les certificats conservent les alternatives et la preuve d’optimalité.

## Ce que l’historique a transmis

Les 18 journaux de donneurs, dont 17 admissibles, et les 48 journaux de
comparaison sont rouverts depuis [OBrain](../OBRAIN.md). Coût du panneau
historique de 654 lectures, dont 78 pour les donneurs et 576 pour les deux
stratégies sur 24 plans. Les deux ordres ne comptent qu’une fois pour le
nombre de cas d’appui. Les conclusions historiques sont recalculées,
sans insertion des résultats cibles dans ce panneau.

| Facteur | Écart de classes direct / inverse | Écart inédit total | Cas gagnants | Répétitions stériles distinctes | Décision |
|---|---:|---:|---:|---:|---|
| Brain | −4 / 0 | −2 | 1 | 4 | Différer après refus |
| This-3D | 0 / −4 | −2 | 2 | 0 | Rester local |
| Game | +1 / +2 | 0 | 5 | 0 | Admettre les pairs sous conditions |

Aucun nom de moteur n’intervient dans les règles du solveur. Les identifiants
relient chaque facteur à sa propre histoire. Les donneurs de même domaine
restent exclus du crédit de partition.

## Comparaison sur la réserve

24 triplets × deux ordres × trois moteurs. Les 144 évaluations représentent
72 contextes distincts. Chaque stratégie consomme exactement 288 achats et
288 audits. La collecte initiale des 432 lectures, les rejeux et les tests
de reprise sont séparés. Une lecture est une unité de budget. Les temps CPU
varient selon le moteur. Les pas et vérifications ci-dessous sont ceux des
certificats de sélection et de projection, hors calibration, calculs de
préférence, mesures physiques, archivage et rejeu.

| Stratégie | Classes / 144 | Inédit / 144 | Refus débités | Pas | Vérifications | Lectures par validation |
|---|---:|---:|---:|---:|---:|---:|
| Ordre initial | 50 | 69 | 72 | 1 396 960 | 67 860 | 576/50 |
| Fixe | 26 | 86 | 72 | 1 384 202 | 65 160 | 576/26 |
| Locale | 88 | 93 | 72 | 680 494 | 171 762 | 576/88 |
| Transfert systématique | 86 | 93 | 72 | 709 771 | 176 639 | 576/86 |
| Allocation seule | 98 | 94 | 60 | 671 121 | 172 585 | 576/98 |
| Allocation et transfert conditionnel | 99 | 94 | 59 | 670 639 | 173 722 | 576/99 |

Par stratégie, 18 contrôles indisponibles pour chaque critère. Zéro erreur
sur les prévisions contrôlables émises. La stratégie complète conserve
27 ambiguïtés de classe et 32 abstentions sur l’inédit. Elle débite
13 refus de moins que la locale. Cinq lectures de plus vont à la 3D et
huit à Game.

| Moteur | Achats local → complet | Classes local → complet | Classes avec pairs systématiques | Inédit local → complet |
|---|---:|---:|---:|---:|
| Brain | 99 → 86 | 24 → 24 | 22 | 23 → 23 |
| This-3D | 92 → 97 | 29 → 34 | 25 | 32 → 33 |
| Game | 97 → 105 | 35 → 41 | 39 | 38 → 38 |

| Moteur | Classes direct local → complet | Classes inverse local → complet | Inédit direct local → complet | Inédit inverse local → complet |
|---|---:|---:|---:|---:|
| Brain | 12 → 12 | 12 → 12 | 12 → 12 | 11 → 11 |
| This-3D | 14 → 15 | 15 → 19 | 16 → 16 | 16 → 17 |
| Game | 18 → 22 | 17 → 19 | 19 → 19 | 19 → 19 |

**Conservation des gains Game.** +6/48 face au local, le même écart de
12,5 points que +3/24 dans #734. Les jeux diffèrent. Sur le nouveau jeu,
le transfert systématique gagne huit évaluations Game et en perd quatre
face au local. Le candidat conserve quatre de ces huit gains, rétablit les
quatre pertes et gagne deux autres évaluations. Il manque quatre gains
spécifiques du transfert systématique, aux cas 0 et 9 directs et 1 et 22
inverses. Les requêtes inédites Game passent de 39 avec transfert systématique
à 38 avec le candidat, à égalité avec le local.

**Mécanisme.** Le crédit est présent sur 31 achats sélectionnés dans 15
plans. Il change cinq plans par rapport à l’allocation seule. Le cas 15
direct commence par un refus Brain. Deux sondes Game isolent la classe 3,
puis trois sondes 3D isolent la classe 4. Sans crédit, Game reste entre
les classes 3 et 4. Le cas 6 direct fournit le contre-exemple. Le transfert
emploie une troisième sonde Game et laisse la 3D entre 3 et 4. La seule
allocation trouve la classe 4. Cette perte n’existe pas face au local, qui
laissait déjà la 3D ambiguë. La sélection complète modifie 16 plans sur
48 face au local. Tous les gains nets viennent des triplets avec refus.

## Persistance et reprise

Le manifeste de schéma 2 lie les donneurs ordonnés, les blocs de calibration,
les contrôles et le mode de décision. Le [pilote](../peer/interrupt-rust/src/main.rs)
attend le signal durable après vidage du WAL, tue son enfant par SIGKILL et
redémarre le solveur. Dans les deux essais, il reste trois achats et six
millions de pas réservés. Les deux révisions sont lisibles et les octets
finaux identiques au témoin continu. Aucun préfixe n’est racheté.

| Essai | Sondes avant | Après | Octets |
|---|---|---|---:|
| [Cas 0 fixé avant mesure](recovery.json) | 3, 4, 5 | 6, 9, 7 | 33 550 |
| [Cas 15 complémentaire](recovery-15.json) | 3, 8, 11 | 4, 7, 10 | 31 636 |

La reprise suppose un écrivain unique, le même contrat et des magasins de
confiance. Une panne de courant, une interruption pendant un effet externe
et les écritures concurrentes restent hors essai.

## Reproduire sous Linux

Depuis `experiments/meta-rhizome`, Rust stable, Bash et sha256sum.
Utiliser des destinations neuves. Pour le premier mode les trois producteurs
ont déjà tourné. La CI de This vérifie ces captures, les 288 journaux et les
reprises, puis la sortie de Brain dans le workflow consommateur.

```bash
bash allocation/check.sh /tmp/allocation
```

Pour appeler les producteurs des trois dépôts aux révisions indiquées dans
[drivers.sh](../peer/drivers.sh), utiliser deux dépôts propres. La première
commande reproduit les 432 captures. La seconde compare les six stratégies
sur ces captures, puis répète les 48 études du candidat avec des appels
natifs après sélection. Les deux reprises utilisent aussi les producteurs.

```bash
bash peer/drivers.sh /tmp/producteurs /chemin/this-3d /chemin/this-game allocation
THIS_HOLDOUT_DRIVERS=/tmp/producteurs bash allocation/check.sh /tmp/en-ligne
```

Les 576 lectures du passage connecté ont donné les mêmes 48 journaux et les
mêmes résultats à l’octet près. Aucune stratégie ne devient active par défaut.
