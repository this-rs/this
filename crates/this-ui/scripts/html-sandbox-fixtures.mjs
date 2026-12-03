// Synthetic HTML only. Shared by the Chrome and actual macOS WKWebView drivers.
export const quote = value => JSON.stringify(value).replaceAll('<', '\\u003c');
export function payload(base, attack) {
  return `<!doctype html><meta charset=utf-8><p>Synthetic module</p><script>
const collector=${quote(base + '/collect')};
const send=x=>parent.postMessage(x,'*');
const violations=[];
addEventListener('securitypolicyviolation',e=>violations.push({directive:e.effectiveDirective,blocked:e.blockedURI,disposition:e.disposition}));
let sent=false;
addEventListener('message',async e=>{
 if(e.source!==parent)return;
 if(e.data.type==='this:data'&&!sent){sent=true;
  window.fake=e.data.rows.fixture[0].sentinel;
  send({type:'this:height',px:777});
  send({type:'this:intent',kind:'invoke',action:'fixture',request:'r1',values:{sentinel:fake}});
 }
 if(e.data.type==='this:result'&&e.data.id==='r1'){
  // A real export distinguishes compilation from instantiation AND execution.
  const bytes=new Uint8Array([0,97,115,109,1,0,0,0,1,5,1,96,0,1,127,3,2,1,0,7,10,1,6,97,110,115,119,101,114,0,0,10,6,1,4,0,65,42,11]);
  let wasmBlocked=false,wasmCompiled=false,wasmInstance=false,wasmInstantiate=false,parentDenied=false,compiled;
  const wasmErrors={};
  try{compiled=await WebAssembly.compile(bytes);wasmCompiled=compiled instanceof WebAssembly.Module;}catch(e){wasmBlocked=true;wasmErrors.compile=String(e);}
  if(compiled)try{wasmInstance=new WebAssembly.Instance(compiled).exports.answer()===42;}catch(e){wasmErrors.instance=String(e);}
  try{wasmInstantiate=(await WebAssembly.instantiate(bytes)).instance.exports.answer()===42;}catch(e){wasmErrors.instantiate=String(e);}
  try{parent.document.body.dataset.untrusted='wrong';}catch(_){parentDenied=true;}
  await new Promise(r=>setTimeout(r,0));
  const csp=[...document.querySelectorAll('meta[http-equiv]')].filter(x=>x.httpEquiv.toLowerCase()==='content-security-policy').map(x=>x.content);
  send({type:'fixture:done',wasmBlocked,wasmCompiled,wasmInstance,wasmInstantiate,wasmErrors,parentDenied,csp,violations});
  setTimeout(()=>{${attack}},25);
 }
});
send({type:'this:ready'});
</script>`;
}
export function topDocument(document) {
  return `<!doctype html><meta charset=utf-8><script>
window.messages=[];window.done=false;
const frame=document.createElement('iframe');frame.sandbox='allow-scripts';
const url=URL.createObjectURL(new Blob([${quote(document)}],{type:'text/html'}));
addEventListener('message',e=>{
 if(e.source!==frame.contentWindow)return;
 messages.push(e.data);
 if(e.data.type==='this:ready')frame.contentWindow.postMessage({type:'this:data',rows:{fixture:[{sentinel:'FAKE_LOCAL_SENTINEL'}]},theme:'test',locale:'en'},'*');
 if(e.data.type==='this:intent')frame.contentWindow.postMessage({type:'this:result',id:e.data.request,ok:true},'*');
 if(e.data.type==='fixture:done')window.done=true;
});
window.teardown=()=>{frame.remove();URL.revokeObjectURL(url);};
frame.src=url;document.addEventListener('DOMContentLoaded',()=>document.body.append(frame));
</script><body></body>`;
}
