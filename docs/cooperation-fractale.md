# Coopération des compositions finies

Étude préalable sur la tête `e6719cd23ea434f1c5ac59e7a0287d9b97cb02ee`
de [#722](https://github.com/this-rs/this/pull/722). Les contrats de
[composition](composition-fractale.md), de vérification, d'incertitude et
de coût continuent de s'appliquer.

## De la frontière à la décision globale

Une fractale expose une famille de sous-problèmes et une projection. Une
bouture propose une réalisation. Une lentille ajoute des relations ou des
observations à la même famille. Le modèle est fini. Pour le fragment f,
noter I_f ses parties privées, B_f la frontière partagée et R_f sa relation
complète de faisabilité. La frontière inclut les producteurs communs, les
arguments de relations traversantes et les dépendances lues par les ports.
Un port impose un type et un ordre de calcul. Toute restriction sur les
valeurs transmises doit figurer dans R_f.

Une solution x est dans la jointure naturelle des R_f. Les copies d'une
partie partagée doivent désigner le même domaine révisé et la même option,
après traduction des indices locaux. Il faut une seule réalisation par
partie. Une observation partagée est débitée une fois par option pénalisée.
Deux déclarations incompatibles sous la même identité invalident l'entrée.
Une dépendance conditionnelle peut être modélisée par une option inactive
de prix nul et des relations entre l'activation et ses utilisateurs.

À frontière fixée b, la fonction utile est
m_f(b) = min { coût sur I_f | (x_I,b) ∈ R_f }, avec +∞ si la fibre est vide.
Si les intérieurs sont indépendants à frontière donnée, minimiser sur b
la somme de ces fonctions et du coût des variables communes compté une
seule fois suffit. Figer séparément l'argument minimisant chaque m_f perd
des solutions. Les projections par paires peuvent même être toutes
réalisables et la jointure vide. Le solveur conserve les relations entières,
résout les composantes couplées et projette la réponse sur toutes les
réalisations fermes, y compris les plus chères.

Une variation d'échelle, d'option, de prix ou de producteur, le retrait ou
l'ajout d'un tuple, une modification d'observation ou de lecture amont
rouvrent le composant touché et ses consommateurs. À entrée égale, seuls
les optimums certifiés sont réutilisables. Les hypothèses de travail sont
éphémères. Les preuves et les vues locales précédentes restent vérifiables
sur leur version. Le reçu d'assemblage lie aussi l'ordre et le contenu de
tous les fragments, y compris les lectures qui ne changent pas le minimum.
La concurrence est celle des affectations, sans exécution parallèle ni
effet persistant.

## Diagnostic indépendant de la version de départ

Sur les 4 096 couvertures pondérées de huit variables (graines 200000 à
204095), 49 plans restent sous-optimaux à un million d'unités, sans
épuisement du crédit. Écart cumulé de 146. Pour une couverture X et un
minimum Y, les retraits D = X ∖ Y doivent être indépendants, sinon une
arête perd ses deux extrémités. Chaque retrait i impose Cᵢ = voisins(i) ∖ X.
Les poids étant strictement positifs, Y ∖ X est exactement l'union des Cᵢ
pour i dans D. Ajouter J à des retraits déjà acceptés I coûte en plus
le prix de (⋃ⱼ∈J Cⱼ) ∖ (⋃ᵢ∈I Cᵢ), moins les économies sur J ∖ I, sous
réserve que les retraits soient compatibles.

L'énumération des masques explique pourquoi élargir le rayon ne suffit pas.
Sur les 49 écarts, 43 impliquent plusieurs supports de compensation
distincts pour le minimum le plus proche. Dans 30 cas, prendre toutes les
économies couvertes par le support du minimum viole une contrainte.
L'union des compensations et le choix des offres compatibles sont deux
opérations différentes. Ces propriétés du diagnostic ne sont ni des seuils
de recherche ni des hypothèses sur les autres consommateurs.

## Généralisation envisagée et hypothèses réfutables

Partir d'un témoin complet x, proposer une alternative par partie et noter
gᵢ le prix de xᵢ moins celui de l'alternative, pénalités comprises. Une
substitution positive peut requérir des compensations de gain négatif.
Placer ensemble les offres dont les changements se recoupent, sans exiger
l'égalité des supports. Une union U a pour gain exact Σᵢ∈U gᵢ et ajouter
V ne rapporte que Σᵢ∈V∖U gᵢ. Une économie isolément déficitaire peut donc
participer à une amélioration. Le gain courant augmenté de toutes les
économies positives encore accessibles majore le gain des prolongements
de cette proposition. Il ne borne jamais les autres options du problème.
Un tuple interdit déjà fixé sur des choix irrévocables invalide tous les
prolongements qui les gardent. Les autres conflits peuvent être réparés.
Seul un témoin entièrement vérifié peut remplacer le précédent.

1. Le coût d'un même producteur et d'une même observation ne doit pas
   dépendre du nombre de fragments les référençant. Un conflit à trois
   doit rester visible après assemblage et changement d'échelle.
2. À budget égal, aucun plan du glouton de départ ne doit disparaître ou
   renchérir pendant la coopération. Contrôler chaque entrée, y compris
   les cas impossibles et les interruptions. Mesurer aussi les différences
   de bornes et de preuves entre les modes de descente.
3. La coopération devrait récupérer des écarts sur les 49 cas. Vérifier
   séparément les nouvelles graines, les relations non binaires et les
   deux consommateurs. Conserver les échecs et les coûts de coordination.
4. La descente exacte sans proposition et la coopération ont le même
   plafond global et le même budget de preuve. Une égalité avec l'oracle
   observée pendant un essai ne produit aucun certificat. Tout coût
   certifié différent de l'oracle, toute admission fausse, toute ancienne
   preuve admise sur une autre version réfute la méthode.

## Contrat implémenté

```rust
use this_inert_generator::descent::composition::{Composition, Problem, Session, Strategy};

fn compose(
    session: &mut Session,
    fragments: &[Problem],
    steps: u64,
) -> Result<Composition, String> {
    let result = session.compose(fragments, steps, Strategy::Cooperative)?;
    if !result.verify(fragments, steps.saturating_mul(2)) {
        return Err("rejeu insuffisant ou reçu invalide".into());
    }
    Ok(result)
}
```

Le premier fragment nomme la réponse demandée et ses sondes. Toutes les
autres cibles restent des parties obligatoires. Pour une autre projection,
placer le fragment correspondant en tête. L'assemblage accepte de 1 à 256
fragments d'identités distinctes. Chaque fragment est un `Problem` local
valide, soumis aux plafonds natifs. L'assemblage les applique de nouveau au
produit fusionné. Il faut donner des noms distincts aux parties privées.
Les noms globaux de partie et d'observation partagent leurs définitions
après traduction des indices locaux. Les outils, les prix, l'ordre des
options, les types, les échelles et les révisions d'une même partie doivent
coïncider. Les tuples dupliqués sont éliminés. Un couplage supplémentaire
peut être fourni comme un fragment déclarant les parties qu'il lit.

`Composition::selected(k)` projette le témoin commun dans l'ordre local du
fragment k. `report()` expose la preuve de la projection demandée sur le
problème fusionné. Pour authentifier la liste de fragments fournie, utiliser
`Composition::verify` avec toutes les sources. Ce contrôle exige aussi
l'égalité des révisions locales qui ne changent pas le produit fusionné.
L'égalité structurelle lie le résultat à son entrée, sans signature
cryptographique. Le cache de la session conserve les parties certifiées
par la descente. Un changement de politique seul ne rend pas faux un
optimum déjà prouvé. Les comparaisons entre politiques utilisent des
sessions neuves.

### Recherche et compteurs

* `Problem::greedy` et `Session::solve` gardent leur rôle initial. Cette
  dernière API appelle `solve_with` avec `Strategy::Adaptive`.
* `Problem::cooperate` termine toutes les passes de `greedy` avant tout
  essai supplémentaire. Il reprend les prix calculés seulement si le témoin
  est inchangé. Toute nouvelle proposition est relue. À l'interruption,
  seul le meilleur mouvement déjà contrôlé peut être engagé.
* `Strategy::Exact` appelle la même descente CDCL avec son remplissage
  natif, sans proposition gloutonne. « Exact » décrit la recherche, qui
  peut s'interrompre sans preuve. `Strategy::Cooperative` ajoute une
  proposition à cette descente et un contrôle arithmétique des bornes
  encore ouvertes. Aucune option n'est retirée à la recherche exacte sur
  la foi du prix d'une proposition.

À plafond global B, réserver ⌊B/2⌋ au plan, le reste à la preuve logique.
Les mêmes plafonds s'appliquent séparément aux contrôles. Chaque graine
gloutonne consomme au plus un huitième du solde du plan avec un maximum
cumulé d'un huitième du plafond du plan. En mode coopératif, soit T la
somme des tailles de domaines et des arités de la composante, n le nombre
de parties et d le plus petit domaine non singleton. Si la tranche est
inférieure à 2T + d(T+n), rendre toute cette tranche à la descente.
L'estimation prévoit une lecture initiale, un essai par option du plus
petit domaine avec copie des masques, puis un passage de réparation.
Elle règle l'ordonnancement et ne prouve rien.

Une offre contient une substitution et les parties qui compensent ses
obstacles. L'extension d'un préfixe réunit les transitions qui ont au moins
une partie en commun avec lui. Les masques identiques sont dédoublés à
chaque niveau. Le majorant est la somme de toutes les économies positives
de la liste moins les surcoûts déjà obligatoires. Le contrôle final examine
les tuples incidents aux nouvelles options. Un conflit entièrement fixé ne
peut plus être réparé par extension. Lorsque plusieurs préfixes rivalisent
pour une place, un contrôle anticipé des conflits est soumis à une réserve
calculée avec Σ arité², coût maximal d'une validation d'union.

Avec m offres, au plus m niveaux et m préfixes conservés par niveau selon
le gain, puis le majorant et le masque. Au plus m² unions temporaires à un
niveau. Le tri est déterministe. Une seule alternative par partie, un seul
partenaire choisi par obstacle non couvert, le voisinage connecté, la
largeur de rétention et la limite d'une transaction par composante peuvent
manquer un optimum. Un préfixe déficitaire peut rester en concurrence.
Seule la descente globale peut rattraper une option omise.

Une unité est débitée par offre préparée pour l'union, par tentative
d'extension et par nouvelle transition tarifée. La lecture d'un tuple
coûte son arité. Les traitements de masques de taille bornée, index,
tris et traductions sont bornés par les limites structurelles. Les pas ne
mesurent pas une durée. `coordination_steps` est compris dans `Greedy.steps`
ou `Work.greedy_steps`. `coalitions` compte les unions distinctes entamées
à chaque niveau et `improvements` les transactions validées. Les essais
d'anticipation, décisions CDCL du plan (recherche de preuve d'optimalité
incluse) et décisions de projection figurent séparément dans
`greedy_trials`, `search_decisions` et `proof_decisions`.

### Certificat arithmétique sur les relations originales

En présence d'un plan valide de coût supérieur à sa borne, vérifier une
inégalité de prix sur les tuples interdits, observations fermes comprises.
Pour chaque partie choisir un minimum aᵢ de coût bᵢ et poser
δᵢ = min_{j≠aᵢ}(cᵢ(j)−bᵢ), infini sur un singleton. Un tuple t composé
uniquement de ces minima force une déviation. Si ses charges λₜ ≥ 0
respectent Σ_{t contenant i} λₜ ≤ δᵢ, alors toute affectation admissible x
vérifie

    Σᵢ cᵢ(xᵢ) ≥ Σᵢ bᵢ + Σ_{i changé} δᵢ ≥ Σᵢ bᵢ + Σₜ λₜ.

Un seul passage dans l'ordre de fermeture des tuples attribue à chaque
ligne admissible le minimum des capacités restantes. Le contrôle intervient
après la recherche de toutes les composantes. Il ne propose aucun plan.
Il exige du solde de contrôle du plan une unité par option et trois par
occurrence de littéral (test, minimum et débit). Le compteur `bound_checks`
est inclus dans `checks`. Si le crédit manque, la borne de descente reste
intacte. Prendre le maximum des deux bornes empêche une double facturation.
Le certificat `Plan::packing` est conservé s'il améliore la borne.
`Packing::proves` contrôle directement l'appartenance de chaque tuple,
chaque alternative et la somme, indépendamment de l'ordre de construction.
`Report::verify` vérifie en plus la version, le crédit de contrôle, le
câblage du témoin et la preuve de projection. Une modification de prix
empirique peut changer cette inégalité sans rien établir sur la projection.

### Qualification

```sh
cargo test --locked -p this-inert-generator --features composition --lib greedy::exchange
cargo test --locked -p this-inert-generator --features composition --test composition --test composition_oracle
cargo test --locked --release -p this-inert-generator --features composition --test composition_oracle -- --include-ignored --nocapture --test-threads=1
cargo test --locked --manifest-path experiments/fractal-transfer/Cargo.toml -- --nocapture --test-threads=1
```

Le test des 4 096 graphes énumère 256 masques par entrée sans utiliser le
coût du solveur. Un témoin local de sept parties exige trois économies
conjointes. Leurs gains successifs sont −3, −1 et +1. Une exclusion
ternaire supplémentaire annule le dernier gain. Les autres contrôles
exercent les révisions, la traduction des ports et les reçus falsifiés.
Les [consommateurs](../experiments/fractal-transfer/README.md) contrôlent
le dialogue, puis le couplage de plusieurs instants d'un maillage physique
par des oracles métier distincts. Ces essais n'établissent aucune capacité
générale de dialogue ou de simulation.
