//! The fixtures are real Rust guests built from `fixtures/standalone_guest`:
//! `THIS_STANDALONE_GUEST_VERSION=<version> cargo build --release --target wasm32-unknown-unknown`.
#![cfg(feature = "wasm-modules")]

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use ed25519_dalek::SigningKey;
use serde_json::{Value, json};
use this::core::auth::AuthContext;
use this::core::events::{EventBus, FrameworkEvent, ModuleEvent};
use this::descriptor::{
    ContractError, ModuleDescriptor, ModuleState, Operation, PolicyExpr, framework::codes,
};
use this::server::builder::ServerBuilder;
use this::server::module_runtime::{
    DefaultModuleLoader, ModuleInterface, ModuleLoader, ModuleOperations, ModuleSource,
    WasmModuleLoader,
};
use this::storage::in_memory::InMemoryLinkService;
use this::storage::vfs::module_store::TrustAnchor;
use this::storage::vfs::{InMemoryVfs, VfsModuleStore};
use this_module_harness::call::{Args, Limits, call_json};
use tokio::sync::Notify;
use uuid::Uuid;

const V1: &[u8] = include_bytes!("fixtures/standalone-0.1.0.wasm");
const V2: &[u8] = include_bytes!("fixtures/standalone-0.2.0.wasm");
const WITH_ENTITY: &[u8] = include_bytes!("fixtures/standalone-0.3.0.wasm");

fn signed_store(seed: u8) -> Arc<VfsModuleStore> {
    let key = SigningKey::from_bytes(&[seed; 32]);
    let mut anchors = TrustAnchor::new();
    anchors.insert("fixture", key.verifying_key());
    Arc::new(
        VfsModuleStore::new(Arc::new(InMemoryVfs::new()))
            .with_signing_key("fixture", key)
            .with_trust_anchor(anchors),
    )
}

fn descriptor(wasm: &[u8]) -> ModuleDescriptor {
    let call = call_json(wasm, "manifest", &Args::none(), &Limits::module_abi()).unwrap();
    ModuleDescriptor::from_json(std::str::from_utf8(&call.response).unwrap()).unwrap()
}

fn source(version: &str) -> ModuleSource {
    ModuleSource::Wasm {
        location: format!("standalone@{version}"),
    }
}

fn caller(roles: Vec<String>) -> AuthContext {
    AuthContext::User {
        user_id: Uuid::from_u128(7),
        tenant_id: Uuid::from_u128(9),
        roles,
        scopes: vec![],
    }
}

#[derive(Default)]
struct Pause {
    entered: Notify,
    resume: Notify,
}

struct PausedOperations {
    inner: Arc<dyn ModuleOperations>,
    pause: Arc<Pause>,
}

#[async_trait]
impl ModuleOperations for PausedOperations {
    async fn invoke(
        &self,
        name: &str,
        input: Value,
        auth: &AuthContext,
    ) -> Result<Value, ContractError> {
        if input["pause"] == Value::Bool(true) {
            self.pause.entered.notify_one();
            self.pause.resume.notified().await;
        }
        self.inner.invoke(name, input, auth).await
    }
}

struct PausedLoader {
    inner: WasmModuleLoader,
    pause: Arc<Pause>,
}

#[async_trait]
impl ModuleLoader for PausedLoader {
    async fn load(&self, source: &ModuleSource) -> Result<ModuleInterface, ContractError> {
        let mut interface = self.inner.load(source).await?;
        let inner = interface
            .operations
            .take()
            .expect("the guest exposes operations");
        interface.operations = Some(Arc::new(PausedOperations {
            inner,
            pause: self.pause.clone(),
        }));
        Ok(interface)
    }
}

#[tokio::test]
async fn a_signed_rust_guest_runs_by_active_version_without_entity_or_view() {
    let store = signed_store(9);
    for wasm in [V1, V2] {
        let desc = descriptor(wasm);
        assert!(desc.entities.is_empty());
        assert!(desc.views.is_empty());
        store
            .put_with_assets(&desc, &[], &[("program.wasm", wasm)])
            .await
            .unwrap();
    }

    let bus = Arc::new(EventBus::new(32));
    let mut signals = bus.subscribe();
    let pause = Arc::new(Pause::default());
    let host = ServerBuilder::new()
        .with_link_service(InMemoryLinkService::new())
        .with_hot_load_enabled(true)
        .with_module_store(store.clone())
        .with_module_loader(Arc::new(DefaultModuleLoader::new().with_plugin(
            "wasm",
            Arc::new(PausedLoader {
                inner: WasmModuleLoader::new(store.clone()).with_event_bus(Some(bus)),
                pause: pause.clone(),
            }),
        )))
        .build_host()
        .unwrap();
    let runtime = host.module_runtime.unwrap();
    let operator = caller(vec!["operator".into()]);
    let version = "0.1.0";

    assert!(
        runtime
            .load(source(version))
            .await
            .unwrap()
            .entities
            .is_empty()
    );
    // Code in the store is not yet executable at a new version.
    let staged = runtime
        .invoke_module_operation("standalone", "0.2.0", "ping", Value::Null, &operator)
        .await
        .unwrap_err();
    assert_eq!(staged.code.as_str(), codes::MODULE_UNAVAILABLE);
    for (name, auth, code) in [
        ("missing", operator.clone(), codes::TRANSPORT_NOT_FOUND),
        ("disabled", operator.clone(), codes::AUTH_FORBIDDEN),
        ("ping", AuthContext::Anonymous, codes::AUTH_UNAUTHENTICATED),
        ("ping", caller(vec![]), codes::AUTH_FORBIDDEN),
    ] {
        let denied = runtime
            .invoke_module_operation("standalone", version, name, Value::Null, &auth)
            .await
            .unwrap_err();
        assert_eq!(denied.code.as_str(), code);
    }
    let invalid = runtime
        .invoke_module_operation(
            "standalone",
            version,
            "ping",
            json!({"effect": "foreign"}),
            &operator,
        )
        .await
        .unwrap_err();
    assert_eq!(invalid.code.as_str(), codes::VALIDATION_FAILED);
    assert!(
        signals.try_recv().is_err(),
        "no signal from rejected calls, even when Emit preceded an invalid Put"
    );

    let input = json!({"message": "bonjour"});
    let output = runtime
        .invoke_module_operation("standalone", version, "ping", input.clone(), &operator)
        .await
        .unwrap();
    assert_eq!(
        output,
        json!({"version": version, "name": "ping", "entity": null, "rows": [], "input": input})
    );
    let envelope = signals.try_recv().unwrap();
    assert_eq!(envelope.tenant_id, operator.tenant_id());
    assert_eq!(
        envelope.event.action(),
        "emitted",
        "the bus must identify this as a module signal"
    );
    assert!(matches!(
        envelope.event,
        FrameworkEvent::Module(ModuleEvent::Emitted { module, version, operation, .. })
            if module == "standalone" && version == "0.1.0" && operation == "ping"
    ));

    runtime.replace(source("0.2.0")).await.unwrap();
    let old = runtime
        .invoke_module_operation("standalone", version, "ping", Value::Null, &operator)
        .await
        .unwrap_err();
    assert_eq!(old.code.as_str(), codes::MODULE_UNAVAILABLE);
    let replacement = runtime
        .invoke_module_operation("standalone", "0.2.0", "ping", Value::Null, &operator)
        .await
        .unwrap();
    assert_eq!(replacement["version"], "0.2.0");

    let in_flight = {
        let runtime = runtime.clone();
        let operator = operator.clone();
        tokio::spawn(async move {
            runtime
                .invoke_module_operation(
                    "standalone",
                    "0.2.0",
                    "ping",
                    json!({"pause": true}),
                    &operator,
                )
                .await
        })
    };
    tokio::time::timeout(Duration::from_secs(2), pause.entered.notified())
        .await
        .expect("the operation reached the selected backend");
    let unload = {
        let runtime = runtime.clone();
        tokio::spawn(async move { runtime.unload("standalone").await })
    };
    tokio::time::timeout(Duration::from_secs(2), async {
        while runtime.status("standalone").await.unwrap().state != ModuleState::Draining {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("unload waits in the draining state for the active operation");
    let draining = runtime
        .invoke_module_operation("standalone", "0.2.0", "ping", Value::Null, &operator)
        .await
        .unwrap_err();
    assert_eq!(draining.code.as_str(), codes::MODULE_UNAVAILABLE);
    pause.resume.notify_one();
    assert_eq!(in_flight.await.unwrap().unwrap()["version"], "0.2.0");
    unload.await.unwrap().unwrap();
    let unloaded = runtime
        .invoke_module_operation("standalone", "0.2.0", "ping", Value::Null, &operator)
        .await
        .unwrap_err();
    assert_eq!(unloaded.code.as_str(), codes::TRANSPORT_NOT_FOUND);

    let mut mismatched = descriptor(V1);
    mismatched.perm.as_mut().unwrap().ops.insert(
        Operation::Custom("standalone.ping".into()),
        PolicyExpr::Deny,
    );
    // A new store isolates deliberate package disagreement from the prior signed releases.
    let other = signed_store(10);
    other
        .put_with_assets(&mismatched, &[], &[("program.wasm", V1)])
        .await
        .unwrap();
    let loader = WasmModuleLoader::new(other);
    let result = loader.load(&source(version)).await;
    assert_eq!(
        result.err().unwrap().code.as_str(),
        codes::MODULE_IDENTITY_MISMATCH
    );
}

#[tokio::test]
async fn standalone_operations_cannot_mutate_their_modules_declared_entity() {
    let version = "0.3.0";
    let desc = descriptor(WITH_ENTITY);
    assert_eq!(desc.entities[0].name, "note");
    let store = signed_store(9);
    store
        .put_with_assets(&desc, &[], &[("program.wasm", WITH_ENTITY)])
        .await
        .unwrap();

    let bus = Arc::new(EventBus::new(32));
    let host = ServerBuilder::new()
        .with_link_service(InMemoryLinkService::new())
        .with_hot_load_enabled(true)
        .with_module_store(store.clone())
        .with_module_loader(Arc::new(DefaultModuleLoader::new().with_plugin(
            "wasm",
            Arc::new(WasmModuleLoader::new(store).with_event_bus(Some(bus.clone()))),
        )))
        .build_host()
        .unwrap();
    let runtime = host.module_runtime.as_ref().unwrap();
    runtime.load(source(version)).await.unwrap();
    let catalog = host.catalog();
    let row = catalog.creators["note"]
        .create_from_json(json!({"message": "original"}))
        .await
        .unwrap();
    let mut signals = bus.subscribe();
    let operator = caller(vec!["operator".into()]);

    for effect in ["put", "delete"] {
        let denied = runtime
            .invoke_module_operation(
                "standalone",
                version,
                "ping",
                json!({"effect": effect, "id": row["id"]}),
                &operator,
            )
            .await
            .expect_err("an operation without a row scope cannot mutate a declared entity");
        assert_eq!(denied.code.as_str(), codes::VALIDATION_FAILED);
        assert!(denied.params["reason"].as_str().unwrap().contains(effect));
    }
    assert!(matches!(
        signals.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    ));
    let rows = catalog.fetchers["note"]
        .list_as_json(None, None)
        .await
        .unwrap();
    assert_eq!(rows, vec![row]);
}
