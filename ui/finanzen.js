
window.addEventListener("error",e=>{const d=document.getElementById("diag");d.hidden=false;d.textContent+="\nFehler: "+(e.message||e.error)+"\n"+(e.filename||"")+":"+(e.lineno||"");});
window.addEventListener("unhandledrejection",e=>{const d=document.getElementById("diag");d.hidden=false;d.textContent+="\nFehler (Promise): "+(e.reason?.message||e.reason?.code||JSON.stringify(e.reason)||e.reason);});
setTimeout(()=>{const i=document.getElementById("intro"),l=document.getElementById("lock"),a=document.getElementById("app");const d=document.getElementById("diag");
  if(i.hidden&&l.hidden&&a.hidden){d.hidden=false;d.textContent+="\nDie Seite ist hängen geblieben: weder Intro noch Sperre noch App sichtbar. Bitte Claude diesen Text zeigen.";}
  else if(!l.hidden&&!document.getElementById("lockcard").innerHTML.trim()){d.hidden=false;d.textContent+="\nSperr-Bildschirm leer. Speicher: "+(window.claude?"vorhanden":"fehlt (kein window.claude)");}
},6000);
/* =========================================================
   State
========================================================= */
let lockShown=false;
const VIEWS=["start","lohn","ausgaben","trades"];
const S = {
  db:null, assets:null, sample:null, sampleImg:false, canWrite:true,
  settings:null, income:[], expenses:[], trades:[], briefing:null, alerts:null,
  month: new Date().toISOString().slice(0,7),
  unsub:[], loaded:{settings:false,income:false,expenses:false,trades:false}
};
const DEFAULT_CATS = [
  {id:"miete",name:"Wohnen & Nebenkosten",pct:2,kind:"need",color:"#E9BB6F"},
  {id:"lebensmittel",name:"Lebensmittel & Essen",pct:16,kind:"need",color:"#5ED3C2"},
  {id:"transport",name:"Transport & Auto",pct:4,kind:"need",color:"#7FA6FF"},
  {id:"versicherung",name:"Versicherungen",pct:2,kind:"need",color:"#B48CF2"},
  {id:"handy",name:"Handy & Internet",pct:1,kind:"need",color:"#F29B6B"},
  {id:"schulden",name:"Schulden & Rückzahlungen",pct:2,kind:"need",color:"#F26B6B"},
  {id:"abos",name:"KI, Discord & Streaming (inkl. Fiverr)",pct:18,kind:"want",color:"#F26B9B"},
  {id:"shopping",name:"Shopping, Freizeit & Sport",pct:25,kind:"want",color:"#D6E26B"},
  {id:"sonstiges",name:"Sonstiges",pct:6,kind:"want",color:"#9AA4C2"},
  {id:"invest",name:"Investieren (ETF-Sparplan)",pct:6,kind:"save",color:"#2FB08B"}
];
const KIND = {need:"Fixkosten & Bedarf",want:"Wünsche & Freizeit",save:"Investieren"};
const fmt = n => new Intl.NumberFormat("de-DE",{style:"currency",currency:"EUR",maximumFractionDigits:0}).format(n||0);
const fmt2 = n => new Intl.NumberFormat("de-DE",{style:"currency",currency:"EUR"}).format(n||0);
const esc = s => String(s??"").replace(/[&<>"']/g,c=>({"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;","'":"&#39;"}[c]));
const monthLabel = m => { const [y,mo]=m.split("-"); return new Date(+y,+mo-1,1).toLocaleDateString("de-DE",{month:"long",year:"numeric"}); };
const uid = () => Math.random().toString(36).slice(2,10)+Date.now().toString(36);
const ls = {get(k){try{return localStorage.getItem(k)}catch{return null}},set(k,v){try{localStorage.setItem(k,v)}catch{}}};
const ss = {get(k){try{return sessionStorage.getItem(k)}catch{return null}},set(k,v){try{sessionStorage.setItem(k,v)}catch{}},del(k){try{sessionStorage.removeItem(k)}catch{}}};
let toastT; function toast(msg){const t=document.getElementById("toast");t.textContent=msg;t.classList.add("show");clearTimeout(toastT);toastT=setTimeout(()=>t.classList.remove("show"),2200);}
async function sha(s){const b=new TextEncoder().encode(s);const h=await crypto.subtle.digest("SHA-256",b);return [...new Uint8Array(h)].map(x=>x.toString(16).padStart(2,"0")).join("");}

/* =========================================================
   Intro
========================================================= */
const Intro=(()=>{
  const el=document.getElementById("intro");
  const reduce=()=>matchMedia("(prefers-reduced-motion: reduce)").matches;
  let timer=null, playing=false, after=null;
  function end(){ if(!playing) return; playing=false; clearTimeout(timer); el.classList.add("out"); setTimeout(()=>{ el.hidden=true; el.classList.remove("out"); const f=after; after=null; f&&f(); },500); }
  function ticks(root){ const g=root.querySelector(".iticks"); if(!g||g.children.length) return; const r=92; let h=""; for(let i=0;i<40;i++){const a=(135+i*(270/39))*Math.PI/180;const x1=110+Math.cos(a)*(r+16),y1=110+Math.sin(a)*(r+16),x2=110+Math.cos(a)*(r+23),y2=110+Math.sin(a)*(r+23);h+=`<line x1="${x1.toFixed(1)}" y1="${y1.toFixed(1)}" x2="${x2.toFixed(1)}" y2="${y2.toFixed(1)}" style="animation-delay:${(0.5+i*0.055).toFixed(2)}s"/>`;} g.innerHTML=h; }
  ticks(el);
  function play(done){
    after=done; playing=true; clearTimeout(timer);
    el.hidden=false; el.classList.remove("out");
    const w=el.querySelector(".word"); const clone=w.cloneNode(true); w.replaceWith(clone);
    ticks(el); timer=setTimeout(end,reduce()?900:5600);
  }
  document.getElementById("skipIntro").onclick=e=>{e.stopPropagation();end();};
  el.addEventListener("click",end);
  return {play,end};
})();
Intro.play(showLock);
let hiddenSince=0;
function wentAway(){ if(!hiddenSince) hiddenSince=Date.now(); }
function cameBack(){ if(hiddenSince && Date.now()-hiddenSince>1500 && document.getElementById("intro").hidden) Intro.play(null); hiddenSince=0; }
document.addEventListener("visibilitychange",()=>{ document.hidden?wentAway():cameBack(); });
window.addEventListener("pageshow",e=>{ if(e.persisted){ hiddenSince=hiddenSince||Date.now()-5000; cameBack(); } });
window.addEventListener("resize",()=>{ (innerWidth===0||innerHeight===0)?wentAway():cameBack(); });

/* =========================================================
   Lock screen (Komfort-Sperre, kein Bankschutz)
========================================================= */
async function showLock(){
  lockShown=true;
  if(ss.get("varo_unlocked")==="1"){ enterApp(); return; }
  document.getElementById("lock").hidden=false;
  renderLock();
}
function renderLock(){
  const card=document.getElementById("lockcard");
  if(!S.loaded.settings){
    card.innerHTML=`<h1>Varo Finanz-Cockpit</h1><p>Verbinde mit deinem Speicher … Wenn das länger als ein paar Sekunden dauert, öffne die Seite direkt über ihren Link und lade neu.</p>`;
    return;
  }
  if(S.db===null && !S.settings){
    card.innerHTML=`<h1>Speicher nicht verbunden</h1><p>Diese Seite gehört Varo und braucht deinen Claude-Login, um deine Daten zu laden. Öffne sie direkt über den Link (nicht nur in der kleinen Vorschau) und lade sie neu. Falls Claude dich fragt, ob die Seite Daten speichern darf: erlauben.</p><button class="btn" type="button" data-neuladen="1">Neu laden</button>`;
    return;
  }
  const auth=S.settings?.auth;
  if(!auth){
    card.innerHTML=`<svg class="logo" viewBox="0 0 64 64" aria-hidden="true"><defs><linearGradient id="lg1" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#9DB8FF"/><stop offset=".55" stop-color="#6EE7D8"/><stop offset="1" stop-color="#C9A6FF"/></linearGradient></defs><rect x="2" y="2" width="60" height="60" rx="18" fill="rgba(255,255,255,.06)" stroke="rgba(255,255,255,.18)"/><circle cx="32" cy="32" r="19" fill="none" stroke="rgba(255,255,255,.14)" stroke-width="4"/><circle cx="32" cy="32" r="19" fill="none" stroke="url(#lg1)" stroke-width="4" stroke-linecap="round" stroke-dasharray="89 120" transform="rotate(135 32 32)"/><path d="M23 24 32 42 41 24" fill="none" stroke="#fff" stroke-width="4.2" stroke-linecap="round" stroke-linejoin="round"/></svg><h1>Zugang einrichten</h1><p>Lege Benutzername und PIN fest. Das ist eine Komfort-Sperre im Browser, kein Bankschutz: Die Seite bleibt privat, weil nur du den Link hast.</p>
      <form class="form" id="setupForm">
        <div class="field"><label for="su">Benutzername</label><input id="su" value="Varo" required autocomplete="off"></div>
        <div class="field"><label for="sp">PIN oder Passwort</label><input id="sp" type="password" required minlength="4" autocomplete="new-password"></div>
        <div class="field"><label for="sp2">Wiederholen</label><input id="sp2" type="password" required autocomplete="new-password"></div>
        <div class="err" id="serr"></div>
        <button class="btn primary" type="submit">Speichern & rein</button>
      </form>`;
    card.querySelector("#setupForm").onsubmit=async e=>{
      e.preventDefault();
      const u=card.querySelector("#su").value.trim(),p=card.querySelector("#sp").value,p2=card.querySelector("#sp2").value;
      if(p!==p2){card.querySelector("#serr").textContent="Die beiden PINs stimmen nicht überein.";return;}
      const hash=await sha(u.toLowerCase()+"::"+p);
      await saveSettings({...(S.settings||{}),auth:{user:u,hash}});
      ss.set("varo_unlocked","1"); enterApp();
    };
    return;
  }
  card.innerHTML=`<svg class="logo" viewBox="0 0 64 64" aria-hidden="true"><defs><linearGradient id="lg1" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#9DB8FF"/><stop offset=".55" stop-color="#6EE7D8"/><stop offset="1" stop-color="#C9A6FF"/></linearGradient></defs><rect x="2" y="2" width="60" height="60" rx="18" fill="rgba(255,255,255,.06)" stroke="rgba(255,255,255,.18)"/><circle cx="32" cy="32" r="19" fill="none" stroke="rgba(255,255,255,.14)" stroke-width="4"/><circle cx="32" cy="32" r="19" fill="none" stroke="url(#lg1)" stroke-width="4" stroke-linecap="round" stroke-dasharray="89 120" transform="rotate(135 32 32)"/><path d="M23 24 32 42 41 24" fill="none" stroke="#fff" stroke-width="4.2" stroke-linecap="round" stroke-linejoin="round"/></svg><h1>Willkommen zurück</h1><p>Benutzername und PIN eingeben.</p>
    <form class="form" id="loginForm">
      <div class="field"><label for="lu">Benutzername</label><input id="lu" autocomplete="username" value="${esc(ls.get("varo_user")||"")}" required></div>
      <div class="field"><label for="lp">PIN oder Passwort</label><input id="lp" type="password" autocomplete="current-password" required></div>
      <div class="err" id="lerr"></div>
      <button class="btn primary" type="submit">Entsperren</button>
    </form>`;
  card.querySelector("#loginForm").onsubmit=async e=>{
    e.preventDefault();
    const u=card.querySelector("#lu").value.trim(),p=card.querySelector("#lp").value;
    const hash=await sha(u.toLowerCase()+"::"+p);
    if(u.toLowerCase()===auth.user.toLowerCase()&&hash===auth.hash){ls.set("varo_user",u);ss.set("varo_unlocked","1");enterApp();}
    else{card.querySelector("#lerr").textContent="Benutzername oder PIN falsch.";card.querySelector("#lp").value="";}
  };
  setTimeout(()=>card.querySelector("#lp")?.focus(),50);
}
function enterApp(){
  document.getElementById("lock").hidden=true;
  document.getElementById("app").hidden=false;
  route();
  scheduleNova();
}
// Nova immer aktuell: Nach jeder Änderung schickt das Cockpit die Zahlen DIREKT an Nova auf diesem PC
// (127.0.0.1, nur mit deinem Nova-Schlüssel – kein PIN, kein Passwort). Blockt der Browser das, gibt es nach dem
// Entsperren einmal die Datei (du bestätigst das Speichern), danach höchstens stündlich, und nur wenn sich etwas geändert hat.
let autoNovaDone=false, novaT=0;
function novaKey(){ return (ls.get("nova_key")||"").replace(/^NOVA_SCHLUESSEL=/,"").trim(); }
async function pushToNova(data){
  const k=novaKey(); if(!k) return false;
  try{
    const ctl=new AbortController(); const to=setTimeout(()=>ctl.abort(),4000);
    const r=await fetch("http://127.0.0.1:7341/finanzen",{method:"POST",headers:{"Content-Type":"text/plain"},body:JSON.stringify({schluessel:k,daten:data}),signal:ctl.signal});
    clearTimeout(to);
    if(r.ok){ ls.set("nova_direkt","1"); return true; }
    if(r.status===401) toast("Nova-Schlüssel stimmt nicht – unter „Nova“ neu eintragen");
  }catch{}
  ls.set("nova_direkt","0"); return false;
}
function scheduleNova(){
  if(document.getElementById("app").hidden||!Object.values(S.loaded).every(Boolean)) return;
  clearTimeout(novaT); novaT=setTimeout(syncNova,3000);
}
async function syncNova(){
  let data; try{ data=novaDaten(); }catch(e){ console.error(e); return; }
  const h=await sha(JSON.stringify([data.income,data.expenses,data.trades,data.settings]));
  if(h===ls.get("nova_hash")&&autoNovaDone) return;
  if(await pushToNova(data)){ ls.set("nova_hash",h); ls.set("nova_export_at",String(Date.now())); autoNovaDone=true; renderNovaState(); return; }
  if(h===ls.get("nova_hash")){ autoNovaDone=true; return; }
  const last=+(ls.get("nova_export_at")||0);
  if(S.downloads&&(!autoNovaDone||Date.now()-last>3600e3)){
    autoNovaDone=true;
    if(await giveToNova({disabled:false},data)){ ls.set("nova_hash",h); ls.set("nova_export_at",String(Date.now())); }
  }
  renderNovaState();
}
function renderNovaState(){ const b=document.getElementById("novaLink"); if(b) b.textContent=ls.get("nova_direkt")==="1"?"Nova ✓ live":"Nova verbinden"; }
(function clock(){const el=document.getElementById("clock");const t=()=>{const d=new Date();el.textContent=d.toLocaleDateString("de-DE",{day:"2-digit",month:"2-digit"})+" "+d.toLocaleTimeString("de-DE",{hour:"2-digit",minute:"2-digit"});};t();setInterval(t,20000);})();
document.getElementById("lockBtn").onclick=()=>{ss.del("varo_unlocked");document.getElementById("app").hidden=true;document.getElementById("lock").hidden=false;renderLock();};

/* =========================================================
   Data (db capability)
========================================================= */
async function saveSettings(obj){
  S.settings=obj; renderAll();
  if(!S.db) return;
  try{ await S.db.doc("settings/main").set(obj); }catch(e){ writeFailed(e); }
}
function writeFailed(e){ if(e?.code==="invalid_argument"){S.canWrite=false;toast("Nur lesen möglich – du bist nicht der Besitzer.");} else toast("Speichern fehlgeschlagen. Nochmal versuchen."); }
async function addDoc(col,data){ if(!S.db){toast("Kein Speicher verbunden.");return;} try{ await S.db.collection(col).add(data); toast("Gespeichert"); }catch(e){writeFailed(e);} }
async function setDoc(path,data){ if(!S.db)return; try{ await S.db.doc(path).set(data); toast("Gespeichert"); }catch(e){writeFailed(e);} }
async function delDoc(path){ if(!S.db)return; try{ await S.db.doc(path).delete(); toast("Gelöscht"); }catch(e){writeFailed(e);} }

(async function boot(){
  if(!window.claude?.use){ Object.keys(S.loaded).forEach(k=>S.loaded[k]=true); S.settings={cats:DEFAULT_CATS}; if(lockShown)renderLock(); renderAll(); return; }
  const [db,assets,sample,downloads]=await Promise.all([claude.use("db"),claude.use("assets"),claude.use("sample"),claude.use("downloads")]);
  S.db=db; S.assets=assets; S.sample=sample; S.downloads=downloads;
  if(sample){ try{ const lim=await sample.limits(); S.sampleImg=!!lim?.images; }catch{} }
  if(!db){ Object.keys(S.loaded).forEach(k=>S.loaded[k]=true); if(lockShown)renderLock(); renderAll(); return; }
  const onErr=e=>{console.warn(e);};
  S.unsub.push(db.doc("settings/main").onSnapshot(snap=>{
    S.settings = snap.exists ? snap.data() : null;
    if(S.settings && !S.settings.cats) S.settings={...S.settings,cats:DEFAULT_CATS};
    if(!S.settings) S.settings={cats:DEFAULT_CATS};
    S.loaded.settings=true; if(lockShown && document.getElementById("app").hidden) renderLock(); renderAll();
  },onErr));
  const sub=(col,key,order)=>S.unsub.push(db.collection(col).orderBy(order,"desc").limit(1000).onSnapshot(q=>{S[key]=q.docs.map(d=>({id:d.id,...d.data()}));S.loaded[key]=true;renderAll();},onErr));
  sub("income","income","month"); sub("expenses","expenses","date"); sub("trades","trades","entryDate");
  S.unsub.push(db.doc("briefing/latest").onSnapshot(snap=>{S.briefing=snap.exists?snap.data():null;renderAll();},onErr));
  S.unsub.push(db.doc("alerts/latest").onSnapshot(snap=>{S.alerts=snap.exists?snap.data():null;renderAll();},onErr));
})();

/* =========================================================
   Routing
========================================================= */
let lastView=null;
function route(){
  const v=currentView();
  const dir=lastView==null?0:(VIEWS.indexOf(v)>VIEWS.indexOf(lastView)?1:-1);
  VIEWS.forEach(x=>document.getElementById("v-"+x).hidden=(x!==v));
  if(dirty[v]) renderView(v);
  const sec=document.getElementById("v-"+v);
  sec.classList.remove("slide-l","slide-r","slide-0","anim"); void sec.offsetWidth;
  sec.classList.add(dir>0?"slide-r":dir<0?"slide-l":"slide-0","anim");
  clearTimeout(sec._animT); sec._animT=setTimeout(()=>sec.classList.remove("slide-l","slide-r","slide-0","anim"),900);
  lastView=v;
  document.querySelectorAll("[data-view]").forEach(a=>a.classList.toggle("on",a.dataset.view===v));
  window.scrollTo({top:0});
}
addEventListener("hashchange",route);
(function swipe(){
  const main=document.querySelector("main"); let sx=0,sy=0,dx=0,dy=0,active=false,sec=null;
  main.addEventListener("touchstart",e=>{ if(e.touches.length!==1) return; if(e.target.closest("input,select,textarea,.chartwrap,.csvrows")) return; sx=e.touches[0].clientX; sy=e.touches[0].clientY; dx=dy=0; active=true; sec=document.getElementById("v-"+currentView()); },{passive:true});
  main.addEventListener("touchmove",e=>{ if(!active) return; dx=e.touches[0].clientX-sx; dy=e.touches[0].clientY-sy; if(Math.abs(dy)>Math.abs(dx)*1.2&&Math.abs(dx)<12){ active=false; sec.style.transform=""; return; } if(Math.abs(dx)>12){ main.classList.add("dragging"); sec.style.transform=`translateX(${dx*0.35}px)`; sec.style.opacity=String(Math.max(.6,1-Math.abs(dx)/600)); } },{passive:true});
  const end=()=>{ if(!active){return;} active=false; main.classList.remove("dragging"); const i=VIEWS.indexOf(currentView()); sec.style.transform=""; sec.style.opacity="";
    if(dx<-70&&i<VIEWS.length-1) location.hash="#"+VIEWS[i+1]; else if(dx>70&&i>0) location.hash="#"+VIEWS[i-1]; dx=0; };
  main.addEventListener("touchend",end,{passive:true}); main.addEventListener("touchcancel",end,{passive:true});
})();

/* =========================================================
   Derived numbers
========================================================= */
const CAT_ALIAS={essen:"lebensmittel",freizeit:"shopping",sparen:"invest"};
function cats(){ return (S.settings?.cats||DEFAULT_CATS).filter(c=>!CAT_ALIAS[c.id]); }
function catId(id){ return CAT_ALIAS[id]||id; }
function netFor(month){ const ex=S.income.find(i=>i.month===month); return ex?ex.net:0; }
function refNet(month){ const ex=S.income.find(i=>i.month===month); if(ex) return ex.net; const prev=[...S.income].filter(i=>i.month<month).sort((a,b)=>b.month.localeCompare(a.month)); return prev[0]?.net||0; }
function hasSalary(month){ return !!S.income.find(i=>i.month===month); }
function budgets(month){
  const net=refNet(month)+otherIncome(month); const custom=S.settings?.budgets||{};
  return cats().map(c=>({...c,budget: custom[c.id]!=null ? custom[c.id] : Math.round(net*c.pct/100)}));
}
function recurring(){ return S.settings?.recurring||[]; }
function recurringFor(month){ return recurring().filter(r=>!r.start||r.start<=month).filter(r=>!r.end||r.end>=month); }
function otherIncome(month){ return S.expenses.filter(e=>(e.date||"").slice(0,7)===month&&(e.type==="in"||e.cat==="einnahme")).reduce((a,e)=>a+(+e.amount||0),0); }
function debtBalance(){ let b=0; for(const e of S.expenses){ if(e.cat!=="schulden") continue; b+= e.type==="in"? +e.amount||0 : -(+e.amount||0); } return b; }
function spentBy(month){
  const m={}; for(const e of S.expenses){ if((e.date||"").slice(0,7)===month&&e.type!=="in"&&e.cat!=="einnahme"){ const k=catId(e.cat); m[k]=(m[k]||0)+(+e.amount||0);} }
  return m;
}
function recurringTotal(month){ return recurringFor(month).reduce((a,r)=>a+(+r.amount||0),0); }
function analysis(month){
  const salary=netFor(month), extra=otherIncome(month), net=salary+extra, b=budgets(month), sp=spentBy(month), pending=!hasSalary(month);
  const today=new Date(); const isCur=today.toISOString().slice(0,7)===month;
  const [y,mo]=month.split("-"); const days=new Date(+y,+mo,0).getDate(); const day=isCur?today.getDate():days; const prog=day/days;
  const rows=b.map(c=>{const s=sp[c.id]||0; const pct=c.budget?s/c.budget:0; let state="ok"; if(c.kind!=="save"){ if(pct>1)state="bad"; else if(prog>0.2&&pct>prog*1.3+0.1)state="warn"; } else { state = s>=c.budget?"good":(prog>0.8?"warn":"ok"); } return {...c,spent:s,pct,state,left:c.budget-s};});
  const totalSpent=rows.filter(r=>r.kind!=="save").reduce((a,r)=>a+r.spent,0);
  const invested=rows.filter(r=>r.kind==="save").reduce((a,r)=>a+r.spent,0);
  const leftover=net-totalSpent-invested;           // bleibt auf dem Konto = gespart
  const saved=invested+Math.max(0,leftover);
  const spendBudget=rows.filter(r=>r.kind!=="save").reduce((a,r)=>a+r.budget,0);
  const saveTarget=Math.max(0,net-spendBudget);     // was nach Plan übrig bleiben soll (inkl. ETF)
  const reserved=invested; const free=leftover;
  const projected=isCur?net-(totalSpent/Math.max(.05,prog))-invested:leftover;
  const debtOut=rows.find(r=>r.id==="schulden")?.spent||0;
  const advice=[];
  rows.filter(r=>r.state==="bad").forEach(r=>advice.push({lvl:"bad",k:"Weniger",t:`${r.name}: ${fmt(r.spent)} von ${fmt(r.budget)} – ${fmt(r.spent-r.budget)} über Budget. Diesen Monat hier bremsen.`}));
  rows.filter(r=>r.state==="warn"&&r.kind!=="save").forEach(r=>advice.push({lvl:"warn",k:"Aufpassen",t:`${r.name}: schon ${Math.round(r.pct*100)} % des Budgets verbraucht, aber erst ${Math.round(prog*100)} % des Monats vorbei.`}));
  rows.filter(r=>r.kind==="want"&&r.pct<prog-0.25&&r.budget>0&&isCur).forEach(r=>advice.push({lvl:"good",k:"Spielraum",t:`${r.name}: noch ${fmt(r.left)} frei – hier kannst du dir diesen Monat etwas gönnen.`}));
  rows.filter(r=>r.kind==="save").forEach(r=>{ if(r.spent<r.budget) advice.push({lvl:"ok",k:"ETF",t:`${r.name}: geplant ${fmt(r.budget)}, bisher ${fmt(r.spent)}.`}); else advice.push({lvl:"good",k:"Erledigt",t:`${r.name}: ${fmt(r.spent)} investiert.`}); });
  if(net>0 && saved/net>=0.2) advice.unshift({lvl:"good",k:"Stark",t:`Sparquote ${Math.round(saved/net*100)} % – über der 20-%-Faustregel.`});
  const rec=0; if(rec&&net) advice.push({lvl:rec/net>0.15?"warn":"ok",k:"Raten & Abos",t:`${fmt(rec)} im Monat laufen fest (${Math.round(rec/net*100)} % vom Netto). ${rec/net>0.15?"Das ist viel – keine neuen Raten dazunehmen, bis welche auslaufen.":"Im Rahmen."}`});
  if(!net) advice.push({lvl:"warn",k:"Erster Schritt",t:"Trag unter „Lohn“ dein Netto ein, dann rechnet das Cockpit alle Budgets aus."});
  if(pending){ advice.unshift({lvl:"ok",k:"Lohn ausstehend",t:`Dein Lohn kommt erst zum 27. – bis dahin rechnet das Cockpit mit ${fmt(refNet(month))} vom Vormonat. Trag den Lohnzettel ein, sobald er da ist.`}); }
  else if(net){ if(leftover<0) advice.unshift({lvl:"bad",k:"Konto",t:`${fmt(-leftover)} mehr ausgegeben als reingekommen – diesen Monat bleibt nichts zum Sparen.`});
    else if(isCur&&prog<0.2) advice.unshift({lvl:"ok",k:"Monatsstart",t:`${fmt(totalSpent)} bisher ausgegeben. Eine Hochrechnung gibt's ab etwa dem 7. – vorher sagt das noch nichts.`});
    else if(isCur) advice.unshift({lvl:projected>=saveTarget?"good":projected<0?"bad":"warn",k:"Hochrechnung",t:`Bei diesem Tempo bleiben am Monatsende etwa ${fmt(Math.max(0,projected))} auf dem Konto (Ziel ${fmt(saveTarget)}). Aktuell: ${fmt(leftover)}.`});
    else advice.unshift({lvl:leftover>=saveTarget?"good":"warn",k:"Gespart",t:`${fmt(leftover)} sind auf dem Konto geblieben${invested?" + "+fmt(invested)+" investiert":""} – Ziel waren ${fmt(saveTarget)}.`}); }
  return {net,salary,extra,rows,totalSpent,saved,invested,leftover,projected,saveTarget,reserved,free,prog,advice,isCur,debtOut,pending,ref:refNet(month)};
}

/* =========================================================
   Rendering
========================================================= */
const dirty={start:true,lohn:true,ausgaben:true,trades:true}; let rafId=0;
function currentView(){ let v=location.hash.replace("#","")||"start"; return VIEWS.includes(v)?v:"start"; }
function renderView(v){ dirty[v]=false; try{ ({start:renderStart,lohn:renderLohn,ausgaben:renderAusgaben,trades:renderTrades})[v](); }catch(e){ console.error(e); } }
function renderAll(){ scheduleNova(); VIEWS.forEach(v=>dirty[v]=true); if(rafId) return; rafId=requestAnimationFrame(()=>{ rafId=0; if(!document.getElementById("app").hidden) renderView(currentView()); }); }
function shiftMonth(m,d){const [y,mo]=m.split("-").map(Number);const dt=new Date(y,mo-1+d,1);return dt.getFullYear()+"-"+String(dt.getMonth()+1).padStart(2,"0");}
const MONTH_MIN="2026-01";
function monthNav(){const cur=new Date().toISOString().slice(0,7);return `<div class="mnav"><button type="button" data-m="-1" aria-label="Vormonat" ${S.month<=MONTH_MIN?"disabled":""}>‹</button><b>${monthLabel(S.month)}</b><button type="button" data-m="1" aria-label="Nächster Monat" ${S.month>=cur?"disabled":""}>›</button></div>`;}
function bindMonthNav(v){v.querySelectorAll("[data-m]").forEach(b=>b.onclick=()=>{const m=shiftMonth(S.month,+b.dataset.m); if(m<MONTH_MIN) return; S.month=m;renderAll();});}
function dial(A,used){
  const r=92,c=2*Math.PI*r,arc=c*0.75; const sign=A.pending?"":A.free<0?"−":"+";
  const val=sign+(A.pending?fmt(A.totalSpent):fmt(Math.abs(A.free))); const fs=val.length>9?26:val.length>7?30:36;
  const ticks=Array.from({length:40},(_,i)=>{const a=(135+i*(270/39))*Math.PI/180;const on=i/39<=used;const x1=110+Math.cos(a)*(r+16),y1=110+Math.sin(a)*(r+16),x2=110+Math.cos(a)*(r+(on?24:21)),y2=110+Math.sin(a)*(r+(on?24:21));return `<line class="tick ${on?"on":""}" x1="${x1.toFixed(1)}" y1="${y1.toFixed(1)}" x2="${x2.toFixed(1)}" y2="${y2.toFixed(1)}"/>`;}).join("");
  return `<div class="dial"><svg viewBox="-14 -14 248 236" role="img" aria-label="Monatsstand">
    ${ticks}
    <circle class="track" cx="110" cy="110" r="${r}" stroke-dasharray="${arc} ${c}" transform="rotate(135 110 110)"/>
    <circle class="arcglow" cx="110" cy="110" r="${r}" stroke-dasharray="${(arc*used).toFixed(1)} ${c}" transform="rotate(135 110 110)" style="${A.free<0&&!A.pending?"stroke:rgba(255,95,109,.5)":""}"/>
    <circle class="arc ${A.free<0&&!A.pending?"bad":""}" cx="110" cy="110" r="${r}" stroke-dasharray="${(arc*used).toFixed(1)} ${c}" transform="rotate(135 110 110)"/>
    <text class="lbl" x="110" y="92" text-anchor="middle">${A.pending?"AUSGEGEBEN":A.free<0?"ÜBERZOGEN":"ÜBRIG"}</text>
    <text class="val ${A.pending?"":A.free<0?"bad":"good"}" x="110" y="128" text-anchor="middle" style="font-size:${fs}px">${val}</text>
    <text class="pct" x="110" y="150" text-anchor="middle">${Math.round(used*100)} % ausgegeben</text>
    <text class="pct" x="110" y="208" text-anchor="middle">${A.pending?"Basis "+fmt(A.ref):"Netto "+fmt(A.net)+" · Ziel "+fmt(A.saveTarget)}</text>
  </svg></div>`;
}
function statusWord(A){ const r=statusWordRaw(A); r.hue=/Rote|Fall/.test(r.w)?"var(--bad)":/Vollgas|Schlinger|Null|Genie|König/.test(r.w)?"var(--warn)":/Gold|Spar|Eisen|Kurs/.test(r.w)?"var(--good)":"var(--fg)"; return r; }
function statusWordRaw(A){
  if(A.pending) return {w:"Vor dem 27.",e:"⏳",hue:"#9AA4C2",t:`${fmt(A.totalSpent)} bisher ausgegeben · Lohn kommt zum 27., dann gibt's dein Label.`};
  if(!A.net) return {w:"Startklar",e:"🧭",hue:"#9AA4C2",t:"Noch kein Lohn eingetragen – ab dann gibt's dein Monats-Label."};
  if(A.isCur&&A.prog<0.2) return {w:"Monatsstart",e:"🌅",hue:"#7FA6FF",t:`${fmt(A.totalSpent)} ausgegeben, ${Math.round(A.prog*100)} % des Monats vorbei. Dein Label kommt ab etwa dem 7.`};
  const sq=(A.isCur?Math.max(0,A.projected)+A.invested:A.saved)/A.net, over=A.rows.filter(r=>r.kind!=="save"&&r.pct>1).length;
  const wants=A.rows.filter(r=>r.kind==="want").reduce((a,r)=>a+r.spent,0)/A.net;
  const pace=A.isCur?(A.totalSpent+A.invested)/A.net/Math.max(.05,A.prog):1;
  if(A.isCur&&A.projected<0) return {w:"Rote Zone",e:"🚨",hue:"#F26B6B",t:`Hochgerechnet landest du ${fmt(-A.projected)} im Minus – jetzt bremsen.`};
  if(A.free<0&&A.free/A.net<-0.15) return {w:"Freier Fall",e:"🪂",hue:"#F26B6B",t:`${fmt(-A.free)} über dem, was reingekommen ist.`};
  if(A.free<0) return {w:"Rote Zone",e:"🚨",hue:"#F26B6B",t:"Knapp im Minus – diesen Monat nur noch das Nötigste."};
  if(sq>=0.35&&!over) return {w:"Goldesel",e:"🏆",hue:"#E9BB6F",t:`${Math.round(sq*100)} % zur Seite gelegt – Spitzenwert.`};
  if(sq>=0.25&&!over) return {w:"Sparfuchs",e:"🦊",hue:"#4FD08E",t:`${Math.round(sq*100)} % gespart, kein Budget gerissen.`};
  if(sq>=0.2&&over<=1) return {w:"Eisenfaust",e:"🥊",hue:"#5ED3C2",t:`Disziplin: ${Math.round(sq*100)} % gespart${over?", ein Budget knapp drüber":""}.`};
  if(A.isCur&&pace>1.5) return {w:"Vollgas",e:"🏎️",hue:"#F3B64C",t:`Schon ${Math.round((A.totalSpent+A.invested)/A.net*100)} % ausgegeben, aber erst ${Math.round(A.prog*100)} % des Monats vorbei.`};
  if(over>=3) return {w:"Shopping-König",e:"👑",hue:"#F26B9B",t:`${over} Budgets überschritten – die Wünsche haben gewonnen.`};
  if(wants>0.5) return {w:"Genießer",e:"🍸",hue:"#B48CF2",t:`${Math.round(wants*100)} % vom Einkommen für Wünsche & Freizeit – mehr als die geplanten 49 %.`};
  if(over===2) return {w:"Schlingerkurs",e:"🌊",hue:"#F3B64C",t:"Zwei Budgets drüber, der Rest hält."};
  if(sq<0.05) return {w:"Nullsummen",e:"⚖️",hue:"#9AA4C2",t:"Nicht im Minus, aber auch kein Polster."};
  if(sq>=0.12) return {w:"Auf Kurs",e:"🧭",hue:"#5ED3C2",t:`${Math.round(sq*100)} % gespart, Ausgaben im Rahmen.`};
  return {w:"Solide",e:"🪨",hue:"#7FA6FF",t:`${Math.round(sq*100)} % gespart, nichts Auffälliges.`};
}
function monthRating(A){
  if(!A.net||A.pending) return null;
  const sq=A.saved/A.net; const over=A.rows.filter(r=>r.kind!=="save"&&r.pct>1); const wants=A.rows.filter(r=>r.kind==="want").reduce((a,r)=>a+r.spent,0)/A.net;
  let score=3; if(sq>=0.25)score+=2;else if(sq>=0.15)score+=1;else if(sq<0.05)score-=1; if(A.free<0)score-=2; score-=Math.min(2,over.length); if(wants>0.5)score-=1; if(wants<0.35&&sq>=0.15)score+=0.5;
  score=Math.max(1,Math.min(5,Math.round(score)));
  const grade=["","Lehrgeld gezahlt","Luft nach oben","Grundsolide","Sauber gespielt","Meisterklasse"][score];
  const why=[];
  why.push(`Sparquote ${Math.round(sq*100)} % (Ziel ${A.net?Math.round(A.saveTarget/A.net*100):24} %)`);
  if(over.length) why.push(`Über Budget: ${over.map(r=>r.name+" +"+fmt(r.spent-r.budget)).join(", ")}`); else why.push("Kein Budget überschritten");
  why.push(`Wünsche & Freizeit: ${Math.round(wants*100)} % vom Einkommen (geplant 49 %)${wants>0.5?" – über Plan":wants<0.35?" – unter Plan, stark":""}`);
  if(A.debtOut) why.push(`Schulden zurückgezahlt: ${fmt(A.debtOut)}`);
  const top=[...A.rows].filter(r=>r.kind!=="save").sort((a,b)=>b.spent-a.spent)[0]; if(top&&top.spent) why.push(`Größter Posten: ${top.name} mit ${fmt(top.spent)}`);
  if(A.free>0) why.push(`${fmt(A.free)} blieben auf dem Konto${A.invested?", dazu "+fmt(A.invested)+" in den ETF":""}`); else if(A.free<0) why.push(`${fmt(-A.free)} mehr ausgegeben als reingekommen`);
  return {score,grade,why};
}
function gauge(A){
  const r=84,c=2*Math.PI*r,arc=c*0.75; const base=A.pending?A.ref:A.net; const used=base?Math.min(1,(A.totalSpent+A.invested)/base):0;
  const col=A.pending?"var(--muted)":A.free<0?"var(--bad)":used>0.9?"var(--warn)":"var(--accent)";
  const val=A.pending?fmt(A.totalSpent):fmt(Math.abs(A.free)); const fs=val.length>8?22:val.length>6?26:30;
  return `<div class="gauge"><svg viewBox="0 0 220 210" role="img" aria-label="Verbrauch des Monatsbudgets">
    <defs><linearGradient id="gg" x1="0" x2="1"><stop offset="0" stop-color="var(--accent-2)"/><stop offset="1" stop-color="${col}"/></linearGradient>
    <filter id="gglow" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="4"/></filter></defs>
    <circle cx="110" cy="110" r="${r}" fill="none" stroke="var(--line)" stroke-width="12" stroke-linecap="round" stroke-dasharray="${arc} ${c}" transform="rotate(135 110 110)"/>
    <circle cx="110" cy="110" r="${r}" fill="none" stroke="url(#gg)" stroke-width="12" stroke-linecap="round" stroke-dasharray="${arc*used} ${c}" transform="rotate(135 110 110)" opacity=".5" filter="url(#gglow)"/>
    <circle cx="110" cy="110" r="${r}" fill="none" stroke="url(#gg)" stroke-width="12" stroke-linecap="round" stroke-dasharray="${arc*used} ${c}" transform="rotate(135 110 110)" style="transition:stroke-dasharray .8s cubic-bezier(.2,.8,.2,1)"/>
    <text x="110" y="92" text-anchor="middle" style="font-size:9.5px;letter-spacing:.14em">${A.pending?"BISHER AUSGEGEBEN":A.free<0?"ÜBERZOGEN":"BLEIBT AUF DEM KONTO"}</text>
    <text x="110" y="126" text-anchor="middle" style="fill:var(--fg);font-size:${fs}px;font-weight:600">${val}</text>
    <text x="110" y="146" text-anchor="middle" style="font-size:10px">${A.pending?"Lohn fehlt noch":Math.round(used*100)+" % ausgegeben"}</text>
    <text x="110" y="196" text-anchor="middle" style="font-size:10px">${A.pending?"Vorläufige Basis "+fmt(A.ref):"Sparziel "+fmt(A.saveTarget)+" · Netto "+fmt(A.net)}</text>
  </svg></div>`;
}
function smooth(pts){ if(pts.length<2) return ""; let d=`M${pts[0][0].toFixed(1)} ${pts[0][1].toFixed(1)}`; for(let i=0;i<pts.length-1;i++){const p0=pts[i-1]||pts[i],p1=pts[i],p2=pts[i+1],p3=pts[i+2]||p2; const c1x=p1[0]+(p2[0]-p0[0])/6,c1y=p1[1]+(p2[1]-p0[1])/6,c2x=p2[0]-(p3[0]-p1[0])/6,c2y=p2[1]-(p3[1]-p1[1])/6; d+=` C${c1x.toFixed(1)} ${c1y.toFixed(1)} ${c2x.toFixed(1)} ${c2y.toFixed(1)} ${p2[0].toFixed(1)} ${p2[1].toFixed(1)}`;} return d; }
function cashflowChart(){
  const months=Array.from({length:6},(_,i)=>shiftMonth(S.month,i-5)).filter(m=>m>=MONTH_MIN);
  const rows=months.map(m=>{const sp=spentBy(m);const cs=cats();const spent=Object.entries(sp).filter(([k])=>cs.find(c=>c.id===k)?.kind!=="save").reduce((a,[,v])=>a+v,0);const inv=Object.entries(sp).filter(([k])=>cs.find(c=>c.id===k)?.kind==="save").reduce((a,[,v])=>a+v,0);const inc=(S.income.find(i=>i.month===m)?.net||0)+otherIncome(m);return {m,spent:spent+inv,inc};});
  const max=Math.max(...rows.map(r=>Math.max(r.inc,r.spent)))||1;
  const cur=rows.length-1;
  return `<div class="cols6" style="grid-template-columns:repeat(${rows.length},1fr)">${rows.map((r,i)=>{const on=i===cur; const h=v=>Math.max(0,Math.round(v/max*100)); const over=r.spent>r.inc; const spentH=h(Math.min(r.spent,r.inc)), incH=h(r.inc), overH=h(r.spent)-incH;
    return `<div class="col6 ${on?"on":""}" style="animation-delay:${(i*0.07).toFixed(2)}s">
      <div class="c6v">${on?`<b>${fmt(r.inc)}</b><span>−${fmt(r.spent)}</span>`:""}</div>
      <div class="c6track">
        ${over?`<i class="c6over" style="height:${overH}%"></i>`:""}
        <i class="c6inc" style="height:${incH}%"></i>
        <i class="c6spent" style="height:${spentH}%"></i>
      </div>
      <div class="c6l">${new Date(+r.m.slice(0,4),+r.m.slice(5,7)-1,1).toLocaleDateString("de-DE",{month:"short"}).replace(".","")}</div>
    </div>`;}).join("")}</div>
  <div class="legend" style="margin-top:10px"><span><i style="background:var(--good)"></i>Übrig</span><span><i style="background:var(--accent-2)"></i>Ausgaben</span><span><i style="background:var(--bad)"></i>Überzogen</span></div>`;
}
function donut(rows){
  const total=rows.reduce((a,r)=>a+r.spent,0); if(!total) return `<div class="empty">Noch keine Ausgaben in diesem Monat.</div>`;
  const segs=rows.filter(r=>r.spent>0).sort((a,b)=>b.spent-a.spent); const top=segs[0];
  return `<div class="dist2">
    <div class="row" style="justify-content:space-between;align-items:baseline"><div><div class="eyebrow">Ausgaben gesamt</div><div style="font-family:var(--display);font-weight:800;font-size:1.6rem;letter-spacing:-.03em">${fmt(total)}</div></div><div class="sub">${segs.length} Kategorien</div></div>
    <div class="stack">${segs.map((r,i)=>`<i style="flex:${r.spent} 0 0;background:${r.color};animation-delay:${(i*0.06).toFixed(2)}s;${i===0?`box-shadow:0 0 12px ${r.color}`:""}" title="${esc(r.name)} ${Math.round(r.spent/total*100)} %"></i>`).join("")}</div>
    <div class="rank">${segs.slice(0,7).map((r,i)=>`<div class="rk"><span class="rkc" style="background:${r.color};box-shadow:0 0 8px ${r.color}"></span><div class="rkt"><span>${esc(r.name)}</span><span class="num">${fmt(r.spent)}</span></div><div class="rkb"><i style="width:${(r.spent/top.spent*100).toFixed(0)}%;background:${r.color};animation-delay:${(0.3+i*0.08).toFixed(2)}s"></i></div><span class="rkp num">${Math.round(r.spent/total*100)} %</span></div>`).join("")}</div>
  </div>`;
}
let openCat=null, budgetGroup="want", chartTab="flow", lastUsed=0, lastVal=0;
function budgetsHtml(A){
  const grp=budgetGroup, rows=A.rows.filter(r=>r.kind===grp); const grpSpent=rows.reduce((a,r)=>a+r.spent,0), grpBud=rows.reduce((a,r)=>a+r.budget,0);
  return `<div class="card" style="padding:14px 16px">
    <div class="seg" role="tablist">${["need","want","save"].map(k=>`<button type="button" role="tab" class="${k===grp?"on":""}" data-grp="${k}">${KIND[k]}</button>`).join("")}</div>
    <div class="row" style="justify-content:space-between;margin:12px 2px 2px"><span class="sub">${rows.length} Kategorien</span><span class="num" style="font-size:.85rem">${fmt(grpSpent)} <span style="color:var(--muted)">/ ${fmt(grpBud)}</span></span></div>
    <div class="acc">${rows.map(r=>{const open=openCat===r.id; const bk=S.expenses.filter(e=>(e.date||"").slice(0,7)===S.month&&e.type!=="in"&&e.cat!=="einnahme"&&catId(e.cat)===r.id).sort((a,b)=>(a.date<b.date?1:-1));
      return `<div class="accrow ${open?"open":""}" data-cat="${r.id}">
        <div class="acch"><span class="ic" style="background:color-mix(in srgb,${r.color} 22%,transparent);color:${r.color}">${esc(r.name[0])}</span>
          <div style="min-width:0"><div class="t">${esc(r.name)}</div><div class="bar" style="margin-top:6px"><i class="${r.kind==="save"?"":r.state}" style="width:${Math.min(100,r.pct*100)}%;${r.kind==="save"?"background:var(--good)":""}"></i></div></div>
          <div class="amt"><div class="num" style="font-weight:700;${r.left<0&&r.kind!=="save"?"color:var(--bad)":""}">${r.left<0&&r.kind!=="save"?"−"+fmt(-r.left):fmt(r.spent)}</div><div class="s">${r.left<0&&r.kind!=="save"?"drüber":"von "+fmt(r.budget)}</div></div>
          <span class="chev">›</span></div>
        <div class="accb"><div>${bk.length?bk.map(e=>`<div class="item" style="grid-template-columns:auto 1fr auto;padding:8px 2px"><span class="num" style="color:var(--muted);font-size:.76rem">${e.date.slice(8)}.${e.date.slice(5,7)}.</span><div class="t" style="font-weight:500">${esc(e.note||r.name)}</div><span class="num" style="font-weight:700">${fmt2(e.amount)}</span></div>`).join("")+`<div class="sub" style="text-align:right;padding:6px 2px 2px">${bk.length} Buchungen · ändern unter „Bewegungen“</div>`:`<div class="sub" style="padding:8px 2px">Keine Buchungen in diesem Monat.</div>`}</div></div>
      </div>`;}).join("")}</div></div>`;
}
function bindBudgets(v,A){
  const box=v.querySelector("#budgetBox"); if(!box) return;
  box.querySelectorAll("[data-grp]").forEach(b=>b.onclick=()=>{budgetGroup=b.dataset.grp;openCat=null;box.innerHTML=budgetsHtml(A);bindBudgets(v,A);});
  box.querySelectorAll(".acch").forEach(h=>h.onclick=()=>{const row=h.parentElement; const id=row.dataset.cat; const was=row.classList.contains("open"); box.querySelectorAll(".accrow.open").forEach(x=>x.classList.remove("open")); if(!was){row.classList.add("open");openCat=id;} else openCat=null;});
}
function chartsHtml(A){ return `<div class="seg" style="grid-template-columns:1fr 1fr"><button type="button" class="${chartTab==="flow"?"on":""}" data-ct="flow">6 Monate</button><button type="button" class="${chartTab==="pie"?"on":""}" data-ct="pie">Verteilung</button></div><div style="margin-top:14px">${chartTab==="flow"?cashflowChart():donut(A.rows.filter(r=>r.kind!=="save"))}</div>`; }
function bindCharts(v,A){ const box=v.querySelector("#chartBox"); if(!box) return; box.querySelectorAll("[data-ct]").forEach(b=>b.onclick=()=>{chartTab=b.dataset.ct;box.innerHTML=chartsHtml(A);bindCharts(v,A);}); }
function animateHero(v,A,used){
  const reduce=matchMedia("(prefers-reduced-motion: reduce)").matches;
  const arc=v.querySelector(".dial .arc"), bar=v.querySelector(".blockbar i"), val=v.querySelector(".dial .val"), ticks=[...v.querySelectorAll(".dial .tick")];
  const r=92,c=2*Math.PI*r,A75=c*0.75; const from=lastUsed, to=used; lastUsed=used;
  const target=A.pending?A.totalSpent:Math.abs(A.free); const sign=A.pending?"":A.free<0?"−":"+"; const fromVal=lastVal; lastVal=target;
  if(reduce){ return; }
  [arc,v.querySelector(".dial .arcglow")].filter(Boolean).forEach(el=>{ el.style.transition="none"; el.setAttribute("stroke-dasharray",`${(A75*from).toFixed(1)} ${c}`); void el.getBoundingClientRect(); el.style.transition="stroke-dasharray 1s var(--ease)"; requestAnimationFrame(()=>el.setAttribute("stroke-dasharray",`${(A75*to).toFixed(1)} ${c}`)); });
  if(bar){ const w=bar.style.width; bar.style.transition="none"; bar.style.width=(from*100)+"%"; void bar.offsetWidth; bar.style.transition=""; requestAnimationFrame(()=>bar.style.width=w); }
  const coarse=matchMedia("(pointer:coarse)").matches;
  if(!coarse) ticks.forEach((t,i)=>{ const on=t.classList.contains("on"); t.classList.remove("on"); setTimeout(()=>{ if(on) t.classList.add("on"); }, 120+i*14); });
  if(val){ const t0=performance.now(), dur=coarse?500:800; const step=now=>{ const k=Math.min(1,(now-t0)/dur); const e=1-Math.pow(1-k,3); const cur=fromVal+(target-fromVal)*e; val.textContent=sign+fmt(cur); if(k<1) requestAnimationFrame(step); }; requestAnimationFrame(step); }
}
function renderStart(){
  const v=document.getElementById("v-start");
  if(!S.loaded.settings||!S.loaded.expenses||!S.loaded.income){ v.innerHTML=`<div class="center"><h1>Hallo Varo</h1><div class="sub">Lade deine Daten …</div></div>`; return; }
  const A=analysis(S.month);
  const hour=new Date().getHours(); const greet=hour<11?"Guten Morgen":hour<18?"Hallo":"Guten Abend";
  const st=statusWord(A); const grp=budgetGroup;
  const rows=A.rows.filter(r=>r.kind===grp); const grpSpent=rows.reduce((a,r)=>a+r.spent,0), grpBud=rows.reduce((a,r)=>a+r.budget,0);
  const base=A.pending?A.ref:A.net; const used=base?Math.min(1,(A.totalSpent+A.invested)/base):0;
  const heroVal=A.pending?fmt(A.totalSpent):fmt(Math.abs(A.free));
  const heroLbl=A.pending?"Bisher ausgegeben":A.free<0?"Überzogen":"Bleibt auf dem Konto";
  const sq=A.net&&!A.pending?Math.round(A.saved/A.net*100):null;
  const top=[...A.rows].filter(r=>r.kind!=="save").sort((a,b)=>b.spent-a.spent)[0];
  v.innerHTML=`
  ${alertsBox()}
  <header class="pagehead"><div><div class="eyebrow">${new Date().toLocaleDateString("de-DE",{weekday:"long",day:"numeric",month:"long"})}</div><h1>${greet},<br>Varo</h1></div><div class="row" style="gap:8px;margin-left:auto"><button class="btn small" id="novaLink" type="button" title="Nova bekommt deine Zahlen nach jeder Änderung direkt (nur hier am PC)">${ls.get("nova_direkt")==="1"?"Nova ✓ live":"Nova verbinden"}</button>${S.downloads?`<button class="btn small ghost" id="toNova" type="button" title="Speichert eine Übersicht (ohne PIN) in deine Downloads – Nova liest sie selbst">An Nova geben</button>`:""}${monthNav()}</div></header>

  <div class="card hero">
    <div class="statusline"><div class="eyebrow">${heroLbl}</div><div class="badge" style="--h:${st.hue}"><span class="be">${st.e}</span><span>${st.w}</span></div></div>
    ${dial(A,used)}
    <div class="sub" style="text-align:center">${esc(st.t)}</div>
    <div class="blockbar"><i class="${A.free<0&&!A.pending?"bad":""}" style="width:${Math.round(used*100)}%"></i></div>
    <div class="kv">
      <div><div class="v">${A.pending?"–":fmt(A.net)}</div><div class="l">${A.pending?"Lohn offen":"Netto"}</div></div>
      <div><div class="v">${fmt(A.totalSpent)}</div><div class="l">Ausgaben</div></div>
      <div><div class="v ${A.pending?"":A.saved>=A.saveTarget?"good":"warn"}">${A.pending?"–":fmt(A.saved)}</div><div class="l">${A.invested?"Gespart+ETF":"Gespart"}</div></div>
    </div>
  </div>

  <div class="bento">
    <div class="tile"><div class="l">Sparquote</div><div class="v" style="color:${sq==null?"var(--muted)":sq>=24?"var(--good)":"var(--warn)"}">${sq==null?"–":sq+" %"}</div><div class="d">Ziel ${A.net?Math.round(A.saveTarget/Math.max(1,A.net)*100):24} % · ${fmt(A.saveTarget)}</div></div>
    <div class="tile"><div class="l">${A.isCur?"Monat":"Status"}</div><div class="v" ${A.isCur?"":"style=\"font-family:var(--display)\""}>${A.isCur?Math.round(A.prog*100)+" %":"Abgeschlossen"}</div><div class="d">${A.isCur?"vorbei · "+(new Date(+S.month.slice(0,4),+S.month.slice(5,7),0).getDate()-new Date().getDate())+" Tage übrig":"Monat abgeschlossen"}</div></div>
    <div class="tile"><div class="l">Größter Posten</div><div class="v" style="font-size:1rem;font-family:var(--display);font-weight:700;overflow-wrap:anywhere">${top&&top.spent?esc(top.name):"–"}</div><div class="d">${top&&top.spent?fmt(top.spent)+" · "+Math.round(top.pct*100)+" % des Budgets":"noch nichts"}</div></div>
    <div class="tile"><div class="l">${A.isCur&&!A.pending?"Hochrechnung":"Eingänge"}</div><div class="v" style="color:${A.isCur&&!A.pending?(A.projected>=A.saveTarget?"var(--good)":A.projected<0?"var(--bad)":"var(--warn)"):"var(--fg)"}">${A.isCur&&!A.pending?(A.prog<0.2?"ab 7.":fmt(Math.max(0,A.projected))):fmt(A.extra)}</div><div class="d">${A.isCur&&!A.pending?"bleibt bei diesem Tempo":"außer Lohn"}</div></div>
  </div>

  ${!A.isCur&&monthRating(A)?(()=>{const r=monthRating(A);const hue=["","var(--bad)","var(--warn)","var(--muted)","var(--accent-2)","var(--good)"][r.score];return `<section class="sec"><div class="sech">Monatsbilanz</div><div class="card" style="border-color:color-mix(in srgb,${hue} 45%,var(--line-2))"><div class="row" style="justify-content:space-between"><div style="font-family:var(--display);font-weight:600;font-size:1.2rem;color:${hue}">${r.grade}</div><span class="num" style="color:${hue};letter-spacing:2px">${"★".repeat(r.score)}<span style="opacity:.2">${"★".repeat(5-r.score)}</span></span></div><ul class="pts" style="margin-top:10px">${r.why.map(w=>`<li>${esc(w)}</li>`).join("")}</ul></div></section>`;})():""}

  <section class="sec"><div class="sech">Was jetzt zählt</div>
    <div class="card"><div class="advice">${A.advice.slice(0,4).map(a=>`<div class="a ${a.lvl}"><div class="k">${a.k}</div><div>${esc(a.t)}</div></div>`).join("")||`<div class="empty">Alles im Rahmen.</div>`}</div>
    ${S.sample?`<div style="margin-top:12px;display:grid;gap:8px"><button class="btn small" id="askAdvice" type="button">✦ Claude: ausführliche Einschätzung</button><div class="ai" id="adviceOut"></div></div>`:""}</div>
  </section>

  <section class="sec"><div class="sech">Budgets</div><div id="budgetBox">${budgetsHtml(A)}</div></section>

  <section class="sec"><div class="sech">Diagramme</div><div class="card chartcard" id="chartBox">${chartsHtml(A)}</div></section>`;
  bindBudgets(v,A); bindCharts(v,A);
  bindMonthNav(v);
  animateHero(v,A,used);
  const ab=v.querySelector("#askAdvice"); if(ab) ab.onclick=()=>askAdvice(A,ab,v.querySelector("#adviceOut"));
  const tn=v.querySelector("#toNova"); if(tn) tn.onclick=()=>giveToNova(tn);
  const nl=v.querySelector("#novaLink"); if(nl) nl.onclick=()=>{
    if(v.querySelector("#novaKeyBox")){ v.querySelector("#novaKeyBox").remove(); return; }
    const box=document.createElement("div"); box.id="novaKeyBox"; box.className="card"; box.style.display="grid"; box.style.gap="10px";
    box.innerHTML=`<h3>Nova direkt verbinden</h3><div class="sub">In Nova: Einstellungen → „Schlüssel kopieren (Brille & Finanz-Cockpit)“ klicken und hier einfügen. Dann bekommt Nova deine Zahlen nach jeder Änderung sofort – nur hier auf deinem PC, ohne PIN.</div><div class="row" style="flex-wrap:nowrap"><input id="novaKeyIn" type="password" autocomplete="off" placeholder="Nova-Schlüssel" value="${esc(novaKey())}"><button class="btn primary small" type="button" id="novaKeySave">Verbinden</button></div><div class="sub" id="novaKeyMsg"></div>`;
    v.querySelector(".pagehead").after(box);
    box.querySelector("#novaKeySave").onclick=async()=>{ ls.set("nova_key",box.querySelector("#novaKeyIn").value.trim()); const msg=box.querySelector("#novaKeyMsg"); msg.textContent="Teste …";
      const ok=await pushToNova(novaDaten()); msg.textContent=ok?"Verbunden – Nova ist jetzt immer auf dem aktuellen Stand.":"Nova hat nicht geantwortet. Läuft Nova (ab 0.51.1)? Sonst blockt der Browser die direkte Verbindung – dann bleibt es bei der Datei."; if(ok){ ls.set("nova_export_at",String(Date.now())); renderNovaState(); setTimeout(()=>box.remove(),2500);} };
  };
}
function novaDaten(){
  const {auth,...settings}=S.settings||{};
  const data={nova_finanzen:1,erstellt:new Date().toISOString(),settings:{cats:cats(),budgets:settings.budgets||{}},
    income:S.income.map(({image,deductions,...i})=>i),
    expenses:S.expenses.map(({image,src,...e})=>({...e,cat:catId(e.cat)})),
    trades:S.trades.map(({why,...t})=>t)};
  try{
    const mNow=new Date().toISOString().slice(0,7), A=analysis(mNow), st=statusWord(A);
    const base=A.pending?A.ref:A.net, used=base?Math.min(1,(A.totalSpent+A.invested)/base):0;
    const prevM=shiftMonth(mNow,-1), prev=prevM>=MONTH_MIN?monthRating(analysis(prevM)):null;
    const keepM=S.month; S.month=mNow; let flow="",vert=""; try{ flow=cashflowChart(); vert=donut(A.rows.filter(r=>r.kind!=="save")); } finally { S.month=keepM; }
    const css=[...document.querySelectorAll("style")].map(s=>s.textContent).find(t=>t.includes("--panel"))||"";
    data.auswertung={monat:mNow,status:{w:st.w,e:st.e,t:st.t},rat:A.advice.map(a=>({lvl:a.lvl,k:a.k,t:a.t})),vormonat:prev,
      zahlen:{netto:A.net,ausgaben:A.totalSpent,gespart:A.saved,investiert:A.invested,uebrig:A.free,hochrechnung:A.projected,sparziel:A.saveTarget,monat_fortschritt:A.prog,lohn_offen:A.pending},
      hinweise:(S.alerts?.items||[]).map(x=>({symbol:x.symbol,art:x.kind,text:x.text})),
      radar:S.briefing?{headline:S.briefing.headline||"",kontext:S.briefing.context||"",stand:S.briefing.updatedAt||"",items:(S.briefing.items||[]).map(i=>({name:i.name,risiko:i.risk,y1:i.y1,y5:i.y5,gruende:i.reasons||[],risiken:i.riskWhy||""}))}:null};
    data.ansicht={css,dial:dial(A,used),flow,verteilung:vert};
  }catch(e){ console.error(e); }
  return data;
}
async function giveToNova(btn,fertig){
  const data=fertig||novaDaten();
  if(await pushToNova(data)){ toast("Nova hat deine Zahlen – direkt"); ls.set("nova_export_at",String(Date.now())); renderNovaState(); return true; }
  btn.disabled=true; let ok=false;
  try{ await S.downloads.save({filename:"Nova-Finanzen.json",data:JSON.stringify(data)}); toast("Gespeichert – Nova holt es sich selbst"); ok=true; }
  catch(e){ toast(e?.code==="declined"?"Abgebrochen":e?.code==="rate_limited"?"Kurz warten, dann nochmal":"Speichern ging gerade nicht"); }
  btn.disabled=false; return ok;
}
async function askAdvice(A,btn,out){
  btn.disabled=true; out.textContent="Denke nach …";
  const data=A.rows.map(r=>`- ${r.name} (${KIND[r.kind]}): Budget ${fmt(r.budget)}, ausgegeben ${fmt(r.spent)}`).join("\n");
  const prompt=`Du bist ein nüchterner Haushalts-Coach. Varo (Deutsch, Du-Form, lebt in Südtirol) hat diesen Monat ${fmt(A.net)} netto. Monat zu ${Math.round(A.prog*100)} % vorbei. Kategorien:\n${data}\n\nGib in max. 8 kurzen Sätzen: 1) wo er jetzt weniger ausgeben sollte, 2) wo er sich etwas gönnen kann, 3) ein konkreter Spar-Tipp für die nächsten Wochen. Keine Anlage- oder Produktempfehlungen, keine Einleitung, keine Überschriften.`;
  try{ const {text}=await S.sample(prompt,{modelTier:"quick",onText:({text})=>{out.textContent=text;}}); out.textContent=text; }
  catch(e){ out.textContent = e.code==="not_granted"?"Du hast Claude für diese Seite nicht erlaubt.":(e.text||"Gerade nicht möglich – später nochmal."); }
  btn.disabled=false;
}

/* ----- Lohn ----- */
let pay={file:null,url:"",parsed:null};
function renderLohn(){
  const v=document.getElementById("v-lohn");
  const cur=new Date().toISOString().slice(0,7);
  v.innerHTML=`
  <header class="pagehead"><div><div class="eyebrow">Lohn</div><h1>Lohnzettel</h1></div></header>
  ${(()=>{const last=[...S.income].sort((a,b)=>b.month.localeCompare(a.month))[0]; if(!last) return ""; const prev=[...S.income].sort((a,b)=>b.month.localeCompare(a.month))[1]; const d=prev?last.net-prev.net:0; const avg=S.income.reduce((a,i)=>a+i.net,0)/S.income.length; return `<div class="card hero"><div class="statusline"><div class="eyebrow">Letzter Lohn · ${monthLabel(last.month)}</div>${prev?`<span class="pill ${d>=0?"good":"bad"}">${d>=0?"▲":"▼"} ${fmt(Math.abs(d))}</span>`:""}</div><div class="pnum">${fmt2(last.net)}</div><div class="sub">Ø der letzten ${S.income.length} Monate: ${fmt(avg)}</div><div class="blockbar"><i style="width:${Math.min(100,last.net/Math.max(...S.income.map(i=>i.net))*100)}%"></i></div></div>`;})()}
  <div class="grid" style="grid-template-columns:repeat(auto-fit,minmax(300px,1fr))">
    <div class="card"><h3>Neuen Lohnzettel erfassen</h3>
      <form class="form" id="payForm" style="margin-top:10px">
        <label class="drop" id="payDrop">${pay.url?`<img class="thumb" src="${pay.url}" alt="Lohnzettel">`:`<div>📷 Foto oder Screenshot vom Lohnzettel hier ablegen oder antippen</div><div class="sub">${S.sampleImg?"Claude liest Brutto, Netto und Abzüge aus":"Beträge trägst du unten ein"}</div>`}<input type="file" id="payFile" accept="image/*"></label>
        ${S.sampleImg&&pay.file?`<button class="btn" type="button" id="payScan">✦ Mit Claude auslesen</button><div class="ai" id="payScanOut"></div>`:""}
        <div class="cols">
          <div class="field"><label for="pm">Monat</label><input id="pm" type="month" value="${pay.parsed?.month||cur}" required></div>
          <div class="field"><label for="pn">Netto</label><input id="pn" type="number" step="0.01" inputmode="decimal" value="${pay.parsed?.net??""}" required></div>
        </div>
        ${pay.parsed?.deductions?.length?`<div class="deduct"><div class="eyebrow">Abzüge (ausgelesen)</div>${pay.parsed.deductions.map(d=>`<div><span>${esc(d.name)}</span><span class="num">${fmt2(d.amount)}</span></div>`).join("")}</div>`:""}
        <div class="row"><button class="btn primary" type="submit">Speichern</button><button class="btn ghost" type="button" id="payReset">Zurücksetzen</button></div>
      </form></div>
    <div class="card"><h3>Verlauf</h3>
      <div class="chartwrap" style="margin-top:10px">${incomeChart()}</div>
      <div class="list" style="margin-top:12px">${S.income.length?S.income.map(i=>`<div class="item"><span class="dot mtile" style="--i:${(+i.month.slice(5,7))%12}"><b>${new Date(+i.month.slice(0,4),+i.month.slice(5,7)-1,1).toLocaleDateString("de-DE",{month:"short"}).replace(".","").toUpperCase()}</b><small>${i.month.slice(2,4)}</small></span><div><div class="t">${monthLabel(i.month)}</div><div class="s">Netto${i.image?` · <a href="/_blob/${esc(i.image)}" target="_blank" rel="noopener">Bild</a>`:""}</div></div><div class="amt"><div class="num" style="font-weight:600">${fmt2(i.net)}</div><button class="btn small ghost danger" data-del="${i.id}" type="button">Löschen</button></div></div>`).join(""):`<div class="empty"><b>Noch kein Lohnzettel.</b><br>Lade links dein erstes Foto hoch oder trag das Netto ein.</div>`}</div></div>
  </div>`;
  const fileIn=v.querySelector("#payFile");
  fileIn.onchange=()=>{const f=fileIn.files[0]; if(!f)return; if(pay.url)URL.revokeObjectURL(pay.url); pay={file:f,url:URL.createObjectURL(f),parsed:null}; renderLohn();};
  const drop=v.querySelector("#payDrop"); drop.ondragover=e=>{e.preventDefault();}; drop.ondrop=e=>{e.preventDefault(); const f=e.dataTransfer.files[0]; if(f&&f.type.startsWith("image/")){ if(pay.url)URL.revokeObjectURL(pay.url); pay={file:f,url:URL.createObjectURL(f),parsed:null}; renderLohn(); }};
  v.querySelector("#payReset").onclick=()=>{if(pay.url)URL.revokeObjectURL(pay.url);pay={file:null,url:"",parsed:null};renderLohn();};
  const scan=v.querySelector("#payScan"); if(scan) scan.onclick=()=>scanPayslip(scan,v.querySelector("#payScanOut"));
  v.querySelector("#payForm").onsubmit=async e=>{
    e.preventDefault();
    const month=v.querySelector("#pm").value, gross=+(pay.parsed?.gross||0), net=+v.querySelector("#pn").value, note=String(pay.parsed?.note||"");
    let image=null;
    if(pay.file&&S.assets){ try{ const r=await S.assets.upload(pay.file); image=r.id; }catch(err){ toast("Bild konnte nicht gespeichert werden – Beträge werden trotzdem gesichert."); } }
    const existing=S.income.find(i=>i.month===month);
    const body={month,gross,net,note,image,deductions:pay.parsed?.deductions||[],createdAt:new Date().toISOString()};
    if(existing) await setDoc("income/"+existing.id,body); else await addDoc("income",body);
    if(pay.url)URL.revokeObjectURL(pay.url); pay={file:null,url:"",parsed:null}; renderLohn();
  };
  v.querySelectorAll("[data-del]").forEach(b=>b.onclick=()=>confirmDel(b,()=>delDoc("income/"+b.dataset.del)));
}
async function scanPayslip(btn,out){
  btn.disabled=true; out.textContent="Claude liest den Lohnzettel …";
  try{
    const r=await S.sample.json(`Das Bild ist ein Lohnzettel / Gehaltsabrechnung (Italien oder Deutschland, evtl. Südtirol, kann italienisch oder deutsch sein). Lies aus: Monat (YYYY-MM), Bruttolohn, Nettolohn (der Betrag, der ausgezahlt wird), und die wichtigsten Abzüge (Steuern, Sozialabgaben usw.). Antworte NUR mit JSON: {"month":"YYYY-MM","gross":number,"net":number,"deductions":[{"name":string,"amount":number}],"note":string}. Beträge als Zahlen in Euro ohne Tausenderpunkte. Unsicheres in "note" erwähnen.`,{images:pay.file,modelTier:"default"});
    pay.parsed={month:r.month||pay.parsed?.month,gross:+r.gross||0,net:+r.net||0,deductions:Array.isArray(r.deductions)?r.deductions.map(d=>({name:String(d.name||""),amount:+d.amount||0})):[],note:String(r.note||"")};
    toast("Ausgelesen – bitte prüfen"); renderLohn();
  }catch(e){ out.textContent = e.code==="not_granted"?"Du hast Claude für diese Seite nicht erlaubt.":"Konnte das Bild nicht auslesen – trag die Beträge bitte selbst ein."; btn.disabled=false; }
}
function incomeChart(){
  const rows=[...S.income].sort((a,b)=>a.month.localeCompare(b.month)).slice(-12);
  if(rows.length<2) return `<div class="sub">Ab zwei Lohnzetteln siehst du hier den Verlauf.</div>`;
  const W=460,H=150,pl=48,pr=12,pt=14,pb=28; const max=Math.max(...rows.map(r=>r.net))*1.1||1;
  const x=i=>pl+i/(rows.length-1)*(W-pl-pr), y=v=>pt+(1-v/max)*(H-pt-pb);
  const line=k=>rows.map((r,i)=>`${i?"L":"M"}${x(i).toFixed(1)} ${y(r[k]||0).toFixed(1)}`).join(" ");
  const ticks=[0,.5,1].map(f=>`<line x1="${pl}" x2="${W-pr}" y1="${y(max*f)}" y2="${y(max*f)}" stroke="var(--line)" stroke-width="1"/><text x="${pl-6}" y="${y(max*f)+4}" text-anchor="end">${fmt(max*f)}</text>`).join("");
  return `<svg class="ln" viewBox="0 0 ${W} ${H}" width="100%" role="img" aria-label="Lohnverlauf">${ticks}
    <path class="area" d="${line("net")} L${x(rows.length-1)} ${y(0)} L${x(0)} ${y(0)} Z" fill="var(--accent-2)" opacity=".14"/>
    <path class="line" d="${line("net")}" fill="none" stroke="var(--accent-2)" stroke-width="2.5" style="filter:drop-shadow(0 0 6px rgba(110,231,216,.5))"/>
    ${rows.map((r,i)=>`<circle cx="${x(i)}" cy="${y(r.net)}" r="3.5" fill="var(--accent-2)" style="animation-delay:${(0.2+i*0.12).toFixed(2)}s"/><text x="${x(i)}" y="${H-8}" text-anchor="middle">${r.month.slice(5)}/${r.month.slice(2,4)}</text>`).join("")}
  </svg><div class="legend"><span><i style="background:var(--accent-2)"></i>Netto</span></div>`;
}

/* ----- Ausgaben ----- */
let budgetEdit=false, addMode="photo";
function parseCsv(text){
  const lines=text.replace(/\r/g,"").split("\n").filter(l=>l.trim()); if(lines.length<2) return [];
  const sep=(lines[0].match(/;/g)||[]).length>=(lines[0].match(/,/g)||[]).length?";":",";
  const split=l=>{const out=[];let cur="",q=false;for(const ch of l){if(ch==='"'){q=!q;continue;}if(ch===sep&&!q){out.push(cur);cur="";}else cur+=ch;}out.push(cur);return out.map(x=>x.trim());};
  const head=split(lines[0]).map(h=>h.toLowerCase());
  const fi=re=>head.findIndex(h=>re.test(h));
  const iDate=fi(/datum|date|data|buchung|valuta/), iAmt=fi(/betrag|amount|importo|umsatz|wert/), iTxt=fi(/verwendung|beschreibung|text|description|descrizione|empf|zweck|buchungstext|name|causale|dettagli/);
  const rows=[];
  for(const l of lines.slice(1)){const c=split(l); if(c.length<2)continue;
    let amt=(c[iAmt>=0?iAmt:c.length-1]||"").replace(/[€\s]/g,""); if(/,\d{1,2}$/.test(amt)) amt=amt.replace(/\./g,"").replace(",","."); amt=parseFloat(amt); if(isNaN(amt)) continue;
    let d=c[iDate>=0?iDate:0]||""; const m=d.match(/(\d{1,2})[./-](\d{1,2})[./-](\d{2,4})/); if(m){let y=m[3].length===2?"20"+m[3]:m[3];d=`${y}-${m[2].padStart(2,"0")}-${m[1].padStart(2,"0")}`;} else {const m2=d.match(/(\d{4})-(\d{2})-(\d{2})/); d=m2?m2[0]:"";}
    const txt=(iTxt>=0?c[iTxt]:c.filter((x,i)=>i!==iAmt&&i!==iDate).join(" "))||"";
    const isIn=amt>0; const isSalary=isIn&&/emolument|stipend|gehalt|lohn|salar/i.test(txt);
    if(!isSalary) rows.push({date:d||new Date().toISOString().slice(0,10),amount:Math.abs(amt),note:txt.slice(0,80),type:isIn?"in":"out",cat:isIn?"einnahme":"sonstiges"});
  }
  return rows;
}
async function importCsv(file,out){
  out.innerHTML=`<div class="sub">Lese Datei …</div>`;
  let rows; try{ rows=parseCsv(await file.text()); }catch{ rows=[]; }
  if(!rows.length){ out.innerHTML=`<div class="sub" style="color:var(--bad)">Keine Abbuchungen erkannt. Die CSV braucht Spalten mit Datum, Betrag und Text (Minusbeträge = Ausgaben).</div>`; return; }
  rows=rows.slice(0,200);
  if(S.sample){ out.innerHTML=`<div class="sub">✦ Claude ordnet ${rows.length} Buchungen zu …</div>`;
    try{ const list=await S.sample.json(`Ordne jede Buchung einer Kategorie-ID zu. Kategorien: ${cats().map(c=>c.id+"="+c.name).join(", ")}. Zuordnungs-Regeln: Alles mit "Jean Vincent" → schulden (egal ob rein oder raus; bei Eingang type "in" und cat "schulden"). Fiverr, Twitch, Streaming-Equipment, OBS, Elgato, OpenAI/ChatGPT, Anthropic/Claude, Discord, Netflix, Spotify → abos (KI, Discord & Streaming). Sport, Kino, Bar-Abende, Hobby-Käufe → shopping (Shopping, Freizeit & Sport). Restaurants, Bars, Pizzerien, Supermärkte (Despar, Eurospar, Lidl, MPreis) → lebensmittel. Tankstellen, Zug, Bus, Parken → transport. Amazon, Zalando, Kleidung, Elektronik → shopping. Antworte NUR mit einem JSON-Array von IDs in derselben Reihenfolge wie die Buchungen.\nBuchungen:\n${rows.map((r,i)=>i+": "+r.note+" ("+r.amount+" €)").join("\n")}`,{modelTier:"quick"});
      if(Array.isArray(list)) rows.forEach((r,i)=>{ if(r.type!=="in"&&cats().find(c=>c.id===list[i])) r.cat=list[i]; }); }catch(e){ /* manual */ }
  }
  reviewRows(rows,out,"csv");
}
async function importImages(files,out){
  out.innerHTML=`<div class="sub">✦ Claude liest ${files.length>1?files.length+" Bilder":"das Bild"} … das dauert meist 10–30 Sekunden.</div>`;
  const catList=cats().map(c=>c.id+"="+c.name).join(", ");
  try{
    const res=await S.sample.json(`Die Bilder zeigen Kontobewegungen (italienischer oder deutscher Kontoauszug, Euro). Aufbau meist: links das Datum, dann Beschreibung, rechts zwei Spalten: "Dare" = Abgang/Ausgabe, "Avere" = Eingang. Lies JEDE Zeile aus und gib an, ob sie Dare (type "out") oder Avere (type "in") ist; "amount" immer positiv. WICHTIG: Den Lohn/Gehaltseingang NICHT aufnehmen – erkennbar an "Emolumenti", "Stipendio", "Gehalt", "Lohn", "Accredito stipendio" oder einem großen Avere-Betrag um den 27. des Monats; markiere solche Zeilen mit "salary":true. Alle anderen Avere-Eingänge (Rückerstattungen, Überweisungen von Personen, PayPal, Bonus usw.) aufnehmen mit type "in". Datum als YYYY-MM-DD; wenn nur Tag und Monat sichtbar sind, Jahr ${new Date().getFullYear()}; wenn der Monat als Überschrift steht, gilt er für die Zeilen darunter. Ausgaben einer Kategorie-ID zuordnen aus: ${catList}; Eingänge bekommen cat "einnahme", außer sie kommen von Jean Vincent (dann cat "schulden"). Zuordnungs-Regeln: Alles mit "Jean Vincent" → schulden (egal ob rein oder raus; bei Eingang type "in" und cat "schulden"). Fiverr, Twitch, Streaming-Equipment, OBS, Elgato, OpenAI/ChatGPT, Anthropic/Claude, Discord, Netflix, Spotify → abos (KI, Discord & Streaming). Sport, Kino, Bar-Abende, Hobby-Käufe → shopping (Shopping, Freizeit & Sport). Restaurants, Bars, Pizzerien, Supermärkte (Despar, Eurospar, Lidl, MPreis) → lebensmittel. Tankstellen, Zug, Bus, Parken → transport. Amazon, Zalando, Kleidung, Elektronik → shopping.  "note" = Empfänger/Beschreibung kurz. Antworte NUR mit JSON: [{"date":"YYYY-MM-DD","amount":12.34,"note":"…","type":"out|in","cat":"<id>","salary":false}]. Nichts erfinden; unleserliche Beträge weglassen.`,{images:files,modelTier:"default"});
    let rows=Array.isArray(res)?res:(res?.rows||res?.items||[]);
    const skipped=rows.filter(r=>r&&r.salary).length;
    rows=rows.filter(r=>r&&!r.salary&&+r.amount>0).map(r=>{const isIn=r.type==="in"||r.cat==="einnahme";const jv=/jean|vincent/i.test(String(r.note||""));return {date:/^\d{4}-\d{2}-\d{2}$/.test(r.date||"")?r.date:new Date().toISOString().slice(0,10),amount:Math.round(+r.amount*100)/100,note:String(r.note||"").slice(0,80),type:isIn?"in":"out",cat:jv?"schulden":isIn?"einnahme":(cats().find(c=>c.id===r.cat)?r.cat:"sonstiges")};});
    if(skipped) toast(skipped+" Lohn-Eingang übersprungen (kommt vom Lohnzettel)");
    if(!rows.length){ out.innerHTML=`<div class="sub" style="color:var(--bad)">Keine Abbuchungen erkannt. Bitte ein schärferes Bild, auf dem Datum und Beträge lesbar sind.</div>`; return; }
    reviewRows(rows.slice(0,200),out,"bild");
  }catch(e){ out.innerHTML=`<div class="sub" style="color:var(--bad)">${e.code==="not_granted"?"Du hast Claude für diese Seite nicht erlaubt.":e.code==="image_rejected"?"Bild zu groß oder falsches Format – bitte als JPG/PNG.":"Konnte das Bild gerade nicht auslesen – nochmal versuchen."}</div>`; }
}
function reviewRows(rows,out,src){
  const existing=new Set(S.expenses.map(e=>e.date+"|"+e.amount+"|"+(e.note||"").slice(0,30)));
  rows.forEach(r=>r.dup=existing.has(r.date+"|"+r.amount+"|"+r.note.slice(0,30)));
  out.innerHTML=`<div class="csvrows">${rows.map((r,i)=>`<div class="csvrow" style="${r.dup?"opacity:.45":""}"><span class="d num">${r.date.slice(8)}.${r.date.slice(5,7)}.</span><span style="min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap" title="${esc(r.note)}">${esc(r.note)}${r.dup?" (schon drin)":""}</span><select data-i="${i}">${cats().map(c=>`<option value="${c.id}" ${c.id===r.cat?"selected":""}>${esc(c.name)}</option>`).join("")}<option value="einnahme" ${r.type==="in"?"selected":""}>Eingang</option></select><span class="num" style="text-align:right;white-space:nowrap;display:inline-flex;align-items:center;gap:4px;justify-content:flex-end;${r.type==="in"?"color:var(--good)":""}">${r.type==="in"?"+":"−"}<input class="num" data-a="${i}" type="number" step="0.01" inputmode="decimal" value="${r.amount}" style="width:86px;padding:4px 6px;text-align:right"> <button class="btn small ghost danger" data-x="${i}" type="button" title="Weglassen">✕</button></span></div>`).join("")}</div>
    <div class="row" style="margin-top:10px"><button class="btn primary" id="csvSave" type="button">${rows.filter(r=>!r.dup).length} Buchungen übernehmen</button><button class="btn ghost" id="csvCancel" type="button">Abbrechen</button></div>`;
  out.querySelectorAll("select[data-i]").forEach(sel=>sel.onchange=()=>{const r=rows[+sel.dataset.i]; r.cat=sel.value; r.type=sel.value==="einnahme"?"in":"out"; sel.closest(".csvrow").querySelector(".num").style.color=r.type==="in"?"var(--good)":""; });
  out.querySelectorAll("input[data-a]").forEach(inp=>inp.onchange=()=>{const v=Math.round((+inp.value||0)*100)/100; if(v>0) rows[+inp.dataset.a].amount=v; else inp.value=rows[+inp.dataset.a].amount;});
  out.querySelectorAll("[data-x]").forEach(b=>b.onclick=()=>{rows[+b.dataset.x].dup=true;b.closest(".csvrow").style.opacity=.3;b.disabled=true;out.querySelector("#csvSave").textContent=rows.filter(r=>!r.dup).length+" Buchungen übernehmen";});
  out.querySelector("#csvCancel").onclick=()=>{out.innerHTML="";};
  out.querySelector("#csvSave").onclick=async()=>{ const btn=out.querySelector("#csvSave"); btn.disabled=true; let n=0;
    for(const r of rows){ if(r.dup) continue; try{ await S.db.collection("expenses").add({amount:r.amount,date:r.date,cat:r.cat,type:r.type||"out",note:r.note,createdAt:new Date().toISOString(),src}); n++; }catch(e){ writeFailed(e); break; } }
    toast(n+" Buchungen gespeichert"); out.innerHTML=""; };
}
function renderAusgaben(){
  const v=document.getElementById("v-ausgaben");
  const A=analysis(S.month); const today=new Date().toISOString().slice(0,10);
  const list=S.expenses.filter(e=>(e.date||"").slice(0,7)===S.month);
  v.innerHTML=`
  <header class="pagehead"><div><div class="eyebrow">Bewegungen</div><h1>${monthLabel(S.month)}</h1></div>${monthNav()}</header>
  <div class="grid" style="grid-template-columns:repeat(auto-fit,minmax(300px,1fr))">
    <div class="card"><label class="btn small" style="margin-bottom:12px;width:100%" title="Was du Nova per Stimme gesagt hast (Datei „Nova-Ausgaben.json“ in Downloads)">🎙 Von Nova übernehmen<input type="file" id="novaIn" accept=".json,application/json" hidden></label><div id="novaOut"></div><div class="seg" role="tablist" style="grid-template-columns:1fr 1fr"><button type="button" class="${addMode==="manual"?"on":""}" data-mode="manual">Händisch</button><button type="button" class="${addMode==="photo"?"on":""}" data-mode="photo">📷 Foto</button></div>
      <div id="photoPane" ${addMode==="photo"?"":"hidden"} style="margin-top:12px;display:grid;gap:10px">
        <label class="drop"><span class="big-ic">📷</span><b>Kontobewegungen fotografieren</b><span class="sub">Screenshot oder Foto der Bank-App · mehrere auf einmal möglich</span><input type="file" id="imgFiles" accept="image/*" multiple ${S.sampleImg?"":"disabled"}></label>
        ${S.sampleImg?`<div class="sub">Claude liest Datum, Betrag und Empfänger aus, ordnet Kategorien zu und überspringt deinen Lohn. Du prüfst und übernimmst.</div>`:`<div class="sub" style="color:var(--warn)">Bild-Auslesen ist in dieser Ansicht nicht verfügbar – öffne die App über ihren Link.</div>`}
        <div id="csvOut"></div>
      </div>
      <form class="form" id="expForm" ${addMode==="manual"?"":"hidden"} style="margin-top:12px">
        <div class="field"><label for="et">Art</label><select id="et"><option value="out">Ausgabe (Dare)</option><option value="in">Eingang (Avere)</option></select></div>
        <div class="cols">
          <div class="field"><label for="ea">Betrag</label><input id="ea" type="number" step="0.01" inputmode="decimal" required placeholder="0,00"></div>
          <div class="field"><label for="ed">Datum</label><input id="ed" type="date" value="${today}" required></div>
        </div>
        <div class="field"><label for="ec">Kategorie</label><select id="ec">${cats().map(c=>`<option value="${c.id}">${esc(c.name)}</option>`).join("")}<option value="einnahme">Sonstige Einnahme</option></select></div>
        <div class="field"><label for="en">Wofür</label><input id="en" placeholder="z. B. Despar, Tanken, Netflix …"></div>
        <button class="btn primary" type="submit">Hinzufügen</button>
      </form></div>
    <div class="card"><div class="row" style="justify-content:space-between"><h3>Budgets</h3><button class="btn small ghost" id="budgetToggle" type="button">${budgetEdit?"Fertig":"Bearbeiten"}</button></div>
      <div class="sub">Netto-Basis: ${fmt(A.net)}. Leer = automatisch (Prozent vom Netto).</div>
      <div style="margin-top:8px">${A.rows.map((r,i)=>`<div class="catline"><div class="l"><b><i class="cdot" style="background:${r.color};color:${r.color};animation-delay:${(i*0.2).toFixed(1)}s"></i>${esc(r.name)}</b>
        ${budgetEdit?`<input class="num" style="width:120px;padding:6px 8px" type="number" inputmode="numeric" data-bud="${r.id}" value="${(S.settings?.budgets||{})[r.id]??""}" placeholder="${Math.round(A.net*r.pct/100)}">`:(r.left<0?`<span class="num" style="color:var(--bad)">−${fmt(-r.left)} drüber <span style="color:var(--muted)">/ ${fmt(r.budget)}</span></span>`:`<span class="num">${fmt(r.left)} frei <span style="color:var(--muted)">/ ${fmt(r.budget)}</span></span>`)}</div>
        <div class="bar"><i class="${r.kind==="save"?"":r.state}" style="width:${Math.min(100,r.pct*100)}%;${r.kind==="save"?"background:var(--good)":""}"></i></div></div>`).join("")}</div>
      ${budgetEdit?`<button class="btn primary" style="margin-top:12px" id="budgetSave" type="button">Budgets speichern</button>`:""}</div>
  </div>
  <div class="card"><h3>Einträge · ${list.length}</h3>
    <div class="list" style="margin-top:10px">${list.length?list.map(e=>{const isIn=e.type==="in"||e.cat==="einnahme";const c=isIn?{name:e.cat==="schulden"?"Eingang · Schulden":"Eingang",color:"var(--good)"}:(cats().find(x=>x.id===catId(e.cat))||{name:e.cat,color:"var(--muted)"});return `<div class="item"><span class="dot" style="background:color-mix(in srgb,${c.color} 22%,transparent);color:${c.color};font-weight:700;font-size:.8rem">${isIn?"+":esc((c.name||"?")[0])}</span><div><div class="t">${esc(e.note||c.name)}</div><div class="s">${new Date(e.date).toLocaleDateString("de-DE",{day:"2-digit",month:"2-digit"})} · ${esc(c.name)}</div></div><div class="amt"><div class="num" style="font-weight:600;${isIn?"color:var(--good)":""}">${isIn?"+":"−"}${fmt2(e.amount)}</div><div class="row" style="gap:4px;justify-content:flex-end"><button class="btn small ghost" data-edit="${e.id}" type="button">Ändern</button><button class="btn small ghost danger" data-del="${e.id}" type="button">Löschen</button></div></div></div>`;}).join(""):`<div class="empty"><b>Noch nichts eingetragen.</b><br>Jede Ausgabe, die du einträgst, landet sofort in der Übersicht.</div>`}</div></div>`;
  bindMonthNav(v);
  const et=v.querySelector("#et"), ec=v.querySelector("#ec"); et.onchange=()=>{ if(et.value==="in") ec.value="einnahme"; else if(ec.value==="einnahme") ec.value=cats()[0].id; };
  v.querySelector("#expForm").onsubmit=async e=>{e.preventDefault(); const amount=+v.querySelector("#ea").value; if(!(amount>0))return; const isIn=et.value==="in"; await addDoc("expenses",{amount,date:v.querySelector("#ed").value,cat:isIn?"einnahme":ec.value,type:isIn?"in":"out",note:v.querySelector("#en").value.trim(),createdAt:new Date().toISOString()}); v.querySelector("#ea").value="";v.querySelector("#en").value="";v.querySelector("#ea").focus();};
  v.querySelectorAll("[data-mode]").forEach(b=>b.onclick=()=>{addMode=b.dataset.mode;renderAusgaben();});
  const novaIn=v.querySelector("#novaIn"); if(novaIn) novaIn.onchange=async e=>{const f=e.target.files[0]; if(!f) return; const out=v.querySelector("#novaOut");
    try{ const j=JSON.parse(await f.text()); const ids=new Set(cats().map(c=>c.id));
      const rows=(Array.isArray(j?.eintraege)?j.eintraege:[]).slice(0,200).map(r=>{const isIn=r.type==="in"; const amount=Math.round(Math.abs(+r.amount||0)*100)/100; return {date:/^\d{4}-\d{2}-\d{2}$/.test(r.date||"")?r.date:new Date().toISOString().slice(0,10),amount,cat:isIn?"einnahme":(ids.has(r.cat)?r.cat:"sonstiges"),type:isIn?"in":"out",note:String(r.note||"").slice(0,80)};}).filter(r=>r.amount>0);
      if(!rows.length){ out.innerHTML=`<div class="sub">In der Datei steht nichts Neues von Nova.</div>`; return; }
      reviewRows(rows,out,"nova");
    }catch{ out.innerHTML=`<div class="sub" style="color:var(--bad)">Das ist keine Nova-Datei (Nova-Ausgaben.json).</div>`; }
    e.target.value=""; };
  const imgIn=v.querySelector("#imgFiles"); if(imgIn) imgIn.onchange=e=>{const fs=[...e.target.files].slice(0,5); if(fs.length) importImages(fs,v.querySelector("#csvOut"));};
  v.querySelector("#budgetToggle").onclick=()=>{budgetEdit=!budgetEdit;renderAusgaben();};
  const bs=v.querySelector("#budgetSave"); if(bs) bs.onclick=async()=>{const b={}; v.querySelectorAll("[data-bud]").forEach(i=>{if(i.value!=="")b[i.dataset.bud]=+i.value;}); budgetEdit=false; await saveSettings({...S.settings,budgets:b}); toast("Budgets gespeichert");};
  v.querySelectorAll("[data-del]").forEach(b=>b.onclick=()=>confirmDel(b,()=>delDoc("expenses/"+b.dataset.del)));
  v.querySelectorAll("[data-edit]").forEach(b=>b.onclick=()=>{const e=S.expenses.find(x=>x.id===b.dataset.edit); const item=b.closest(".item"); const isIn=e.type==="in"||e.cat==="einnahme";
    item.innerHTML=`<form class="form" style="grid-column:1/-1;gap:8px"><div class="cols"><div class="field"><label>Betrag</label><input class="num" name="a" type="number" step="0.01" inputmode="decimal" value="${e.amount}"></div><div class="field"><label>Datum</label><input name="d" type="date" value="${e.date}"></div><div class="field"><label>Kategorie</label><select name="c">${cats().map(c=>`<option value="${c.id}" ${c.id===catId(e.cat)?"selected":""}>${esc(c.name)}</option>`).join("")}<option value="einnahme" ${isIn?"selected":""}>Eingang</option></select></div></div><div class="field"><label>Wofür</label><input name="n" value="${esc(e.note||"")}"></div><div class="row"><button class="btn primary small" type="submit">Speichern</button><button class="btn ghost small" type="button" data-cancel>Abbrechen</button></div></form>`;
    item.querySelector("[data-cancel]").onclick=()=>renderAusgaben();
    item.querySelector("form").onsubmit=async ev=>{ev.preventDefault(); const f=ev.target; const cat=f.c.value; const {id,...rest}=e; await setDoc("expenses/"+id,{...rest,amount:+f.a.value,date:f.d.value,cat,type:cat==="einnahme"?"in":"out",note:f.n.value.trim(),updatedAt:new Date().toISOString()});};
  });
}
function confirmDel(btn,fn){
  const wrap=document.createElement("span"); wrap.className="confirm"; wrap.innerHTML=`Wirklich löschen? <button class="btn small danger" type="button">Ja</button><button class="btn small ghost" type="button">Nein</button>`;
  btn.replaceWith(wrap); wrap.children[0].onclick=fn; wrap.children[1].onclick=()=>wrap.replaceWith(btn);
}

/* ----- Trades ----- */
let tradeForm=false, prefill=null, formKind="plan", posOpen=null; const PY={years:10};
function posDetail(t){
  const inv=posInvested(t),val=posValue(t),p=val-inv; const plan=t.kind==="plan";
  const it={name:t.symbol,avgReturn:t.avgReturn||7,drawdown:t.drawdown||30,y1:t.y1,y5:t.y5};
  const sv=R.monthly,sy=R.years; R.monthly=t.monthly||0; R.years=PY.years; const chart=projectionFrom(val,R.monthly,R.years,(t.avgReturn||7)/100,t.drawdown||30); R.monthly=sv; R.years=sy;
  return `<div class="meta" style="margin-top:4px"><div><small>Eingezahlt</small><span class="num">${fmt2(inv)}</span></div><div><small>Wert</small><span class="num">${fmt2(val)}</span></div><div><small>Gewinn</small><span class="num" style="color:${p>=0?"var(--good)":"var(--bad)"}">${p>=0?"+":"−"}${fmt2(Math.abs(p))}</span></div>${plan&&t.entry?`<div><small>Einkauf Ø</small><span class="num">${fmt2(t.entry)}</span></div>`:""}${plan&&t.price?`<div><small>Marktpreis</small><span class="num">${fmt2(t.price)}</span></div>`:""}${t.y1!=null?`<div><small>1 Jahr</small><span class="num" style="color:${t.y1>=0?"var(--good)":"var(--bad)"}">${t.y1>0?"+":""}${t.y1} %</span></div>`:""}</div>
    <div class="row" style="justify-content:space-between;margin-top:12px"><div class="eyebrow">Hochrechnung${t.monthly?` · ${fmt(t.monthly)}/Monat weiter`:""}</div><div class="seg" style="grid-template-columns:repeat(4,1fr);padding:3px;max-width:220px">${[3,5,10,20].map(y=>`<button type="button" class="${PY.years===y?"on":""}" data-py="${y}" style="padding:6px 4px;font-size:.7rem">${y} J.</button>`).join("")}</div></div>
    <div class="chartwrap" style="margin-top:8px">${chart}</div>
    ${t.currentNote?`<div class="sub" style="margin-top:6px">Wert: ${esc(t.currentNote)}</div>`:""}
    <div class="row" style="margin-top:10px"><input class="num" style="width:150px" type="number" step="0.01" inputmode="decimal" placeholder="Depotwert jetzt €" data-cur="${t.id}"><button class="btn small" data-upd="${t.id}" type="button">Wert setzen</button><button class="btn small ghost" data-close="${t.id}" type="button">Verkauft</button><button class="btn small ghost danger" data-del="${t.id}" type="button">Löschen</button></div>`;
}
function projectionFrom(start,monthly,years,rate,dd){
  const run=r=>{let v=start;const o=[v];for(let y=1;y<=years;y++){for(let m=0;m<12;m++)v=v*(1+r/12)+monthly;o.push(v);}return o;};
  const mid=run(rate), lo=run(Math.max(0,rate-0.04)), hi=run(rate+0.03); const paid=mid.map((_,i)=>start+monthly*12*i); const crash=mid.map(v=>v*(1-dd/100));
  const W=460,H=190,pl=64,pr=14,pt=14,pb=26; const max=Math.max(...hi)*1.05||1;
  const x=i=>pl+i/years*(W-pl-pr), y=v=>pt+(1-v/max)*(H-pt-pb);
  const line=a=>a.map((v,i)=>`${i?"L":"M"}${x(i).toFixed(1)} ${y(v).toFixed(1)}`).join(" ");
  const ticks=[0,.5,1].map(f=>`<line x1="${pl}" x2="${W-pr}" y1="${y(max*f)}" y2="${y(max*f)}" stroke="var(--line)"/><text x="${pl-6}" y="${y(max*f)+4}" text-anchor="end">${fmt(max*f)}</text>`).join("");
  return `<svg class="ln" viewBox="0 0 ${W} ${H}" width="100%" style="min-width:320px" role="img" aria-label="Hochrechnung">${ticks}
    <text x="${x(years)}" y="${H-8}" text-anchor="end">${years} Jahre</text><text x="${x(0)}" y="${H-8}">heute</text>
    <path class="area" d="${line(hi)} ${lo.slice().reverse().map((v,i)=>`L${x(years-i).toFixed(1)} ${y(v).toFixed(1)}`).join(" ")} Z" fill="var(--accent-2)" opacity=".10"/>
    <path d="${line(crash)}" fill="none" stroke="var(--bad)" stroke-width="1.5" stroke-dasharray="3 4"/>
    <path d="${line(paid)}" fill="none" stroke="var(--muted)" stroke-width="1.5" stroke-dasharray="4 3"/>
    <path class="line" d="${line(mid)}" fill="none" stroke="var(--accent-2)" stroke-width="2.5"/>
    <circle cx="${x(years)}" cy="${y(mid[years])}" r="4" fill="var(--accent-2)" style="animation-delay:1.2s"/>
  </svg>
  <div class="legend"><span><i style="background:var(--accent-2)"></i>Mittel (${(rate*100).toFixed(0)} % p. a.): <b class="num">${fmt(mid[years])}</b></span><span><i style="background:var(--muted)"></i>Eingezahlt ${fmt(paid[years])}</span><span><i style="background:var(--bad)"></i>Nach Crash (−${dd} %): ${fmt(crash[years])}</span></div>
  <div class="sub" style="margin-top:6px">Spanne ${fmt(lo[years])} – ${fmt(hi[years])}. Rechenmodell aus historischen Durchschnitten – keine Vorhersage, keine Wahrscheinlichkeit.</div>`;
}
const P={start:null,monthly:null,years:10,rate:7};
const R={open:null,monthly:50,years:10};
const RISK={niedrig:"good",mittel:"warn",hoch:"bad"};
function alertsBox(){
  const a=S.alerts; if(!a||!a.items?.length) return "";
  return `<div class="alertbox"><div class="row" style="justify-content:space-between"><h3 style="color:var(--warn)">Hinweise zu deinen Positionen</h3><span class="sub">${new Date(a.updatedAt).toLocaleString("de-DE",{day:"2-digit",month:"2-digit",hour:"2-digit",minute:"2-digit"})}</span></div>
    ${a.items.map(x=>`<div class="al"><span class="pill ${x.kind==="stop"?"bad":x.kind==="ziel"?"good":"warn"}">${esc(x.kind==="stop"?"Stop":x.kind==="ziel"?"Ziel":"News")}</span><div><b>${esc(x.symbol)}</b> – ${esc(x.text)}</div></div>`).join("")}</div>`;
}
function radarProjection(it){
  const rate=Math.max(0,Math.min(15,+it.avgReturn||6))/100, years=R.years, monthly=R.monthly;
  const run=r=>{let v=0;const o=[0];for(let y=1;y<=years;y++){for(let m=0;m<12;m++)v=v*(1+r/12)+monthly;o.push(v);}return o;};
  const mid=run(rate), lo=run(Math.max(0,rate-0.04)), hi=run(rate+0.03); const paid=mid.map((_,i)=>monthly*12*i);
  const dd=+it.drawdown||30; const crash=mid.map(v=>v*(1-dd/100));
  const W=460,H=190,pl=64,pr=14,pt=14,pb=26; const max=Math.max(...hi)*1.05||1;
  const x=i=>pl+i/years*(W-pl-pr), y=v=>pt+(1-v/max)*(H-pt-pb);
  const line=a=>a.map((v,i)=>`${i?"L":"M"}${x(i).toFixed(1)} ${y(v).toFixed(1)}`).join(" ");
  const ticks=[0,.5,1].map(f=>`<line x1="${pl}" x2="${W-pr}" y1="${y(max*f)}" y2="${y(max*f)}" stroke="var(--line)"/><text x="${pl-6}" y="${y(max*f)+4}" text-anchor="end">${fmt(max*f)}</text>`).join("");
  return `<svg class="ln" viewBox="0 0 ${W} ${H}" width="100%" style="min-width:320px" role="img" aria-label="Hochrechnung ${esc(it.name)}">${ticks}
    <text x="${x(years)}" y="${H-8}" text-anchor="end">${years} Jahre</text><text x="${x(0)}" y="${H-8}">heute</text>
    <path d="${line(hi)} ${lo.slice().reverse().map((v,i)=>`L${x(years-i).toFixed(1)} ${y(v).toFixed(1)}`).join(" ")} Z" fill="var(--accent-2)" opacity=".10"/>
    <path d="${line(crash)}" fill="none" stroke="var(--bad)" stroke-width="1.5" stroke-dasharray="3 4"/>
    <path d="${line(paid)}" fill="none" stroke="var(--muted)" stroke-width="1.5" stroke-dasharray="4 3"/>
    <path class="line" d="${line(mid)}" fill="none" stroke="var(--accent-2)" stroke-width="2.5" style="filter:drop-shadow(0 0 6px rgba(110,231,216,.5))"/>
    <circle cx="${x(years)}" cy="${y(mid[years])}" r="4" fill="var(--accent-2)" style="animation-delay:1.2s"/>
  </svg>
  <div class="legend"><span><i style="background:var(--accent-2)"></i>Mittleres Szenario (${(rate*100).toFixed(1)} % p. a.): <b class="num">${fmt(mid[years])}</b></span><span><i style="background:var(--muted)"></i>Eingezahlt ${fmt(paid[years])}</span><span><i style="background:var(--bad)"></i>Nach einem Crash wie früher (−${dd} %): ${fmt(crash[years])}</span></div>
  <div class="sub" style="margin-top:6px">Spanne ${fmt(lo[years])} – ${fmt(hi[years])}. Das ist ein Rechenmodell aus historischen Durchschnitten, keine Vorhersage – niemand kann dir dafür eine Wahrscheinlichkeit nennen.</div>`;
}
function radarPanel(it){
  const open=R.open===it.id; const risk=RISK[it.risk]||"neutral";
  const stopPct=Math.min(15,Math.max(8,Math.round((+it.drawdown||30)/3))), tgtPct=Math.round(stopPct*2);
  const fit=it.horizon||(it.risk==="hoch"?"Kurzfristig · Monate":it.type==="ETC"?"Beimischung · 5+ Jahre":"Sparplan · 10+ Jahre");
  return `<div class="rp ${it.focus?"focus":""} ${open?"open":""}" data-rp="${esc(it.id)}">
    <div class="fit">${esc(fit)}</div>
    <div class="nm">${esc(it.name)}</div>
    <div class="row" style="justify-content:space-between;align-items:flex-end;gap:8px">
      <div class="big1" style="color:${(it.y5??it.y1??0)>=0?"var(--good)":"var(--bad)"}">${it.y5!=null?(it.y5>0?"+":"")+it.y5+" %":it.y1!=null?(it.y1>0?"+":"")+it.y1+" %":"–"}<small>${it.y5!=null?"p. a. · 5 J.":"1 Jahr"}</small></div>
      <div style="text-align:right"><div class="riskm ${esc(it.risk||"")}">${[1,2,3].map(n=>`<i class="${n<=({niedrig:1,mittel:2,hoch:3}[it.risk]||0)?"on":""}"></i>`).join("")}</div><div class="sub" style="font-size:.66rem;text-transform:uppercase;letter-spacing:.1em">Risiko ${esc(it.risk||"?")}</div></div>
    </div>
    <div class="kv" style="margin:0">${it.y1!=null?`<span>1 Jahr <b>${it.y1>0?"+":""}${it.y1} %</b></span>`:""}${it.drawdown?`<span>Max. Rückgang <b>−${it.drawdown} %</b></span>`:""}</div>
    ${open?`<div class="detail">
      <div><div class="eyebrow" style="margin-bottom:6px">Darum im Fokus</div><ul class="pts">${(it.reasons||[]).map(r=>`<li>${esc(r)}</li>`).join("")}</ul></div>
      <div><div class="eyebrow" style="margin-bottom:6px">Was schiefgehen kann</div><ul class="pts risk">${String(it.riskWhy||"").split(/(?<=[.!?])\s+/).filter(Boolean).map(r=>`<li>${esc(r)}</li>`).join("")}</ul></div>
      <div class="cols"><div class="field"><label for="rM">Monatlich €</label><input id="rM" class="num" type="number" inputmode="numeric" value="${R.monthly}"></div><div class="field"><label for="rY">Jahre</label><input id="rY" class="num" type="number" inputmode="numeric" min="1" max="40" value="${R.years}"></div></div>
      <div class="chartwrap">${radarProjection(it)}</div>
      <div class="sub">Ausstieg: ${fit.startsWith("Kurz")?`Stop bei <b class="num">−${stopPct} %</b>, Ziel bei <b class="num">+${tgtPct} %</b> – wird beim Eintragen aus deinem Kaufkurs berechnet.`:"Beim Sparplan kein Stop – Rückgänge aussitzen oder nachkaufen. Ausstieg nur, wenn du das Geld brauchst."}</div>
      ${it.sources?.length?`<div class="sub">Quellen: ${it.sources.map(sr=>`<a href="${esc(sr.url)}" target="_blank" rel="noopener">${esc(sr.title)}</a>`).join(" · ")}</div>`:""}
      <div class="row"><button class="btn primary" data-prep="${esc(it.id)}" type="button">Einsteigen</button><button class="btn" data-rhide="${esc(it.id)}" type="button">Nicht einsteigen</button><button class="btn ghost" data-rclose="1" type="button">Zu</button></div>
      <div class="sub">„Einsteigen" = Trade hier vorbereiten → in Trade Republic kaufen → hier speichern. Dann bist du drin und bekommst Hinweise.</div>
    </div>`:`<div class="sub">Antippen: Darum, Risiko & Prognose</div>`}
  </div>`;
}
function radarCard(){
  const b=S.briefing;
  if(!b) return `<div class="card"><h3>Markt-Radar</h3><div class="empty" style="margin-top:10px"><b>Noch kein Briefing.</b><br>Jeden Morgen um 7:30 schaut Claude Nachrichten und Märkte durch und schreibt hier rein, was gerade im Fokus steht – mit Gründen und Risiko.</div></div>`;
  const hidden=S.settings?.radarHidden||[]; const items=[...(b.items||[])].filter(i=>!hidden.includes(i.id)).sort((a,c)=>(c.focus?1:0)-(a.focus?1:0));
  return `<div class="card"><div class="row" style="justify-content:space-between"><h3>Markt-Radar</h3><span class="sub">Stand ${new Date(b.updatedAt).toLocaleString("de-DE",{day:"2-digit",month:"2-digit",hour:"2-digit",minute:"2-digit"})}</span></div>
    ${b.headline?`<div style="font-weight:700;margin-top:6px">${esc(b.headline)}</div>`:""}${b.context?`<div class="sub" style="margin-bottom:12px">${esc(b.context)}</div>`:""}
    <div class="radar">${items.map(radarPanel).join("")}</div>
    <div class="sub" style="margin-top:12px">Das ist Information, keine Anlageberatung: Gründe und Risiken, damit du selbst entscheiden kannst. Vergangene Renditen sagen nichts Sicheres über die Zukunft.</div></div>`;
}
function watch(){ return S.settings?.watch||[]; }
function investBudget(){ const b=budgets(S.month).find(c=>c.id==="invest"); return b?b.budget:0; }
function projectionChart(){
  const start=P.start??0, monthly=P.monthly??investBudget(), years=P.years, r=P.rate/100;
  const run=rate=>{let v=start;const out=[v];for(let y=1;y<=years;y++){for(let m=0;m<12;m++){v=v*(1+rate/12)+monthly;}out.push(v);}return out;};
  const paid=Array.from({length:years+1},(_,y)=>start+monthly*12*y);
  const lo=run(Math.max(0,r-0.03)),mid=run(r),hi=run(r+0.03);
  const W=460,H=190,pl=64,pr=14,pt=14,pb=26; const max=Math.max(...hi)*1.05||1;
  const x=i=>pl+i/years*(W-pl-pr), y=v=>pt+(1-v/max)*(H-pt-pb);
  const line=a=>a.map((v,i)=>`${i?"L":"M"}${x(i).toFixed(1)} ${y(v).toFixed(1)}`).join(" ");
  const ticks=[0,.25,.5,.75,1].map(f=>`<line x1="${pl}" x2="${W-pr}" y1="${y(max*f)}" y2="${y(max*f)}" stroke="var(--line)"/><text x="${pl-6}" y="${y(max*f)+4}" text-anchor="end">${fmt(max*f)}</text>`).join("");
  const xt=[0,Math.round(years/2),years].map(yr=>`<text x="${x(yr)}" y="${H-8}" text-anchor="middle">${yr} J.</text>`).join("");
  return `<svg class="ln" viewBox="0 0 ${W} ${H}" width="100%" style="min-width:320px" role="img" aria-label="Hochrechnung">${ticks}${xt}
    <path d="${line(hi)} L${x(years)} ${y(lo[years])} ${lo.slice().reverse().map((v,i)=>`L${x(years-i).toFixed(1)} ${y(v).toFixed(1)}`).join(" ")} Z" fill="var(--accent-2)" opacity=".10"/>
    <path d="${line(paid)}" fill="none" stroke="var(--muted)" stroke-width="1.5" stroke-dasharray="4 3"/>
    <path class="line" d="${line(mid)}" fill="none" stroke="var(--accent-2)" stroke-width="2.5" style="filter:drop-shadow(0 0 6px rgba(110,231,216,.5))"/>
    <circle cx="${x(years)}" cy="${y(mid[years])}" r="4" fill="var(--accent-2)" style="animation-delay:1.2s"/>
  </svg>
  <div class="grid" style="grid-template-columns:repeat(3,1fr);gap:8px;margin-top:8px">
    <div><div class="eyebrow">Eingezahlt</div><div class="num" style="font-weight:600">${fmt(paid[years])}</div></div>
    <div><div class="eyebrow">Bei ${P.rate} % p. a.</div><div class="num" style="font-weight:600;color:var(--accent-2)">${fmt(mid[years])}</div></div>
    <div><div class="eyebrow">Spanne</div><div class="num" style="font-size:.85rem">${fmt(lo[years])} – ${fmt(hi[years])}</div></div>
  </div>`;
}
function tradeChart(t){
  const entry=+t.entry, target=+t.target||entry*1.2, stop=+t.stop||entry*0.9, cur=t.current!=null?+t.current:entry, exit=t.exit!=null?+t.exit:null;
  const lo=Math.min(stop,entry,cur,exit??entry)*0.97, hi=Math.max(target,entry,cur,exit??entry)*1.03;
  const W=460,H=170,pl=62,pr=14,pt=12,pb=24; const y=v=>pt+(1-(v-lo)/(hi-lo))*(H-pt-pb);
  const x0=pl,x1=W-pr; const xe=pl+(x1-pl)*0.18, xc=pl+(x1-pl)*0.72;
  const last=exit??cur; const col=last>=entry?"var(--good)":"var(--bad)";
  const pts=[[xe,entry],[pl+(x1-pl)*0.3,entry*0.995+(last-entry)*0.15],[pl+(x1-pl)*0.45,entry+(last-entry)*0.35],[pl+(x1-pl)*0.58,entry+(last-entry)*0.8],[xc,last]];
  const path=pts.map((p,i)=>`${i?"L":"M"}${p[0].toFixed(1)} ${y(p[1]).toFixed(1)}`).join(" ");
  const proj=exit==null?`<path d="M${xc} ${y(last)} L${x1} ${y(target)}" stroke="var(--good)" stroke-dasharray="4 4" fill="none" stroke-width="1.5"/><path d="M${xc} ${y(last)} L${x1} ${y(stop)}" stroke="var(--bad)" stroke-dasharray="4 4" fill="none" stroke-width="1.5"/>`:"";
  const lbl=(v,txt,c)=>`<line x1="${x0}" x2="${x1}" y1="${y(v)}" y2="${y(v)}" stroke="${c}" stroke-width="1" opacity=".7"/><text x="${x0-6}" y="${y(v)+4}" text-anchor="end" style="fill:${c}">${txt}</text>`;
  return `<svg class="ln" viewBox="0 0 ${W} ${H}" width="100%" style="min-width:320px" role="img" aria-label="Trade-Verlauf ${esc(t.symbol)}">
    <rect x="${x0}" y="${y(target)}" width="${x1-x0}" height="${Math.max(0,y(entry)-y(target))}" fill="var(--good)" opacity=".07"/>
    <rect x="${x0}" y="${y(entry)}" width="${x1-x0}" height="${Math.max(0,y(stop)-y(entry))}" fill="var(--bad)" opacity=".07"/>
    ${lbl(target,fmt2(target),"var(--good)")}${lbl(entry,fmt2(entry),"var(--accent)")}${lbl(stop,fmt2(stop),"var(--bad)")}
    <path class="line" d="${path}" fill="none" stroke="${col}" stroke-width="2.5" stroke-linejoin="round" style="filter:drop-shadow(0 0 6px ${col})"/>${proj}
    <circle cx="${xe}" cy="${y(entry)}" r="4" fill="var(--accent)"/><text x="${xe}" y="${H-6}" text-anchor="middle">Einstieg ${new Date(t.entryDate).toLocaleDateString("de-DE",{day:"2-digit",month:"2-digit"})}</text>
    <circle cx="${xc}" cy="${y(last)}" r="4" fill="${col}"/><text x="${xc}" y="${H-6}" text-anchor="middle">${exit!=null?"Ausstieg":"Jetzt"}</text>
    ${exit==null?`<text x="${x1}" y="${y(target)-4}" text-anchor="end" style="fill:var(--good)">Ziel</text><text x="${x1}" y="${y(stop)+12}" text-anchor="end" style="fill:var(--bad)">Stop</text>`:""}
  </svg>`;
}
function planInvested(t,asOf){
  const today=asOf||new Date(); const start=new Date(t.entryDate); let n=0; const day=+t.day||27;
  let d=new Date(start.getFullYear(),start.getMonth(),day); if(d<=start) d=new Date(start.getFullYear(),start.getMonth()+1,day);
  while(d<=today){ n++; d=new Date(d.getFullYear(),d.getMonth()+1,day); }
  return (+t.initial||0)+n*(+t.monthly||0);
}
function nextExec(t){ const today=new Date(); const day=+t.day||27; let d=new Date(today.getFullYear(),today.getMonth(),day); if(d<=today) d=new Date(today.getFullYear(),today.getMonth()+1,day); return d; }
function posInvested(t){ return t.kind==="plan"?(t.invested!=null?+t.invested:planInvested(t)):t.entry*t.qty; }
function posValue(t){ if(t.kind==="plan"){ if(t.exit!=null) return +t.exit; if(t.qty&&t.price) return +t.qty*+t.price; return t.current!=null?+t.current:posInvested(t);} return (t.exit??t.current??t.entry)*t.qty; }
function renderTrades(){
  const v=document.getElementById("v-trades");
  const open=S.trades.filter(t=>t.exit==null), closed=S.trades.filter(t=>t.exit!=null);
  const invested=open.reduce((a,t)=>a+posInvested(t),0), value=open.reduce((a,t)=>a+posValue(t),0);
  const realized=closed.reduce((a,t)=>a+(t.kind==="plan"?(+t.exit||0)-planInvested(t,new Date(t.exitDate)):(t.exit-t.entry)*t.qty),0);
  const pnl=value-invested;
  const today=new Date().toISOString().slice(0,10);
  v.innerHTML=`
  <header class="pagehead"><div><div class="eyebrow">Trades</div><h1>Investieren</h1></div><button class="btn primary" id="newTrade" type="button">${tradeForm?"Abbrechen":"+ Depot / Trade"}</button></header>
  ${alertsBox()}
  <div class="card hero">
    <div class="statusline"><div class="eyebrow">Depotwert</div><span class="pill ${pnl>=0?"good":"bad"}">${pnl>=0?"▲":"▼"} ${invested?(pnl/invested*100).toFixed(1):"0.0"} %</span></div>
    <div class="pnum">${fmt(value)}</div>
    <div class="sub">${open.length} offene Position${open.length===1?"":"en"} · eingesetzt ${fmt(invested)}${open.some(t=>t.kind==="plan"&&t.current==null)?" · Wert = Einzahlungen, solange kein Kurs eingetragen ist":""}</div>
    <div class="kv"><div><div class="v ${pnl>=0?"good":"bad"}">${pnl>=0?"+":"−"}${fmt(Math.abs(pnl))}</div><div class="l">Unrealisiert</div></div><div><div class="v ${realized>=0?"good":"bad"}">${realized>=0?"+":"−"}${fmt(Math.abs(realized))}</div><div class="l">Realisiert</div></div><div><div class="v">${closed.length}</div><div class="l">Geschlossen</div></div></div>
  </div>
  ${open.length?`<section class="sec"><div class="sech">Offene Depots</div><div class="card" style="padding:8px 14px">${open.map(t=>{const inv=posInvested(t),val=posValue(t),p=val-inv,pp=inv?p/inv*100:0;const plan=t.kind==="plan";const ex=plan&&t.monthly?nextExec(t):null;const known=!plan||t.current!=null||(t.qty&&t.price);const isOpen=posOpen===t.id;return `<div class="posw ${isOpen?"open":""}"><div class="pos" data-pos="${t.id}"><span class="ic">${esc((t.symbol.match(/[A-Za-z]/)||["•"])[0].toUpperCase())}</span><div><div class="t">${esc(t.symbol)}</div><div class="s">${plan?`${t.qty?`${t.qty} Anteile · `:""}${t.price?`Kurs ${fmt2(t.price)}${t.priceDate?" ("+t.priceDate.slice(8)+"."+t.priceDate.slice(5,7)+".)":""}`:`${fmt(t.initial)} Start`}${t.monthly?` · ${fmt(t.monthly)}/Monat`:""}${ex?` · nächste ${ex.toLocaleDateString("de-DE",{day:"2-digit",month:"2-digit"})}`:""}`:`${t.qty} Stk · Einstieg ${fmt2(t.entry)}`}</div></div><div class="amt"><div class="v">${fmt2(val)}</div><div class="p" style="color:${!known?"var(--muted)":p>=0?"var(--good)":"var(--bad)"}">${!known?"eingezahlt "+fmt(inv):(p>=0?"+":"−")+fmt2(Math.abs(p))+" · "+(pp>=0?"+":"")+pp.toFixed(2)+" %"}</div></div></div>
    <div class="posd"><div>${isOpen?posDetail(t):""}</div></div></div>`;}).join("")}</div></section>`:""}
  ${radarCard()}
  ${tradeForm?`<div class="card"><h3>Depot oder Trade eintragen</h3>
    <div class="seg" style="grid-template-columns:1fr 1fr;margin-top:10px"><button type="button" class="${formKind==="plan"?"on":""}" data-fk="plan">Depot / Sparplan (Betrag)</button><button type="button" class="${formKind==="trade"?"on":""}" data-fk="trade">Einzelkauf (Stück & Kurs)</button></div>
    ${formKind==="plan"?`<form class="form" id="planF" style="margin-top:12px">
      <div class="field"><label for="pn">Name des Fonds / ETF</label><input id="pn" required placeholder="z. B. Fidelity Global Technology A-ACC-USD"></div>
      <div class="cols">
        <div class="field"><label for="pd">Kaufdatum</label><input id="pd" type="date" value="${today}" required></div>
        <div class="field"><label for="pi">Einmalbetrag €</label><input id="pi" type="number" step="0.01" inputmode="decimal" value="500"></div>
        <div class="field"><label for="pmo">Monatlich €</label><input id="pmo" type="number" step="0.01" inputmode="decimal" value="100"></div>
        <div class="field"><label for="pday">Ausführungstag</label><input id="pday" type="number" min="1" max="28" inputmode="numeric" value="27"></div>
      </div>
      <div class="field"><label for="pw">Notiz (optional)</label><input id="pw" placeholder="z. B. Bank-Depot, langfristig"></div>
      <button class="btn primary" type="submit">Depot speichern</button>
    </form>`:""}
    ${formKind==="trade"?`<form class="form" id="tradeF" style="margin-top:12px">
      <div class="cols">
        <div class="field"><label for="ts">Symbol / Name</label><input id="ts" required placeholder="z. B. MSCI World, Apple"></div>
        <div class="field"><label for="th">Horizont</label><select id="th"><option value="lang">Langfristig</option><option value="kurz">Kurzfristig</option></select></div>
        <div class="field"><label for="td">Einstiegsdatum</label><input id="td" type="date" value="${today}" required></div>
      </div>
      <div class="cols">
        <div class="field"><label for="te">Einstiegskurs €</label><input id="te" type="number" step="0.0001" inputmode="decimal" required></div>
        <div class="field"><label for="tq">Stück</label><input id="tq" type="number" step="0.0001" inputmode="decimal" required></div>
        <div class="field"><label for="tt">Kursziel €</label><input id="tt" type="number" step="0.0001" inputmode="decimal"></div>
        <div class="field"><label for="tst">Stop-Loss €</label><input id="tst" type="number" step="0.0001" inputmode="decimal"></div>
      </div>
      <div class="field"><label for="tw">Warum dieser Trade? (Grundlage der Entscheidung)</label><textarea id="tw" placeholder="Was hast du gelesen/gesehen, was erwartest du, wann steigst du aus?"></textarea></div>
      ${S.sample?`<div class="row"><button class="btn" type="button" id="tradeCheck">✦ Claude: Risiko-Check meiner Begründung</button></div><div class="ai" id="tradeCheckOut"></div>`:""}
      <button class="btn primary" type="submit">Trade speichern</button>
    </form>`:""}</div>`:""}
  ${S.trades.some(t=>t.kind!=="plan"||t.exit!=null)?`<section class="sec"><div class="sech">Details</div><div class="grid" style="grid-template-columns:repeat(auto-fit,minmax(320px,1fr))">${[...open,...closed].filter(t=>t.kind!=="plan"||t.exit!=null).map(t=>{ if(t.kind==="plan"){const inv=posInvested(t),val=posValue(t),p=val-inv;return `<div class="card trade"><div class="hd"><span class="sym">${esc(t.symbol)}</span><span class="pill neutral">Sparplan</span>${t.exit!=null?`<span class="pill neutral">Geschlossen</span>`:""}</div>
    <div class="meta"><div><small>Eingezahlt</small><span class="num">${fmt2(inv)}</span></div><div><small>Wert</small><span class="num">${t.current!=null?fmt2(val):"–"}</span></div><div><small>G/V</small><span class="num" style="color:${p>=0?"var(--good)":"var(--bad)"}">${t.current!=null?(p>=0?"+":"")+fmt2(p):"–"}</span></div><div><small>Seit</small><span class="num">${new Date(t.entryDate).toLocaleDateString("de-DE")}</span></div></div>
    ${t.why?`<div class="sub">${esc(t.why)}</div>`:""}
    ${t.exit==null?`<div class="row"><input class="num" style="width:140px" type="number" step="0.01" inputmode="decimal" placeholder="Depotwert jetzt €" data-cur="${t.id}"><button class="btn small" data-upd="${t.id}" type="button">Wert aktualisieren</button><button class="btn small ghost" data-close="${t.id}" type="button">Verkauft</button><button class="btn small ghost danger" data-del="${t.id}" type="button">Löschen</button></div>`:`<div class="row"><span class="sub">Verkauft am ${new Date(t.exitDate).toLocaleDateString("de-DE")} für ${fmt2(t.exit)}</span><button class="btn small ghost danger" data-del="${t.id}" type="button">Löschen</button></div>`}
    </div>`;}
    const last=t.exit??t.current??t.entry;const p=(last-t.entry)*t.qty;const pp=(last/t.entry-1)*100;const stopHit=t.exit==null&&t.stop&&last<=t.stop;const tgtHit=t.exit==null&&t.target&&last>=t.target;
    return `<div class="card trade"><div class="hd"><span class="sym">${esc(t.symbol)}</span><span class="pill neutral">${t.horizon==="kurz"?"Kurzfristig":"Langfristig"}</span>${t.exit!=null?`<span class="pill neutral">Geschlossen</span>`:stopHit?`<span class="pill bad">Stop erreicht – aussteigen?</span>`:tgtHit?`<span class="pill good">Ziel erreicht</span>`:`<span class="pill ${p>=0?"good":"bad"}">${p>=0?"+":""}${pp.toFixed(1)} %</span>`}</div>
    <div class="chartwrap">${tradeChart(t)}</div>
    <div class="meta"><div><small>Einstieg</small><span class="num">${fmt2(t.entry)}</span></div><div><small>Stück</small><span class="num">${t.qty}</span></div><div><small>${t.exit!=null?"Ausstieg":"Aktuell"}</small><span class="num">${fmt2(last)}</span></div><div><small>G/V</small><span class="num" style="color:${p>=0?"var(--good)":"var(--bad)"}">${p>=0?"+":""}${fmt2(p)}</span></div></div>
    ${t.why?`<ul class="pts">${t.why.split(/\n+|(?<=[.!?])\s+/).map(x=>x.replace(/^[-•]\s*/,"").trim()).filter(Boolean).slice(0,5).map(x=>`<li>${esc(x)}</li>`).join("")}</ul>`:""}
    ${t.exit==null?`<div class="row"><input class="num" style="width:130px" type="number" step="0.0001" inputmode="decimal" placeholder="Kurs jetzt" data-cur="${t.id}"><button class="btn small" data-upd="${t.id}" type="button">Kurs aktualisieren</button><button class="btn small ghost" data-close="${t.id}" type="button">Schließen</button><button class="btn small ghost danger" data-del="${t.id}" type="button">Löschen</button></div>`:`<div class="row"><span class="sub">Ausgestiegen am ${new Date(t.exitDate).toLocaleDateString("de-DE")}</span><button class="btn small ghost danger" data-del="${t.id}" type="button">Löschen</button></div>`}
    </div>`;}).join("")}</div></section>`:`<div class="empty"><b>Noch keine Depots.</b><br>Trag über „+ Depot / Trade“ ein, was du bei der Bank laufen hast.</div>`}
  <div class="grid" style="grid-template-columns:repeat(auto-fit,minmax(320px,1fr))">
    <div class="card"><h3>Hochrechnung</h3>
      <div class="sub">Zinseszins-Modell. Die Renditen sind langjährige Durchschnitte, keine Prognose – echte Jahre schwanken stark.</div>
      <div class="cols" style="margin-top:10px">
        <div class="field"><label for="pStart">Startkapital €</label><input id="pStart" class="num" type="number" inputmode="numeric" value="${P.start??Math.round(value)}"></div>
        <div class="field"><label for="pMonthly">Monatlich €</label><input id="pMonthly" class="num" type="number" inputmode="numeric" value="${P.monthly??investBudget()}"></div>
        <div class="field"><label for="pYears">Jahre</label><input id="pYears" class="num" type="number" inputmode="numeric" min="1" max="50" value="${P.years}"></div>
        <div class="field"><label for="pRate">Rendite p. a.</label><select id="pRate"><option value="4" ${P.rate==4?"selected":""}>4 % · vorsichtig (Anleihen-Mix)</option><option value="7" ${P.rate==7?"selected":""}>7 % · Welt-ETF, langjähriger Schnitt</option><option value="9" ${P.rate==9?"selected":""}>9 % · US-lastig, optimistisch</option><option value="12" ${P.rate==12?"selected":""}>12 % · sehr optimistisch</option></select></div>
      </div>
      <div class="chartwrap" style="margin-top:10px">${projectionChart()}</div>
    </div>
    <div class="card"><h3>Beobachtungsliste</h3>
      <div class="sub">Was dich interessiert. „Info" erklärt dir das Produkt in Kurzform – ob du kaufst, entscheidest du.</div>
      <form class="form" id="watchForm" style="margin-top:10px"><div class="row" style="flex-wrap:nowrap"><input id="wName" placeholder="z. B. iShares Core MSCI World, Nvidia" required><button class="btn" type="submit">+</button></div></form>
      <div class="list" style="margin-top:12px">${watch().length?watch().map(w=>`<div class="item" style="grid-template-columns:1fr auto"><div><div class="t">${esc(w.name)}</div>${w.info?`<div class="s" style="white-space:pre-wrap;margin-top:4px">${esc(w.info)}</div>`:""}</div><div class="row" style="flex-wrap:nowrap">${S.sample?`<button class="btn small" data-winfo="${w.id}" type="button">✦ Info</button>`:""}<button class="btn small ghost" data-wtrade="${w.id}" type="button">Als Trade</button><button class="btn small ghost danger" data-wdel="${w.id}" type="button">✕</button></div></div>`).join(""):`<div class="sub">Noch leer.</div>`}</div>
    </div>
  </div>
  <div class="sub" style="text-align:center;padding:4px 10px">Hochrechnungen sind Rechenmodelle aus historischen Durchschnitten – keine Vorhersage und keine Wahrscheinlichkeit. Echte Jahre weichen stark ab.</div>`;
  v.querySelector("#newTrade").onclick=()=>{tradeForm=!tradeForm;renderTrades(); if(tradeForm) setTimeout(()=>v.querySelector("#planF,#tradeF")?.scrollIntoView({behavior:"smooth",block:"center"}),50);};
  v.querySelectorAll("[data-fk]").forEach(b=>b.onclick=()=>{formKind=b.dataset.fk;renderTrades();});
  const pf=v.querySelector("#planF"); if(pf) pf.onsubmit=async e=>{e.preventDefault(); const g=id=>v.querySelector(id).value; await addDoc("trades",{kind:"plan",symbol:g("#pn").trim(),horizon:"lang",entryDate:g("#pd"),initial:+g("#pi")||0,monthly:+g("#pmo")||0,day:Math.min(28,Math.max(1,+g("#pday")||27)),why:g("#pw").trim(),current:null,exit:null,exitDate:null,entry:0,qty:0,createdAt:new Date().toISOString()}); tradeForm=false; renderTrades();};
  v.querySelectorAll("[data-pos]").forEach(r=>r.onclick=()=>{posOpen=posOpen===r.dataset.pos?null:r.dataset.pos;renderTrades();});
  v.querySelectorAll("[data-py]").forEach(b=>b.onclick=e=>{e.stopPropagation();PY.years=+b.dataset.py;renderTrades();});
  v.querySelectorAll("[data-rp]").forEach(p=>p.addEventListener("click",e=>{ if(R.open===p.dataset.rp) return; if(e.target.closest("button,input,a"))return; R.open=p.dataset.rp; renderTrades(); }));
  v.querySelectorAll("[data-rclose]").forEach(b=>b.onclick=()=>{R.open=null;renderTrades();});
  v.querySelectorAll("[data-rhide]").forEach(b=>b.onclick=()=>{R.open=null;saveSettings({...S.settings,radarHidden:[...(S.settings?.radarHidden||[]),b.dataset.rhide]});toast("Ausgeblendet");});
  ["rM","rY"].forEach(id=>{const el=v.querySelector("#"+id); if(el) el.onchange=()=>{R.monthly=+v.querySelector("#rM").value||0;R.years=Math.min(40,Math.max(1,+v.querySelector("#rY").value||1));renderTrades();};});
  v.querySelectorAll("[data-prep]").forEach(b=>b.onclick=()=>{const it=(S.briefing?.items||[]).find(x=>x.id===b.dataset.prep); const stopPct=Math.min(15,Math.max(8,Math.round((+it.drawdown||30)/3))); prefill={name:it.name,why:"Aus dem Markt-Radar vom "+new Date(S.briefing.updatedAt).toLocaleDateString("de-DE")+":\n- "+(it.reasons||[]).join("\n- "),stopPct,tgtPct:stopPct*2}; R.open=null; tradeForm=true; renderTrades(); v.querySelector("#tradeF").scrollIntoView({behavior:"smooth"});});
  ["pStart","pMonthly","pYears","pRate"].forEach(id=>{v.querySelector("#"+id).onchange=()=>{P.start=+v.querySelector("#pStart").value||0;P.monthly=+v.querySelector("#pMonthly").value||0;P.years=Math.min(50,Math.max(1,+v.querySelector("#pYears").value||1));P.rate=+v.querySelector("#pRate").value; renderTrades();};});
  v.querySelector("#watchForm").onsubmit=async e=>{e.preventDefault(); const name=v.querySelector("#wName").value.trim(); if(!name)return; await saveSettings({...S.settings,watch:[...watch(),{id:uid(),name,info:""}]});};
  v.querySelectorAll("[data-wdel]").forEach(b=>b.onclick=()=>saveSettings({...S.settings,watch:watch().filter(w=>w.id!==b.dataset.wdel)}));
  v.querySelectorAll("[data-wtrade]").forEach(b=>b.onclick=()=>{tradeForm=true;renderTrades();const w=watch().find(x=>x.id===b.dataset.wtrade);v.querySelector("#ts").value=w.name;v.querySelector("#ts").scrollIntoView({behavior:"smooth"});});
  v.querySelectorAll("[data-winfo]").forEach(b=>b.onclick=async()=>{const w=watch().find(x=>x.id===b.dataset.winfo); b.disabled=true; b.textContent="…";
    try{ const {text}=await S.sample(`Erkläre in maximal 5 kurzen Sätzen auf Deutsch (Du-Form), was "${w.name}" ist: Art (ETF/Aktie/Fonds), was drinsteckt bzw. was die Firma macht, wie breit gestreut es ist, grobe Kostenquote falls ETF, und welche Risiken typisch sind. Keine Kauf- oder Verkaufsempfehlung, keine Kursprognose, keine Einleitung. Wenn du das Produkt nicht sicher kennst, sag das.`,{modelTier:"quick",cache:{gcTime:86400000}});
      await saveSettings({...S.settings,watch:watch().map(x=>x.id===w.id?{...x,info:text}:x)}); }
    catch(e){ toast(e.code==="not_granted"?"Claude ist für diese Seite nicht erlaubt.":"Gerade nicht möglich."); b.disabled=false; b.textContent="✦ Info"; }});
  const f=v.querySelector("#tradeF"); if(f){
    if(prefill){ v.querySelector("#ts").value=prefill.name; v.querySelector("#tw").value=prefill.why; const te=v.querySelector("#te"); te.onchange=()=>{const e=+te.value; if(!(e>0))return; if(v.querySelector("#th").value==="kurz"){ if(!v.querySelector("#tst").value) v.querySelector("#tst").value=(e*(1-prefill.stopPct/100)).toFixed(2); if(!v.querySelector("#tt").value) v.querySelector("#tt").value=(e*(1+prefill.tgtPct/100)).toFixed(2);} }; }
    f.onsubmit=async e=>{e.preventDefault(); const g=id=>v.querySelector(id).value; await addDoc("trades",{symbol:g("#ts").trim(),horizon:g("#th"),entryDate:g("#td"),entry:+g("#te"),qty:+g("#tq"),target:+g("#tt")||null,stop:+g("#tst")||null,why:g("#tw").trim(),current:null,exit:null,exitDate:null,createdAt:new Date().toISOString()}); tradeForm=false; prefill=null; renderTrades();};
    const tc=v.querySelector("#tradeCheck"); if(tc) tc.onclick=async()=>{const out=v.querySelector("#tradeCheckOut");const g=id=>v.querySelector(id).value; tc.disabled=true; out.textContent="Denke nach …";
      const prompt=`Varo (Deutsch, Du-Form) plant einen ${g("#th")==="kurz"?"kurzfristigen":"langfristigen"} Trade: ${g("#ts")}, Einstieg ${g("#te")||"?"} €, ${g("#tq")||"?"} Stück, Ziel ${g("#tt")||"keins"}, Stop-Loss ${g("#tst")||"keiner"}. Seine Begründung: "${g("#tw")||"(keine)"}".\nPrüfe nüchtern in max. 6 kurzen Sätzen: Ist die Begründung eine Stimmung oder ein Fakt? Passt das Chance-Risiko-Verhältnis (Ziel vs. Stop)? Was fehlt? Keine Kauf- oder Verkaufsempfehlung, keine Kursprognose, keine Einleitung.`;
      try{const {text}=await S.sample(prompt,{modelTier:"quick",cache:false,onText:({text})=>{out.textContent=text;}});out.textContent=text;}catch(err){out.textContent=err.code==="not_granted"?"Du hast Claude für diese Seite nicht erlaubt.":(err.text||"Gerade nicht möglich.");} tc.disabled=false;};
  }
  v.querySelectorAll("[data-upd]").forEach(b=>b.onclick=async e=>{e.stopPropagation();const t=S.trades.find(x=>x.id===b.dataset.upd);const val=+v.querySelector(`[data-cur="${t.id}"]`).value; if(!(val>0)){toast("Bitte Wert eingeben");return;} const {id,...rest}=t; const upd=t.kind==="plan"?{...rest,current:val,price:t.qty?Math.round(val/t.qty*10000)/10000:rest.price,priceDate:new Date().toISOString().slice(0,10),currentNote:"von dir eingetragen "+new Date().toLocaleDateString("de-DE"),updatedAt:new Date().toISOString()}:{...rest,current:val,updatedAt:new Date().toISOString()}; await setDoc("trades/"+id,upd);});
  v.querySelectorAll("[data-close]").forEach(b=>b.onclick=async()=>{const t=S.trades.find(x=>x.id===b.dataset.close);const val=+v.querySelector(`[data-cur="${t.id}"]`).value||t.current||(t.kind==="plan"?planInvested(t):t.entry); const {id,...rest}=t; await setDoc("trades/"+id,{...rest,exit:val,exitDate:today});});
  v.querySelectorAll("[data-del]").forEach(b=>b.onclick=()=>confirmDel(b,()=>delDoc("trades/"+b.dataset.del)));
}
