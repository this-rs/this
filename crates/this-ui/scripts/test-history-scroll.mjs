#!/usr/bin/env node
// Real this-ui WASM + synthetic paginated host. Localhost only, no user data or network
// installation. Requires cached Rust crates, wasm-bindgen and an installed Chrome.
import assert from 'node:assert/strict';
import {execFileSync, spawn} from 'node:child_process';
import {createServer} from 'node:http';
import {existsSync, readFileSync} from 'node:fs';
import {mkdtemp, rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {dirname, join, resolve} from 'node:path';
import {fileURLToPath} from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const target = resolve(process.env.CARGO_TARGET_DIR || join(root, 'target'));
const scratch = await mkdtemp(join(tmpdir(), 'this-history-scroll-'));
// Let rustup/Cargo use the caller's normal selection (including an explicitly supplied
// RUSTUP_TOOLCHAIN); never force a host architecture in this portable browser fixture.
const env = {...process.env};
execFileSync('cargo', ['build', '--offline', '--manifest-path', join(root, 'Cargo.toml'),
  '--example', 'history_fixture', '--target', 'wasm32-unknown-unknown'], {env, stdio: 'inherit'});
execFileSync('wasm-bindgen', ['--target', 'web', '--out-dir', scratch, '--out-name', 'history_fixture',
  join(target, 'wasm32-unknown-unknown/debug/examples/history_fixture.wasm')], {stdio: 'inherit'});
const html = `<!doctype html><meta charset="utf-8"><title>this-ui history viewport regression</title>
<script type="module">
import init, {fixture_command, fixture_state} from './history_fixture.js';
await init(); window.fixture = {command: fixture_command, state: () => JSON.parse(fixture_state())};
if (location.pathname === '/self-test') {
  const report = document.createElement('pre'); report.id = 'history-report';
  document.body.append(report); report.textContent = 'Running production history viewport checks…';
  const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
  const rows = () => [...document.querySelectorAll('[data-vw-message-id]')];
  const check = (condition, message) => { if (!condition) throw new Error(message); };
  const until = async predicate => {
    for (let attempt=0; attempt<150; attempt++) { if(predicate()) return; await sleep(20); }
    throw new Error('Timed out waiting for fixture state');
  };
  const result = {};
  try {
    await until(() => rows().length===40);
    const viewport = document.getElementById('history-viewport');
    result.initial_rows = rows().length;
    check(fixture.state().requests===0, 'mount requested history');
    viewport.scrollTop=120; await sleep(40);
    const retained=rows(), anchor=retained.find(row=>row.getBoundingClientRect().bottom>viewport.getBoundingClientRect().top);
    const top=anchor.getBoundingClientRect().top;
    document.querySelector('.vw-older').click();
    await until(() => rows().length===80 && !fixture.state().loading); await sleep(80);
    result.anchor_delta_px=Math.abs(anchor.getBoundingClientRect().top-top);
    result.retained_dom_rows=retained.filter(row=>row.isConnected && rows().includes(row)).length;
    check(result.anchor_delta_px<=1, 'reading anchor moved '+result.anchor_delta_px+'px');
    check(result.retained_dom_rows===40, 'existing DOM rows were replaced');
    fixture.command('append'); await sleep(40);
    result.rows_after_append=rows().length; check(rows().length===81, 'host page was locally truncated');
    fixture.command('reset'); fixture.command('fail-next'); await sleep(40); viewport.scrollTop=0;
    viewport.dispatchEvent(new WheelEvent('wheel',{deltaY:-120,bubbles:true}));
    await until(() => fixture.state().error!==null);
    const requests=fixture.state().requests;
    viewport.dispatchEvent(new WheelEvent('wheel',{deltaY:-120,bubbles:true})); await sleep(80);
    result.error_auto_retries=fixture.state().requests-requests;
    check(result.error_auto_retries===0, 'error auto-retried');
    document.querySelector('.vw-older').click();
    await until(() => rows().length===80 && fixture.state().error===null);
    const oldScope=rows(); fixture.command('scope'); await sleep(40);
    result.scope_rows=rows().length; check(rows().length===40 && oldScope.every(row=>!row.isConnected), 'scope was not reset');
    fixture.command('short'); await sleep(100);
    const shortRequests=fixture.state().requests;
    check(rows().length===1, 'short history drained on mount');
    viewport.dispatchEvent(new WheelEvent('wheel',{deltaY:-120,bubbles:true}));
    await until(() => rows().length===4 && !fixture.state().loading);
    result.short_page_requests=fixture.state().requests-shortRequests;
    check(result.short_page_requests===1 && !fixture.state().has_more, 'short page did not terminate');
    result.status='PASS'; result.gesture='synthetic upward WheelEvent';
  } catch (error) { result.status='FAIL'; result.error=String(error); }
  window.historyReport=result; report.textContent=JSON.stringify(result,null,2);
}
</script><body></body>`;
const server = createServer((request, response) => {
  if (request.url === '/' || request.url === '/fixture' || request.url === '/self-test') {
    response.setHeader('content-type', 'text/html;charset=utf-8'); response.end(html);
  } else if (['/history_fixture.js', '/history_fixture_bg.wasm'].includes(request.url)) {
    response.setHeader('content-type', request.url.endsWith('.wasm') ? 'application/wasm' : 'text/javascript');
    response.end(readFileSync(join(scratch, request.url.slice(1))));
  } else { response.writeHead(404); response.end(); }
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
const url = `http://127.0.0.1:${server.address().port}/fixture`;
if (process.argv.includes('--serve')) {
  console.log(`History fixture: ${url}`);
  console.log(`Self-running DOM measurement: ${url.replace('/fixture', '/self-test')}`);
  console.log('window.fixture.command("reset"|"scope"|"short"|"fail-next"|"append"|"empty-loading"|"empty-error"|"unmount")');
  await new Promise(() => {});
}

const chromePath = process.env.CHROME_BIN || [
  '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', '/usr/bin/google-chrome',
  '/usr/bin/chromium', '/usr/bin/chromium-browser',
].find(existsSync);
assert(chromePath, 'Set CHROME_BIN to an installed Chrome/Chromium binary');
const profile = await mkdtemp(join(tmpdir(), 'this-history-chrome-'));
const chrome = spawn(chromePath, ['--headless=new', '--remote-debugging-pipe',
  `--user-data-dir=${profile}`, '--no-first-run', '--no-default-browser-check',
  '--disable-background-networking', '--disable-component-update', '--disable-sync',
  '--disable-extensions', '--disable-gpu', '--disable-gpu-vsync',
  '--no-proxy-server', '--mute-audio', 'about:blank'],
{stdio: ['ignore', 'ignore', 'pipe', 'pipe', 'pipe']});
let buffer = Buffer.alloc(0), serial = 0, stderr = '', browserExceptionCount = 0;
const browserExceptions = [];
const pending = new Map();
chrome.stderr.on('data', chunk => { stderr = (stderr + chunk).slice(-2000); });
chrome.stdio[4].on('data', chunk => {
  buffer = Buffer.concat([buffer, chunk]);
  let end;
  while ((end = buffer.indexOf(0)) >= 0) {
    const raw = buffer.subarray(0, end).toString(); buffer = buffer.subarray(end + 1);
    if (!raw) continue;
    const message = JSON.parse(raw), request = pending.get(message.id);
    if (message.method === 'Runtime.exceptionThrown') {
      browserExceptionCount++;
      if (browserExceptions.length < 3) {
        const detail = message.params.exceptionDetails;
        browserExceptions.push({
          text: detail.text,
          description: detail.exception?.description?.slice(0, 500),
        });
      }
    }
    if (request) {
      clearTimeout(request.timer); pending.delete(message.id);
      message.error ? request.reject(new Error(JSON.stringify(message.error))) : request.resolve(message.result);
    }
  }
});
function cdp(method, params = {}, sessionId) {
  const id = ++serial;
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => { pending.delete(id); reject(new Error(`${method} timeout: ${stderr}`)); }, 60000);
    pending.set(id, {resolve, reject, timer});
    chrome.stdio[3].write(JSON.stringify({id, method, params, ...(sessionId ? {sessionId} : {})}) + '\0');
  });
}
const pause = ms => new Promise(resolve => setTimeout(resolve, ms));
let session;
async function evaluate(expression) {
  const result = await cdp('Runtime.evaluate', {expression, returnByValue: true, awaitPromise: true}, session);
  if (result.exceptionDetails) throw new Error(JSON.stringify(result.exceptionDetails));
  return result.result.value;
}
async function waitFor(expression, label) {
  for (let attempt = 0; attempt < 150; attempt++) {
    if (await evaluate(expression)) return;
    await pause(20);
  }
  throw new Error(`Timed out: ${label}; ${(await evaluate('document.body.innerText')).slice(0,1000)}`);
}
const count = 'document.querySelectorAll("[data-vw-message-id]").length';
const viewport = 'document.getElementById("history-viewport")';
async function command(name) {
  await evaluate(`fixture.command(${JSON.stringify(name)})`);
  await pause(30);
}
async function wheelUp() {
  await cdp('Input.dispatchMouseEvent', {type: 'mouseWheel', x: 120, y: 120, deltaX: 0, deltaY: -120}, session);
}
async function wheelDown() {
  await cdp('Input.dispatchMouseEvent', {type: 'mouseWheel', x: 120, y: 120, deltaX: 0, deltaY: 120}, session);
}
async function pressSpace() {
  const key = {key: ' ', code: 'Space', windowsVirtualKeyCode: 32, nativeVirtualKeyCode: 32};
  await cdp('Input.dispatchKeyEvent', {type: 'keyDown', text: ' ', unmodifiedText: ' ', ...key}, session);
  await cdp('Input.dispatchKeyEvent', {type: 'keyUp', ...key}, session);
}

try {
  const version = await cdp('Browser.getVersion');
  const {targetId} = await cdp('Target.createTarget', {url: 'about:blank'});
  ({sessionId: session} = await cdp('Target.attachToTarget', {targetId, flatten: true}));
  await cdp('Page.enable', {}, session);
  await cdp('Runtime.enable', {}, session);
  await cdp('Page.navigate', {url}, session);
  await waitFor(`window.fixture && ${count} === 40`, 'initial 40 rows');
  assert.equal(await evaluate('fixture.state().requests'), 0, 'mount must not request old rows');
  await evaluate(`${viewport}.scrollTop=120; window.retained=[...document.querySelectorAll('[data-vw-message-id]')];
    window.anchor=retained.find(row=>row.getBoundingClientRect().bottom>${viewport}.getBoundingClientRect().top);
    window.anchorTop=anchor.getBoundingClientRect().top;`);
  await evaluate('document.querySelector(".vw-older").click()');
  await waitFor(`${count} === 80 && !fixture.state().loading`, 'first older page');
  await pause(60);
  const offset = await evaluate('Math.abs(anchor.getBoundingClientRect().top-anchorTop)');
  assert(offset <= 1, `prepend keeps reading anchor (delta ${offset}px), native anchoring disabled`);
  assert(await evaluate('retained.every(row=>row.isConnected && document.querySelector(`[data-vw-message-id="${row.dataset.vwMessageId}"]`)===row)'), 'keyed rows retain DOM identity');
  await command('append');
  assert.equal(await evaluate(count), 81, 'host page is not locally truncated and append evicts nobody');
  console.log(JSON.stringify({case:'prepend', anchor_delta_px:offset, retained_dom_rows:40, rendered_after_append:81}));

  await command('reset');
  await evaluate(`${viewport}.scrollTop=${viewport}.scrollHeight - ${viewport}.clientHeight - 120`);
  await command('append');
  await waitFor(`${count} === 41`, 'append while reading above the bottom');
  const readingGap = await evaluate(`${viewport}.scrollHeight - ${viewport}.scrollTop - ${viewport}.clientHeight`);
  assert(readingGap > 48, `reading above bottom was pulled down (gap ${readingGap}px)`);
  await command('reset');
  await evaluate(`${viewport}.scrollTop=${viewport}.scrollHeight`);
  await pause(60);
  await evaluate(`(async () => {
    for (let i=0; i<5; i++) {
      fixture.command('append');
      await new Promise(resolve => setTimeout(resolve, 0));
    }
  })()`);
  await waitFor(`${count} === 45`, 'five live appends');
  await waitFor(`${viewport}.scrollHeight - ${viewport}.scrollTop - ${viewport}.clientHeight <= 48`, 'streaming appends follow the bottom');
  const burstBottomGap = await evaluate(`${viewport}.scrollHeight - ${viewport}.scrollTop - ${viewport}.clientHeight`);
  assert(burstBottomGap <= 48, `streaming appends left a ${burstBottomGap}px gap`);
  await command('reset');
  await evaluate(`${viewport}.scrollTop=${viewport}.scrollHeight`);
  await pause(60);
  await command('bulk-append');
  await waitFor(`${count} === 120`, 'bounded DOM after two thousand live messages');
  const liveBottomGap = await evaluate(`${viewport}.scrollHeight - ${viewport}.scrollTop - ${viewport}.clientHeight`);
  assert(liveBottomGap <= 48, `live append at bottom left a ${liveBottomGap}px gap`);
  const recentFirst = await evaluate('document.querySelector("[data-vw-message-id]").dataset.vwMessageId');
  const loadedBeforeMove = await evaluate('fixture.state().loaded');
  await evaluate('document.querySelector(".vw-older").click()');
  await waitFor(`document.querySelector("[data-vw-message-id]").dataset.vwMessageId !== ${JSON.stringify(recentFirst)}`, 'older loaded window');
  assert.equal(await evaluate(count), 120, 'older movement retained too many DOM rows');
  assert.equal(await evaluate('fixture.state().loaded'), loadedBeforeMove, 'cached older rows triggered a store request');
  await evaluate('document.querySelectorAll(".vw-older")[1].click()');
  await waitFor(`document.querySelector("[data-vw-message-id]").dataset.vwMessageId === ${JSON.stringify(recentFirst)}`, 'newer loaded window');
  assert.equal(await evaluate(count), 120, 'newer movement retained too many DOM rows');
  await evaluate(`${viewport}.scrollTop=0; window.shiftAnchor=document.querySelector('[data-vw-message-id]');
    window.shiftAnchorTop=shiftAnchor.getBoundingClientRect().top;`);
  await wheelUp();
  await waitFor(`document.querySelector("[data-vw-message-id]").dataset.vwMessageId !== ${JSON.stringify(recentFirst)}`, 'wheel moved to cached older rows');
  await pause(60);
  const shiftDelta = await evaluate('Math.abs(shiftAnchor.getBoundingClientRect().top-shiftAnchorTop)');
  assert(shiftDelta <= 1, `cached-page shift moved the reading anchor by ${shiftDelta}px`);
  await evaluate(`${viewport}.scrollTop=${viewport}.scrollHeight`); await wheelDown();
  await waitFor(`document.querySelector("[data-vw-message-id]").dataset.vwMessageId === ${JSON.stringify(recentFirst)}`, 'wheel moved to cached newer rows');
  assert.equal(await evaluate(count), 120, 'wheel movement exceeded the DOM cap');
  assert.equal(await evaluate('fixture.state().loaded'), loadedBeforeMove, 'wheel reloaded a cached page');
  console.log(JSON.stringify({case:'live-window', loaded:loadedBeforeMove, dom_rows:120, both_directions:true, wheel:true, anchor_delta_px:shiftDelta, bottom_gap_after_append_px:liveBottomGap, bottom_gap_after_burst_px:burstBottomGap, reading_gap_after_append_px:readingGap}));

  await command('three-pages'); await command('slow-next');
  await evaluate(`${viewport}.scrollTop=0; document.querySelector('.vw-older').click()`);
  await waitFor('fixture.state().loading', 'delayed older page started');
  await evaluate(`window.delayedAnchor=document.querySelector('[data-vw-message-id="first-190"]');
    ${viewport}.scrollTop += delayedAnchor.getBoundingClientRect().top-${viewport}.getBoundingClientRect().top-20;
    window.delayedAnchorTop=delayedAnchor.getBoundingClientRect().top;`);
  await waitFor('fixture.state().loaded===160 && !fixture.state().loading', 'delayed older page completed');
  await pause(60);
  assert(await evaluate('delayedAnchor.isConnected'), 'late prepend evicted the message read while loading');
  assert((await evaluate('Math.abs(delayedAnchor.getBoundingClientRect().top-delayedAnchorTop)'))<=1, 'late prepend moved the reading anchor');
  assert((await evaluate(count))<=120, 'delayed prepend exceeded the DOM cap');
  console.log(JSON.stringify({case:'delayed-prepend', kept_reading_anchor:true, dom_rows:await evaluate(count)}));

  await command('four-hundred');
  for (let i=0; i<6; i++) {
    const expected=280-40*(i+1);
    await evaluate('document.querySelector(".vw-older").click()');
    await waitFor(`document.querySelector('[data-vw-message-id]')?.dataset.vwMessageId === 'large-${String(expected).padStart(3,'0')}'`, `cached older page ${i+1}`);
  }
  await evaluate(`window.deletedAnchor=document.querySelector('[data-vw-message-id="large-100"]');
    ${viewport}.scrollTop += deletedAnchor.getBoundingClientRect().top-${viewport}.getBoundingClientRect().top-20;
    window.deletedAnchorTop=deletedAnchor.getBoundingClientRect().top;`);
  await command('remove:large-040');
  assert(await evaluate('deletedAnchor.isConnected'), 'removing the first rendered id jumped to the feed tail');
  assert((await evaluate('Math.abs(deletedAnchor.getBoundingClientRect().top-deletedAnchorTop)'))<=1, 'first-row deletion moved the reading anchor');
  assert((await evaluate(count))<=120, 'deletion exceeded the DOM cap');
  console.log(JSON.stringify({case:'first-row-deletion', kept_reading_anchor:true, dom_rows:await evaluate(count)}));

  for (const blocked of ['force-error','force-loading']) {
    await command('reset'); await command('four-hundred'); await command(blocked);
    const beforeCached=await evaluate('fixture.state().requests');
    await evaluate(`${viewport}.scrollTop=0`);
    await wheelUp();
    await waitFor('document.querySelector("[data-vw-message-id]")?.dataset.vwMessageId === "large-240"', `${blocked} permits cached older navigation`);
    assert.equal(await evaluate('fixture.state().requests'), beforeCached, 'cached move sent a remote request');
  }
  console.log(JSON.stringify({case:'cached-under-host-state', error:true, loading:true, no_remote_request:true}));

  await command('reset'); await command('four-hundred');
  for (let i=0; i<3; i++) {
    const expected=280-40*(i+1);
    await evaluate('document.querySelector(".vw-older").click()');
    await waitFor(`document.querySelector('[data-vw-message-id]')?.dataset.vwMessageId === 'large-${String(expected).padStart(3,'0')}'`, `prepare newer button ${i+1}`);
  }
  await evaluate(`${viewport}.scrollTop=${viewport}.scrollHeight; document.querySelectorAll('.vw-older')[1].focus()`);
  await pause(80);
  await pressSpace(); await pause(80);
  assert.equal(await evaluate('document.querySelector("[data-vw-message-id]").dataset.vwMessageId'), 'large-200', 'Space on a focused newer button advanced twice');
  console.log(JSON.stringify({case:'focused-space', page_moves:1}));

  await command('reset');
  await evaluate(`${viewport}.scrollTop=0`);
  const beforeWheel = await evaluate('fixture.state().requests');
  await pause(80);
  assert.equal(await evaluate('fixture.state().requests'), beforeWheel, 'programmatic scroll alone is not a user gesture');
  await wheelUp();
  await waitFor(`${count} === 80 && !fixture.state().loading`, 'wheel requests older rows');
  await pause(100);
  assert.equal(await evaluate('fixture.state().requests'), beforeWheel + 1, 'completion does not automatically request another page');

  await command('reset'); await command('fail-next');
  await evaluate(`${viewport}.scrollTop=0`); await wheelUp();
  await waitFor('fixture.state().error !== null', 'synthetic older-page error');
  const failedRequests = await evaluate('fixture.state().requests');
  await wheelUp(); await pause(100);
  assert.equal(await evaluate('fixture.state().requests'), failedRequests, 'an error never auto-retries');
  assert.equal(await evaluate(count), 40, 'failed page retains existing rows');
  await evaluate('document.querySelector(".vw-older").click()');
  await waitFor(`${count} === 80 && fixture.state().error === null`, 'explicit accessible retry');
  console.log(JSON.stringify({case:'upward-gesture-and-error', automatic_page_requests:1, error_auto_retries:0, explicit_retry:true}));

  await evaluate('window.oldScope=[...document.querySelectorAll("[data-vw-message-id]")]');
  await command('scope');
  assert.equal(await evaluate(count), 40, 'new conversation starts with one host page');
  assert(await evaluate('oldScope.every(row=>!row.isConnected)'), 'resolved filter scope drops old conversation elements');
  assert(await evaluate('[...document.querySelectorAll("[data-vw-message-id]")].every(row=>row.dataset.vwMessageId.startsWith("second-"))'), 'only the new conversation is visible');
  await command('short');
  const shortRequests = await evaluate('fixture.state().requests');
  await pause(120);
  assert.equal(await evaluate(count), 1);
  assert.equal(await evaluate('fixture.state().requests'), shortRequests, 'short page must not drain history on mount');
  await wheelUp();
  await waitFor(`${count} === 4 && !fixture.state().has_more`, 'upward gesture can paginate a non-overflowing page once');
  await wheelUp(); await pause(80);
  assert.equal(await evaluate('fixture.state().requests'), shortRequests + 1, 'exhausted history stops');

  await command('empty-loading');
  assert(await evaluate('document.querySelector(".vw-older").disabled && document.querySelector(".vw-older").getBoundingClientRect().height>0'), 'first-page waiting control remains visible with no rows');
  await command('empty-error');
  assert(await evaluate('!document.querySelector(".vw-older").disabled && document.querySelector(".vw-thread-error").getBoundingClientRect().height>0'), 'failed first page exposes Older retry, not a hidden empty view');
  await evaluate('document.querySelector(".vw-older").click()');
  await waitFor(`${count} === 40 && !fixture.state().loading`, 'first-page retry renders its rows');

  // Exact source IDs, not text or a global rank: all 400 messages have identical prose.
  const uuid = id => `00000000-0000-4000-8000-${id.toString(16).padStart(12,'0')}`;
  const row = id => `document.querySelector('[data-message-id="${uuid(id)}"]')`;
  const targetState = 'document.querySelector("[data-message-target-state]").dataset.messageTargetState';
  await command('target-fixture');
  const targetRequests = await evaluate('fixture.state().requests');
  assert.equal(await evaluate(count), 120);
  assert.equal(await evaluate(row(20)), null, 'target starts outside the three-page DOM');
  await command('target:20');
  await waitFor(`${row(20)} !== null && document.activeElement === ${row(20)}`, 'exact UUID target mounted and focused');
  const targetOffset = await evaluate(`Math.abs((${row(20)}.getBoundingClientRect().top + ${row(20)}.getBoundingClientRect().height/2) - (${viewport}.getBoundingClientRect().top + ${viewport}.clientHeight/2))`);
  assert(targetOffset <= 1, `target not centred (${targetOffset}px)`);
  assert.equal(await evaluate(count), 120);
  assert.equal(await evaluate(targetState), 'visible');
  for (let i=0; i<3; i++) await evaluate('document.querySelectorAll(".vw-older")[1].click()');
  await waitFor(`${row(20)} === null`, 'normal paging evicts a consumed target');
  assert.equal(await evaluate(targetState), 'outside-window', 'target request must not lock subsequent reading');
  await command('target:20');
  await waitFor(`${row(20)} !== null && document.activeElement === ${row(20)}`, 'new request can revisit the same UUID');
  await command(`remove:${uuid(20)}`);
  assert.equal(await evaluate(targetState), 'missing');
  assert.equal(await evaluate(row(20)), null, 'deleted target must not select identical text');
  await command('target:99999');
  assert.equal(await evaluate(targetState), 'missing');
  await pause(80);
  assert.equal(await evaluate('fixture.state().requests'), targetRequests, 'missing target must not drain old pages');
  await command('target-page');
  await command('target:5000');
  await waitFor(`${row(5000)} !== null && document.activeElement === ${row(5000)}`, 'source window supplied directly by host');
  assert.equal(await evaluate('fixture.state().loaded'), 120, 'direct target needs only the supplied source page');
  assert.equal(await evaluate(count), 120);
  assert.equal(await evaluate('fixture.state().requests'), targetRequests, 'direct target emitted no Older request');
  await command('clear-target');
  assert.equal(await evaluate(targetState), 'none');
  console.log(JSON.stringify({case:'uuid-target', identical_texts:true, target_offset_px:targetOffset, dom_rows:120, revisit_after_eviction:true, deleted_and_missing_named:true, direct_source_page_rows:120, automatic_page_requests:0}));

  const object = await cdp('Runtime.evaluate', {expression:viewport}, session);
  const listenersBefore = await cdp('DOMDebugger.getEventListeners', {objectId:object.result.objectId}, session);
  assert(listenersBefore.listeners.some(listener=>listener.type==='wheel'), 'production scroll listener was installed');
  // Dispose in the same turn as a fresh navigation: pending RAF must be inert.
  await evaluate('fixture.command("target:5001"); fixture.command("unmount")');
  await pause(30);
  const listenersAfter = await cdp('DOMDebugger.getEventListeners', {objectId:object.result.objectId}, session);
  assert.equal(listenersAfter.listeners.filter(listener=>['scroll','wheel','touchstart','touchmove'].includes(listener.type)).length, 0, 'scroll listeners removed on component disposal');
  assert.equal(await evaluate(count), 0);
  await pause(80); // pending animation frames must not touch disposed message signals
  assert.equal(browserExceptionCount, 0, `browser/WASM exceptions: ${JSON.stringify({count:browserExceptionCount, first:browserExceptions})}`);
  console.log(JSON.stringify({case:'scope-short-first-page-cleanup', fresh_scope_rows:40, short_initial_rows:1, short_loaded_rows:4, empty_first_page_retry:true, scroll_listeners_after_unmount:0}));
  console.log(`PASS: ${version.product}; real this-ui WASM history pagination, UUID target, reading anchor, keyed DOM, upward gesture, retry, scope and cleanup`);
} finally {
  for (const request of pending.values()) clearTimeout(request.timer);
  chrome.kill('SIGTERM');
  await new Promise(resolve => { if(chrome.exitCode!==null)resolve();else chrome.once('exit',resolve); });
  await new Promise(resolve => server.close(resolve));
  // Chrome's helpers can still write into the profile after the main process exits:
  // retry the removal, and never fail a passed run on temporary-directory cleanup.
  await rm(profile, {recursive:true, force:true, maxRetries:10, retryDelay:200}).catch(error => console.warn(`cleanup: ${error.message}`));
  await rm(scratch, {recursive:true, force:true, maxRetries:10, retryDelay:200}).catch(error => console.warn(`cleanup: ${error.message}`));
}
