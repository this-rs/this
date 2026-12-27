//! Link-specific mutations for GraphQL
//!
//! After each successful link mutation, events are published to the EventBus
//! (if configured) for real-time notification to all protocol subscribers.

use anyhow::{Result, bail};
use graphql_parser::query::Field;
use serde_json::{Value, json};
use std::sync::Arc;
use uuid::Uuid;

use super::field_resolver;
use super::utils;
use crate::core::link::{LinkDefinition, LinkEntity};
use crate::descriptor::Operation;
use crate::server::exposure::guard::SurfaceGuard;
use crate::server::host::ServerHost;

/// Create a link between two existing entities
pub async fn create_link_mutation(
    host: &Arc<ServerHost>,
    guard: &SurfaceGuard,
    field: &Field<'_, String>,
) -> Result<Value> {
    // Get arguments
    let source_id = utils::get_string_arg(field, "sourceId")
        .ok_or_else(|| anyhow::anyhow!("Missing required argument 'sourceId'"))?;
    let target_id = utils::get_string_arg(field, "targetId")
        .ok_or_else(|| anyhow::anyhow!("Missing required argument 'targetId'"))?;
    let link_type = utils::get_string_arg(field, "linkType")
        .ok_or_else(|| anyhow::anyhow!("Missing required argument 'linkType'"))?;

    let source_uuid = Uuid::parse_str(&source_id)?;
    let target_uuid = Uuid::parse_str(&target_id)?;

    // Get optional metadata
    let metadata = utils::get_json_arg(field, "metadata");

    guard
        .check_link(Some(&link_type), None, None, None, Operation::CreateLink)
        .map_err(anyhow::Error::new)?;

    // Create the link
    let link_entity = LinkEntity::new(link_type, source_uuid, target_uuid, metadata);
    let created_link = host.link_service.create(link_entity).await?;

    // Return the created link as JSON
    Ok(json!({
        "id": created_link.id.to_string(),
        "sourceId": created_link.source_id.to_string(),
        "targetId": created_link.target_id.to_string(),
        "linkType": created_link.link_type,
        "metadata": created_link.metadata,
        "createdAt": created_link.created_at.to_rfc3339(),
    }))
}

/// Delete a link by ID
pub async fn delete_link_mutation(
    host: &Arc<ServerHost>,
    guard: &SurfaceGuard,
    field: &Field<'_, String>,
) -> Result<Value> {
    let link_id = utils::get_string_arg(field, "id")
        .ok_or_else(|| anyhow::anyhow!("Missing required argument 'id'"))?;
    let uuid = Uuid::parse_str(&link_id)?;

    // Fetch link details before deleting (for event payload)
    let link = host.link_service.get(&uuid).await?;
    // Judged on the stored link type (unknown id: every declaration, strictest).
    guard
        .check_link(
            link.as_ref().map(|l| l.link_type.as_str()),
            None,
            None,
            None,
            Operation::DeleteLink,
        )
        .map_err(anyhow::Error::new)?;

    host.link_service.delete(&uuid).await?;

    Ok(Value::Bool(true))
}

/// Create an entity and link it to another entity (e.g., createInvoiceForOrder)
pub async fn create_and_link_mutation(
    host: &Arc<ServerHost>,
    guard: &SurfaceGuard,
    field: &Field<'_, String>,
) -> Result<Value> {
    let field_name = field.name.as_str();

    // createInvoiceForOrder -> (invoice, order), from the declared links (schema_generator
    // emits `create{Target}For{Source}` for each `LinkDefinition`).
    let (entity_type, parent_type) =
        utils::typed_link_operands(&host.config.links, field_name, "create", "For")
            .ok_or_else(|| anyhow::anyhow!("Invalid createAndLink mutation: {field_name}"))?;

    // Get arguments
    let parent_id = utils::get_string_arg(field, "parentId")
        .ok_or_else(|| anyhow::anyhow!("Missing required argument 'parentId'"))?;
    let data = utils::get_json_arg(field, "data")
        .ok_or_else(|| anyhow::anyhow!("Missing required argument 'data'"))?;
    let link_type = utils::get_string_arg(field, "linkType");

    let parent_uuid = Uuid::parse_str(&parent_id)?;

    // Creating a linked entity = `create` on the new entity AND `create_link` on
    // the link anchored on the parent (both judged BEFORE anything is written).
    let creator = guard
        .creator(host, &entity_type, Operation::Create, None)
        .map_err(anyhow::Error::new)?;
    guard
        .check_link(
            link_type.as_deref(),
            Some(&parent_type),
            Some(&entity_type),
            Some(&parent_type),
            Operation::CreateLink,
        )
        .map_err(anyhow::Error::new)?;

    // Create the entity
    {
        let created = creator.create_from_json(data).await?;

        // Extract the new entity's ID
        let entity_id = created
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Created entity missing id field"))?;
        let entity_uuid = Uuid::parse_str(entity_id)?;

        // Find the appropriate link type from config
        let actual_link_type = if let Some(lt) = link_type {
            lt
        } else {
            // Try to find link type from config
            utils::find_link_type(
                &host.catalog().links_config.links,
                &parent_type,
                &entity_type,
            )?
        };

        // Create the link
        let link_entity = LinkEntity::new(actual_link_type, parent_uuid, entity_uuid, None);
        // `LinkEvent::Created` is published by the host's `EventedLinkService`.
        host.link_service.create(link_entity).await?;

        // Resolve sub-fields for the created entity
        let resolved = field_resolver::resolve_entity_fields(
            host,
            guard,
            created,
            &field.selection_set.items,
            &entity_type,
        )
        .await?;

        Ok(resolved)
    }
}

/// What a typed link mutation is about: the declared link, and its two ends in the
/// direction it was declared with. `sourceId` is the entity the mutation names first and
/// `targetId` the one it names second, which for the published names is the other way round.
struct TypedLink {
    definition: LinkDefinition,
    source: Uuid,
    target: Uuid,
}

impl TypedLink {
    fn read(
        host: &ServerHost,
        field: &Field<'_, String>,
        prefix: &str,
        infix: &str,
    ) -> Result<Self> {
        let name = field.name.as_str();
        let id = |arg: &str| -> Result<Uuid> {
            let text = utils::get_string_arg(field, arg)
                .ok_or_else(|| anyhow::anyhow!("Missing required argument '{arg}'"))?;
            Ok(Uuid::parse_str(&text)?)
        };
        let (first, second) = (id("sourceId")?, id("targetId")?);
        let kind = utils::get_string_arg(field, "linkType");
        let catalog = host.catalog();
        let links = &catalog.links_config.links;
        let found = utils::typed_link(links, name, prefix, infix, kind.as_deref());
        let Some((definition, from_source)) = found else {
            match kind {
                Some(kind) => bail!("No declared link '{kind}' for the mutation {name}"),
                None => bail!("No declared link for the mutation {name}"),
            }
        };
        let (source, target) = match from_source {
            true => (first, second),
            false => (second, first),
        };
        Ok(Self {
            definition: definition.clone(),
            source,
            target,
        })
    }

    /// The policy of the link itself decides.
    fn judge(&self, guard: &SurfaceGuard, operation: Operation) -> Result<()> {
        let link = &self.definition;
        guard
            .check_link(
                Some(&link.link_type),
                Some(&link.source_type),
                Some(&link.target_type),
                Some(&link.source_type),
                operation,
            )
            .map_err(anyhow::Error::new)
    }
}

/// Link two existing entities (e.g., linkInvoiceToOrder)
pub async fn link_entities_mutation(
    host: &Arc<ServerHost>,
    guard: &SurfaceGuard,
    field: &Field<'_, String>,
) -> Result<Value> {
    let link = TypedLink::read(host, field, "link", "To")?;
    link.judge(guard, Operation::CreateLink)?;

    // Get optional metadata
    let metadata = utils::get_json_arg(field, "metadata");

    // Create the link
    let kind = link.definition.link_type;
    let link_entity = LinkEntity::new(kind, link.source, link.target, metadata);
    let created_link = host.link_service.create(link_entity).await?;

    // Return the created link
    Ok(json!({
        "id": created_link.id.to_string(),
        "sourceId": created_link.source_id.to_string(),
        "targetId": created_link.target_id.to_string(),
        "linkType": created_link.link_type,
        "metadata": created_link.metadata,
        "createdAt": created_link.created_at.to_rfc3339(),
    }))
}

/// Unlink two entities (e.g., unlinkInvoiceFromOrder)
pub async fn unlink_entities_mutation(
    host: &Arc<ServerHost>,
    guard: &SurfaceGuard,
    field: &Field<'_, String>,
) -> Result<Value> {
    let link = TypedLink::read(host, field, "unlink", "From")?;
    link.judge(guard, Operation::DeleteLink)?;

    // Find and delete the link
    let definition = &link.definition;
    let (kind, target_type) = (&definition.link_type, &definition.target_type);
    let links = host
        .link_service
        .find_by_source(&link.source, Some(kind), Some(target_type))
        .await?;
    let Some(found) = links.iter().find(|l| l.target_id == link.target) else {
        return Ok(Value::Bool(false));
    };
    host.link_service.delete(&found.id).await?;
    Ok(Value::Bool(true))
}

#[cfg(test)]
#[cfg(feature = "graphql")]
mod tests {
    use super::super::core::GraphQLExecutor;
    use crate::config::{EntityAuthConfig, EntityConfig, LinksConfig};
    use crate::core::link::{LinkDefinition, LinkEntity};
    use crate::core::service::LinkService;
    use crate::core::{EntityCreator, EntityFetcher};
    use crate::server::entity_registry::{EntityDescriptor, EntityRegistry};
    use crate::server::host::ServerHost;
    use crate::storage::in_memory::InMemoryLinkService;
    use async_trait::async_trait;
    use axum::Router;
    use serde_json::{Value, json};
    use std::collections::HashMap;
    use std::sync::Arc;
    use uuid::Uuid;

    // -----------------------------------------------------------------------
    // Mock infrastructure
    // -----------------------------------------------------------------------

    struct MockFetcher;

    #[async_trait]
    impl EntityFetcher for MockFetcher {
        async fn fetch_as_json(&self, _entity_id: &Uuid) -> anyhow::Result<Value> {
            Ok(json!({}))
        }
    }

    struct MockCreator;

    #[async_trait]
    impl EntityCreator for MockCreator {
        async fn create_from_json(&self, mut data: Value) -> anyhow::Result<Value> {
            let id = Uuid::new_v4();
            if let Some(obj) = data.as_object_mut() {
                obj.insert("id".to_string(), json!(id.to_string()));
            }
            Ok(data)
        }

        async fn update_from_json(
            &self,
            entity_id: &Uuid,
            mut data: Value,
        ) -> anyhow::Result<Value> {
            if let Some(obj) = data.as_object_mut() {
                obj.insert("id".to_string(), json!(entity_id.to_string()));
            }
            Ok(data)
        }

        async fn delete(&self, _entity_id: &Uuid) -> anyhow::Result<()> {
            Ok(())
        }
    }

    struct StubDescriptor {
        entity_type: String,
        plural: String,
    }

    impl StubDescriptor {
        fn new(singular: &str, plural: &str) -> Self {
            Self {
                entity_type: singular.to_string(),
                plural: plural.to_string(),
            }
        }
    }

    impl EntityDescriptor for StubDescriptor {
        fn entity_type(&self) -> &str {
            &self.entity_type
        }
        fn plural(&self) -> &str {
            &self.plural
        }
        fn build_routes(&self) -> Router {
            Router::new()
        }
    }

    fn build_test_host_with_link_service(
        link_service: Arc<InMemoryLinkService>,
    ) -> Arc<ServerHost> {
        let config = LinksConfig {
            entities: vec![
                EntityConfig {
                    singular: "order".to_string(),
                    plural: "orders".to_string(),
                    auth: EntityAuthConfig::default(),
                },
                EntityConfig {
                    singular: "invoice".to_string(),
                    plural: "invoices".to_string(),
                    auth: EntityAuthConfig::default(),
                },
            ],
            links: vec![LinkDefinition {
                link_type: "has_invoice".to_string(),
                source_type: "order".to_string(),
                target_type: "invoice".to_string(),
                forward_route_name: "invoices".to_string(),
                reverse_route_name: "order".to_string(),
                description: None,
                required_fields: None,
                auth: None,
            }],
            validation_rules: None,
            events: None,
            sinks: None,
            auth: None,
        };

        let mut registry = EntityRegistry::new();
        registry.register(Box::new(StubDescriptor::new("order", "orders")));
        registry.register(Box::new(StubDescriptor::new("invoice", "invoices")));

        let mut fetchers: HashMap<String, Arc<dyn EntityFetcher>> = HashMap::new();
        fetchers.insert("order".to_string(), Arc::new(MockFetcher));
        fetchers.insert("invoice".to_string(), Arc::new(MockFetcher));

        let mut creators: HashMap<String, Arc<dyn EntityCreator>> = HashMap::new();
        creators.insert("order".to_string(), Arc::new(MockCreator));
        creators.insert("invoice".to_string(), Arc::new(MockCreator));

        Arc::new(
            ServerHost::from_builder_components(link_service, config, registry, fetchers, creators)
                .expect("should build test host"),
        )
    }

    fn default_host() -> (Arc<ServerHost>, Arc<InMemoryLinkService>) {
        let link_service = Arc::new(InMemoryLinkService::new());
        let host = build_test_host_with_link_service(link_service.clone());
        (host, link_service)
    }

    // -----------------------------------------------------------------------
    // create_link_mutation tests (via executor)
    // -----------------------------------------------------------------------

    #[tokio::test]
    async fn test_create_link_mutation_success() {
        let (host, _) = default_host();
        let executor = GraphQLExecutor::new(host).await;
        let source_id = Uuid::new_v4();
        let target_id = Uuid::new_v4();

        let query = format!(
            r#"mutation {{ createLink(sourceId: "{}", targetId: "{}", linkType: "has_invoice") {{ id }} }}"#,
            source_id, target_id
        );
        let result = executor
            .execute(&query, None)
            .await
            .expect("should create link");

        let link_result = result
            .get("data")
            .and_then(|d| d.get("createLink"))
            .expect("should have createLink");
        assert!(link_result.get("id").is_some(), "should have id");
    }

    #[tokio::test]
    async fn test_create_link_mutation_missing_source_id() {
        let (host, _) = default_host();
        let executor = GraphQLExecutor::new(host).await;
        let target_id = Uuid::new_v4();

        let query = format!(
            r#"mutation {{ createLink(targetId: "{}", linkType: "has_invoice") {{ id }} }}"#,
            target_id
        );
        let result = executor.execute(&query, None).await;
        assert!(result.is_err(), "missing sourceId should error");
        let err_msg = result.expect_err("error").to_string();
        assert!(
            err_msg.contains("sourceId"),
            "should mention sourceId: {}",
            err_msg
        );
    }

    #[tokio::test]
    async fn test_create_link_mutation_missing_link_type() {
        let (host, _) = default_host();
        let executor = GraphQLExecutor::new(host).await;
        let source_id = Uuid::new_v4();
        let target_id = Uuid::new_v4();

        let query = format!(
            r#"mutation {{ createLink(sourceId: "{}", targetId: "{}") {{ id }} }}"#,
            source_id, target_id
        );
        let result = executor.execute(&query, None).await;
        assert!(result.is_err(), "missing linkType should error");
        let err_msg = result.expect_err("error").to_string();
        assert!(
            err_msg.contains("linkType"),
            "should mention linkType: {}",
            err_msg
        );
    }

    // -----------------------------------------------------------------------
    // delete_link_mutation tests
    // -----------------------------------------------------------------------

    #[tokio::test]
    async fn test_delete_link_mutation_direct_call() {
        // Direct call on a manually constructed Field (the executor routing of
        // `deleteLink` is covered by `graphql_delete_link_is_routed_and_guarded`).
        use super::delete_link_mutation;
        use graphql_parser::Pos;
        use graphql_parser::query::{SelectionSet, Value as GqlValue};

        let (host, link_service) = default_host();

        // Create a link first
        let link = LinkEntity::new("has_invoice", Uuid::new_v4(), Uuid::new_v4(), None);
        let created = link_service.create(link).await.expect("should create link");

        let pos = Pos { line: 1, column: 1 };
        let field = graphql_parser::query::Field {
            position: pos,
            alias: None,
            name: "deleteLink".to_string(),
            arguments: vec![("id".to_string(), GqlValue::String(created.id.to_string()))],
            directives: vec![],
            selection_set: SelectionSet {
                span: (pos, pos),
                items: vec![],
            },
        };

        let result = delete_link_mutation(
            &host,
            &crate::server::exposure::guard::SurfaceGuard::unenforced(
                crate::core::auth::AuthContext::Anonymous,
            ),
            &field,
        )
        .await
        .expect("should delete link");
        assert_eq!(result, Value::Bool(true));
    }

    #[tokio::test]
    async fn test_delete_link_mutation_missing_id_direct_call() {
        use super::delete_link_mutation;
        use graphql_parser::Pos;
        use graphql_parser::query::SelectionSet;

        let (host, _) = default_host();

        let pos = Pos { line: 1, column: 1 };
        let field = graphql_parser::query::Field {
            position: pos,
            alias: None,
            name: "deleteLink".to_string(),
            arguments: vec![],
            directives: vec![],
            selection_set: SelectionSet {
                span: (pos, pos),
                items: vec![],
            },
        };

        let result = delete_link_mutation(
            &host,
            &crate::server::exposure::guard::SurfaceGuard::unenforced(
                crate::core::auth::AuthContext::Anonymous,
            ),
            &field,
        )
        .await;
        assert!(result.is_err(), "missing id should error");
    }

    // -----------------------------------------------------------------------
    // create_and_link_mutation tests
    // -----------------------------------------------------------------------

    #[tokio::test]
    async fn test_create_and_link_mutation_success() {
        let (host, link_service) = default_host();
        let executor = GraphQLExecutor::new(host).await;
        let parent_id = Uuid::new_v4();

        let query = format!(
            r#"mutation {{ createInvoiceForOrder(parentId: "{}", data: {{amount: 100}}) {{ id }} }}"#,
            parent_id
        );
        let result = executor
            .execute(&query, None)
            .await
            .expect("should create and link");

        let created = result
            .get("data")
            .and_then(|d| d.get("createInvoiceForOrder"))
            .expect("should have createInvoiceForOrder");
        assert!(created.get("id").is_some(), "created entity should have id");

        // Verify the link was created
        let links = link_service
            .find_by_source(&parent_id, Some("has_invoice"), None)
            .await
            .expect("should find links");
        assert_eq!(links.len(), 1, "should have one link from parent");
    }

    #[tokio::test]
    async fn test_create_and_link_mutation_missing_parent_id() {
        let (host, _) = default_host();
        let executor = GraphQLExecutor::new(host).await;

        let result = executor
            .execute(
                r#"mutation { createInvoiceForOrder(data: {amount: 100}) { id } }"#,
                None,
            )
            .await;
        assert!(result.is_err(), "missing parentId should error");
        let err_msg = result.expect_err("error").to_string();
        assert!(
            err_msg.contains("parentId"),
            "should mention parentId: {}",
            err_msg
        );
    }

    #[tokio::test]
    async fn test_create_and_link_mutation_missing_data() {
        let (host, _) = default_host();
        let executor = GraphQLExecutor::new(host).await;
        let parent_id = Uuid::new_v4();

        let query = format!(
            r#"mutation {{ createInvoiceForOrder(parentId: "{}") {{ id }} }}"#,
            parent_id
        );
        let result = executor.execute(&query, None).await;
        assert!(result.is_err(), "missing data should error");
    }

    #[tokio::test]
    async fn test_create_and_link_mutation_unknown_entity_type() {
        let (host, _) = default_host();
        let executor = GraphQLExecutor::new(host).await;
        let parent_id = Uuid::new_v4();

        let query = format!(
            r#"mutation {{ createWidgetForGadget(parentId: "{}", data: {{name: "w"}}) {{ id }} }}"#,
            parent_id
        );
        let result = executor.execute(&query, None).await;
        assert!(result.is_err(), "unknown entity type should error");
    }

    #[tokio::test]
    async fn test_create_and_link_mutation_with_explicit_link_type() {
        let (host, link_service) = default_host();
        let executor = GraphQLExecutor::new(host).await;
        let parent_id = Uuid::new_v4();

        let query = format!(
            r#"mutation {{ createInvoiceForOrder(parentId: "{}", data: {{amount: 200}}, linkType: "has_invoice") {{ id }} }}"#,
            parent_id
        );
        let result = executor
            .execute(&query, None)
            .await
            .expect("should succeed with explicit linkType");

        let created = result
            .get("data")
            .and_then(|d| d.get("createInvoiceForOrder"))
            .expect("should have result");
        assert!(created.get("id").is_some());

        let links = link_service
            .find_by_source(&parent_id, Some("has_invoice"), None)
            .await
            .expect("should find links");
        assert_eq!(links.len(), 1);
    }

    // -----------------------------------------------------------------------
    // link_entities_mutation tests
    // -----------------------------------------------------------------------

    #[tokio::test]
    async fn test_link_entities_mutation_success() {
        let (host, link_service) = default_host();
        let executor = GraphQLExecutor::new(host).await;
        let source_id = Uuid::new_v4();
        let target_id = Uuid::new_v4();

        // linkOrderToInvoice -> source_type="order", target_type="invoice" -> matches config
        let query = format!(
            r#"mutation {{ linkOrderToInvoice(sourceId: "{}", targetId: "{}") {{ id }} }}"#,
            source_id, target_id
        );
        let result = executor
            .execute(&query, None)
            .await
            .expect("should link entities");

        let link_result = result
            .get("data")
            .and_then(|d| d.get("linkOrderToInvoice"))
            .expect("should have result");
        assert!(link_result.get("id").is_some(), "link should have id");

        // Verify link in storage
        let links = link_service
            .find_by_source(&source_id, Some("has_invoice"), None)
            .await
            .expect("should find links");
        assert_eq!(links.len(), 1);
    }

    #[tokio::test]
    async fn test_link_entities_mutation_missing_source_id() {
        let (host, _) = default_host();
        let executor = GraphQLExecutor::new(host).await;
        let target_id = Uuid::new_v4();

        let query = format!(
            r#"mutation {{ linkOrderToInvoice(targetId: "{}") {{ id }} }}"#,
            target_id
        );
        let result = executor.execute(&query, None).await;
        assert!(result.is_err(), "missing sourceId should error");
    }

    #[tokio::test]
    async fn test_link_entities_mutation_with_explicit_link_type() {
        let (host, _) = default_host();
        let executor = GraphQLExecutor::new(host).await;
        let source_id = Uuid::new_v4();
        let target_id = Uuid::new_v4();

        let query = format!(
            r#"mutation {{ linkOrderToInvoice(sourceId: "{}", targetId: "{}", linkType: "has_invoice") {{ id }} }}"#,
            source_id, target_id
        );
        let result = executor
            .execute(&query, None)
            .await
            .expect("should succeed with explicit linkType");

        let link_result = result
            .get("data")
            .and_then(|d| d.get("linkOrderToInvoice"))
            .expect("should have result");
        assert!(link_result.get("id").is_some());
    }

    // -----------------------------------------------------------------------
    // The typed mutations, by the names the schema publishes
    // -----------------------------------------------------------------------

    /// A host whose links are given: `(link type, source, target)`, creating and deleting
    /// them kept for `role:doctor`.
    fn host_of(links: &[(&str, &str, &str)]) -> (Arc<ServerHost>, Arc<InMemoryLinkService>) {
        use crate::core::link::LinkAuthConfig;
        let mut entities: Vec<&str> = links.iter().flat_map(|(_, s, t)| [*s, *t]).collect();
        entities.sort_unstable();
        entities.dedup();
        let config = LinksConfig {
            entities: entities
                .iter()
                .map(|e| EntityConfig {
                    singular: e.to_string(),
                    plural: format!("{e}s"),
                    auth: EntityAuthConfig::default(),
                })
                .collect(),
            links: links
                .iter()
                .map(|(kind, source, target)| LinkDefinition {
                    link_type: kind.to_string(),
                    source_type: source.to_string(),
                    target_type: target.to_string(),
                    forward_route_name: format!("{kind}-of"),
                    reverse_route_name: format!("{kind}-by"),
                    description: None,
                    required_fields: None,
                    auth: Some(LinkAuthConfig {
                        create: "role:doctor".into(),
                        delete: "role:doctor".into(),
                        ..Default::default()
                    }),
                })
                .collect(),
            validation_rules: None,
            events: None,
            sinks: None,
            auth: None,
        };
        let mut registry = EntityRegistry::new();
        for e in entities {
            registry.register(Box::new(StubDescriptor::new(e, &format!("{e}s"))));
        }
        let store = Arc::new(InMemoryLinkService::new());
        let (fetchers, creators) = (HashMap::new(), HashMap::new());
        let host = ServerHost::from_builder_components(
            store.clone(),
            config,
            registry,
            fetchers,
            creators,
        );
        (Arc::new(host.expect("host")), store)
    }

    async fn run(host: &Arc<ServerHost>, name: &str, args: &str) -> anyhow::Result<Value> {
        let fields = if name.starts_with("un") { "" } else { "{ id }" };
        let query = format!("mutation {{ {name}({args}) {fields} }}");
        let answer = GraphQLExecutor::new(host.clone()).await;
        Ok(answer.execute(&query, None).await?["data"][name].clone())
    }

    /// `sourceId` is the entity named first, `targetId` the one named second (GRAPHQL.md).
    /// The link keeps the direction it was declared with.
    #[tokio::test]
    async fn the_published_link_mutation_makes_the_declared_link() {
        for explicit in ["", r#", linkType: "has_diagnosis""#] {
            let (host, store) = host_of(&[("has_diagnosis", "patient", "diagnosis")]);
            let (patient, diagnosis) = (Uuid::new_v4(), Uuid::new_v4());
            let ids = format!(r#"sourceId: "{diagnosis}", targetId: "{patient}"{explicit}"#);

            let made = run(&host, "linkDiagnosisToPatient", &ids).await.unwrap();
            assert!(made["id"].is_string(), "{made}");
            let links = store.list().await.unwrap();
            assert_eq!(links.len(), 1);
            assert_eq!(links[0].link_type, "has_diagnosis");
            assert_eq!(
                (links[0].source_id, links[0].target_id),
                (patient, diagnosis)
            );

            let gone = run(&host, "unlinkDiagnosisFromPatient", &ids)
                .await
                .unwrap();
            assert_eq!(gone, Value::Bool(true));
            assert!(store.list().await.unwrap().is_empty());
        }
    }

    /// Every mutation the schema publishes for a link is one the executor runs, whatever the
    /// names of its entities hold.
    #[tokio::test]
    async fn names_that_hold_to_or_from_are_read_whole() {
        let links = [
            ("grants", "token", "tool"),
            ("listed", "form", "from_address"),
        ];
        for (kind, link, unlink) in [
            ("grants", "linkToolToToken", "unlinkToolFromToken"),
            (
                "listed",
                "linkFromAddressToForm",
                "unlinkFromAddressFromForm",
            ),
        ] {
            let (host, store) = host_of(&links);
            let sdl = crate::server::exposure::graphql::schema_generator::SchemaGenerator::new(
                host.clone(),
            )
            .generate_sdl()
            .await;
            assert!(sdl.contains(&format!("  {link}(")), "{sdl}");
            assert!(sdl.contains(&format!("  {unlink}(")));
            let ids = format!(
                r#"sourceId: "{}", targetId: "{}""#,
                Uuid::new_v4(),
                Uuid::new_v4()
            );
            run(&host, link, &ids).await.expect(link);
            assert_eq!(store.list().await.unwrap()[0].link_type, kind);
            assert_eq!(run(&host, unlink, &ids).await.unwrap(), true);
        }
    }

    /// Between two of a kind the first id stays the source, as before.
    #[tokio::test]
    async fn a_link_between_two_of_a_kind_starts_from_the_first_id() {
        let (host, store) = host_of(&[("friend", "user", "user")]);
        let (ann, bob) = (Uuid::new_v4(), Uuid::new_v4());
        let ids = format!(r#"sourceId: "{ann}", targetId: "{bob}""#);
        run(&host, "linkUserToUser", &ids).await.unwrap();
        let link = store.list().await.unwrap().remove(0);
        assert_eq!((link.source_id, link.target_id), (ann, bob));
    }

    /// A link type that does not join the two entities named is refused, not stored.
    #[tokio::test]
    async fn a_link_type_of_another_pair_is_refused() {
        let (host, store) = host_of(&[
            ("has_diagnosis", "patient", "diagnosis"),
            ("treats", "drug", "diagnosis"),
        ]);
        let ids = format!(
            r#"sourceId: "{}", targetId: "{}", linkType: "treats""#,
            Uuid::new_v4(),
            Uuid::new_v4()
        );
        assert!(run(&host, "linkDiagnosisToPatient", &ids).await.is_err());
        assert!(store.list().await.unwrap().is_empty());
    }

    /// The policy of the link decides, under the published name too: read the wrong way
    /// round, the link was no declared one, and the policy of the entity answered instead.
    #[tokio::test]
    async fn the_policy_of_the_link_decides() {
        use crate::core::auth::AuthContext;
        use crate::server::exposure::guard::SurfaceGuard;
        let (host, store) = host_of(&[("has_diagnosis", "patient", "diagnosis")]);
        let ids = format!(
            r#"sourceId: "{}", targetId: "{}", linkType: "has_diagnosis""#,
            Uuid::new_v4(),
            Uuid::new_v4()
        );
        for (role, passes) in [("nurse", false), ("doctor", true)] {
            let who = AuthContext::User {
                user_id: Uuid::new_v4(),
                tenant_id: Uuid::new_v4(),
                roles: vec![role.into()],
                scopes: Vec::new(),
            };
            let guard = SurfaceGuard::for_host(&host, who, "GraphQL");
            let executor = GraphQLExecutor::new(host.clone()).await.with_guard(guard);
            for name in ["linkDiagnosisToPatient", "unlinkDiagnosisFromPatient"] {
                let fields = if name.starts_with("un") { "" } else { "{ id }" };
                let query = format!("mutation {{ {name}({ids}) {fields} }}");
                let answer = executor.execute(&query, None).await;
                assert_eq!(answer.is_ok(), passes, "{role} {name}: {answer:?}");
            }
        }
        assert!(store.list().await.unwrap().is_empty());
    }

    // -----------------------------------------------------------------------
    // unlink_entities_mutation tests
    // -----------------------------------------------------------------------

    #[tokio::test]
    async fn test_unlink_entities_mutation_found_and_deleted() {
        let (host, link_service) = default_host();
        let executor = GraphQLExecutor::new(host).await;
        let source_id = Uuid::new_v4();
        let target_id = Uuid::new_v4();

        // Create a link first
        let link = LinkEntity::new("has_invoice", source_id, target_id, None);
        link_service.create(link).await.expect("should create link");

        // unlinkOrderFromInvoice -> source_type="order", target_type="invoice"
        // find_link_type("order", "invoice") -> "has_invoice"
        // find_by_source(source_id, "has_invoice", "invoice")
        let query = format!(
            r#"mutation {{ unlinkOrderFromInvoice(sourceId: "{}", targetId: "{}") }}"#,
            source_id, target_id
        );
        let result = executor
            .execute(&query, None)
            .await
            .expect("should succeed");

        let unlink_result = result
            .get("data")
            .and_then(|d| d.get("unlinkOrderFromInvoice"))
            .expect("should have result");
        assert_eq!(
            *unlink_result,
            Value::Bool(true),
            "should return true when link found and deleted"
        );
    }

    #[tokio::test]
    async fn test_unlink_entities_mutation_no_link_found() {
        let (host, _) = default_host();
        let executor = GraphQLExecutor::new(host).await;
        let source_id = Uuid::new_v4();
        let target_id = Uuid::new_v4();

        let query = format!(
            r#"mutation {{ unlinkOrderFromInvoice(sourceId: "{}", targetId: "{}") }}"#,
            source_id, target_id
        );
        let result = executor
            .execute(&query, None)
            .await
            .expect("should succeed even without link");

        let unlink_result = result
            .get("data")
            .and_then(|d| d.get("unlinkOrderFromInvoice"))
            .expect("should have result");
        assert_eq!(
            *unlink_result,
            Value::Bool(false),
            "should return false when no link found"
        );
    }

    #[tokio::test]
    async fn test_unlink_entities_mutation_missing_source_id() {
        let (host, _) = default_host();
        let executor = GraphQLExecutor::new(host).await;
        let target_id = Uuid::new_v4();

        let query = format!(
            r#"mutation {{ unlinkOrderFromInvoice(targetId: "{}") }}"#,
            target_id
        );
        let result = executor.execute(&query, None).await;
        assert!(result.is_err(), "missing sourceId should error");
    }

    #[tokio::test]
    async fn test_unlink_entities_mutation_missing_target_id() {
        let (host, _) = default_host();
        let executor = GraphQLExecutor::new(host).await;
        let source_id = Uuid::new_v4();

        let query = format!(
            r#"mutation {{ unlinkOrderFromInvoice(sourceId: "{}") }}"#,
            source_id
        );
        let result = executor.execute(&query, None).await;
        assert!(result.is_err(), "missing targetId should error");
    }

    // -----------------------------------------------------------------------
    // Tests with EventBus configured (cover event publishing paths)
    // -----------------------------------------------------------------------

    fn build_host_with_event_bus(link_service: Arc<InMemoryLinkService>) -> Arc<ServerHost> {
        use crate::core::events::EventBus;

        let config = LinksConfig {
            entities: vec![
                EntityConfig {
                    singular: "order".to_string(),
                    plural: "orders".to_string(),
                    auth: EntityAuthConfig::default(),
                },
                EntityConfig {
                    singular: "invoice".to_string(),
                    plural: "invoices".to_string(),
                    auth: EntityAuthConfig::default(),
                },
            ],
            links: vec![LinkDefinition {
                link_type: "has_invoice".to_string(),
                source_type: "order".to_string(),
                target_type: "invoice".to_string(),
                forward_route_name: "invoices".to_string(),
                reverse_route_name: "order".to_string(),
                description: None,
                required_fields: None,
                auth: None,
            }],
            validation_rules: None,
            events: None,
            sinks: None,
            auth: None,
        };

        let mut registry = EntityRegistry::new();
        registry.register(Box::new(StubDescriptor::new("order", "orders")));
        registry.register(Box::new(StubDescriptor::new("invoice", "invoices")));

        let mut fetchers: HashMap<String, Arc<dyn EntityFetcher>> = HashMap::new();
        fetchers.insert("order".to_string(), Arc::new(MockFetcher));
        fetchers.insert("invoice".to_string(), Arc::new(MockFetcher));

        let mut creators: HashMap<String, Arc<dyn EntityCreator>> = HashMap::new();
        creators.insert("order".to_string(), Arc::new(MockCreator));
        creators.insert("invoice".to_string(), Arc::new(MockCreator));

        Arc::new(
            ServerHost::from_builder_components(link_service, config, registry, fetchers, creators)
                .expect("should build test host")
                .with_event_bus(EventBus::new(256)),
        )
    }

    fn host_with_event_bus() -> (Arc<ServerHost>, Arc<InMemoryLinkService>) {
        let link_service = Arc::new(InMemoryLinkService::new());
        let host = build_host_with_event_bus(link_service.clone());
        (host, link_service)
    }

    #[tokio::test]
    async fn test_create_link_with_event_bus() {
        let (host, _) = host_with_event_bus();
        let executor = GraphQLExecutor::new(host).await;
        let source_id = Uuid::new_v4();
        let target_id = Uuid::new_v4();

        let query = format!(
            r#"mutation {{ createLink(sourceId: "{}", targetId: "{}", linkType: "has_invoice") {{ id }} }}"#,
            source_id, target_id
        );
        let result = executor
            .execute(&query, None)
            .await
            .expect("should create link with EventBus");

        let link_result = result
            .get("data")
            .and_then(|d| d.get("createLink"))
            .expect("should have createLink");
        assert!(link_result.get("id").is_some());
    }

    #[tokio::test]
    async fn test_delete_link_with_event_bus() {
        use super::delete_link_mutation;
        use graphql_parser::Pos;
        use graphql_parser::query::{SelectionSet, Value as GqlValue};

        let (host, link_service) = host_with_event_bus();

        let link = LinkEntity::new("has_invoice", Uuid::new_v4(), Uuid::new_v4(), None);
        let created = link_service.create(link).await.expect("should create link");

        let pos = Pos { line: 1, column: 1 };
        let field = graphql_parser::query::Field {
            position: pos,
            alias: None,
            name: "deleteLink".to_string(),
            arguments: vec![("id".to_string(), GqlValue::String(created.id.to_string()))],
            directives: vec![],
            selection_set: SelectionSet {
                span: (pos, pos),
                items: vec![],
            },
        };

        let result = delete_link_mutation(
            &host,
            &crate::server::exposure::guard::SurfaceGuard::unenforced(
                crate::core::auth::AuthContext::Anonymous,
            ),
            &field,
        )
        .await
        .expect("should delete link with EventBus");
        assert_eq!(result, Value::Bool(true));
    }

    #[tokio::test]
    async fn test_create_and_link_with_event_bus() {
        let (host, link_service) = host_with_event_bus();
        let executor = GraphQLExecutor::new(host).await;
        let parent_id = Uuid::new_v4();

        let query = format!(
            r#"mutation {{ createInvoiceForOrder(parentId: "{}", data: {{amount: 100}}) {{ id }} }}"#,
            parent_id
        );
        let result = executor
            .execute(&query, None)
            .await
            .expect("should create and link with EventBus");

        let created = result
            .get("data")
            .and_then(|d| d.get("createInvoiceForOrder"))
            .expect("should have result");
        assert!(created.get("id").is_some());

        let links = link_service
            .find_by_source(&parent_id, Some("has_invoice"), None)
            .await
            .expect("should find links");
        assert_eq!(links.len(), 1);
    }

    #[tokio::test]
    async fn test_link_entities_with_event_bus() {
        let (host, _) = host_with_event_bus();
        let executor = GraphQLExecutor::new(host).await;
        let source_id = Uuid::new_v4();
        let target_id = Uuid::new_v4();

        let query = format!(
            r#"mutation {{ linkOrderToInvoice(sourceId: "{}", targetId: "{}") {{ id }} }}"#,
            source_id, target_id
        );
        let result = executor
            .execute(&query, None)
            .await
            .expect("should link entities with EventBus");

        let link_result = result
            .get("data")
            .and_then(|d| d.get("linkOrderToInvoice"))
            .expect("should have result");
        assert!(link_result.get("id").is_some());
    }

    #[tokio::test]
    async fn test_unlink_entities_with_event_bus() {
        let (host, link_service) = host_with_event_bus();
        let executor = GraphQLExecutor::new(host).await;
        let source_id = Uuid::new_v4();
        let target_id = Uuid::new_v4();

        // Create a link first
        let link = LinkEntity::new("has_invoice", source_id, target_id, None);
        link_service.create(link).await.expect("should create link");

        let query = format!(
            r#"mutation {{ unlinkOrderFromInvoice(sourceId: "{}", targetId: "{}") }}"#,
            source_id, target_id
        );
        let result = executor
            .execute(&query, None)
            .await
            .expect("should unlink with EventBus");

        let unlink_result = result
            .get("data")
            .and_then(|d| d.get("unlinkOrderFromInvoice"))
            .expect("should have result");
        assert_eq!(*unlink_result, Value::Bool(true));
    }
}
