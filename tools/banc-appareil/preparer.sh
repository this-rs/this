#!/bin/bash
# Prépare le projet Xcode du banc et le rend capable d'exercer le matériel.
#
# Trois choses que le gabarit Tauri n'écrit pas, et sans lesquelles l'appareil se tait ou
# l'app ne lance pas. Chacune a été mesurée, pas supposée :
#
#  1. `ALWAYS_EMBED_SWIFT_STANDARD_LIBRARIES` — sans elle, le binaire embarque
#     `libswift_Concurrency.dylib` (concurrence rétro-déployée, active sous iOS 15) sans
#     `libswiftCore.dylib`, et dyld tue l'app au lancement :
#       Library not loaded: @rpath/libswiftCore.dylib … (not in dyld cache)
#  2. `IPHONEOS_DEPLOYMENT_TARGET` — les objets Rust sont compilés pour iOS 15.0. Un hôte qui
#     annonce 14.0 se lie en 14.0 et le lieur le dit.
#  3. Les **déclarations d'usage** (`NS*UsageDescription`) et les **habilitations** — le
#     gabarit n'en écrit AUCUNE (0 sur 18). Sans elles, iOS ne peut pas poser la question :
#     la caméra, la localisation, le Bluetooth, Face ID, la santé et le NFC répondent alors
#     « refusée » ou « indisponible » alors que rien n'a jamais été demandé. C'est le piège
#     qui fait accuser le pont à la place du manifeste.
#
# `cargo tauri ios build` ne régénère PAS le projet depuis `project.yml` : un réglage ajouté
# après `ios init` ne prend effet qu'après `xcodegen generate`. D'où ce script, et d'où le
# fait qu'il soit IDEMPOTENT : `reglages-appareil` remplace les blocs au lieu d'y ajouter
# des lignes, donc deux exécutions donnent le même fichier.
set -euo pipefail
cd "$(dirname "$0")"

# `xcodegen` s'arrête sur « Couldn't find current username » quand il ne peut pas résoudre
# l'utilisateur (shell outillé, HOME isolé) — et il sort alors en 1 en laissant le projet à
# moitié écrit. On lui donne l'identité qu'il cherche.
: "${USER:=$(id -un)}"
: "${LOGNAME:=$USER}"
export USER LOGNAME

reglages_appareil() {
  cargo run --quiet --locked --manifest-path ../maintenance/Cargo.toml \
    --bin reglages-appareil -- "$@"
}

cargo tauri ios init --ci
reglages_appareil "$@"
xcodegen generate --spec gen/apple/project.yml

# Preuve, pas promesse : on relit ce que Xcode a réellement reçu.
echo "--- contrôle du projet généré ---"
reglages_appareil --verifier "$@"
