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
let p=e.analyzer_input(44);new Uint8Array(e.memory.buffer,p,44).fill(0);let q=e.analyzer_run(44);assert(JSON.parse(new TextDecoder().decode(new Uint8Array(e.memory.buffer,q,e.analyzer_output_len()))).error);assert.equal(e.analyzer_input(48000001),0);
const invalid = e.analyzer_run_auditory(44);
assert(JSON.parse(new TextDecoder().decode(new Uint8Array(e.memory.buffer, invalid, e.analyzer_output_len()))).error);
fs.writeFileSync(path.join(outdir,'receipt.json'),JSON.stringify({scope:'independent synthetic signal checks and native/WASM exact output, no intelligibility, user data or acoustic/device calibration',wasmSha256:sha(wasmBytes),cases:results,malformedRefused:true},null,2));console.log(JSON.stringify(results,null,2));
