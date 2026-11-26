# Rapport historique K — ARCHIVÉ SÉPARÉMENT (non utilisé)

- Emplacement : `bench/k-alloc/VERDICT.md` (+ logs `bench/k-alloc/*.log`).
- Nature : verdict du Lot K (allocation atomique), mesuré sur l'arbre PROPRE de K,
  écrit contre le codec OBRR **v2** (`backend: u64`, `encoder() -> Vec<u8>`), AVANT
  la consolidation qui impose le codec **v5** (`domaine`+`ecrivain`, `encoder()->Result`).
- Statut : ARTEFACT HISTORIQUE. Ses chiffres (codes de sortie, tests) décrivent
  l'arbre de K, PAS l'arbre consolidé. Aucun de ses chiffres n'est repris ici.
- La présente qualification (`VERDICT.md` de ce dossier) re-mesure TOUT sur
  l'arbre consolidé `8c52aa3b`.
