//! # Le répertoire des serveurs MCP (`McpDirectory`)
//!
//! Module réservé par le socle S0 du plan HARNESS-APPRENANT : il prendra le port
//! `McpDirectory` (versions append-only et bornées, statuts proposé → sondé → actif,
//! quarantaine, retiré, dormant) et `MemDirectory` (tâche M1). Vide tant que M1 n'est pas
//! livrée : le nom est posé pour que les tâches parallèles ne se disputent pas `lib.rs`.
