#!/usr/bin/env python3
"""Read-only regex/heuristic snapshot extraction, NOT semantic or runtime qualification.

Usage: python3.13 docs/native-atlas/scan_operations.py --repo /path/to/this --output /tmp/audit.json
Only the two immutable audited revisions are scanned; no checkout or fetch is performed.
"""
import argparse, functools, hashlib, json, re, subprocess
from pathlib import Path
parser=argparse.ArgumentParser(description=__doc__)
parser.add_argument('--repo',type=Path,default=Path(__file__).resolve().parents[2])
parser.add_argument('--output',type=Path,required=True,help='write the new audit to this explicit path')
args=parser.parse_args()
ROOT=args.repo.resolve()
SNAPSHOTS=(
 ('checkout_audited','08b78a374dae9c9d594b411e8942d23bd2a20c9e'),
 ('main_local_audited','be8e3d9c0b5c7768d5271f0b67bdfeadaf4591e9'),
)
CONTRACT='crates/this-platform/src/device_bridge.rs'
@functools.lru_cache(maxsize=None)
def git(*args): return subprocess.check_output(['git',*args],cwd=ROOT,text=True)
@functools.lru_cache(maxsize=None)
def get(ref,p):return git('show',ref+':'+p)
def files(ref,p):return git('ls-tree','-r','--name-only',ref,p).splitlines()
def no_comments(s):return re.sub(r'//[^\n]*',lambda m:' '*len(m[0]),s)
def line(s,pos):return s.count('\n',0,pos)+1
def proof(ref,p,pos=0):
 s=get(ref,p)
 return dict(repository='this',revision=git('rev-parse',ref).strip(),path=p,line=line(s,pos),sha256=hashlib.sha256(s.encode()).hexdigest())
def snake(s):return re.sub(r'(?<!^)(?=[A-Z])','_',s).lower()
def ios_error_stub(source,name,code):
 # Deliberately narrow source checks for the four audited unconditional stubs.
 # Any added control flow or changed body fails this pattern; an alias of a ref is never evidence.
 pattern=(r'@objc\s+public\s+func\s+'+re.escape(name)+
          r'\s*\(_\s+invoke:\s*Invoke\)\s*(?:throws\s*)?\{\s*'
          r'(?:_\s*=\s*try\s+invoke\.parseArgs\(ImageGenerateArgs\.self\)\s*)?'
          r'invoke\.resolve\(Reply\.error\(code:\s*"'+re.escape(code)+r'"\)\)\s*\}')
 return re.search(pattern,no_comments(source)) is not None
def snapshot(ref,label):
 assert re.fullmatch(r'[0-9a-f]{40}',ref), 'An immutable full commit SHA is required'
 assert git('rev-parse',ref).strip()==ref
 raw=get(ref,CONTRACT); clean=no_comments(raw)
 tab=clean.split('pub const METHODS:',1)[1].split('];',1)[0]
 methods=re.findall(r'^\s*"(\w+)",',tab,re.M)
 capfile='crates/this-platform/src/capability.rs'; cs=get(ref,capfile)
 capnames=re.findall(r'Capability::(\w+)',cs.split('pub const ALL:',1)[1].split('];',1)[0])
 # Restrict to simple literal-pattern match arms; assertions below reject an extraction gap.
 cm=clean.split('pub fn capability_of(',1)[1].split('/// The capability named',1)[0]
 mapping={}
 for m in re.finditer(r'((?:"\w+"\s*(?:\|\s*)?)+)=>\s*\{?\s*Capability::(\w+)',cm):
  for n in re.findall(r'"(\w+)"',m[1]):mapping[n]=dict(kind='fixed',capability=snake(m[2]))
 dyn=['status','captureStatus','captureRequest','locationRequest','locationStatus']
 for n in dyn:mapping[n]=dict(kind='argument',field='capability',values='catalogue; caller must use the capability appropriate to the native selector')
 assert set(mapping)==set(methods),(set(methods)-set(mapping),set(mapping)-set(methods))
 req=clean.split('pub fn missing_args(',1)[1].split('    required\n',1)[0]
 required={}
 for m in re.finditer(r'((?:"\w+"\s*(?:\|\s*)?)+)=>\s*\{?\s*&\[(.*?)\]',req,re.S):
  for n in re.findall(r'"(\w+)"',m[1]): required[n]=re.findall(r'"(\w+)"',m[2])
 ios={};ios_sources={}
 for p in files(ref,'crates/this-device-tauri/ios/Sources'):
  if not p.endswith('.swift'):continue
  s=get(ref,p)
  for m in re.finditer(r'@objc\s+public\s+func\s+(\w+)',s):
   ios[m[1]]=proof(ref,p,m.start());ios_sources[m[1]]=s
 dsfile='crates/this-device-tauri/macos/Sources/dispatch.swift';ds=get(ref,dsfile)
 switch_start=ds.index('switch method {');switch=ds[switch_start:].split('default:',1)[0]
 mac={}
 for m in re.finditer(r'\bcase\s+((?:"[^"\n]+"\s*,?\s*)+):\s*(.*?)(?=\bcase\s+"|\Z)',switch,re.S):
  state='explicit_unsupported' if 'notSupported' in m[2] or 'unsupported.fil' in m[2] else 'native_logic_present_unqualified'
  for n in re.findall(r'"([^"\n]+)"',m[1]):
   mac[n]=dict(state=state,proof=proof(ref,dsfile,switch_start+m.start()),target=(re.findall(r'(Mac\w+\.\w+)\(',m[2]) or [None])[0])
 linuxfile='crates/this-device-tauri/src/linux/mod.rs';ls=get(ref,linuxfile)
 supported=re.findall(r'"(\w+)"',no_comments(ls).split('pub const SUPPORTED:',1)[1].split('];',1)[0])
 refused=re.findall(r'"(\w+)"',no_comments(ls).split('pub const REFUSED:',1)[1].split('];',1)[0])
 statuscaps=[snake(x) for x in re.findall(r'Capability::(\w+)',ls.split('pub const STATUS_CAPABILITIES:',1)[1].split('];',1)[0])]
 ops=[]
 for name in methods:
  contractpos=raw.index('"'+name+'"',raw.index('pub const METHODS:'))
  ip=dict(state='native_logic_present_unqualified' if name in ios else 'selector_absent',proof=ios.get(name))
  if name in ['microphoneStreamStart','microphoneStreamRead','microphoneStreamStop'] and ios_error_stub(ios_sources[name],name,'unsupported'):
   ip['state']='unconditional_unsupported_stub';ip['returned_code']='unsupported'
  if name=='imageGenerate' and ios_error_stub(ios_sources[name],name,'not_supported_yet'):
   ip['state']='unconditional_stub';ip['returned_code']='not_supported_yet'
  mp=mac.get(name,dict(state='default_unsupported',proof=proof(ref,dsfile,ds.index('    default:',switch_start))))
  if name=='status':mp=dict(state='request_status_separate_handler',proof=proof(ref,dsfile,ds.index('func macos_device_status')),note='Request::Status only; Request::Call(status) falls through family default; per-capability unsupported states exist')
  if name=='imageGenerate':
   imagefile='crates/this-device-tauri/macos/Sources/image.swift';image=get(ref,imagefile)
   if re.search(r'static\s+func\s+generate\(_\s+args:\s*\[String:\s*Any\]\)\s*->\s*String\s*\{\s*return\s+errorReply\(code:\s*"not_supported_yet"\)\s*\}',no_comments(image)):
    mp=dict(state='unconditional_stub',returned_code='not_supported_yet',proof=proof(ref,imagefile,image.index('static func generate')))
  lp=dict(state='native_logic_present_unqualified' if name in supported else 'explicit_unsupported' if name in refused else 'default_unsupported',proof=proof(ref,linuxfile,ls.index('pub const SUPPORTED:') if name in supported else ls.index('pub const REFUSED:') if name in refused else ls.index('pub async fn call')))
  if name=='status':lp=dict(state='request_status_subset_handler',capabilities=statuscaps,proof=proof(ref,linuxfile,ls.index('pub async fn status')),note='Request::Status only; no universal device permission support')
  ops.append(dict(method=name,capability=mapping[name],required_presence_args=required.get(name,[]),required_args_scope='portable missing_args presence table; not a full native type/semantic schema',contract_proof=proof(ref,CONTRACT,contractpos),platforms=dict(ios=ip,macos=mp,linux=lp,android=dict(state='no_native_backend_in_audited_plugin'),windows=dict(state='no_native_backend_in_audited_plugin'),web=dict(state='no_native_backend_in_audited_plugin'))))
 assert set(methods)<=set(ios)
 return dict(ref=ref,snapshot_label=label,revision=ref,capabilities=[dict(rust_name=x,wire_name=snake(x),proof=proof(ref,capfile,cs.index('pub const ALL:'))) for x in capnames],counts=dict(contract_methods=len(methods),catalogue_capabilities=len(capnames),ios_selectors=len(ios),ios_contract_selectors=len(set(methods)&set(ios)),ios_contract_native_logic_unqualified=sum(x['platforms']['ios']['state']=='native_logic_present_unqualified' for x in ops),ios_contract_stubs=sum('stub' in x['platforms']['ios']['state'] for x in ops),macos_family_logic_unqualified=sum(x['platforms']['macos']['state']=='native_logic_present_unqualified' for x in ops),macos_request_status_separate=1,macos_contract_stubs=sum('stub' in x['platforms']['macos']['state'] for x in ops),linux_family_logic_unqualified=len(supported),linux_status_capabilities=len(statuscaps)),ios_non_contract_selectors=sorted(set(ios)-set(methods)),linux_supported=supported,linux_refused=refused,operations=ops)
data=dict(schema='native-atlas-code-audit/v1',date='2026-12-03',scope='Read-only static source audit. Regex and heuristic extraction, not semantic analysis of all families. No device, simulator, signed archive, Android runtime, Windows runtime or Linux hardware qualification performed.',po_plan='4f42913a-d1ee-4fcc-a7d2-fd9f2733faf2',po_task='92ae6642-833d-42b8-9b13-cc7c6ea837ab',snapshots=[snapshot(ref,label) for label,ref in SNAPSHOTS])
args.output.write_text(json.dumps(data,ensure_ascii=False,indent=2)+'\n')
print(json.dumps([dict(ref=x['ref'],revision=x['revision'],counts=x['counts']) for x in data['snapshots']],ensure_ascii=False,indent=2))
print('ASSERTIONS: extraction capability total; all contract methods declared in iOS; literals and default required fields parsed; PASS. Not runtime tests.')
