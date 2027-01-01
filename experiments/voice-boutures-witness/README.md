# Recevabilité de boutures vocales

Ce témoin Rust lit un manifeste local et les fichiers de mesures qu’il désigne. Il vérifie leurs empreintes, leurs versions et leurs dépendances. Il construit un `UsageDesc` et appelle `ModuleDescriptor::check_usages`. Chaque étape dépend du verdict des étapes requises. Les étapes décrivent un contrôle en mémoire, sans appel externe. Le résolveur `this_brain::resolve` reçoit les faits déclarés et les implications. Chaque hypothèse exige la conjonction de tous ses tests et de toutes ses dépendances. Le témoin compare la preuve au calcul direct de cette conjonction, en conservant les inconnues.

Cette mise en œuvre reprend les contrats de [#688](https://github.com/this-rs/this/pull/688) et [#694](https://github.com/this-rs/this/pull/694) pour un petit graphe de revue. Les deux bibliothèques de This sont lues à la même révision que ce témoin. Aucune base Obrain n’est ouverte. Aucune collection ne change.

## Construire et rejouer

Depuis `experiments/voice-boutures-witness/`, avec le même Rust que pour le témoin vocal, lancer

```sh
cargo test --release
cargo clippy --locked --release --all-targets --no-deps -- -D warnings
cargo build --locked --release
target/release/voice-qualification /chemin/manifest.json > receipt.json
```

Le retour zéro indique une revue exécutée, y compris pour un rejet. Une incohérence d’entrée, une limite dépassée ou une preuve décisive non vérifiée provoque un retour non nul. Archiver ensemble manifeste, mesures et reçu. Pour comparer une révision, recalculer la revue à partir des entrées conservées.

## Exemple synthétique minimal

Le fichier `clock.json` contient ici une simple assertion de test.

```json
{"id":"clock","revision":1,"requires":[],"facts":[{"test":"same_samples","pass":true}]}
```

Remplacer `HASH` par les 64 chiffres hexadécimaux minuscules de `sha256sum clock.json`, nouvelle ligne finale comprise, puis déposer le manifeste dans le même dossier.

```json
{
  "schema":"iris.voice.qualification/1",
  "hypotheses":[
    {
      "id":"clock","revision":1,"requires":[],
      "tests":["same_samples"],
      "evidence":[{"path":"clock.json","sha256":"HASH"}]
    },
    {
      "id":"voice","revision":2,
      "requires":[{"id":"clock","revision":1}],
      "tests":["independent_words","blind_listening"],
      "evidence":[]
    }
  ]
}
```

Le premier verdict vaut `follows` pour ce test déclaré. Le deuxième vaut `open` car aucune observation des deux tests requis n’est fournie. Si le test de l’horloge est faux et son hash actualisé, les deux verdicts valent `ruled_out`. Un échec l’emporte sur toute inconnue. Un nœud indépendant conserve son état.

## Contrat et limites

- Une version par identifiant dans un manifeste. Pour étudier simultanément deux variantes, donner un identifiant à chacune. Utiliser une nouvelle révision pour toute modification de loi, d’interface, de seuil ou de portée. Les preuves répètent l’identité, la révision et la liste ordonnée `requires` du sujet. Un changement de version invalide les anciennes références. Toute version absente ou contradictoire empêche la revue.
- Les identifiants de nœuds et de tests commencent par une lettre ASCII minuscule et contiennent au plus 40 lettres minuscules, chiffres ou traits de soulignement. Les révisions sont des entiers strictement positifs sur 32 bits. Le manifeste comprend de 1 à 16 hypothèses et chacune de 1 à 32 tests distincts. Un rapport peut réunir plusieurs faits. Au plus un fichier par test et une assertion par test, sans priorité implicite. Omettre un fait non mesuré. Les tableaux vides sont permis pour `requires`, `evidence` et `facts`. Toute dépendance cyclique est rejetée.
- Employer des fichiers JSON locaux réguliers de 1 Mio au plus, dans un répertoire stable de confiance. Les chemins relatifs ne peuvent remonter hors du dossier du manifeste. Le reçu indique le SHA-256 du manifeste et inclut les liens des fichiers contrôlés. Les détails de mesure annexes des rapports sont couverts par leur empreinte. Seuls les booléens `pass` des tests déclarés sont interprétés.
- La preuve est relative au protocole choisi et aux faits fournis. Le programme ne recalcule ni l’ASR ni les métriques et n’authentifie personne. Il ne peut détecter une réutilisation abusive du même identifiant et de la même révision dans une autre archive. Comparer les empreintes des manifestes et conserver l’historique. Une preuve portant sur les échantillons ne qualifie ni l’audibilité, ni le naturel, ni l’identité. Le champ `activation` est toujours faux.
