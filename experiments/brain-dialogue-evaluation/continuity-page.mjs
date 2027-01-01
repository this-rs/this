import fs from 'node:fs';
import { createHash, webcrypto } from 'node:crypto';
import { createInterface } from 'node:readline';
import { performance } from 'node:perf_hooks';
import assert from 'node:assert/strict';
import {join} from 'node:path';
import {gunzipSync} from 'node:zlib';

// Run only a trusted local V4.36 or V4.37 copy. Pin the page before evaluating any
// of its adapter code, never fetch a site or use a browser's saved state.
const dir = process.argv[2];
const load = name => fs.readFileSync(join(dir,name));
const sha256 = bytes => createHash('sha256').update(bytes).digest('hex');
const html = load('index.html').toString('utf8');
assert.ok([
  'ff6be1c648aec8eaac0b44d4148355b597a9d3ab94836eba01e81d4d54f0d0df', // 37
  'c8ef80f692bf0f550a7ee8e6dd9aa76cebcf31df425f51a82b00068c2c10dbc2', // 38
].includes(sha256(html)), 'unreviewed Iris page');
const embedded = name => Buffer.from(html.match(new RegExp('(?:^|[^A-Z_])'+name+'="([^"]+)"'))[1],'base64');
const model = load('language/intent-model.bin.gz');
assert.equal(sha256(gunzipSync(model)),'99538d5d0147b1eb0b121b0a3beeda205ec3bd390d279dbe63bf804b2c0aa9d5');
const obrain = gunzipSync(embedded('OBRAIN_WASM'));
const glue = embedded('OBRAIN_GLUE');
assert.equal(sha256(obrain),'e814a1467eab9fda138ac52ad5f05d00ab839a7a3eda233b573253058fa0fade');
assert.equal(sha256(glue),'be4e0db011e68534923f3abe05f5916618cf0320b398dc4bd887f811d5371890');
const brain = process.argv[3] ? fs.readFileSync(process.argv[3]) : gunzipSync(embedded('WASM'));
const digest = sha256(brain);
const brainModule = new WebAssembly.Module(brain);
assert.deepEqual(WebAssembly.Module.imports(brainModule),[]);
const obrainWasm = new WebAssembly.Module(obrain);
function segment(first, next) {
  const start = html.indexOf(first);
  const end = html.indexOf(next, start+first.length);
  assert.ok(start>=0 && end>start, first);
  return html.slice(start, end);
}
const fd=process.env.IRIS_REPLAY_FILE ? fs.openSync(process.env.IRIS_REPLAY_FILE,'wx',0o600) : null;
const capture=(inputBytes,outputBytes)=>{
  const input=Buffer.from(inputBytes).toString('utf8');
  if(JSON.parse(input).op!=='turn')return;
  const output=Buffer.from(outputBytes).toString('utf8');
  fs.writeSync(fd,'{"input":'+input+',"output":'+output+'}\n');
};
const adapter = new Function('fd','capture','document','window','localStorage','fetch','crypto','performance','instance','obrainLib', [
  '"use strict"; return (async()=>{',
  'const $=id=>document.getElementById(id);',
  segment('const enc=new TextEncoder(),dec=new TextDecoder();\nlet speechEnabled=', '// V419 opt-in archive bridge;').replace("if(r.error)throw Error(r.error);return r;","if(fd!==null)capture(b,new Uint8Array(engine.memory.buffer,o,engine.native_output_len()));if(r.error)throw Error(r.error);return r;"),
  segment('let irisLongArchive=null,irisLongArchiveStarting=false;', 'async function archiveAsk('),
  segment('async function ask(s,mode="text",publicOrigin=null)', 'async function init(){\n if(loading)'),
  segment('const freshCamera = () => ({frames: 0,', 'const cameraUi ='),
  'window.__elunSensors = {',
  segment('snapshot: () => ({camera:', '\n'),
  '};',

  'engine=instance.exports; obrainModule=obrainLib; publicResearchPolicy="disabled";',
  'await installIntentModel();',
  'materialize(native({op:"inspect",records:[]}));persist();refresh(); ready=true;',
  'return {ask,readDb, get last(){return last}, get records(){return records}, get memory(){return engine.memory.buffer.byteLength}, close:()=>db.free()};',
  '})();',
].join('\n'));
let session=0;
async function run({id,turns}) {
  assert.ok(typeof id==='string' && Array.isArray(turns) && turns.every(s=>typeof s==='string'));
  const elements=new Map(),storage=new Map();
  const element=()=>({replaceChildren(){}, append(){},textContent:''});
  const document={createElement:element,getElementById(k){if(!elements.has(k)) elements.set(k,element());return elements.get(k)}};
  const localStorage={getItem:k=>storage.get(k)??null,setItem:(k,v)=>storage.set(k,v)};
  const fetch=async path=>{if(path!=='./language/intent-model.bin.gz') throw Error('External requests disabled');return new Response(model)};
  const lib=await import('data:text/javascript;base64,'+glue.toString('base64')+'#'+session++);
  const initialized=await lib.default({module_or_path:obrainWasm});
  const page=await adapter(fd,capture,document,{},localStorage,fetch,webcrypto,performance,new WebAssembly.Instance(brainModule),lib);
  const responses=[];
  try {
    for(const input of turns) {
      const n=page.records.length;
      const start=performance.now();
      const ok=await page.ask(input);
      const elapsed_ms=performance.now()-start;
      const last=ok ? page.last : null;
      const readback=page.readDb();
      assert.deepEqual(page.records,readback.records);
      assert.deepEqual(readback.records,JSON.parse(localStorage.getItem('elun-native-rhizome-v4')));
      const trace={
        act:last?.act??null,world:last?.world??null,decision:last?.decision??null,
        digest:readback.records.at(-1)?.digest??null,events:readback.records.length,
        delta:readback.records.slice(n),turn_receipt:last?.turn_receipt??null,descent:last?.descent??null,nodes:readback.graph.nodes.length,edges:readback.graph.edges.length,
        memory_bytes:page.memory,obrain_memory_bytes:initialized.memory.buffer.byteLength,
        lexical_tokens:last?.text_metrics?.lexical_tokens??null,engine_ms:ok ? Number(elements.get('engineTime').textContent) : null,
        wasm_sha256:digest,
      };
      if (process.env.IRIS_FULL_RECEIPT==='1' && last) {
        const {records,graph,...receipt}=last;
        trace.receipt=receipt;
      }
      responses.push({reply:last?.text??'',trace,elapsed_ms,...ok?{}:{error:elements.get('receipt')?.textContent||'turn refused'}});
    }
  } finally {page.close()}
  return {id,turns:responses};
}
for await (const line of createInterface({input:process.stdin,crlfDelay:Infinity})) {
  if(!line.trim())continue;
  const dialog=JSON.parse(line);
  console.log(JSON.stringify(await run(dialog)));
}

if(fd!==null)fs.closeSync(fd);
