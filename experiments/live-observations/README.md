# Une observation, plusieurs lecteurs

Voir aussi les [revues conjointes, la révision et le transfert entre études](COMPOSED.md).

Cette extension de [#729](https://github.com/this-rs/this/pull/729) utilise le
[Journal de #728](../../docs/meta-rhizome.md) de la même branche. L’hôte Rust
possède le moniteur, les autorisations et le budget. La désignation d’une
expérience et la preuve de ses alternatives restent dans le solveur natif.
L’activation est explicite. Aucun service externe ne tourne en permanence.

## Reproduire

Depuis la racine de This, avec Rust stable et un répertoire de sortie neuf,
le premier mode rejoue les captures physiques enregistrées et exécute Brain,
Iris, les deux sélections et les contre-épreuves.

```sh
cd experiments/live-observations
cargo test --locked
cargo run --locked -- /tmp/this-lectures > /tmp/this-resultats.jsonl
cmp results.jsonl /tmp/this-resultats.jsonl
cmp rescue-result.json /tmp/this-lectures/rescue-result.json
cargo run --locked --manifest-path ../meta-rhizome/Cargo.toml --features obrain \
  --example reopen_measurements < /tmp/this-lectures/monitor.json
```

Le second mode réexécute les producteurs et tous les lecteurs. Placer les
quatre dépôts propres côte à côte sous les noms de [replay.sh](replay.sh),
aux révisions indiquées dans le script. Il vérifie les révisions externes,
l’empreinte du jeu et l’égalité exacte des captures avant comparaison.
Il n’effectue ni clonage ni changement de branche. Prévoir Bash, Git,
sha256sum et les dépendances Cargo verrouillées, dont OBrain pour
la seule réouverture. Le vérificateur indépendant Rust compare les projections après exécution.

```sh
# Depuis la racine de This
bash experiments/live-observations/replay.sh /tmp/this-boucle
cat /tmp/this-boucle/{revisions,verification}.txt
```

| Surface | Raccordement exercé | Limite |
|---|---|---|
| [This-3D #509](https://github.com/this-rs/this-3d/pull/509) | `Patch::advance_observed`, inventaires avant et après le pas poreux, sept canaux en nL et µm. Lecture des lignes 3D et des reçus par indice global. | Pas horizontal CPU. Ni optique ni validation sur matière réelle. |
| [Game #143](https://github.com/this-rs/this-game/pull/143) | `Partie::pas` à 60 Hz, `observer_mer` sur deux parties, quatre canaux en mm et µs. Relecture Game de la même vue. | Simulation sans écran. La version de This-3D intégrée à Game reste celle du dépôt Game. |
| [This Brain](../../crates/this-brain/src/monitor.rs) | Feature `monitor`, `compose_observed` exécute `compose_semantics`. Trois polarités prouvée, exclue et indécidable. | Un littéral par demande. Le code décrit la disposition du moteur. |
| Iris dans This Brain | Features `lab-dialogue,monitor`. `turn_observed` exécute le tour natif avec son graphe contrôlé. `iris_inspect` formule une réponse depuis un reçu choisi par l’hôte, sans mutation du dialogue ni achat. | Interface expérimentale. Le texte de la conversation ne confère aucun accès. |
| [Atelier #579](https://github.com/this-rs/atelier/pull/579) | Lecteur du geste `moniteur` de `mesures`. Test natif de toutes les pages, de l’empreinte et des liens. | Le déploiement doit fournir les octets au VFS sous `/modules/moniteurs/<env>.json`. Aucune session graphique pilotée. |
| [OBrain](../meta-rhizome/examples/reopen_measurements.rs) | Écriture puis reprise du journal de chaque diagnostic admissible dans une archive temporaire. Contrôle du contenu et des liens des acquisitions et revues. | Lecture d’une vue de confiance. Les diagnostics périmés sont sautés. Pas de restauration générale de l’hôte. |

## Raccorder une capture

1. L’hôte authentifie le producteur et lie une version de schéma, un axe et
   une capacité à chaque canal via [register_channel](../../crates/this-inert-generator/src/descent/instrument/transport.rs).
   Le [lecteur](src/inputs.rs) extrait les références avant `publish_frame`.
   La structure `Frame` n’accepte que l’identité versionnée, le contexte,
   le flux, l’époque, le numéro de capture, le tick, la fréquence, les
   paramètres et les codes entiers. Un canal absent provoque un refus.
   Le coût unitaire mesure une acquisition d’un code déjà produit.
2. [diagnose_series](../../crates/this-inert-generator/src/descent/instrument/diagnosis.rs)
   prend un objet par test. Une même requête peut porter sur deux captures.
   `Journal::step` ne reçoit le code et son empreinte de preuve qu’après
   sélection. Les mécanismes calculent leurs propositions depuis les entrées
   imposées. Les sorties et références sont déjà disponibles à l’hôte.
   L’isolement repose sur cette frontière de confiance.
3. `forecast` engage les prévisions sur des captures distinctes avant achat.
   Après mesure et confrontation indépendante, `review_receipt` utilise
   l’indice du reçu existant sans le refacturer. Une revue discriminante
   requiert une mesure exacte corroborée et un seul survivant. Un contre-exemple
   retire la conclusion. Une prévision correcte partagée avec un rival ne
   suffit pas à qualifier. `replay` relie à nouveau preuves, objets et valeurs.
4. Archiver la vue complète `this.monitor/1` avec son empreinte et les captures
   brutes. Les indices sont locaux à cette vue. `diagnoses[].targets` décrit
   les candidats, `support` les acquisitions, `forecasts` les engagements et
   les revues. Le premier appui donne l’objet d’affichage de la série.
   `inspect_receipt` expose la même ligne avec le reçu historique. L’hôte
   contrôle le périmètre visible et le renouvellement des horloges. Une
   empreinte de contenu seule ne certifie pas l’identité de l’émetteur.

## Résultats bornés

[Protocole](PROTOCOL.md) et [demandes](turns.json) gelés dans `0106fc5`.
Dix pas poreux, huit paires de parties et dix paires de tours ont été exécutés.
Les 7, 5 et 6 premiers cas respectifs sont accessibles à la sélection. Les
autres sont réservés. Les [résultats](results.jsonl) rapportent les deux bras
sur les mêmes données et avec les mêmes plafonds.

| Politique | Achats de sélection | Pas effectifs | Vérifications | Pores | Mer | Dialogue | Erreurs | Abstentions |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Adaptative | 6 | 28 108 | 16 319 | 3/3 | 3/3 | 2/4 | 0 | 2 |
| Fixe | 6 | 29 990 | 16 044 | 3/3 | 3/3 | 2/4 | 0 | 2 |

Ce sont les compteurs de sélection et de projection des trois études. Chaque
bras dispose de 128 unités et 24 millions de pas. Après acquisitions,
contrôles et témoin négatif, il reste 12 unités et 10 millions de pas, les
tranches réservées étant débitées en entier. La génération amont, les
oracles, la relecture et les temps machine sont hors de ces compteurs.
Les deux bras ont la même couverture de prévision. Aucun gain de précision
ou de latence n’est établi.

* Les 70 codes poreux s’accordent avec la racine analytique du pas discret.
  L’adaptatif choisit les captures 2, 3 et 4 et isole le pas implicite.
  Le fixe choisit 2, 3 et 1 et conserve aussi l’alimentation illimitée.
  Les trois volumes réservés de 2 004, 283 et 90 nL ne distinguent pas ces
  deux lois. Retirer les lois visqueuses produit une contradiction dès les
  5 000 nL de la première capture.
* Les 32 codes Game concordent avec la référence discrétisée. L’écart maximal
  de hauteur avec une inversion plus convergée atteint 2 366 µm. Seul le
  décalage de niveau obtient une revue discriminante sur `game/sea-6`.
* Quatre tours sur dix fournissent un acte structuré admissible. Parmi les
  six refus de l’instrument, deux concernent la réserve. Iris demande une
  précision sur les deux projets au tour 9 et restitue un souvenir au tour
  10. Les actes sont conservés sans convertir le texte en décision chiffrée.

Le [transfert supplémentaire](SCENE.md) sur le jeu préexistant *Sauvetage*
est séparé du décompte. Même étude et même préfixe d’acquisitions que dans
Game adaptatif, vérifiés par égalité structurelle. Après 120 ticks à la
position initiale de la bouée, la [variation prévue et mesurée](rescue-result.json)
vaut −1 375 mm. Les quatre codes concordent. Le niveau initial nul rend la
variation et le niveau final indiscernables. Cette épreuve seule ne qualifie
pas la loi.

Dans `views/monitor.json`, 116 reçus dont 110 mesures et six refus,
109 références et quatre diagnostics. Les valeurs sont des codes de sortie
du moteur. Leur fidélité au code n’établit aucune précision physique. Sans
objectif de conformité fourni, les décisions locales restent `Hold`.
`monitor.html` présente la vue adaptative. `withdrawn.json` conserve tous
les reçus, invalide sept mesures de `3d/patch-02` et retire le diagnostic
concerné. Game et Iris restent identiques. `rescue.json` expose séparément
24 mesures et 12 lignes inconnues. Le [contrôle des lecteurs](verify-views-rust/src/main.rs)
compare aussi les pages Atelier, les 116 inspections Iris, les sous-ensembles
des deux moteurs et les liens OBrain.
