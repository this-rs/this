#!/usr/bin/env python3
"""Lossless bounded PO documents; pure local preparation, never database writes.

Logical nodes/edges remain exact. A note UUID is not invented for inline nodes.
coverage-import.json binds logical keys to observed note UUIDs and JSON pointers.
"""
from __future__ import annotations
import argparse
import hashlib
import json
import re
import uuid
from pathlib import Path
import coverage_registry as registry

HERE = Path(__file__).resolve().parent
MAX_BYTES = 48 * 1024

def canonical(v):
    return registry.canonical_json(v)

@registry.value_error_boundary
def make_documents(inventory, existing):
    registry.validate(inventory)
    if type(existing) is not dict:raise ValueError('existing_map_not_object')
    ids=[]
    for row in existing.values():
        value=row['id']
        if type(value) is not str or str(uuid.UUID(value))!=value:raise ValueError('invalid_existing_uuid')
        ids.append(value)
    if len(set(ids))!=len(ids):raise ValueError('duplicate_existing_uuid')
    index = {n['key']: n for n in inventory['nodes']}
    anchors = {k for k,n in index.items() if n['kind'] in {'root','group','family','catalog','evidence'}}
    anchors |= {'obligation:open-world', 'obligation:surface-capability'}
    anchors |= set(existing)
    if not set(existing) <= set(index):
        raise ValueError('persisted_key_not_in_final_inventory')
    docs=[]; bindings={}; buckets={}
    def packed_content(key, nodes):
        envelope={'schema':'native-coverage-storage/v1','storage_key':key,
            'logical_nodes':nodes,'logical_edges_are_data_not_all_native_graph_edges':True,
            'runtime_qualified':False}
        return '# NATIVE-REF — partition documentaire\n\n```json\n'+json.dumps(envelope,ensure_ascii=False,indent=2)+'\n```\n'
    def put(key, nodes, parent, dedicated=False):
        if dedicated:
            content=registry.body(nodes[0]); pointers={nodes[0]['key']: ''}
        else:
            content=packed_content(key,nodes)
            pointers={n['key']:'/logical_nodes/'+str(i) for i,n in enumerate(nodes)}
        if len(content.encode())>MAX_BYTES:
            raise ValueError('storage_document_over_limit:'+key)
        doc={'storage_key':key,'parent_storage_key':parent,'logical_keys':list(pointers),
            'pointers':pointers,'content':content,'sha256':hashlib.sha256(content.encode()).hexdigest(),
            'existing_id':existing.get(key,{}).get('id')}
        docs.append(doc)
        for logical,pointer in pointers.items():
            if logical in bindings:raise ValueError('duplicate_storage_binding')
            bindings[logical]={'storage_key':key,'json_pointer':pointer}
    for key in sorted(anchors):
        node=index[key]; parent=node['parent']
        while parent is not None and parent not in anchors:parent=index[parent]['parent']
        put(key,[node],parent,True)
    # Domains and their cases share their family partition. Catalog entries share
    # catalog partitions. Other nodes share their top-level documentation group.
    for key,n in sorted(index.items()):
        if key in anchors:continue
        parent=n['parent']
        while parent not in anchors:parent=index[parent]['parent']
        buckets.setdefault(parent,[]).append(n)
    for parent,nodes in sorted(buckets.items()):
        nodes.sort(key=lambda n: ((n['parent'] if n['kind']=='case' else n['key']), 1 if n['kind']=='case' else 0, n['key']))
        chunk=[]
        def flush():
            if not chunk:return
            key='storage:partition:'+hashlib.sha256(('\n'.join(n['key'] for n in chunk)).encode()).hexdigest()[:24]
            put(key,list(chunk),parent)
        # Leave headroom for the wrapper and JSON indentation. Size, not count,
        # bounds each read and avoids a giant source/catalogue note.
        for node in nodes:
            trial=chunk+[node]
            if chunk and len(packed_content('storage:partition:'+'0'*24,trial).encode())>MAX_BYTES:
                flush();chunk=[]
            chunk.append(node)
        flush()
    if set(bindings)!=set(index):raise ValueError('storage_omission')
    reconstruct(documents=docs, expected=inventory)
    return {'schema':'native-coverage-storage-plan/v1','project_id':registry.PROJECT,
        'plan_id':registry.PLAN,'max_content_bytes':MAX_BYTES,'logical_node_count':len(index),
        'documents':docs,'bindings':bindings}

@registry.value_error_boundary
def reconstruct(documents, expected):
    if type(documents) is not list:raise ValueError('documents_not_array')
    recovered={}; seen_storage=set()
    def unique_object(pairs):
        value={}
        for k,v in pairs:
            if k in value:raise ValueError('duplicate_json_key')
            value[k]=v
        return value
    for d in documents:
        content=d['content']
        if len(content.encode())>MAX_BYTES:raise ValueError('document_over_limit')
        if hashlib.sha256(content.encode()).hexdigest()!=d['sha256']:raise ValueError('document_hash_mismatch')
        if d['storage_key'] in seen_storage:raise ValueError('duplicate_document')
        seen_storage.add(d['storage_key'])
        raw=json.loads(content.split('```json\n',1)[1].rsplit('\n```',1)[0],object_pairs_hook=unique_object)
        canonical(raw)
        if type(d['pointers']) is not dict or list(d['pointers'])!=d['logical_keys']:raise ValueError('logical_key_set_mismatch')
        if 'logical_nodes' in raw:
            if set(raw)!={'schema','storage_key','logical_nodes','logical_edges_are_data_not_all_native_graph_edges','runtime_qualified'}:raise ValueError('invalid_wrapper_fields')
            if raw['schema']!='native-coverage-storage/v1' or raw['storage_key']!=d['storage_key']:raise ValueError('wrapper_key_mismatch')
            if raw['runtime_qualified'] is not False or raw['logical_edges_are_data_not_all_native_graph_edges'] is not True:raise ValueError('wrapper_claim_invalid')
            if type(raw['logical_nodes']) is not list or len(raw['logical_nodes'])!=len(d['pointers']):raise ValueError('unbound_logical_content')
            if set(d['pointers'].values())!={'/logical_nodes/'+str(i) for i in range(len(raw['logical_nodes']))}:raise ValueError('pointer_set_mismatch')
        elif d['pointers']!={d['storage_key']:''}:raise ValueError('invalid_dedicated_document')
        for key,pointer in d['pointers'].items():
            if type(pointer) is not str or (pointer and re.fullmatch(r'/logical_nodes/(0|[1-9][0-9]*)',pointer) is None):raise ValueError('invalid_json_pointer')
            obj=raw
            for part in pointer.strip('/').split('/') if pointer else []:
                obj=obj[int(part)] if isinstance(obj,list) else obj[part]
            if obj['key']!=key or key in recovered:raise ValueError('bad_storage_pointer_or_duplicate')
            recovered[key]=obj
    original={n['key']:n for n in expected['nodes']}
    if canonical(recovered)!=canonical(original):raise ValueError('storage_content_loss')
    return {'result':'PASS','reconstructed_logical_nodes':len(recovered),'documents':len(documents)}

@registry.value_error_boundary
def edges(plan, inventory):
    """Deduplicated physical edges, plus exact internal logical-edge accounting."""
    reconstruct(plan['documents'],inventory)
    derived={k:{'storage_key':d['storage_key'],'json_pointer':p} for d in plan['documents'] for k,p in d['pointers'].items()}
    if canonical(plan['bindings'])!=canonical(derived):raise ValueError('forged_binding')
    docs={d['storage_key']:d for d in plan['documents']}
    for key in docs:
        seen=set();cur=key
        while cur is not None:
            if cur not in docs or cur in seen:raise ValueError('storage_parent_missing_or_cycle')
            seen.add(cur);cur=docs[cur]['parent_storage_key']
    bindings=plan['bindings']; physical={}; internal=[]
    def edge(origin,target,entity_type,role):
        a=bindings[origin]['storage_key']; b=bindings[target]['storage_key'] if entity_type=='note' else target
        if entity_type=='note' and a==b:
            internal.append({'from':origin,'to':target,'role':role});return
        key=(a,entity_type,b);physical.setdefault(key,[]).append({'from':origin,'to':target,'role':role})
    for n in inventory['nodes']:
        if n['parent']:edge(n['key'],n['parent'],'note','logical_parent')
        for target in n['source_keys']:edge(n['key'],target,'note','source')
        for target in n['reference_keys']:edge(n['key'],target,'note','reference')
        for target in n['task_refs']:edge(n['key'],target,'task','task')
    # Container edges make the compact physical hierarchy navigable as well.
    for d in plan['documents']:
        if d['parent_storage_key']:
            physical.setdefault((d['storage_key'],'note',d['parent_storage_key']),[]).append({'role':'storage_parent'})
    return {'physical_edges':[{'from_storage_key':a,'entity_type':kind,'to_key':b,'logical_roles':roles}
                              for (a,kind,b),roles in sorted(physical.items())],
            'inline_logical_edges':internal}

@registry.value_error_boundary
def apply_layout(plan, inventory, layout):
    """Split documented public-record aggregates, with no logical content changes.

    This is not a scanner switch. A real secret must never be split or encoded to
    persist it. The reviewed layout only separates coherent, individually public
    records after an independently reproduced cross-record URI false positive.
    """
    if layout['schema']!='native-coverage-storage-layout/v1':raise ValueError('unknown_storage_layout')
    for rule in layout['separate_aggregates']:
        match=[d for d in plan['documents'] if d['storage_key']==rule['storage_key']]
        if len(match)!=1:raise ValueError('layout_aggregate_missing_or_duplicate')
        old=match[0]
        if old['sha256']!=rule['sha256']:raise ValueError('layout_baseline_hash_changed')
        if (rule['real_secret_detected'] is not False or rule['scanner_disabled'] is not False
                or rule['logical_content_changed'] is not False):raise ValueError('unsafe_layout_rule')
        raw=json.loads(old['content'].split('```json\n',1)[1].rsplit('\n```',1)[0])
        if type(rule['record_count']) is not int or rule['record_count']<1:raise ValueError('layout_record_count_not_positive_integer')
        if len(raw['logical_nodes'])!=rule['record_count']:raise ValueError('layout_record_count_mismatch')
        replacements=[]
        for n in raw['logical_nodes']:
            key=n['key'];content=registry.body(n)
            if len(content.encode())>MAX_BYTES:raise ValueError('record_over_limit')
            replacements.append({'storage_key':key,'parent_storage_key':old['parent_storage_key'],
                'logical_keys':[key],'pointers':{key:''},'content':content,
                'sha256':hashlib.sha256(content.encode()).hexdigest(),'existing_id':None})
            plan['bindings'][key]={'storage_key':key,'json_pointer':''}
        pos=plan['documents'].index(old);plan['documents'][pos:pos+1]=replacements
    reconstruct(plan['documents'],inventory)
    plan['layout_applied']=layout
    return plan


def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--existing',type=Path,required=True)
    p.add_argument('--output',type=Path,default=HERE/'coverage-storage-plan.json');args=p.parse_args()
    inv=registry.read('coverage-inventory.json');plan=make_documents(inv,json.loads(args.existing.read_text()))
    plan=apply_layout(plan,inv,registry.read('coverage-storage-layout.json'))
    plan.update(edges(plan,inv));args.output.write_text(json.dumps(plan,ensure_ascii=False,indent=2)+'\n')
    print(json.dumps({'logical_nodes':plan['logical_node_count'],'physical_documents':len(plan['documents']),
        'physical_edges':len(plan['physical_edges']),'inline_logical_edges':len(plan['inline_logical_edges']),
        'max_content_bytes':max(len(d['content'].encode()) for d in plan['documents'])}))
if __name__=='__main__':main()
