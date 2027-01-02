/*
 * Owner-local archive beta adapter. Explicit click to activate. No automatic
 * conversion of the V417 localStorage journal, no deletion, no silent fallback.
 * Root page supplies its existing exact embedded assets and current journal.
 */
(() => {
  class ArchiveClient {
    constructor({workerUrl, brainBytes, obrainBytes, obrainGlue, readLegacy, onState}) {
      this.config={workerUrl,brainBytes,obrainBytes,obrainGlue,readLegacy,onState};
      this.worker=null;this.active=false;this.pending=new Map();this.seq=0;this.head=null;
    }
    call(op,args={}) {
      if(!this.worker)return Promise.reject(Error("Archive non ouverte"));
      const id=++this.seq;return new Promise((resolve,reject)=>{
        this.pending.set(id,{resolve,reject});this.worker.postMessage({id,op,args});
      });
    }
    async start(event) {
      if(!event?.isTrusted)throw Error("Activation explicite requise");
      if(this.active||this.worker)throw Error("Archive déjà active ou en ouverture");
      let scope;
      try{
        const key="iris-archive-owner-local-scope-v1";scope=localStorage.getItem(key);
        if(!scope){scope=crypto.randomUUID();localStorage.setItem(key,scope)}
      }catch{throw Error("Identité locale durable indisponible")}
      const legacy=this.config.readLegacy();
      if(!Array.isArray(legacy)||!legacy.length)throw Error("Commence par une conversation avec le moteur existant");
      this.worker=new Worker(this.config.workerUrl,{type:"module",name:"iris-archive-beta"});
      this.worker.onmessage=({data})=>{
        const pending=this.pending.get(data.id);if(!pending)return;
        this.pending.delete(data.id);data.ok?pending.resolve(data.result):pending.reject(Error(data.error));
      };
      this.worker.onerror=()=>{
        for(const p of this.pending.values())p.reject(Error("Archive worker interrompu : réouverture nécessaire"));
        this.pending.clear();this.active=false;this.worker?.terminate();this.worker=null;
        this.config.onState?.("closed",null);
      };
      this.config.onState?.("opening",null);
      try{
        const result=await this.call("init",{brainBytes:this.config.brainBytes,obrainBytes:this.config.obrainBytes,obrainGlue:this.config.obrainGlue,scope,epoch:1,legacy});
        this.head=result.head;this.active=true;this.config.onState?.("ready",result);return result;
      }catch(error){this.worker.terminate();this.worker=null;this.config.onState?.("failed",String(error.message));throw error}
    }
    async turn(text){
      if(!this.active)throw Error("Archive non active");
      // The response must have a durable native commit receipt. No partial
      // reply, or fallback legacy turn, may be displayed as success.
      const result=await this.call("turn",{text});
      if(!["committed","reconciled_committed"].includes(result.status)||typeof result.receipt?.text!=="string")throw Error("Reçu archive absent");
      this.head=result.head;this.config.onState?.("turn",result);return result;
    }
    async close(event) {
      if(!event?.isTrusted)throw Error("Arrêt explicite requis");
      if(this.worker){try{await this.call("close")}finally{this.worker.terminate();this.worker=null}}
      this.active=false;this.config.onState?.("closed",this.head);
      // The legacy journal is untouched and does not contain archive-only turns.
      return {legacy_preserved:true,archive_preserved:true,head:this.head};
    }
  }
  window.IrisArchiveClient=ArchiveClient;
})();
