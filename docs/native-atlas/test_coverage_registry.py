#!/usr/bin/env python3
"""Independent anti-loss tests for the finite native-reference registry.

Run with Python 3.13: ``python3.13 -m unittest discover -s docs/native-atlas
-p test_coverage_registry.py -v``. No network, product build, MCP or database write.
Negative tests are deliberately NOT expectedFailure: an accepted loss is a failure.
Domain-task creation may still be in progress, hence the baseline uses
``build(allow_partial=True)`` and ``validate(require_tasks=False)``.
"""
from __future__ import annotations

import copy
from contextlib import contextmanager
import importlib.util
import json
from pathlib import Path
import shutil
import tempfile
import unittest
from unittest.mock import patch


HERE = Path(__file__).resolve().parent
SPEC = importlib.util.spec_from_file_location("native_coverage_registry_under_test", HERE / "coverage_registry.py")
assert SPEC is not None and SPEC.loader is not None
registry = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(registry)

# Independent frozen catalogue expectations; do not derive these from the same
# files which the generator and its validator both consume.
CAPABILITIES = set("""
notifications camera microphone location location_always clipboard share
live_activity contacts photos_pick photos files_pick bluetooth gyroscope
motion_activity calendar health face_id speech image_generation nfc local_network
""".split())
METHODS = set("""
status gyroscopeSample bluetoothScan bluetoothState bluetoothConnect
bluetoothDisconnect bluetoothServices bluetoothRead bluetoothWrite
bluetoothSubscribe bluetoothNotifications captureStatus captureRequest
cameraCapturePhoto cameraRecordVideo microphoneStart microphoneStop
microphoneStreamStart microphoneStreamRead microphoneStreamStop
notificationsStatus notificationsRequest notificationsPost notificationsCancel
notificationsSchedule notificationsPending liveActivityStatus liveActivityStart
liveActivityUpdate liveActivityEnd clipboardRead clipboardWrite shareText shareItem
contactsStatus contactsRequest contactsList contactsGet contactsSearch contactsCreate
photosStatus photosRequest photosPick photosList photosRead filesPick filesRead
filesWrite calendarStatus calendarRequest calendarEvents calendarCreateEvent
calendarCalendars calendarUpdateEvent calendarDeleteEvent healthStatus healthRequest
healthQuantitySample healthWorkouts faceIdStatus faceIdConfirm speechStatus
speechRequest speechTranscribeFile speechStreamStart speechStreamStop nfcStatus
nfcReadOnce nfcWrite localNetworkStatus localNetworkBrowse localNetworkResolve
localNetworkAdvertise localNetworkUnadvertise locationRequest locationStatus
locationSample locationStreamStart locationStreamStop locationRecent
motionActivityStatus motionActivityRequest motionStepsSample motionDistance imageGenerate
""".split())
SURFACES = (
    {f"AP-{i:02}" for i in range(1, 28)}
    | {f"APX-{i:02}" for i in range(1, 8)}
    | {f"AD-{i:02}" for i in range(1, 12)}
    | {f"WN-{i:02}" for i in range(1, 4)}
    | {f"LX-{i:02}" for i in range(1, 7)}
    | {"UX-01", "WB-01", "WB-02", "XR-01"}
    | {f"FW-{i:02}" for i in range(1, 5)}
    | {f"GW-{i:02}" for i in range(1, 8)}
    | {f"OT-{i:02}" for i in range(1, 7)}
    | {"RC-01", "RC-02"}
)


def load(name):
    return json.loads((HERE / name).read_text())


def by_key(inventory):
    return {n["key"]: n for n in inventory["nodes"]}


def first(inventory, kind):
    return next(n for n in inventory["nodes"] if n["kind"] == kind)


def remove_subtree(inventory, key):
    removed = {key}
    while True:
        additions = {n["key"] for n in inventory["nodes"] if n["parent"] in removed} - removed
        if not additions:
            break
        removed.update(additions)
    inventory["nodes"] = [n for n in inventory["nodes"] if n["key"] not in removed]


class CoverageRegistryTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.baseline = registry.build(allow_partial=True)
        registry.validate(cls.baseline, require_tasks=False)
        cls.catalogs = load("coverage-catalogs.json")["catalogs"]

    def fresh(self):
        return copy.deepcopy(self.baseline)

    def assert_rejected(self, inventory, *, require_tasks=False):
        # A validator exception is the contract, not any specific English error text.
        with self.assertRaises(ValueError):
            registry.validate(inventory, require_tasks=require_tasks)

    def catalog_fixture(self, inventory):
        catalog = next(c for c in self.catalogs if c["id"] == "android-core-manifest")
        node = by_key(inventory)["catalog:" + catalog["id"]]
        return catalog, node

    def variant_fixture(self, inventory):
        catalog, _ = self.catalog_fixture(inventory)
        row = next(r for r in catalog["records"] if len(r.get("declarations", [])) > 1)
        node = by_key(inventory)["catalog-entry:" + catalog["id"] + ":" + row["id"]]
        return row, node

    @contextmanager
    def frozen_input_copy(self):
        """Real bytes and lock in /tmp: do not mock away the trust boundary."""
        self.assertTrue((HERE / "coverage-input-lock.json").is_file(), "versioned input lock is required")
        with tempfile.TemporaryDirectory(prefix="native-coverage-input-test-") as temporary:
            target = Path(temporary)
            # Include the lock and any future flat input added to the register.
            for path in HERE.iterdir():
                if path.is_file():
                    shutil.copy2(path, target / path.name)
            with patch.object(registry, "HERE", target):
                # First prove the same frozen inputs are valid; no unrelated
                # missing task/file may make the subsequent negative test pass.
                registry.validate(registry.build(allow_partial=True), require_tasks=True)
                yield target

    def mutate_frozen_input(self, filename, mutate):
        with self.frozen_input_copy() as target:
            path = target / filename
            data = json.loads(path.read_text())
            mutate(data)
            path.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n")
            with self.assertRaises(ValueError):
                inv = registry.build(allow_partial=True)
                registry.validate(inv, require_tasks=True)

    def test_baseline_has_exact_frozen_77_22_85_sets(self):
        self.assertEqual((len(SURFACES), len(CAPABILITIES), len(METHODS)), (77, 22, 85))
        for kind, prefix, expected in [
            ("surface", "surface:", SURFACES),
            ("capability", "capability:", CAPABILITIES),
            ("operation", "operation:", METHODS),
        ]:
            with self.subTest(kind=kind):
                actual = {n["key"].removeprefix(prefix) for n in self.baseline["nodes"] if n["kind"] == kind}
                self.assertEqual(actual, expected)

    def test_build_preserves_all_1694_cells_without_support_claim(self):
        surfaces = [n for n in self.baseline["nodes"] if n["kind"] == "surface"]
        self.assertEqual(sum(len(n["data"]["capability_obligations"]) for n in surfaces), 1694)
        for n in surfaces:
            self.assertEqual(set(n["data"]["capability_obligations"]), CAPABILITIES)
            for value in n["data"]["capability_obligations"].values():
                self.assertEqual(value["status"], "requires_profile_specific_audit")

    def test_missing_surface_capability_cell_is_rejected(self):
        inv = self.fresh()
        del first(inv, "surface")["data"]["capability_obligations"]["camera"]
        self.assert_rejected(inv)

    def test_each_exact_catalogue_loss_is_rejected(self):
        for kind in ["surface", "capability", "operation"]:
            with self.subTest(kind=kind):
                inv = self.fresh()
                lost = first(inv, kind)
                inv["nodes"].remove(lost)
                self.assert_rejected(inv)

    def test_lost_leaf_case_is_rejected(self):
        inv = self.fresh()
        inv["nodes"].remove(first(inv, "case"))
        self.assert_rejected(inv)

    def test_lost_domain_and_all_its_cases_is_rejected(self):
        inv = self.fresh()
        remove_subtree(inv, first(inv, "domain")["key"])
        self.assert_rejected(inv)

    def test_lost_unreferenced_official_source_is_rejected(self):
        inv = self.fresh()
        referenced = {ref for n in inv["nodes"] for ref in n["source_keys"] + n["reference_keys"]}
        lost = next(n for n in inv["nodes"] if n["kind"] == "source" and n["key"] not in referenced)
        inv["nodes"].remove(lost)
        self.assert_rejected(inv)

    def test_lost_source_review_record_is_rejected(self):
        inv = self.fresh()
        node = next(n for n in inv["nodes"] if n["kind"] == "source" and len(n["data"]["records"]) > 1)
        node["data"]["records"].pop()
        self.assert_rejected(inv)

    def test_case_without_sources_is_rejected(self):
        inv = self.fresh()
        first(inv, "case")["source_keys"] = []
        self.assert_rejected(inv)

    def test_lost_required_case_task_is_rejected_even_during_partial_import(self):
        # Build a coherent fixture mapping and first prove its positive baseline.
        # This avoids a false-positive caused by some *other* unmapped domain.
        # These fixture UUIDs are not claimed to be real PO entities.
        fixture_task = "00000000-0000-4000-8000-000000000001"
        original_read = registry.read
        original_exists = Path.exists
        tasks = {
            d["id"]: fixture_task
            for name in registry.DOMAIN_FILES
            if (HERE / name).exists()
            for d in original_read(name)["domains"]
        }
        def coherent_read(name):
            return copy.deepcopy(tasks) if name == "coverage-domain-tasks.json" else original_read(name)
        def exists(path):
            return True if path == HERE / "coverage-domain-tasks.json" else original_exists(path)
        with patch.object(registry, "read", side_effect=coherent_read), patch.object(Path, "exists", exists):
            inv = registry.build(allow_partial=True)
            registry.validate(inv, require_tasks=True)
            first(inv, "case")["task_refs"] = []
            self.assert_rejected(inv, require_tasks=True)

    def test_lost_existing_surface_task_is_rejected(self):
        inv = self.fresh()
        first(inv, "surface")["task_refs"] = []
        self.assert_rejected(inv)

    def test_malformed_task_identifier_is_rejected(self):
        inv = self.fresh()
        first(inv, "case")["task_refs"] = ["not-a-canonical-po-uuid"]
        self.assert_rejected(inv)

    def test_parent_cycle_is_rejected(self):
        inv = self.fresh()
        case = first(inv, "case")
        domain = by_key(inv)[case["parent"]]
        domain["parent"] = case["key"]
        self.assert_rejected(inv)

    def test_existing_but_wrong_parent_kind_is_rejected(self):
        inv = self.fresh()
        first(inv, "case")["parent"] = "group:domains"
        self.assert_rejected(inv)

    def test_missing_reference_is_rejected(self):
        inv = self.fresh()
        first(inv, "case")["reference_keys"].append("surface:does-not-exist")
        self.assert_rejected(inv)

    def test_source_reference_to_existing_non_source_is_rejected(self):
        inv = self.fresh()
        first(inv, "case")["source_keys"] = [first(inv, "surface")["key"]]
        self.assert_rejected(inv)

    def test_lost_declared_surface_reference_is_rejected(self):
        inv = self.fresh()
        node = next(n for n in inv["nodes"] if n["kind"] == "domain" and n["reference_keys"])
        node["reference_keys"].pop()
        self.assert_rejected(inv)

    def test_direct_runtime_claim_is_rejected(self):
        inv = self.fresh()
        first(inv, "catalog_entry")["runtime_qualified"] = True
        self.assert_rejected(inv)

    def test_nested_catalog_runtime_claim_is_rejected(self):
        inv = self.fresh()
        first(inv, "catalog_entry")["data"]["runtime_qualified"] = True
        self.assert_rejected(inv)

    def test_fake_case_implementation_claim_is_rejected(self):
        inv = self.fresh()
        first(inv, "case")["data"]["implementation_status"] = "hardware_verified"
        self.assert_rejected(inv)

    def test_fake_surface_support_claim_is_rejected(self):
        inv = self.fresh()
        first(inv, "surface")["data"]["capability_obligations"]["camera"]["status"] = "implemented_and_hardware_verified"
        self.assert_rejected(inv)

    def test_lost_aosp_permission_entry_is_rejected(self):
        inv = self.fresh()
        inv["nodes"].remove(first(inv, "catalog_entry"))
        self.assert_rejected(inv)

    def test_lost_entire_catalogue_is_rejected(self):
        inv = self.fresh()
        remove_subtree(inv, first(inv, "catalog")["key"])
        self.assert_rejected(inv)

    def test_builder_preserves_every_catalogue_entry_and_conditional_declaration(self):
        index = by_key(self.baseline)
        for cat in self.catalogs:
            actual = {n["data"]["id"] for n in self.baseline["nodes"] if n["kind"] == "catalog_entry" and n["parent"] == "catalog:" + cat["id"]}
            self.assertEqual(actual, {r["id"] for r in cat["records"]})
            for row in cat["records"]:
                self.assertEqual(index["catalog-entry:" + cat["id"] + ":" + row["id"]]["data"], row)

    def test_lost_conditional_variant_of_same_permission_is_rejected(self):
        inv = self.fresh()
        original, node = self.variant_fixture(inv)
        self.assertGreater(len(original["declarations"]), 1)
        node["data"]["declarations"].pop()
        self.assert_rejected(inv)

    def test_lost_feature_flag_condition_is_rejected(self):
        inv = self.fresh()
        node = next(n for n in inv["nodes"] if n["kind"] == "catalog_entry" and any("featureFlag" in d["attributes"] for d in n["data"].get("declarations", [])))
        declaration = next(d for d in node["data"]["declarations"] if "featureFlag" in d["attributes"])
        del declaration["attributes"]["featureFlag"]
        self.assert_rejected(inv)

    def test_changed_protection_level_is_rejected(self):
        inv = self.fresh()
        _, node = self.variant_fixture(inv)
        node["data"]["declarations"][0]["attributes"]["protectionLevel"] = "normal"
        self.assert_rejected(inv)

    def test_permission_group_loss_is_rejected(self):
        inv = self.fresh()
        _, node = self.catalog_fixture(inv)
        self.assertTrue(node["data"]["permission_groups"])
        node["data"]["permission_groups"].pop()
        self.assert_rejected(inv)

    def test_catalogue_provenance_hash_tamper_is_rejected(self):
        inv = self.fresh()
        _, node = self.catalog_fixture(inv)
        node["data"]["source_sha256"] = "0" * 64
        self.assert_rejected(inv)

    def test_lost_catalogue_limitations_are_rejected(self):
        inv = self.fresh()
        _, node = self.catalog_fixture(inv)
        node["data"]["limitations"] = []
        self.assert_rejected(inv)

    def test_lost_case_uncertainties_are_rejected(self):
        inv = self.fresh()
        node = next(n for n in inv["nodes"] if n["kind"] == "case" and n["data"].get("uncertainties"))
        node["data"]["uncertainties"] = []
        self.assert_rejected(inv)

    def test_lost_domain_limitations_are_rejected(self):
        inv = self.fresh()
        node = next(n for n in inv["nodes"] if n["kind"] == "domain" and n["data"].get("coverage_limitations"))
        node["data"]["coverage_limitations"] = []
        self.assert_rejected(inv)

    def test_domain_document_axis_and_code_provenance_are_not_dropped(self):
        # Preserve top-level metadata, not necessarily a particular internal wrapper.
        # Family is the document's natural inventory node; JSON may nest these fields.
        doc = load("coverage-crosscutting.json")
        family = by_key(self.baseline)["family:crosscutting"]
        for field in ["scope", "reference_revision", "axis_catalog", "status_semantics", "code_references", "po_graph_link_contract"]:
            with self.subTest(field=field):
                needle = json.dumps(doc[field], ensure_ascii=False, sort_keys=True)
                def walk(value):
                    if json.dumps(value, ensure_ascii=False, sort_keys=True) == needle:
                        return True
                    if isinstance(value, dict):
                        return any(walk(v) for v in value.values())
                    if isinstance(value, list):
                        return any(walk(v) for v in value)
                    return False
                self.assertTrue(walk(family["data"]), "document metadata lost: " + field)

    def test_lost_evidence_group_and_subtree_are_rejected(self):
        inv = self.fresh()
        remove_subtree(inv, "group:evidence")
        self.assert_rejected(inv)

    def test_closed_world_claim_is_rejected(self):
        inv = self.fresh()
        inv["open_world"] = False
        by_key(inv)[registry.ROOT]["data"]["claims_all_vendor_apis"] = True
        self.assert_rejected(inv)

    def test_duplicate_semantic_key_is_rejected(self):
        inv = self.fresh()
        inv["nodes"].append(copy.deepcopy(first(inv, "case")))
        self.assert_rejected(inv)

    def test_duplicate_case_in_source_is_rejected_at_build(self):
        original_read = registry.read
        def duplicate(name):
            value = original_read(name)
            if name == "coverage-crosscutting.json":
                value["domains"][0]["cases"].append(copy.deepcopy(value["domains"][0]["cases"][0]))
            return value
        with patch.object(registry, "read", side_effect=duplicate):
            with self.assertRaises(ValueError):
                registry.build(allow_partial=True)

    def test_invalid_source_url_in_inventory_is_rejected(self):
        inv = self.fresh()
        first(inv, "source")["data"]["url"] = "file:///private/secret"
        self.assert_rejected(inv)

    def test_source_key_cannot_be_rebound_to_another_valid_url(self):
        inv = self.fresh()
        first(inv, "source")["data"]["url"] = "https://example.invalid/rebound-document"
        self.assert_rejected(inv)

    def test_canonical_url_rejects_bad_hosts_ports_and_credentials(self):
        for value in [
            "javascript:alert(1)", "file:///tmp/source", "https:///missing-host",
            "https://bad host.example/docs", "https://example.com:bad/docs",
            "https://user:password@example.com/docs", "https://example.com:70000/docs",
        ]:
            with self.subTest(url=value):
                with self.assertRaises(ValueError):
                    registry.canonical_url(value)

    def test_source_keys_are_stable_but_version_sections_remain_distinct(self):
        a = registry.source_key(" https://EXAMPLE.COM ")
        self.assertEqual(a, registry.source_key("https://example.com/"))
        self.assertNotEqual(a, registry.source_key("https://example.com/?version=2"))
        self.assertNotEqual(a, registry.source_key("https://example.com/#section"))
        self.assertRegex(a, r"^source:[a-f0-9]{24}$")

    def test_key_sets_are_stable_under_input_reordering(self):
        original_read = registry.read
        def reorder(name):
            value = original_read(name)
            for field in ["surfaces", "capabilities", "methods", "domains", "catalogs", "sources"]:
                if isinstance(value.get(field), list):
                    value[field].reverse()
            for d in value.get("domains", []):
                d["cases"].reverse()
            for c in value.get("catalogs", []):
                c["records"].reverse()
            return value
        with patch.object(registry, "read", side_effect=reorder):
            rebuilt = registry.build(allow_partial=True)
        self.assertEqual(set(by_key(rebuilt)), set(by_key(self.baseline)))

    def test_repeated_builds_are_byte_stable_with_same_inputs(self):
        self.assertEqual(
            json.dumps(self.baseline, sort_keys=True, ensure_ascii=False),
            json.dumps(registry.build(allow_partial=True), sort_keys=True, ensure_ascii=False),
        )

    def test_require_tasks_true_accepts_real_complete_mapping(self):
        result = registry.validate(self.fresh(), require_tasks=True)
        self.assertEqual(result["result"], "PASS")
        for node in self.baseline["nodes"]:
            if node["kind"] in {"domain", "case", "catalog_entry"}:
                self.assertTrue(node["task_refs"], node["key"])

    def test_canonical_json_comparison_does_not_conflate_bool_and_int(self):
        for location in ["envelope", "root_contract", "catalog_payload"]:
            with self.subTest(location=location):
                inv = self.fresh()
                if location == "envelope":
                    inv["open_world"] = 1  # True == 1 in Python, not in JSON.
                elif location == "root_contract":
                    by_key(inv)[registry.ROOT]["data"]["claims_all_vendor_apis"] = 0
                else:
                    first(inv, "catalog_entry")["data"]["runtime_qualified"] = 0
                self.assert_rejected(inv)

    def test_unjustified_runtime_claim_at_inventory_envelope_is_rejected(self):
        inv = self.fresh()
        inv["runtime_qualified"] = True
        self.assert_rejected(inv)

    def test_malformed_inventory_and_collections_raise_value_error(self):
        mutations = {
            "inventory_null": lambda inv: None,
            "inventory_list": lambda inv: [],
            "nodes_null": lambda inv: dict(inv, nodes=None),
            "nodes_string": lambda inv: dict(inv, nodes="not-a-node-list"),
            "node_null": lambda inv: dict(inv, nodes=[None]),
            "node_key_missing": lambda inv: dict(inv, nodes=[{}]),
        }
        for name, mutate in mutations.items():
            with self.subTest(shape=name):
                self.assert_rejected(mutate(self.fresh()))
        for field in ["source_keys", "reference_keys", "task_refs", "data", "parent"]:
            with self.subTest(shape="malformed_case_" + field):
                inv = self.fresh()
                first(inv, "case")[field] = [] if field == "parent" else None
                self.assert_rejected(inv)

    def test_real_input_case_truncation_cannot_replay_its_own_reference(self):
        self.mutate_frozen_input("coverage-crosscutting.json", lambda doc: doc["domains"][0]["cases"].pop())

    def test_real_input_domain_truncation_cannot_replay_its_own_reference(self):
        self.mutate_frozen_input("coverage-crosscutting.json", lambda doc: doc["domains"].pop())

    def test_real_input_source_truncation_cannot_replay_its_own_reference(self):
        self.mutate_frozen_input("sources.json", lambda doc: doc["sources"].pop())

    def test_real_input_aosp_entry_loss_cannot_replay_its_own_reference(self):
        self.mutate_frozen_input("coverage-catalogs.json", lambda doc: doc["catalogs"][0]["records"].pop())

    def test_real_input_feature_flag_variant_loss_cannot_replay_its_own_reference(self):
        def mutate(doc):
            row = next(r for r in doc["catalogs"][0]["records"] if len(r.get("declarations", [])) > 1)
            row["declarations"].pop()
        self.mutate_frozen_input("coverage-catalogs.json", mutate)

    def test_real_input_task_mapping_loss_cannot_replay_its_own_reference(self):
        self.mutate_frozen_input("coverage-domain-tasks.json", lambda doc: doc.pop(next(iter(doc))))

    def test_missing_input_lock_cannot_be_bypassed_by_allow_partial(self):
        with self.frozen_input_copy() as target:
            (target / "coverage-input-lock.json").unlink()
            with self.assertRaises(ValueError):
                registry.build(allow_partial=True)

    def test_malformed_empty_input_lock_is_rejected(self):
        with self.frozen_input_copy() as target:
            (target / "coverage-input-lock.json").write_text("{}\n")
            with self.assertRaises(ValueError):
                registry.build(allow_partial=True)

    def test_every_read_input_is_hash_locked_on_both_public_paths(self):
        # A hard-coded sample of input names could itself forget a newly added
        # catalogue/debt/source file. Observe all actual reads, then change real
        # bytes without changing JSON semantics: only the hash lock can catch it.
        original_read = registry.read
        observed = set()
        def observe(name):
            observed.add(name)
            return original_read(name)
        with patch.object(registry, "read", side_effect=observe):
            registry.build(allow_partial=True)
        observed.discard("coverage-input-lock.json")  # The lock cannot hash itself.
        self.assertIn("coverage-catalogs.json", observed)
        self.assertIn("authorizations.json", observed)
        with self.frozen_input_copy() as target:
            valid_inventory = registry.build(allow_partial=True)
            for name in sorted(observed):
                with self.subTest(input=name):
                    path = target / name
                    original = path.read_bytes()
                    try:
                        path.write_bytes(original + b"\n")
                        with self.assertRaises(ValueError):
                            registry.build(allow_partial=True)
                        with self.assertRaises(ValueError):
                            registry.validate(valid_inventory, require_tasks=True)
                    finally:
                        path.write_bytes(original)

    def test_lock_summary_counts_and_key_set_hash_are_enforced(self):
        for field in ["nodes", "counts", "surface_capability_cells", "semantic_keys_sha256"]:
            with self.subTest(field=field), self.frozen_input_copy() as target:
                path = target / "coverage-input-lock.json"
                lock = json.loads(path.read_text())
                summary = lock["inventory_summary"]
                if field == "counts":
                    summary[field]["case"] -= 1
                elif field == "semantic_keys_sha256":
                    summary[field] = "0" * 64
                else:
                    summary[field] -= 1
                path.write_text(json.dumps(lock) + "\n")
                with self.assertRaises(ValueError):
                    registry.build(allow_partial=True)

    def test_build_preserves_all_open_debts_and_real_refinement_tasks(self):
        doc = load("coverage-open-debts.json")
        mapping = load("coverage-open-debt-tasks.json")
        index = by_key(self.baseline)
        expected = {"obligation:debt:" + row["id"] for row in doc["debts"]}
        actual = {n["key"] for n in self.baseline["nodes"] if n["key"].startswith("obligation:debt:")}
        self.assertEqual(actual, expected)
        self.assertEqual(set(mapping), {row["id"] for row in doc["debts"]})
        for row in doc["debts"]:
            node = index["obligation:debt:" + row["id"]]
            self.assertEqual(node["data"], row)
            self.assertIs(node["runtime_qualified"], False)
            self.assertIs(node["data"]["runtime_qualified"], False)
            self.assertIs(node["data"]["blocking_for_claim"], True)
            self.assertIn(mapping[row["id"]], node["task_refs"])
            self.assertEqual(set(node["reference_keys"]), {"domain:" + ident for ident in row["related_domain_ids"]})

    def test_real_input_debt_loss_cannot_replay_its_own_reference(self):
        self.mutate_frozen_input("coverage-open-debts.json", lambda doc: doc["debts"].pop())


if __name__ == "__main__":
    unittest.main(verbosity=2)
