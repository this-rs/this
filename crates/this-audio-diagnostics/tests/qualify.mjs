// Benign synthetic PCM only. No human recordings or external model.
import fs from 'node:fs';
import path from 'node:path';
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {spawnSync} from 'node:child_process';
const [native,wasm,outdir]=process.argv.slice(2);assert(native&&wasm&&outdir);fs.mkdirSync(outdir,{recursive:true});
const sha=b=>createHash('sha256').update(b).digest('hex');
function wav(rate,channels,freq,amp){const n=rate,b=Buffer.alloc(44+n*channels*2);b.write('RIFF',0);b.writeUInt32LE(b.length-8,4);b.write('WAVEfmt ',8);b.writeUInt32LE(16,16);b.writeUInt16LE(1,20);b.writeUInt16LE(channels,22);b.writeUInt32LE(rate,24);b.writeUInt32LE(rate*channels*2,28);b.writeUInt16LE(channels*2,32);b.writeUInt16LE(16,34);b.write('data',36);b.writeUInt32LE(n*channels*2,40);for(let i=0;i<n;i++)for(let c=0;c<channels;c++)b.writeInt16LE(Math.round(32767*amp*Math.sin(2*Math.PI*freq*i/rate)),44+2*(i*channels+c));return b;}
const cases=[['tone220',44100,1,220,.1],['tone1000',48000,1,1000,.1],['tone1000-stereo',48000,2,1000,.1],['tone8000',96000,1,8000,.1],['silence',8000,1,0,0],['dc',8000,1,0,0],['nyquist',8000,1,0,0]];
const wasmBytes=fs.readFileSync(wasm),e=(await WebAssembly.instantiate(wasmBytes)).instance.exports,results=[];for(let [name,r,c,f,g]of cases){let b=wav(r,c,f,g),file=path.join(outdir,name+'.wav');if(name==='dc'||name==='nyquist'){for(let i=0;i<r;i++)b.writeInt16LE(name==='dc'||i%2===0?8192:-8192,44+2*i);}fs.writeFileSync(file,b);let process=spawnSync(native,["--auditory",file],{encoding:'utf8'});assert.equal(process.status,0,process.stderr);let rawNative=fs.readFileSync(file+'.analysis.json');let p=e.analyzer_input(b.length);assert(p);new Uint8Array(e.memory.buffer,p,b.length).set(b);let q=e.analyzer_run(b.length);let rawWasm=Buffer.from(new Uint8Array(e.memory.buffer,q,e.analyzer_output_len()));assert(rawNative.equals(rawWasm),`${name} exact output mismatch`);let a=JSON.parse(rawWasm);assert.equal(a.wavSha256,sha(b));assert.equal(a.pcmSha256,sha(b.subarray(44)));if(name==='tone220'){const f0=a.frames.map(x=>x[3]).filter(x=>x!==null).sort((a,b)=>a-b);assert(f0.length>35&&Math.abs(f0[Math.floor(f0.length/2)]-220)<1);}if(name==='tone1000')assert(Math.abs(a.integratedLufs+23)<.2);if(name==='tone1000-stereo')assert(Math.abs(a.integratedLufs+20)<.2);if(name==='tone8000'){const s=a.spectrograms[2],i=s.meanDb.indexOf(Math.max(...s.meanDb));assert(Math.abs(i*s.maxHz/s.bins-8000)<150);}if(name==='silence')assert.equal(a.integratedLufs,null);for(const s of a.spectrograms){assert.equal(s.bandSemantics,'peak_amplitude_not_psd_or_band_power');assert.equal(s.bandBinCounts.length,s.bins);assert.equal(s.bandBinCounts.reduce((p,n)=>p+n,0),Math.floor(s.maxHz*s.fftSize/a.rate)+1);for(let i=0;i<s.bins;i++){if(s.bandBinCounts[i]===0)assert(s.frames.every(f=>f[i]===-100));}}if(name==='dc'||name==='nyquist'){const s=a.spectrograms[0];assert.equal(s.fftBinHz,125);assert.equal(s.bandBinCounts.filter(n=>n>0).length,33);assert.deepEqual(s.bandBinCounts.slice(1,5),[0,0,0,0]);assert.equal(s.bandBinCounts[159],1);const j=name==='dc'?0:159;assert(Math.abs(s.frames[25][j]-20*Math.log10(.25))<1e-4);}results.push({name,wavSha256:a.wavSha256,pcmSha256:a.pcmSha256,reportSha256:sha(rawWasm),nativeWasmExact:true,lufs:a.integratedLufs});}


// Historical values are copied from the exact #702 native/WASM qualification
// 53035690804, job 164222642638, head 7d15f0d6bf092eddb18a6a96d9f2c792a3266b74.
// CI uses the same Rust 1.101.0, Node 24.24.0 and input construction. A changed
// input or old report is a failure, not silently a new reference.
const legacyExpected = [
    {
        "name": "tone220",
        "wavSha256": "39e23bf6bcddb3f9d0fb69523ae455ff10b59c2d4afa3a0fd6c67c524c102fd2",
        "pcmSha256": "8d5df61722c1f9ad185eca8830edd647420775cc0d92668caeeaf05348f435ba",
        "reportSha256": "aefb1b914527dd071f6cb9a3283eca448e70c6fcb8c576d0d9921e8d5f6b2bbb"
    },
    {
        "name": "tone1000",
        "wavSha256": "c317e0c44bc8367bd8143d5e28dab49c675d59de3c61fa10b445adc751bd60f6",
        "pcmSha256": "68936b577f0cfbd1dcebf3f7ef5fb0c8e36e0b1404910317838f11b0e0890596",
        "reportSha256": "a213e185ec58e9c8e94709410186ac81a241bc191a43d4423f6799314bc4fcac"
    },
    {
        "name": "tone1000-stereo",
        "wavSha256": "47958ac4b7cd985b12d64e37c1b68d09adb1a64ef4dd4954f48abd2ffe35962e",
        "pcmSha256": "bc470904172217d347cd444a4a2fa780234822e93b3d796f1b940967f82262e4",
        "reportSha256": "e26682883e4d1340a3740c77c72faee97968a1c8b55fb11f20d676af273c48f5"
    },
    {
        "name": "tone8000",
        "wavSha256": "db305501001fefc0dec20e6b4cd81fafbb41afe89340d0d24a602d046df1b918",
        "pcmSha256": "d327d6597f1de0769b2f8d206ef3a2fff5025083137571b003adfbf1c44ffc95",
        "reportSha256": "bbe43ddb716568a0a7c764121200c3e65434dbf11503eb0af40878a48866c7bf"
    },
    {
        "name": "silence",
        "wavSha256": "56d4af65701c26df20bd4021eda95b6e830348ce3a746086079fe89285548dc9",
        "pcmSha256": "f85f2c34eb2843d2aa5951ee6e8e76985655b2e3ae2cbdd76bdfd654ecf19997",
        "reportSha256": "bbd3e70572167e8e0185172c345f24026d60c8fae5c4ddc5c0ead81f9e4dfe0f"
    },
    {
        "name": "dc",
        "wavSha256": "d0c2232c095b6e7ebcd157a4c42991f4d0d0f1ef0ad165504f8fa32d7494f642",
        "pcmSha256": "fa12074c0d08c151baf2187af8db7b641fef4dfafae72c268f3c0c3dd2795353",
        "reportSha256": "502f16c7fc4f8350e91c6a48d5a177dda27dd9184f299f076cd3fa3a2b0019e0"
    },
    {
        "name": "nyquist",
        "wavSha256": "2ab9a30ecad872a19301ff5574e590bd28df89fd3a0b6a1a4316d03fb4dd415c",
        "pcmSha256": "d0cdb22f0380ebdd527a9ce1735f4acc863643fb6670c569a9244b1d18572be0",
        "reportSha256": "036bfb039bec82d48e7b99e80996792b10cecdb07a5e38c74e99c9a8230dfbe7"
    }
];
assert.deepEqual(results.map(({name,wavSha256,pcmSha256,reportSha256})=>({name,wavSha256,pcmSha256,reportSha256})),legacyExpected);

// Re-use the exact input files and compare the separate receiver ABI.
for (const result of results) {
    const file = path.join(outdir, result.name + '.wav');
    const bytes = fs.readFileSync(file);
    const ptr = e.analyzer_input(bytes.length);
    assert(ptr);
    new Uint8Array(e.memory.buffer, ptr, bytes.length).set(bytes);
    const out = e.analyzer_run_auditory(bytes.length);
    const actual = Buffer.from(new Uint8Array(e.memory.buffer, out, e.analyzer_output_len()));
    assert(actual.equals(fs.readFileSync(file + '.auditory.json')), result.name);
    const ear = JSON.parse(actual);
    assert.equal(ear.schema, 'this.auditory/1');
    assert.equal(ear.pcmSha256, result.pcmSha256);
    assert.equal(ear.wavSha256, result.wavSha256);
    assert.equal(ear.upperHz.at(-1), ear.rate / 2);
    assert.equal(ear.upperHz.length, ear.bandPowerDbfs.length);
    const power = ear.bandPowerDbfs.reduce((sum, db) => sum + 10 ** (db / 10), 0);
    if (result.name === 'silence') {
        assert.equal(ear.maskedFraction, null);
        assert.equal(ear.maxStepSample, null);
        assert(power < 1e-16);
    } else {
        const endpoint = result.name === 'dc' || result.name === 'nyquist';
        assert(Math.abs(power - (endpoint ? 0.25 ** 2 : 0.1 ** 2 / 2)) < 0.00001);
        assert(ear.maskedFraction !== null && ear.maskedFraction >= 0 && ear.maskedFraction <= 1);
    }
    if (result.name === 'nyquist') {
        assert.equal(ear.maxStep, 0.5);
        assert.equal(ear.maxStepSample, 1);
    }
    result.auditorySha256 = sha(actual);
}

// A distinct short transient exercises the receiver's band edges and mask
// memory. The reference below uses a direct DFT, not the implementation's FFT,
// and an independently defined Hann window. All data are synthetic.
function directReceiver(samples, rate, history) {
    const width = Math.floor(rate / 50);
    const hop = Math.floor(rate / 200);
    const n = 2 ** Math.ceil(Math.log2(width));
    const upper = [];
    for (let i = 1; i <= 24; i++) {
        const hz = Math.round((10 ** (2 * i / 21.4) - 1) / 0.00437);
        if (hz >= rate / 2) break;
        upper.push(hz);
    }
    upper.push(rate / 2);
    const sums = new Float64Array(upper.length);
    const memory = new Float64Array(upper.length);
    const decay = history ? Math.exp(-hop / (0.04 * rate)) : 0;
    const window = Array.from({length:width}, (_, j) => Math.sin(Math.PI * j / (width - 1)) ** 2);
    const norm = window.reduce((a, b) => a + b * b, 0);
    let below = 0, frames = 0;
    for (let at = 0; at + width <= samples.length; at += hop) {
        const power = new Float64Array(upper.length);
        for (let k = 0; k <= n / 2; k++) {
            let re = 0, im = 0;
            for (let j = 0; j < width; j++) {
                const v = samples[at + j] * window[j];
                const phase = 2 * Math.PI * k * j / n;
                re += v * Math.cos(phase);
                im -= v * Math.sin(phase);
            }
            const hz = k * rate / n;
            const band = upper.findIndex((f, i) => hz < f || (i === upper.length - 1 && hz === f));
            assert(band >= 0);
            power[band] += (k === 0 || k === n / 2 ? 1 : 2) * (re * re + im * im) / (n * norm);
        }
        for (let i = 0; i < power.length; i++) {
            const p = power[i];
            const threshold = Math.max(0.1 * (power[i - 1] ?? 0), 0.025 * (power[i + 1] ?? 0), 0.1 * memory[i]);
            if (p < threshold) below += p;
            memory[i] = Math.max(memory[i], p) * decay;
            sums[i] += p;
        }
        frames++;
    }
    return {upper, width, hop, frames, power:Array.from(sums,p=>p/frames), mask:below/sums.reduce((a,b)=>a+b,0)};
}

const transientRate = 8000, transientLength = 1600;
const transientBytes = wav(transientRate, 1, 0, 0).subarray(0, 44 + 2 * transientLength);
transientBytes.writeUInt32LE(transientBytes.length - 8, 4);
transientBytes.writeUInt32LE(2 * transientLength, 40);
const transientSamples = Array.from({length:transientLength}, (_, i) => {
    const amplitude = i < 320 ? 8192 : i < 1200 ? 1024 : 2048;
    const frequency = i < 1200 ? 250 : 1250;
    const value = Math.round(amplitude * Math.sin(2 * Math.PI * frequency * i / transientRate));
    transientBytes.writeInt16LE(value, 44 + 2 * i);
    return value / 32768;
});
const transientFile = path.join(outdir, 'mask-transient.wav');
fs.writeFileSync(transientFile, transientBytes);
const transientProcess = spawnSync(native, ['--auditory', transientFile], {encoding:'utf8'});
assert.equal(transientProcess.status, 0, transientProcess.stderr);
const transientPtr = e.analyzer_input(transientBytes.length);
assert(transientPtr);
new Uint8Array(e.memory.buffer, transientPtr, transientBytes.length).set(transientBytes);
const transientOut = e.analyzer_run_auditory(transientBytes.length);
const transientRaw = Buffer.from(new Uint8Array(e.memory.buffer, transientOut, e.analyzer_output_len()));
assert(transientRaw.equals(fs.readFileSync(transientFile + '.auditory.json')), 'transient native/WASM exact');
const transientEar = JSON.parse(transientRaw);
const reference = directReceiver(transientSamples, transientRate, true);
const noHistory = directReceiver(transientSamples, transientRate, false);
assert.equal(transientEar.schema, 'this.auditory/1');
assert.equal(transientEar.wavSha256, sha(transientBytes));
assert.equal(transientEar.pcmSha256, sha(transientBytes.subarray(44)));
assert.deepEqual(transientEar.upperHz, reference.upper);
assert.equal(transientEar.windowSamples, reference.width);
assert.equal(transientEar.hopSamples, reference.hop);
assert.equal(transientEar.usableFrames, reference.frames);
assert.equal(transientEar.bandPowerDbfs.length, reference.power.length);
for (let i = 0; i < reference.power.length; i++) {
    // JSON band dB is rounded to five decimal places.
    const expected = Math.max(1e-20, reference.power[i]);
    const measured = 10 ** (transientEar.bandPowerDbfs[i] / 10);
    assert(Math.abs(measured - expected) <= Math.max(1e-12, 3e-6 * expected), 'transient DFT band '+i);
}
assert(Math.abs(transientEar.maskedFraction - reference.mask) < 1e-5);
assert(reference.mask - noHistory.mask > 0.02);
const steps = transientSamples.slice(1).map((v,i)=>Math.abs(v-transientSamples[i]));
const maxStep = Math.max(...steps);
assert(Math.abs(transientEar.maxStep - maxStep) <= 1e-9);
assert.equal(transientEar.maxStepSample, steps.indexOf(maxStep)+1);
const transientReceipt = {
    wavSha256:transientEar.wavSha256, pcmSha256:transientEar.pcmSha256,
    auditorySha256:sha(transientRaw), nativeWasmExact:true,
    directDftBands:reference.power.length, frames:reference.frames,
    maskedFraction:transientEar.maskedFraction, independentMask:reference.mask,
    independentNoHistoryMask:noHistory.mask
};

let p=e.analyzer_input(44);new Uint8Array(e.memory.buffer,p,44).fill(0);let q=e.analyzer_run(44);assert(JSON.parse(new TextDecoder().decode(new Uint8Array(e.memory.buffer,q,e.analyzer_output_len()))).error);assert.equal(e.analyzer_input(48000001),0);
const invalid = e.analyzer_run_auditory(44);
assert(JSON.parse(new TextDecoder().decode(new Uint8Array(e.memory.buffer, invalid, e.analyzer_output_len()))).error);
// Both channels must survive delivery. Their average can conceal a fault.
const monoPath=path.join(outdir,'tone1000.wav');
// Phonation is a separate export. Keep the historical report unchanged.
function phonation(bytes, size = bytes.length) {
    const ptr = e.analyzer_input(bytes.length);
    new Uint8Array(e.memory.buffer, ptr, bytes.length).set(bytes);
    const addr = e.analyzer_run_phonation(size);
    return Buffer.from(new Uint8Array(e.memory.buffer, addr, e.analyzer_output_len()));
}
const phonationReceipt = [];
for (const [name,rate] of cases) {
    const file = path.join(outdir,name+'.wav');
    const bytes = fs.readFileSync(file);
    const run = spawnSync(native,['--phonation',file]);
    assert.equal(run.status,0);
    const report = phonation(bytes);
    assert.equal(report.toString(),run.stdout.toString().trimEnd());
    const track = JSON.parse(report);
    assert.equal(track.wavSha256,sha(bytes));
    assert.equal(track.pcmSha256,sha(bytes.subarray(44)));
    assert.equal(track.frames.length,97);
    assert.equal(track.frames.at(-1).end,rate);
    assert.equal(track.summary[name==='silence'||name==='dc'?'quiet':'tonal'],97);
    assert(JSON.parse(phonation(bytes,bytes.length-1)).error);
    phonationReceipt.push({name,reportSha256:sha(report)});
}
const stereoPath=path.join(outdir,'tone1000-stereo.wav');
const mono=fs.readFileSync(monoPath),stereo=fs.readFileSync(stereoPath);
const pair=Buffer.concat([mono,stereo]);
function playback(split=mono.length,n=pair.length){
    const ptr=e.analyzer_input(pair.length);
    new Uint8Array(e.memory.buffer,ptr,pair.length).set(pair);
    const addr=e.analyzer_run_playback(n,split);
    return Buffer.from(new Uint8Array(e.memory.buffer,addr,e.analyzer_output_len()));
}
for(const split of [0,1,mono.length-1,pair.length,0xffffffff]){
    assert(JSON.parse(playback(split)).error);
}
assert(JSON.parse(playback(mono.length,pair.length-1)).error);
const delivered=JSON.parse(playback());
assert(delivered.exact && delivered.channels.length===2);
const right=mono.length+44+4*1234+2;
pair.writeInt16LE(-pair.readInt16LE(right),right);
const corrupt=path.join(outdir,'one-channel-error.wav');
fs.writeFileSync(corrupt,pair.subarray(mono.length));
const run=spawnSync(native,['--playback',monoPath,corrupt]);
assert.equal(run.status,0);
const report=playback();
assert.equal(report.toString(),run.stdout.toString().trimEnd());
const observed=JSON.parse(report);
assert(!observed.exact);
assert.equal(observed.channels[0].changedSamples,0);
assert.equal(observed.channels[1].changedSamples,1);
assert.equal(observed.channels[1].maxErrorSample,1234);
assert.equal(observed.sourceWavSha256,sha(mono));
assert.equal(observed.outputWavSha256,sha(pair.subarray(mono.length)));
fs.writeFileSync(path.join(outdir,'playback.json'),report);
fs.writeFileSync(path.join(outdir,'receipt.json'),JSON.stringify({scope:'independent synthetic signal checks and native/WASM exact output, no intelligibility, user data or acoustic/device calibration',wasmSha256:sha(wasmBytes),cases:results,phonation:phonationReceipt,playback:observed,legacy702Exact:true,legacy702Run:53035690804,transient:transientReceipt,malformedRefused:true},null,2));console.log(JSON.stringify(results,null,2));
