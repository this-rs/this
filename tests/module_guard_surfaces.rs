//! The module side of the double check, on a REAL host, over the network.
//!
//! One host built by `ServerBuilder` (module `billing` registered, its descriptor collected,
//! `with_module_guard(<one authority>)`), then served on REAL TCP sockets: REST (full layer
//! stack), GraphQL, gRPC and WebSocket. No `Authorization` is assembled by hand.
//!
//! For each surface, three outcomes of the same call, decided by two parties:
//!
//! | caller            | module `billing` | expected                                           |
//! |-------------------|------------------|----------------------------------------------------|
//! | holds the perm    | holds it         | passes                                             |
//! | holds the perm    | does NOT hold it | refused, named `this.auth.module_forbidden`        |
//! | does NOT hold it  | holds it         | refused as the CALLER (`this.auth.forbidden`)      |
//!
//! Entities (`Get invoice`) and links (`GetLink` / `DeleteLink` of `settles`) are both covered
//! where the code differs. Without a guard the behavior is unchanged (last test).
//!
//! The guard is keyed by module NAME (`ModulePermissionSource::module_allows(module, perm)`),
//! not by version, and nothing here admits a module at LOAD time: those are the module
//! runtime's (`admit_module`), not proved by this file.
//!
//! Run: `cargo test --features graphql,grpc,websocket --test module_guard_surfaces`.

#![cfg(all(feature = "graphql", feature = "grpc", feature = "websocket"))]

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use axum::Router;
use axum::http::HeaderMap;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use uuid::Uuid;

use this::config::{EntityAuthConfig, EntityConfig, LinksConfig};
use this::core::auth::{AuthContext, AuthProvider};
use this::core::events::{EntityEvent, FrameworkEvent, LinkEvent};
use this::core::link::{LinkDefinition, LinkEntity};
use this::core::module::Module;
use this::core::{EntityCreator, EntityFetcher};
use this::descriptor::perm::{ModuleGrants, ModulePermissionSource, permission_codes};
use this::descriptor::{EntityDesc, LinkDesc, ModuleDescriptor, Operation, PolicyExpr};
use this::server::RestExposure;
use this::server::builder::ServerBuilder;
use this::server::entity_registry::{EntityDescriptor, EntityRegistry};
use this::server::exposure::grpc::proto::entity_service_client::EntityServiceClient;
use this::server::exposure::grpc::proto::link_service_client::LinkServiceClient;
use this::server::exposure::grpc::proto::{DeleteLinkRequest, GetEntityRequest, GetLinkRequest};
use this::server::exposure::{GraphQLExposure, GrpcExposure, WebSocketExposure};
use this::server::host::ServerHost;
use this::storage::InMemoryLinkService;

const READ: &str = "billing.invoice.read";
const WRITE: &str = "billing.invoice.write";
const MODULE_FORBIDDEN: &str = permission_codes::MODULE_FORBIDDEN;
const CALLER_FORBIDDEN: &str = "this.auth.forbidden";

// ---------------------------------------------------------------------------
// The module under test: `billing`, declared ONCE (descriptor), served by REAL surfaces.
// ---------------------------------------------------------------------------

struct Store;

#[async_trait]
impl EntityFetcher for Store {
    async fn fetch_as_json(&self, id: &Uuid) -> anyhow::Result<Value> {
        Ok(json!({"id": id.to_string()}))
    }
    async fn list_as_json(&self, _: Option<i32>, _: Option<i32>) -> anyhow::Result<Vec<Value>> {
        Ok(vec![])
    }
}

#[async_trait]
impl EntityCreator for Store {
    async fn create_from_json(&self, mut v: Value) -> anyhow::Result<Value> {
        v["id"] = json!(Uuid::new_v4().to_string());
        Ok(v)
    }
    async fn update_from_json(&self, _: &Uuid, v: Value) -> anyhow::Result<Value> {
        Ok(v)
    }
    async fn delete(&self, _: &Uuid) -> anyhow::Result<()> {
        Ok(())
    }
}

/// `GET /invoices/{id}`: the policy layer decides BEFORE this handler runs.
struct Invoices;

impl EntityDescriptor for Invoices {
    fn entity_type(&self) -> &str {
        "invoice"
    }
    fn plural(&self) -> &str {
        "invoices"
    }
    fn build_routes(&self) -> Router {
        Router::new().route("/invoices/{id}", axum::routing::get(|| async { "ok" }))
    }
}

/// `memo`: an entity WITHOUT any `perm:` (YAML default `authenticated`). Its events are the
/// WebSocket witness: reachable by every caller and by a module that holds nothing, no
/// artificial permission needed.
struct Memos;

impl EntityDescriptor for Memos {
    fn entity_type(&self) -> &str {
        "memo"
    }
    fn plural(&self) -> &str {
        "memos"
    }
    fn build_routes(&self) -> Router {
        Router::new()
    }
}

struct Billing;

impl Module for Billing {
    fn name(&self) -> &str {
        "billing"
    }
    fn entity_types(&self) -> Vec<&str> {
        vec!["invoice", "memo"]
    }
    fn links_config(&self) -> anyhow::Result<LinksConfig> {
        Ok(LinksConfig {
            entities: vec![
                EntityConfig {
                    singular: "invoice".into(),
                    plural: "invoices".into(),
                    auth: EntityAuthConfig::default(),
                },
                EntityConfig {
                    singular: "memo".into(),
                    plural: "memos".into(),
                    auth: EntityAuthConfig::default(),
                },
            ],
            links: vec![LinkDefinition {
                link_type: "settles".into(),
                source_type: "invoice".into(),
                target_type: "invoice".into(),
                forward_route_name: "settled".into(),
                reverse_route_name: "settling".into(),
                description: None,
                required_fields: None,
                auth: None,
            }],
            validation_rules: None,
            events: None,
            sinks: None,
            auth: Some(serde_yaml::from_str("default_policy: authenticated").unwrap()),
        })
    }
    fn register_entities(&self, registry: &mut EntityRegistry) {
        registry.register(Box::new(Invoices));
        registry.register(Box::new(Memos));
    }
    fn get_entity_fetcher(&self, _: &str) -> Option<Arc<dyn EntityFetcher>> {
        Some(Arc::new(Store))
    }
    fn get_entity_creator(&self, _: &str) -> Option<Arc<dyn EntityCreator>> {
        Some(Arc::new(Store))
    }
    fn descriptor(&self) -> Option<ModuleDescriptor> {
        let mut invoice = EntityDesc::new("invoice");
        invoice.permissions.ops.insert(
            Operation::Get,
            PolicyExpr::parse(&format!("perm:{READ}")).unwrap(),
        );
        let mut settles = LinkDesc::new("settles", "invoice", "invoice");
        // Same route names as `links_config()`: ONE declaration, two spellings of it.
        settles.forward_route = "settled".into();
        settles.reverse_route = "settling".into();
        settles.permissions.ops.insert(
            Operation::GetLink,
            PolicyExpr::parse(&format!("perm:{READ}")).unwrap(),
        );
        settles.permissions.ops.insert(
            Operation::DeleteLink,
            PolicyExpr::parse(&format!("perm:{WRITE}")).unwrap(),
        );
        let mut m = ModuleDescriptor::new("billing", "1.0.0");
        m.entities.push(invoice);
        m.links.push(settles);
        Some(m)
    }
}

/// `Bearer holder` carries the caller's grants (`billing.invoice.read|write`, like an OIDC
/// scope: no IAM wired, the scope answers `perm:`); `Bearer nobody` is authenticated and
/// holds nothing; anything else fails.
struct Tokens;

#[async_trait]
impl AuthProvider for Tokens {
    async fn extract_context(&self, h: &HeaderMap) -> anyhow::Result<AuthContext> {
        let scopes: Vec<String> = match h.get("authorization").and_then(|v| v.to_str().ok()) {
            Some("Bearer holder") => vec![READ.to_string(), WRITE.to_string()],
            Some("Bearer nobody") => vec![],
            _ => anyhow::bail!("no or bad token"),
        };
        Ok(AuthContext::User {
            user_id: Uuid::from_u128(1),
            tenant_id: Uuid::from_u128(2),
            roles: vec![],
            scopes,
        })
    }
    async fn is_owner(&self, _: &Uuid, _: &Uuid, _: &str) -> anyhow::Result<bool> {
        Ok(false)
    }
    async fn has_role(&self, _: &Uuid, _: &str) -> anyhow::Result<bool> {
        Ok(false)
    }
}

// ---------------------------------------------------------------------------
// The host and its four listeners
// ---------------------------------------------------------------------------

/// What the MODULE holds. ONE value is handed to `ServerBuilder::with_module_guard`.
#[derive(Clone, Copy, Debug)]
enum Grant {
    /// `billing` holds `read` and `write`.
    Holds,
    /// `billing` holds nothing.
    Lacks,
}

fn grants(m: Grant) -> Arc<dyn ModulePermissionSource> {
    Arc::new(match m {
        Grant::Holds => ModuleGrants::new()
            .allow("billing", READ)
            .allow("billing", WRITE),
        Grant::Lacks => ModuleGrants::new(),
    })
}

struct Live {
    host: Arc<ServerHost>,
    rest: std::net::SocketAddr,
    graphql: std::net::SocketAddr,
    grpc: std::net::SocketAddr,
    ws: std::net::SocketAddr,
}

async fn serve(app: Router) -> std::net::SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    addr
}

async fn live(source: Option<Arc<dyn ModulePermissionSource>>) -> Live {
    let mut builder = ServerBuilder::new()
        .register_module(Billing)
        .expect("module")
        .with_link_service(InMemoryLinkService::new())
        .with_event_bus(64);
    if let Some(s) = source {
        builder = builder.with_module_guard(s);
    }
    let host = builder
        .build_host()
        .expect("host")
        .with_auth_provider(Arc::new(Tokens));
    assert!(host.authorize, "policies are armed by default");
    let host = Arc::new(host);
    Live {
        rest: serve(RestExposure::build_router(host.clone(), vec![]).expect("REST")).await,
        graphql: serve(GraphQLExposure::build_router(host.clone()).expect("GraphQL armed")).await,
        grpc: serve(GrpcExposure::build_router(host.clone()).expect("gRPC armed")).await,
        ws: serve(WebSocketExposure::build_router(host.clone()).expect("WebSocket armed")).await,
        host,
    }
}

async fn a_link(host: &ServerHost) -> Uuid {
    host.link_service
        .create(LinkEntity::new(
            "settles",
            Uuid::new_v4(),
            Uuid::new_v4(),
            None,
        ))
        .await
        .unwrap()
        .id
}

// ---------------------------------------------------------------------------
// What each surface answers
// ---------------------------------------------------------------------------

/// The verdict of a surface, reduced to what the test compares.
#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Passes,
    /// Refused, with the contract code the surface carried (`None`: the surface sent none).
    Refused(Option<String>),
}

use Verdict::{Passes, Refused};

fn refused(code: &str) -> Verdict {
    Refused(Some(code.to_string()))
}

async fn rest_get(live: &Live, token: &str) -> Verdict {
    let res = reqwest::Client::new()
        .get(format!("http://{}/invoices/{}", live.rest, Uuid::new_v4()))
        .header("authorization", format!("Bearer {token}"))
        .send()
        .await
        .unwrap();
    if res.status().is_success() {
        return Passes;
    }
    assert_eq!(res.status(), 403, "a refusal is a 403 on REST");
    Refused(
        res.headers()
            .get("x-this-error")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string),
    )
}

/// The module refusal over REST also NAMES the module, the permission and the caller.
async fn rest_module_refusal_body(live: &Live, token: &str) -> Value {
    reqwest::Client::new()
        .get(format!("http://{}/invoices/{}", live.rest, Uuid::new_v4()))
        .header("authorization", format!("Bearer {token}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

async fn graphql(live: &Live, token: &str, query: &str) -> Value {
    reqwest::Client::new()
        .post(format!("http://{}/graphql", live.graphql))
        .header("authorization", format!("Bearer {token}"))
        .json(&json!({ "query": query }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

fn graphql_verdict(body: &Value) -> Verdict {
    match body.get("errors") {
        None => Passes,
        Some(errors) => Refused(
            errors[0]["extensions"]["this_code"]
                .as_str()
                .map(str::to_string),
        ),
    }
}

fn grpc_verdict<T>(res: Result<tonic::Response<T>, tonic::Status>) -> Verdict {
    match res {
        Ok(_) => Passes,
        Err(status) => {
            assert_eq!(
                status.code(),
                tonic::Code::PermissionDenied,
                "a refusal is PERMISSION_DENIED on gRPC: {status:?}"
            );
            Refused(
                status
                    .metadata()
                    .get("x-this-error")
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string),
            )
        }
    }
}

fn with_token<T>(msg: T, token: &str) -> tonic::Request<T> {
    let mut req = tonic::Request::new(msg);
    req.metadata_mut()
        .insert("authorization", format!("Bearer {token}").parse().unwrap());
    req
}

async fn grpc_get_entity(live: &Live, token: &str) -> Verdict {
    let mut client = EntityServiceClient::connect(format!("http://{}", live.grpc))
        .await
        .unwrap();
    grpc_verdict(
        client
            .get_entity(with_token(
                GetEntityRequest {
                    entity_type: "invoice".into(),
                    entity_id: Uuid::new_v4().to_string(),
                },
                token,
            ))
            .await,
    )
}

async fn grpc_get_link(live: &Live, token: &str, link: Uuid) -> Verdict {
    let mut client = LinkServiceClient::connect(format!("http://{}", live.grpc))
        .await
        .unwrap();
    grpc_verdict(
        client
            .get_link(with_token(
                GetLinkRequest {
                    link_id: link.to_string(),
                },
                token,
            ))
            .await,
    )
}

async fn grpc_delete_link(live: &Live, token: &str, link: Uuid) -> Verdict {
    let mut client = LinkServiceClient::connect(format!("http://{}", live.grpc))
        .await
        .unwrap();
    grpc_verdict(
        client
            .delete_link(with_token(
                DeleteLinkRequest {
                    link_id: link.to_string(),
                },
                token,
            ))
            .await,
    )
}

type WsStream =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn next_json(ws: &mut WsStream, wait: Duration) -> Option<Value> {
    loop {
        match tokio::time::timeout(wait, ws.next()).await {
            Ok(Some(Ok(tokio_tungstenite::tungstenite::Message::Text(t)))) => {
                return Some(serde_json::from_str(&t).unwrap());
            }
            Ok(Some(Ok(_))) => continue,
            _ => return None,
        }
    }
}

async fn ws_subscribe(live: &Live, token: &str) -> WsStream {
    let url = format!("ws://{}/ws?access_token={token}", live.ws);
    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let welcome = next_json(&mut ws, Duration::from_secs(2)).await.unwrap();
    assert_eq!(welcome["type"], "welcome");
    ws.send(tokio_tungstenite::tungstenite::Message::Text(
        json!({"type": "subscribe", "filter": {}})
            .to_string()
            .into(),
    ))
    .await
    .unwrap();
    let ack = next_json(&mut ws, Duration::from_secs(2)).await.unwrap();
    assert_eq!(ack["type"], "subscribed", "{ack}");
    ws
}

/// What a WebSocket connection of `token` receives when an invoice event AND a `settles` link
/// event are published, FOLLOWED on the SAME connection by a witness: an event of `memo`
/// (no `perm:`, so reachable by every authenticated caller and by a module that holds nothing).
/// The witness is awaited by its id: a closed socket, a read error or a timeout FAIL the test
/// (they prove nothing about absence). Events reach a connection in publication order, so once
/// the witness is seen, the two earlier events have been judged and are either there or not.
/// Returns `(invoice event delivered, link event delivered)`.
async fn ws_delivered(live: &Live, token: &str) -> (bool, bool) {
    let mut ws = ws_subscribe(live, token).await;
    let (invoice_id, link_id, witness_id) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let bus = live.host.event_bus().unwrap();
    bus.publish(FrameworkEvent::Entity(EntityEvent::Created {
        entity_type: "invoice".into(),
        entity_id: invoice_id,
        data: json!({}),
    }));
    bus.publish(FrameworkEvent::Link(LinkEvent::Created {
        link_type: "settles".into(),
        link_id,
        source_id: Uuid::new_v4(),
        target_id: Uuid::new_v4(),
        metadata: None,
    }));
    bus.publish(FrameworkEvent::Entity(EntityEvent::Created {
        entity_type: "memo".into(),
        entity_id: witness_id,
        data: json!({}),
    }));
    let (mut entity, mut link) = (false, false);
    loop {
        let next = tokio::time::timeout(Duration::from_secs(5), ws.next()).await;
        let text = match next {
            Ok(Some(Ok(tokio_tungstenite::tungstenite::Message::Text(t)))) => t.to_string(),
            Ok(Some(Ok(
                tokio_tungstenite::tungstenite::Message::Ping(_)
                | tokio_tungstenite::tungstenite::Message::Pong(_),
            ))) => continue,
            other => panic!("the connection ended before the witness event arrived: {other:?}"),
        };
        let msg: Value = serde_json::from_str(&text).unwrap();
        if msg["type"] != "event" {
            continue;
        }
        entity |= text.contains(&invoice_id.to_string());
        link |= text.contains(&link_id.to_string());
        if text.contains(&witness_id.to_string()) {
            return (entity, link);
        }
    }
}

// ---------------------------------------------------------------------------
// The matrix
// ---------------------------------------------------------------------------

/// REST (the real layer stack): both hold → 200; module lacks → 403 `module_forbidden` with the
/// module, the permission and the caller named; caller lacks → 403 `this.auth.forbidden`.
#[tokio::test]
async fn rest_double_check_on_a_real_host() {
    let both = live(Some(grants(Grant::Holds))).await;
    assert_eq!(rest_get(&both, "holder").await, Passes);
    // Module holds it, caller does not: refused as the CALLER.
    assert_eq!(
        rest_get(&both, "nobody").await,
        refused(CALLER_FORBIDDEN),
        "module holds it, caller does not: exactly the CALLER's refusal"
    );

    let lacking = live(Some(grants(Grant::Lacks))).await;
    assert_eq!(
        rest_get(&lacking, "holder").await,
        refused(MODULE_FORBIDDEN)
    );
    let body = rest_module_refusal_body(&lacking, "holder").await;
    assert_eq!(body["params"]["module"], "billing", "{body}");
    assert_eq!(body["params"]["permission"], READ, "{body}");
    assert!(
        body["params"]["caller"]
            .as_str()
            .unwrap()
            .starts_with("user:"),
        "{body}"
    );
    assert!(body["params"]["resource"].is_string(), "{body}");
}

/// GraphQL, entity read and link deletion.
#[tokio::test]
async fn graphql_double_check_on_a_real_host() {
    let get = || format!(r#"{{ invoice(id: "{}") {{ id }} }}"#, Uuid::new_v4());

    let both = live(Some(grants(Grant::Holds))).await;
    assert_eq!(
        graphql_verdict(&graphql(&both, "holder", &get()).await),
        Passes
    );
    assert_eq!(
        graphql_verdict(&graphql(&both, "nobody", &get()).await),
        refused(CALLER_FORBIDDEN),
        "module holds it, caller does not: the CALLER's refusal"
    );

    let lacking = live(Some(grants(Grant::Lacks))).await;
    assert_eq!(
        graphql_verdict(&graphql(&lacking, "holder", &get()).await),
        refused(MODULE_FORBIDDEN)
    );

    // Link: `deleteLink` needs `billing.invoice.write`.
    let delete = |id: Uuid| format!(r#"mutation {{ deleteLink(id: "{id}") }}"#);
    let link = a_link(&both.host).await;
    assert_eq!(
        graphql_verdict(&graphql(&both, "nobody", &delete(link)).await),
        refused(CALLER_FORBIDDEN)
    );
    let body = graphql(&both, "holder", &delete(link)).await;
    assert_eq!(graphql_verdict(&body), Passes, "{body}");
    assert_eq!(body["data"]["deleteLink"], true);

    let link = a_link(&lacking.host).await;
    assert_eq!(
        graphql_verdict(&graphql(&lacking, "holder", &delete(link)).await),
        refused(MODULE_FORBIDDEN)
    );
    assert!(
        lacking
            .host
            .link_service
            .get(&link)
            .await
            .unwrap()
            .is_some(),
        "a refused deletion deletes nothing"
    );
}

/// gRPC, entity read, link read and link deletion (metadata identity).
#[tokio::test]
async fn grpc_double_check_on_a_real_host() {
    let both = live(Some(grants(Grant::Holds))).await;
    assert_eq!(grpc_get_entity(&both, "holder").await, Passes);
    assert_eq!(
        grpc_get_entity(&both, "nobody").await,
        refused(CALLER_FORBIDDEN)
    );
    let link = a_link(&both.host).await;
    assert_eq!(grpc_get_link(&both, "holder", link).await, Passes);
    assert_eq!(
        grpc_delete_link(&both, "nobody", link).await,
        refused(CALLER_FORBIDDEN)
    );
    assert_eq!(grpc_delete_link(&both, "holder", link).await, Passes);

    let lacking = live(Some(grants(Grant::Lacks))).await;
    assert_eq!(
        grpc_get_entity(&lacking, "holder").await,
        refused(MODULE_FORBIDDEN)
    );
    let link = a_link(&lacking.host).await;
    assert_eq!(
        grpc_get_link(&lacking, "holder", link).await,
        refused(MODULE_FORBIDDEN)
    );
    assert_eq!(
        grpc_delete_link(&lacking, "holder", link).await,
        refused(MODULE_FORBIDDEN)
    );
    assert!(
        lacking
            .host
            .link_service
            .get(&link)
            .await
            .unwrap()
            .is_some(),
        "a refused deletion deletes nothing"
    );
}

/// WebSocket: events are judged per connection on `get` (entity) and `get_link` (link).
/// Both hold → both delivered; module lacks → neither; caller lacks → neither.
#[tokio::test]
async fn websocket_double_check_on_a_real_host() {
    let both = live(Some(grants(Grant::Holds))).await;
    assert_eq!(ws_delivered(&both, "holder").await, (true, true));
    assert_eq!(
        ws_delivered(&both, "nobody").await,
        (false, false),
        "module holds it, caller does not: nothing delivered"
    );

    let lacking = live(Some(grants(Grant::Lacks))).await;
    assert_eq!(
        ws_delivered(&lacking, "holder").await,
        (false, false),
        "caller holds it, module does not: nothing delivered"
    );
}

/// A route whose policy names no `perm:` asks nothing of the module: the guard invents no
/// policy. (`Create` of `invoice` is not declared: the YAML default `authenticated` decides.)
#[tokio::test]
async fn a_route_without_perm_asks_nothing_of_the_module() {
    let lacking = live(Some(grants(Grant::Lacks))).await;
    let body = graphql(
        &lacking,
        "nobody",
        r#"mutation { createInvoice(data: {number: "F-1"}) { id } }"#,
    )
    .await;
    assert_eq!(graphql_verdict(&body), Passes, "{body}");
}

/// No guard configured: the module's grants are not consulted, behavior unchanged
/// (a caller holding the permission passes, one without it is refused as the caller).
#[tokio::test]
async fn without_a_guard_nothing_changes() {
    let unguarded = live(None).await;
    assert!(unguarded.host.module_guard().is_none());
    assert_eq!(rest_get(&unguarded, "holder").await, Passes);
    assert_eq!(grpc_get_entity(&unguarded, "holder").await, Passes);
    let body = graphql(
        &unguarded,
        "holder",
        &format!(r#"{{ invoice(id: "{}") {{ id }} }}"#, Uuid::new_v4()),
    )
    .await;
    assert_eq!(graphql_verdict(&body), Passes, "{body}");
    assert_eq!(ws_delivered(&unguarded, "holder").await, (true, true));
    assert_eq!(
        rest_get(&unguarded, "nobody").await,
        refused(CALLER_FORBIDDEN),
        "without a guard the caller's refusal is the historical one"
    );
}

/// ONE authority: the guard REST and `SurfaceGuard` use is the host's own, and its source is
/// the very `Arc` given to the builder (the future load-time admission reads it through
/// `ServerHost::module_guard().source()`: no second registry).
#[tokio::test]
async fn the_host_exposes_its_single_authority() {
    let source = grants(Grant::Holds);
    let l = live(Some(source.clone())).await;
    let guard = l.host.module_guard().expect("armed");
    assert!(Arc::ptr_eq(guard.source(), &source));
    assert!(Arc::ptr_eq(guard, l.host.module_guard.as_ref().unwrap()));
}
