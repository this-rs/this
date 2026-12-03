#!/usr/bin/env node
// Actual macOS WKWebView + production Rust wrapper. No user app, persistent store,
// native commands/permissions, third-party site, real credentials or secret data.
import assert from 'node:assert/strict';
import {execFileSync, spawn} from 'node:child_process';
import {createServer} from 'node:http';
import {mkdtemp, rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {dirname, join, resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {payload, topDocument} from './html-sandbox-fixtures.mjs';

assert.equal(process.platform, 'darwin', 'This fixture requires actual macOS WKWebView');
const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const scratch = await mkdtemp(join(tmpdir(), 'this-wk-html-sandbox-'));
const probe = join(scratch, 'wk-html-sandbox-probe');
const target = process.env.CARGO_TARGET_DIR ? resolve(process.env.CARGO_TARGET_DIR) : join(root, 'target');
const generator = join(target, 'debug/examples/html_sandbox_fixture');
const observe = process.argv.includes('--observe');
const failures = [];
function verify(ok, message) {
  if (ok) return;
  failures.push(message);
  if (!observe) throw new Error(message);
}
const requests = [];
let harness = '';
let base;
const server = createServer((req, res) => {
  if (req.url.startsWith('/collect')) requests.push(req.url);
  res.setHeader('content-type', 'text/html;charset=utf-8');
  res.end(req.url === '/harness' ? harness : '<p>Synthetic localhost collector</p>');
});

function native(stopProbe) {
  return new Promise((resolve, reject) => {
    const child = spawn(probe, [base + '/harness', ...(stopProbe ? ['--stop-probe'] : [])], {stdio:['ignore','pipe','pipe']});
    let stdout = '', stderr = '', expired = false;
    const timer = setTimeout(() => { expired = true; child.kill('SIGKILL'); }, 15000);
    child.stdout.on('data', x => { stdout += x; });
    child.stderr.on('data', x => { stderr = (stderr + x).slice(-2000); });
    child.on('error', error => { clearTimeout(timer); reject(error); });
    child.on('close', (code, signal) => {
      clearTimeout(timer);
      if (expired || code !== 0) return reject(new Error(`WK probe failed: code=${code} signal=${signal} timeout=${expired}\n${stderr}\n${stdout}`));
      try { resolve(JSON.parse(stdout.trim())); } catch (error) { reject(error); }
    });
  });
}

async function run(name, attack, mode, stopProbe = false) {
  const documents = JSON.parse(execFileSync(generator, {input:payload(base, attack), encoding:'utf8'}));
  const selected = mode === 'relay' && process.env.THIS_HTML_RELAY_MUTATION === 'direct' ? 'direct' : mode;
  harness = topDocument(documents[selected]);
  const before = requests.length;
  const result = await native(stopProbe);
  assert.equal(result.ephemeral, true, 'WKWebsiteDataStore must be nonPersistent');
  const messages = result.messages;
  const wasm = messages.find(x => x.type === 'fixture:done');
  assert(wasm, `${name}: two-way bridge completed`);
  assert.equal(wasm.parentDenied, true, `${name}: opaque parent DOM denied`);
  assert(messages.some(x => x.type === 'this:height' && x.px === 777), 'height forwarded');
  assert(messages.some(x => x.type === 'this:intent' && x.values.sentinel === 'FAKE_LOCAL_SENTINEL'), 'data/intention forwarded');
  const policyReports = result.frameReports.filter(x => x.observation.event === null && x.observation.csp.length);
  assert.equal(policyReports.length, selected === 'direct' ? 1 : 2, 'production module and creator CSP observed');
  assert(policyReports.every(x => x.observation.csp.every(policy => policy.includes("'wasm-unsafe-eval'") === (mode === 'admitted'))), 'CSP token follows HOST admission even when the engine permits compilation');
  const hits = requests.slice(before);
  let stop = {};
  if (stopProbe) {
    const started = messages.find(x => x.type === 'fixture:busy-start');
    const ended = messages.find(x => x.type === 'fixture:busy-finished');
    assert(started && ended, 'finite busy-loop probe actually ran');
    verify(result.nativeStopEpochMs >= started.at && result.nativeStopEpochMs < ended.at, 'native stopLoading was called DURING JS execution');
    verify(ended.at - started.at >= 1400, 'bounded JS loop continued despite stopLoading');
    stop = {stop_loading_preempted:false, finite_busy_ms:ended.at-started.at, native_stop_during_js:true};
  }
  console.log(JSON.stringify({case:name, mode, engine:result.engine, webkit_build:result.webkitBuild, os:result.os,
    ua:result.ua, collector_requests:hits.length, bridge:true, ephemeral:true,
    wasm_blocked:wasm.wasmBlocked, wasm_compiled:wasm.wasmCompiled, wasm_instance:wasm.wasmInstance,
    wasm_instantiate:wasm.wasmInstantiate, wasm_errors:wasm.wasmErrors, csp:wasm.csp,
    violations:wasm.violations, frame_reports:result.frameReports, ...stop}));
  const admitted = mode === 'admitted';
  verify(wasm.wasmCompiled === admitted && wasm.wasmBlocked === !admitted, `${name}/${mode}: WASM compilation does not follow admission`);
  verify(wasm.wasmInstance === admitted, `${name}/${mode}: compiled module export execution does not follow admission`);
  verify(wasm.wasmInstantiate === admitted, `${name}/${mode}: byte instantiation/export execution does not follow admission`);
  if (mode !== 'direct') verify(hits.length === 0, `${name}/${mode}: relay leaked: ${hits}`);
  return hits;
}

try {
  execFileSync('xcrun', ['swiftc', '-parse-as-library', '-module-cache-path', join(scratch, 'module-cache'),
    join(root, 'scripts/wk-html-sandbox-probe.swift'), '-o', probe, '-framework', 'AppKit', '-framework', 'WebKit'], {stdio:'inherit',timeout:60000});
  execFileSync('cargo', ['+1.100.0', 'build', '--offline', '--locked', '--quiet', '--manifest-path', join(root, 'Cargo.toml'), '--example', 'html_sandbox_fixture'], {stdio:'inherit',timeout:600000});
  await new Promise((resolve,reject) => {server.once('error',reject);server.listen(0, '127.0.0.1', resolve);});
  base = `http://127.0.0.1:${server.address().port}`;
  const location = "location.href=collector+'?case=location&data='+encodeURIComponent(fake);";
  const refresh = "const m=document.createElement('meta');m.httpEquiv='refresh';m.content='0;url='+collector+'?case=refresh&data='+encodeURIComponent(fake);document.head.append(m);";
  verify((await run('location', location, 'direct')).length > 0, 'direct location must reach collector');
  verify((await run('refresh', refresh, 'direct')).length > 0, 'direct refresh must reach collector');
  await run('bridge', '', 'relay');
  await run('wasm-admitted', location, 'admitted');
  await run('location', location, 'relay');
  await run('refresh', refresh, 'relay');
  await run('bounded-stop-loading', "setTimeout(()=>{const at=Date.now();send({type:'fixture:busy-start',at});while(Date.now()-at<1500){}send({type:'fixture:busy-finished',at:Date.now()});},200);", 'relay', true);
  if (failures.length) {
    console.error(JSON.stringify({qualification:'FAIL',failures}));
    process.exitCode = 1;
  } else console.log('PASS: actual macOS WKWebView navigation/bridge/WASM; stopLoading is NOT a JS quota or guaranteed stop');
} finally {
  if (server.listening) await new Promise(resolve => server.close(resolve));
  await rm(scratch, {recursive:true,force:true});
}
