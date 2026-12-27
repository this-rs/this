//! A path that follows links is judged on every link it follows.
//!
//! `GET /patients/{id}/diagnoses/{id}/treatments` serves treatments: whoever may not list the
//! treatments of a diagnosis must not get them by coming from the patient. Each hop is judged
//! exactly as the short route it is worth, and `POST /patients/{id}/diagnoses`, which creates
//! a diagnosis AND links it, asks for both.

use std::sync::Arc;

use axum::http::Method;
use this::config::{EntityAuthConfig, EntityConfig, LinksConfig};
use this::core::auth::{AuthContext, AuthResolverRegistry};
use this::core::link::{LinkAuthConfig, LinkDefinition};
use this::server::entity_registry::{EntityDescriptor, EntityRegistry};
use this::server::middleware::authorization::{Authorization, Decision};
use uuid::Uuid;

struct Registered(&'static str, &'static str);

impl EntityDescriptor for Registered {
    fn entity_type(&self) -> &str {
        self.0
    }
    fn plural(&self) -> &str {
        self.1
    }
    fn build_routes(&self) -> axum::Router {
        axum::Router::new()
    }
}

const ENTITIES: [(&str, &str); 3] = [
    ("patient", "patients"),
    ("diagnosis", "diagnoses"),
    ("treatment", "treatments"),
];

/// Everybody who is signed in may do everything, unless a link says otherwise.
fn config(links: Vec<LinkDefinition>) -> LinksConfig {
    LinksConfig {
        entities: ENTITIES
            .map(|(one, many)| EntityConfig {
                singular: one.into(),
                plural: many.into(),
                auth: EntityAuthConfig::default(),
            })
            .to_vec(),
        links,
        validation_rules: None,
        events: None,
        sinks: None,
        auth: None,
    }
}

fn authorization(links: Vec<LinkDefinition>) -> Authorization {
    let mut registry = EntityRegistry::new();
    for (one, many) in ENTITIES {
        registry.register(Box::new(Registered(one, many)));
    }
    Authorization::new(
        Arc::new(config(links)),
        &registry,
        Arc::new(AuthResolverRegistry::new()),
    )
}

fn link(source: &str, target: &str, routes: [&str; 2], auth: LinkAuthConfig) -> LinkDefinition {
    LinkDefinition {
        link_type: format!("{source}_{target}"),
        source_type: source.into(),
        target_type: target.into(),
        forward_route_name: routes[0].into(),
        reverse_route_name: routes[1].into(),
        description: None,
        required_fields: None,
        auth: Some(auth),
    }
}

/// `authenticated` for every operation but the ones given.
fn but(change: impl FnOnce(&mut LinkAuthConfig)) -> LinkAuthConfig {
    let mut auth = LinkAuthConfig {
        list: "authenticated".into(),
        get: "authenticated".into(),
        create: "authenticated".into(),
        update: "authenticated".into(),
        delete: "authenticated".into(),
    };
    change(&mut auth);
    auth
}

fn who(roles: &[&str]) -> AuthContext {
    AuthContext::User {
        user_id: Uuid::new_v4(),
        tenant_id: Uuid::new_v4(),
        roles: roles.iter().map(|r| r.to_string()).collect(),
        scopes: Vec::new(),
    }
}

fn passes(authz: &Authorization, method: Method, path: &str, who: &AuthContext) -> bool {
    matches!(authz.decide(&method, path, who), Decision::Allow { .. })
}

/// Treatments are for doctors; the diagnoses of a patient are for anyone signed in.
fn clinic() -> Authorization {
    authorization(clinic_links())
}

fn clinic_config() -> LinksConfig {
    config(clinic_links())
}

fn clinic_links() -> Vec<LinkDefinition> {
    vec![
        link(
            "patient",
            "diagnosis",
            ["diagnoses", "patient-of"],
            but(|_| {}),
        ),
        link(
            "diagnosis",
            "treatment",
            ["treatments", "treats"],
            but(|a| {
                a.list = "role:doctor".into();
                a.get = "role:doctor".into();
            }),
        ),
    ]
}

#[test]
fn a_nested_list_is_judged_on_its_last_link_too() {
    let clinic = clinic();
    let (nurse, doctor) = (who(&["nurse"]), who(&["doctor"]));
    let [p, d, t] = [(); 3].map(|_| Uuid::new_v4());
    // The short route is refused to the nurse: the long one serves the same rows.
    for path in [
        format!("/diagnoses/{d}/treatments"),
        format!("/patients/{p}/diagnoses/{d}/treatments"),
        format!("/patients/{p}/diagnoses/{d}/treatments/{t}"),
        format!("/patients/{p}/diagnoses/{d}/treatments/{t}/treats"),
    ] {
        assert!(!passes(&clinic, Method::GET, &path, &nurse), "{path}");
        assert!(passes(&clinic, Method::GET, &path, &doctor), "{path}");
        assert!(!passes(&clinic, Method::HEAD, &path, &nurse), "HEAD {path}");
    }
    let open = format!("/patients/{p}/diagnoses/{d}/patient-of");
    assert!(passes(&clinic, Method::GET, &open, &nurse));
}

/// The first hop still counts: reaching a treatment through a patient needs the patient.
#[test]
fn a_nested_list_is_still_judged_on_its_first_link() {
    let closed = authorization(vec![
        link(
            "patient",
            "diagnosis",
            ["diagnoses", "patient-of"],
            but(|a| {
                a.list = "admin_only".into();
                a.get = "admin_only".into();
            }),
        ),
        link(
            "diagnosis",
            "treatment",
            ["treatments", "treats"],
            but(|_| {}),
        ),
    ]);
    let [p, d] = [(); 2].map(|_| Uuid::new_v4());
    let path = format!("/patients/{p}/diagnoses/{d}/treatments");
    assert!(!passes(&closed, Method::GET, &path, &who(&[])));
}

/// `get` is declared on a link to say who may read ONE of them.
#[test]
fn one_link_is_judged_by_get_and_the_list_by_list() {
    let authz = authorization(vec![link(
        "patient",
        "diagnosis",
        ["diagnoses", "patient-of"],
        but(|a| a.get = "role:doctor".into()),
    )]);
    let (nurse, doctor) = (who(&["nurse"]), who(&["doctor"]));
    let [p, d] = [(); 2].map(|_| Uuid::new_v4());
    let list = format!("/patients/{p}/diagnoses");
    for one in [
        format!("/patients/{p}/diagnoses/{d}"),
        format!("/diagnoses/{d}/patient-of/{p}"),
    ] {
        assert!(passes(&authz, Method::GET, &list, &nurse));
        assert!(!passes(&authz, Method::GET, &one, &nurse), "{one}");
        assert!(passes(&authz, Method::GET, &one, &doctor), "{one}");
    }
}

/// The scenario of `LINK_AUTHORIZATION.md`: anyone may write a diagnosis, only a doctor may
/// say it is this patient's.
#[test]
fn creating_a_linked_entity_asks_for_the_link_too() {
    let authz = authorization(vec![link(
        "patient",
        "diagnosis",
        ["diagnoses", "patient-of"],
        but(|a| a.create = "role:doctor".into()),
    )]);
    let (nurse, doctor) = (who(&["nurse"]), who(&["doctor"]));
    let [p, d] = [(); 2].map(|_| Uuid::new_v4());
    let created_and_linked = format!("/patients/{p}/diagnoses");
    let linked = format!("{created_and_linked}/{d}");
    assert!(passes(&authz, Method::POST, "/diagnoses", &nurse));
    for path in [&linked, &created_and_linked] {
        assert!(!passes(&authz, Method::POST, path, &nurse), "{path}");
        assert!(passes(&authz, Method::POST, path, &doctor), "{path}");
    }
}

/// The router reads the third segment as the name of a ROUTE. It is often the plural of the
/// target, and nothing says it must be.
#[test]
fn a_route_that_is_not_a_plural_creates_what_it_leads_to() {
    let authz = authorization(vec![link(
        "patient",
        "diagnosis",
        ["conditions", "patient-of"],
        but(|_| {}),
    )]);
    let [p, d] = [(); 2].map(|_| Uuid::new_v4());
    for path in [
        format!("/patients/{p}/conditions"),
        format!("/diagnoses/{d}/patient-of"),
    ] {
        assert!(passes(&authz, Method::POST, &path, &who(&[])), "{path}");
        assert!(!passes(
            &authz,
            Method::POST,
            &path,
            &AuthContext::Anonymous
        ));
    }
    match authz.decide(
        &Method::POST,
        &format!("/patients/{p}/conditions"),
        &AuthContext::Anonymous,
    ) {
        Decision::Deny { scope, .. } => assert_eq!(scope, "diagnosis · create"),
        other => panic!("{other:?}"),
    }
}

/// A path the application grafts under an entity is not made of links: judged as before.
#[test]
fn a_grafted_path_is_judged_as_before() {
    let clinic = clinic();
    let p = Uuid::new_v4();
    let path = format!("/patients/{p}/reports/2026/pdf");
    assert!(passes(&clinic, Method::GET, &path, &who(&[])));
    assert!(!passes(
        &clinic,
        Method::GET,
        &path,
        &AuthContext::Anonymous
    ));
}

// ---------------------------------------------------------------------------
// What the router serves is what was judged
// ---------------------------------------------------------------------------

/// The clinic behind its real router, its links readable by the memory store.
async fn served() -> (axum::Router, [Uuid; 3]) {
    use this::core::link::LinkEntity;
    use this::core::service::LinkService;
    let links = this::storage::in_memory::InMemoryLinkService::new();
    let [p, d, t] = [(); 3].map(|_| Uuid::new_v4());
    for (kind, from, to) in [("patient_diagnosis", p, d), ("diagnosis_treatment", d, t)] {
        let link = LinkEntity::new(kind, from, to, None);
        links.create(link).await.unwrap();
    }
    let mut registry = EntityRegistry::new();
    for (one, many) in ENTITIES {
        registry.register(Box::new(Registered(one, many)));
    }
    let host = this::server::host::ServerHost::from_builder_components(
        Arc::new(links),
        clinic_config(),
        registry,
        Default::default(),
        Default::default(),
    )
    .expect("host");
    assert!(host.authorize, "armed by default");
    let app = this::server::exposure::RestExposure::build_router(Arc::new(host), vec![]);
    (app.expect("router"), [p, d, t])
}

/// The router decodes a segment before it looks for the route; so must the judge. Spelled
/// `treatment%73`, the route was no declared link to one and `treatments` to the other.
#[tokio::test]
async fn a_route_is_judged_however_it_is_spelled() {
    use axum::{Extension, body::Body, http::Request};
    use tower::ServiceExt;
    let (app, [p, d, t]) = served().await;
    for path in [
        format!("/diagnoses/{d}/treatments"),
        format!("/diagnoses/{d}/treatment%73"),
        format!("/diagnoses/{d}/%74reatments/{t}"),
        format!("/patients/{p}/diagnoses/{d}/treatments"),
        format!("/patients/{p}/diagnoses/{d}/treatment%73"),
    ] {
        for (who, open) in [(who(&["nurse"]), false), (who(&["doctor"]), true)] {
            let request = Request::builder().uri(&path).body(Body::empty()).unwrap();
            let answer = app.clone().layer(Extension(who)).oneshot(request).await;
            let status = answer.unwrap().status().as_u16();
            match open {
                // A nested path is not decoded by the router: not found, never forbidden.
                true => assert!([200, 404].contains(&status), "{path}: {status}"),
                false => assert_eq!(status, 403, "{path}"),
            }
        }
    }
}
