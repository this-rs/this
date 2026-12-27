//! The link routes, as the host serves them.
//!
//! A link has two ends and every route that names one of them must mean the same link from
//! either side: list, read, create, update and delete. A list reads the entities of the page
//! it returns, not those of every link. A nested path follows the link its route names, never
//! another one that happens to join the same two entities.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::Result;
use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::Request;
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

use this::config::{EntityAuthConfig, EntityConfig, LinksConfig};
use this::core::link::{LinkDefinition, LinkEntity};
use this::core::service::LinkService;
use this::core::{EntityCreator, EntityFetcher};
use this::server::entity_registry::EntityRegistry;
use this::server::exposure::RestExposure;
use this::server::host::ServerHost;
use this::storage::in_memory::InMemoryLinkService;

/// Any id is an entity that carries its own rank, and every read is counted.
struct Reads(&'static str, Arc<AtomicUsize>);

#[async_trait]
impl EntityFetcher for Reads {
    async fn fetch_as_json(&self, id: &Uuid) -> Result<Value> {
        self.1.fetch_add(1, Ordering::SeqCst);
        Ok(json!({ "id": id, "type": self.0, "rank": id.as_u128() as u64 }))
    }
}

struct Creates;

#[async_trait]
impl EntityCreator for Creates {
    async fn create_from_json(&self, mut entity: Value) -> Result<Value> {
        entity["id"] = json!(Uuid::new_v4());
        Ok(entity)
    }
}

fn entity(singular: &str) -> EntityConfig {
    EntityConfig {
        singular: singular.into(),
        plural: format!("{singular}s"),
        auth: EntityAuthConfig::default(),
    }
}

fn link(kind: &str, source: &str, target: &str, forward: &str, reverse: &str) -> LinkDefinition {
    LinkDefinition {
        link_type: kind.into(),
        source_type: source.into(),
        target_type: target.into(),
        forward_route_name: forward.into(),
        reverse_route_name: reverse.into(),
        description: None,
        required_fields: None,
        auth: None,
    }
}

struct World {
    links: Arc<InMemoryLinkService>,
    app: Router,
    reads: Arc<AtomicUsize>,
}

fn world() -> World {
    let links = Arc::new(InMemoryLinkService::new());
    let reads = Arc::new(AtomicUsize::new(0));
    let config = LinksConfig {
        entities: ["user", "car", "garage"].map(entity).to_vec(),
        links: vec![
            link("owner", "user", "car", "cars-owned", "owners"),
            link("driver", "user", "car", "cars-driven", "drivers"),
            link("friend", "user", "user", "friends", "friend-of"),
            link("parked", "car", "garage", "garages", "cars-parked"),
        ],
        validation_rules: None,
        events: None,
        sinks: None,
        auth: None,
    };
    let mut fetchers: HashMap<String, Arc<dyn EntityFetcher>> = HashMap::new();
    let mut creators: HashMap<String, Arc<dyn EntityCreator>> = HashMap::new();
    for kind in ["user", "car", "garage"] {
        fetchers.insert(kind.into(), Arc::new(Reads(kind, reads.clone())));
        creators.insert(kind.into(), Arc::new(Creates));
    }
    let mut host = ServerHost::from_builder_components(
        links.clone(),
        config,
        EntityRegistry::new(),
        fetchers,
        creators,
    )
    .expect("host");
    host.authorize = false; // who may do it is the subject of `iam_http_perimeter`
    let app = RestExposure::build_router(Arc::new(host), vec![]).expect("router");
    World { links, app, reads }
}

impl World {
    async fn ask(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let mut request = Request::builder().method(method).uri(path);
        if body.is_some() {
            request = request.header("content-type", "application/json");
        }
        let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
        let answer = self
            .app
            .clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap();
        let status = answer.status().as_u16();
        let bytes = axum::body::to_bytes(answer.into_body(), usize::MAX)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn get(&self, path: &str) -> Value {
        let (status, body) = self.ask("GET", path, None).await;
        assert_eq!(status, 200, "GET {path}: {body}");
        body
    }

    async fn total(&self, path: &str) -> u64 {
        self.get(path).await["pagination"]["total"]
            .as_u64()
            .expect("a total")
    }

    async fn linked(&self, kind: &str, source: Uuid, target: Uuid) -> LinkEntity {
        let link = LinkEntity::new(kind, source, target, None);
        self.links.create(link).await.unwrap()
    }
}

// ---------------------------------------------------------------------------
// One link, two ends
// ---------------------------------------------------------------------------

/// Created from the target's side, a link is the one the source's side would have made.
#[tokio::test]
async fn a_link_made_from_the_other_end_is_the_same_link() {
    let w = world();
    let (user, car) = (Uuid::new_v4(), Uuid::new_v4());

    let from_the_car = format!("/cars/{car}/owners/{user}");
    let (status, made) = w.ask("POST", &from_the_car, Some(json!({}))).await;
    assert_eq!(status, 201, "{made}");
    assert_eq!(made["source_id"], json!(user), "the owner is the source");
    assert_eq!(made["target_id"], json!(car), "the car is the target");

    assert_eq!(w.total(&format!("/users/{user}/cars-owned")).await, 1);
    assert_eq!(w.total(&format!("/cars/{car}/owners")).await, 1);
    assert_eq!(w.get(&from_the_car).await["id"], made["id"]);
}

#[tokio::test]
async fn a_link_is_updated_from_either_end() {
    let w = world();
    let (user, car) = (Uuid::new_v4(), Uuid::new_v4());
    let made = w.linked("owner", user, car).await;

    for (path, note) in [
        (format!("/users/{user}/cars-owned/{car}"), "from the user"),
        (format!("/cars/{car}/owners/{user}"), "from the car"),
    ] {
        let body = json!({ "metadata": { "note": note } });
        let (status, now) = w.ask("PUT", &path, Some(body)).await;
        assert_eq!(status, 200, "PUT {path}: {now}");
        assert_eq!(now["id"], json!(made.id));
        let kept = w.links.get(&made.id).await.unwrap().unwrap();
        assert_eq!(kept.metadata, Some(json!({ "note": note })));
        assert_eq!((kept.source_id, kept.target_id), (user, car));
    }
}

#[tokio::test]
async fn a_link_is_deleted_from_either_end() {
    let w = world();
    let (user, car) = (Uuid::new_v4(), Uuid::new_v4());
    for path in [
        format!("/users/{user}/cars-owned/{car}"),
        format!("/cars/{car}/owners/{user}"),
    ] {
        w.linked("owner", user, car).await;
        let (status, body) = w.ask("DELETE", &path, None).await;
        assert_eq!(status, 204, "DELETE {path}: {body}");
        assert!(w.links.list().await.unwrap().is_empty());
        let (status, _) = w.ask("DELETE", &path, None).await;
        assert_eq!(status, 404, "it is gone");
    }
}

/// Both ends of `friend` are users: the route, not the type, says which is which.
#[tokio::test]
async fn a_link_between_two_of_a_kind_keeps_its_direction() {
    let w = world();
    let (ann, bob) = (Uuid::new_v4(), Uuid::new_v4());
    let (status, made) = w
        .ask(
            "POST",
            &format!("/users/{bob}/friend-of/{ann}"),
            Some(json!({})),
        )
        .await;
    assert_eq!(status, 201, "{made}");
    assert_eq!(
        (&made["source_id"], &made["target_id"]),
        (&json!(ann), &json!(bob))
    );
    assert_eq!(w.total(&format!("/users/{ann}/friends")).await, 1);
    assert_eq!(w.total(&format!("/users/{bob}/friends")).await, 0);

    // The mirror of it does not exist, and nobody is unlinked by naming it.
    let (status, _) = w
        .ask("DELETE", &format!("/users/{bob}/friends/{ann}"), None)
        .await;
    assert_eq!(status, 404);
    assert_eq!(w.links.list().await.unwrap().len(), 1);
}

/// `owner` and `driver` join the same two entities: a route means its own link only.
#[tokio::test]
async fn unlinking_the_driver_leaves_the_owner() {
    let w = world();
    let (user, car) = (Uuid::new_v4(), Uuid::new_v4());
    let owner = w.linked("owner", user, car).await;
    w.linked("driver", user, car).await;
    let (status, _) = w
        .ask("DELETE", &format!("/cars/{car}/drivers/{user}"), None)
        .await;
    assert_eq!(status, 204);
    let left = w.links.list().await.unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].id, owner.id);
}

// ---------------------------------------------------------------------------
// A page
// ---------------------------------------------------------------------------

/// The page is cut first: what it costs is its size, not the number of links.
#[tokio::test]
async fn a_page_reads_the_entities_of_the_page() {
    let w = world();
    let user = Uuid::new_v4();
    for _ in 0..200 {
        w.linked("owner", user, Uuid::new_v4()).await;
    }
    let body = w.get(&format!("/users/{user}/cars-owned?limit=20")).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 20);
    assert_eq!(body["pagination"]["total"], 200);
    assert!(body["data"][0]["target"]["rank"].is_u64(), "enriched");
    assert_eq!(w.reads.load(Ordering::SeqCst), 20);

    // Counting what matches a field of the link itself reads no entity either.
    w.reads.store(0, Ordering::SeqCst);
    let kept = r#"%7B%22status%22%3A%22active%22%7D"#;
    let path = format!("/users/{user}/cars-owned?limit=5&filter={kept}");
    assert_eq!(w.get(&path).await["pagination"]["total"], 200);
    assert_eq!(w.reads.load(Ordering::SeqCst), 5);
}

/// Page after page, each link comes once, the most recent first — whatever order the store
/// keeps them in.
#[tokio::test]
async fn the_pages_hold_each_link_once_in_a_stable_order() {
    let w = world();
    let user = Uuid::new_v4();
    let mut made = Vec::new();
    for i in 0..50 {
        let mut link = LinkEntity::new("owner", user, Uuid::new_v4(), None);
        link.created_at += chrono::Duration::seconds(i / 2); // two by two at the same time
        made.push(w.links.create(link).await.unwrap());
    }
    made.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(a.id.cmp(&b.id)));
    let mut seen = Vec::new();
    for page in 1..=5 {
        let path = format!("/users/{user}/cars-owned?limit=10&page={page}");
        for link in w.get(&path).await["data"].as_array().unwrap() {
            seen.push(link["id"].clone());
        }
    }
    let made: Vec<Value> = made.iter().map(|l| json!(l.id)).collect();
    assert_eq!(seen, made);
}

/// `sort` and the comparisons of `filter` are documented for every list.
#[tokio::test]
async fn a_list_of_links_sorts_and_compares() {
    let w = world();
    let user = Uuid::new_v4();
    for rank in [3u128, 1, 5, 2, 4] {
        w.linked("owner", user, Uuid::from_u128(rank)).await;
    }
    let ranks = |body: Value| -> Vec<u64> {
        let rows = body["data"].as_array().unwrap().clone();
        rows.iter()
            .map(|l| l["target"]["rank"].as_u64().unwrap())
            .collect()
    };
    let path = format!("/users/{user}/cars-owned");
    let sorted = w
        .get(&format!("{path}?sort=target.rank:desc&limit=3"))
        .await;
    assert_eq!(sorted["pagination"]["total"], 5);
    assert_eq!(ranks(sorted), [5, 4, 3]);

    let from_3 = r#"%7B%22target.rank%3E%3D%22%3A3%7D"#; // {"target.rank>=":3}
    let compared = w
        .get(&format!("{path}?filter={from_3}&sort=target.rank"))
        .await;
    assert_eq!(compared["pagination"]["total"], 3);
    assert_eq!(ranks(compared), [3, 4, 5]);

    // By a field of the link: nothing but the page is read.
    w.reads.store(0, Ordering::SeqCst);
    let sorted = w.get(&format!("{path}?sort=target_id&limit=2")).await;
    assert_eq!(ranks(sorted), [1, 2]);
    assert_eq!(w.reads.load(Ordering::SeqCst), 2);

    let (status, body) = w
        .ask("GET", &format!("{path}?sort=rank:sideways"), None)
        .await;
    assert_eq!(status, 400, "a sort that cannot be read is said: {body}");
}

// ---------------------------------------------------------------------------
// Nested paths
// ---------------------------------------------------------------------------

/// Going back up a link, the path follows the link its route names. The driver of a car is
/// not its owner, so `/cars/{car}/owners/{driver}/…` leads nowhere.
#[tokio::test]
async fn a_nested_path_follows_the_link_it_names() {
    let w = world();
    let [owner, driver, friend, car] = [(); 4].map(|_| Uuid::new_v4());
    w.linked("owner", owner, car).await;
    w.linked("driver", driver, car).await;
    w.linked("friend", owner, friend).await;
    w.linked("friend", driver, friend).await;

    let through = |who: Uuid, tail: String| format!("/cars/{car}/owners/{who}/friends{tail}");
    assert_eq!(w.total(&through(owner, String::new())).await, 1);
    let one = w.get(&through(owner, format!("/{friend}"))).await;
    assert_eq!(one["link"]["target_id"], json!(friend));
    for tail in [String::new(), format!("/{friend}")] {
        let (status, body) = w.ask("GET", &through(driver, tail), None).await;
        assert_eq!(status, 404, "the driver does not own it: {body}");
    }

    // The last hop too: the owners of a car do not include who only drives it.
    let owners = w
        .get(&format!(
            "/garages/{g}/cars-parked/{car}/owners",
            g = {
                let garage = Uuid::new_v4();
                w.linked("parked", car, garage).await;
                garage
            }
        ))
        .await;
    assert_eq!(owners["pagination"]["total"], 1, "{owners}");
    assert_eq!(owners["data"][0]["source_id"], json!(owner));
    assert_eq!(
        owners["direction"], "Reverse",
        "said as the shorter route says it"
    );
}

/// A nil id is an id like another: nothing is linked to it, and it is not a way through.
#[tokio::test]
async fn a_nil_id_in_the_middle_is_not_skipped() {
    let w = world();
    let (user, garage) = (Uuid::new_v4(), Uuid::new_v4());
    w.linked("parked", Uuid::nil(), garage).await;
    let path = format!("/users/{user}/cars-owned/{}/garages", Uuid::nil());
    let (status, body) = w.ask("GET", &path, None).await;
    assert_eq!(status, 404, "{body}");
}

/// Nested pages cost what they show, like the others.
#[tokio::test]
async fn a_nested_page_reads_the_entities_of_the_page() {
    let w = world();
    let (user, car) = (Uuid::new_v4(), Uuid::new_v4());
    w.linked("owner", user, car).await;
    for _ in 0..100 {
        w.linked("parked", car, Uuid::new_v4()).await;
    }
    let path = format!("/users/{user}/cars-owned/{car}/garages?limit=10");
    let body = w.get(&path).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 10);
    assert_eq!(body["pagination"]["total"], 100);
    assert_eq!(w.reads.load(Ordering::SeqCst), 10);
}

/// Nested paths are read. Anything else must not be answered as if it had been done.
#[tokio::test]
async fn a_nested_path_does_not_pretend_to_write() {
    let w = world();
    let [user, car, garage] = [(); 3].map(|_| Uuid::new_v4());
    w.linked("owner", user, car).await;
    w.linked("parked", car, garage).await;
    let list = format!("/users/{user}/cars-owned/{car}/garages");
    let one = format!("{list}/{garage}");
    for (method, path) in [
        ("DELETE", &one),
        ("PUT", &one),
        ("PATCH", &one),
        ("POST", &list),
    ] {
        let (status, body) = w.ask(method, path, Some(json!({ "entity": {} }))).await;
        assert_eq!(status, 405, "{method} {path}: {body}");
        assert_eq!(body["code"], "this.transport.method_not_allowed");
    }
    assert_eq!(w.links.list().await.unwrap().len(), 2, "nothing moved");
    let (status, _) = w.ask("HEAD", &list, None).await;
    assert_eq!(status, 200);
}
