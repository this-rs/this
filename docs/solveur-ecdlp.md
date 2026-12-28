# Le logarithme discret sur courbes elliptiques, mesuré contre le solveur

Donné un point `P` et `Q = kP` sur une courbe `y² = x³ + x + b` sur `F_p`,
retrouver `k` : c'est le problème dur des courbes elliptiques. L'exemple `ecdlp`
le pose au solveur ouvert (`this-inert-generator`, module `cdcl_open`) et mesure
où il casse. Ce n'est pas un outil cryptographique : la réponse courte est
**oui pour les petites courbes, non pour les vraies**, chiffres à l'appui.

```text
cargo run --release -p this-inert-generator --example ecdlp -- run smoke
ecdlp list   [<suite>]
ecdlp run    [<suite>] [--rules activity,lookahead:16,turns:16] [--steps <n>]
```

Une suite est `smoke` (12 et 16 bits, celle des essais), `quick` (12 à 20 bits),
`full` (jusqu'à 22), ou des tailles en bits séparées par des virgules. Les
instances sont plantées depuis des graines fixes — même courbe et même secret
sur toutes les machines — et rejetées quand un secret plus petit atteint le
même `Q` (base d'ordre petit, le banc ne mesurerait rien). La limite est en pas
du solveur, pas en temps. Chaque `k` lu dans un modèle est vérifié sur la
courbe elle-même (`kP == Q`) et contre le secret planté ; un désaccord, ou la
réfutation d'une instance satisfiable, arrête le programme en erreur.

## L'encodage

Baby-step giant-step écrit en clauses. Avec `m = 2^(bits/2)` et `k = a·m + b`,
les points bébés `bP` et les points géants `Q − a·mP` sont sélectionnés dans des
tables précalculées par des arbres de multiplexeurs sur les bits de `b` et de
`a`, et les deux points sélectionnés sont forcés égaux. Écrire les tables coûte
déjà `O(m · bits)` clauses — le même ordre que la table BSGS elle-même. Ce qui
est mesuré, c'est donc ce que la recherche ajoute par-dessus la structure, pas
une façon de la battre. La dernière colonne chronomètre BSGS direct sur la même
instance, pour l'échelle.

Un second encodage, en circuit (double-and-add, arithmétique mod `p` en circuits
booléens, sans précalcul), a été mesuré hors dépôt : 6 bits en 1,2 s, 8 bits en
12,4 s, facteur ×3,2 par bit. Le solveur branche sur des variables
d'additionneurs ; les clauses apprises parlent de retenues, pas de points. Sans
XOR natif ni inprocessing, l'arithmétique est le terrain le plus défavorable.

## Mesures

Machine partagée à deux cœurs, release, limite 2×10⁹ pas sauf mention :

| bits | clauses | activity | lookahead:16 | turns:16 | BSGS direct |
|---:|---:|---:|---:|---:|---:|
| 12 | 8 691 | 7 ms | 32 ms | 6 ms | 0,1 ms |
| 16 | 46 635 | 48 ms | 1,5 s | 0,26 s | 0,2 ms |
| 18 | 105 971 | 3,3 s | 2,0 s | 2,2 s | 0,3 ms |
| 20 | 235 035 | inconnu (cap) | inconnu (cap) | 7,9 s | 0,7 ms |
| 22 | 517 183 | — | — | 75 s | 1,8 ms |
| 24 | — | — | — | non résolu en 185 s | — |

Le coût croît d'environ **×2,5 par bit** : 32 bits extrapolés ≈ 9 jours,
40 bits ≈ 40 ans. À 20 bits, chaque règle seule échoue au cap et
`solve_by_turns` réussit — le portfolio sert vraiment ici. Mais BSGS direct
reste ~40 000 fois plus rapide que sa version en clauses à 22 bits : le
solveur remplace un hachage par une recherche avec propagation sur un
demi-million de clauses.

## Pourquoi ça casse, et ce qui reste

Le SAT ne voit pas le groupe. En table, la structure est dans l'encodage et la
recherche paie par-dessus ; en circuit, elle ne voit que des retenues. La borne
générique du problème est `√n` (BSGS, Pollard), et une courbe réelle de
256 bits demande 2¹²⁸ opérations par cette voie — hors de portée des deux
côtés, SAT ou non.

Ce qui est résoluble avec le solveur : courbes jouets et paramètres faibles
(22 bits démontrés, peut-être 24–28 avec des heures), vérification et preuves
sur de petites instances, et les problèmes où la structure est logique plutôt
qu'algébrique. Ce qui ne l'est pas : casser une vraie courbe.

## Essais

`tests/ecdlp.rs` fige les instances `smoke` (courbe, secret, variables,
clauses) : changer le générateur change toutes les tables publiées. Il vérifie
aussi que le secret planté est le plus petit atteignant `Q`, et que chaque
règle le retrouve, modèle rejoué et `kP == Q` contrôlé sur la courbe.

```text
cargo test -p this-inert-generator --test ecdlp
cargo run --release -p this-inert-generator --example ecdlp -- run quick
```
