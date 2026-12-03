#!/usr/bin/env python3
"""Build/validate the finite native-coverage inventory. No network or database writes.

PO persistence is performed through MCP, never by this program. Semantic keys are
not PO UUIDs; coverage-import.json contains only UUIDs observed from MCP responses.

After independently reviewing changed source inputs, explicitly freeze them with
``python3 coverage_registry.py lock-inputs``. This writes only the input lock;
build and validate require it and never regenerate it. SHA256 covers raw bytes,
including task mappings, and the lock also retains the finite inventory summary.
"""
from __future__ import annotations
import argparse
import collections
import functools
import hashlib
import json
from pathlib import Path
import re
import uuid
from urllib.parse import urlsplit, urlunsplit

HERE = Path(__file__).resolve().parent
PLAN = '83144009-8ed6-41fc-86b8-6a3c391a1ede'
PROJECT = '93ac9bec-46e2-4683-b79e-e474c1202e0e'
ROOT = 'native-ref:root:v1'
DOMAIN_FILES = ['coverage-apple.json', 'coverage-platforms.json', 'coverage-crosscutting.json']
INPUT_LOCK = 'coverage-input-lock.json'
INPUT_FILES = (
    'atlas.json', 'sources.json', 'sources-apple.json', 'sources-platforms.json',
    'authorizations.json', 'authorization-validation.json',
    *DOMAIN_FILES, 'coverage-catalogs.json', 'coverage-domain-tasks.json',
    'coverage-open-debts.json', 'coverage-open-debt-tasks.json',
)
GROUPS = {
    'sources': 'Sources officielles et amont', 'surfaces': 'Appareils, surfaces et rôles',
    'capabilities': 'Capacités du contrat This', 'operations': 'Opérations du contrat This',
    'domains': 'Domaines natifs et cas de qualification', 'catalogs': 'Catalogues officiels versionnés',
    'evidence': 'Preuves et limites observées', 'obligations': 'Obligations de couverture et angles ouverts',
}

def value_error_boundary(function):
    """Malformed input is a validation failure, never an incidental Python exception."""
    @functools.wraps(function)
    def checked(*args, **kwargs):
        try:
            return function(*args, **kwargs)
        except ValueError:
            raise
        except (TypeError, KeyError, AttributeError, IndexError, OverflowError,
                RecursionError, OSError) as error:
            raise ValueError(f'invalid_structure:{function.__name__}:{error}') from error
    return checked


def canonical_json(value):
    """Strict JSON equality: Python's True == 1 and False == 0 are NOT acceptable."""
    def check(item, active):
        if type(item) in (str, bool, int, float, type(None)):
            return
        if type(item) not in (dict, list):
            raise ValueError('not_a_json_value:' + type(item).__name__)
        if id(item) in active:
            raise ValueError('cyclic_json_value')
        active.add(id(item))
        if type(item) is dict:
            if any(type(key) is not str for key in item):
                raise ValueError('non_string_json_key')
            children = item.values()
        else:
            children = item
        for child in children:
            check(child, active)
        active.remove(id(item))
    try:
        check(value, set())
        return json.dumps(value, ensure_ascii=False, sort_keys=True,
                          separators=(',', ':'), allow_nan=False)
    except (TypeError, OverflowError, RecursionError) as error:
        raise ValueError('invalid_json_value') from error


def same_json(left, right):
    return canonical_json(left) == canonical_json(right)


@value_error_boundary
def read(name):
    def unique_object(pairs):
        result = {}
        for key, value in pairs:
            if key in result:
                raise ValueError('duplicate_json_key:' + key)
            result[key] = value
        return result
    def invalid_constant(value):
        raise ValueError('non_finite_json_number:' + value)
    return json.loads((HERE / name).read_text(), object_pairs_hook=unique_object,
                      parse_constant=invalid_constant)


@value_error_boundary
def verify_input_lock():
    """Mandatory even for partial inventories; deletion cannot disable this boundary."""
    lock = read(INPUT_LOCK)
    if type(lock) is not dict or set(lock) != {'schema', 'algorithm', 'inputs', 'inventory_summary'}:
        raise ValueError('invalid_input_lock_structure')
    if lock['schema'] != 'native-coverage-input-lock/v1' or lock['algorithm'] != 'sha256':
        raise ValueError('invalid_input_lock_schema')
    inputs = lock['inputs']
    if type(inputs) is not dict or set(inputs) != set(INPUT_FILES):
        raise ValueError('input_lock_file_set_mismatch')
    for name in INPUT_FILES:
        digest = inputs[name]
        if type(digest) is not str or re.fullmatch(r'[0-9a-f]{64}', digest) is None:
            raise ValueError('invalid_input_digest:' + name)
        if hashlib.sha256((HERE / name).read_bytes()).hexdigest() != digest:
            raise ValueError('input_lock_digest_mismatch:' + name)
    summary = lock['inventory_summary']
    if (type(summary) is not dict or set(summary) != {
            'nodes', 'counts', 'surface_capability_cells', 'semantic_keys_sha256'}
            or type(summary['nodes']) is not int or summary['nodes'] < 1
            or type(summary['surface_capability_cells']) is not int
            or summary['surface_capability_cells'] < 1
            or type(summary['counts']) is not dict
            or any(type(k) is not str or type(v) is not int or v < 1
                   for k, v in summary['counts'].items())
            or type(summary['semantic_keys_sha256']) is not str
            or re.fullmatch(r'[0-9a-f]{64}', summary['semantic_keys_sha256']) is None):
        raise ValueError('invalid_input_lock_inventory_summary')
    return lock


@value_error_boundary
def write_input_lock():
    """Explicit reviewed-input freeze. build/validate must NEVER call this function."""
    inputs = {}
    for name in INPUT_FILES:
        # A lock never blesses malformed JSON. Completeness still requires independent tests.
        canonical_json(read(name))
        inputs[name] = hashlib.sha256((HERE / name).read_bytes()).hexdigest()
    inventory = _build(allow_partial=True)
    inventory_shape(inventory)
    lock = {'schema': 'native-coverage-input-lock/v1', 'algorithm': 'sha256',
            'inputs': inputs, 'inventory_summary': inventory_summary(inventory)}
    (HERE / INPUT_LOCK).write_text(json.dumps(lock, ensure_ascii=False, indent=2) + '\n')
    return lock

@value_error_boundary
def canonical_url(value):
    if type(value) is not str:
        raise ValueError('documentation_url_is_not_string')
    value = value.strip()
    p = urlsplit(value)
    # Reject credentials, whitespace/control characters and invalid ports.
    if re.search(r'\s|[\x00-\x1f\x7f]', value) or p.username is not None or p.password is not None:
        raise ValueError('invalid documentation authority')
    port = p.port  # urllib validates numeric/range even if it is not used.
    if p.scheme not in {'http', 'https'} or not p.netloc or not p.hostname:
        raise ValueError(f'not an HTTP documentation URL: {value!r}')
    # Keep path, query and fragment: sections/version arguments are distinct references.
    return urlunsplit((p.scheme.lower(), p.netloc.lower(), p.path or '/', p.query, p.fragment))

def source_key(url):
    return 'source:' + hashlib.sha256(canonical_url(url).encode()).hexdigest()[:24]

@value_error_boundary
def body(node):
    canonical_json(node)
    return '# ' + node['title'] + '\n\nNATIVE-REF — données documentaires, aucune autorité d’exécution.\n\n```json\n' + json.dumps(node, ensure_ascii=False, indent=2) + '\n```\n'

def _build(allow_partial=False):
    nodes = {}
    def add(key, kind, title, parent, data=None, sources=(), refs=(), tasks=()):
        if key in nodes:
            raise ValueError(f'duplicate semantic key {key}')
        if data is not None and type(data) is not dict:
            raise ValueError('node_data_is_not_object:' + key)
        n = dict(key=key, kind=kind, title=title, parent=parent, data={} if data is None else data,
                 source_keys=sorted(set(sources)), reference_keys=sorted(set(refs)),
                 task_refs=sorted(set(tasks)), runtime_qualified=False)
        nodes[key] = n
        return n
    root = add(ROOT, 'root', 'NATIVE-REF — couverture native datée', None, {
        'schema': 'this-native-coverage/v1', 'as_of': '2026-12-03', 'plan_id': PLAN,
        'project_id': PROJECT, 'source_base_commit': 'b8ccc97ee33221285173eb33c8341032abf965a6',
        'world_is_open': True, 'claims_all_vendor_apis': False, 'future_apis_known': False,
        'documentation_is_not_implementation': True, 'graph_is_not_permission_authority': True,
    })
    for key, title in GROUPS.items():
        add('group:' + key, 'group', title, ROOT)
    sources = {}
    aliases = {}
    def source(row, origin):
        url = canonical_url(row['url'])
        key = source_key(url)
        if key not in sources:
            sources[key] = add(key, 'source', row.get('title', url), 'group:sources', {
                'url': url, 'publisher': row.get('publisher', urlsplit(url).netloc),
                'records': [], 'is_full_document_archive': False,
            })
        evidence = {k: v for k, v in row.items() if k != 'url'}
        evidence['register_origin'] = origin
        if not any(same_json(evidence, old) for old in sources[key]['data']['records']):
            sources[key]['data']['records'].append(evidence)
        if row.get('id'):
            aliases[origin + ':' + row['id']] = key
        return key
    for name in ['sources.json', 'sources-apple.json', 'sources-platforms.json']:
        for row in read(name)['sources']:
            source(row, name)
    auth = read('authorizations.json')
    for row in auth['sources']:
        source(row, 'authorizations.json')
    atlas = read('atlas.json')
    caps = auth['capabilities']
    cap_names = sorted(c['name'] for c in caps)
    # Complete finite surface×capability obligations; never infer native support.
    for s in atlas['surfaces']:
        sk = [aliases['sources.json:' + i] for i in s['source_ids']]
        add('surface:' + s['id'], 'surface', s['name'], 'group:surfaces', {
            'atlas_record': s,
            'capability_obligations': {c: {
                'status': 'requires_profile_specific_audit',
                'reason': 'surface_catalogue_is_not_a_native_backend_or_runtime_proof',
                'task_ref': s['po_task_id'],
            } for c in cap_names},
            'version_distribution_hardware': 'must_be_resolved_per_operation',
        }, sk, tasks=[s['po_task_id']])
    for c in caps:
        sk=[]
        for x in c.get('sources', []):
            if isinstance(x, str) and 'authorizations.json:' + x in aliases:
                sk.append(aliases['authorizations.json:' + x])
        if not sk:
            sk = [aliases['sources-apple.json:' + i] for i in c.get('inherited_apple_source_ids', []) if 'sources-apple.json:' + i in aliases]
        add('capability:' + c['name'], 'capability', c['name'], 'group:capabilities', c, sk,
            tasks=['ce301e87-abf5-48f7-aa4f-241b832fcfe6', '940f21ea-2248-4567-8f5e-26b5366408f9'])
    for m in auth['methods']:
        names = m['capabilities']
        parent = 'capability:' + names[0] if len(names) == 1 else 'group:operations'
        add('operation:' + m['method'], 'operation', m['method'], parent, {
            'contract_record': m,
            'baseline_profiles': {k: auth['baseline_platform_profiles'][m['baseline_platform_profile']][k]
                                  for k in auth['baseline_platform_profiles'][m['baseline_platform_profile']]},
            'observation_is_historical_source_evidence': True,
            'current_contract_commit': 'b8ccc97ee33221285173eb33c8341032abf965a6',
            'required_target_audits': ['ios','macos','linux','android','windows','web'],
        }, refs=['capability:' + c for c in names],
            tasks=['940f21ea-2248-4567-8f5e-26b5366408f9', '131fab51-1ead-47c7-b722-60fe89166b68'])
    domain_tasks = read('coverage-domain-tasks.json') if (HERE / 'coverage-domain-tasks.json').exists() else {}
    missing = []
    for name in DOMAIN_FILES:
        if not (HERE / name).exists():
            missing.append(name)
            continue
        doc = read(name)
        eco = doc['ecosystem']
        family = 'family:' + eco
        add(family, 'family', 'Domaines ' + eco, 'group:domains', {
            'document_metadata': {k:v for k,v in doc.items() if k != 'domains'},
            'limitations': doc.get('coverage_limitations', []), 'inventory_is_not_all_vendor_apis': True,
        })
        for d in doc['domains']:
            key = 'domain:' + d['id']
            sk = [source(s, name) for s in d['official_sources']]
            task = domain_tasks.get(d['id'])
            tasks = [task] if task else []
            add(key, 'domain', d['title'], family, {k: v for k,v in d.items() if k != 'cases'}, sk,
                refs=['surface:' + s for s in d.get('surface_ids', [])], tasks=tasks)
            for c in d['cases']:
                ck = 'case:' + c['id']
                add(ck, 'case', c['title'], key, c, sk, tasks=tasks)
    catalogs_file = HERE / 'coverage-catalogs.json'
    if catalogs_file.exists():
        for cat in read('coverage-catalogs.json')['catalogs']:
            sk = source(cat['source'], 'coverage-catalogs.json')
            key = 'catalog:' + cat['id']
            task = cat['task_ref']
            add(key, 'catalog', cat['title'], 'group:catalogs',
                {k:v for k,v in cat.items() if k not in {'records','source'}}, [sk], tasks=[task])
            for row in cat['records']:
                add('catalog-entry:' + cat['id'] + ':' + row['id'], 'catalog_entry', row['name'], key,
                    row, [sk], tasks=[task])
    proof = read('authorization-validation.json')
    add('evidence:auth-b8ccc97e', 'evidence', 'Lot AUTH — preuve bornée', 'group:evidence', proof,
        tasks=['89af6165-aa0a-4b33-a520-5b90612eb115'])
    add('obligation:surface-capability', 'obligation', 'Toutes les cellules surface × capacité connues', 'group:obligations', {
        'surface_keys': ['surface:' + s['id'] for s in atlas['surfaces']],
        'capability_keys': ['capability:' + c for c in cap_names],
        'cell_count': len(atlas['surfaces']) * len(caps),
        'enumeration': 'surfaces[*].data.capability_obligations',
        'claim': 'all_known_pairs_recorded_not_all_pairs_implemented',
    })
    add('obligation:open-world', 'obligation', 'Domaines ouverts — ne pas confondre absence et impossibilité', 'group:obligations', {
        'unresolved': ['future_OS_SDK_changes','OEM_and_private_entitlements','every_vendor_API_member',
                       'per_app_distribution_profiles','hardware_runtime_revocation_qualification',
                       'native_framework_operation_mapping_for_catalog_entries','CI_integration_after_merge'],
        'policy': 'A missing enumeration is debt, never unsupported or complete.',
        'freshness_days_before_review': 90,
        'review_is_not_scheduled_automatically': True,
    }, tasks=['6eefbc5d-7d6b-4eac-a15e-7046473d7b2b','131fab51-1ead-47c7-b722-60fe89166b68'])
    debt_document = read('coverage-open-debts.json')
    debt_tasks = read('coverage-open-debt-tasks.json')
    if (type(debt_document) is not dict
            or debt_document.get('schema') != 'this.native-atlas.open-debts.v1'
            or debt_document.get('plan_id') != PLAN
            or debt_document.get('open_world') is not True
            or type(debt_document.get('debts')) is not list
            or not debt_document['debts'] or type(debt_tasks) is not dict):
        raise ValueError('invalid_open_debt_register')

    def debt_strings(value, label, nonempty=True):
        if (type(value) is not list or (nonempty and not value)
                or any(type(v) is not str or not v.strip() for v in value)
                or len(set(value)) != len(value)):
            raise ValueError('invalid_open_debt_collection:' + label)
        return value

    newly_opened = {canonical_url(url) for url in debt_strings(
        debt_document['newly_opened_source_urls'], 'newly_opened_source_urls', False)}
    debt_ids = set()
    debt_urls = set()
    related_domains = set()
    for row in debt_document['debts']:
        if type(row) is not dict:
            raise ValueError('open_debt_is_not_object')
        for field in ('id', 'title', 'scope', 'next_action'):
            if type(row.get(field)) is not str or not row[field].strip():
                raise ValueError('invalid_open_debt_text:' + field)
        if re.fullmatch(r'debt\.[a-z0-9][a-z0-9_.-]*', row['id']) is None:
            raise ValueError('invalid_open_debt_id:' + row['id'])
        if row['id'] in debt_ids:
            raise ValueError('duplicate_open_debt_id:' + row['id'])
        debt_ids.add(row['id'])
        if row.get('blocking_for_claim') is not True or row.get('runtime_qualified') is not False:
            raise ValueError('invalid_open_debt_claim:' + row['id'])
        domain_ids = debt_strings(row.get('related_domain_ids'), row['id'] + ':domains')
        domain_refs = ['domain:' + domain_id for domain_id in domain_ids]
        if any(ref not in nodes or nodes[ref]['kind'] != 'domain' for ref in domain_refs):
            raise ValueError('unknown_open_debt_domain:' + row['id'])
        related_domains.update(domain_ids)
        source_urls = debt_strings(row.get('source_urls'), row['id'] + ':sources')
        source_keys = []
        for url in source_urls:
            normalized = canonical_url(url)
            debt_urls.add(normalized)
            source_keys.append(source({
                'url': url, 'title': normalized, 'publisher': urlsplit(normalized).hostname,
                'review_status': 'open_debt_anchor_not_exhaustive_catalog_review',
                'reviewed_at': debt_document['reviewed_at'],
                'source_policy': debt_document['source_policy'],
                'newly_opened_in_debt_review': normalized in newly_opened,
            }, 'coverage-open-debts.json'))
        source_keys.extend(debt_strings(row.get('source_keys', []), row['id'] + ':source_keys', False))
        if any(key not in sources for key in source_keys):
            raise ValueError('unknown_open_debt_source_key:' + row['id'])
        tasks = debt_strings(row.get('task_refs', []), row['id'] + ':task_refs', False)
        task = debt_tasks.get(row['id'])
        if type(task) is not str or not task:
            raise ValueError('missing_open_debt_task:' + row['id'])
        for task_ref in [*tasks, task]:
            if str(uuid.UUID(task_ref)) != task_ref:
                raise ValueError('invalid_open_debt_task_uuid:' + row['id'])
        add('obligation:debt:' + row['id'], 'obligation', row['title'],
            'obligation:open-world', row, source_keys, domain_refs, [*tasks, task])
    if set(debt_tasks) != debt_ids:
        raise ValueError('open_debt_task_mapping_key_set_mismatch')
    if not newly_opened <= debt_urls:
        raise ValueError('open_debt_newly_opened_source_not_referenced')
    debt_counts = {'debts': len(debt_ids), 'source_urls': len(debt_urls),
                   'newly_opened_source_urls': len(newly_opened),
                   'related_domains': len(related_domains), 'runtime_qualified': 0}
    if not same_json(debt_document.get('counts'), debt_counts):
        raise ValueError('open_debt_count_mismatch')
    nodes['obligation:open-world']['data']['open_debt_register_metadata'] = {
        key: value for key, value in debt_document.items() if key != 'debts'}
    root['data']['pending_domain_files'] = missing
    root['data']['closed_over_present_catalogs'] = not missing
    result = {'schema':'native-coverage-inventory/v1','root_key':ROOT,'project_id':PROJECT,'plan_id':PLAN,
              'open_world':True,'nodes':list(nodes.values())}
    result['counts'] = dict(collections.Counter(n['kind'] for n in nodes.values()))
    if missing and not allow_partial:
        raise ValueError('domain inventories missing: ' + ', '.join(missing))
    return result

def inventory_shape(inventory):
    canonical_json(inventory)
    if type(inventory) is not dict or type(inventory.get('nodes')) is not list:
        raise ValueError('inventory_nodes_is_not_array')
    for n in inventory['nodes']:
        if type(n) is not dict:
            raise ValueError('node_is_not_object')
        for field in ('key', 'kind', 'title'):
            if type(n.get(field)) is not str or not n[field]:
                raise ValueError('invalid_node_text:' + field)
        if 'parent' not in n or (n['parent'] is not None and type(n['parent']) is not str):
            raise ValueError('invalid_node_parent:' + n['key'])
        if type(n.get('data')) is not dict:
            raise ValueError('node_data_is_not_object:' + n['key'])
        for field in ('source_keys', 'reference_keys', 'task_refs'):
            if type(n.get(field)) is not list or any(type(v) is not str for v in n[field]):
                raise ValueError('invalid_node_collection:' + n['key'] + ':' + field)


def inventory_summary(inventory):
    """Finite review invariant, not an implementation or universal-coverage claim."""
    nodes = inventory['nodes']
    return {
        'nodes': len(nodes),
        'counts': dict(collections.Counter(n['kind'] for n in nodes)),
        'surface_capability_cells': sum(len(n['data']['capability_obligations'])
                                        for n in nodes if n['kind'] == 'surface'),
        'semantic_keys_sha256': hashlib.sha256(canonical_json(
            sorted(n['key'] for n in nodes)).encode()).hexdigest(),
    }


@value_error_boundary
def build(allow_partial=False):
    if type(allow_partial) is not bool:
        raise ValueError('allow_partial_is_not_boolean')
    lock = verify_input_lock()
    result = _build(allow_partial)
    inventory_shape(result)
    summary = inventory_summary(result)
    if not same_json(summary, lock['inventory_summary']):
        raise ValueError('input_lock_inventory_summary_mismatch')
    final_lock = verify_input_lock()
    if not same_json(summary, final_lock['inventory_summary']):
        raise ValueError('input_lock_inventory_summary_changed')
    return result


def _validate(inventory, require_tasks=True):
    errors=[]
    # Replay the frozen source inputs and compare *all* nodes, payloads and edges.
    # A nonempty subset is not evidence that no source/case/condition was lost.
    # Both public entry points automatically verify the mandatory frozen-input lock.
    expected = build(allow_partial=True)
    expected_index = {n['key']: n for n in expected['nodes']}
    nodes=inventory['nodes']; index={n['key']:n for n in nodes}
    if set(index) != set(expected_index): errors.append('source_inventory_key_set_mismatch')
    for key in set(index) & set(expected_index):
        if not same_json(index[key], expected_index[key]): errors.append('source_inventory_payload_or_edge_mismatch:' + key)
    actual_envelope = {key: value for key, value in inventory.items() if key != 'nodes'}
    expected_envelope = {key: value for key, value in expected.items() if key != 'nodes'}
    if not same_json(actual_envelope, expected_envelope):
        errors.append('inventory_envelope_mismatch')
    if require_tasks and expected_index[ROOT]['data']['pending_domain_files']:
        errors.append('incomplete_domain_documents')
    if len(index)!=len(nodes):errors.append('duplicate_semantic_key')
    for n in nodes:
        if n['key']!=ROOT and n['parent'] not in index:errors.append('missing_parent:' + n['key'])
        for ref in n['source_keys'] + n['reference_keys']:
            if ref not in index:errors.append('missing_reference:' + n['key'] + ':' + ref)
        for task in n['task_refs']:
            try:
                if str(uuid.UUID(task)) != task: raise ValueError('noncanonical')
            except (ValueError, AttributeError, TypeError): errors.append('invalid_task_uuid:' + n['key'])
        if n['kind']=='source':
            try:
                if source_key(n['data']['url']) != n['key']: errors.append('source_key_url_mismatch:' + n['key'])
            except (ValueError, KeyError): errors.append('invalid_source_url:' + n['key'])
        if n.get('runtime_qualified') is not False:errors.append('invented_runtime_qualification:' + n['key'])
        if n['kind'] in {'case','domain','catalog_entry'}:
            if not n['source_keys']:errors.append('missing_source:' + n['key'])
            if require_tasks and not n['task_refs']:errors.append('missing_task:' + n['key'])
        if n['kind']=='case':
            d=n['data']
            for field in ['axes','requirements','verification','implementation_status']:
                if not d.get(field):errors.append('empty_case_field:' + n['key'] + ':' + field)
            if d.get('implementation_status') not in {'unreviewed','gap','partial','known_contract'}:errors.append('invalid_implementation_claim:' + n['key'])
    for key in index:
        seen=set();cur=key
        while cur is not None and cur in index:
            if cur in seen:errors.append('parent_cycle:' + key);break
            seen.add(cur);cur=index[cur]['parent']
    expected_caps={c['name'] for c in read('authorizations.json')['capabilities']}
    expected_methods={m['method'] for m in read('authorizations.json')['methods']}
    expected_surfaces={s['id'] for s in read('atlas.json')['surfaces']}
    for kind,expected,prefix in [('capability',expected_caps,'capability:'),('operation',expected_methods,'operation:'),('surface',expected_surfaces,'surface:')]:
        actual={n['key'][len(prefix):] for n in nodes if n['kind']==kind}
        if actual!=expected:errors.append('catalogue_set_mismatch:' + kind)
    for n in nodes:
        if n['kind']=='surface' and set(n['data']['capability_obligations'])!=expected_caps:
            errors.append('missing_surface_capability_cell:' + n['key'])
    if errors:raise ValueError('\n'.join(errors[:30]))
    return {'result':'PASS','nodes':len(nodes),'counts':dict(collections.Counter(n['kind'] for n in nodes)),
            'surface_capability_cells':len(expected_surfaces)*len(expected_caps),'world_is_open':True,
            'runtime_or_implementation_qualification':False}


@value_error_boundary
def validate(inventory, require_tasks=True):
    if type(require_tasks) is not bool:
        raise ValueError('require_tasks_is_not_boolean')
    verify_input_lock()
    inventory_shape(inventory)
    result = _validate(inventory, require_tasks)
    verify_input_lock()
    return result

def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('action',choices=['build','validate','manifest','lock-inputs'])
    p.add_argument('--allow-partial',action='store_true');p.add_argument('--without-task-check',action='store_true')
    p.add_argument('--output',type=Path,default=HERE/'coverage-inventory.json');args=p.parse_args()
    if args.action == 'lock-inputs':
        print(json.dumps(write_input_lock(), ensure_ascii=False))
        return
    inv=build(args.allow_partial) if args.action in {'build','manifest'} else json.loads(args.output.read_text())
    check=validate(inv,not args.without_task_check)
    if args.action=='build':args.output.write_text(json.dumps(inv,ensure_ascii=False,indent=2)+'\n')
    if args.action=='manifest':print(json.dumps(inv,ensure_ascii=False))
    else:print(json.dumps(check,ensure_ascii=False))
if __name__=='__main__':main()
