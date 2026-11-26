# Qualification commune A/B/D/K — RÉELLE (pas cherry-pick)

Verdict prononcé sur l'arbre CONSOLIDÉ, exécuté de première main. Le rapport
cherry-pické de K (`bench/k-alloc/VERDICT.md`) n'a PAS été utilisé : tous les
chiffres ci-dessous sont re-mesurés sur l'arbre consolidé.

## Identité

| objet | valeur |
|---|---|
| SHA code (arbre commité) | `8c52aa3b4791dca923571505f149c197b7112019` |
| branche | `qualif/abdk-qualification-reelle` |
| base (pin consolidé) | `002ccf0487dc88116bcfd7f96f6cae83205d7743` (`integ/abdk`) |
| worktree isolé | `/Users/triviere/projects/this-rs/_wt-abdk-qualif` |
| toolchain | rustc 1.100.0 (0ef1bc386 2026-11-09) |
| features | `obrain` (tous) + `objects-toolbox` (concurrence_g1g5 seul) |
| target dir | `_wt-abdk-target` (hors arbre) |
| checkout partagé `this` (main) | NON utilisé |
| push | AUCUN |

Écart de référence à nommer : la consigne cite « b78aa8ea » comme base. Mesuré :
`b78aa8ea` est le commit DOCS de K (verdict k-alloc) cherry-pické, ANTÉRIEUR au
commit de consolidation `2c986697` (codec OBRR unique + lints) qui le suit de
deux commits. À `b78aa8ea`, les témoins K ne compilent PAS contre le codec v5
(écrits contre v2). L'« arbre consolidé » effectif est donc la tête d'`integ/abdk`
(code `2c986697`), dont la base retenue ici est `002ccf04` (verdict + fmt h3_v2).

## 1. Les 8 binaires A/B/K — EXIT séparés, sur le même SHA

`bench/qualification-abdk/suites.log` :

| suite | tests | EXIT |
|---|---|---|
| k_allocation_atomique | 9 | 0 |
| k_collision_concurrente | 2 | 0 |
| k_durable_autorite | 8 | 0 |
| concurrence_g1g5 | 5 | 0 |
| durabilite_obrr | 15 | 0 |
| h3_v2_chaine_autorite | 7 | 0 |
| h3_v2_cycle_harness | 5 | 0 |
| reconciliation_composant | 8 | 0 |
| **total** | **59** | **0 partout** |

Le 8e binaire `concurrence_g1g5` (G1-G5, porté par `#388`) est exécuté ici pour
la première fois dans la consolidation — la précédente n'en avait couvert que 7.

## 2. Témoins D spécifiques — AJOUTÉS (6)

La consolidation A/B/D (`6c21ed40`) avait réimplémenté le delta D (`00b9d9ce` +
`19208a3b` : `EffetResolu.etat_courant` + domaine de stockage hors-bande) mais
PERDU ses six témoins : `reconciliation_composant` ne portait que 2 tests. Les six
sont ici PORTÉS sur le codec v5 consolidé (`k: u128`, `domaine`+`ecrivain`,
`etat_courant: EtatPropriete`) :

| témoin D | propriété discriminante |
|---|---|
| `composant_version_v2_refusee` | bump 2→5 assumé, v2 jamais réinterprété |
| `composant_valeurs_natives_roundtrip` | Int64/Float64/Bytes préservés sans conversion |
| `composant_refuse_conversion_arbitraire` | Bool refusé nommément (`ValeurNonRepresentable`) |
| `composant_valeurs_natives_reconciliation` | observation canonique lue telle quelle via `etat_courant` |
| `composant_resolution_substituee_refusee` | clé substituée → `Substitution`, jamais sa propre preuve |
| `composant_domaine_est_hors_bande` | domaine différent → verdict IDENTIQUE (preuve hors-bande) |

Adaptations mesurées : `k` passe de `String` (branche D) à `u128` ; la lecture
`valeur_courante` devient `etat_courant` (le champ que `reconcilier` consomme).
Aucune assertion affaiblie.

## 3. Delta B résiduel (73a27273 → b3ec6b06) — VÉRIFIÉ

`bench/qualification-abdk/delta-b-residuel.txt` : le résiduel est 2 fichiers
d'ARCHIVE (`Cargo.lock.73a27273` + `verdict-lotb-73a27273.txt`, 8989 lignes),
AUCUN `src/` ni `tests/`. Le code de B (`ecrire_durable` fsync, quarantaine V1,
`EnregistrementV1`, `admissibilite`, etc.) est ENTIÈREMENT présent dans l'arbre
consolidé (symboles vérifiés un à un, `durabilite_obrr` = 15 tests).

## 4. Clippy + fmt — propres

- `cargo clippy -p this-rs --all-targets --features "obrain,objects-toolbox" -- -D warnings` → **EXIT 0**
  (une seule sortie : warning CARGO `unused dependency tracing-subscriber`,
  manifest-level, non-clippy, hérité — `-D warnings` ne le promeut pas).
- `cargo fmt --all --check` → **EXIT 0** (rustfmt --edition 2024). Deux lints
  d'import + reflow purs, hérités de l'arbre consolidé, remis en forme.

## 5. cargo metadata + graphe résolu + SHA + hash Cargo.lock

`bench/qualification-abdk/pin.txt` : 547 paquets résolus, 6 crates `obrain-*` à
la rev `dabcf91d38a6d779dea674b2f31007112971e5cf` (déclaré == résolu == verrouillé).
`sha256(Cargo.lock) = de81f764…d1f534`. `Cargo.lock` est ignoré par git
(`.gitignore:8`) : le SHA n'atteste que les sources, le hash atteste la résolution locale.

## 6. Registre épistémique

| terme | application |
|---|---|
| **Démontré** | les 6 témoins D échouent si leur propriété manque (contre-épreuves discriminantes : v2 refusé, Bool refusé, substitution refusée, domaine ignoré) |
| **Mesuré** | 59/59 tests verts (EXIT 0 partout), clippy EXIT 0, fmt EXIT 0, toolchain 1.100.0, features nommées, sur `8c52aa3b` |
| **Relu** | symboles B présents un à un (`src/reconciliation.rs`), codec v5 (`ENREGISTREMENT_VERSION=5`), `etat_courant` consommé par `reconcilier` |
| **Interprété** | « b78aa8ea » = docs K cherry-pické, pas l'arbre consolidé (cf. §Identité) |
| **Non qualifié** | absence DISTANTE du pin obrain (`git ls-remote` non exécuté, SSH indisponible) |

## 7. Réserves NOMMÉES (inchangées, jamais présentées comme résolues)

1. **Identité de domaine non résolue** — verrou local au fs portant `<état>.verrou` ; aucune continuité après restauration.
2. **Contrôle de domaine hors-bande ≠ identité native backend** — `domaine` jamais vérifié depuis la référence.
3. **Identité engagée ≠ effet cognitif confirmé** — aucun témoin de bout en bout ne mesure l'effet backend.
4. **Pin non reproductible** — `file://` sur un rev hors branches distantes du clone ; candidat expérimental et LOCAL.
5. **`Cargo.lock` hors SHA** — la résolution n'est pas attestée par le SHA.

## 8. Archive du rapport historique K

`bench/k-alloc/VERDICT.md` est conservé TEL QUEL, comme ARTEFACT HISTORIQUE :
mesuré sur l'arbre PROPRE de K (codec v2), avant consolidation. Il n'est PAS une
source des chiffres de cette qualification. Voir `k-rapport-historique.md`.

## 9. Verdict

**CANDIDAT EXPÉRIMENTAL QUALIFIÉ** — consolidation A/B/D/K re-qualifiée de
première main sur l'arbre consolidé : 8 binaires (59 tests, EXIT 0 partout),
6 témoins D réunis, delta B résiduel confirmé ARCHIVAL, clippy + fmt propres,
pin réel attesté. Prononcé sur `8c52aa3b4791dca923571505f149c197b7112019`
exactement ; ne se transfère à aucun autre SHA.
