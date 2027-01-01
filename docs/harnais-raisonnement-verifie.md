# Raisonner sur des affirmations : un outil optionnel du harnais

`this_inert_generator::resolve` prend ce qui est **connu**, ce qui est seulement
**supposé** et des **règles** entre les deux, et dit exactement ce qui tient
ensemble, ce qui en découle et ce qu'il faut abandonner quand ça ne tient pas.
Il repose sur le solveur du crate (`cdcl_open`) sans le modifier.

Rien n'est branché par défaut : un hôte choisit de l'exposer. Aucun outil
n'apparaît dans les hôtes existants et aucune permission n'est élargie.

```text
resolve_claims({
  "known":   ["door_locked", "!has_key"],
  "assumed": ["can_enter"],
  "rules":   [{"name": "needs key", "if": ["door_locked", "can_enter"], "then": ["has_key"]}],
  "why":     ["can_enter"]
})
→ CONFLICT, proved (RUP proof replayed by an independent checker): these cannot all hold together:
  - known "door_locked"
  - known "!has_key"
  - assumed "can_enter" (trust 1)
  - rule 1 ("needs key")
  None of these can be dropped.
  REPAIR, proved the cheapest (cost 1): give up assumed "can_enter" (trust 1). …
  CERTAIN (follows from what is known and the rules alone): !can_enter
  WHY can_enter: RULED OUT, certain (…), by: …
```

## Ce qu'il répond

| Réponse | Sens |
|---|---|
| `CONTRADICTION` | ce qui est connu et les règles fermes ne tiennent pas ensemble ; rien d'autre n'est dit |
| `CONFLICT` | les suppositions ne peuvent pas toutes être gardées : l'ensemble en cause, dont rien ne peut être retiré |
| `REPAIR` | quoi abandonner, du moins coûteux (somme des `trust`) au plus coûteux : ce sont les diagnostics du conflit |
| `CONSISTENT` | un scénario satisfait tout |
| `CERTAIN` | ce qui découle du connu et des règles fermes seuls |
| `EXPECTED` | ce qui découle en plus quand les suppositions tiennent |
| `AFTER THE REPAIR` | ce qui découle une fois la première réparation faite |
| `WHY x` | `FOLLOWS`, `RULED OUT` ou `OPEN` ; de quoi, sans rien de trop ; et pour chaque appui s'il est **nécessaire** (sans lui seul, la conclusion tombe) |

Une règle est ferme, sauf si elle porte son propre `trust` : elle devient alors
une chose qu'on peut abandonner, comme une supposition. `what_if` prend des
littéraux pour vrais le temps d'un appel.

## Trois façons de le brancher

| Voie | Quand | Ce que vous liez |
|---|---|---|
| **Outil libre** | un agent vérifie son propre raisonnement | `ResolveTool::new()` dans `Toolboxes::with` |
| **Outil lié à un hôte** | l'hôte détient les faits : un monde de jeu, une mémoire, un graphe | `ResolveTool::over(theorie)` ou `over_live(\|\| theorie())` |
| **API typée** | du code hôte, sans modèle ni harnais | `resolve::Theory`, sans la feature `harness` |

À côté de ces trois voies, **l'audit** (`audit_claims`, `Theory::audit`) lit tout
l'hôte et dit où il ne tient pas debout : voir « L'audit », plus bas.

### Outil lié : le modèle n'ajoute jamais au certain

```rust
let outil = ResolveTool::over_live(move || monde.theorie())   // relu à chaque appel
    .named("npc_reason")                                       // deux outils liés : deux noms
    .with_limits(resolve::Limits::QUICK)                       // un tour de PNJ : peu de travail
    .with_note("Claims: night, gate_shut, guard_awake, player_seen, alarm.");
let outils = Toolboxes::new().with(Rc::new(outil));
```

Ce que l'appel donne comme `known` et ses règles sont tenus pour des
suppositions, et `CERTAIN` ne repose que sur l'hôte et sur ce que l'appel
suppose par `what_if`. Deux règles le garantissent, toutes deux ajoutées après
#615, qui ne les avait pas :

- **Un choix déclaré par l'appel a au moins deux valeurs distinctes.** Un choix
  à une seule valeur est une certitude déguisée ; l'outil libre l'accepte,
  l'outil lié le refuse.
- **Une réparation fait d'abord perdre le moins possible à l'hôte, puis à
  l'appel.** La parole de l'appel cède avant une supposition de l'hôte, quelle
  que soit sa confiance ; la réponse le dit (`REPAIR ORDER`) et le coût affiché
  reste la somme des confiances.

La réponse marque `[host]` ce qui vient de l'hôte. Un appel ne change rien : la
théorie de l'hôte est lue, les ajouts de l'appel durent un appel.

**Un appel lié ne lit que ce qu'il peut toucher.** Les énoncés et les règles
d'un hôte se rangent en parties qui ne partagent ni affirmation ni choix, sauf
les affirmations que l'hôte tient pour certaines (plus bas) : rien de l'une ne
pèse sur l'autre. L'appel est répondu sur les parties que ses propres noms
atteignent, comme si elles étaient tout l'hôte, et sur elles seules.

- **Le temps d'un appel suit ce dont il parle, plus la taille de l'hôte** : sur
  un hôte de 100 000 affirmations en parties de 10, 0,04 ms au lieu de 0,29 s lu
  en entier (0,93 s avant ce travail).
- **`CERTAIN`, `EXPECTED` et `AFTER THE REPAIR` ne listent que ce qui découle
  dans ces parties**, au lieu de centaines de conséquences sans rapport.
- **La réponse dit ce qu'elle a lu**, en dernière ligne et dans `scope` :
  `SCOPE: read 12 of the host's 1054 statements and rules…`, puis l'état du
  reste — il tient debout seul, ou tant de parties de l'hôte ne tiennent pas
  debout seules, ou tant n'ont pas été tranchées dans les limites de l'appel
  (`"rest": "unsettled"`, et `unsettled` à côté de `torn` : on ne sait pas si
  elles tiennent, la réponse ne dit pas qu'elles ne tiennent pas), ou il n'a
  pas été regardé.
- **Chaque énoncé garde sa place dans la théorie de l'hôte** (`id`) et chaque
  règle son rang.

Quand l'hôte tient debout seul, c'est la réponse de l'hôte entier : même
statut, mêmes réparations dans le même ordre, mêmes conséquences, même verdict
pour chaque `why`. Quand il ne tient pas, la réponse de l'hôte entier parle du
premier conflit trouvé n'importe où ; celle-ci parle de ce que l'appel nomme, et
signale les autres parties en conflit. Un graphe de croyances réel a presque
toujours une affirmation réfutée quelque part : c'est le cas courant, pas
l'exception.

**Ce que l'hôte tient pour certain ne lie rien.** Une affirmation tenue pour
certaine, dans un seul sens, est la même dans tous les scénarios, quoi qu'on
abandonne : deux règles qui la nomment ne sont pas liées par elle. Chacune est
lue avec l'énoncé qui la tient pour certaine, et ce que l'une permet ne dépend
pas de l'autre. Sans cela, un fait sur lequel mille affirmations reposent en
fait une seule partie, et un appel sur l'une les lit toutes : c'est la forme
d'un magasin de preuves, où les faits sont justement ce que tout le monde cite.

**Ce que des règles fermes en tirent ne lie rien non plus.** Une affirmation
qu'une observation exclut (« vu » est connu, « jamais vu et base ensemble » est
une règle ferme : « base » ne tient pas), et chacune de celles qui ne tiennent
pas sans elle (« si d alors base »), est elle aussi la même dans tous les
scénarios. L'outil suit les règles fermes pas à pas depuis ce que l'hôte
énonce : par propagation seule, jamais par une recherche, aussi loin que cela
va. Une affirmation fixée ainsi ne lie rien ; ce qui la nomme est lu avec ce
dont elle découle (la règle qui la donne et ce dont découlent les autres
affirmations de cette règle, jusqu'à ce qui est énoncé), pas avec tout ce qui la
nomme. C'est l'autre forme d'un graphe de croyances réel : une hypothèse
réfutée, et tout ce qui reposait sur elle.

De chaque affirmation fixée, seule la règle qui la donne est gardée ; ce dont
elle découle se remonte à la demande, pour les affirmations qu'un appel lit et
aucune autre. Un hôte peut avoir autant d'affirmations certaines que
d'affirmations, chacune reposant sur toutes celles d'avant.

L'ordre est fixe, pour que ce dont découle une affirmation soit une seule
chose : à chaque pas, les règles fermes qui nomment une affirmation fixée au pas
d'avant sont lues dans l'ordre de l'hôte, sous ce qui était fixé avant ce pas ;
une règle à qui il ne reste qu'une affirmation à fixer la fixe, et la première
à le faire est ce dont l'affirmation découle. Une règle peut en donner plusieurs
(« si A alors B et C ») ; si le certain la contredit déjà sur l'une, ou si elle
demande deux choses qui ne vont pas ensemble, elle n'en donne aucune et est lue
là où elle ne tient pas. Un énoncé ou une règle ferme qui
ne dit que du certain (l'énoncé qui tient un fait, « si A alors B » quand A et
B sont fixés et que la règle tient) n'est d'aucune partie : il est prêté à
chaque partie qui nomme ce qui en découle.

- **L'appel sur une affirmation lit cette affirmation et le fait, pas ce que le
  fait soutient ailleurs.** Mesuré sur un store (`hub_scale`, plus bas) : 100 000
  affirmations en chaînes de dix reposant sur dix faits datés, 76 ms et 20 001
  énoncés lus par appel avant, 0,11 ms et 21 énoncés maintenant.
- **L'appel sur une affirmation qui repose sur une affirmation exclue lit ce dont
  la sienne découle, pas les autres qui en dépendent.** Mesuré
  (`refuted_scale`, plus bas) : 100 000 affirmations supposées reposant sur une
  affirmation que l'hôte exclut. Coupé à ce qui est énoncé, c'est une seule
  partie que chaque appel lit en entier : 3,1 s. Maintenant 0,034 ms et 4
  énoncés lus.
- **Ce qui va contre le certain est une partie à soi** : une hypothèse sur une
  affirmation exclue, deux faits qui s'excluent, une règle ferme que deux
  affirmations fixées violent. Chacune se répare seule ; l'audit en compte une
  par hypothèse emportée, là où la coupe à ce qui est énoncé comptait une seule
  partie pour toute la chaîne. Une partie qui ne fait que tenir une affirmation
  pour certaine tient debout quoi que dise le reste : elle n'est ni lue ni
  comparée.
- **Demander `why` d'un fait énoncé, c'est parler de tout ce qui le nomme** :
  l'appel lit sa partie, toutes celles qui le citent, et celles qui citent une
  affirmation qu'il donne à lui seul — ce qu'une observation exclut fait partie
  de ce qu'on demande d'elle (`resolve::asked`).
- **Demander `why` d'une affirmation que des règles donnent, c'est demander
  pourquoi** : l'appel lit sa partie, ce qui la nomme, ce dont elle découle et
  tout ce qui pourrait la donner autrement. Pas ce qui en découle : ce peut être
  tout l'hôte, et cela ne dit rien du pourquoi. `why` d'une affirmation exclue
  dont 100 000 autres dépendent lit 3 énoncés, en 0,023 ms.
- **Citer l'une ou l'autre dans une règle de l'appel, l'affirmer ou la
  supposer**, c'est la citer comme le ferait une règle de l'hôte : elle vient
  tenue pour certaine, avec ce dont elle découle, et rien d'autre de l'hôte n'est
  lu pour elle.
- **Tenue pour certaine dans les deux sens**, une affirmation n'est la même
  dans aucun scénario : elle lie comme une autre, et l'appel reçoit la
  contradiction.
- **Ce qui est exact reste exact** : l'hôte entier tient debout si et seulement
  si chaque partie tient avec ses faits, et les réparations d'une partie sont
  celles de l'hôte. Deux choses, en revanche, ne se lisent que sur l'hôte
  entier, parce qu'elles parlent de ce qui redonnerait le fait s'il n'était pas
  tenu pour certain :
  - *« nécessaire »*, quand quelque chose qui n'est pas lu pourrait donner une
    affirmation certaine telle qu'elle est. Pourrait la donner : ce qui repose
    sur elle (« si d alors elle »), une raison en sa faveur, un compte où elle
    figure, un autre énoncé qui la dit. Ne le pourrait pas : ce qu'elle donne, ce
    qu'elle exclut, ce qui parle d'elle dans l'autre sens. Mille plates-bandes
    peuvent citer le soleil ; aucune ne donnerait le soleil, et il est dit
    nécessaire. Quand quelque chose le pourrait, la réponse ne dit ni l'un ni
    l'autre de l'énoncé qui tient l'affirmation, ni de ce dont elle découle :
    `needed: null`, `needed_elsewhere: "unexamined"`, et dans le texte « held as
    known: whether the rest of the host gives it as well was not looked into »
    pour l'énoncé, « gives a claim held for certain: whether the rest of the host
    gives that claim as well was not looked into » pour le reste. Trouvé non
    nécessaire sur la partie, il ne l'est pas non plus sur l'hôte, et c'est dit.
  - *quel conflit est montré*. L'hôte entier peut expliquer un fait par ce qui
    le redonne ailleurs (une jauge supposée qui dit que le puits est sec) ; la
    partie montre le conflit qui s'appuie sur l'énoncé qui tient le fait (le
    puits est tenu pour sec). Les deux sont des conflits de l'hôte dont aucun
    énoncé n'est de trop.
- **La réponse le dit** : `SCOPE` ajoute combien d'affirmations lues comme
  certaines pourraient aussi être données par quelque chose de l'hôte qui n'a pas
  été lu (`scope.known_named_elsewhere`), et que `why` le lit.
- **Deux faits tenus pour certains qui s'excluent** sont une contradiction de
  leur partie à eux. L'appel qui ne fait que citer l'un le lit comme certain et
  ne la voit pas : l'outil lié à une théorie la compte parmi les parties qui ne
  tiennent pas ailleurs, `why` du fait la montre, et sur un store, où le reste
  n'est pas regardé, il faut ce `why` ou l'audit, qui lit tout et la montre
  (`an_audit_shows_what_no_call_was_about`).
- **Quand le socle se contredit par une chaîne** (le premier maillon connu
  vrai, le dernier connu faux), ce qui découle de l'un rencontre ce qui découle
  de l'autre : la partie en conflit est la règle où les deux se rencontrent,
  lue avec les deux chaînes. Les hypothèses de part et d'autre sont jugées
  contre ce qui a été fixé de leur côté, chacune dans sa partie.
- **Un hôte qui tend lui-même ses parties** (`over_reach_for`) et qui coupe à
  une affirmation que ses règles donnent la tend avec ce dont elle découle, et
  le dit de la même façon (`named_elsewhere`) : la réponse cherche seule, dans
  ce qui lui est tendu, ce dont l'affirmation découle.

L'état du reste est regardé une fois par théorie : au premier appel pour
`over`, à la deuxième fois que la même théorie revient pour `over_live`. Il est
regardé dans les limites de l'outil : `with_limits` le fait regarder à nouveau.
`.whole()` rend le comportement d'avant : tout l'hôte à chaque appel, toutes
ses conséquences.

**Un monde qui bouge est suivi.** Une fois le reste d'un hôte vivant regardé,
il n'est plus relu en entier quand l'hôte change : une partie qui est, mot pour
mot, une partie de la théorie d'avant (mêmes énoncés et règles dans le même
ordre, même confiance, mêmes noms et valeurs — leur rang dans l'hôte ne compte
pas) reste ce qu'elle a été trouvée, tenue, déchirée ou non tranchée dans les
limites ; seules les parties qui ont changé sont lues. Le suivi commence aussi
quand la théorie d'avant n'avait pas été regardée mais que la moitié au moins de
ses parties sont encore là. Un hôte qui est un autre à chaque appel n'est pas
suivi : la comparaison s'arrête dès que plus de la moitié des parties
diffèrent, rien n'est lu, et la réponse dit que le reste n'a pas été regardé.

Ce que ça coûte et ce que ça donne (`live_scale`, essai ignoré ; un hôte en
parties de dix affirmations dont une change entre deux appels) :

| par appel sur l'hôte qui a bougé | 10 000 affirmations | 100 000 |
|---|---:|---:|
| avant : le reste n'est pas regardé | 1,6 ms | 17 ms |
| maintenant : le reste est suivi, 4 parties lues au plus | 1,7 ms | 24 ms |
| ce qu'il faut pour le savoir : tout relire | 2,3 ms | 33 ms |

Cet hôte tient une affirmation sur 97 pour certaine. Coupé à ces affirmations,
il a 9,7 % de parties en plus à comparer (10 972 au lieu de 10 000) : suivre
coûte 4 à 6 % de plus qu'avant cette coupe (1,99 → 2,11 ms et 24,7 → 25,8 ms,
mesurés dos à dos). Suivre ce que les règles donnent de ces affirmations ne
coûte rien de plus à cet hôte : 2,07 → 1,74 ms à 10 000 affirmations, 24,6 →
24,3 ms à 100 000, mesurés dos à dos en médianes de cinq exécutions alternées.
Et tout relire coûte trois fois moins qu'avant (7,1 → 2,3 ms, 96 → 33 ms),
depuis que les parties qui tiennent sont tranchées sans le solveur : à 100 000
affirmations, suivre ne gagne plus qu'un quart.

Le raisonnement suit le changement ; ce qui reste proportionnel à l'hôte est sa
manutention — le découper en parties et comparer chaque partie à celle d'avant
(+0,5 ms et +9,5 ms par appel), en plus de ce que l'hôte met à tendre sa
théorie. Pour descendre en dessous, il faut que l'hôte dise ce qui a changé au
lieu de tendre le tout : ce n'est pas fait.

Deux appels sont lus sur l'hôte entier sans qu'on le demande :

- **Un appel qui ne nomme rien de l'hôte et n'énonce rien** (`{}`,
  `{"repairs": 2}`) demande ce que l'hôte tient : il reçoit le conflit de
  l'hôte et ses conséquences, pas « consistent » pour zéro énoncé lu.
- **Un hôte dont une règle ne nomme rien** — un compte sur une liste vide,
  « au moins un des soutiens » d'une affirmation qui n'en a aucun. Cette règle
  n'est dans aucune partie, aucun appel ne la nomme, et elle peut ne pas
  pouvoir tenir : la lire par parties la laisserait de côté.

**Un hôte trop grand pour être relu : il tend lui-même ses parties.**

```rust
let outil = ResolveTool::over_graph(mon_graphe);          // un graphe d'affirmations
let outil = ResolveTool::over_reach(move |noms| …);       // ou n'importe quel hôte
```

Un magasin d'affirmations est déjà un graphe. `resolve::graph::Graph` est ce
qu'un hôte dit du sien, en quatre questions : quels nœuds portent ce nom, quelle
affirmation porte ce nœud et comment elle est tenue (`Known`, `Assumed(confiance)`),
quelles arêtes en partent et lesquelles y arrivent (`Requires`, `Excludes`,
`Supports(confiance)`). `theory_for` part des nœuds que l'appel nomme, suit les
arêtes dans les deux sens, ramène aussi tout nœud du même nom, et ne lit rien
d'autre. La partie lue est close : la réponse est celle que l'appel aurait sur
la partie de la théorie entière qu'il atteint.

Une affirmation certaine arrête la chaîne d'arêtes : atteinte depuis une
affirmation qui ne l'est pas, elle est citée, et ses autres arêtes ne sont pas
lues, si nombreuses soient-elles. C'est pourquoi les arêtes entrantes se lisent
du nœud lui-même (`links_to`, que chaque store écrit) : l'arête d'un fait vers
l'affirmation qui le cite vient sans lire les mille autres qui en partent.

Certaine, elle l'est de deux façons : le store la tient pour certaine, ou elle
**tombe**, parce que quelque chose de certain l'exclut ou qu'elle ne tient pas
sans une autre qui tombe. Cela se décide depuis l'affirmation, en remontant ce
dont elle dépend jusqu'à ce qui l'exclut, sans rien lire de ce qui repose sur
elle. L'appel sur une affirmation qui dépend d'une hypothèse réfutée lit cette
chaîne, et aucune des mille autres qui en dépendent aussi. Une affirmation dont
un fait a besoin est certaine également, mais le savoir demanderait de lire
tout ce qui repose sur elle : sur un graphe, elle lie comme une autre.

Deux questions facultatives disent au parcours ce qu'il peut ne pas lire :

- `in_degree`, combien d'arêtes arrivent à un nœud. Un fait cité auquel seize
  arêtes au plus arrivent est alors lu quand même, pour savoir si quelque chose
  d'autre le donne, et « nécessaire » est dit de lui comme sur le store entier.
  Sans elle, ce n'est jamais su d'un fait seulement cité. **`in_degree` ne doit
  pas parcourir les arêtes** : elle est demandée pour chaque fait cité, et un
  compte qui les relit coûte ce que la coupe épargne.
- `excluding`, quels nœuds excluent celui-ci, quand le store sait les trouver
  sans lire les autres arêtes qui y arrivent. Sans elle, elles sont toutes lues
  — les arêtes, pas les affirmations d'où elles viennent.

Un appel lit chaque nœud une fois et ses arêtes une fois dans chaque sens : ce
qu'un nœud représente est gardé le temps de l'appel, et la théorie est écrite
de ces mêmes lectures. Sur un store qui change pendant l'appel, la réponse
porte donc sur ce que le parcours a vu, pas sur un mélange de deux états. Un
nœud que l'index des noms ne donne pas encore, rencontré par une arête, est
quand même un nœud de son affirmation, comme à la lecture du store entier.

Avec `over_reach`, l'hôte reçoit les noms que l'appel mentionne et fournit la
théorie qu'ils atteignent. Il doit inclure toutes les règles applicables, y
compris celles qui ne portent sur aucun nom. L'outil ne peut pas retrouver une
règle que l'hôte aurait omise. Un hôte qui coupe lui-même là où il tient une
affirmation pour certaine prend `over_reach_for` : il reçoit aussi les noms dont
l'appel demande `why`, pour tendre tout ce qui nomme ceux-là, et dit de quelles
affirmations certaines il a laissé de côté ce qui les nomme
(`Theory::named_elsewhere`), ce que `over_graph` fait pour un graphe.

`resolve::mentioned` relève les affirmations et les choix effectivement nommés.
Ainsi, `{"why":["porte"]}` vise `porte` et `{"why":["why"]}` vise `why`. Les
clés de structure, les libellés de règles et les valeurs possibles des choix
ne déclenchent aucune lecture. Dans `{"choices":{"temps":["sec","pluie"]}}`,
seul le nom `temps` désigne un choix.

Les lecteurs `over_graph` et `over_reach` ne disposent que d'une vue partielle.
Une demande explicite de lecture intégrale par `.whole()`, ou un appel valide
qui ne nomme et n'énonce rien, échoue avec `whole host unavailable`. Pour une
lecture intégrale, fournir la théorie complète par `over` ou `over_live`.

### API typée : le graphe que l'hôte a déjà

Un nœud est une affirmation, une arête est une règle, une justification à
plusieurs prémisses est un `if` à plusieurs littéraux. Quelle arête veut dire
quoi est le choix de l'hôte, fait une fois :

```rust
let mut t = Theory::new();
let (a, b) = (t.claim("cache_reusable")?, t.claim("codec_exact")?);
t.known(mesure)?;                 // observé, reproductible : connu
t.assume(a, 2)?;                  // affirmé : tenu jusqu'à conflit, confiance 2
t.implies(a, b)?;                 // A dépend de B
t.excludes(b, lossy)?;            // B réfute « lossy »
t.rule(Rule::when([m1, m2]).then([lossy]).named("évidence").trusted(8))?;  // soutien : peut céder
let reponse = t.resolve(&Query::default(), Limits::DEFAULT);
```

`examples/resolve_graph.rs` fait ce trajet sur un petit graphe. Cette voie n'a
pas les bornes d'une requête : une requête ajoute au plus 4 096 affirmations et
8 192 énoncés, un hôte en énonce jusqu'à un million.

### Sur un store obrain : `this::raisonnement`

```rust
// Cargo.toml : this = { features = ["obrain-raisonnement"] }
use this::raisonnement::{outil, Nomenclature};
let outils = Toolboxes::new().with(Rc::new(outil(store.clone(), Nomenclature::default())));
```

`outil` rend `resolve_claims` branché sur le graphe d'affirmations du store. À
chaque appel il part des nœuds nommés (par l'index de la propriété `name`, qu'il
crée s'il manque), suit les arêtes et ne lit rien d'autre du store : rien n'est
relu en entier, rien n'est gardé d'un appel à l'autre, et ce que le store tient
au moment de l'appel est ce sur quoi le modèle est répondu. Un `Event`, ou une
`Evidence` reproductible, arrête la chaîne : l'appel sur une affirmation lit ce
fait, pas les autres affirmations qu'il soutient. Une affirmation réfutée
l'arrête aussi. Le store tient à l'écriture le compte des arêtes de chaque type
qui arrivent à un nœud : l'adaptateur s'en sert pour `in_degree` et pour savoir
sans rien lire que personne ne réfute un nœud, tant que le store s'y fie
(`typed_degree_reliable`) ; quand une arête `REFUTE` y arrive parmi d'autres, il
parcourt la chaîne d'arêtes en ne gardant que celles de ce type.
`Affirmations::theorie()` donne la théorie de tout le store ; `outil_diagnostic`
en fait l'outil `audit_claims`, qui la relit à chaque appel et dit où le store
ne tient pas debout (voir « L'audit »).

`Nomenclature` nomme les labels, les arêtes et les confiances. Sa valeur par
défaut est la couche conceptuelle telle qu'elle est écrite aujourd'hui :

| Dans le store | Dans la théorie |
|---|---|
| `Event` ; `Evidence` avec `reproductible: true` | connu |
| `Evidence` non reproductible | supposé, confiance 50 |
| `Claim` | supposé, confiance 5 |
| arête `DEPEND_DE` de A vers B | règle ferme « si A alors B » |
| arête `REFUTE` de A vers B | règle ferme « jamais A et B ensemble » |
| arête `SOUTIENT` de A vers B | règle « si A alors B », confiance 2 : elle cède la première |
| `REPOND_A`, `PRODUIT`, `PORTE_SUR`, tout autre label | rien |

Le `statut` écrit sur un `Claim` n'est jamais une prémisse : c'est ce que la
réponse permet de vérifier. Les règles ne sont pas nommées, pour que la
réponse les montre telles qu'elles sont (`if A then B`).

`tests/resolve_claims_obrain.rs` passe par la boucle réelle du harnais avec cet
outil, un seul pour trois appels : avant une observation, tout tient ;
l'observation et son arête `REFUTE` écrites dans le store, la même question
reçoit « exclu, certain », avec l'observation et les deux dépendances dont cela
découle ; et quand le modèle affirme comme connue l'affirmation réfutée, le
certain ne bouge pas. Sur un store de 97 nœuds et 152 énoncés, dont douze parties
en conflit, l'outil répond comme celui qui relit tout le store, sur huit
appels, en lisant de 0 à 6 énoncés. Et sur un store de 63 nœuds où un fait daté
soutient trente affirmations (`a_fact_many_claims_cite_is_read_once`), il lit
7 énoncés sur 154 pour un appel sur l'une, 6 pour celle qu'une observation
réfute, dit « nécessaire » de cette observation, lit pour `why` du fait tout ce
qui le nomme et le fait seul quand une règle de l'appel le cite, chaque fois
comme l'outil qui relit tout le store.

Ce n'est pas une procédure d'obrain : `deny.toml` y refuse les dépendances git
et `this-inert-generator` n'est pas publié. Le raccord vit des côtés qui ont
déjà les deux : `this`, et le serveur MCP d'`obrain-platform`, qui épingle ce
crate à un commit de ce dépôt et porte son propre adaptateur
(`crates/obrain-cli/src/raisonnement.rs`).

## L'audit : où l'hôte ne tient pas debout

`resolve_claims` lié répond sur ce que l'appel nomme. Du reste de l'hôte il dit
au mieux combien de parties ne tiennent pas, et sur un store il ne le regarde
pas. Un fait tenu pour certain et supposé faux ailleurs, deux observations
certaines qui s'excluent, une affirmation réfutée et toujours supposée : rien
de cela n'est montré à un appel qui nomme autre chose. L'audit est l'autre
question. Il lit tout l'hôte une fois, par parties qui ne partagent que ce qui
est tenu pour certain, et montre chaque partie qui ne tient pas avec son
conflit et ce qu'il faut abandonner pour la réparer.

| Voie | Ce que vous liez |
|---|---|
| API typée | `theorie.audit(limites, combien)` rend un `Audit` : `holds()`, `parts()`, `torn()`, `unsettled()`, `text()`, `json()` |
| Outil du harnais | `AuditTool::over(theorie)` ou `over_live(\|\| theorie())`, à côté de `ResolveTool` dans le même `Toolboxes` : l'outil `audit_claims`, déclaré en lecture |
| Store obrain | `this::raisonnement::outil_diagnostic(store, Nomenclature::default())`, qui relit le store à chaque appel |
| Hôte sans le harnais | `resolve::audit_shown(arguments)` lit l'appel et `audit_parameters()` en donne le schéma, les mêmes que ceux de l'outil |

L'appel prend un seul argument, facultatif : `show`, le nombre de parties à
montrer en entier (5 par défaut, 50 au plus, 0 pour seulement compter). Sur
`examples/claims/beliefs.json` — une commande payée et non expédiée, une porte,
un pique-nique — `resolve_request --audit` écrit ce que le modèle lirait :

```text
TORN: 2 of the 3 parts do not hold together on their own (10 statements and rules read). Nothing in one part bears on another: each is mended on its own, and asking why of one of its claims says more of it.

PART 1 of 2, 3 statements and rules about "paid", "shipped":
CONTRADICTION, proved (RUP proof replayed by an independent checker): what is known and the rules cannot hold together:
- known "paid"
- known "!shipped"
- rule 1 ("paid orders ship")
None of these can be dropped, and none is an assumption that could be given up: correct what is stated as known, or a rule. Nothing else is reported: from a contradiction anything follows.

PART 2 of 2, 4 statements and rules about "can_enter":
CONFLICT, proved (RUP proof replayed by an independent checker): these cannot all hold together:
- known "door_locked"
- known "!has_key"
- assumed "can_enter" (trust 2)
- rule 2 ("needs key")
None of these can be dropped.
REPAIR, proved the cheapest (cost 2): give up assumed "can_enter" (trust 2). The rest then holds together (checked).
Other repairs may exist: ask for more with "repairs".
```

- **`HOLDS`** : chaque partie tient seule, donc l'hôte entier tient debout.
  C'est une équivalence, pas un sondage. **`TORN`** : combien de parties ne
  tiennent pas, chacune réparable sans toucher aux autres. **`UNSETTLED`** :
  rien n'a été trouvé qui ne tienne pas, mais les limites n'ont pas tranché
  toutes les parties ; l'audit ne dit alors pas que l'hôte tient.
- Une partie montrée porte la réponse qu'aurait un appel qui ne nomme qu'elle :
  conflit réduit et prouvé, réparation la moins chère. Dans le résultat
  structuré (`shown[].answer`), chaque énoncé est appelé par sa place dans
  l'hôte, comme dans une réponse de `resolve_claims`.
- Les parties non montrées sont comptées, et trente-deux au plus sont nommées
  par un littéral (`not_shown` ; `ask` pour une partie montrée) : `why` de ce
  littéral sur `resolve_claims` lit sa partie et y trouve le même conflit. Une
  partie faite d'affirmations tenues pour certaines est le seul cas où cet
  appel lit plus qu'elle : tout ce qui nomme l'affirmation.
- Deux conflits qui passent par un même fait certain sont deux parties : une
  chaîne qui aboutit à une affirmation connue fausse, et la supposition de
  cette même affirmation, se réparent chacune de son côté et sont comptées
  chacune.
- Un hôte dont une règle ne nomme rien est une seule partie, lue en entier.
- Son coût est celui de l'hôte, pas d'une question (voir les mesures) : il se
  demande par son nom, pas avant chaque appel.

## Ce qui est qualifié, et par quel essai

Tous les essais sont dans `crates/this-inert-generator` (`src/resolve/tests.rs`,
`tests/resolve_harness.rs`, `tests/guarded_repairs.rs`).

| Garantie | Essai |
|---|---|
| Statut, conflit et sa minimalité, réparations dans l'ordre de coût sans en manquer, certain / attendu / après réparation, verdict de chaque `why`, minimalité de ses appuis et « nécessaire » : identiques à l'énumération de toutes les affectations par un lecteur qui ne partage rien avec le module (1 500 théories aléatoires de toutes les formes) | `answers_match_every_assignment` |
| Un scénario est relu contre un énoncé comme le lecteur le lit : chaque énoncé de 600 théories, dans chaque affectation | `a_scenario_is_read_as_written` |
| À court de travail, la réponse dit moins et jamais faux (1 200 théories sous des limites tirées au hasard) | `starved_answers_stay_true` |
| « La moins chère » et « aucune autre réparation » recomptés par une seconde routine, confrontée à tous les sous-ensembles (3 000 tirages) | `the_counts_behind_a_repair_agree_with_every_subset` |
| Une réfutation par propagation seule est sa propre preuve ; sinon une preuve est écrite et rejouée, ou jugée par le vérificateur du Harnais | `a_refutation_by_propagation_is_its_own_proof` |
| Deux retraits au même prix peuvent avoir des effets différents. Vérification du retrait exact dans les deux ordres de déclaration | `dropping_an_unrelated_statement_has_the_same_price_but_leaves_the_conflict` |
| Un appel lié déclare un choix et une règle homonyme de celle de l’hôte. Vérification des retraits, des coûts par origine, des ex æquo et de la fin de liste sur 54 cas avec quatre plafonds | `guarded_choices_and_rules_report_the_exact_ranked_repairs` |
| Même requête, même réponse | `the_same_request_gets_the_same_answer` |
| Un appel lié n'ajoute jamais au certain, y compris par un choix à une valeur | `a_guarded_call_never_adds_to_what_is_certain`, `guarded_choices_do_not_create_certain_facts` |
| Sur 4 000 paires tirées, 2 263 appels lus dont 560 avec un choix propre. Les conclusions certaines restent celles de l’hôte avec les mêmes suppositions `what_if`, aux énoncés de l’appel près. Parmi les 1 248 réponses en conflit, 660 le sont déjà dans cette référence et 588 le deviennent avec les autres apports de l’appel | `a_bound_call_is_as_certain_as_its_host_alone` |
| Un appel lié lu sur ses parties est l'appel sur un hôte réduit à ces parties, que l'essai découpe lui-même d'après les deux requêtes : il suit seul, pas à pas, ce que les règles fermes donnent de ce qui est énoncé, règles à plusieurs conclusions comprises, et ce qui est certain ne lie rien ; la place de chaque énoncé est vérifiée dans la théorie de l'hôte entier, et le nombre d'autres parties en conflit aussi. Quand l'hôte tient debout, c'est en plus l'appel sur l'hôte entier : même statut, mêmes réparations dans le même ordre, mêmes conséquences, mêmes verdicts ; un conflit ou des appuis qui différeraient de ceux de l'hôte entier sont vérifiés sur lui par le solveur seul. 4 000 appels sur des hôtes où des affirmations sans groupe sont citées partout, certaines dans un sens, dans les deux ou pas du tout : 3 119 lus sur des parties, dont 1 360 avec l'hôte en conflit ailleurs et 1 411 confrontés aussi à l'hôte entier (430 en conflit) ; 1 123 à cheval sur deux parties ; 770 qui citent une affirmation certaine sans en demander `why` ; 455 lus avec une affirmation certaine que quelque chose de non lu pourrait donner, comptée par la réponse comme par l'essai ; 281 lus avec une affirmation que des règles donnent (38 à plus d'un pas) ; 3 630 places vérifiées ; 791 refusés dans les mêmes mots | `a_bound_call_read_on_its_parts_is_the_call_on_the_whole_host` |
| La même chose sur des hôtes où beaucoup découle de ce qui est énoncé (une affirmation sur trois est de celles que tout le monde cite, jusqu'à cinq règles par groupe) : 4 000 appels, 2 924 lus sur des parties, 824 confrontés aussi à l'hôte entier ; 889 lus avec une affirmation que des règles donnent, 197 à plus d'un pas ; 1 487 lus avec une affirmation certaine que quelque chose de non lu pourrait donner, 374 fois une que des règles donnent | `a_bound_call_read_with_what_rules_give_is_the_call_on_the_whole_host` |
| Et coupé comme l'est un store lu par ses arêtes, à ce qui est énoncé et à ce qui en tombe : 3 113 lus sur des parties, 1 408 confrontés aussi à l'hôte entier (428 en conflit), 1 129 à cheval sur deux parties ; 423 lus avec une affirmation certaine que quelque chose de non lu pourrait donner ; 96 avec une affirmation que des règles donnent parce qu'elle tombe, 3 à plus d'un pas ; 791 refusés dans les mêmes mots | `a_bound_call_read_on_parts_cut_as_a_graph_is_the_call_on_the_whole_host` |
| Ce qu'une partie ne dit pas, l'essai le calcule seul, littéral par littéral et à la place de chaque énoncé dans la partie : sur ces appels, 20 réponses où un appui — l'énoncé qui tient un fait, ou un énoncé ou une règle dont une affirmation certaine découle — n'est pas dit nécessaire alors que les parties seules le diraient (11 fois face à l'hôte entier, qui dit l'un ou l'autre) ; 52 et 25 sur les hôtes où beaucoup découle, 16 et 10 coupé comme un store lu par ses arêtes ; partout ailleurs « nécessaire » est celui de l'hôte entier, et le texte dit lequel des deux cas | les trois essais ci-dessus |
| Un hôte qui tend lui-même ses parties (`over_reach_for`), d'après les noms que l'outil lui donne et ceux dont l'appel demande `why`, avec ce dont découle chaque affirmation certaine qu'il tend, et qui dit où il a coupé (`named_elsewhere`), obtient la même réponse sur tous ces appels — la réponse cherche seule, dans ce qui lui est tendu, ce dont l'affirmation découle — et refuse ceux que l'hôte entier refuse | les trois essais ci-dessus |
| Ce que l'hôte tient pour certain ne lie rien : un jardin de 40 plates-bandes sous un même soleil est 41 parties, une par plate-bande et deux pour celle que ce soleil interdit (ce qu'on y suppose semé, que le certain exclut, et ce qui y pousserait) ; un appel sur l'une lit 3 énoncés sur 82, répond ce que l'hôte entier dit d'elle, et dit le soleil nécessaire, que quarante autres nomment et qu'aucune ne donnerait ; avec une jauge supposée qui le donnerait, il ne le dit plus ; `why` du soleil lit tout et rend la réponse de l'hôte entier à la lettre ; cité dans une règle de l'appel ou supposé faux, le soleil est lu seul ; la plate-bande que ce soleil interdit est montrée à l'appel qui la nomme | `what_is_held_as_known_links_nothing` |
| Ce que des règles fermes donnent ne lie rien, si loin et si nombreux que ce soit : deux cents règles à la suite d'un fait, l'appel sur la dernière affirmation lit 202 énoncés sur 206 avec la réponse de l'hôte entier ; `why` de celle du milieu lit ce dont elle découle et ce qui la nomme, pas ce qui en découle ; `why` du fait lit un énoncé ; une affirmation donnée à partir de trente faits et, par une seconde règle, d'un seul : `why` lit les deux et dit de chaque appui ce qu'en dit l'hôte entier, l'appel sur ce qui en découle n'en lit qu'une et ne tranche pas | `what_rules_give_links_nothing_however_far` |
| Une règle qui donne plusieurs affirmations est lue pour chacune, avec le nom des autres : chaque partie se lit, l'appel lit 4 énoncés sur 7 et l'audit montre la partie en conflit au lieu de la dire non montrée ; une règle que le certain contredit ne donne rien et ne tient pas là où elle est, nulle part ailleurs | `a_rule_that_gives_several_claims_is_read_for_each` |
| Tenue pour certaine dans les deux sens, une affirmation lie encore, et l'appel reçoit la contradiction | `a_claim_held_both_ways_still_links` |
| Une partie cite ce qui est certain, pas ce qui le redonne ailleurs : l'hôte entier montre le conflit qui passe par une jauge supposée, la partie celui qui s'appuie sur le puits tenu pour sec ; les deux sont des conflits de l'hôte dont aucun énoncé n'est de trop, d'après le solveur seul ; statut et réparations identiques. Quand deux règles fermes redonnent le fait ailleurs, l'hôte entier dit « non nécessaire », la partie ne dit ni l'un ni l'autre, et `why` du fait rend la réponse de l'hôte entier | `a_part_cites_what_is_known_and_not_what_else_gives_it` |
| Les parties qu'un même fait réfute sont trouvées chacune sur un seul moteur : 106 sur 602, une recherche pour chacune des quatre que la propagation ne montre pas et aucune autre ; le fait est aussi supposé faux, une règle l'exclut avant l'énoncé qui le tient, une partie le redonne par une supposition, et aucun des trois ne fausse le décompte ; chaque partie lue seule dit pareil | `parts_torn_by_one_known_claim_are_each_found`, `what_is_certain_stays_when_a_part_is_taken_away` |
| Les parties qui tiennent sont tranchées sans recherche : après propagation, un scénario fini est relu énoncé par énoncé, tel qu'écrit. Sur 500 hôtes tirés (15 873 parties, 988 déchirées), les parties trouvées déchirées sont exactement celles qui, lues seules, ne tiennent pas ; 317 de ces hôtes ont une partie qui demande une recherche ; sous des limites courtes la réponse dit moins et jamais faux ; une réfutation qui porte sur plusieurs parties n'est mise au compte d'aucune | `the_torn_parts_of_a_host_are_found_on_one_engine`, `a_refutation_not_laid_on_one_part_tears_none` |
| Une partie qui va contre le certain n'en déchire aucune autre : là où les parties sont jugées ensemble, les affirmations certaines sont posées d'abord, chacune comme ce qu'elle est. Essayé sur une règle qui dit deux fois la même chose, où la propagation qui juge les parties ne retrouve pas seule ce que la coupe a fixé : ce qui est supposé contre une affirmation certaine est trouvé en conflit, ce qui est dit d'une autre tient, toutes les parties sur un moteur comme ces deux-là prises ensemble, et chacune lue seule dit pareil | `a_part_against_what_is_certain_tears_no_other` |
| Des parties qui changent dans le même mouvement sont lues avec ce qui leur est prêté : le fait devient supposé faux là où il est tenu, la partie qu'il réfute change aussi, et la réponse est celle d'un outil bâti pour la théorie d'après | `parts_that_change_together_are_read_with_what_is_lent` |
| Un graphe qui tend la partie que ses noms atteignent en suivant ses arêtes (`over_graph`) répond comme le même graphe lu en entier et découpé par l'outil, énoncé pour énoncé, « nécessaire » compris : 9 000 appels sur des graphes en grappes, parfois reliées, avec un nœud sur cinq tenu pour certain, un nom porté par deux nœuds et des nœuds qui ne portent aucune affirmation ; un graphe sur deux est fait pour que des affirmations tombent, parfois loin de ce qui les exclut. 8 886 sur moins d'énoncés que le graphe n'en tient, autant que l'outil en découpe ; 6 524 en conflit ; 1 644 qui demandent `why` d'une affirmation qui tombe, 2 456 qui en atteignent une, 478 à plus d'un pas de ce qui l'exclut ; 2 601 lus avec une affirmation certaine que quelque chose de non lu pourrait donner, comptée pareil des deux côtés. Un store qui ne compte pas ses arêtes, et un qui trouve seules celles qui excluent, donnent la même réponse, à ce qu'ils disent des faits cités près | `a_graph_hands_over_the_part_its_names_reach` |
| Une affirmation exclue arrête la chaîne d'arêtes : sur un store où quarante affirmations reposent sur elle, chacune avec une autre par-dessus, l'appel sur l'une de ces dernières lit quatre nœuds, et de l'affirmation exclue aucune arête qui y arrive, sauf celle qui l'exclut ; un store qui ne sait pas la trouver seule lit ces arêtes et aucune des affirmations d'où elles viennent ; `why` de l'affirmation exclue lit trois énoncés, et de ce qui repose sur elle seulement si le store le tient pour certain ; quand c'est le cas, le certain se contredit et la réponse le dit | `a_claim_ruled_out_ends_the_chain_of_edges` |
| Ce qui fait tomber une affirmation est ce que le graphe entier trouve : la première arête, dans son ordre, parmi les plus proches de ce qui l'exclut, même quand le parcours fait pour une autre affirmation du même appel s'est arrêté avant de les avoir toutes vues | `what_makes_a_claim_fall_is_the_first_of_the_nearest` |
| Une partie lue dans un graphe et transmise à un autre outil dit encore ce qu'elle ne tient pas : lié à elle et la lisant par parties, il n'appelle pas nécessaire un fait que le reste du graphe pourrait donner | `a_part_handed_on_says_what_it_does_not_hold` |
| Un fait sur lequel tout repose arrête la chaîne d'arêtes : sur un store de 40 plates-bandes sous un même soleil et une même pluie, un appel sur une plate-bande lit 10 énoncés et aucune arête de l'un ni de l'autre ; le soleil, d'où partent 81 arêtes et où aucune n'arrive, est dit nécessaire ; la pluie, sur laquelle quarante affirmations reposent, non ; la terre d'un seul lit est lue, et dite non nécessaire parce que ce qui repose sur elle la donne aussi ; un store qui ne sait pas compter ses arêtes ne lit aucun fait cité et n'en dit aucun nécessaire ; `why` du soleil lit tout, sauf deux énoncés sur ce qui pousse dans la plate-bande nue, qui tombe ; cité dans une règle de l'appel, il est lu seul, sans une arête. Chaque réponse est celle du même graphe lu en entier et découpé par l'outil | `a_fact_many_claims_rest_on_ends_the_chain_of_edges`, `a_fact_tied_to_the_one_asked_about_may_be_named_elsewhere` |
| Un appel lit ce que chaque nœud représente une fois, et ses arêtes une fois dans chaque sens : compté sur les 9 000 appels des graphes en grappes ; un lit de jardin, ses trois affirmations lues une fois chacune dans chaque sens et aucune arête du soleil ; un nœud sans affirmation qui porte le nom d'une autre n'est pas relu pour ce nom | `a_graph_hands_over_the_part_its_names_reach`, `a_fact_many_claims_rest_on_ends_the_chain_of_edges`, `a_node_that_stands_for_nothing_is_read_once_though_it_bears_a_name` |
| Un nœud que l'index des noms ne donne pas, rencontré par une arête, est de son affirmation : ce qu'il tient pour certain est lu avec ce qui le cite, que son nom ait été rencontré par l'arête ou donné par l'appel, et la réponse est chaque fois celle du store entier ; le nœud qui ne fait que supposer n'est pas compté parmi les nœuds lus; ce qui avait été trouvé des affirmations avant qu'il vienne est trouvé à nouveau : une clôture qui ne va pas avec ce qu'il tient pour certain, rencontrée avant lui, tombe, et la cabane qui en a besoin n'est pas lue | `a_node_its_name_does_not_find_is_still_of_its_claim` |
| Un store qui ne dit rien du nombre d'arêtes d'un nœud (`in_degree` non écrit) : aucun fait n'est lu là où il est seulement cité | `a_fact_many_claims_rest_on_ends_the_chain_of_edges` |
| L'outil livré par `this::raisonnement` répond, par la boucle réelle du harnais, depuis le store tel qu'il est à chaque appel ; sur un store de 97 nœuds et 152 énoncés il répond comme l'outil qui relit tout, sur huit appels, en lisant de 0 à 6 énoncés, comptés à la main ; un fait daté est tenu pour connu ; une autre nomenclature lit un autre store | `tests/resolve_claims_obrain.rs` |
| Ce que l'outil lit et ce qu'il dit du reste : hôte fixe regardé au premier appel, hôte vivant à la deuxième fois que la même théorie revient, hôte qui a bougé (seule la partie changée est lue), partie en conflit ailleurs signalée, appel qui nomme la partie en conflit, `.whole()`, noms donnés à un hôte qui tend ses parties | `a_bound_call_says_how_much_of_the_host_it_read` |
| Un hôte qui bouge est suivi partie par partie : 480 théories, chaque réponse (texte et structure) est celle d'un outil bâti pour cette théorie et qui la relit en entier ; un coin de ce monde est quatre parties au plus (sa chaîne et son choix tant que rien n'y est certain ; sinon son choix, ce qui est supposé d'une ou deux de ses affirmations, et la règle où ce qui découle de la première rencontre ce qui découle de la dernière), cinq lues au plus pour un mouvement | `the_rest_of_a_host_that_moves_is_followed_part_by_part` |
| Une partie n'est la même que mot pour mot : signe, nom, valeur, valeurs d'un choix, confiance, bornes d'un compte, ordre de ses énoncés, un énoncé de plus ou de moins, et ce qui est certain de ce qu'elle cite — chacun en fait une autre partie ; le rang et le nom d'une règle, et ce dont découle le certain qu'elle cite, non : une partie ne prend au reste que ce qui est certain | `a_part_is_the_same_only_word_for_word` |
| Une partie non tranchée dans les limites reste non tranchée sans être retentée à chaque mouvement ; un hôte qui est un autre à chaque appel n'est ni lu ni comparé jusqu'au bout | `an_unsettled_part_is_carried_as_unsettled`, `a_host_that_is_another_one_each_time_is_left_alone` |
| Ce qu'un scénario voisin montre est vrai : 17 445 scénarios de petites théories, chaque énoncé dit nécessaire l'est par un scénario que tous les autres acceptent, ce qui devait être gardé tenant toujours ; à court de travail, moins est montré, rien de faux | `what_a_neighbouring_scenario_shows_is_so` |
| Une longue chaîne coûte quelques recherches, pas une par règle : raison et contradiction à 30 et 3 000 règles, trois chaînes réunies | `a_long_chain_costs_a_few_searches_not_one_a_rule` |
| Ce sur quoi repose une conséquence, réduit sous son contraire supposé : 2 400 conséquences de théories en couches (dont 240 réduites à part), chaque ensemble rendu ne tient pas avec la conséquence niée et a besoin de chacun de ses énoncés, par une autre recherche | `what_a_consequence_rests_on_needs_each_statement_with_it_denied` |
| Regarder autour d'un scénario garde ce qui est supposé : un énoncé qu'un scénario sans la supposition refuserait seul n'est dit nécessaire ni dans un conflit réduit (petit et grand), ni dans une raison ; le travail est compté dans les limites de l'appel | `looking_around_keeps_what_is_supposed`, `a_ground_is_needed_only_where_the_target_fails` |
| Une règle de l'hôte qui ne nomme rien (`at_least 1` sur une liste vide, écrite par l'API ou en JSON) n'est pas laissée de côté : l'appel reçoit la contradiction de l'hôte entier, mot pour mot | `a_host_rule_that_names_nothing_is_not_left_out_of_a_reading_by_parts` |
| Une partie qui a un scénario mais que les limites ne tranchent pas est dite non tranchée, pas en conflit ; d'autres limites font regarder à nouveau ; une partie en conflit et une non tranchée sont comptées chacune pour ce qu'elle est | `a_part_the_limits_do_not_settle_is_not_said_to_be_torn` |
| Un appel qui ne nomme rien de l'hôte et n'énonce rien reçoit la réponse de l'hôte entier ; un appel qui énonce quelque chose que rien de l'hôte ne touche est répondu là-dessus et averti de la partie en conflit | `a_call_about_nothing_is_a_question_on_the_whole_host` |
| Un conflit réduit à part est un conflit, et aucun de ses énoncés n'est de trop : sur 120 théories de 160 à 220 groupes, chaque conflit rendu n'a pas de modèle et chaque sous-ensemble plus petit en a un, d'après une recherche qui ne partage rien avec le moteur ; le même conflit enfoui parmi douze énoncés pris au hasard est réduit de nouveau (1 421 énoncés écartés) ; 267 raisons (`why`) vérifiées de même contre le contraire de ce qu'elles expliquent, puis enfouies et réduites (3 164 énoncés écartés) | `a_conflict_reduced_apart_is_one_and_needs_each_of_its_statements` |
| À court de travail, la réduction à part dit moins et jamais faux : 50 grandes théories sous douze limites chacune (551 conflits, dont 16 non réduits jusqu'au bout ; 118 raisons, dont 39 ; 49 réponses laissées ouvertes), puis la réduction seule arrêtée à tous les stades sur des conflits enfouis (116 finies, 284 arrêtées en chemin avec 1 485 énoncés restants) ; un conflit rendu en est un, et « le plus petit » n'est dit que quand chaque énoncé est nécessaire | `a_reduction_cut_short_says_less_and_nothing_false` |
| Un essai de retrait que les limites ne tranchent pas laisse son énoncé, sans le dire nécessaire : douze conflits augmentés d'un énoncé inutile essayé en dernier, réduits sous chaque nombre de pas de 1 à 400 (4 362 réductions finies, 438 arrêtées) | `a_trial_left_unsettled_is_not_called_needed` |
| Des conflits sans rapport sont réparés ensemble, par la sortie la moins chère de chacun, et c'est prouvé : 30 puis 300 conflits dans un centième des limites d'un appel, 1 200 sous `DEFAULT` avec trois réparations distinctes et ce qui découle listé jusqu'au bout | `conflicts_apart_are_repaired_together` |
| Une affirmation réfutée emporte les 2 000 qui en dépendent : toutes cèdent, aucune autre réparation n'existe, prouvé dans un centième des limites ; quand un lien sur dix peut céder à la place, ce qui reste tient debout d'après une seconde résolution | `a_refuted_claim_takes_those_that_rest_on_it` |
| Ce que le connu exclut en une propagation ne peut pas tenir avec lui : sur 579 théories, 85 hypothèses ainsi trouvées, chacune réfutée avec le connu par une recherche indépendante (165 le sont en tout) | `what_is_ruled_out_at_once_cannot_hold` |
| Les trois comptages derrière une réparation tiennent l'échelle : 400 paires dont un tiers à coût égal, 20 000 membres uniques et trois conflits qui se recouvrent, comptés en 8,9 millions d'unités de travail (un appel en a 150) ; au-delà de 2 000 conflits emboîtés les recomptages ne disent rien plutôt que de descendre plus bas | `conflicts_apart_are_counted_one_after_the_other` |
| Une explication ne repose sur une supposition que faute d'autre chose : « certain » est dit de ce qui tient sans rien de supposé, quelle que soit la réfutation rencontrée en premier (45 raisons sur 1 500 requêtes reposent sur une supposition, confrontées à toutes les affectations) | `answers_match_every_assignment` |
| Le connu n'est relu pour tout ce qu'il exclut que quand les hypothèses seules contre lui se suivent, et une seule fois : jamais pour deux ; une fois pour une affirmation réfutée et ses 40 ou 400 dépendantes ; une fois, pour rien, devant six hypothèses que la propagation ne montre pas | `the_firm_part_is_read_once_and_only_when_it_pays` |
| Réduire un conflit coûte ce que tient le conflit, pas ce que tient l'hôte : même travail, en pas du solveur, dans un hôte dix fois plus grand | `reducing_a_conflict_does_not_cost_the_host` |
| La première réparation d’un appel lié correspond à l’un des retraits valides de rang optimal, perte de l’hôte puis perte de l’appel, sur 1 686 conflits tirés au hasard, dont 352 où la simple somme des confiances aurait choisi autrement ; le rang attendu est calculé par l'essai seul | `a_bound_repair_takes_from_the_call_before_the_host` |
| Un appel lié cède avant l'hôte : la perte de l'hôte est minimisée d'abord | `guarded_repairs_use_host_loss_before_call_loss`, `a_guarded_known_cannot_displace_a_host_assumption_first` |
| Une requête est bornée par ce qu'elle ajoute, pas par son hôte | `a_request_is_bounded_by_what_it_adds_not_by_its_host` |
| Une requête illisible dit quoi corriger (32 formes) | `a_request_that_cannot_be_read_says_what_to_change` |
| Aucune requête ne fait tomber l'outil : 20 000 requêtes abîmées une ou deux fois (valeur remplacée, champ retiré, renommé ou ajouté, élément répété), lues par l'outil libre et par-dessus un hôte, reçoivent une réponse ou une phrase à corriger | `no_request_makes_the_tool_fall_over` |
| L'audit dit de l'hôte ce que dit sa lecture entière, et de chaque partie ce que dit sa lecture seule : sur 3 000 hôtes (dont 257 lus d'un bloc, une règle n'y nommant rien), il tient exactement quand l'hôte entier tient d'après le moteur qui ne sait rien des parties ; les parties qu'il trouve déchirées sont celles qui, lues seules, ne tiennent pas ; chacune des 2 171 qu'il montre porte la réponse de sa lecture seule, ses énoncés à leur place dans l'hôte, et ce conflit est un conflit de l'hôte dont aucun énoncé n'est de trop, d'après le solveur seul ; les 2 484 autres sont comptées et nommées, 207 par la valeur d'un choix faute d'affirmation | `an_audit_says_what_each_part_read_alone_says` |
| Ce que l'audit nomme est là où un appel le trouve : sur 1 500 hôtes, `why` du littéral donné pour une partie, demandé à `resolve_claims` lié au même hôte, rend le même conflit, la même réparation et la même preuve pour les 466 parties montrées que l'appel lit exactement (363 autres, faites d'affirmations certaines, sont lues avec tout ce qui les nomme, et sont en conflit), et un conflit pour les 1 449 seulement nommées ; un hôte que l'audit dit tenir ne donne de conflit à aucun appel | `what_an_audit_names_is_where_a_call_finds_it` |
| L'audit compte ce qu'il ne montre ni ne nomme : 108 parties déchirées (une par hypothèse que la réfutation d'une chaîne emporte), 3 montrées, 32 nommées, 73 comptées ; 34 parties que les limites ne tranchent pas, seules puis à côté d'une partie déchirée, dites non tranchées et jamais tenues ; un hôte d'un seul bloc, trop dur ou déchiré, ses dix noms comptés et huit donnés | `an_audit_counts_what_it_neither_shows_nor_names` |
| Une chaîne de trois affirmations supposées qu'une observation réfute est trois parties, une par hypothèse que le certain exclut, et chacune s'abandonne seule : en mémoire comme sur un store lu par ses arêtes, l'appel sur la dernière lit 5 énoncés, avec deux parties en conflit ailleurs. Ce dont un fait a besoin sépare les deux coupes : deux hypothèses qui ne vont pas avec lui sont deux parties en mémoire (coût 5 chacune) et une seule par les arêtes (les deux à abandonner : coût 10) ; l'outil d'audit et l'outil lié disent pareil, chacun de sa coupe | `a_refuted_chain_is_one_part_for_each_assumption` |
| Coupé comme l'est un store lu par ses arêtes (`Theory::audit_as_read_by_edges`, `AuditTool::cut_as_read_by_edges`, `ResolveTool::cut_as_read_by_edges`), l'audit passe les deux mêmes oracles : 2 163 parties montrées et 2 435 nommées sur 3 000 hôtes (199 par la valeur d'un choix) ; sur 1 500, 829 montrées et redemandées par un appel qui trouve la même chose (331 à travers une affirmation certaine), 1 428 seulement nommées, et aucun conflit sur les 508 hôtes qui tiennent | `an_audit_cut_as_a_graph_says_what_each_part_read_alone_says`, `what_an_audit_cut_as_a_graph_names_is_where_a_call_finds_it` |
| L'appel d'un audit se lit de la même façon avec et sans le harnais : rien ou un compte de 0 à 50, tout le reste refusé avec la phrase à corriger, avant que l'hôte soit lu ; un hôte qui ne se lit pas fait échouer l'appel en le disant | `an_audit_is_asked_for_with_a_count_or_nothing`, `the_audit_tool_refuses_what_it_cannot_read`, `the_audit_tool_shows_where_a_host_does_not_hold` |
| Par la boucle réelle : `audit_claims` et un `resolve_claims` lié au même monde dans un même `Toolboxes` ; le modèle lit l'audit, puis demande `why` de ce qu'il a nommé et reçoit le conflit ; sous son autre nom, dans de petites limites, l'outil dit qu'il ne sait pas | `the_audit_is_a_tool_of_its_own_beside_resolve_claims`, `the_audit_states_its_schema_and_keeps_to_the_name_it_was_given` |
| Sur un vrai store obrain : deux observations certaines qui s'excluent, qu'aucun appel sur l'affirmation qui repose sur l'une ne voit, sont montrées par `outil_diagnostic` à côté des trois affirmations de la chaîne qu'une observation réfute, chacune avec ce qui l'exclut ; l'outil relit le store à chaque appel | `an_audit_shows_what_no_call_was_about` (`tests/resolve_claims_obrain.rs`) |
| Par la boucle réelle (`Harness::send`, modèle scripté) : l'outil est offert, déclaré en lecture, appelé, et le tour suivant lit la réponse | `the_model_calls_the_tool_and_reads_a_checked_answer` |
| Deux outils liés et `solve_constraints` dans un même `Toolboxes` | `two_bound_tools_and_the_solver_share_one_harness` |
| L'outil lié en direct relit son hôte à chaque appel et ne le modifie pas | `a_live_tool_reads_the_world_as_it_is_at_each_call` |
| Les arguments passent le validateur du harnais (`validate_args`) | `the_arguments_fit_the_schema_the_tool_states` |

Pour la lecture d'un graphe en une fois par nœud, 21 défauts introduits un à un
(un nœud relu, une arête oubliée, gardée deux fois ou dans le mauvais sens, un
nœud que l'index ne donne pas laissé de côté, un nœud cité compté ou énoncé à
tort, ce qu'un fait cité touche hors de la partie) font tous échouer la suite.
Deux passaient d'abord : ce qu'un appel atteint rendait aussi le nœud qui ne
fait que supposer une affirmation citée, et ce nœud était compté parmi les
nœuds lus ; chacun a reçu son essai.

Pour l'audit, 59 défauts introduits un à un (ce qui est compté, montré et
nommé ; un hôte lu d'un bloc ; la place des énoncés dans l'hôte ; ce que les
limites ne tranchent pas ; le littéral donné pour une partie ; la lecture de
l'appel ; l'outil, son nom et ses limites) font tous échouer la suite. Deux
passaient d'abord. L'un ne changeait rien — demander zéro réparation, c'est en
demander une — et a été remplacé par un défaut qui change la réponse. L'autre a
montré que l'essai des limites ne distinguait pas celles de l'hôte des limites
ordinaires : neuf pigeons restent ouverts sous les deux. Il porte maintenant
sur huit, que les limites ordinaires tranchent et que les petites laissent
ouverts.

Pour « ce que l'hôte tient pour certain ne lie rien », 58 défauts introduits un
à un (la coupe, ce qui est prêté et à qui, ce qu'une partie ne dit pas, les
recherches sur un seul moteur, la lecture du graphe, ce qu'un appel cite ou
demande) font tous échouer la suite. Il a fallu trois passes : neuf passaient
d'abord. Six ont reçu leur essai (trois dans la lecture de toutes les parties
sur un moteur, où rien n'essayait un fait à la fois tenu et supposé faux, exclu
par une règle énoncée avant lui, ou redonné par une supposition ; une lecture
de parties changées ensemble ; deux décomptes de faits nommés ailleurs, que les
essais ne comparaient pas). Trois touchaient une condition qui ne pouvait rien
changer : elle a été retirée.

Pour « ce que des règles fermes tirent du certain ne lie rien » et la lecture
d'un store qui suit ce qui tombe, 142 défauts introduits un à un sur le code
final (ce qu'une règle demande et dans quel sens, la suite des pas, ce dont
découle une affirmation et ce qui est gardé avec elle, ce qui ne dit que du
certain, la coupe, ce qui pourrait donner une affirmation, ce qu'un `why`
atteint, le jugement des parties sans solveur ; et, dans la lecture d'un
graphe, ce qui exclut une affirmation, la remontée de ce dont elle dépend,
l'arête qui la fait tomber, ce qui est lu autour d'elle, ce que le store se voit
demander, les nœuds venus tard). 140 font échouer la suite. Au premier passage,
sept passaient et trois ne s'appliquaient plus au code, réécrits depuis. Cinq
des sept ont reçu leur essai : une partie lue dans un graphe et transmise à un
autre outil, l'arête qui fait tomber une affirmation quand le parcours fait pour
une autre s'est arrêté avant de la voir, ce qui avait été trouvé avant qu'un
nœud vienne tard, ce qu'un fait seulement lié exclut, une question redemandée au
store. Un touchait une condition sans effet, retirée. Le dernier ne peut rien
changer : une valeur d'un choix que la propagation fixe en exclut les autres,
si bien que prendre la première valeur ouverte ou la valeur fixée revient au
même.

Les essais eux-mêmes ont été éprouvés : 28 défauts introduits un à un dans le
module (le signe d'une règle, un compteur, la réduction d'un conflit, l'ordre des
réparations, le niveau d'une conséquence, « nécessaire », la garde d'un appel
lié…). 26 font échouer la suite. Les deux qui passent ne changent aucune
réponse : l'un retire une vérification qui ne sert que si la recherche se
trompe, l'autre ralentit sans fausser. Parmi les 26, deux avaient d'abord passé — les
règles d'un appel lié prises pour fermes, la relecture d'un compte oubliant son
maximum : chacun a reçu son essai, et échoue maintenant.

## Limites et comportement

- **Prouvé veut dire prouvé de ce qui a été énoncé.** Une règle fausse donne une
  conclusion prouvée et fausse. L'outil lié sépare ce que l'hôte énonce de ce
  que le modèle affirme ; il ne juge pas si l'hôte a raison.
- **Une réfutation porte sur les clauses écrites pour les énoncés.** Un scénario
  est relu contre l'énoncé lui-même ; un « ne tient pas » est prouvé des clauses.
  Que ces clauses disent bien l'énoncé n'est pas vérifié par un vérificateur :
  c'est établi par la confrontation exhaustive des essais, et par rien d'autre.
- La base de confiance : la relecture d'un énoncé tel qu'écrit, la propagation
  unitaire du côté de la vérification, le rejeu RUP existant (`rup_refutes`) ou
  le vérificateur du Harnais, et les deux recomptages des réparations.
- Le travail est compté, pas chronométré : même théorie, mêmes limites, même
  réponse sur toute machine. `Limits::DEFAULT` pour un appel qu'un agent attend,
  `Limits::QUICK` (cent fois moins) pour un appel fréquent. Quand la limite est
  atteinte, la réponse dit ce qui reste ouvert.
- `AFTER THE REPAIR` ne vaut que pour la **première** réparation listée. Quand
  plusieurs coûtent autant, c'est l'une d'elles.
- Vrai ou faux seulement : pas de degré de croyance, pas de probabilité. Le
  `trust` ordonne ce qu'on abandonne, il ne pondère pas une conclusion.
- `what_if` suppose en plus du connu. Supposer le contraire d'un fait connu est
  une contradiction, pas un contrefactuel.
- **Ce qui lie encore.** Ne lie rien : ce que l'hôte *énonce* certain, dans un
  seul sens, et ce que des règles fermes en tirent par propagation, si loin que
  ce soit. Lient comme avant : ce qui ne se déduit que par cas (ni A ni non-A
  n'est connu, mais B suit des deux), ce que donne une règle de comptage ou un
  choix (une valeur connue d'un choix ne fixe pas les autres pour la coupe), une
  règle ferme d'un seul littéral qui ne nomme rien de certain (c'est `known` qui
  énonce), et une affirmation seulement supposée que beaucoup d'autres citent.
  Un appel qui en touche une lit tout ce qu'elle relie. Le dernier cas demande de
  résumer chaque partie par ce qu'elle coûte selon la valeur de l'affirmation
  partagée ; ce n'est pas fait.
- **Sur un store lu par ses arêtes** (`over_graph`, `this::raisonnement`), ce
  dont un fait a besoin lie encore (« ce fait suppose cette affirmation », et
  mille autres reposent sur elle) : le savoir demanderait de lire les mille. Le
  diagnostic du store est coupé de la même façon, pour que ce qu'il nomme soit
  ce qu'un appel lit, et un hôte qui répond des deux façons sur la même théorie
  demande cette coupe à l'outil lié (`ResolveTool::cut_as_read_by_edges`) et à
  l'audit (`AuditTool::cut_as_read_by_edges`, `Theory::audit_as_read_by_edges`).
- **`why` d'une affirmation réfutée regarde, sur un store, chaque affirmation qui
  repose sur elle** : pas ses arêtes ni ce qui la suit, seulement si le store la
  tient pour certaine — le certain se contredirait, et la réponse le dit. C'est
  la seule question sur elle qui coûte encore ce qui repose dessus : 0,18 s pour
  100 000.
- **Lue sur une partie, une réponse ne dit pas « nécessaire » d'une affirmation
  certaine que quelque chose d'autre dans l'hôte pourrait donner**, et ne voit pas
  deux faits certains qui s'excluent si elle ne fait que citer l'un : `why` lit
  tout ce qui pourrait la donner, et l'audit lit tout. Sur un store, un fait cité
  auquel plus de seize arêtes arrivent, ou dont le store ne sait pas compter les
  arêtes, est toujours dans ce cas ; celles qui en partent ne comptent pas.
- **Sous une portée de tenant, les compteurs d'obrain ne comptent pas ce que ce
  lecteur voit** (ils sont tenus à l'écriture, tous tenants confondus) :
  l'adaptateur ne s'y fie pas, « nécessaire » n'est alors dit d'aucun fait
  seulement cité, et ce qui réfute un nœud est cherché en parcourant ses arêtes.

- **L'audit lit tout l'hôte à chaque appel**, sans rien garder d'un appel à
  l'autre : sur un store, il le parcourt en entier. Il montre la réparation la
  moins chère de chaque partie, pas les autres, ni ce qui en découle : `why`
  sur la partie les donne.
- Le texte liste au plus 40 énoncés par ensemble ; le résultat structuré les a tous.

### Mesures

Release, machine partagée à deux cœurs, `resolve_scale` (essai ignoré), meilleure de
trois exécutions ; d'une exécution à l'autre les temps varient d'environ 30 % :

Ces mesures ont été prises sur `main` après #610. Avec le moteur précédent,
les deux diagnostics prenaient 6,4 ms et 0,70 s. Pour les 9 pigeons sous
`DEFAULT`, le temps de 0,69 s correspondait à une contradiction trouvée.
La relecture sur `03574ee9` donne `conflict.proved=false`, avec et sans
`harness`. Sur `7ff9812b`, ce cas reste ouvert.

Le banc affiche le vérificateur de la réfutation dans `refutation`.
La valeur `unverified` indique une contradiction sans certificat vérifié,
et `n/a` une réponse sans objet `conflict`.

| Cas | Temps |
|---|---|
| Chaîne de 1 000 implications, 1 001 conséquences | 2,5 ms |
| Graphe de 1 000 affirmations (prémisses, règles abandonnables, dix dénis), trois réparations | 8,2 ms |
| Graphe de 3 000 affirmations, même forme | 25 ms |
| Graphe d'hôte de 100 000 affirmations, 100 000 conséquences | 59 ms pour le construire, 0,80 s pour répondre |
| Diagnostic d'une chaîne de 100 étapes, cinq réparations | 2,5 ms |
| Conflit minimal de 2 002 énoncés (chaîne de 1 000 étapes) | 0,19 s |
| Question difficile (8 pigeons, 7 trous) | prouvée impossible en 0,30 s sous `DEFAULT` |
| Question plus difficile (9 pigeons, 8 trous) | laissée ouverte après 0,53 s sous `DEFAULT` (la limite de pas ; 1,6 s sans elle), après 6,0 ms sous `QUICK` |

Un appel lié (un `known` contraire à l'hôte et une supposition, deux
réparations demandées), médiane de sept appels après le premier, texte et
résultat structuré compris :

| Hôte | Lu en entier, avant | Lu en entier (`.whole()`) | Lu sur ses parties | Premier appel |
|---|---:|---:|---:|---:|
| 10 000 affirmations, parties de 10 | 43 ms | 17 ms | 0,04 ms | 2,3 ms |
| le même, une partie sur 50 en conflit | 33 ms | 5,4 ms | 0,04 ms | 2,2 ms |
| 100 000 affirmations, parties de 10 | 0,93 s | 0,26 s | 0,04 ms | 29 ms |
| le même, une partie sur 50 en conflit | 0,24 s | 71 ms | 0,04 ms | 31 ms |
| 100 000 affirmations, parties de 1 000 | 0,46 s | 0,24 s | 0,04 ms | 47 ms |

La colonne « lu sur ses parties » a été reprise depuis que ce que l'hôte tient
pour certain ne lie plus rien : ces hôtes tiennent une affirmation sur 97 pour
certaine, et la partie qu'un appel lit s'arrête là (0,05 → 0,04 ms ; 1,6 →
0,18 ms pour les parties de 1 000, coupées en morceaux d'une centaine). Les
autres colonnes n'ont pas bougé de plus que le bruit, mesurées dos à dos
(premier appel à 100 000 affirmations : 90 → 91 ms).

Elle l'a été une seconde fois depuis que ce que des règles fermes en tirent ne
lie plus rien non plus : en parties de 1 000, 0,20 → 0,035 ms par appel ; en
parties de 10, rien de plus que le bruit (0,037 → 0,035 ms, 0,040 → 0,035 ms).

**Le premier appel** paie le découpage et l'état du reste. Mesuré dos à dos,
médianes de cinq exécutions alternées : 7,1 → 2,3 ms et 7,5 → 2,2 ms à 10 000
affirmations ; 94 → 29 ms, 103 → 31 ms et 94 → 47 ms à 100 000, dans l'ordre du
tableau. Le découpage ne coûte pas moins qu'avant (il en fait plus : 5,7 à 7 ms,
et 31 ms sur l'hôte en parties de 1 000, où 90 000 affirmations sur 100 000 sont
fixées). C'est l'état du reste : charger tout l'hôte dans un solveur puis lui
demander un scénario coûtait 68 ms sur 100, pour des parties qu'une propagation
tranche presque toutes. Après cette propagation, le scénario est fini de deux
façons simples (toute affirmation qu'elle ne fixe pas absente, puis présente),
et chaque énoncé est relu tel qu'écrit : une partie dont tous les énoncés
acceptent l'un des deux tient, et le solveur ne reçoit que les autres. De 100 à
21 ms sur l'hôte en parties de 10.

**Une affirmation exclue et tout ce qui reposait sur elle** (`refuted_scale`,
essai ignoré) : `n` affirmations supposées, en chaînes, la première de chaque
chaîne reposant sur une affirmation que ce qui est vu exclut ; l'appel demande
`why` de la dernière d'une chaîne. « Coupé à ce qui est énoncé » est le
comportement d'avant, que l'essai rejoue : tout cela est une seule partie.

| Hôte | par appel, coupé à ce qui est énoncé | par appel, maintenant | énoncés lus | premier appel |
|---|---:|---:|---:|---:|
| 1 000 affirmations, une par chaîne | 3,4 ms | 0,029 ms | 4 sur 2 003 | 4,3 → 0,6 ms |
| 10 000, une par chaîne | 60 ms | 0,030 ms | 4 sur 20 003 | 68 → 5,7 ms |
| 100 000, une par chaîne | 3,1 s | 0,034 ms | 4 sur 200 003 | 3,2 s → 64 ms |
| 10 000 en chaînes de 10 | 62 ms | 0,10 ms | 13 sur 20 003 | 62 → 5,4 ms |
| 100 000 en chaînes de 10 | 3,1 s | 0,10 ms | 13 sur 200 003 | 3,1 s → 75 ms |

`why` de l'affirmation exclue elle-même lit 3 énoncés, en 0,023 ms quelle que
soit la taille de l'hôte ; coupé à ce qui est énoncé, elle est de la partie que
chaque appel lit en entier.

« Avant » est l'outil d'avant ce travail, qui lisait toujours tout. La mesure
se relance : `cargo test --release -p this-inert-generator --features harness
bound_scale -- --ignored --nocapture`. Le premier appel paie le découpage et
l'état du reste ; sur un hôte en conflit il interroge chaque partie, une fois.
Un hôte vivant reconstruit à chaque appel coûte ce que coûte sa reconstruction
(5 ms à 10 000 affirmations, 62 ms à 100 000), plus 0,4 à 8 ms. Un hôte d'un
seul tenant n'y gagne rien.

La lecture entière a elle-même gagné deux fois. D'abord le texte (ci-dessous).
Ensuite la réduction d'un conflit à ce qui lui est nécessaire : chaque essai
de retrait interrogeait le solveur de tout l'hôte. Elle se fait maintenant sur
un solveur qui ne tient que les énoncés du conflit. Compté en pas du solveur,
donc identique d'une machine à l'autre, le même conflit enfoui parmi quarante
énoncés coûtait 111 317 pas dans un hôte de 2 000 affirmations et 1 107 788
dans un hôte de 20 000 ; il coûte 3 186 et 3 199
(`reducing_a_conflict_does_not_cost_the_host`). Mesuré dos à dos sur la même
machine, avec puis sans : 37 → 20 ms et 32 → 5,8 ms à 10 000 affirmations,
390 → 281 ms et 208 → 71 ms à 100 000 ; premier appel sur un hôte en conflit,
45 → 19 ms et 338 → 201 ms. La lecture par parties ne change pas : une partie
est assez petite pour que l'ancien chemin soit gardé. Sur 1 500 théories de
160 à 220 groupes, toutes en conflit (3 294 énoncés de conflit, 6 320 raisons,
788 réparations), les deux chemins écrivent le même texte ; dans le résultat
structuré seul le compteur de travail `conflicts` diffère, 40 fois.

Écrire la réponse coûtait plus que la trouver sur un grand hôte lu en entier :
chaque conséquence était cherchée dans la liste des énoncés, un par un. Sur
100 000 affirmations (70 824 conséquences), le texte prenait 461 ms pour 12 307
caractères, contre 274 ms de résolution ; il prend 6,5 ms. À 30 000
affirmations, 42,6 ms devenus 2,0 ms ; à 10 000, 4,9 ms devenus 0,5 ms. Seule
la recherche d'appartenance a changé (une liste devenue un ensemble) ; les
textes mesurés ont la même longueur avant et après, et les essais qui
comparent des textes passent.

La première version cherchait chaque conséquence une à une : 243 ms pour la
chaîne de 1 000, et la limite atteinte à 4 000 (10 ms maintenant). Les conséquences par propagation
sont maintenant lues d'un coup, et les autres cherchées en écartant d'abord tout
ce qui reste en doute.

**Réparer quand il y a beaucoup à réparer.** Deux formes qu'un graphe
d'affirmations prend dès qu'il grossit, mesurées par `repair_scale` (`cargo test
--release -p this-inert-generator --features harness repair_scale -- --ignored
--nocapture`), sous `DEFAULT`, une réparation demandée :

| Théorie | Avant | Maintenant |
|---|---:|---:|
| 20 conflits sans rapport entre eux | 0,81 s, réparation non prouvée la moins chère | 0,3 ms, prouvée |
| 30 conflits | 0,87 s, **aucune réparation** | 0,3 ms, prouvée |
| 300 conflits | 0,87 s, aucune réparation | 6,6 ms, prouvée |
| 3 000 conflits | 0,88 s, aucune réparation | 0,53 s, prouvée |
| Une affirmation réfutée et 300 qui en dépendent | 0,13 s | 0,5 ms |
| la même, 1 000 qui en dépendent | 1,1 s, aucune réparation | 1,7 ms, prouvée |
| la même, 10 000 qui en dépendent | 1,5 s, aucune réparation | 47 ms, prouvée |
| 10 000, un lien sur dix pouvant céder à la place de l'affirmation | 3,0 s, aucune réparation | 0,25 s, prouvée |

Quatre causes, une par ligne du moteur :

- **La chasse à l'ensemble le moins cher** n'était bornée que par le coût
  lui-même : trente conflits sans rapport laissaient un milliard d'ensembles à
  essayer, et le travail d'un appel s'y épuisait. Les conflits qui partagent
  une hypothèse sont maintenant chassés par groupes, chaque groupe seul ; sans
  réparation à écarter, l'union des moins chers de chaque groupe est la réponse
  — l'ensemble même que l'ancienne chasse aurait rencontré en premier, vérifié
  ensemble pour ensemble (`the_counts_behind_a_repair_agree_with_every_subset`).
- **Le recomptage qui prouve « la moins chère »** ne partage toujours rien avec
  la chasse et avait le même défaut : il additionne maintenant le moins cher de
  chaque groupe, compté par énumération.
- **Ce que le connu exclut d'emblée** est trouvé en une propagation : une
  affirmation réfutée emporte les mille qui en dépendent, au lieu d'un tour de
  recherche chacune (un appel en a 512).
- **Les conflits sans rapport sont trouvés dans le même tour** : sans les
  hypothèses du conflit trouvé, le reste est cherché à nouveau.

Lister ce qui découle y gagnait aussi : deux affirmations qui s'excluent se
bloquaient l'une l'autre, une recherche par paire ; ce qu'un scénario vient
d'innocenter retourne à sa valeur de départ (300 conflits, conséquences
comprises : 7,4 ms).

Sur un store (`store_scale`, même commande que plus haut avec `-p this-rs
--features obrain-raisonnement --test resolve_claims_obrain store_scale`) :
l'outil livré répond en 0,08 ms sur une chaîne qui tient comme sur une chaîne
réfutée, que le store ait 10 000 ou 100 000 affirmations ; une chaîne réfutée de
1 000 affirmations, avec son `why`, prenait 1,2 s sans réparation, 92 ms avec,
7,4 ms depuis que les appuis ne sont plus vérifiés nécessaires un par un (voir
« D'un scénario à ses voisins »), et prend 3,9 ms depuis qu'une affirmation qui
tombe n'est lue qu'avec ce qui l'exclut.

**Une affirmation réfutée et tout ce qui repose sur elle**, sur un store
(`refuted_store_scale`, même commande) : `n` affirmations dont chacune dépend de
l'affirmation réfutée. « Avant » est la coupe à ce qui est énoncé, mesurée dos à
dos.

| Affirmations | pourquoi l'une est exclue, avant | maintenant | pourquoi la réfutée l'est, avant | maintenant |
|---|---:|---:|---:|---:|
| 1 000 | 5,6 ms (2 003 énoncés) | 0,053 ms (4) | 5,4 ms (2 003) | 1,1 ms (3) |
| 10 000 | 97 ms (20 003) | 0,15 ms (4) | 94 ms (20 003) | 13 ms (3) |
| 100 000 | 4,1 s (200 003) | 1,4 ms (4) | 3,9 s (200 003) | 0,18 s (3) |

Ce qui croît encore avec `n` dans la première question, c'est de retrouver
l'arête `REFUTE` parmi celles qui arrivent au nœud : le store les tient en une
seule chaîne, 14 ns l'une. Dans la seconde, c'est de demander à chaque
affirmation qui repose sur la réfutée si elle est tenue pour certaine.


Un store dont les affirmations reposent sur quelques faits (`hub_scale`, même
commande) : des chaînes de dix affirmations, la première soutenue par un fait
daté, une chaîne sur cinquante réfutée par une observation. Avant, un fait
liait toutes les chaînes qu'il soutient ; il arrête maintenant la chaîne
d'arêtes. Par appel, énoncés lus entre parenthèses :

| Store | appel | avant | maintenant |
|---|---|---:|---:|
| 10 000 affirmations, 10 faits | sur une chaîne qui tient | 5,4 ms (2 001) | 0,10 ms (21) |
| | sur une chaîne réfutée | 7,5 ms (2 041) | 0,21 ms (23) |
| | qui cite un fait dans une règle à lui | 5,4 ms (2 001) | 0,07 ms (21) |
| 100 000 affirmations, 10 faits | sur une chaîne qui tient | 76 ms (20 001) | 0,11 ms (21) |
| | sur une chaîne réfutée | 106 ms (20 401) | 0,21 ms (23) |
| | qui cite un fait dans une règle à lui | 71 ms (20 001) | 0,09 ms (21) |
| 100 000 affirmations, 1 000 faits | sur une chaîne qui tient | 0,59 ms (201) | 0,10 ms (21) |
| | sur une chaîne réfutée | 0,92 ms (221) | 0,20 ms (23) |

Depuis, une chaîne réfutée n'est plus lue en entier : 0,19 → 0,083 ms et 8
énoncés au lieu de 23, sur ces quatre stores ; les deux autres colonnes n'ont pas
bougé (0,081–0,090 → 0,083–0,086 ms, 0,064–0,073 → 0,060–0,061 ms ; médianes de
cinq exécutions alternées). Demander `why` d'un fait, qui lit tout ce qu'il
soutient, coûte moins aussi, une chaîne réfutée n'y étant plus lue que pour ce
qui nomme le fait : 1,4 → 0,67 s sur le store à un seul fait (200 401 → 196 801
énoncés), 62 → 53 ms à dix faits, 4,4 → 4,2 ms à 10 000 affirmations.


Sur le store sans fait partagé de `store_scale`, rien ne bouge de plus que le
bruit : 0,086 → 0,089 ms et 0,086 → 0,075 ms sur une chaîne qui tient, 5,34 →
5,23 ms sur la chaîne de 1 000 (médianes de trois exécutions alternées).

**Ce tableau cachait un coût, corrigé depuis.** Dans l'adaptateur obrain, le
compte des arêtes d'un fait cité était un parcours : `out_degree` relit la
chaîne d'arêtes du nœud. Chaque appel payait donc les arêtes de chaque fait
qu'il cite, 35 ns l'une — invisible à 100 arêtes, la moitié de la lecture à
1 000, presque tout à 10 000. L'adaptateur lit maintenant le compte que le
store tient à l'écriture, et le parcours lit chaque nœud et chaque arête une
seule fois (il lisait deux fois ce que chaque nœud représente et ses arêtes
sortantes). Lecture du store seule (médiane de 51 lectures), puis appel entier
sur une chaîne qui tient (médianes de trois exécutions alternées) :

| Store | arêtes par fait | lecture avant | maintenant | appel avant | maintenant |
|---|---:|---:|---:|---:|---:|
| 100 000 affirmations, 1 000 faits | 10 | 0,026 ms | 0,020 ms | 0,090 ms | 0,087 ms |
| 10 000 affirmations, 10 faits | 100 | 0,026 ms | 0,019 ms | 0,097 ms | 0,091 ms |
| 100 000 affirmations, 10 faits | 1 000 | 0,038 ms | 0,019 ms | 0,110 ms | 0,088 ms |
| 100 000 affirmations, 1 fait | 10 000 | 0,375 ms | 0,019 ms | 0,53 ms | 0,088 ms |

Sur la chaîne réfutée du store à un seul fait : 0,68 → 0,19 ms ; sur l'appel
qui cite le fait dans une règle à lui : 0,47 → 0,063 ms. Sans fait partagé
(`store_scale`), lire le store pour une chaîne de dix passe de 0,0216 à
0,0178 ms et pour une chaîne de mille de 2,75 à 2,54 ms ; l'appel entier sur
la chaîne de mille, de 5,16 à 4,94 ms. Sur un appel de 0,08 ms, l'écart sur
l'appel entier est de l'ordre du bruit ; c'est la lecture, mesurée seule, qui
le montre. Ce qui reste dans la lecture d'une chaîne de mille : chercher les
autres nœuds du même nom (une question à l'index par nœud, 0,5 ms), lire ce
que chaque nœud représente (0,4 ms) et ses arêtes (0,4 ms), écrire la théorie
(0,5 ms).

Les hôtes « une partie sur 50 en conflit » du tableau précédent le sont par ce
qui est connu : la lecture entière y rend une contradiction, sans réparation à
chercher.

**L'audit** (`audit_scale`, essai ignoré ; médianes de cinq exécutions), à
côté d'une lecture entière du même hôte, qui s'arrête à la première
contradiction :

| Hôte | lecture entière | audit |
|---|---:|---:|
| 10 000 affirmations en chaînes de 10, tient debout | 8,4 ms | 2,0 ms (1 072 parties) |
| le même, une chaîne sur 50 déchirée | 4,1 ms, une contradiction | 2,2 ms : 45 parties sur 1 098, 5 montrées |
| 100 000 affirmations en chaînes de 10, tient debout | 140 ms | 25 ms (10 707 parties) |
| le même, une chaîne sur 50 déchirée | 53 ms, une contradiction | 27 ms : 441 parties sur 10 960, 5 montrées |
| 100 000 affirmations en chaînes de 1 000, tient debout | 111 ms | 43 ms (13 705 parties) |

Les comptes de parties sont ceux d'après « ce que des règles fermes donnent ne
lie rien » : dans une chaîne que son dernier maillon, connu faux, réfute,
chaque maillon est fixé faux, et chaque hypothèse sur un maillon est une partie
à elle que le certain exclut — deux par chaîne ici, d'où 45 et 441 là où la
coupe d'avant comptait 23 et 229 chaînes. Mesuré dos à dos avec elle, médianes
de cinq exécutions alternées : 6,8 → 2,0 ms, 7,5 → 2,2 ms, 95 → 25 ms, 101 →
27 ms et 87 → 43 ms, dans l'ordre du tableau. L'audit de tout un hôte coûte
moins que d'y trouver une première contradiction en le lisant d'un bloc.

Sur un store (`store_scale`), parcours du store compris, mesuré dos à dos avec la
coupe d'avant : 32 → 17 ms pour 10 000 affirmations (200 parties sur 1 180 ne
tiennent pas), 415 → 227 ms pour 100 000 en chaînes de 10 (2 000 sur 11 800), 391
→ 227 ms en chaînes de 1 000 (2 000 sur 2 098). Lire le store en une théorie prend
13, 136 et 131 ms de ces temps. Une chaîne réfutée comptait pour une partie ;
chacune de ses affirmations supposées en est maintenant une, que le certain
exclut, et la chaîne de 1 000 s'y lit une affirmation à la fois au lieu d'un
bloc à réparer.

**Ce que coûte à un appel ordinaire de savoir que rien n'est exclu.** Mesuré sur
4 000 appels à chaque fois : 58 → 60 µs sur une chaîne de dix qui tient, dont 17,7
→ 19,1 µs à lire le store. C'est le prix de demander, pour chaque affirmation lue,
si quelque chose l'exclut. Il était de 5 µs dans une première version, qui
relisait et recoupait la partie : les arêtes à lire sont maintenant choisies au
passage, l'adaptateur ne fait plus une chaîne de caractères par arête, et le
solveur réserve d'un coup la place de ses variables. La chaîne réfutée du même
store passe de 140 à 70 µs.


**Ce que ça coûte aux appels ordinaires.** Mesuré contre le code d'avant sur les
mêmes théories tirées au hasard, en instructions (comptées, donc sans bruit) et
en temps :

| Théories | Instructions d'une résolution | Temps |
|---|---:|---:|
| 30 000 de six affirmations au plus | +1,1 % | 20,6 → 21,1 µs |
| 6 000 de 2 à 14 groupes | −5,7 % | 97 → 93 µs |
| 1 500 de 20 à 59 groupes | −20 % | 0,95 → 0,78 ms |
| 300 de 160 à 219 groupes | −64 % | 9,0 → 3,4 ms |
| Appel lié lu sur un hôte entier de 10 000 affirmations | +0,4 % | 19,7 → 19,5 ms |

Le 1,1 % des petites théories est la recherche de plus qui dit « certain »
plutôt que « given what is supposed ». Le reste de leur écart de temps tient
au placement du code : compilées toutes deux avec le même alignement des
fonctions et des blocs, les deux versions sont à 0,5 % l'une de l'autre.

La première version de ce travail coûtait davantage : 2,5 % d'instructions aux
petites théories, 9,6 % à l'appel sur l'hôte entier. La chasse par groupes
installait ses tables pour un seul conflit ; et dès qu'une hypothèse se
trouvait seule contre le connu — ce que fait toute affirmation d'un appel que
son hôte contredit — tout le connu de l'hôte était relu pour elle. Jusqu'à
quatre conflits la chasse reste la simple, qui donne le même ensemble ; le
connu n'est relu qu'à la troisième hypothèse trouvée seule, parmi trente-deux
au moins ; les conflits sans rapport ne sont cherchés dans le même tour qu'à
partir du troisième.

#### Ce qu'une recherche laisse à la suivante

Un appel pose plusieurs fois la même question à une hypothèse près : réduire
un conflit, chercher une réparation, lister ce qui découle. Le solveur
re-décidait et re-propageait chaque fois toutes les hypothèses. Il garde
maintenant sur sa piste les niveaux des hypothèses que deux recherches de
suite ont en commun, dans l'ordre : cent mille hypothèses puis les mêmes plus
une, la seconde recherche fait 0 propagation au lieu de 100 000
(`a_trail_kept_between_solves_changes_no_witness`). Rien n'est gardé d'une
recherche coupée ou en erreur. Le solveur ne le fait que si on le lui demande
(`Solver::keep_assumptions`) : par défaut une recherche laisse la piste aux
faits, comme avant, et c'est de là que partent les opérations entre deux
recherches. Celles qui ajoutent ou changent une contrainte (`add_clause`,
`add_linear`, `tighten`, `add_xor`, `detect_xors`) lâchent ce qui était gardé ;
le moteur de `resolve` est le seul à le demander. Une opération écrite plus
tard qui l'oublierait est arrêtée là où sa contrainte entre, en build de debug
(`a_constraint_over_kept_assumptions_is_refused`) : une contrainte n'entre que
sur une piste aux faits ou depuis la recherche en cours.

Avec cela : les ensembles de la liste de ce qui découle sont des tableaux
indexés par littéral ; la propagation indépendante range ses occurrences en un
bloc ; et les parties d'un hôte qui ne tiennent pas sont trouvées sur **un**
moteur (une propagation sur tout l'hôte nomme celles qu'elle vide, une
recherche par partie restante) au lieu d'un moteur par partie.

| mesure | avant | après |
|---|---:|---:|
| appel lu sur un hôte entier, 10 000 affirmations (instructions) | 321,9 M | 265,9 M (−17 %) |
| idem, 100 000 affirmations | 3 357 M | 2 728 M (−19 %) |
| premier appel par parties sur un hôte dont des parties ne tiennent pas, 10 000 | 318,8 M | 183,8 M (−42 %) |
| théories ≤ 6 affirmations (temps par théorie) | 21,2 µs | 19,5 µs |
| 2 à 14 groupes | 108 µs | 89,5 µs |
| 20 à 59 groupes | 779 µs | 611 µs |
| 160 à 219 groupes | 3,40 ms | 2,56 ms |

**Sorties** : sur les 37 800 mêmes théories, le statut, le conflit, les
réparations, leurs coûts, leur ordre, les preuves et les conséquences sont
identiques. Le compteur `conflicts` change dans 136 (plus bas dans 42, plus
haut dans 94) et un `why` donne une autre dérivation valide.

Essayé et retiré : passer au solveur le connu avant les hypothèses, pour que
les recherches d'une réparation partagent un plus long début. 8 points de mieux
sur l'appel à l'hôte entier, 2 à 4 % sur les grandes théories — mais le premier
conflit rencontré n'est plus le même dans 1 772 théories, et il est plus long
dans 624 (plus court dans 130). Le conflit annoncé reste donc celui d'avant.

Limite : des parties qui ne tiennent pas et que seule une recherche réfute
coûtent chacune une relecture des hypothèses de l'hôte ; le cas mesuré est
celui où la propagation les montre.

#### D'un scénario à ses voisins

Réduire un conflit ou dire sur quoi repose une conséquence, c'est essayer les
énoncés un par un : celui sans lequel les autres tiennent est nécessaire, et
c'est un scénario qui le montre — tous les autres l'acceptent, lui seul le
refuse. Une recherche par énoncé : le long d'une chaîne de 1 000 règles toutes
nécessaires, 1 000 recherches, et à 10 000 l'appel épuisait ses limites.

Un tel scénario en montre d'autres. Qu'on retourne une affirmation de l'énoncé
refusé, ou qu'on donne une autre valeur à l'un de ses choix : il accepte le
scénario, et si un seul autre énoncé le refuse maintenant, celui-là est
nécessaire aussi, sans recherche. De proche en proche, une recherche et un pas
par énoncé font le travail (c'est la « rotation de modèle » des extracteurs de
noyaux minimaux). Chaque énoncé qu'un pas peut toucher est relu tel qu'écrit,
comme l'est un scénario rendu par une recherche : ce qui est dit nécessaire
repose sur la même vérification.

| chaîne, tous les énoncés nécessaires (`chain_scale`) | avant | après |
|---|---:|---:|
| 100 règles : la raison de la dernière affirmation | 1,03 ms | 0,22 ms |
| 100 règles : la contradiction si elle est connue fausse | 0,42 ms | 0,15 ms |
| 1 000 règles : la raison | 56 ms | 2,4 ms |
| 1 000 règles : la contradiction | 29 ms | 1,6 ms |
| 10 000 règles : la raison | 1,17 s, 252 appuis tranchés sur 10 001 | 33 ms, tous tranchés |
| 10 000 règles : la contradiction | 0,94 s, « le plus petit » non établi | 25 ms, établi et prouvé |

En recherches : 64 pour la raison d'une chaîne de 30 règles, 4 maintenant, et 4
encore pour 3 000 ou pour trois chaînes qu'une règle réunit
(`a_long_chain_costs_a_few_searches_not_one_a_rule`).

**Sorties** : sur les 37 800 mêmes théories, identiques octet pour octet.
**Ce que ça coûte** : on ne regarde autour d'un scénario que si huit énoncés au
moins sont essayés ; en dessous, une recherche chacun coûte moins. Une théorie
de six affirmations fait 0,3 % d'instructions de plus (4 999,8 → 5 013,5
millions sur 30 000 théories) ; de 20 à 59 groupes −4 %, de 160 à 219 −1,5 à
−5 %. Sans ce seuil les petites théories payaient 5 % (un tableau par appel
pour une recherche épargnée), et deux `why` sur 52 477 donnaient une autre
dérivation, plus courte.

### Face à CaDiCaL et Kissat, sur la satisfiabilité brute

`resolve_claims` ne se compare pas à un solveur SAT : il rend un conflit
minimal, des réparations prouvées les moins chères, ce qui découle, et des
preuves rejouées. Mais son moteur de recherche, lui, se compare. Les quarante
formules de `sat_families` (suite `full`, écrites en DIMACS par l'exemple),
CaDiCaL 3.1.1 et Kissat 4.0.5 compilés de leurs sources, un cœur, secondes par
famille :

| famille | `activity` | `turns:16` | CaDiCaL | Kissat |
|---|---:|---:|---:|---:|
| random3-200 (6) | 0,19 | 0,36 | 0,87 | 0,73 |
| random3-250 (6) | 6,6 | 7,0 | 10,9 | 12,1 |
| random3-300 (6, cinq insatisfiables) | 347 | — | 381 | 227 |
| pigeons 9 à 12 | 2 résolus sur 4 | 3,9 | > 170 (12-11 non résolu en 120 s) | 58,3 |
| latin-30 (2) | 0,86 | 1,77 | 1,78 | 1,53 |
| latin-35 (2) | 9,1 | 5,9 | 6,4 | 5,5 |
| colouring-300 (6) | 0,51 | 0,58 | 0,76 | 0,87 |
| colouring-400 (6) | 12,5 | 23,0 | 7,5 | 7,2 |
| random3-200000 (2) | 0,82 | 0,86 | 1,13 | 0,73 |

Ce que ça dit : du même ordre que les deux références sur ces familles, devant
sur les pigeons en `turns` (2,97 s contre 55 s pour Kissat à 12-11), derrière
sur `colouring-400` (×1,7) et derrière Kissat sur le 3-SAT aléatoire
insatisfiable de 300 variables (×1,5). Ce que ça ne dit pas : ces familles sont
les nôtres et petites ; aucune instance industrielle ni de compétition n'a été
mesurée, et c'est là que le prétraitement de ces solveurs pèse. Leurs temps
comprennent le lancement et la lecture du fichier (les fichiers `latin` font
20 à 40 Mo), les nôtres non. `random3-300` sous `activity` a été mesuré avec
`--steps 60000000000` ; sous la limite par défaut une seule des six est
résolue.

## Non qualifié

- **La lecture par parties n'est pas confrontée près des plafonds de l'hôte.**
  La place laissée à un appel (2²⁰ affirmations, 2²¹ énoncés pour l'hôte) est
  reportée sur la partie lue pour que les refus soient les mêmes ; aucun essai
  ne monte un hôte à ces tailles. Vingt-trois défauts ont été introduits un à
  un dans cette lecture : vingt-deux sont trouvés seuls. Le dernier est un
  filet — renvoyer à l'hôte entier un appel qui redéclare un nom de l'hôte —
  que rien ne déclenche tant que les noms sont bien lus ; retiré en même temps
  que la lecture des clés de la requête, il est trouvé.
- **La réduction d'un conflit à part garde trois filets que rien ne déclenche.**
  Quatorze défauts y ont été introduits un à un ; onze sont trouvés (rien n'est
  retiré, un énoncé nécessaire est retiré, les énoncés d'une réfutation lus
  une place à côté, la supposition oubliée ou prise à l'envers, un modèle lu
  sur les mauvaises variables, la réduction à part jamais employée, le travail
  des essais non compté, et trois façons de dire « le plus petit » d'une
  réduction que les limites ont arrêtée). Les trois autres sont des filets :
  une réfutation qui ne nomme aucun énoncé — chaque clause porte le sélecteur
  de son énoncé, le solveur ne peut donc pas en rendre une —, un appel que le
  solveur refuserait, et la relecture du modèle sur la théorie telle qu'elle
  est écrite, qui ne parle que si les clauses et la théorie divergent.
- **La recherche des réparations : quatre défauts sur trente-sept passent.**
  Quarante-neuf défauts ont été introduits un à un dans les deux chasses, les
  deux recomptages, la propagation d'emblée et ce qui la déclenche, le tour de
  recherche et le pilotage des conséquences ; quarante-cinq sont trouvés. Deux
  ne changent pas la
  réponse (le coût des membres forcés, qui décale tous les ensembles d'autant ;
  un membre aussi cher que ce qui reste, essayé pour rien). Deux sont des
  garde-fous sans essai : un conflit trouvé dans le même tour dont la preuve ne
  serait pas rejouée compterait comme prouvé — aucun essai ne fait échouer ce
  rejeu-là — et la propagation d'emblée ne regarde pas ce qu'elle coûte au
  recomptage sous de petites limites.
- **Au-delà de 512 tours, ou de 2 000 conflits emboîtés, la réponse dit que les
  réparations restent ouvertes.** Les conflits sans rapport ne comptent plus
  pour un tour chacun ; des conflits enchevêtrés qui se révèlent un à un, si.
- **Une longue dérivation dont les énoncés ne sont pas tous nécessaires** coûte
  encore une recherche par énoncé superflu : le voisinage d'un scénario ne
  montre que ceux qui sont nécessaires.
- **`over_reach` fait confiance à l'hôte pour la clôture** : s'il rend moins
  que ce que les noms atteignent, la réponse porte sur moins, sans le savoir.
  `over_graph` la calcule lui-même ; quatre défauts introduits dans son
  parcours (arêtes entrantes ou sortantes non suivies, second nœud du même nom
  oublié, nœud sans affirmation traversé) sont tous trouvés.
- **`this::raisonnement` n'a tourné que sur des stores d'essai** : 97 nœuds pour
  comparer ses réponses, des stores engendrés de 10 000 et 100 000 affirmations
  pour ses temps (`store_scale`, `hub_scale`). Aucun store réel de cette
  taille. Une partie lue sans que l'ordre des réparations soit dit (`REPAIR
  ORDER`) : l'outil ne sait pas si le store peut céder quelque chose ailleurs.
- **Aucun hôte ne l'utilise encore** (Atelier, PO, this-game). Le serveur MCP
  d'`obrain-platform` expose `resolve_claims` par son propre adaptateur ;
  `audit_claims` n'y est pas encore.
- **L'audit n'a tourné que sur des stores d'essai** : celui de l'essai, et des
  stores engendrés pour la mesure. Sur 100 000 affirmations il prend un tiers
  de seconde ; rien n'est gardé d'un audit au suivant, et un store qui bouge
  peu est relu en entier.
- **Un hôte dont le socle se contredit** (ce qu'il tient pour connu, pas ses
  suppositions) est lu par parties comme les autres et signalé de la même
  façon ; la logique voudrait que tout en découle. Le choix est de répondre sur
  la partie nommée et de signaler le reste.
- **Le mode lié est confronté sur de petits cas, pas sur tout.** Ce qu'il
  donne pour certain est comparé à l'hôte seul sur des paires tirées au hasard
  (`a_bound_call_is_as_certain_as_its_host_alone`). L'ordre de ses réparations
  est comparé à une lecture que l'essai fait lui-même, toutes affectations et
  tous abandons énumérés (`a_bound_repair_takes_from_the_call_before_the_host`),
  mais seulement pour des hôtes de 3 à 6 affirmations aux règles binaires et des
  appels sans règles ni choix. La comparaison aléatoire du rang ne couvre donc
  pas les appels qui apportent une règle ou un choix. #615 avait été fusionnée
  avec deux défauts dans ce mode ; lancés sur son code, ces deux essais les
  trouvent tous les deux.
- **Aucun hôte n'est branché** : ni Atelier, ni this-game, ni this-3d, ni Project
  Orchestrator. Ce document décrit la prise, pas son usage.
- **Pas de procédure dans obrain** : l'adaptateur de référence est un essai du
  crate racine (voir « Sur un store obrain »), sur un store de cinq
  affirmations. Rien n'est mesuré sur un store réel de grande taille, et les
  confiances (5, 50, 2) sont un choix de l'essai, pas une calibration.
- **wasm32 : compilé, pas exécuté.** Le job « Wasm-only crates » compile
  `this-inert-generator` pour `wasm32-unknown-unknown`, seul puis avec
  `harness`, et passe. Aucun essai du module ne tourne sur cette cible.
- **Aucun modèle réel** : la boucle est essayée avec un modèle scripté. Qu'un
  modèle donné écrive de bonnes requêtes n'est pas mesuré.
- **Le moteur n'est pas touché** : `cdcl_open` et `cdcl_mrv2` sont inchangés.

## Vérification

```sh
cargo test -p this-inert-generator --features harness
cargo test -p this-inert-generator                       # le module seul, sans le harnais
cargo test --release -p this-inert-generator resolve_scale -- --ignored --nocapture
cargo test --release -p this-inert-generator audit_scale -- --ignored --nocapture
cargo test --release -p this-inert-generator --features harness refuted_scale -- --ignored --nocapture
cargo run -q -p this-inert-generator --example resolve_request -- --audit \
    crates/this-inert-generator/examples/claims/beliefs.json
cargo run -q -p this-inert-generator --example resolve_request -- \
    crates/this-inert-generator/examples/claims/plan.json
cargo run -q -p this-inert-generator --example resolve_graph
```
