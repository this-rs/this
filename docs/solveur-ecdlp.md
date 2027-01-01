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
             [--seeds 0,1,2,3,4] [--xor] [--vivify off|fixed|adaptive] [--no-probe]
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
d'additionneurs, les clauses apprises parlent de retenues, pas de points.
L'arithmétique est le terrain le plus défavorable, et c'est là que la
vivification des clauses apprises et les parités natives sont mesurées
ci-dessous, ensemble et séparément.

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

### Circuit, vivification et XOR : quatre configurations

Deux interrupteurs, dans l'exemple comme dans `sat_families` : `--xor` garde
les parités que les clauses épellent déjà comme des parités
(`Options::detect_xors`, éteint sauf demande), `--no-vivify` éteint la
vivification des clauses apprises (`Options::vivify`, allumée par défaut).
Les quatre combinaisons, sur les mêmes instances, même cap de 2×10¹⁰ pas,
règles `activity` et `turns:16`, release, même machine partagée, une
commande par taille et configuration
(`ecdlp run --encoding circuit <bits> --rules activity,turns:16 [--xor]
[--no-vivify]`) : **baseline** (`--no-vivify`), **vivification** seule (aucun
interrupteur), **XOR** seul (`--xor --no-vivify`), **combiné** (`--xor`).
Chaque `k` est revérifié par l'exemple comme ci-dessus. Les trois premières
configurations reproduisent exactement, conflits et pas, les compteurs déjà
publiés de la baseline et des deux incréments pris séparément — la fusion ne
déplace rien, seul le combiné est nouveau.

| bits | règle | configuration | conflits | pas | ms | pas vs baseline |
|---:|---|---|---:|---:|---:|---:|
| 6 | activity | baseline | 21637 | 79402608 | 1301.3 | — |
| 6 | activity | vivification | 14988 | 57836866 | 946.2 | -27,2 % |
| 6 | activity | XOR | 14172 | 49207834 | 1010.6 | -38,0 % |
| 6 | activity | combiné | 14456 | 56378657 | 1050.3 | -29,0 % |
| 6 | turns:16 | baseline | 29920 | 131739811 | 2131.9 | — |
| 6 | turns:16 | vivification | 23097 | 101706007 | 1607.1 | -22,8 % |
| 6 | turns:16 | XOR | 24602 | 97814531 | 1818.2 | -25,8 % |
| 6 | turns:16 | combiné | 19699 | 77609795 | 1428.2 | -41,1 % |
| 7 | activity | baseline | 55852 | 304534464 | 4733.9 | — |
| 7 | activity | vivification | 35403 | 147754929 | 2313.1 | -51,5 % |
| 7 | activity | XOR | 44844 | 203536067 | 3752.1 | -33,2 % |
| 7 | activity | combiné | 41600 | 209256052 | 3615.2 | -31,3 % |
| 7 | turns:16 | baseline | 41338 | 184778284 | 2857.9 | — |
| 7 | turns:16 | vivification | 34347 | 154356110 | 2440.7 | -16,5 % |
| 7 | turns:16 | XOR | 27944 | 113027407 | 2048.7 | -38,8 % |
| 7 | turns:16 | combiné | 35850 | 156483018 | 2797.7 | -15,3 % |
| 8 | activity | baseline | 120428 | 863347494 | 12843.3 | — |
| 8 | activity | vivification | 106167 | 775039813 | 11394.0 | -10,2 % |
| 8 | activity | XOR | 140545 | 1127301126 | 18990.8 | +30,6 % |
| 8 | activity | combiné | 121117 | 816425761 | 13684.1 | -5,4 % |
| 8 | turns:16 | baseline | 292956 | 4733744898 | 50851.3 | — |
| 8 | turns:16 | vivification | 205786 | 2188390615 | 26110.6 | -53,8 % |
| 8 | turns:16 | XOR | 130782 | 934058305 | 16332.9 | -80,3 % |
| 8 | turns:16 | combiné | 168666 | 1717246476 | 22901.6 | -63,7 % |
| 9 | activity | baseline | 371527 | 4860241131 | 70941.1 | — |
| 9 | activity | vivification | 376936 | 3813793772 | 53396.3 | -21,5 % |
| 9 | activity | XOR | 998418 | 13983362001 | 232853.0 | +187,7 % |
| 9 | activity | combiné | 279613 | 3731693549 | 63697.7 | -23,2 % |
| 9 | turns:16 | baseline | 240710 | 4216646986 | 42611.7 | — |
| 9 | turns:16 | vivification | 355596 | 8136813789 | 72524.8 | +93,0 % |
| 9 | turns:16 | XOR | 271162 | 4967923402 | 62418.3 | +17,8 % |
| 9 | turns:16 | combiné | 259414 | 4731683703 | 57570.5 | +12,2 % |

Ce que la combinaison dit, sans arrondir :

- **Les gains ne s'additionnent pas.** Le combiné n'a les pas les plus bas
  que deux fois sur huit (6 bits en `turns:16`, −41 % ; 9 bits en
  `activity`, −23 %, conflits aussi les plus bas). Ailleurs il est entre les
  deux incréments seuls, ou derrière le meilleur des deux : à 7 et 8 bits en
  `turns:16`, XOR seul fait mieux que le combiné (−39 % et −80 % de pas
  contre −15 % et −64 %) ; à 6 et 7 bits en `activity`, vivification ou XOR
  seul fait mieux.
- **Contre la baseline, le combiné gagne presque partout en pas** — sauf
  9 bits en `turns:16` (+12 % de pas, +35 % de ms), où les trois
  configurations perdent contre la baseline. À 8 bits en `activity`, il
  gagne 5 % de pas mais perd 7 % de ms : le pas combiné coûte plus cher.
- **À 9 bits en `activity`, la vivification sauve la trajectoire XOR** :
  XOR seul explose (998 418 conflits, +188 % de pas, résolu seulement à
  14,0 G de pas), le combiné retombe à 279 613 conflits, sous la baseline
  comme sous la vivification seule en pas, mais pas en ms (63,7 s contre
  53,4 s pour la vivification seule).
- **10 bits reste inconnu au cap**, combiné compris : `activity`
  1 081 029 conflits atteints en 317,0 s, `turns:16` 910 121 en 205,6 s,
  contre 1 254 462 et 1 066 165 conflits atteints par la baseline au même
  cap. La portée ne bouge pas.
- Sur `sat_families` (`smoke` et `quick`, trois règles), le combiné est
  **inerte** : compteurs strictement identiques à la baseline, ligne par
  ligne (quick : 131 036 conflits et 1 463,9 M de pas en `activity`,
  33 827 et 101,1 M en `turns:16`, des deux côtés). Les formules du banc
  restent sous le seuil de vivification ou finissent avant le premier
  round, et aucune ne contient de porte XOR épelée à détecter ; seul le
  balayage de détection se voit, en ms, sur la plus grande (`random3-50000`
  en `activity` : 64 ms baseline, 88 ms combiné, compteurs égaux).
- Une instance par taille, une graine : le bruit de trajectoire seul vaut
  déjà un facteur ~2 en conflits à 7 bits sur cet encodage. Ces écarts
  disent ce que la combinaison fait sur ces instances, pas une loi.

Interaction à connaître : un round de vivification prouve par propagation,
parités comprises. Sur une parité détectée, la clause prouvée découle des
clauses données et la preuve RUP se rejoue ; sur une parité ajoutée
(`add_xor`) avec le journal de preuve allumé, elle exigerait des axiomes que
le round n'enregistre pas — les rounds restent donc éteints dans ce seul
cas, et c'est éprouvé par un test d'interaction (candidate raccourcie par
une parité, portes détectées vivifiées avec preuve rejouée, parité ajoutée
sans round journalisé mais avec rounds sans journal).

### Circuit, plusieurs graines : ce qui tient, ce qui était du bruit

Les tables ci-dessus sont une instance par taille (graine 0). L'exemple
gagne `--seeds` : la graine entre dans l'état xorshift du générateur, la
graine 0 reste exactement l'instance historique (compteurs reproduits à
l'identique), les autres tirent un autre secret sous les mêmes rejets.
Banc relancé ainsi, release, même machine, configurations entrelacées par
instance, règles `activity` et `turns:16`, cinq graines (0 à 4) à 6–9
bits et trois (0 à 2) à 10 bits, caps en pas déclarés avant mesure et
adaptés par taille : 5×10⁸ (6 bits), 1,5×10⁹ (7), 6×10⁹ (8), 10¹⁰ (9,
moitié du cap publié — la trajectoire XOR `activity` graine 0, résolue à
1,4×10¹⁰, y est censurée sciemment), 2×10⁹ (10, dixième du cap publié).
184 runs, 113 minutes de mesure additionnées, chaque `k` revérifié.
Médianes par taille, règle et configuration (pas en millions ; une
médiane au cap veut dire qu'au moins la moitié des graines y sont
inconnues, et les conflits médians sont alors ceux atteints au cap) :

| bits | règle | configuration | résolus | conflits méd. | pas méd. (M) | ms méd. |
|---:|---|---|---:|---:|---:|---:|
| 6 | activity | baseline | 5/5 | 11838 | 37 | 602 |
| 6 | activity | vivification | 5/5 | 7923 | 31 | 488 |
| 6 | activity | XOR | 5/5 | 8440 | 26 | 505 |
| 6 | activity | combiné | 5/5 | 13193 | 56 | 1113 |
| 6 | turns:16 | baseline | 5/5 | 16027 | 54 | 843 |
| 6 | turns:16 | vivification | 5/5 | 9157 | 35 | 539 |
| 6 | turns:16 | XOR | 5/5 | 17607 | 67 | 1192 |
| 6 | turns:16 | combiné | 5/5 | 12750 | 50 | 903 |
| 7 | activity | baseline | 5/5 | 55852 | 303 | 4715 |
| 7 | activity | vivification | 5/5 | 42696 | 246 | 3748 |
| 7 | activity | XOR | 5/5 | 44844 | 275 | 4855 |
| 7 | activity | combiné | 5/5 | 55289 | 321 | 5734 |
| 7 | turns:16 | baseline | 5/5 | 63353 | 340 | 5283 |
| 7 | turns:16 | vivification | 5/5 | 63781 | 421 | 6313 |
| 7 | turns:16 | XOR | 5/5 | 56355 | 331 | 5843 |
| 7 | turns:16 | combiné | 3/5 | 46365 | 271 | 5074 |
| 8 | activity | baseline | 5/5 | 217335 | 1866 | 27270 |
| 8 | activity | vivification | 5/5 | 287601 | 3118 | 45518 |
| 8 | activity | XOR | 5/5 | 209891 | 1858 | 31540 |
| 8 | activity | combiné | 5/5 | 185489 | 1646 | 30156 |
| 8 | turns:16 | baseline | 4/5 | 292956 | 4029 | 40192 |
| 8 | turns:16 | vivification | 5/5 | 300914 | 4520 | 47006 |
| 8 | turns:16 | XOR | 5/5 | 232799 | 2645 | 38250 |
| 8 | turns:16 | combiné | 5/5 | 187021 | 2192 | 29810 |
| 9 | activity | baseline | 2/5 | 703883 | 10000 (cap) | 138349 |
| 9 | activity | vivification | 1/5 | 646371 | 10000 (cap) | 141761 |
| 9 | activity | XOR | 1/5 | 690425 | 10000 (cap) | 158320 |
| 9 | activity | combiné | 3/5 | 654014 | 8021 | 134592 |
| 9 | turns:16 | baseline | 3/5 | 467814 | 9111 | 87180 |
| 9 | turns:16 | vivification | 1/5 | 571712 | 10000 (cap) | 96953 |
| 9 | turns:16 | XOR | 2/5 | 464525 | 10000 (cap) | 112888 |
| 9 | turns:16 | combiné | 2/5 | 505267 | 10000 (cap) | 110938 |
| 10 | activity | baseline | 0/3 | 246024 | 2000 (cap) | 27871 |
| 10 | activity | vivification | 0/3 | 238265 | 2000 (cap) | 28889 |
| 10 | activity | XOR | 0/3 | 227228 | 2000 (cap) | 31310 |
| 10 | activity | combiné | 0/3 | 220915 | 2000 (cap) | 32039 |
| 10 | turns:16 | baseline | 0/3 | 192973 | 2000 (cap) | 21808 |
| 10 | turns:16 | vivification | 0/3 | 192129 | 2000 (cap) | 22131 |
| 10 | turns:16 | XOR | 0/3 | 202857 | 2000 (cap) | 25499 |
| 10 | turns:16 | combiné | 0/3 | 189124 | 2000 (cap) | 26004 |

La lecture appariée (même instance, configuration contre baseline ;
victoire = résolu contre inconnu, ou moins de pas quand les deux
résolvent ; les deux inconnus sont indéterminés) est moins flatteuse que
la graine 0, et c'est le résultat :

- **La variance entre graines écrase les écarts de configuration.** En
  baseline, les pas varient d'un facteur 2,7 à 7,7 entre graines d'une
  même taille (6–8 bits). Les gains graine 0 ne se répètent pas : à
  7 bits en `activity`, la vivification gagnait 51 % de pas sur la
  graine 0 et perd sur les quatre autres (ratio médian apparié ×1,53) ;
  à 8 bits en `turns:16`, XOR gagnait 80 % sur la graine 0, ratio
  médian apparié ×0,97 sur les cinq.
- **En `activity`, rien ne tient.** Pool 6–9 bits (20 instances par
  configuration) : vivification 7 victoires / 10 défaites / 3
  indéterminés, ratio géométrique des pas ×1,09 sur les paires toutes
  deux résolues ; XOR 10/8/2, ×0,99 en pas mais ×1,13 en ms ; combiné
  10/8/2, ×1,09 en pas et ×1,23 en ms. Aucun test des signes ne
  s'approche d'un seuil (p ≥ 0,63). À 6 bits tout aide, à 7 bits en
  `activity` tout nuit (1 victoire sur 5 pour chaque configuration),
  à 8 c'est mixte : ce n'est pas un effet de taille propre, c'est du
  bruit de trajectoire autour d'un effet moyen proche de zéro, avec un
  coût par pas réel pour XOR et le combiné.
- **En `turns:16`, un signal, pas une preuve.** XOR ×0,83 et combiné
  ×0,77 en pas (géométrique, paires résolues, pool 6–9), vivification
  ×1,01. Le combiné en `turns:16` est le seul écart qui frôle un seuil
  sur 6–8 bits (12 victoires / 3 défaites, p = 0,035 au test des
  signes, ×0,69 en pas) — mais il retombe à p = 0,24 quand 9 bits
  entre dans le pool, et six comparaisons ont été regardées : à
  corriger pour multiplicité, il ne reste rien de significatif. C'est
  une piste (le portfolio profite peut-être des parités), pas un
  acquis.
- **« 9 bits résolus » était la graine 0.** Au cap de 10¹⁰ pas, chaque
  configuration ne résout que 1 à 3 graines sur 5 à 9 bits (combiné
  `activity` 3/5, baseline `turns:16` 3/5, vivification 1/5 des deux
  côtés) ; la graine 1 n'est résolue par aucune des huit combinaisons.
  Au cap publié de 2×10¹⁰ certaines passeraient — la portée honnête
  est « 8 bits presque toujours, 9 bits parfois », pas un seuil net.
- **10 bits au cap réduit : 0/24.** À 2×10⁹ pas, aucune graine,
  configuration ni règle ne résout ; à pas égaux, XOR et le combiné
  coûtent 13 à 18 % de ms en plus que la baseline et atteignent moins
  de conflits : le pas y est plus cher sans acheter de résolution.

Donc : ni la vivification ni XOR ni leur combinaison ne sont démontrés
utiles sur cet encodage en `activity` ; en `turns:16` le combiné a un
signal à confirmer avec plus de graines ou un autre banc avant d'en
faire un défaut. Les défauts actuels (vivification allumée, XOR éteint)
ne sont ni confirmés ni réfutés par ce banc — ils sont dans le bruit,
sauf le coût par pas de XOR, lui bien réel.

### Vivification adaptative : payer seulement quand ça rapporte

Le banc multi-graines dit que la vivification à horaire fixe ne tient pas :
elle dépense une part comptée du travail (jusqu'à la moitié des pas depuis
le round précédent) pour un rendement mesuré d'environ 0,3 littéral retiré
par millier de pas de round sur ce banc. `Options::vivify` devient donc un
horaire, `Vivify::{Off, Fixed, Adaptive}` : `Fixed` est l'horaire historique,
gardé pour la comparaison ; `Adaptive`, le nouveau défaut, règle fréquence et
budget sur ce que les rounds prouvent — premier round retardé en proportion
de la taille de formule, part initiale d'un seizième des pas, un round qui
retire au moins un littéral par millier de pas regagne part et fréquence, un
round sous un par quatre mille attend deux fois plus pour moitié moins, entre
les deux l'attente croît comme l'horaire fixe. Les compteurs disent le
rendement : `Metrics::vivify_tested`, `vivified`, `vivify_removed`,
`vivify_steps`, `vivify_rounds`, dernière colonne des exemples `ecdlp` et
`sat_families` (`--vivify off|fixed|adaptive`, `--no-vivify` reste `off`).

Banc apparié réduit, mêmes instances que le banc multi-graines (graines
0 à 4 à 6–8 bits, 0 à 2 à 9 bits), règles `activity` et `turns:16`, caps en
pas déclarés avant mesure et plus bas que le banc complet (2×10⁸, 10⁹,
3×10⁹, 5×10⁹), 108 runs, quatre workers — les pas et les verdicts sont la
mesure, les ms, gonflés par le parallélisme, ne sont que secondaires :

| bits | règle | off résolus | fixed résolus | adaptive résolus |
|---:|---|---:|---:|---:|
| 6 | activity | 5/5 | 5/5 | 5/5 |
| 6 | turns:16 | 5/5 | 5/5 | 5/5 |
| 7 | activity | 5/5 | 5/5 | 4/5 |
| 7 | turns:16 | 4/5 | 5/5 | 5/5 |
| 8 | activity | 5/5 | 2/5 | 5/5 |
| 8 | turns:16 | 2/5 | 1/5 | 3/5 |
| 9 | activity | 1/3 | 1/3 | 2/3 |
| 9 | turns:16 | 1/3 | 0/3 | 0/3 |

Lecture appariée (victoire = résolu contre inconnu, ou moins de pas quand
les deux résolvent) : adaptive contre off 17 victoires / 15 défaites /
4 indéterminés, contre fixed 15/15/6 — aucun écart significatif, et le ratio
géométrique des pas sur les paires toutes deux résolues est défavorable
(×1,05 et ×1,02 contre off), biaisé par la censure : adaptive résout des
instances que fixed laisse au cap, qui sortent alors du ratio. Ce qui tient,
c'est le coût : 228 millions de pas de rounds contre 1 228 pour fixed
(×5,4 de moins, 0,5 % des pas contre 2,1 %), 62 448 clauses testées contre
257 863, pour 29 instances résolues sur 36 contre 24 à fixed et 28 à off.
L'adaptatif ne démontre pas que vivifier aide ; il démontre qu'on peut
garder les rounds presque gratuitement quand ils ne paient pas, et rendre
leur part quand ils paient. Sur `sat_families` smoke et quick, compteurs
strictement identiques à `off`, les deux règles et `turns:16` compris : les
rounds y restent inertes (seuil de taille, trop peu de conflits).

### Probing borné : des faits, pas des trajectoires

Deuxième levier, empilé sur la vivification adaptative : le probing
(`Options::probe`, allumé par défaut, `--no-probe` pour l'éteindre). De temps
en temps, revenu à aucune décision, les variables ouvertes les plus actives
(1 024 au plus par round, jamais deux rounds de suite la même) sont essayées
dans les deux sens par propagation unitaire, pour une part comptée des pas
(un seizième au départ, réglée comme la vivification selon que le round prouve
des faits ou non ; premier round après deux fois l'attente de base de la
vivification). Un essai qui conflit prouve le littéral opposé — un *failed
literal* — et un littéral forcé par les deux essais est un fait aussi. Les
faits sont enregistrés comme unités dans le journal de preuve, et le rejeu RUP
les revérifie ; mêmes garde-fous que la vivification (seuil de 4 096 clauses
données, ni hypothèses, ni sommes, ni règles, ni parités ajoutées sous
journal). Compteurs : `Metrics::{probed, probe_facts, probe_steps,
probe_rounds}`, dernière colonne des exemples.

Même banc apparié réduit que la vivification adaptative, probing contre
adaptive seul (mêmes caps, mêmes instances) :

| bits | règle | adaptive | adaptive + probing |
|---:|---|---:|---:|
| 6 | activity | 5/5 | 5/5 |
| 6 | turns:16 | 5/5 | 5/5 |
| 7 | activity | 4/5 | 5/5 |
| 7 | turns:16 | 5/5 | 4/5 |
| 8 | activity | 5/5 | 5/5 |
| 8 | turns:16 | 3/5 | 5/5 |
| 9 | activity | 2/3 | 1/3 |
| 9 | turns:16 | 0/3 | 0/3 |

30 résolus sur 36 contre 29 ; lecture appariée 21 victoires / 9 défaites /
6 indéterminés sur les deux règles (activity 11/4/3, p = 0,12 au test des
signes ; turns:16 10/5/3, p = 0,30) ; pas géométriques des paires résolues
×0,82 en activity et ×0,77 en turns:16. Le coût est celui promis : 160
millions de pas de probing sur l'ensemble du banc, 0,36 % des pas, pour
36 236 faits prouvés sur 571 286 variables essayées — les faits viennent par
cascades (des centaines d'un coup sur certaines instances, aucun sur
d'autres). C'est le premier incrément dont l'effet dépasse le bruit de
trajectoire dans le bon sens sur les deux règles, sans être une preuve : à
9 bits il résout moins qu'adaptive seul, et deux ratios appariés dépassent
×2,6. Sur `sat_families` smoke et quick, compteurs identiques à probing
éteint (seuil) ; sur `colouring-400` (4 360 clauses, hors suite quick), aucun
fait prouvé et des pas qui bougent dans les deux sens — le round y est un
redémarrage de plus, pas une source de faits.

Essais différentiels : 200 formules 3-SAT aléatoires de 9 variables
rembourrées au seuil, confrontées à toutes leurs affectations, preuves RUP
rejouées avec le journal allumé ; faits failed et impliqués sur un exemple
construit ; budget épuisé puis reprise ; aucun round sous hypothèse et somme.

À 10 bits, cap réduit de 2×10⁹ pas, graines 0 à 2 : adaptive + probing
0/6, adaptive + probing + XOR 0/6, conflits au cap du même ordre que les
configurations du banc multi-graines (activity ~243–251k, turns:16
~184–207k). Le mur tient toujours à ce cap ; le probing déplace la frontière
à 8 bits, pas à 10.

### BVE borné : mesuré, rejeté

Troisième levier envisagé, l'élimination de variables bornée (BVE) : éliminer
une variable quand ses résolvantes non tautologiques ne font pas croître la
formule (croissance ≤ 0, ou ≤ +2), reconstruire le modèle en sens inverse.
Mesuré hors solveur sur les formules circuit graine 0, élimination gloutonne :
26 % des variables éliminées à toutes les tailles (2 356/8 851 à 6 bits,
9 544/36 783 à 10), mais seulement 4 à 6 % de clauses en moins et 7 à 10 %
de littéraux en plus — les résolvantes allongent les clauses (jusqu'à
`bits` littéraux). Résolue ensuite par le solveur actuel (adaptive +
probing, `activity`, graines 0 à 4 à 6–7 bits, reconstruction vérifiée sur
la formule d'origine et `k` revérifié), la formule réduite coûte en pas
géométriques ×1,05 celle d'origine, 4 victoires / 6 défaites, temps
d'élimination non compté. Le bénéfice n'est donc pas là sur cet encodage, et
le risque d'intégration est le plus gros des trois leviers : les résolvantes
ne sont pas des lemmes RUP (le journal de preuve additionnel ne les rejoue
pas), l'élimination casse l'incrémentalité (clauses ajoutées entre deux
recherches, hypothèses sur variables éliminées), et sommes, parités et règles
parlent de variables que l'élimination ferait disparaître. Rejeté par mesure
et par risque ; à rouvrir seulement avec une preuve DRAT complète et un banc
où la formule réduite gagne.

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
générateur change toutes les tables publiées. Il éprouve aussi les graines :
graine 0 identique à l'historique des deux encodages, graines 0 à 4
distinctes et valides à 6, 7 et 8 bits circuit, graine 1 résolue à 6 bits. Il vérifie aussi que le secret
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
