//! # this-rs Framework
//!
//! A generic entity and relationship management framework for building RESTful APIs in Rust.
//!
//! ## Features
//!
//! - **Entity/Data/Link Architecture**: Clean hierarchy with macro-based implementation
//! - **Flexible Relationships**: Support multiple link types between entities
//! - **Bidirectional Navigation**: Query relationships from both directions
//! - **Auto-Pluralization**: Intelligent plural forms (company → companies)
//! - **Configuration-Based**: Define relationships via YAML configuration
//! - **Type-Safe**: Leverage Rust's type system for compile-time guarantees
//! - **Soft Delete Support**: Built-in soft deletion with deleted_at
//! - **Automatic Timestamps**: created_at and updated_at managed automatically
//!
//! ## Quick Start
//!
//! ```rust,ignore
//! use this::prelude::*;
//!
//! // Define a Data entity (extends Entity base)
//! impl_data_entity!(
//!     User,
//!     "user",
//!     ["name", "email"],
//!     {
//!         email: String,
//!         password_hash: String,
//!     }
//! );
//!
//! // Define a Link entity (extends Entity base)
//! impl_link_entity!(
//!     UserCompanyLink,
//!     "user_company_link",
//!     {
//!         role: String,
//!         start_date: DateTime<Utc>,
//!     }
//! );
//!
//! // Usage
//! let user = User::new(
//!     "John Doe".to_string(),
//!     "active".to_string(),
//!     "john@example.com".to_string(),
//!     "$argon2$...".to_string(),
//! );
//!
//! user.soft_delete(); // Soft delete support
//! user.restore();     // Restore support
//! ```

/// Autorité d'identité logique K (u128) : allocation atomique interprocessus,
/// persistance AVANT publication, refus nommés — jamais de réinitialisation
/// silencieuse.
///
/// Volontairement HORS de la feature `obrain` : cette capacité ne dépend d'aucun
/// type `obrain`, seulement de [`durabilite`]. C'est ce qui la rend portable sur
/// le pin `7a795370`, contrairement au codec OBRR et à la réconciliation.
pub mod autorite_k;
pub mod config;
/// Les connaissances COMPOSÉES du consommateur (Obrain #416) : façade mince, sans
/// second moteur, plus le raccord LECTURE SEULE au port de rappel du harnais.
#[cfg(feature = "obrain")]
pub mod connaissance;
pub mod core;
/// Primitive d'écriture ATOMIQUE et DURABLE d'un fichier d'état (temporaire →
/// `fsync` → `rename` → `fsync` répertoire). Aucune dépendance `obrain`.
///
/// C'est la garantie de persistance dont dépend [`autorite_k`] ; le format OBRR
/// qui l'utilisait aussi n'est PAS porté (récupération indisponible sur ce pin).
pub mod durabilite;
/// Native CAS adapter for the durable Harness checkpoint contract.
#[cfg(all(unix, feature = "harness-recovery"))]
pub mod durable_harness;
/// Lecture typée des engrammes VIVANTS (`lire_etat_natif_vivant`, Obrain #459) :
/// périmètre avant poids, revalidation, aucune activation de rappel.
#[cfg(feature = "obrain-cognitive")]
pub mod engrammes_vivants;
/// Raccordement de l'autorité K durable au port [`this_harness::routing::Seeds`]
/// du harnais : l'identité de chaque décision (`decision_id`) est allouée par
/// [`autorite_k`] (u128, atomique, durable) au lieu d'une suite en mémoire.
///
/// Gaté derrière `harness-seeds` (qui ne tire que `this-harness`) : le
/// raccordement n'exige aucun contrat Obrain.
#[cfg(feature = "harness-seeds")]
pub mod harness_seeds;
/// Le service mémoire du consommateur : mémoriser, corriger, rappeler.
/// Gaté par la feature `obrain-cognitive` : sans le moteur, il n'y a rien à appeler.
#[cfg(feature = "obrain-cognitive")]
pub mod memoire;
/// Affirmations sourcées et corrections conservées dans Obrain.
#[cfg(feature = "obrain")]
pub mod memoire_assertion;
/// Stockage Obrain de la mémoire conversationnelle du harnais.
#[cfg(feature = "obrain")]
pub mod memoire_conversation;
/// Attributions des paroles à leurs locuteurs, versionnées dans Obrain.
#[cfg(feature = "obrain")]
pub mod memoire_locuteur;
/// Projection synaptique des retours explicites sur les messages.
#[cfg(feature = "obrain-cognitive")]
pub mod memoire_synaptique;
/// Raisonnement vérifié sur le graphe d'affirmations d'un store Obrain : l'outil
/// `resolve_claims` du harnais, qui suit les arêtes depuis ce qu'un appel nomme.
#[cfg(feature = "obrain-raisonnement")]
pub mod raisonnement;
/// Module descriptor (crate `this-descriptor`): types, pure engines, error table. Shared
/// with this-cli and wasm32 fronts. See `docs/rfc/module-descriptor.md`.
pub use this_descriptor as descriptor;
/// Hôte de déploiement piloté par configuration : une structure qu'on déploie,
/// sur laquelle on rattache des projets qui existent déjà.
pub mod deploy;
pub mod dns;
pub mod entities;
pub mod events;
/// Relief d'obrain publié par this-rs (introspection + publication REST).
///
/// Gated behind `obrain` : sans le moteur, il n'y a pas de relief à décrire.
#[cfg(feature = "obrain")]
pub mod graph;
pub mod links;
/// Couche objets (blobs S3/MinIO/local) préfixée par tenant.
#[cfg(feature = "objects")]
pub mod objects;
pub mod server;
pub mod storage;
pub mod ui;

/// Re-exports of commonly used types and traits
pub mod prelude {
    // === Core Traits ===
    pub use crate::core::{
        auth::{
            AuthContext, AuthPolicy, AuthProvider, AuthResolver, AuthResolverRegistry, FnResolver,
            NoAuthProvider,
        },
        entity::{Data, Entity, Link},
        field::{FieldFormat, FieldValue},
        link::{LinkAuthConfig, LinkDefinition, LinkEntity},
        module::{EntityCreator, EntityFetcher, Module},
        pluralize::Pluralizer,
        query::{PaginatedResponse, PaginationMeta, QueryParams},
        service::{DataService, LinkService},
        store::QueryableStore,
        validation::{EntityValidationConfig, Validated},
    };

    // === Macros ===
    pub use crate::{
        add_filters_for_field, add_validators_for_field, data_fields, entity_fields,
        impl_data_entity, impl_data_entity_validated, impl_link_entity, link_fields,
    };

    // === Link Handlers ===
    pub use crate::links::{
        handlers::{
            AppState, create_link, delete_link, get_link, list_available_links, list_links,
            update_link,
        },
        registry::{LinkDirection, LinkRouteRegistry, RouteInfo},
    };

    // === Storage ===
    #[cfg(feature = "dynamodb")]
    pub use crate::storage::{DynamoDBDataService, DynamoDBLinkService};
    pub use crate::storage::{InMemoryDataService, InMemoryLinkService};
    #[cfg(feature = "lmdb")]
    pub use crate::storage::{LmdbDataService, LmdbLinkService};
    #[cfg(feature = "mongodb_backend")]
    pub use crate::storage::{MongoDataService, MongoLinkService};
    #[cfg(feature = "mysql")]
    pub use crate::storage::{MysqlDataService, MysqlLinkService};
    #[cfg(feature = "neo4j")]
    pub use crate::storage::{Neo4jDataService, Neo4jLinkService};
    #[cfg(feature = "postgres")]
    pub use crate::storage::{PostgresDataService, PostgresLinkService};
    #[cfg(feature = "scylladb")]
    pub use crate::storage::{ScyllaDataService, ScyllaLinkService};

    // === Config ===
    pub use crate::config::{
        EntityAuthConfig, EntityConfig, EventsConfig, LinksConfig, SinkConfig, SinkType,
        ValidationRule,
    };

    // === Server ===
    pub use crate::server::{EntityDescriptor, EntityRegistry, ServerBuilder};

    // === External dependencies ===
    pub use anyhow::Result;
    pub use async_trait::async_trait;
    pub use chrono::{DateTime, Utc};
    pub use serde::{Deserialize, Serialize};
    pub use uuid::Uuid;

    // === Axum ===
    pub use axum::{
        Router,
        extract::{Path, State},
        http::HeaderMap,
        routing::{delete, get, post, put},
    };
}
