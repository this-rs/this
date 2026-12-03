#!/usr/bin/env python3
"""Independent, standard-library tests of lossless bounded note storage.

Run: python3.13 -m unittest discover -s docs/native-atlas
     -p test_coverage_storage.py -v

Most tests use a small synthetic logical graph and stub ONLY the already-tested
registry gate. They qualify storage mechanics, not the finite vendor catalogue.
The real frozen inventory is also packed/reconstructed once. UUID constants are
explicit test fixtures, never claimed to have been observed from Project Orchestrator.
No MCP/database/network write and no mutation of the generator.
"""
from __future__ import annotations

import collections
import copy
import hashlib
import json
from pathlib import Path
import unittest
from unittest.mock import patch

import coverage_storage as storage


FIXTURE_UUID = "00000000-0000-4000-8000-000000000001"
OTHER_FIXTURE_UUID = "00000000-0000-4000-8000-000000000002"


def node(key, kind, parent, *, data=None, sources=(), refs=(), tasks=()):
    return dict(key=key, kind=kind, title="Fixture " + key, parent=parent,
                data={} if data is None else data, source_keys=list(sources),
                reference_keys=list(refs), task_refs=list(tasks), runtime_qualified=False)


def fixture_inventory():
    root = storage.registry.ROOT
    nodes = [
        node(root, "root", None),
        node("group:domains", "group", root),
        node("group:sources", "group", root),
        node("group:capabilities", "group", root),
        node("group:obligations", "group", root),
        node("family:fixture", "family", "group:domains"),
        node("obligation:open-world", "obligation", "group:obligations"),
        node("obligation:surface-capability", "obligation", "group:obligations"),
        node("source:fixture", "source", "group:sources", data={"url": "https://example.invalid/fixture"}),
        node("domain:fixture", "domain", "family:fixture", sources=["source:fixture"], tasks=[FIXTURE_UUID]),
        node("case:one", "case", "domain:fixture", data={"boolean": False, "number": 1}, sources=["source:fixture"], tasks=[FIXTURE_UUID]),
        node("case:two", "case", "domain:fixture", data={"unicode": "é / 🛰️ / 日本語"}, sources=["source:fixture"], tasks=[FIXTURE_UUID]),
        node("capability:fixture", "capability", "group:capabilities", sources=["source:fixture"]),
        # Parent and reference target coincide: one physical edge must keep both roles.
        node("operation:fixture", "operation", "capability:fixture", sources=["source:fixture"], refs=["capability:fixture"], tasks=[FIXTURE_UUID]),
    ]
    return {"schema": "storage-unit-fixture/v1", "nodes": nodes}


def parse_document(document):
    return json.loads(document["content"].split("```json\n", 1)[1].rsplit("\n```", 1)[0])


def replace_document_payload(document, raw):
    document["content"] = "# Synthetic storage test\n\n```json\n" + json.dumps(raw, ensure_ascii=False, indent=2) + "\n```\n"
    document["sha256"] = hashlib.sha256(document["content"].encode()).hexdigest()


def inline_document(plan):
    return next(d for d in plan["documents"] if any(p for p in d["pointers"].values()))


class CoverageStorageTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.inventory = fixture_inventory()
        with patch.object(storage.registry, "validate", return_value={"result": "FIXTURE_ONLY"}):
            cls.plan = storage.make_documents(cls.inventory, {})
        cls.actual_inventory = storage.registry.build()
        cls.actual_plan = storage.make_documents(cls.actual_inventory, {})

    def fresh(self):
        return copy.deepcopy(self.plan)

    def pack_fixture(self, inventory=None, existing=None):
        inventory = copy.deepcopy(self.inventory if inventory is None else inventory)
        with patch.object(storage.registry, "validate", return_value={"result": "FIXTURE_ONLY"}) as gate:
            plan = storage.make_documents(inventory, {} if existing is None else existing)
            gate.assert_called_once_with(inventory)
            return plan

    def fixture_layout(self, plan):
        document = next(d for d in plan["documents"] if len(d["pointers"]) > 1)
        rule = {
            "storage_key": document["storage_key"], "sha256": document["sha256"],
            "record_count": len(document["pointers"]),
            "reason": "Synthetic layout fixture only; no scanner is invoked or disabled.",
            "real_secret_detected": False, "scanner_disabled": False,
            "logical_content_changed": False,
        }
        return {"schema": "native-coverage-storage-layout/v1", "separate_aggregates": [rule]}

    def assert_reconstruct_rejected(self, plan):
        with self.assertRaises(ValueError):
            storage.reconstruct(plan["documents"], self.inventory)

    def test_real_inventory_roundtrip_is_exact_and_all_documents_are_bounded(self):
        result = storage.reconstruct(self.actual_plan["documents"], self.actual_inventory)
        self.assertEqual(result["result"], "PASS")
        self.assertEqual(result["reconstructed_logical_nodes"], len(self.actual_inventory["nodes"]))
        self.assertEqual(set(self.actual_plan["bindings"]), {n["key"] for n in self.actual_inventory["nodes"]})
        self.assertTrue(all(len(d["content"].encode()) <= 48 * 1024 for d in self.actual_plan["documents"]))

    def test_fixture_roundtrip_and_bindings_cover_each_key_once(self):
        self.assertEqual(storage.reconstruct(self.plan["documents"], self.inventory)["result"], "PASS")
        keys = [key for d in self.plan["documents"] for key in d["logical_keys"]]
        expected = [n["key"] for n in self.inventory["nodes"]]
        self.assertCountEqual(keys, expected)
        self.assertEqual(len(keys), len(set(keys)))
        self.assertEqual(set(self.plan["bindings"]), set(expected))
        for document in self.plan["documents"]:
            for key, pointer in document["pointers"].items():
                self.assertEqual(self.plan["bindings"][key], {"storage_key": document["storage_key"], "json_pointer": pointer})

    def test_same_fixture_produces_stable_storage_keys_and_content(self):
        self.assertEqual(storage.canonical(self.plan), storage.canonical(self.pack_fixture()))

    def test_shuffling_logical_input_does_not_change_storage_plan(self):
        inv = copy.deepcopy(self.inventory)
        inv["nodes"].reverse()
        self.assertEqual(storage.canonical(self.plan), storage.canonical(self.pack_fixture(inv)))

    def test_existing_note_is_reused_and_no_uuid_is_invented_for_inline_nodes(self):
        key = "case:one"
        plan = self.pack_fixture(existing={key: {"id": FIXTURE_UUID}})
        document = next(d for d in plan["documents"] if d["storage_key"] == key)
        self.assertEqual(document["existing_id"], FIXTURE_UUID)
        self.assertEqual(document["pointers"], {key: ""})
        self.assertTrue(all(set(binding) == {"storage_key", "json_pointer"} for binding in plan["bindings"].values()))

    def test_existing_key_outside_inventory_is_refused(self):
        with self.assertRaises(ValueError):
            self.pack_fixture(existing={"case:outside": {"id": FIXTURE_UUID}})

    def test_existing_note_ids_must_be_present_canonical_uuids(self):
        for row in [{}, {"id": None}, {"id": "not-a-uuid"}, {"id": FIXTURE_UUID.upper()}, {"id": 123}]:
            # Fixture UUID has no alphabetic characters, so use a separate bad uppercase UUID.
            if row == {"id": FIXTURE_UUID.upper()}:
                row = {"id": "AAAAAAAA-0000-4000-8000-000000000001"}
            with self.subTest(existing=row), self.assertRaises(ValueError):
                self.pack_fixture(existing={"case:one": row})

    def test_two_dedicated_keys_cannot_reuse_the_same_note_uuid(self):
        with self.assertRaises(ValueError):
            self.pack_fixture(existing={"case:one": {"id": FIXTURE_UUID}, "case:two": {"id": FIXTURE_UUID}})

    def test_distinct_existing_notes_keep_distinct_bindings(self):
        plan = self.pack_fixture(existing={"case:one": {"id": FIXTURE_UUID}, "case:two": {"id": OTHER_FIXTURE_UUID}})
        self.assertNotEqual(plan["bindings"]["case:one"]["storage_key"], plan["bindings"]["case:two"]["storage_key"])

    def test_missing_document_is_rejected(self):
        plan = self.fresh()
        plan["documents"].remove(inline_document(plan))
        self.assert_reconstruct_rejected(plan)

    def test_duplicate_document_is_rejected(self):
        plan = self.fresh()
        plan["documents"].append(copy.deepcopy(plan["documents"][0]))
        self.assert_reconstruct_rejected(plan)

    def test_wrong_pointer_to_another_existing_node_is_rejected(self):
        plan = self.fresh()
        document = next(d for d in plan["documents"] if len(d["pointers"]) > 1)
        keys = list(document["pointers"])
        document["pointers"][keys[0]] = document["pointers"][keys[1]]
        self.assert_reconstruct_rejected(plan)

    def test_pointer_missing_index_and_malformed_json_raise_value_error(self):
        for mode in ["missing_index", "wrong_type", "malformed_json"]:
            with self.subTest(mode=mode):
                plan = self.fresh()
                document = inline_document(plan)
                if mode == "malformed_json":
                    document["content"] = "# Broken\n```json\n{\n```\n"
                else:
                    key = next(iter(document["pointers"]))
                    document["pointers"][key] = "/logical_nodes/99999999" if mode == "missing_index" else None
                self.assert_reconstruct_rejected(plan)

    def test_modified_logical_content_is_rejected(self):
        plan = self.fresh()
        document = inline_document(plan)
        raw = parse_document(document)
        raw["logical_nodes"][0]["title"] = "Changed without a new inventory"
        replace_document_payload(document, raw)
        self.assert_reconstruct_rejected(plan)

    def test_boolean_and_integer_are_not_conflated_in_reconstruction(self):
        plan = self.fresh()
        document = next(d for d in plan["documents"] if "case:one" in d["pointers"])
        raw = parse_document(document)
        raw["logical_nodes"][int(document["pointers"]["case:one"].split("/")[-1])]["data"]["boolean"] = 0
        replace_document_payload(document, raw)
        self.assert_reconstruct_rejected(plan)

    def test_unbound_duplicate_logical_node_in_content_is_rejected(self):
        plan = self.fresh()
        document = inline_document(plan)
        raw = parse_document(document)
        raw["logical_nodes"].append(copy.deepcopy(raw["logical_nodes"][0]))
        replace_document_payload(document, raw)
        self.assert_reconstruct_rejected(plan)

    def test_wrong_declared_logical_keys_are_rejected(self):
        plan = self.fresh()
        inline_document(plan)["logical_keys"] = []
        self.assert_reconstruct_rejected(plan)

    def test_wrong_document_storage_key_is_rejected(self):
        plan = self.fresh()
        inline_document(plan)["storage_key"] = "storage:forged"
        self.assert_reconstruct_rejected(plan)

    def test_wrong_document_hash_is_rejected(self):
        plan = self.fresh()
        inline_document(plan)["sha256"] = "0" * 64
        self.assert_reconstruct_rejected(plan)

    def test_wrapper_runtime_claim_is_rejected(self):
        plan = self.fresh()
        document = inline_document(plan)
        raw = parse_document(document)
        raw["runtime_qualified"] = True
        replace_document_payload(document, raw)
        self.assert_reconstruct_rejected(plan)

    def test_duplicate_json_object_keys_are_rejected(self):
        plan = self.fresh()
        document = inline_document(plan)
        old = '"runtime_qualified": false'
        self.assertIn(old, document["content"])
        document["content"] = document["content"].replace(old, '"runtime_qualified": true, "runtime_qualified": false', 1)
        document["sha256"] = hashlib.sha256(document["content"].encode()).hexdigest()
        self.assert_reconstruct_rejected(plan)

    def test_nonfinite_json_number_in_wrapper_is_rejected(self):
        plan = self.fresh()
        document = inline_document(plan)
        raw = parse_document(document)
        raw["untrusted_extra"] = float("nan")
        replace_document_payload(document, raw)
        self.assert_reconstruct_rejected(plan)

    def test_utf8_bytes_not_character_count_bound_each_chunk(self):
        inv = copy.deepcopy(self.inventory)
        for i in range(10):
            inv["nodes"].append(node("case:unicode:" + str(i), "case", "domain:fixture", data={"text": "🛰️é" * 90}))
        with patch.object(storage, "MAX_BYTES", 2500):
            plan = self.pack_fixture(inv)
        self.assertGreater(len(plan["documents"]), len(self.plan["documents"]))
        self.assertTrue(all(len(d["content"].encode()) <= 2500 for d in plan["documents"]))

    def test_single_oversized_inline_node_is_refused(self):
        inv = copy.deepcopy(self.inventory)
        inv["nodes"].append(node("case:oversized", "case", "domain:fixture", data={"text": "é" * (48 * 1024)}))
        with self.assertRaises(ValueError):
            self.pack_fixture(inv)

    def test_single_oversized_dedicated_note_is_refused(self):
        inv = copy.deepcopy(self.inventory)
        inv["nodes"][0]["data"]["text"] = "é" * (48 * 1024)
        with self.assertRaises(ValueError):
            self.pack_fixture(inv)

    def test_imported_document_over_byte_limit_is_refused_even_with_a_valid_hash(self):
        plan = self.fresh()
        document = inline_document(plan)
        # Padding outside JSON leaves all recovered logical nodes unchanged.
        # It nevertheless exceeds the actual PO document byte budget, despite
        # a character count below the budget and a correctly recomputed hash.
        document["content"] += "é" * (storage.MAX_BYTES // 2 + 1)
        document["sha256"] = hashlib.sha256(document["content"].encode()).hexdigest()
        self.assertLess(len(document["content"]), storage.MAX_BYTES)
        self.assertGreater(len(document["content"].encode()), storage.MAX_BYTES)
        self.assert_reconstruct_rejected(plan)
        with self.assertRaises(ValueError):
            storage.edges(plan, self.inventory)

    def test_edges_preserve_every_logical_role_and_deduplicate_physical_pairs(self):
        result = storage.edges(self.plan, self.inventory)
        expected = []
        for n in self.inventory["nodes"]:
            if n["parent"]:
                expected.append((n["key"], n["parent"], "note", "logical_parent"))
            expected += [(n["key"], target, "note", "source") for target in n["source_keys"]]
            expected += [(n["key"], target, "note", "reference") for target in n["reference_keys"]]
            expected += [(n["key"], target, "task", "task") for target in n["task_refs"]]
        actual = []
        physical_keys = []
        for edge in result["physical_edges"]:
            physical_keys.append((edge["from_storage_key"], edge["entity_type"], edge["to_key"]))
            for role in edge["logical_roles"]:
                if role["role"] != "storage_parent":
                    actual.append((role["from"], role["to"], edge["entity_type"], role["role"]))
        actual += [(edge["from"], edge["to"], "note", edge["role"]) for edge in result["inline_logical_edges"]]
        self.assertEqual(collections.Counter(actual), collections.Counter(expected))
        self.assertEqual(len(physical_keys), len(set(physical_keys)))
        self.assertTrue(result["inline_logical_edges"])

    def test_forged_binding_to_nonexistent_document_is_rejected(self):
        plan = self.fresh()
        plan["bindings"]["case:one"]["storage_key"] = "storage:ghost"
        with self.assertRaises(ValueError):
            storage.edges(plan, self.inventory)

    def test_forged_binding_pointer_is_rejected_before_edges_are_emitted(self):
        plan = self.fresh()
        plan["bindings"]["case:one"]["json_pointer"] = "/logical_nodes/99999999"
        with self.assertRaises(ValueError):
            storage.edges(plan, self.inventory)

    def test_storage_parent_self_cycle_is_rejected(self):
        plan = self.fresh()
        document = inline_document(plan)
        document["parent_storage_key"] = document["storage_key"]
        with self.assertRaises(ValueError):
            storage.edges(plan, self.inventory)

    def test_logical_cycle_missing_root_or_broken_reference_is_refused_by_registry_gate(self):
        for mutation in ["cycle", "missing_root", "broken_reference"]:
            with self.subTest(mutation=mutation):
                inv = copy.deepcopy(self.actual_inventory)
                if mutation == "cycle":
                    inv["nodes"][0]["parent"] = inv["nodes"][0]["key"]
                elif mutation == "missing_root":
                    inv["nodes"] = [n for n in inv["nodes"] if n["key"] != storage.registry.ROOT]
                else:
                    next(n for n in inv["nodes"] if n["kind"] == "case")["reference_keys"].append("surface:absent")
                with self.assertRaises(ValueError):
                    storage.make_documents(inv, {})

    def test_apply_layout_only_separates_selected_coherent_records_without_loss(self):
        plan = self.fresh()
        layout = self.fixture_layout(plan)
        key = layout["separate_aggregates"][0]["storage_key"]
        original = next(d for d in plan["documents"] if d["storage_key"] == key)
        logical = parse_document(original)["logical_nodes"]
        untouched = {d["storage_key"]: copy.deepcopy(d) for d in plan["documents"] if d["storage_key"] != key}
        unaffected_bindings = {k: copy.deepcopy(v) for k, v in plan["bindings"].items() if k not in original["logical_keys"]}
        before_count = len(plan["documents"])
        result = storage.apply_layout(plan, self.inventory, layout)
        self.assertEqual(len(result["documents"]), before_count - 1 + len(logical))
        documents = {d["storage_key"]: d for d in result["documents"]}
        self.assertNotIn(key, documents)
        for storage_key, document in untouched.items():
            self.assertEqual(documents[storage_key], document)
        for logical_key, binding in unaffected_bindings.items():
            self.assertEqual(result["bindings"][logical_key], binding)
        for original_node in logical:
            logical_key = original_node["key"]
            dedicated = documents[logical_key]
            self.assertEqual(parse_document(dedicated), original_node)
            self.assertEqual(dedicated["pointers"], {logical_key: ""})
            self.assertEqual(result["bindings"][logical_key], {"storage_key": logical_key, "json_pointer": ""})
        self.assertEqual(storage.reconstruct(result["documents"], self.inventory)["result"], "PASS")
        storage.edges(result, self.inventory)

    def test_apply_real_reviewed_layout_keeps_2325_nodes_in_237_documents(self):
        here = Path(__file__).resolve().parent
        existing = json.loads((here / "coverage-storage-existing.json").read_text())
        layout = json.loads((here / "coverage-storage-layout.json").read_text())
        # Local observed-ID mapping is input data, not a new verification of PO.
        baseline = storage.make_documents(self.actual_inventory, existing)
        self.assertEqual(len(baseline["documents"]), 215)
        result = storage.apply_layout(baseline, self.actual_inventory, layout)
        self.assertEqual(len(result["documents"]), 237)
        self.assertEqual(len(result["bindings"]), 2325)
        self.assertEqual(storage.reconstruct(result["documents"], self.actual_inventory)["reconstructed_logical_nodes"], 2325)
        self.assertTrue(all(len(d["content"].encode()) <= 48 * 1024 for d in result["documents"]))
        self.assertEqual(len({d["storage_key"] for d in result["documents"]}), 237)
        storage.edges(result, self.actual_inventory)

    def test_apply_layout_rejects_wrong_schema_key_or_baseline_hash(self):
        for mode in ["schema", "key", "hash"]:
            with self.subTest(mode=mode):
                plan = self.fresh()
                layout = self.fixture_layout(plan)
                if mode == "schema":
                    layout["schema"] = "unknown-layout/v99"
                elif mode == "key":
                    layout["separate_aggregates"][0]["storage_key"] = "storage:missing"
                else:
                    layout["separate_aggregates"][0]["sha256"] = "0" * 64
                with self.assertRaises(ValueError):
                    storage.apply_layout(plan, self.inventory, layout)

    def test_apply_layout_rejects_wrong_or_noninteger_record_count(self):
        for count in [0, -1, None, "3", 3.0]:
            with self.subTest(count=count):
                plan = self.fresh()
                layout = self.fixture_layout(plan)
                self.assertEqual(layout["separate_aggregates"][0]["record_count"], 3)
                layout["separate_aggregates"][0]["record_count"] = count
                with self.assertRaises(ValueError):
                    storage.apply_layout(plan, self.inventory, layout)

    def test_apply_layout_never_accepts_real_secret_scanner_bypass_or_content_change_flags(self):
        for field in ["real_secret_detected", "scanner_disabled", "logical_content_changed"]:
            for value in [True, 0, None, "false"]:
                with self.subTest(field=field, value=value):
                    plan = self.fresh()
                    layout = self.fixture_layout(plan)
                    layout["separate_aggregates"][0][field] = value
                    with self.assertRaises(ValueError):
                        storage.apply_layout(plan, self.inventory, layout)

    def test_apply_layout_refuses_replay_or_duplicate_rule_instead_of_reaggregating(self):
        plan = self.fresh()
        layout = self.fixture_layout(plan)
        result = storage.apply_layout(plan, self.inventory, copy.deepcopy(layout))
        with self.assertRaises(ValueError):
            storage.apply_layout(result, self.inventory, layout)
        plan = self.fresh()
        layout = self.fixture_layout(plan)
        layout["separate_aggregates"].append(copy.deepcopy(layout["separate_aggregates"][0]))
        with self.assertRaises(ValueError):
            storage.apply_layout(plan, self.inventory, layout)

    def test_apply_layout_cannot_hide_a_removed_document(self):
        plan = self.fresh()
        layout = self.fixture_layout(plan)
        selected = layout["separate_aggregates"][0]["storage_key"]
        lost = next(d for d in plan["documents"] if d["storage_key"] != selected)
        plan["documents"].remove(lost)
        with self.assertRaises(ValueError):
            storage.apply_layout(plan, self.inventory, layout)

    def test_apply_layout_cannot_hide_modified_logical_content_even_with_matching_hash(self):
        plan = self.fresh()
        layout = self.fixture_layout(plan)
        rule = layout["separate_aggregates"][0]
        document = next(d for d in plan["documents"] if d["storage_key"] == rule["storage_key"])
        raw = parse_document(document)
        raw["logical_nodes"][0]["title"] = "Unauthorized logical change"
        replace_document_payload(document, raw)
        rule["sha256"] = document["sha256"]
        with self.assertRaises(ValueError):
            storage.apply_layout(plan, self.inventory, layout)


if __name__ == "__main__":
    unittest.main(verbosity=2)
