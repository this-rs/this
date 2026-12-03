#!/usr/bin/env python3
"""Validate the authorization atlas against live Rust catalogues, without I/O to devices.

This is a fail-closed catalogue/JSON checker, not a Rust parser or a native permission
bench. Historical source hashes are references: this script does not recompute Git blobs.
Five corruptions are checked in memory on every run; no fixture or product file is written.
"""

import argparse
import copy
import json
import re
import sys
from pathlib import Path
from urllib.parse import urlparse

HERE = Path(__file__).resolve().parent
PLATFORMS = {"ios", "macos", "linux", "android", "windows", "web"}
# Frozen semantic set, not just a cardinality: a rename at constant count is a delta.
EXPECTED_PERMISSION_STATES = {
    "granted", "denied", "limited", "prompt", "unsupported", "restricted",
    "not_observable", "provisional", "ephemeral", "write_only", "unknown",
}
PLATFORM_STATES = {
    "native_logic_present_unqualified",
    "request_status_separate_handler",
    "request_status_subset_handler",
    "explicit_unsupported",
    "default_unsupported",
    "unconditional_unsupported_stub",
    "unconditional_stub",
    "no_native_backend_in_audited_plugin",
}
OPERATION_KINDS = {
    "inspection", "request", "read", "write", "interactive", "stream_start", "stream_stop"
}
AMBIGUOUS = {
    "", "none", "n/a", "na", "unknown", "unspecified", "tbd", "todo", "all",
    "generic", "same as above", "see above", "verified", "ok", "done", "no known gaps",
}
POSITIVE_RUNTIME_CLAIMS = {
    "hardware_verified", "device_verified", "runtime_verified", "signed_archive_verified",
    "distribution_verified", "all_verified",
}
DELTA_QUALIFICATIONS = {
    "current_worktree_diff_reviewed_not_signed_device_runtime_verified",
    "worktree_code_contract_not_device_verified",
    "worktree_code_contract_not_device_runtime_verified",
}
QUALIFICATIONS = DELTA_QUALIFICATIONS | {
    "not_performed",
    "static_source_review_only_no_device_qualification",
    "static_source_review_only_no_runtime_or_device_claim",
    "code_present_in_worktree_parent_validation_pending",
    "added_pure_types_tests_not_device_qualification",
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def unique(values, name):
    require(len(values) == len(set(values)), "duplicate " + name)


def pairs_without_duplicates(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, "duplicate JSON object key: " + key)
        result[key] = value
    return result


def read_json(path):
    return json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=pairs_without_duplicates)


def meaningful(text, label):
    require(isinstance(text, str), label + " must be text")
    require(text.strip().casefold() not in AMBIGUOUS and len(text.strip()) >= 12,
            label + " is empty or ambiguous")


def text_list(values, label):
    require(isinstance(values, list) and values, label + " must be a nonempty list")
    for value in values:
        meaningful(value, label)
    unique(values, label)


def strip_comments(source):
    """Keep quoted Rust strings intact; remove line/nested block comments only."""
    out, i, depth, quoted = [], 0, 0, False
    while i < len(source):
        pair = source[i:i + 2]
        char = source[i]
        if depth:
            if pair == "/*":
                depth += 1
                i += 2
            elif pair == "*/":
                depth -= 1
                i += 2
                out.append(" ")
            else:
                if char == "\n":
                    out.append("\n")
                i += 1
        elif quoted:
            out.append(char)
            i += 1
            if char == "\\" and i < len(source):
                out.append(source[i])
                i += 1
            elif char == '"':
                quoted = False
        elif pair == "//":
            end = source.find("\n", i)
            i = len(source) if end < 0 else end
        elif pair == "/*":
            depth = 1
            i += 2
        else:
            out.append(char)
            quoted = char == '"'
            i += 1
    require(depth == 0, "unterminated Rust block comment")
    return "".join(out)


def serde_unit_enum(source, name):
    """Read this repository's snake_case unit enum syntax; reject richer syntax."""
    source = strip_comments(source)
    enum = re.search(r"pub enum " + re.escape(name) + r"\s*\{([^{}]*)\}", source, re.S)
    require(enum is not None, "unit enum not found or unsupported syntax: " + name)
    prefix = source[:enum.start()]
    require(re.search(r'#\[serde\(rename_all\s*=\s*"snake_case"\)\]\s*$', prefix),
            name + " must declare snake_case serde names")
    body, result = enum.group(1), {}
    variant = re.compile(r'\s*((?:#\[[^\]]*\]\s*)*)([A-Z][A-Za-z0-9_]*)\s*(?:,|$)')
    offset = 0
    while offset < len(body):
        if not body[offset:].strip():
            break
        match = variant.match(body, offset)
        require(match is not None, "unsupported enum variant syntax in " + name)
        attributes, rust_name = match.group(1, 2)
        override = re.search(r'serde\(rename\s*=\s*"([^"]+)"\)', attributes)
        # Serde's enum snake_case inserts an underscore before each noninitial uppercase.
        wire = override.group(1) if override else re.sub(r"(?<!^)([A-Z])", r"_\1", rust_name).lower()
        require(rust_name not in result and wire not in result.values(), "duplicate enum variant")
        result[rust_name] = wire
        offset = match.end()
    require(result, "empty enum " + name)
    return result


def live_catalogues(repo):
    platform = repo / "crates/this-platform/src"
    capability = (platform / "capability.rs").read_text(encoding="utf-8")
    variants = serde_unit_enum(capability, "Capability")
    all_match = re.search(r"pub const ALL[^=]*=\s*\[(.*?)\];", strip_comments(capability), re.S)
    require(all_match is not None, "Capability::ALL not found")
    all_names = re.findall(r"Capability::([A-Za-z0-9_]+)", all_match.group(1))
    unique(all_names, "Capability::ALL entry")
    require(set(all_names) == set(variants), "Capability::ALL differs from enum/serde variants")
    bridge = strip_comments((platform / "device_bridge.rs").read_text(encoding="utf-8"))
    match = re.search(r"pub const METHODS[^=]*=\s*&?\[(.*?)\];", bridge, re.S)
    require(match is not None, "device_bridge::METHODS not found")
    names = re.findall(r'"([A-Za-z0-9_]+)"', match.group(1))
    remainder = re.sub(r'"[A-Za-z0-9_]+"|[\s,]', "", match.group(1))
    require(not remainder, "unsupported METHODS syntax; catalogue was not guessed")
    unique(names, "METHODS entry")
    semantics = (platform / "authorization.rs").read_text(encoding="utf-8")
    return {
        "capabilities": set(variants.values()),
        "methods": set(names),
        "models": set(serde_unit_enum(semantics, "AuthorizationModel").values()),
        "observations": set(serde_unit_enum(semantics, "ObservationKind").values()),
        "request_guidance": set(serde_unit_enum(semantics, "RequestGuidance").values()),
        "permission_states": set(serde_unit_enum(bridge, "PermissionState").values()),
    }


def proof_reference(proof, files, label):
    require(isinstance(proof, dict), "invalid proof: " + label)
    require(proof.get("source_file") in files, "unknown source file in " + label)
    line = proof.get("line")
    require(type(line) is int and line > 0, "invalid source line in " + label)


def existing_relative_source(repo, value):
    path = Path(value)
    return not path.is_absolute() and ".." not in path.parts and (repo / path).is_file()


def no_positive_runtime_claim(value):
    """Reject positive structured qualification claims, not prose disclaimers."""
    if isinstance(value, dict):
        for key, item in value.items():
            require(not (key in POSITIVE_RUNTIME_CLAIMS and item not in (False, None, "not_performed")),
                    "positive runtime/hardware claim: " + key)
            if key in {"qualification", "implementation_qualification", "runtime_verification"}:
                require(isinstance(item, str) and item in QUALIFICATIONS,
                        "unsupported structured qualification: " + key)
            no_positive_runtime_claim(item)
    elif isinstance(value, list):
        for item in value:
            no_positive_runtime_claim(item)
    elif isinstance(value, str):
        require(value.casefold() not in POSITIVE_RUNTIME_CLAIMS,
                "positive runtime/hardware qualification is not source evidence")


def validate(data, live, repo, inherited_source_ids):
    require(data.get("schema") == "this-native-authorizations/v1", "unknown schema")
    require(data.get("expected_counts") == {"capabilities": 22, "methods": 85}, "wrong expected counts")
    caps, methods = data["capabilities"], data["methods"]
    cap_names, method_names = [c["name"] for c in caps], [m["method"] for m in methods]
    unique(cap_names, "capability")
    unique(method_names, "method")
    require(len(caps) == 22 and set(cap_names) == live["capabilities"], "capabilities differ from live enum/serde/ALL")
    require(len(methods) == 85 and set(method_names) == live["methods"], "methods differ from live METHODS")
    no_positive_runtime_claim(data)

    sources = data["sources"]
    source_ids = [s["id"] for s in sources]
    unique(source_ids, "documentation source id")
    unique([s["url"].rstrip("/") for s in sources], "documentation URL")
    for source in sources:
        url = urlparse(source["url"])
        require(url.scheme == "https" and url.hostname and not url.username and not url.password,
                "documentation source must be HTTPS without credentials")
        require(source["runtime_verification"] == "not_performed", "documentation is not runtime verification")
        require(source["source_type"] == "official_documentation", "unexpected documentation qualification")
    source_ids = set(source_ids)

    files = data["source_files"]
    require(isinstance(files, dict) and files, "empty source file registry")
    for ref, file in files.items():
        require(file["repository"] == "this", "unexpected source repository: " + ref)
        require(re.fullmatch(r"[0-9a-f]{40}", file["revision"]), "invalid source revision")
        require(re.fullmatch(r"[0-9a-f]{64}", file["sha256"]), "invalid historical source hash")
        require(existing_relative_source(repo, file["path"]), "unsafe or missing source path: " + file["path"])

    for guard in data["known_native_version_guards"]:
        require(existing_relative_source(repo, guard["path"]), "unknown native version guard source")
        meaningful(guard["fact"], "native version guard fact")
        require(guard["kind"] in {"audited_code_configuration_not_fresh_build", "audited_source_guard"},
                "version guard is not a fresh native runtime measurement")

    profiles = data["baseline_platform_profiles"]
    require(isinstance(profiles, dict) and profiles, "empty platform profile registry")
    for profile in profiles.values():
        require(set(profile) == PLATFORMS, "incomplete or unknown platform in profile")
        require(set(profile.values()) <= PLATFORM_STATES, "unqualified/unknown platform evidence state")
        for platform in ("android", "windows", "web"):
            require(profile[platform] == "no_native_backend_in_audited_plugin", "invented native backend")

    for capability in caps:
        label = "capability " + capability["name"]
        meaningful(capability["scope"], label + " scope")
        text_list(capability["known_gaps"], label + " known_gaps")
        require(set(capability["sources"]) <= source_ids, "unknown documentation source in " + label)
        require(set(capability["inherited_apple_source_ids"]) <= inherited_source_ids,
                "unknown inherited Apple source in " + label)
        require(capability["implementation_qualification"] == "static_source_review_only_no_device_qualification",
                "capability claims unsupported runtime verification")
        require(capability["module_authority"] == "host_consent_required_for_data_and_effects_never_derived_from_this_document",
                "capability must not grant module authority")
        for key in ("baseline_status_method", "baseline_request_method"):
            require(capability[key] is None or capability[key] in live["methods"], "unknown selector in " + label)
        delta = capability.get("worktree_delta")
        if delta:
            meaningful(delta["fact"], label + " worktree delta")
            require(delta["qualification"] in DELTA_QUALIFICATIONS, "invalid delta qualification")
            require(delta["paths"] and all(existing_relative_source(repo, path) for path in delta["paths"]),
                    "worktree delta source path not found")

    by_method = {}
    for method in methods:
        label = "method " + method["method"]
        by_method[method["method"]] = method
        meaningful(method["scope"], label + " scope")
        text_list(method["known_gaps"], label + " known_gaps")
        require(method["operation_kind"] in OPERATION_KINDS, "unknown operation kind")
        refs = method["capability_contract_refs"]
        require(refs and set(refs) <= set(cap_names), "unknown capability reference in " + label)
        unique(refs, label + " capability reference")
        require(method["capabilities"] == refs, "divergent capability aliases in " + label)
        require(method["baseline_platform_profile"] in profiles, "unknown platform profile in " + label)
        proof_reference(method["baseline_contract_proof"], files, label)
        for platform, evidence in method["baseline_platform_evidence"].items():
            require(platform in PLATFORMS, "unknown platform evidence")
            if "proof" in evidence:
                proof_reference(evidence["proof"], files, label + "/" + platform)
            require(set(evidence.get("capabilities", [])) <= set(cap_names), "unknown subset capability")
        derivation = method["baseline_primary_capability_derivation"]
        if derivation["kind"] == "fixed":
            require(derivation["capability"] in refs, "missing primary capability in " + label)
        else:
            require(derivation["kind"] == "argument" and derivation["field"] == "capability",
                    "unknown capability derivation")

    framework = data["framework_contract"]
    require(existing_relative_source(repo, framework["path"]), "missing framework contract source")
    require(set(framework["models"]) == live["models"], "models differ from live serde enum")
    require(set(framework["observations"]) == live["observations"], "observations differ from live serde enum")
    require(set(framework["request_guidance_values"]) == live["request_guidance"],
            "request guidance differs from live serde enum")
    require(framework["permission_states_count"] == len(live["permission_states"]), "permission state count differs")
    require(live["permission_states"] == EXPECTED_PERMISSION_STATES, "permission state names differ")
    require("grants_module_consent=false" in framework["metadata_fields"], "observation must not grant consent")
    require("authority=observation_only" in framework["metadata_fields"], "invalid observation authority")
    require("revocation=recheck_at_use" in framework["metadata_fields"], "revocation check not documented")
    expected_composites = {
        "speechStreamStart": ["speech", "microphone"],
        "speechTranscribeFile": ["speech"],
        "cameraRecordVideo": ["camera"],
    }
    require(framework["composite_operations"] == expected_composites, "incorrect composite requirements")
    for name, requirements in expected_composites.items():
        require(by_method[name]["capability_contract_refs"] == requirements, "method composite scope differs")
    policy = data["qualification_policy"]
    require(set(policy["no_backend"]) == {"android", "windows", "web"}, "unsupported backend disclaimer missing")
    meaningful(framework["host_gap"], "remaining host integration gap")
    require("recheck" in policy["revocation"], "revocation policy missing")
    return {"capabilities": len(caps), "methods": len(methods), "sources": len(sources),
            "source_files": len(files), "platform_profiles": len(profiles)}


def negative_tests(data, live, repo, inherited_ids):
    cases = []
    duplicate = copy.deepcopy(data)
    duplicate["capabilities"][1] = copy.deepcopy(duplicate["capabilities"][0])
    cases.append(("duplicate_capability", duplicate))
    removed = copy.deepcopy(data)
    removed["methods"].pop()
    cases.append(("missing_live_method", removed))
    profile = copy.deepcopy(data)
    profile["methods"][0]["baseline_platform_profile"] = "NONEXISTENT-PROFILE"
    cases.append(("unknown_platform_profile", profile))
    source = copy.deepcopy(data)
    source["capabilities"][0]["sources"] = ["NONEXISTENT-SOURCE"]
    cases.append(("unknown_documentation_source", source))
    refused = []
    for label, bad in cases:
        try:
            validate(bad, live, repo, inherited_ids)
        except ValueError:
            refused.append(label)
        else:
            raise ValueError("negative guard unexpectedly accepted " + label)
    changed_live = copy.deepcopy(live)
    changed_live["permission_states"].remove("unknown")
    changed_live["permission_states"].add("same_count_but_unknown_semantics")
    try:
        validate(data, changed_live, repo, inherited_ids)
    except ValueError:
        refused.append("same_count_permission_state_replacement")
    else:
        raise ValueError("negative guard accepted a same-count permission-state replacement")
    return refused


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", type=Path, default=HERE.parents[1],
                        help="This checkout whose current Rust catalogues are checked")
    parser.add_argument("--json", type=Path, default=HERE / "authorizations.json",
                        help="authorization atlas to validate; never modified")
    args = parser.parse_args()
    repo = args.repo.resolve()
    data = read_json(args.json)
    inherited = read_json(HERE / "sources-apple.json")
    inherited_ids = {source["id"] for source in inherited["sources"]}
    live = live_catalogues(repo)
    counts = validate(data, live, repo, inherited_ids)
    negatives = negative_tests(data, live, repo, inherited_ids)
    print(json.dumps({"result": "PASS", **counts, "catalogues": "live_Rust_enum_serde_ALL_METHODS",
                      "negative_guards_refused": negatives, "historical_hashes_recomputed": False,
                      "runtime_or_hardware_tests": "not_performed", "network": "not_used",
                      "product_or_fixture_writes": "none"}, sort_keys=True))


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, TypeError, OSError) as error:
        print("FAIL: " + str(error), file=sys.stderr)
        raise SystemExit(1)
