# this-ui — conventions (contrat)

Feuille de style + briques de vue partagées du framework. Toute app `this-rs` en
dépend : les règles ci-dessous sont un **contrat**, pas une préférence.

## Classes CSS
- **Composant** : `.vw-<brique>` — `vw-btn`, `vw-modal`, `vw-toggle`, `vw-list-row`, `vw-field`, `vw-settings-section`, `vw-cells`.
- **Modificatrice** : `.vw-<brique>--<variante>` — `vw-btn--primary|secondary|ghost|danger`.
- **Élément interne** : `.vw-<brique>-<partie>` — `vw-modal-head`, `vw-list-label`, `vw-list-sub`.
- **Jamais de classe nue** (`btn`, `card`, `sheet`) : toujours le préfixe `vw-`.

## Briques (`design.rs` + `design.css`)
Une fonction par brique, une section de `design.css` par fonction, un exemple dans
`examples/briques.rs`, un test dans `design/tests.rs`. Modificateurs en français
(`vw-bouton--primaire`, `vw-pastille--ko`).
- `design.css` ne restyle JAMAIS une classe existante : `.vw-btn` et ses `--primary`/`--ghost`/`--danger`
  gardent leur rendu (test `le_bouton_des_ecrans_existants_ne_change_pas`) ; le nouveau bouton est `.vw-bouton`.
- Une nouvelle variable retombe d'abord sur l'ancienne (`var(--vw-accent-plein, var(--vw-accent, …))`).
- Dans `views/style.rs`, le primaire legacy lit aussi `--vw-accent-plein` (fond/bordure)
  et `--vw-sur-accent` (encre). Sans eux, il garde `--vw-accent` puis `#4f46e5`, et `#fff`.
  L'hôte fournit une paire contrastée ; le focus reste sur `--vw-accent`. Aucun autre
  état ni variante legacy n'est recoloré. `ViewBody` ne transforme pas `Brick::Button`
  en primaire : cette variante est offerte à l'hôte par `design::Btn::Primary.class()`.
- Aucune réduction sous 44 px, même à la souris.
- Une feuille est un `<dialog>` ouvert par `showModal()` (fond inerte, Échap par `cancel`).
`design::CSS` s'injecte une fois à la racine d'une app qui pose des briques hors d'un écran
de module ; `views::CSS` la contient déjà. Toute classe nouvelle va dans `design::CLASSES`.

## Jetons
`--vw-*`, **toujours avec un repli** sur une valeur neutre (l'app les alias à ses propres jetons) :
`--vw-accent`, `--vw-surface`, `--vw-line`, `--vw-danger`, `--vw-hover`.
Aucune couleur/rayon/ombre en dur **hors** la valeur de repli.

## Mouvement
- Navigation : `transition::naviguer(f)` (fondu) ou `naviguer_sens(f, Sens::Avant|Arriere)` (glissement directionnel). Keyframes `vw-vtx-*`. Le sens se pose via `[data-sens]` sur `<html>`.
- Composants : entrée `vw-pop`/`vw-fade`, press `.vw-btn:active { transform: scale(.98) }`, focus `:focus-visible` = contour accent.
- **`@media (prefers-reduced-motion: reduce)` coupe TOUT mouvement** (transitions + animations).

## Accessibilité (jamais négociable)
- Cible tactile **≥ 44 px** (`.vw-btn` min 44 ; `.vw-field-toggle` 44).
- `:focus-visible` toujours visible.
- Zones sûres : toute surface plein écran a `padding: env(safe-area-inset-*)`, ou un voile `pointer-events:none` (cartes `auto`).

## Modules Rust
Un rôle = un module : `views` (ViewBody + la const CSS), `chrome`, `transition`, `theme`, `toast`.
Le CSS vit dans `views/style.rs` (vues) et `design.css` (briques), nulle part ailleurs.

## Build
Crate **hors workspace**
- `rustfmt --edition 2024` (le hook pre-push de `this` l'exige ; `cargo fmt` racine ne le voit pas).
- Toute API navigateur (`Closure`, `web_sys::*`) sous `#[cfg(target_arch = "wasm32")]` + **repli natif**.
- `cargo clippy -- -D warnings` doit rester vert (natif = les items wasm-only sont `allow(dead_code)`).
