# Outils de maintenance

Ce workspace Cargo indépendant garde les dépendances des outils hors des
applications. Exécuter les commandes depuis la racine du dépôt. Le premier
build nécessite les dépendances du fichier `Cargo.lock`. Une fois le cache
rempli, on peut ajouter `--offline` aux commandes Cargo.

```sh
manifest=tools/maintenance/Cargo.toml
cargo test --locked --manifest-path "$manifest" --all-features --all-targets
cargo clippy --locked --manifest-path "$manifest" --all-features --all-targets -- -D warnings
```

## Vérification des manifestes

```sh
cargo run --locked --manifest-path tools/maintenance/Cargo.toml --bin verifier-publication
```

Ajouter `-- --ordre` pour afficher uniquement l’ordre des membres du workspace.
Le contrôle des versions lit les métadonnées locales et ne publie aucun paquet.

## Pont iOS

```sh
cargo run --locked --manifest-path tools/maintenance/Cargo.toml --bin ios_speech_lifecycle -- -v
```

Le lanceur compile les scénarios avec `swiftc`. Sur macOS, il vérifie aussi la
copie de tampons AVFoundation en mémoire. Aucun accès au micro n’est requis.
Pour préparer le projet Xcode, suivre le [guide du banc](../banc-appareil/README.md).
Le script `preparer.sh` appelle `reglages-appareil` avant et après XcodeGen.

## Reprise native

La [qualification locale](../../docs/harnais-reprise-native.md) active
`--features recall` pour le seul outil qui communique avec un serveur HTTP.
Elle requiert un serveur, un modèle, une CLI Obrain et le binaire du test.
Les tests automatiques de l’outil fonctionnent sans ces quatre fichiers.
