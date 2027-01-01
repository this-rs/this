# Boutures physiques de référence, v1

[Carte, arbres, ordre de qualification et sources](../../docs/physique-fondamentale.md) · [registre](src/registry.rs) · [rejeu](examples/witness.rs).

**Passage entre échelles.** [Équations, mesures, budget et interfaces de transfert](TRANSFER.md). Le module `transfer` réemploie le registre d’indice dans un bilan de puissance, puis applique la même politique à un échange thermique.

Bibliothèque Rust expérimentale autonome au sens de Cargo. Elle utilise la fonction `composition` du [solveur local](../../crates/this-inert-generator), issu de [#722](https://github.com/this-rs/this/pull/722). Aucun changement du moteur, du harnais, du catalogue des clients ou des autres branches. Aucun LLM, réseau, accès à un appareil ou tirage aléatoire pendant le calcul. Les appels à Cargo peuvent nécessiter le réseau pour la première compilation.

## Exécuter

Depuis ce dossier, avec Rust 1.101.0 et le verrou fourni.

```sh
cargo test --locked
cargo test --release --locked
cargo run --release --locked --example witness
```

L'hôte peut importer la bibliothèque par chemin. `Session` est réexportée à la révision de la bibliothèque. Les types des autres versions du solveur ne sont pas interchangeables. Exemple de demande synthétique testé dans [qualification.rs](tests/qualification.rs).

```rust
use this_physics::{Request, Session, State, relativity::Separation};
let r = Request {
    state: State::Clock(Separation { ct: 5.0, x: 3.0 }),
    tolerance: 1e-10,
    max_cost: 4,
};
let receipt = r.solve(&mut Session::default(), 1_000_000).unwrap();
assert!(receipt.verify(r, 1_000_000));
assert!((receipt.prediction().unwrap().value - 4.0).abs() < 1e-10);
```

## Décision et preuve

- `registry::catalogue()` fournit 20 variantes dans neuf familles. Chaque contrat expose ses ports, unité d'observation, régime, résolution, hypothèses de bord, validité, invariant, coût et oracle. Les préconditions et bornes calculées dépendent de l'état. Toute évolution incompatible du contrat impose de changer la version. Les composants de #688/#694/#693/#697 sont des expériences distinctes. Les primitives partagées ici passent par #722 et son câblage natif des usages.
- Une demande porte sur **une observable locale**. `Request::solve` traduit les données, l'ensemble des modèles et la lecture en trois parties reliées. Les exclusions restent consultables dans `candidates()`. Le vrai `Session::solve` choisit et prouve la projection sur les méthodes admissibles. Seule la variante retenue sert à produire la valeur. Une ambiguïté prouvée entre plusieurs méthodes laisse subsister tous les choix, même quand le moins coûteux est unique. Une prédiction reste conditionnelle à la méthode indiquée.
- `max_cost` plafonne des unités de travail déclarées. Une grille est tarifée par nombre de cellules représentées même si son symbole de Fourier s'évalue en temps constant. Les coûts ne sont pas des chronométrages. Les tailles, dont les 4 096 pas au plus, sont bornées avant exécution. Le budget de recherche de #722 couvre proposition, descente et preuve, avec plafond de contrôles séparé. Construction, admission et vérification à froid sont distinctes. La validation d'une borne peut elle-même demander une formule fermée. Il n'y a aucune promesse sur le temps mural.
- `Impossible` signifie que le catalogue ne remplit pas ce contrat dans les limites données. `Unknown`, absence de plan ou optimalité non prouvée empêchent de publier une valeur. Une tolérance invalide retourne une erreur. Les rejets distinguent domaine, incertitude d'entrée, approximation et coût. Pour un milieu à l'incertitude trop large, il faut resserrer les intervalles fournis. Augmenter le nombre de pas ne suffit pas.
- `Receipt::verify` exige une identité bit à bit de l'entrée, des sources et des limites de la demande, relit la preuve et recalcule la prédiction. `report().evidence()` donne les justifications natives. Une révision change le reçu, y compris si la valeur n'a pas changé. Cache en mémoire. La persistance Obrain et la requalification d'une scène entière restent ouvertes.
- `Receipt::diagnose` est une enquête séparée aux limites explicites. Le demandeur fournit une référence calculée pour le même cas et une mesure assortie d'un intervalle. `Theory` cherche des réparations parmi les hypothèses de validité locale, de précision du calcul, de référence et de calibration. Les identifiants distincts ne garantissent pas l'indépendance des sources. Les intervalles doivent désigner le même échantillon et la même observable. Une absence de conflit ne valide aucune loi.

## Ce que les valeurs signifient

| Cas | Qualification et arrêt |
|---|---|
| Spin | Pour Z et H diagonal, les populations suffisent. Pour X ou Y, préserver la phase et choisir de 4 à 4 096 pas de Cayley. La borne sur la moyenne est abs(ωΔt)³/(12 n²) + 10⁻¹⁰. La variance de mesure reste distincte. Un oubli de phase est irréversible sans conserver l'état source. |
| Horloges | (ct,x) et cΔτ en mètres. L'écart classique est au plus ct β². Le domaine numérique de boost se limite à abs(β)≤0,99. Le modèle d'orbite donne un rapport de temps propre sans dimension. |
| Indice | Entrée α/ε₀ en m³, N en m⁻³, bande et longueur d'onde en nm. L'hôte doit garantir un milieu homogène non magnétique. La forme diluée 1+3x/2 a un reste majoré par 2x² sur [0,0,05]. La forme complète transporte les extrémités de l'intervalle monotone. Le résultat ne décrit ni absorption, ni dispersion hors bande, ni erreur de modèle par rapport à un matériau réel. |
| Modes | ℏ=c=1, longueur de boîte 2π, mode spatial axial. Le symbole périodique donne ω². Sur 16 à 1 024 cellules de pas h, l'écart scalaire au continuum est borné par k⁴h²/12. Pour l'énergie du mode tensoriel, la borne vaut (n+1/2)k³h²/24. Un mode libre reste un jouet. |
| OPERA | `opera::problem` compose deux projections temporelles et trois hypothèses. Un écart supérieur à trois incertitudes combinées internes coûte un point. Seuil conventionnel et poids égaux, aucune vraisemblance jointe. Les coûts conditionnels zéro, avance persistante et décalage initial passent de (4,3,3) à (4,5,3). Le plan affiché en 2011 est un des ex æquo. La sonde demande audit et répétition. La preuve conserve les trois possibilités logiques. |

Les marges flottantes (10⁻¹² pour les taux, l'indice et en relatif à ct pour l'horloge, 10⁻¹⁰ pour la rotation et les modes) sont des allocations numériques testées. Aucune preuve formelle d'arrondi. Les tests emploient des amplitudes complexes, un intervalle invariant, une intégrale première, une relation constitutive inverse et un stencil réel. Ils détectent entre autres une précession inversée qui conserverait pourtant l'énergie. La qualification ne couvre ni des objets complets ni un passage universel du quantique au classique.

## Vérifier un diagnostic

`Diagnosis::verify(request, reference, measurement, steps, limits)` reconstruit le reçu physique puis le diagnostic avec les deux lectures de l'archive courante. `steps` borne le contrôle à froid du plan. `limits` s'applique à la question de diagnostic. Une réponse incertaine peut être fidèlement reproduite. La simple concordance entre une réponse et sa théorie ancienne ne valide aucune nouvelle mesure.

## Rejeu de la CI ciblée

À la racine d'un checkout propre, lancer la même suite que [le workflow](../../.github/workflows/physics-witness.yml). Placer les reçus hors de l'arbre de travail.

```sh
bash experiments/physics/qualify.sh "$(git rev-parse HEAD)" ../receipts
```

Le script vérifie la tête et l'arbre, les chemins locaux du moteur et du descripteur dans le graphe Cargo, les tests physiques dans les deux profils et le déterminisme de deux rejeux optimisés. Les tests de non-régression du moteur et de la composition partagent le verrou racine. Il est ignoré par Git. Pour reproduire la résolution d'un passage, replacer `native.lock` comme `Cargo.lock` à la racine d'une copie neuve. Le verrou de physique est versionné ici. La suite exhaustive du solveur relève du workflow de composition.
