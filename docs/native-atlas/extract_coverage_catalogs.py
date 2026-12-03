#!/usr/bin/env python3
"""Extract factual vendor catalog records from explicitly downloaded local inputs.
No network, no MCP and no permission requests. Keep raw conditional attributes.
"""
from __future__ import annotations
import argparse, collections, hashlib, json, re
from html.parser import HTMLParser
from pathlib import Path
import xml.etree.ElementTree as ET

AOSP_REV='1cdfff555f4a21f71ccc978290e2e212e2f8b168'
POLICY_REV='0ee9044d542813c687786323d92aceb3e782c8b0'
ANDROID_TASK='1d77d78b-b6b8-4030-b51e-51308aa53792'
WEB_TASK='120d9dfb-73dd-4dbb-ae26-ff229453cca3'

def android_catalog(raw):
    text=raw.decode();root=ET.fromstring(raw);ns='{http://schemas.android.com/apk/res/android}'
    starts=list(re.finditer(r'<permission(?=[\s>])[^>]*>',text,re.S));els=root.findall('permission')
    if len(starts)!=len(els):raise ValueError('permission declaration extraction mismatch')
    records={}
    for el,start in zip(els,starts):
        attrs={k.removeprefix(ns):v for k,v in el.attrib.items()};name=attrs['name']
        if name not in start.group():raise ValueError('permission order mismatch')
        row=records.setdefault(name,{'id':name,'name':name,'declarations':[],
            'integration_status':'requires_operation_and_privilege_audit','runtime_qualified':False})
        row['declarations'].append({'attributes':attrs,'source_line':text[:start.start()].count('\n')+1})
    for r in records.values():r['protection_levels']=sorted(set(x['attributes'].get('protectionLevel','normal') for x in r['declarations']))
    return {'id':'android-core-manifest','title':'AOSP — permissions du manifeste système central épinglé',
        'source':{'url':f'https://android.googlesource.com/platform/frameworks/base/+/{AOSP_REV}/core/res/AndroidManifest.xml',
            'title':'AOSP core/res/AndroidManifest.xml','publisher':'AOSP / Google','review_status':'machine_parsed_entire_permission_declarations','reviewed_at':'2026-12-03'},
        'task_ref':ANDROID_TASK,'source_revision':AOSP_REV,'source_sha256':hashlib.sha256(raw).hexdigest(),
        'source_license':'Apache-2.0; factual declaration attributes extracted; source copyright retained upstream',
        'declaration_count':len(els),'unique_name_count':len(records),
        'protection_level_declaration_counts':dict(collections.Counter(e.get(ns+'protectionLevel','normal').split('|')[0] for e in els)),
        'permission_groups':[{k.removeprefix(ns):v for k,v in x.attrib.items()} for x in root.findall('permission-group')],
        'limitations':['AOSP main snapshot, not an Android release/device SDK promise',
            'Only core manifest; modular/OEM/other-package declarations are separate open inventories',
            'Signature/internal/system/role/module protections do not become app runtime prompts',
            'Feature flags and duplicate conditional declarations are preserved; eligibility needs review'],
        'records':list(records.values())}

class RegistryParser(HTMLParser):
    def __init__(self):super().__init__();self.table=-1;self.inside=False;self.row=[];self.cell=None;self.links=[];self.rows=[]
    def handle_starttag(self,tag,attrs):
        if tag=='table':self.table+=1;self.inside=True
        if self.inside and tag=='tr':self.row=[]
        if self.inside and tag in {'td','th'}:self.cell='';self.links=[]
        if self.cell is not None and tag=='a':
            href=dict(attrs).get('href','')
            if href.startswith(('https://','http://')):self.links.append(href)
    def handle_data(self,value):
        if self.cell is not None:self.cell+=value
    def handle_endtag(self,tag):
        if tag in {'td','th'} and self.cell is not None:
            self.row.append((' '.join(self.cell.split()),list(self.links)));self.cell=None
        if tag=='tr' and self.inside:self.rows.append((self.table,self.row))
        if tag=='table':self.inside=False

def web_catalog(raw):
    p=RegistryParser();p.feed(raw.decode());records=[]
    for table,cells in p.rows:
        if len(cells)<4 or not re.fullmatch(r'"[a-z][a-z0-9-]*"',cells[0][0]):continue
        name=cells[0][0].strip('"')
        records.append({'id':name,'name':name,'registry_section':'standardized' if table==0 else 'provisional',
            'policy_controlled':cells[1][0],'powerful_feature':cells[2][0],'specification_urls':cells[3][1],
            'integration_status':'requires_engine_version_context_audit','runtime_qualified':False})
    if not records:raise ValueError('empty W3C permissions registry extraction')
    return {'id':'web-permissions-registry','title':'W3C — registre des permissions (Draft non exhaustif)',
        'source':{'url':'https://w3c.github.io/permissions-registry/','title':'Permissions Registry','publisher':'W3C',
                  'review_status':'machine_parsed_all_registry_table_rows','reviewed_at':'2026-12-03'},
        'task_ref':WEB_TASK,'source_sha256':hashlib.sha256(raw).hexdigest(),'declaration_count':len(records),
        'unique_name_count':len({r['name'] for r in records}),
        'limitations':['Registry explicitly states it is not exhaustive','Draft snapshot, not browser support qualification',
                       'Permissions Policy features and permission prompts are different concepts'], 'records':records}

def policy_catalog(raw):
    section='unknown';records=[]
    for line_no,line in enumerate(raw.decode().splitlines(),1):
        if line.startswith('## '):section=line[3:].strip()
        cells=line.strip().strip('|').split('|')
        if len(cells)<3:continue
        match=re.search(r'`([a-z][a-z0-9-]*)`',cells[0])
        if not match:continue
        name=match.group(1)
        records.append({'id':name,'name':name,'catalog_kind':'policy_controlled_feature_not_necessarily_permission_prompt',
            'upstream_section':section,'source_line':line_no,
            'specification_urls':re.findall(r'https?://[^\s)<>]+',cells[1]),
            'integration_status':'requires_engine_version_context_audit','runtime_qualified':False})
    if not records or len({r['name'] for r in records})!=len(records):raise ValueError('empty/duplicate feature extraction')
    return {'id':'web-permissions-policy','title':'W3C — fonctionnalités contrôlées par Permissions Policy',
        'source':{'url':f'https://github.com/w3c/webappsec-permissions-policy/blob/{POLICY_REV}/features.md',
            'title':'Policy Controlled Features','publisher':'W3C','review_status':'machine_parsed_all_feature_table_rows','reviewed_at':'2026-12-03'},
        'task_ref':WEB_TASK,'source_revision':POLICY_REV,'source_sha256':hashlib.sha256(raw).hexdigest(),
        'declaration_count':len(records),'unique_name_count':len(records),
        'limitations':['Includes standardized, proposed and deprecated entries; preserve their section',
            'No requirement that every browser implements a listed feature',
            'A policy-controlled feature need not require a user permission prompt'], 'records':records}

def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--android',type=Path,required=True);p.add_argument('--web',type=Path,required=True);p.add_argument('--policy',type=Path,required=True);p.add_argument('--output',type=Path,required=True);a=p.parse_args()
    r={'schema':'native-coverage-catalogs/v1','catalogs':[android_catalog(a.android.read_bytes()),web_catalog(a.web.read_bytes()),policy_catalog(a.policy.read_bytes())]}
    a.output.write_text(json.dumps(r,ensure_ascii=False,indent=2)+'\n')
    print(json.dumps({c['id']:{'declarations':c['declaration_count'],'unique_names':c['unique_name_count']} for c in r['catalogs']},ensure_ascii=False))
if __name__=='__main__':main()
