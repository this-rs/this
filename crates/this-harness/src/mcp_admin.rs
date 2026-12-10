//! # Les méta-outils d'administration MCP (`mcp_propose`, `mcp_request_activation`, `mcp_quarantine`)
//!
//! Module réservé par le socle S0 du plan HARNESS-APPRENANT : le modèle propose, l'hôte
//! confirme HORS du modèle (tâche M2). Les noms `mcp_*` sont réservés dès S0
//! ([`reserved`](crate::reserved_reason)). Vide tant que M2 n'est pas livrée : le nom est posé
//! pour que les tâches parallèles ne se disputent pas `lib.rs`.
