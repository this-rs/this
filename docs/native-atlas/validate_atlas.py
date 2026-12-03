#!/usr/bin/env python3
"""Validate this documentary seed. No network, imports into a graph, or product tests."""
import argparse
import copy
import hashlib
import json
import re
import subprocess
from pathlib import Path
from urllib.parse import urlparse

HERE = Path(__file__).resolve().parent
EXPECTED = {
    '08b78a374dae9c9d594b411e8942d23bd2a20c9e': (81, 21, 0, 0),
    'be8e3d9c0b5c7768d5271f0b67bdfeadaf4591e9': (85, 22, 4, 1),
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def read(name):
    return json.loads((HERE / name).read_text())


def unique(values, name):
    require(len(values) == len(set(values)), 'duplicate ' + name)


def validate_sources(data):
    unique([s['id'] for s in data['sources']], 'source id')
    unique([s['url'].rstrip('/') for s in data['sources']], 'source URL')
    for source in data['sources']:
        u = urlparse(source['url'])
        require(u.scheme == 'https' and u.netloc and not u.username and not u.password,
                'source must be an HTTPS public reference without credentials')
        require(source['consulted_at'] == '2026-12-03', 'unversioned source review')
        require(source['runtime_verification'] == 'not_performed', 'docs are not runtime evidence')


def validate_backlog(data):
    require(data['status'] == 'draft', 'backlog must remain proposed')
    tasks = {t['key']: t for t in data['tasks']}
    unique([t['key'] for t in data['tasks']], 'task key')
    unique([t['id'] for t in data['tasks']], 'PO task UUID')
    ancestors = {}

    def visit(key, visiting):
        require(key in tasks, 'unknown task dependency ' + key)
        require(key not in visiting, 'dependency cycle at ' + key)
        if key in ancestors:
            return ancestors[key]
        result = set()
        for dep in tasks[key]['dependencies']:
            result.add(dep)
            result.update(visit(dep, visiting | {key}))
        ancestors[key] = result
        return result

    for key, task in tasks.items():
        visit(key, set())
        require(re.fullmatch(r'[0-9a-f-]{36}', task['id']), 'invalid PO task UUID')
        require(task['files'] and task['acceptance_criteria'], 'empty task scope or criteria')
        for file in task['files']:
            require(Path(file).is_absolute() and '..' not in Path(file).parts,
                    'unnormalized candidate path')
    pairs = list(tasks)
    for i, a in enumerate(pairs):
        for b in pairs[i + 1:]:
            overlaps = any(x == y or x.startswith(y.rstrip('/') + '/') or y.startswith(x.rstrip('/') + '/')
                           for x in tasks[a]['files'] for y in tasks[b]['files'])
            require(not overlaps or a in ancestors[b] or b in ancestors[a],
                    'unordered declared scope overlap: ' + a + '/' + b)
    return tasks


def validate_operations(data, repo=None):
    cache = {}
    revisions = [s['revision'] for s in data['snapshots']]
    require(set(revisions) == set(EXPECTED) and len(revisions) == len(EXPECTED), 'unexpected snapshots')
    proofs = {}
    for snapshot in data['snapshots']:
        sha = snapshot['revision']
        count, caps, ios_stubs, mac_stubs = EXPECTED[sha]
        ops = snapshot['operations']
        require(len(ops) == count and len(snapshot['capabilities']) == caps, 'snapshot count mismatch')
        unique([op['method'] for op in ops], 'operation')
        require(snapshot['counts']['contract_methods'] == count, 'contract count mismatch')
        capnames = {c['wire_name'] for c in snapshot['capabilities']}
        actual_ios_stubs = actual_mac_stubs = 0
        for op in ops:
            cap = op['capability']
            require(cap['kind'] in ('fixed', 'argument'), 'unknown capability mapping')
            if cap['kind'] == 'fixed':
                require(cap['capability'] in capnames, 'unknown capability')
            proof = op['contract_proof']
            require(proof['revision'] == sha, 'contract provenance mismatch')
            actual_ios_stubs += 'stub' in op['platforms']['ios']['state']
            actual_mac_stubs += 'stub' in op['platforms']['macos']['state']
            require('verified' not in op['platforms']['ios']['state'], 'selector is not runtime verification')
            if op['method'] == 'imageGenerate':
                require(op['platforms']['ios']['returned_code'] == 'not_supported_yet', 'image stub concealed')
                require(op['platforms']['macos']['returned_code'] == 'not_supported_yet', 'Mac image stub concealed')
        require((actual_ios_stubs, actual_mac_stubs) == (ios_stubs, mac_stubs), 'stub count mismatch')

        def walk(v):
            if isinstance(v, dict):
                if all(k in v for k in ('revision', 'path', 'sha256', 'line')):
                    require(v['revision'] == sha, 'provenance revision mismatch')
                    require(re.fullmatch('[0-9a-f]{64}', v['sha256']), 'invalid source hash')
                    require(v['line'] > 0 and not Path(v['path']).is_absolute() and '..' not in Path(v['path']).parts,
                            'invalid source location')
                    key = (sha, v['path'])
                    require(key not in proofs or proofs[key] == v['sha256'], 'inconsistent source hash')
                    proofs[key] = v['sha256']
                    if repo is not None:
                        if key not in cache:
                            cache[key] = subprocess.check_output(['git', '-C', str(repo), 'show', sha + ':' + v['path']])
                        require(hashlib.sha256(cache[key]).hexdigest() == v['sha256'], 'Git object hash mismatch')
                        require(v['line'] <= len(cache[key].splitlines()), 'line outside Git source')
                for child in v.values():
                    walk(child)
            elif isinstance(v, list):
                for child in v:
                    walk(child)
        walk(snapshot)
    return len(proofs)


def validate_atlas(atlas, sources, tasks):
    require(atlas['proposal_only'] and not atlas['graph_import_performed'], 'seed is not a migration')
    require(atlas['implementation_plan_status'] == 'draft', 'implementation run not authorized by seed')
    source_ids = {s['id'] for s in sources['sources']}
    unique([s['id'] for s in atlas['surfaces']], 'surface id')
    for surface in atlas['surfaces']:
        require(surface['role'] in ('host', 'companion', 'surface', 'gateway'), 'invalid surface role')
        require(set(surface['source_ids']) <= source_ids, 'dangling official source reference')
        require(surface['source_ids'] or surface.get('documentation_gap'), 'unsourced surface without gap marker')
        require(surface['qualification'] == 'not_performed_in_this_audit', 'invented device qualification')
        require(surface['work_package'] in tasks, 'dangling work package')
        require(surface['po_task_id'] == tasks[surface['work_package']]['id'], 'wrong PO task mapping')


def markdown_links():
    count = 0
    for doc in HERE.glob('*.md'):
        for link in re.findall(r'(?<!!)\[[^\]]*\]\(([^)]+)\)', doc.read_text()):
            if urlparse(link).scheme or link.startswith('#'):
                continue
            target = link.split('#')[0]
            require((doc.parent / target).exists(), 'broken local link in ' + doc.name + ': ' + link)
            count += 1
    return count


def negative_tests(sources, backlog, operations, atlas, tasks):
    cases = []
    bad = copy.deepcopy(sources); bad['sources'][0]['runtime_verification'] = 'hardware_verified'
    cases.append(lambda: validate_sources(bad))
    cycle = copy.deepcopy(backlog); cycle['tasks'][0]['dependencies'] = [cycle['tasks'][0]['key']]
    cases.append(lambda: validate_backlog(cycle))
    concealed = copy.deepcopy(operations)
    op = next(o for s in concealed['snapshots'] for o in s['operations'] if o['method'] == 'imageGenerate')
    op['platforms']['ios']['returned_code'] = 'ok'
    cases.append(lambda: validate_operations(concealed))
    invented = copy.deepcopy(atlas); invented['surfaces'][0]['qualification'] = 'hardware_verified'
    cases.append(lambda: validate_atlas(invented, sources, tasks))
    for case in cases:
        try:
            case()
        except ValueError:
            continue
        raise ValueError('negative guard unexpectedly passed')
    return len(cases)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--repo', type=Path, help='optional local This repository for byte-exact Git proof verification')
    args = parser.parse_args()
    sources, backlog, operations, atlas = [read(n) for n in ('sources.json', 'backlog.json', 'operations.json', 'atlas.json')]
    validate_sources(sources)
    tasks = validate_backlog(backlog)
    proofs = validate_operations(operations, args.repo)
    validate_atlas(atlas, sources, tasks)
    local_links = markdown_links()
    negative = negative_tests(sources, backlog, operations, atlas, tasks)
    print(json.dumps({'result':'PASS','sources':len(sources['sources']),'surfaces':len(atlas['surfaces']),
                      'proposed_tasks':len(tasks),'source_proof_files':proofs,'git_hashes_checked':args.repo is not None,
                      'local_links':local_links,'negative_guards':negative,
                      'runtime_or_hardware_tests':'not_performed','network':'not_used'}, sort_keys=True))


if __name__ == '__main__':
    main()
