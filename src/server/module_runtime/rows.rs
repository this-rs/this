//! Where the rows of a DECLARATIVE entity live.
//!
//! A declarative module (a `ModuleDescriptor` read from a store, no Rust code) is served
//! by [`JsonEntityService`](super::JsonEntityService). Its rows used to live in a
//! `RwLock<IndexMap<Uuid, Value>>` — correct, and lost when the process stops. This module
//! is the seam that makes the store swappable, so the same entity can be served from
//! memory, from `obrain`, or from anything that implements [`RowStore`], **without the
//! routes, the validation or the events changing**.
//!
//! The trait is deliberately small and *entity-scoped*: one instance per declared entity,
//! row operations. Everything above it (validation by the descriptor, `created_at` /
//! `updated_at`, events, REST, filters) stays in `JsonEntityService` — a store is not a
//! place to put business rules.
//!
//! # `patch`, and why the merge is here
//!
//! `update` is a read-modify-write on ONE row: it must merge the validated patch into the
//! stored object **atomically**. Exposing `get` then `replace` would let two concurrent
//! updates overwrite each other's keys. So the store owns the merge ([`RowStore::patch`])
//! and answers with the merged row, which is exactly what the service needs to publish.

use anyhow::{Result, anyhow};
use async_trait::async_trait;
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use this_descriptor::FilterExpr;
use tokio::sync::RwLock;
use uuid::Uuid;

/// A bounded window read backwards through insertion order.
///
/// Rows within each page are still oldest-first, ready to prepend to a chronological
/// view. `next_before` is an opaque, exclusive read cursor, not a row id or a capability;
/// callers must apply the same filter (and authorization) on every request.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RowPage {
    pub rows: Vec<Value>,
    pub next_before: Option<String>,
}

const CURSOR_PREFIX: &str = "row-v1:";

/// Validate before doing any store work, including on an empty store.
pub(super) fn page_bound(before: Option<&str>, limit: usize) -> Result<Option<u64>> {
    if !(1..=1000).contains(&limit) {
        return Err(anyhow!("row page limit must be between 1 and 1000"));
    }
    before
        .map(|cursor| {
            let raw = cursor
                .strip_prefix(CURSOR_PREFIX)
                .ok_or_else(|| anyhow!("invalid row page cursor"))?;
            let bound = raw
                .parse::<u64>()
                .map_err(|_| anyhow!("invalid row page cursor"))?;
            // One canonical spelling: reject signs, whitespace and leading zeroes.
            if raw != bound.to_string() {
                return Err(anyhow!("invalid row page cursor"));
            }
            Ok(bound)
        })
        .transpose()
}

/// `rows` contains at most `limit + 1` matching rows, newest-first.
pub(super) fn finish_page(mut rows: Vec<(u64, Value)>, limit: usize) -> RowPage {
    let has_more = rows.len() > limit;
    rows.truncate(limit);
    let next_before = if has_more {
        rows.last()
            .map(|(position, _)| format!("{CURSOR_PREFIX}{position}"))
    } else {
        None
    };
    RowPage {
        rows: rows.into_iter().rev().map(|(_, row)| row).collect(),
        next_before,
    }
}

/// The rows of one declared entity.
#[async_trait]
pub trait RowStore: Send + Sync {
    /// The row, or `None` if it does not exist (or was deleted).
    async fn get(&self, id: &Uuid) -> Result<Option<Value>>;

    /// Rows in insertion order, `offset` skipped then at most `limit` returned.
    async fn list(&self, limit: Option<usize>, offset: usize) -> Result<Vec<Value>>;

    /// The newest matching rows strictly before `before`, or the newest rows if absent.
    ///
    /// `limit` is in `1..=1000`. Cursors survive appends and deletion of the boundary row;
    /// they are positions, never offsets. Stores that do not implement stable pagination
    /// refuse explicitly rather than silently loading the complete history.
    async fn page_before(
        &self,
        _filter: Option<&FilterExpr>,
        before: Option<&str>,
        limit: usize,
    ) -> Result<RowPage> {
        page_bound(before, limit)?;
        Err(anyhow!("this row store does not support cursor pagination"))
    }

    /// Store a NEW row under `id`. Overwriting an existing id is a caller bug: the service
    /// generates a fresh UUID per create.
    async fn insert(&self, id: Uuid, row: Value) -> Result<()>;

    /// Merge `patch` (an object) into the stored row, atomically, and return the merged
    /// row. `None` = the row does not exist, and nothing was written.
    async fn patch(&self, id: &Uuid, patch: &Value) -> Result<Option<Value>>;

    /// Remove the row. `false` = it was not there.
    async fn remove(&self, id: &Uuid) -> Result<bool>;

    /// Number of rows (used by tests and diagnostics; default = a full `list`).
    async fn count(&self) -> Result<usize> {
        Ok(self.list(None, 0).await?.len())
    }
}

/// One store per declared entity — the injection point a host implements.
///
/// It receives the entity's name and plural (what a store needs to name a table, a
/// collection or a graph label) and never the descriptor: a store must not be able to
/// re-read, let alone reinterpret, the schema it is serving.
pub trait RowStoreFactory: Send + Sync {
    fn for_entity(&self, name: &str, plural: &str) -> Arc<dyn RowStore>;
}

/// The default: rows in memory, one map per entity. Behaviour of every declarative module
/// before this seam existed — nothing survives a restart, and that is now a stated choice
/// instead of a missing feature.
#[derive(Default)]
pub struct MemoryRowStore {
    state: RwLock<MemoryRows>,
}

#[derive(Default)]
struct MemoryRows {
    rows: IndexMap<Uuid, (u64, Value)>,
    /// Never decreases when rows are removed; offsets would skip rows after deletions.
    next_position: u64,
}

impl MemoryRowStore {
    pub fn new() -> Self {
        Self::default()
    }
}

/// A factory of in-memory stores, one per entity.
#[derive(Default)]
pub struct MemoryRowStores;

impl RowStoreFactory for MemoryRowStores {
    fn for_entity(&self, _name: &str, _plural: &str) -> Arc<dyn RowStore> {
        Arc::new(MemoryRowStore::new())
    }
}

#[async_trait]
impl RowStore for MemoryRowStore {
    async fn get(&self, id: &Uuid) -> Result<Option<Value>> {
        Ok(self
            .state
            .read()
            .await
            .rows
            .get(id)
            .map(|(_, row)| row.clone()))
    }

    async fn list(&self, limit: Option<usize>, offset: usize) -> Result<Vec<Value>> {
        let state = self.state.read().await;
        let limit = limit.unwrap_or(usize::MAX);
        Ok(state
            .rows
            .values()
            .skip(offset)
            .take(limit)
            .map(|(_, row)| row.clone())
            .collect())
    }

    async fn page_before(
        &self,
        filter: Option<&FilterExpr>,
        before: Option<&str>,
        limit: usize,
    ) -> Result<RowPage> {
        let before = page_bound(before, limit)?;
        let state = self.state.read().await;
        let mut out = Vec::with_capacity(limit + 1);
        for (position, row) in state.rows.values().rev() {
            if before.is_some_and(|bound| *position >= bound)
                || filter
                    .is_some_and(|filter| !this_descriptor::engine::query::matches(filter, row))
            {
                continue;
            }
            out.push((*position, row.clone()));
            if out.len() > limit {
                break;
            }
        }
        Ok(finish_page(out, limit))
    }

    async fn insert(&self, id: Uuid, row: Value) -> Result<()> {
        let mut state = self.state.write().await;
        // Preserve the existing insertion position if an id is overwritten, just as
        // IndexMap::insert did before cursor pagination existed.
        if let Some((_, stored)) = state.rows.get_mut(&id) {
            *stored = row;
            return Ok(());
        }
        let position = state
            .next_position
            .checked_add(1)
            .ok_or_else(|| anyhow!("row insertion position exhausted"))?;
        state.next_position = position;
        state.rows.insert(id, (position, row));
        Ok(())
    }

    async fn patch(&self, id: &Uuid, patch: &Value) -> Result<Option<Value>> {
        let mut state = self.state.write().await;
        let Some((_, row)) = state.rows.get_mut(id) else {
            return Ok(None);
        };
        if let (Value::Object(target), Value::Object(patch)) = (&mut *row, patch) {
            for (key, value) in patch {
                target.insert(key.clone(), value.clone());
            }
        }
        Ok(Some(row.clone()))
    }

    async fn remove(&self, id: &Uuid) -> Result<bool> {
        Ok(self.state.write().await.rows.shift_remove(id).is_some())
    }

    async fn count(&self) -> Result<usize> {
        Ok(self.state.read().await.rows.len())
    }
}

#[cfg(test)]
pub(super) mod page_tests {
    use super::*;
    use serde_json::json;
    use this_descriptor::FilterOp;

    fn numbers(page: &RowPage) -> Vec<u64> {
        page.rows
            .iter()
            .map(|row| row["n"].as_u64().unwrap())
            .collect()
    }

    /// The same contract for volatile and durable stores. Identical timestamps cannot
    /// be used as cursors, and unrelated rows cannot consume the requested page size.
    pub(crate) async fn assert_page_contract(store: &dyn RowStore) {
        let mut ids = Vec::new();
        for n in 0..7 {
            let id = Uuid::new_v4();
            store
                .insert(
                    id,
                    json!({
                        "n": n, "group": if n % 2 == 0 { "keep" } else { "other" },
                        "created_at": "2026-01-01T00:00:00Z"
                    }),
                )
                .await
                .unwrap();
            ids.push(id);
        }
        let newest = store.page_before(None, None, 2).await.unwrap();
        assert_eq!(numbers(&newest), [5, 6]);
        let middle = store
            .page_before(None, newest.next_before.as_deref(), 2)
            .await
            .unwrap();
        assert_eq!(numbers(&middle), [3, 4], "before is strictly exclusive");
        let older = store
            .page_before(None, middle.next_before.as_deref(), 2)
            .await
            .unwrap();
        assert_eq!(numbers(&older), [1, 2]);
        let oldest = store
            .page_before(None, older.next_before.as_deref(), 2)
            .await
            .unwrap();
        assert_eq!(numbers(&oldest), [0]);
        assert!(oldest.next_before.is_none());

        let filter = FilterExpr::Cmp {
            field: "group".into(),
            op: FilterOp::Eq,
            value: json!("keep"),
        };
        let first = store.page_before(Some(&filter), None, 2).await.unwrap();
        assert_eq!(numbers(&first), [4, 6]);
        assert!(first.next_before.is_some());
        // Appending and deleting both the boundary and an older row must not shift
        // the cursor or make newly appended rows reappear while scrolling backwards.
        store
            .insert(Uuid::new_v4(), json!({ "n": 7, "group": "keep" }))
            .await
            .unwrap();
        assert!(store.remove(&ids[4]).await.unwrap());
        assert!(store.remove(&ids[1]).await.unwrap());
        let last = store
            .page_before(Some(&filter), first.next_before.as_deref(), 2)
            .await
            .unwrap();
        assert_eq!(numbers(&last), [0, 2]);
        assert!(
            last.next_before.is_none(),
            "exactly limit rows is a final page"
        );
        assert_eq!(
            numbers(&store.page_before(None, None, 2).await.unwrap()),
            [6, 7]
        );
        assert!(
            store
                .page_before(None, Some("row-v1:0"), 2)
                .await
                .unwrap()
                .rows
                .is_empty()
        );
        let impossible = FilterExpr::Cmp {
            field: "group".into(),
            op: FilterOp::Eq,
            value: json!("absent"),
        };
        let empty = store.page_before(Some(&impossible), None, 2).await.unwrap();
        assert!(empty.rows.is_empty());
        assert!(empty.next_before.is_none());
        assert_eq!(
            serde_json::from_value::<RowPage>(serde_json::to_value(&first).unwrap()).unwrap(),
            first
        );
    }

    pub(crate) async fn assert_invalid_pages(store: &dyn RowStore) {
        for cursor in [
            "",
            "1",
            "row-v2:1",
            "row-v1:",
            "row-v1:+1",
            "row-v1:-1",
            "row-v1:01",
            "row-v1: 1",
            "row-v1:18446744073709551616",
        ] {
            assert!(
                store.page_before(None, Some(cursor), 2).await.is_err(),
                "accepted {cursor:?}"
            );
        }
        assert!(store.page_before(None, None, 0).await.is_err());
        assert!(store.page_before(None, None, 1001).await.is_err());
        assert!(store.page_before(None, None, 1000).await.is_ok());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(name: &str) -> Value {
        json!({ "id": Uuid::new_v4().to_string(), "name": name })
    }

    #[tokio::test]
    async fn inverse_pages_keep_stable_positions_and_apply_filters_before_limits() {
        let store = MemoryRowStore::new();
        super::page_tests::assert_invalid_pages(&store).await;
        super::page_tests::assert_page_contract(&store).await;
    }

    #[tokio::test]
    async fn legacy_stores_refuse_pages_without_loading_all_rows() {
        // A pre-pagination implementation still compiles, and its default must not
        // degrade into list(None, 0), which would defeat a bounded history request.
        struct LegacyStore;
        #[async_trait]
        impl RowStore for LegacyStore {
            async fn get(&self, _: &Uuid) -> Result<Option<Value>> {
                unreachable!()
            }
            async fn list(&self, _: Option<usize>, _: usize) -> Result<Vec<Value>> {
                panic!("pagination must not list all rows")
            }
            async fn insert(&self, _: Uuid, _: Value) -> Result<()> {
                unreachable!()
            }
            async fn patch(&self, _: &Uuid, _: &Value) -> Result<Option<Value>> {
                unreachable!()
            }
            async fn remove(&self, _: &Uuid) -> Result<bool> {
                unreachable!()
            }
        }
        let error = LegacyStore.page_before(None, None, 10).await.unwrap_err();
        assert!(
            error
                .to_string()
                .contains("does not support cursor pagination")
        );
    }

    #[tokio::test]
    async fn a_stored_row_comes_back_by_id() {
        let store = MemoryRowStore::new();
        let id = Uuid::new_v4();
        store.insert(id, row("Alix")).await.unwrap();
        let got = store.get(&id).await.unwrap().unwrap();
        assert_eq!(got["name"], "Alix");
        assert!(store.get(&Uuid::new_v4()).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn list_keeps_insertion_order_and_honours_the_window() {
        let store = MemoryRowStore::new();
        for name in ["a", "b", "c", "d"] {
            store.insert(Uuid::new_v4(), row(name)).await.unwrap();
        }
        let names = |v: Vec<Value>| {
            v.iter()
                .map(|r| r["name"].as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(store.list(None, 0).await.unwrap()),
            ["a", "b", "c", "d"]
        );
        assert_eq!(names(store.list(Some(2), 1).await.unwrap()), ["b", "c"]);
        assert_eq!(names(store.list(Some(10), 3).await.unwrap()), ["d"]);
    }

    #[tokio::test]
    async fn patch_merges_without_touching_the_other_keys() {
        let store = MemoryRowStore::new();
        let id = Uuid::new_v4();
        store
            .insert(id, json!({ "name": "Alix", "city": "Lyon" }))
            .await
            .unwrap();
        let merged = store
            .patch(&id, &json!({ "city": "Paris", "updated_at": "now" }))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(merged["name"], "Alix", "an untouched key must survive");
        assert_eq!(merged["city"], "Paris");
        assert_eq!(merged["updated_at"], "now");
        // and the store really holds the merged row, not just the answer
        assert_eq!(store.get(&id).await.unwrap().unwrap()["city"], "Paris");
    }

    #[tokio::test]
    async fn patching_an_absent_row_writes_nothing() {
        let store = MemoryRowStore::new();
        assert!(
            store
                .patch(&Uuid::new_v4(), &json!({ "city": "Paris" }))
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(store.count().await.unwrap(), 0);
    }

    #[tokio::test]
    async fn remove_reports_whether_the_row_was_there() {
        let store = MemoryRowStore::new();
        let id = Uuid::new_v4();
        store.insert(id, row("Alix")).await.unwrap();
        assert!(store.remove(&id).await.unwrap());
        assert!(
            !store.remove(&id).await.unwrap(),
            "second remove changes nothing"
        );
        assert_eq!(store.count().await.unwrap(), 0);
    }

    #[tokio::test]
    async fn the_memory_factory_gives_one_independent_store_per_entity() {
        let factory = MemoryRowStores;
        let a = factory.for_entity("customer", "customers");
        let b = factory.for_entity("order", "orders");
        a.insert(Uuid::new_v4(), row("Alix")).await.unwrap();
        assert_eq!(a.count().await.unwrap(), 1);
        assert_eq!(b.count().await.unwrap(), 0, "entities must not share rows");
    }
}
