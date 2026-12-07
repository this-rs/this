#!/usr/bin/env bash
# Valide que `this` se construit depuis un répertoire temporaire propre, sans
# checkouts frères préexistants, avec des SHAs épinglés (issue #289).
#
# Usage : scripts/livraison-propre.sh [--garder] [--cible DIR]
#   --garder     ne pas supprimer le répertoire temporaire à la fin
#   --cible DIR  CARGO_TARGET_DIR (sinon : $CARGO_TARGET_DIR, sinon <tmp>/target)
set -euo pipefail

GARDER=0
CIBLE="${CARGO_TARGET_DIR:-}"
while [ $# -gt 0 ]; do
  case "$1" in
    --garder) GARDER=1 ;;
    --cible) shift; CIBLE="${1:?--cible attend un dossier}" ;;
    *) echo "argument inconnu : $1" >&2; exit 2 ;;
  esac
  shift
done

die() { echo "ÉCHEC [$1] : $2" >&2; exit 1; }

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PINS="$REPO/scripts/livraison-pins.env"
[ -f "$PINS" ] || die "pins-introuvable" "fichier épinglé absent : $PINS"
# shellcheck disable=SC1090
. "$PINS"
for v in OBRAIN_SHA VITE_RS_SHA WAMI_REV; do
  [ -n "${!v:-}" ] || die "pin-manquant" "variable $v vide ou absente dans $PINS"
done
command -v git >/dev/null || die "outil-manquant" "git introuvable"
command -v cargo >/dev/null || die "outil-manquant" "cargo introuvable"

D="$(mktemp -d "${TMPDIR:-/tmp}/livraison-propre.XXXXXX")"
CIBLE="${CIBLE:-$D/target}"
nettoyer() {
  if [ "$GARDER" -eq 1 ]; then
    echo "gardé : $D (CARGO_TARGET_DIR=$CIBLE)"
  else
    rm -rf "$D"
    echo "supprimé : $D"
  fi
}
trap nettoyer EXIT

# Clone à un SHA exact (fetch par SHA : GitHub l'autorise pour les commits accessibles).
cloner() { # nom url sha dest
  local nom="$1" url="$2" sha="$3" dest="$4"
  mkdir -p "$dest"
  git -C "$dest" init -q
  git -C "$dest" remote add origin "$url"
  git -C "$dest" fetch -q --depth 1 origin "$sha" \
    || die "clone-impossible" "$nom : impossible de récupérer le SHA $sha depuis $url (réseau, dépôt privé, ou SHA absent/inaccessible)"
  git -C "$dest" checkout -q FETCH_HEAD
  local obtenu; obtenu="$(git -C "$dest" rev-parse HEAD)"
  [ "$obtenu" = "$sha" ] || die "sha-different" "$nom : attendu $sha, obtenu $obtenu"
  echo "ok  $nom @ $obtenu"
}

echo "== Disposition dans $D"
cloner obrain https://github.com/obrain-db/obrain.git "$OBRAIN_SHA" "$D/obrain/obrain-db"
cloner vite-rs https://github.com/this-rs/vite-rs.git "$VITE_RS_SHA" "$D/vite-rs"

# this : HEAD du dépôt courant (pas l'arbre de travail).
if [ -n "$(git -C "$REPO" status --porcelain --untracked-files=no)" ]; then
  echo "avertissement : modifications non commitées ignorées ; seul HEAD est copié" >&2
fi
THIS="$D/groupe/this"
mkdir -p "$THIS"
git -C "$REPO" archive HEAD | tar -x -C "$THIS"
echo "ok  this @ $(git -C "$REPO" rev-parse HEAD)"

# Chemins attendus par le Cargo.toml, depuis <D>/groupe/this.
for p in \
  ../../obrain/obrain-db/crates/obrain-engine \
  ../../obrain/obrain-db/crates/obrain-common \
  ../../obrain/obrain-db/crates/obrain-core \
  ../../obrain/obrain-db/crates/obrain-substrate \
  ../../obrain/obrain-db/crates/obrain-adapters \
  ../../obrain/obrain-db/crates/obrain-reactive \
  ../../vite-rs; do
  [ -f "$THIS/$p/Cargo.toml" ] || die "chemin-introuvable" "chemin attendu par le Cargo.toml absent : $p/Cargo.toml (relatif à this/)"
done
grep -q "rev = \"$WAMI_REV\"" "$THIS/Cargo.toml" \
  || die "wami-rev" "le Cargo.toml ne contient pas le rev wami épinglé $WAMI_REV"

echo "== cargo check (CARGO_TARGET_DIR=$CIBLE)"
export CARGO_TARGET_DIR="$CIBLE"
cd "$THIS"
lancer() { # libellé args...
  local lib="$1"; shift
  echo "-- $lib : cargo check $*"
  cargo check "$@" || die "compilation" "$lib : cargo check $* a échoué"
}
# 1. Défaut : binaire this-host (aucune required-features).
lancer "defaut" --bin this-host
# 2. Passerelle livrée : this-gateway exige obrain + wami (Cargo.toml, [[bin]]).
lancer "gateway" --features obrain,wami --bin this-gateway
# 3. Hébergement de front (vite-rs réel) + modules wasm, avec obrain et wami.
lancer "front+wasm" --features obrain,wami,frontend,wasm-modules --lib --bins

echo "LIVRAISON PROPRE OK : this@$(git -C "$REPO" rev-parse --short HEAD) obrain@${OBRAIN_SHA:0:8} vite-rs@${VITE_RS_SHA:0:8}"
