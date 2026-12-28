# Le logarithme discret sur courbes elliptiques, mesuré contre le solveur

Donné un point `P` et `Q = kP` sur une courbe `y² = x³ + x + b` sur `F_p`,
retrouver `k` : c'est le problème dur des courbes elliptiques. L'exemple `ecdlp`
le pose au solveur ouvert (`this-inert-generator`, module `cdcl_open`) et mesure
où il casse. Ce n'est pas un outil cryptographique : la réponse courte est
**oui pour les petites courbes, non pour les vraies**, chiffres à l'appui.

```text
cargo run --release -p this-inert-generator --example ecdlp -- run smoke
cargo run --release -p this-inert-generator --example ecdlp -- run --encoding circuit quick
ecdlp list   [<suite>] [--encoding table|circuit]
ecdlp run    [<suite>] [--encoding table|circuit]
             [--rules activity,lookahead:16,turns:16] [--steps <n>]
```

Deux encodages du même problème : `table` (le défaut) et `circuit`, le banc
baseline sans précalcul. Les suites suivent l'encodage. Table : `smoke` (12 et
16 bits, celle des essais), `quick` (12 à 20 bits), `full` (jusqu'à 22).
Circuit : `smoke` (6 bits), `quick` (6, 7, 8), `full` (6 à 12). Dans les deux
cas, des tailles en bits séparées par des virgules marchent aussi. Les
instances sont plantées depuis des graines fixes — même courbe et même secret
sur toutes les machines — et rejetées quand un secret plus petit atteint le
même `Q` (base d'ordre petit, le banc ne mesurerait rien). La limite est en pas
du solveur, pas en temps. Chaque `k` lu dans un modèle est vérifié sur la
courbe elle-même (`kP == Q`) et contre le secret planté, et le modèle est
rejoué contre les clauses ; un désaccord, ou la réfutation d'une instance
satisfiable, arrête le programme en erreur.

## Les deux encodages

**Table** : baby-step giant-step écrit en clauses. Avec `m = 2^(bits/2)` et
`k = a·m + b`, les points bébés `bP` et les points géants `Q − a·mP` sont
sélectionnés dans des tables précalculées par des arbres de multiplexeurs sur
les bits de `b` et de `a`, et les deux points sélectionnés sont forcés égaux.
Écrire les tables coûte déjà `O(m · bits)` clauses — le même ordre que la table
BSGS elle-même. Ce qui est mesuré, c'est donc ce que la recherche ajoute
par-dessus la structure, pas une façon de la battre. La dernière colonne
chronomètre BSGS direct sur la même instance, pour l'échelle.

**Circuit** : double-and-add depuis le bit de poids fort de `k` (planté à 1,
l'accumulateur part donc du point de base), un pas par bit restant, sans
aucune table. La pente de chaque doublement et de chaque addition
conditionnelle est une inconnue `λ < p`, fixée par multiplication plutôt que
par division : `λ·2y = 3x² + a (mod p)` pour un doublement, et sous le bit,
`λ·(Px − x) = Py − y (mod p)` pour l'ajout du point de base. L'arithmétique
mod `p` est en circuits booléens (Tseitin) : additionneurs à retenue propagée,
produits en carry-save, réduction par `p = 2^bits − c` avec `c` petit. La
formule reste polynomiale en `bits` — c'est la recherche seule qui est mesurée,
et elle casse bien plus tôt : le solveur branche sur des variables
d'additionneurs, les clauses apprises parlent de retenues, pas de points. Sans
XOR natif ni inprocessing, l'arithmétique est le terrain le plus défavorable.

Le prix de l'encodage circuit est une hypothèse de chemin générique : aucun
pas ne doit rencontrer le point à l'infini, que le circuit ne sait pas
représenter (doublement d'un point avec `y = 0`, addition conditionnelle sur
`P` lui-même). Les clauses `y ≠ 0` et `x ≠ Px` excluent ces chemins par
construction ; l'instance plantée doit donc les éviter aussi, ce que le
générateur circuit impose en plus du rejet « secret plus petit », et ce que
l'encodeur vérifie par assertion. Les instances circuit viennent des mêmes
graines que les instances table — graine xorshift64
`0x9e3779b97f4a7c15 ^ bits·0x2545 ^ tentative·0x9e37`, `p` plus grand premier
sous `2^bits`, courbe `y² = x³ + x + b` avec `b = 1, 2, …`, secret masqué à
`bits` avec le bit de poids fort à 1 — et coïncident avec elles quand le
premier secret tiré passe les deux acceptations (c'est le cas à 12 et 16 bits).

## Mesures

### Table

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


### Circuit (baseline)

Même machine, release, limite par défaut 2×10¹⁰ pas, une seule commande
reproductible : `ecdlp run --encoding circuit full`. Instances
(`bits` : `p`, `k` planté) — 6 : 61, 44 ; 7 : 127, 81 ; 8 : 251, 209 ;
9 : 509, 286 ; 10 : 1021, 886 ; 11 : 2039, 1412 ; 12 : 4093, 2937. La colonne
`brute ms` chronomètre les additions répétées jusqu'au `k` planté (un coût en
`O(k)`, pas le pire cas), `bsgs ms` le BSGS direct sur la même instance.
`unknown (steps)` veut dire cap atteint, pas insatisfiable.

| bits | p | vars | clauses | rule | verdict | conflicts | steps | ms | brute ms | bsgs ms |
|---:|---:|---:|---:|---|---|---:|---:|---:|---:|---:|
| 6 | 61 | 8851 | 37144 | activity | solved | 21637 | 79402608 | 1202.3 | 0.03 | 0.01 |
| 6 | 61 | 8851 | 37144 | lookahead:16 | solved | 5540 | 1981889352 | 5972.8 | 0.03 | 0.01 |
| 6 | 61 | 8851 | 37144 | turns:16 | solved | 29920 | 131739811 | 1949.0 | 0.03 | 0.01 |
| 7 | 127 | 11998 | 49990 | activity | solved | 55852 | 304534464 | 4358.8 | 0.01 | 0.01 |
| 7 | 127 | 11998 | 49990 | lookahead:16 | solved | 15958 | 7458524488 | 22453.0 | 0.01 | 0.01 |
| 7 | 127 | 11998 | 49990 | turns:16 | solved | 41338 | 184778284 | 2777.1 | 0.01 | 0.01 |
| 8 | 251 | 19900 | 83680 | activity | solved | 120428 | 863347494 | 12324.0 | 0.03 | 0.01 |
| 8 | 251 | 19900 | 83680 | lookahead:16 | unknown (steps) | 21129 | 20000104055 | 64545.5 | 0.03 | 0.01 |
| 8 | 251 | 19900 | 83680 | turns:16 | solved | 292956 | 4733744898 | 48086.9 | 0.03 | 0.01 |
| 9 | 509 | 27394 | 115231 | activity | solved | 371527 | 4860241131 | 66249.0 | 0.04 | 0.03 |
| 9 | 509 | 27394 | 115231 | lookahead:16 | unknown (steps) | 8555 | 20000378434 | 55589.9 | 0.04 | 0.03 |
| 9 | 509 | 27394 | 115231 | turns:16 | solved | 240710 | 4216646986 | 39718.5 | 0.04 | 0.03 |
| 10 | 1021 | 36783 | 154820 | activity | unknown (steps) | 1254462 | 20000000029 | 255848.5 | 0.16 | 0.02 |
| 10 | 1021 | 36783 | 154820 | lookahead:16 | unknown (steps) | 3958 | 20000383324 | 51789.2 | 0.16 | 0.02 |
| 10 | 1021 | 36783 | 154820 | turns:16 | unknown (steps) | 1066165 | 20000000136 | 172512.5 | 0.16 | 0.02 |
| 11 | 2039 | 48845 | 205645 | activity | unknown (steps) | 1567095 | 20000000016 | 241265.9 | 0.25 | 0.05 |
| 11 | 2039 | 48845 | 205645 | lookahead:16 | unknown (steps) | 5996 | 20000466830 | 52885.7 | 0.25 | 0.05 |
| 11 | 2039 | 48845 | 205645 | turns:16 | unknown (steps) | 1054950 | 20000000073 | 174046.5 | 0.25 | 0.05 |
| 12 | 4093 | 61401 | 258707 | activity | unknown (steps) | 1490961 | 20000000254 | 239222.3 | 0.58 | 0.05 |
| 12 | 4093 | 61401 | 258707 | lookahead:16 | unknown (steps) | 3257 | 20000280988 | 45311.5 | 0.58 | 0.05 |
| 12 | 4093 | 61401 | 258707 | turns:16 | unknown (steps) | 843841 | 20000000198 | 175001.5 | 0.58 | 0.05 |

Ce que la baseline dit :

- **Portée : 9 bits résolus, 10 inconnus au cap pour les trois règles.**
  `activity` passe de 1,20 s (6 bits) à 66,2 s (9 bits), soit environ ×4 en
  pas par bit sur la plage résolue (×3,8, ×2,8, ×5,6) ; à 10 bits elle atteint
  le cap avec 1 254 462 conflits, contre 371 527 pour résoudre 9 bits. Ces
  chiffres reproduisent la mesure hors dépôt qui a motivé le portage
  (1,2 s, 4,36 s, 12,43 s en `activity` à 6, 7, 8 bits) : mêmes graines, mêmes
  instances, même encodage.
- **`turns:16` est tantôt le meilleur, tantôt le pire.** Meilleur à 7 bits
  (2,78 s) et à 9 bits (39,7 s contre 66,2 s pour `activity` seule), quatre
  fois plus lent qu'`activity` à 8 bits (48,1 s contre 12,3 s). Le portfolio
  sert, mais sa variance est réelle à cette échelle.
- **`lookahead:16` décide bien et paie cher.** Ses conflits sont 4 à 40 fois
  moins nombreux (8 555 au cap à 9 bits, là où `activity` en met 371 527 pour
  résoudre), mais chaque décision relit toutes les clauses données et essaie
  32 propagations, comptées en pas : le cap en pas le frappe dès 8 bits, et
  le temps mural suit (64,5 s inconnu à 8 bits, contre 12,3 s résolu pour
  `activity`). Qualité de décision et coût de décision sont deux choses.
- **La taille de formule n'est pas le goulot.** Les clauses croissent
  polynomialement (37 144 à 6 bits, 258 707 à 12), pendant que la recherche
  explose. Et l'échelle reste sans appel : à 9 bits, BSGS direct prend
  0,03 ms là où le meilleur SAT prend 39,7 s — un facteur ~10⁶, sur une
  instance que la force brute elle-même atteint en 0,04 ms.

## Pourquoi ça casse, et ce qui reste

Le SAT ne voit pas le groupe. En table, la structure est dans l'encodage et la
recherche paie par-dessus ; en circuit, elle ne voit que des retenues. La borne
générique du problème est `√n` (BSGS, Pollard), et une courbe réelle de
256 bits demande 2¹²⁸ opérations par cette voie — hors de portée des deux
côtés, SAT ou non.

Ce qui est résoluble avec le solveur : courbes jouets et paramètres faibles
(22 bits démontrés en table, peut-être 24–28 avec des heures ; 9 bits en
circuit, 10 inconnus au cap), vérification et preuves sur de petites
instances, et les problèmes où la structure est logique plutôt
qu'algébrique. Ce qui ne l'est pas : casser une vraie courbe.

## Essais

`tests/ecdlp.rs` fige les instances `smoke` table et les instances baseline
circuit 6 à 8 bits (courbe, secret, variables, clauses) : changer le
générateur change toutes les tables publiées. Il vérifie aussi que le secret
planté est le plus petit atteignant `Q` (par BSGS et, côté circuit, par
additions répétées), que le chemin double-and-add planté reste générique et
qu'un chemin non générique est refusé par l'encodeur, et que le secret est
retrouvé — chaque règle côté table, `activity` côté circuit smoke, deux fois
avec des compteurs identiques — modèle rejoué et `kP == Q` contrôlé sur la
courbe.

```text
cargo test -p this-inert-generator --test ecdlp
cargo run --release -p this-inert-generator --example ecdlp -- run quick
cargo run --release -p this-inert-generator --example ecdlp -- run --encoding circuit full
```
