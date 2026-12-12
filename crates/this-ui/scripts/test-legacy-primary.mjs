#!/usr/bin/env node
// No build or dependency installation: feed the HTML produced by example legacy_primary.
// Real ViewBody SSR + public Btn classes, production stylesheet; isolated Chrome profile.
// Prints measurements only. Redirect stdout outside Git if a retained proof is needed.
import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {createHash} from 'node:crypto';
import {existsSync, readFileSync} from 'node:fs';
import {mkdtemp, rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {pathToFileURL} from 'node:url';

assert(process.argv.length === 3, 'Usage: node test-legacy-primary.mjs /tmp/primary.html');
const file = resolve(process.argv[2]);
const html = readFileSync(file, 'utf8');
assert(html.includes('<title>Legacy primary semantic contract</title>'), 'Use example legacy_primary');
assert(html.includes('vw-view vw-accent-info'), 'Real module markup missing');
const binary = process.env.CHROME_BIN || [
  '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', '/usr/bin/google-chrome',
  '/usr/bin/chromium', '/usr/bin/chromium-browser',
].find(existsSync);
assert(binary, 'Set CHROME_BIN to an installed Chrome/Chromium binary');
const profile = await mkdtemp(join(tmpdir(), 'this-primary-chrome-'));
const chrome = spawn(binary, ['--headless=new', '--remote-debugging-pipe',
  `--user-data-dir=${profile}`, '--no-first-run', '--no-default-browser-check',
  '--disable-background-networking', '--disable-component-update', '--disable-sync',
  '--disable-extensions', '--no-proxy-server', '--mute-audio',
  '--use-mock-keychain', '--password-store=basic', '--host-resolver-rules=MAP * ~NOTFOUND', 'about:blank'],
{stdio: ['ignore', 'ignore', 'pipe', 'pipe', 'pipe']});
let buffer = Buffer.alloc(0), serial = 0, stderr = '', session, failure;
const pending = new Map();
function failPending(error) {
  failure = error;
  for (const request of pending.values()) { clearTimeout(request.timer); request.reject(error); }
  pending.clear();
}
chrome.on('error', failPending);
chrome.on('exit', code => failPending(new Error(`Chrome exited ${code}: ${stderr}`)));
chrome.stderr.on('data', chunk => { stderr = (stderr + chunk).slice(-2000); });
chrome.stdio[4].on('data', chunk => {
  buffer = Buffer.concat([buffer, chunk]);
  let end;
  while ((end = buffer.indexOf(0)) >= 0) {
    const raw = buffer.subarray(0, end).toString(); buffer = buffer.subarray(end + 1);
    if (!raw) continue;
    const message = JSON.parse(raw), request = pending.get(message.id);
    if (request) {
      clearTimeout(request.timer); pending.delete(message.id);
      message.error ? request.reject(new Error(JSON.stringify(message.error))) : request.resolve(message.result);
    }
  }
});
function cdp(method, params = {}, sessionId) {
  if (failure) return Promise.reject(failure);
  const id = ++serial;
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => { pending.delete(id); reject(new Error(`${method} timeout: ${stderr}`)); }, 15000);
    pending.set(id, {resolve, reject, timer});
    chrome.stdio[3].write(JSON.stringify({id, method, params, ...(sessionId ? {sessionId} : {})}) + '\0');
  });
}
async function evaluate(expression) {
  const result = await cdp('Runtime.evaluate', {expression, returnByValue: true, awaitPromise: true}, session);
  assert(!result.exceptionDetails, JSON.stringify(result.exceptionDetails));
  return result.result.value;
}
const pause = ms => new Promise(resolve => setTimeout(resolve, ms));
try {
  const version = await cdp('Browser.getVersion');
  const {targetId} = await cdp('Target.createTarget', {url: 'about:blank'});
  ({sessionId: session} = await cdp('Target.attachToTarget', {targetId, flatten: true}));
  await cdp('Network.enable', {}, session);
  await cdp('Network.setBlockedURLs', {urls: ['http://*', 'https://*']}, session);
  await cdp('Page.navigate', {url: pathToFileURL(file).href}, session);
  let count;
  for (let i = 0; i < 100; i++) {
    count = await evaluate('document.querySelectorAll("[data-theme]").length');
    if (count === 10) break;
    await pause(20);
  }
  assert.equal(count, 10, 'fixture did not load ten theme cases');
  // Set keyboard modality before focus(), so focus-visible is tested, not forced by CSS.
  await cdp('Input.dispatchKeyEvent', {type: 'keyDown', key: 'Tab', code: 'Tab', windowsVirtualKeyCode: 9}, session);
  await cdp('Input.dispatchKeyEvent', {type: 'keyUp', key: 'Tab', code: 'Tab', windowsVirtualKeyCode: 9}, session);
  const measurements = await evaluate(`(() => {
    const rgb = hex => hex.slice(1).match(/../g).map(x => parseInt(x, 16));
    const css = hex => 'rgb(' + rgb(hex).join(', ') + ')';
    const luminanceRgb = values => values.map(x => {
      const v=x/255; return v<=.04045 ? v/12.92 : ((v+.055)/1.055)**2.4;
    }).reduce((sum, v, i) => sum + v*[.2126,.7152,.0722][i], 0);
    const luminance = hex => luminanceRgb(rgb(hex));
    const computedRgb = value => {
      const m = /^rgba?\\(([^)]+)\\)$/.exec(value);
      if (!m) throw new Error('Unsupported computed color: '+value);
      const channels=m[1].split(',').map(Number);
      if(channels.length===4 && channels[3]!==1)throw new Error('Expected opaque fixture color: '+value);
      return channels.slice(0,3);
    };
    return [...document.querySelectorAll('[data-theme]')].map(surface => {
      const button = surface.querySelector('[data-control="primary"]');
      button.focus();
      const s = getComputedStyle(button), disabled = surface.querySelector('[data-control="disabled"]');
      const module = surface.querySelector('.vw-view');
      const moduleButtons = [...module.querySelectorAll('button')];
      const a=luminance(surface.dataset.fill), b=luminance(surface.dataset.ink);
      return {theme:surface.dataset.theme, fill:s.backgroundColor, border:s.borderTopColor, ink:s.color,
        expectedFill:css(surface.dataset.fill), expectedInk:css(surface.dataset.ink),
        expectedFocus:css(surface.dataset.focus), contrast:(Math.max(a,b)+.05)/(Math.min(a,b)+.05),
        focusVisible:button.matches(':focus-visible'), outline:s.outlineColor, outlineWidth:s.outlineWidth,
        width:button.getBoundingClientRect().width, height:button.getBoundingClientRect().height,
        disabled:disabled.disabled, disabledOpacity:getComputedStyle(disabled).opacity,
        disabledCursor:getComputedStyle(disabled).cursor,
        disabledFill:getComputedStyle(disabled).backgroundColor, disabledInk:getComputedStyle(disabled).color,
        secondaryFill:getComputedStyle(surface.querySelector('[data-control="secondary"]')).backgroundColor,
        card:getComputedStyle(surface).getPropertyValue('--vw-card').trim() || '#ffffff',
        dangerFill:getComputedStyle(surface.querySelector('[data-control="danger"]')).backgroundColor,
        dangerInk:getComputedStyle(surface.querySelector('[data-control="danger"]')).color,
        moduleAccent:getComputedStyle(module).getPropertyValue('--vw-accent').trim(),
        moduleButtons:moduleButtons.map(b => {
          const s=getComputedStyle(b), a=luminanceRgb(computedRgb(s.backgroundColor)),
            ink=luminanceRgb(computedRgb(s.color));
          return {classes:b.className, disabled:b.disabled, fill:s.backgroundColor, ink:s.color,
            contrast:(Math.max(a,ink)+.05)/(Math.min(a,ink)+.05)};
        }),
        moduleVisible:!module.querySelector('.vw-view-body').hidden};
    });
  })()`);
  for (const m of measurements) {
    const label = `${m.theme}: `;
    assert.equal(m.fill, m.expectedFill, label+'fill');
    assert.equal(m.border, m.expectedFill, label+'border');
    assert.equal(m.ink, m.expectedInk, label+'ink');
    assert(m.contrast >= 4.5, label+'enabled text contrast below 4.5:1');
    assert(m.focusVisible, label+'keyboard focus not visible');
    assert.equal(m.outline, m.expectedFocus, label+'focus accent changed');
    assert.equal(m.outlineWidth, '2px', label+'focus width');
    assert(m.width >= 44 && m.height >= 44, label+'target smaller than 44px');
    assert(m.disabled && m.disabledOpacity === '0.5' && m.disabledCursor === 'not-allowed', label+'disabled state');
    assert.equal(m.disabledFill, m.fill, label+'disabled fill');
    assert.equal(m.disabledInk, m.ink, label+'disabled ink');
    const card = 'rgb('+m.card.slice(1).match(/../g).map(x => parseInt(x,16)).join(', ')+')';
    assert.equal(m.secondaryFill, card, label+'secondary recolored');
    assert.equal(m.dangerFill, 'rgb(185, 28, 28)', label+'danger recolored');
    assert.equal(m.dangerInk, 'rgb(255, 255, 255)', label+'danger ink');
    assert.equal(m.moduleAccent, '#0e7490', label+'explicit module accent lost');
    assert(m.moduleVisible, label+'module not drawn');
    assert.deepEqual(m.moduleButtons.map(({classes,disabled})=>({classes,disabled})),
      [{classes:'vw-btn',disabled:false},{classes:'vw-btn',disabled:true}], label+'module buttons reclassified');
    for(const button of m.moduleButtons.filter(b=>!b.disabled))
      assert(button.contrast>=4.5,label+'real module button computed text contrast below 4.5:1');
    const point = await evaluate(`(() => {
      const b=document.querySelector('[data-theme="${m.theme}"] [data-control="primary"]');
      b.scrollIntoView({block:'center'}); const r=b.getBoundingClientRect(); return {x:r.x+r.width/2,y:r.y+r.height/2};
    })()`);
    await cdp('Input.dispatchMouseEvent', {type:'mouseMoved', ...point}, session);
    await pause(180);
    m.hoverFill = await evaluate(`getComputedStyle(document.querySelector('[data-theme="${m.theme}"] [data-control="primary"]')).backgroundColor`);
    assert.equal(m.hoverFill, m.fill, label+'legacy hover color changed');
  }
  console.log(JSON.stringify({status:'PASS', browser:version.product,
    fixture_sha256:createHash('sha256').update(html).digest('hex'), measurements}, null, 2));
} finally {
  if (chrome.exitCode === null && !failure) await cdp('Browser.close').catch(() => {});
  if (chrome.exitCode === null) chrome.kill();
  await rm(profile, {recursive:true, force:true, maxRetries:5, retryDelay:100});
}
