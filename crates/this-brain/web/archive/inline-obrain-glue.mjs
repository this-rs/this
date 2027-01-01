// CI-only local wasm-bindgen inline-glue compatibility fixture.
import fs from 'node:fs';import path from 'node:path';import assert from 'node:assert/strict';import {createHash} from 'node:crypto';
const [entry,output]=process.argv.slice(2),root=path.dirname(path.resolve(entry));
const sha=x=>createHash('sha256').update(x).digest('hex');
let source=fs.readFileSync(entry,'utf8'),parts=[],seen=new Set(),alias=[];
source=source.replace(/^\s*import\s*\{([\s\S]*?)\}\s*from\s*['"]([^'"]+)['"]\s*;?\s*$/gm,(_,bindings,name)=>{
  assert(name.startsWith('./snippets/')&&!name.includes('..'),'external/non-snippet import refused');
  const file=path.resolve(root,name);assert(file.startsWith(root+'/snippets/'),'snippet escaped local asset directory');
  const exact=fs.readFileSync(file,'utf8');
  assert(!/^\s*import\s/m.test(exact),'nested imports not supported in inline fixture');
  if(!seen.has(file)){parts.push(exact);seen.add(file);console.log('local snippet',name,sha(exact))}
  for(const entry of bindings.split(',').map(x=>x.trim()).filter(Boolean)){
    const bits=entry.split(/\s+as\s+/);assert(bits.length<=2&&bits.every(x=>/^[A-Za-z_$][\w$]*$/.test(x)),'unexpected import binding');
    if(bits.length===2&&bits[0]!==bits[1])alias.push('const '+bits[1]+'='+bits[0]+';');
  }
  return '';
});
assert(parts.length>0,'Expected at least one pinned wasm-bindgen inline snippet');
assert(!/^\s*import\s/m.test(source),'external module import remains');
const result=parts.join('\n')+'\n'+alias.join('\n')+'\n'+source;
fs.writeFileSync(output,result);console.log('inline glue sha256',sha(result));
