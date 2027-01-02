// ChromeDriver is preinstalled on the Ubuntu Actions runner (same host as
// the existing browser tests). No npm package or external service required.
import fs from 'node:fs';import path from 'node:path';import http from 'node:http';import {spawn} from 'node:child_process';import assert from 'node:assert/strict';
const web=path.dirname(new URL(import.meta.url).pathname),assets=path.resolve(process.argv[2]),out=path.resolve(process.argv[3]);
const mime={'.html':'text/html;charset=utf-8','.js':'text/javascript;charset=utf-8','.mjs':'text/javascript;charset=utf-8','.wasm':'application/wasm','.json':'application/json'};
const server=http.createServer((req,res)=>{const u=new URL(req.url,'http://127.0.0.1');const base=u.pathname.startsWith('/assets/')?assets:web;const name=u.pathname.startsWith('/assets/')?u.pathname.slice(8):u.pathname==='/'?'browser-qualification.html':u.pathname.slice(1);const file=path.resolve(base,name);if(!file.startsWith(base+'/')||!fs.existsSync(file)||!fs.statSync(file).isFile()){res.writeHead(404);res.end();return}res.writeHead(200,{'Content-Type':mime[path.extname(file)]||'application/octet-stream','Cache-Control':'no-store'});fs.createReadStream(file).pipe(res)});
await new Promise(ok=>server.listen(0,'127.0.0.1',ok));const addr='http://127.0.0.1:'+server.address().port+'/';
const driver=process.env.CHROMEDRIVER||'chromedriver',chrome=spawn(driver,['--port=9515'],{stdio:'inherit'});
const api='http://127.0.0.1:9515';
async function req(method,url,body){const r=await fetch(api+url,{method,headers:{'Content-Type':'application/json'},...(body===undefined?{}:{body:JSON.stringify(body)})});const value=await r.json();if(!r.ok||value.value?.error)throw Error(JSON.stringify(value));return value.value}
let session;
try{
 let ready=false;for(let i=0;i<60;i++){try{await req('GET','/status');ready=true;break}catch{await new Promise(r=>setTimeout(r,500))}}assert(ready,'ChromeDriver not ready');
 const s=await req('POST','/session',{capabilities:{alwaysMatch:{browserName:'chrome','goog:chromeOptions':{args:['--headless=new','--no-sandbox','--disable-dev-shm-usage']}}}});session=s.sessionId;
 const base='/session/'+session;await req('POST',base+'/timeouts',{script:180000,pageLoad:60000});
 await req('POST',base+'/url',{url:addr});
 const result=await req('POST',base+'/execute/async',{script:`const done=arguments[arguments.length-1];let attempts=0;const t=setInterval(()=>{if(window.runArchiveQualification){clearInterval(t);window.runArchiveQualification().then(x=>done({ok:true,result:x}),e=>done({ok:false,error:String(e.stack||e)}))}else if(++attempts>200){clearInterval(t);done({ok:false,error:"page bootstrap timeout"})}},50)`,args:[]});
 fs.writeFileSync(out,JSON.stringify(result,null,2));console.log(JSON.stringify(result,null,2));assert(result.ok,result.error);
}finally{if(session)await req('DELETE','/session/'+session).catch(()=>{});chrome.kill();await new Promise(r=>server.close(r))}
