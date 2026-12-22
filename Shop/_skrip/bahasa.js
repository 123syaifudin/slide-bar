/* Mesin bahasa kecil untuk alat Shop, ditanam oleh pasang_bahasa.py. Tidak melakukan apa pun saat
   DeckCraft berbahasa Indonesia. Teks sumber tetap Indonesia; "{}" = bagian yang berubah. */
(function(D){
  var X=new Map(),P=[],memo=new Map(),on=false;
  for(var k in D){if(k.indexOf("{}")<0)X.set(k,D[k]);else P.push([k,D[k],null,k.split("{}")[0],k.slice(k.lastIndexOf("{}")+2)]);}
  P.sort(function(a,b){return b[0].length-a[0].length});
  // teks utuh atau teks tanpa ikon/tanda baca di tepinya; pola pendek ("{} ke {}") tidak boleh mendahuluinya
  var TEPI=/^([^A-Za-z0-9"“(@+]*)([\s\S]*?)([\s:…·.✓›!?↗]*)$/;
  function look(t){
    if(X.has(t))return X.get(t);
    var q=t.match(TEPI);if(q&&(q[1]||q[3])&&X.has(q[2]))return q[1]+X.get(q[2])+q[3];
    if(memo.has(t))return memo.get(t);
    var o=null;
    if(t.length<500)for(var i=0;i<P.length;i++){var p=P[i];if(!t.startsWith(p[3])||!t.endsWith(p[4])||(p[0].length<13&&t.length>26))continue;p[2]=p[2]||new RegExp("^"+p[0].split("{}").map(function(s){return s.replace(/[.*+?^${}()|[\]\\]/g,"\\$&")}).join("([\\s\\S]*?)")+"$");var m=t.match(p[2]);if(!m)continue;var n=1;o=p[1].replace(/\{\}/g,function(){var x=m[n++]||"";return look(x.trim())||x});break;}
    if(memo.size>500)memo.clear();
    memo.set(t,o);return o;
  }
  function tr(s){
    if(!on||typeof s!=="string")return s;
    var t=s.replace(/\s+/g," ").trim();if(!/[A-Za-z]{2}/.test(t))return s;
    var r=look(t);
    if(r==null){var m=t.match(TEPI);if(m&&(m[1]||m[3])){var c=look(m[2]);if(c!=null)r=m[1]+c+m[3];}}
    if(r==null&&t.indexOf(" · ")>0){var h=t.split(" · ").map(tr).join(" · ");if(h!==t)r=h;}
    return r==null?s:s.match(/^\s*/)[0]+r+s.match(/\s*$/)[0];
  }
  var SKIP="[data-raw],script,style,textarea,[contenteditable=true],[contenteditable=plaintext-only]",AT=["title","placeholder","aria-label"];
  function text(n){if(n.parentElement&&n.parentElement.closest(SKIP))return;var r=tr(n.nodeValue);if(r!==n.nodeValue)n.nodeValue=r;}
  function attr(e){AT.forEach(function(a){var v=e.getAttribute(a);if(v){var r=v.indexOf("<")<0?tr(v):v.replace(/[^<>]+(?=<|$)/g,tr);if(r!==v)e.setAttribute(a,r);}});}
  function walk(r){
    if(r.nodeType===3)return text(r);
    if(r.nodeType!==1||r.closest("[data-raw],script,style"))return;
    attr(r);r.querySelectorAll("[title],[placeholder],[aria-label]").forEach(attr);
    var w=document.createTreeWalker(r,4),l=[];while(w.nextNode())l.push(w.currentNode);l.forEach(text);
  }
  function start(){
    on=true;window.SBtr=tr;document.documentElement.lang="en";
    var F=CanvasRenderingContext2D.prototype;["fillText","strokeText","measureText"].forEach(function(k){var f=F[k];F[k]=function(){var a=[].slice.call(arguments);a[0]=tr(String(a[0]));return f.apply(this,a);};});
    if(window.SBX&&SBX.toast){var T=SBX.toast;SBX.toast=function(t){return T(tr(String(t)));};}
    if(window.SBX&&SBX.pdf){var G=SBX.pdf,D2=function(x){return typeof x==="string"?x.split("\n").map(function(l){return l.split(" · ").map(tr).join(" · ")}).join("\n"):Array.isArray(x)?x.map(D2):x&&typeof x==="object"?Object.fromEntries(Object.entries(x).map(function(e){return[e[0],e[0]==="align"||e[0]==="file"?e[1]:D2(e[1])]})):x};SBX.pdf=function(d){return G(D2(d))};}
    walk(document.body);
    new MutationObserver(function(l){l.forEach(function(m){if(m.type==="attributes")attr(m.target);else if(m.type==="characterData")text(m.target);else m.addedNodes.forEach(walk);});}).observe(document.body,{subtree:true,childList:true,characterData:true,attributes:true,attributeFilter:AT});
  }
  function go(){if(window.SBX&&SBX.info)SBX.info().then(function(i){if(i&&i.lang==="en")start();}).catch(function(){});}
  document.body?go():addEventListener("DOMContentLoaded",go);
})
