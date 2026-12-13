{
// Invented records. c: the cover's field, t: text on it, l/d: accent on light/dark ground.
const R=(s)=>s.trim().split('|').map(x=>{const[t,d]=x.trim().split('~');const[m,s2]=d.split(':');return{t,s:+m*60+ +s2}});
const A=[
{n:'Night Ferry',a:'Marea Baja',y:2019,g:'Dream pop',lab:'Muelle Records',c:'#14304f',t:'#f4e9cf',l:'#1d5f95',d:'#7fb9ea',tr:R('Last Boat Out~4:12|Harbour Lights~3:48|Salt on the Window~5:05|Night Ferry~6:21|Half a Cigarette~2:57|Lower Deck~4:33|Morning, Other Side~5:40')},
{n:'Paper Planets',a:'Oda Lind',y:2022,g:'Indie folk',lab:'Furu',c:'#e8542f',t:'#fff3e2',l:'#b93a18',d:'#ff9a78',tr:R('Cut Here~2:41|Paper Planets~3:36|Glue and String~3:12|Orbit~4:20|Saturn Fell Down~3:55|Goodnight, Cardboard Moon~4:48')},
{n:'Kilometre Zero',a:'Los Faros',y:1998,g:'Rock en español',lab:'Discos Cierzo',c:'#b3122b',t:'#ffe9d9',l:'#a80f27',d:'#ff8290',tr:R('Kilómetro cero~3:58|La carretera~4:21|Gasolina y café~3:07|Faros~4:44|Nadie en el arcén~5:12|Volver de noche~3:49')},
{n:'Glasshouse',a:'Ines Okoro',y:2023,g:'Neo-soul',lab:'Fern & Co',c:'#1f5b43',t:'#e6f5cf',l:'#1f6b4b',d:'#8fd6ac',tr:R('Condensation~3:20|Glasshouse~4:02|Tender Roots~3:41|Overwatered~2:58|Sun Through Panes~5:16')},
{n:'Slow Machines',a:'Ferrum Trio',y:2016,g:'Jazz',lab:'Werk',c:'#3a3733',t:'#f1c84b',l:'#8a6400',d:'#f1c84b',tr:R('Idle~6:02|Slow Machines~8:15|Oil~5:47|Second Shift~7:31|Shutdown~4:09')},
{n:'Salt and Static',a:'Halden',y:2021,g:'Ambient',lab:'North Pier',c:'#c9d3d6',t:'#14262c',l:'#3c6570',d:'#b9d0d6',tr:R('Carrier Wave~7:20|Salt~9:04|Static~6:38|Long Pier~11:12')},
{n:'The Cartographer’s Daughter',a:'Emil Rask',y:2020,g:'Game soundtrack',lab:'Lantern Audio',c:'#e7d3a1',t:'#3d2b16',l:'#84591b',d:'#e7c578',tr:R('Title Screen~1:32|The Unfinished Map~3:24|Mill Village~2:48|Contour Lines~3:59|Rain on the Compass~4:15|Here Be Nothing~2:20|Home, Redrawn~5:03')},
{n:'Verano largo',a:'Casa Limón',y:2018,g:'Cumbia',lab:'Azotea',c:'#f3c400',t:'#2a1b00',l:'#806300',d:'#f7d23e',tr:R('Persiana~3:14|Verano largo~3:52|Limonada~2:46|Siesta eléctrica~4:30|Ventilador~3:33')},
{n:'Blue Hour Sessions',a:'Teo Marsh Quintet',y:1964,g:'Hard bop',lab:'Meridian',c:'#1746c9',t:'#ffffff',l:'#1746c9',d:'#8eabff',tr:R('Blue Hour~7:42|Two Doors Down~6:18|Marsh Light~9:27|Nobody’s Umbrella~5:50')},
{n:'Ghost Tram',a:'Nimbus Ltd',y:2007,g:'Dubstep',lab:'Depot',c:'#1b1b22',t:'#d8ff5a',l:'#5f7300',d:'#d8ff5a',tr:R('Depot~4:22|Ghost Tram~5:31|Wet Rails~4:54|Number 9, Not in Service~6:07|Terminus~5:18')},
{n:'Small Hours',a:'Priya Vane',y:2024,g:'Singer-songwriter',lab:'Kettle',c:'#e3a7b8',t:'#3b1025',l:'#983a5d',d:'#f0b3c5',tr:R('Kitchen Light~3:02|Small Hours~4:11|You Left the Radio On~3:47|Fridge Hum~2:29|Almost Morning~4:56')},
{n:'Concrete Garden',a:'KORDA',y:2025,g:'Electronic',lab:'Blok 4',c:'#ff6a3d',t:'#16130f',l:'#b63c12',d:'#ff9470',tr:R('Rebar~3:38|Concrete Garden~4:44|Ivy~3:21|Stairwell B~5:02|Rooftop, Sunday~6:13')},
];
const P=['M0 132Q50 122 100 132T200 132V200H0Z','M0 152Q50 142 100 152T200 152V200H0Z'];
const ART=[
`<rect width="200" height="200" fill="#14304f"/><circle cx="146" cy="50" r="24" fill="#f4e9cf"/><path d="${P[0]}" fill="#1f4a73"/><path d="M42 120h98l-14 24H58z" fill="#0a1a2c"/><path d="M62 104h58v16H62z" fill="#e9b44c"/><path d="M66 108h8v8h-8zm14 0h8v8h-8zm14 0h8v8h-8z" fill="#14304f"/><path d="${P[1]}" fill="#2b6191"/><path d="M128 160h36v4h-36zm8 12h22v4h-22zm6 12h12v4h-12z" fill="#f4e9cf"/>`,
`<rect width="200" height="200" fill="#e8542f"/><circle cx="72" cy="118" r="62" fill="#fff3e2"/><path d="M72 56a62 62 0 0 1 0 124z" fill="#f7cfa6"/><ellipse cx="72" cy="118" rx="94" ry="17" fill="none" stroke="#5a1a3a" stroke-width="7" transform="rotate(-18 72 118)"/><circle cx="158" cy="42" r="20" fill="#5a1a3a"/><circle cx="172" cy="112" r="9" fill="#ffc24b"/>`,
`<rect width="200" height="200" fill="#b3122b"/><path d="M88 60h24l70 140H18z" fill="#2b0a12"/><path d="M98 72h4l2 18h-8zm-3 30h10l3 24H92zm-5 38h20l5 40H85z" fill="#ffe9d9"/><circle cx="100" cy="46" r="26" fill="#ff8a3c"/><path d="M0 60h200v6H0z" fill="#7c0a1c"/>`,
`<rect width="200" height="200" fill="#1f5b43"/><path d="M100 190C40 150 40 80 100 24c60 56 60 126 0 166z" fill="#8fc96b"/><path d="M100 190C70 150 70 80 100 24z" fill="#5da55a"/><path d="M30 190C0 160 10 120 44 100c16 34 10 70-14 90zM170 190c30-30 20-70-14-90-16 34-10 70 14 90z" fill="#3f8a5c"/><path d="M64 0h4v200h-4zm68 0h4v200h-4zM0 64h200v4H0zm0 68h200v4H0z" fill="#e6f5cf"/>`,
`<rect width="200" height="200" fill="#3a3733"/>${[0,1,2,3,4,5,6].map(i=>`<rect x="${14+i*25}" y="${[90,50,110,30,74,120,60][i]}" width="18" height="${[96,136,76,156,112,66,126][i]}" fill="${i==3?'#f1c84b':'#6d675e'}"/>`).join('')}<circle cx="159" cy="38" r="18" fill="none" stroke="#f1c84b" stroke-width="7"/>`,
`<rect width="200" height="200" fill="#c9d3d6"/>${[...Array(17)].map((_,i)=>`<path d="M10 ${20+i*10}q20 ${-((i*37)%23)} 45 0t45 0 45 0 45 0" fill="none" stroke="#14262c" stroke-width="${1+(i%4)}"/>`).join('')}`,
`<rect width="200" height="200" fill="#e7d3a1"/>${[86,70,54,38,22].map((r,i)=>`<path d="M${100-r} 104C${96-r} ${100-r} ${80+r*.4} ${92-r} ${100+r} ${88-i*3}S${92+r*.6} ${108+r} 100 ${112+r*.8} ${100-r} 132 ${100-r} 104z" fill="none" stroke="#84591b" stroke-width="3"/>`).join('')}<path d="M112 70l10 34-10-6-10 6z" fill="#b3321f"/><path d="M20 176l30-12 26 10 34-14" fill="none" stroke="#3d2b16" stroke-width="3" stroke-dasharray="7 6"/>`,
`<rect width="200" height="200" fill="#f3c400"/><circle cx="100" cy="200" r="104" fill="#fff6c9"/><circle cx="100" cy="200" r="88" fill="#ef8f00"/>${[-64,-38,-12,12,38,64].map(a=>`<path d="M100 200L94 118h12z" fill="#fff6c9" transform="rotate(${a} 100 200)"/>`).join('')}<path d="M28 24h144v9H28zm0 18h144v9H28zm0 18h144v9H28z" fill="#1d7f74"/>`,
`<rect width="200" height="200" fill="#1746c9"/><rect y="118" width="200" height="82" fill="#0b1c57"/><path d="M22 92h92v10H22z" fill="#fff"/><path d="M114 70l56-26v106l-56-26z" fill="#fff"/><circle cx="50" cy="84" r="7" fill="#ff5a36"/><circle cx="70" cy="84" r="7" fill="#ff5a36"/><circle cx="90" cy="84" r="7" fill="#ff5a36"/><path d="M36 102h46v26a14 14 0 0 1-14 14H50a14 14 0 0 1-14-14z" fill="none" stroke="#fff" stroke-width="9"/>`,
`<rect width="200" height="200" fill="#1b1b22"/><path d="M46 44h108a12 12 0 0 1 12 12v96H34V56a12 12 0 0 1 12-12z" fill="#34343f"/><path d="M46 62h48v44H46zm60 0h48v44h-48z" fill="#d8ff5a"/><circle cx="60" cy="130" r="9" fill="#fff"/><circle cx="140" cy="130" r="9" fill="#fff"/><path d="M98 0h4v44h-4z" fill="#d8ff5a"/><path d="M54 152l-30 48h14l28-48zm92 0l30 48h-14l-28-48z" fill="#77778a"/>`,
`<rect width="200" height="200" fill="#3b1025"/><path d="M52 34h96v118H52z" fill="#e3a7b8"/><path d="M52 34h96L52 152z" fill="#f6d5dc"/><path d="M98 34h5v118h-5zM52 90h96v5H52z" fill="#3b1025"/><path d="M40 152h120v10H40z" fill="#983a5d"/><path d="M118 128h22v24h-22z" fill="#ffd56b"/><path d="M140 134h8v12h-8" fill="none" stroke="#ffd56b" stroke-width="4"/>`,
`<rect width="200" height="200" fill="#ff6a3d"/><path d="M20 200V70h44v130zM74 200V30h52v170zM136 200V96h44v104z" fill="#16130f"/><path d="M84 44h12v12H84zm20 0h12v12h-12zM84 68h12v12H84zm20 24h12v12h-12zM30 86h10v10H30zm16 24h10v10H46zM148 112h10v10h-10z" fill="#ffd9c7"/><path d="M100 200c0-40-16-52-34-60 24-4 34 12 36 30 4-26 18-40 40-40-16 10-34 30-34 70z" fill="#3fb26b"/>`];
const art=(i,x='')=>`<svg class="art ${x}" viewBox="0 0 200 200" role="img" aria-label="Cover of ${A[i].n}">${ART[i]}</svg>`;
// A record half out of its sleeve; the styles without one hide the disc.
const cov=i=>`<span class="cov"><i class="disc" style="--l:${A[i].c}"></i>${art(i)}</span>`;
const IC={play:'M7 4l13 8-13 8z',pause:'M6 4h4v16H6zM14 4h4v16h-4z',next:'M5 4l10 8-10 8zM16 4h3v16h-3z',prev:'M19 4L9 12l10 8zM5 4h3v16H5z',shuf:'M3 6h4l9 12h5M3 18h4l3-4M13 10l3-4h5M18 3l3 3-3 3M18 15l3 3-3 3',rep:'M4 11V8a3 3 0 0 1 3-3h13M17 2l3 3-3 3M20 13v3a3 3 0 0 1-3 3H4M7 22l-3-3 3-3',heart:'M12 20S4 15 4 9a4 4 0 0 1 8-1.500A4 4 0 0 1 20 9c0 6-8 11-8 11z',home:'M4 11l8-7 8 7v9h-5v-6H9v6H4z',lib:'M4 4h4v16H4zM10 4h4v16h-4zM16 5l4-1 3 15-4 1z',list:'M4 6h16M4 12h16M4 18h10',find:'M10.500 4a6.500 6.500 0 1 0 0 13 6.500 6.500 0 0 0 0-13zM15.500 15.500L21 21',now:'M4 10v4M8 6v12M12 3v18M16 7v10M20 10v4',down:'M12 4v11M7 11l5 5 5-5M5 20h14',vol:'M4 9v6h4l5 4V5L8 9zM16 8a5 5 0 0 1 0 8'};
const ico=(k,f)=>`<svg class="ic${f?' fill':''}" viewBox="0 0 24 24" aria-hidden="true"><path d="${IC[k]}"/></svg>`;
const mm=s=>Math.floor(s/60)+':'+String(Math.floor(s%60)).padStart(2,'0');
const ab=(i,j)=>({i,j,...A[i].tr[j],a:A[i].a,al:A[i].n,y:A[i].y});
// A long playlist: every record's songs in a fixed scramble.
const all=A.flatMap((x,i)=>x.tr.map((_,j)=>ab(i,j)));
const LIST=all.map((x,k)=>[(k*29+7)%all.length,x]).sort((p,q)=>p[0]-q[0]).map(p=>p[1]);
const SRC={5:'YouTube Music',9:'Bandcamp',11:'YouTube Music'};
const src=i=>SRC[i]||'FLAC';
const LYR=['The gangway’s up, the rope is wet','The town goes small, the lamps go low','I haven’t told you goodbye yet','And you don’t know I know you know','','So take the night ferry, take it slow','There’s a radio on the lower deck','Playing a song from a year ago','Salt on the window, salt on my neck','','Half of the moon and half of a light','Nobody’s waiting on either side','We could be anyone, just for tonight','Just for the length of a tide'];
const S=window.S={pal:'ink',rad:'soft',den:'airy',scr:'home',lay:'panes',dev:'desk',th:matchMedia('(prefers-color-scheme:dark)').matches?'dark':'light',i:0,j:3,pos:78,on:false,al:0,sort:'own',rev:false,shuf:false,rep:true,vol:62,q:LIST.slice(3,12),love:new Set(['0-3','8-0','2-3','6-3'])};
const $=(q,e=document)=>e.querySelector(q);
const key=x=>x.i+'-'+x.j, cur=()=>ab(S.i,S.j);
const heart=x=>`<button class="heart${S.love.has(key(x))?' on':''}" data-love="${key(x)}" aria-pressed="${S.love.has(key(x))}" aria-label="Love ${x.t}">${ico('heart',S.love.has(key(x)))}</button>`;
const card=(i,sub)=>`<button class="card" data-al="${i}" style="--c:${A[i].c};--ct:${A[i].t}">${art(i)}<b>${A[i].n}</b><small>${sub||A[i].a}</small></button>`;
const shelf=(h,ids,sub)=>`<section class="shelf"><h2>${h}</h2><div class="row">${ids.map((i,k)=>card(i,sub&&sub[k])).join('')}</div></section>`;
const isCur=x=>S.i===x.i&&S.j===x.j;
const song=(x,n,full)=>`<div class="song${isCur(x)?' cur':''}" role="button" tabindex="0" data-play="${key(x)}"><span class="no">${isCur(x)?(S.on?'<i class="eq"><i></i><i></i><i></i></i>':ico('play',1)):n}</span>${full?art(x.i,'mini'):''}<span class="ti"><b>${x.t}</b>${full?`<small>${x.a}</small>`:''}</span>${full?`<span class="alb">${x.al}</span><span class="yr">${x.y}</span>`:''}<span class="fm${SRC[x.i]?' net':''}">${src(x.i)}</span>${heart(x)}<span class="du">${mm(x.s)}</span></div>`;
const V={
home(){const c=cur();return`<header class="hero" style="--c:${A[S.i].c};--ct:${A[S.i].t}">${cov(S.i)}<div><p>Carry on listening</p><h1>${A[S.i].n}</h1><p class="by">${c.a} · at “${c.t}”</p><button class="go" data-do="toggle">${ico(S.on?'pause':'play',1)}${S.on?'Pause':'Resume'}</button></div></header>
${shelf('Your week',[10,3,11,1,9,7],['For your Saturday','New to you','Out this week','Because of Night Ferry','Late and loud','Summer, still'])}
${shelf('New from artists you follow',[11,10,3,1,5],['Out yesterday','3 days ago','Single','Album','Not in your library'])}
${shelf('Recently added',[8,6,2,4,7,0])}
${shelf('Not played in a year',[4,5,8,2,9],['Last heard May 2025','Last heard 2024','Last heard Aug 2025','Last heard 2023','Last heard 2024'])}`},
album(){const i=S.al,x=A[i],h=Math.ceil(x.tr.length/2),tot=x.tr.reduce((s,t)=>s+t.s,0);const side=(n,a,o)=>`<h3>${n}</h3>${a.map((_,k)=>song(ab(i,k+o),k+o+1)).join('')}`;
return`<header class="sleeve" style="--c:${x.c};--ct:${x.t}">${cov(i)}<div><h1>${x.n}</h1><p class="by">${x.a}</p><p class="meta">${x.y} · ${x.g} · ${x.tr.length} songs · ${mm(tot)}</p><p class="acts"><button class="go" data-play="${i}-0">${ico('play',1)}Play</button><button class="alt" data-do="shuf">${ico('shuf')}Shuffle</button><button class="alt" data-do="keep">${ico('down')}<span>${S.keep?.has(i)?'Kept here':'Keep offline'}</span></button></p></div></header>
<div class="cols"><section class="songs">${side('Side A',x.tr.slice(0,h),0)}${side('Side B',x.tr.slice(h),h)}</section>
<aside class="notes"><h3>Liner notes</h3><dl><dt>Label</dt><dd>${x.lab}</dd><dt>Copies</dt><dd>${SRC[i]?`${SRC[i]}, Opus 160`:'FLAC 24/96 · Opus 160'}</dd><dt>First heard</dt><dd>2 March ${Math.max(x.y,2019)}</dd><dt>Plays</dt><dd>${38+i*17}</dd></dl><h3>You might also like</h3><div class="also">${[(i+3)%12,(i+7)%12].map(k=>card(k)).join('')}</div></aside></div>`},
now(){const c=cur(),n=Math.min(LYR.length-1,Math.floor(S.pos/c.s*LYR.length*1.02));return`<div class="stage" style="--c:${A[S.i].c};--ct:${A[S.i].t}"><div class="big">${cov(S.i)}<h1>${c.t}</h1><p class="by"><button data-al="${S.i}">${c.a} · ${c.al}</button></p><p class="meta">${src(S.i)}${SRC[S.i]?'':' 24/96'} · ${c.y}</p></div><div class="lyr" aria-label="Lyrics">${LYR.map((l,k)=>`<p class="${k===n?'on':k<n?'was':''}" data-line="${k}">${l||'· · ·'}</p>`).join('')}</div></div>`},
list(){let L=[...LIST];const f={title:x=>x.t,artist:x=>x.a,album:x=>x.al,year:x=>x.y,length:x=>x.s}[S.sort];if(f)L.sort((a,b)=>f(a)<f(b)?-1:f(a)>f(b)?1:0);if(S.rev)L.reverse();
return`<header class="plh"><div class="quad">${[8,2,9,7].map(i=>art(i)).join('')}</div><div><h1>Long way home</h1><p class="meta">${L.length} songs · ${Math.round(L.reduce((s,x)=>s+x.s,0)/3600)} hours · shared with one friend</p><p class="acts"><button class="go" data-play="${key(L[0])}">${ico('play',1)}Play</button><label class="sort">Sort <select id="sort">${[['own','Playlist order'],['title','Title'],['artist','Artist'],['album','Album'],['year','Year'],['length','Length']].map(o=>`<option value="${o[0]}"${o[0]===S.sort?' selected':''}>${o[1]}</option>`).join('')}</select></label><button class="alt" data-do="rev" aria-label="Turn the order round">${S.rev?'↑':'↓'}</button></p></div></header><section class="songs full">${L.map((x,k)=>song(x,k+1,1)).join('')}</section>`}};
let NAV=[['home','Home','home'],['now','Now playing','now'],['album','Album','lib'],['list','Playlist','list']];
let side=()=>`<p class="brand">chorus</p><label class="find">${ico('find')}<input id="q" placeholder="Search" aria-label="Search"></label>${NAV.map((n,k)=>`<button class="nav${S.scr===n[0]?' on':''}" data-scr="${n[0]}"><kbd>${k+1}</kbd>${ico(n[2])}${n[1]}</button>`).join('')}<h2>Playlists</h2><div class="pls">${['Long way home','Weekly discovery','Kitchen','Rain, inside','Songs with trains','Loud enough'].map((p,k)=>`<button data-scr="list">${p}<small>${[all.length,30,48,22,17,64][k]}</small></button>`).join('')}</div>`;
let right=()=>{const c=cur();return`<button class="rc" data-scr="now">${art(S.i)}</button><h2>${c.t}</h2><p>${c.a}</p><h3>Next</h3>${S.q.slice(0,7).map(x=>`<button class="qi" data-play="${key(x)}">${art(x.i,'mini')}<span><b>${x.t}</b><small>${x.a}</small></span></button>`).join('')}`};
let bar=()=>{const c=cur(),p=S.pos/c.s*100;return`<button class="np" data-scr="now">${art(S.i,'mini')}<span><b>${c.t}</b><small>${c.a}</small></span></button><div class="tp"><button data-do="shuf" class="sm${S.shuf?' on':''}" aria-pressed="${S.shuf}" aria-label="Shuffle">${ico('shuf')}</button><button data-do="prev" aria-label="Previous">${ico('prev',1)}</button><button data-do="toggle" class="pp" aria-label="${S.on?'Pause':'Play'}">${ico(S.on?'pause':'play',1)}</button><button data-do="next" aria-label="Next">${ico('next',1)}</button><button data-do="rep" class="sm${S.rep?' on':''}" aria-pressed="${S.rep}" aria-label="Repeat">${ico('rep')}</button></div><div class="seek"><span class="t0">${mm(S.pos)}</span><input id="seek" type="range" min="0" max="${c.s}" value="${S.pos}" style="--p:${p}%" aria-label="Position"><span>${mm(c.s)}</span></div><div class="ex"><span class="vu" aria-hidden="true"><i></i><i></i></span>${heart(c)}<label class="vol">${ico('vol')}<input id="vol" type="range" min="0" max="100" value="${S.vol}" style="--p:${S.vol}%" aria-label="Volume"></label></div>`};
const app=$('#app');
// An invented waveform per song, as a mask for the position bar.
const wave=()=>{let x=S.i*97+S.j*31+7;const n=110,b=[];for(let k=0;k<n;k++){x=(x*1103515245+12345)%2147483648;const v=(x/2147483648*.55+.45)*(.45+.55*Math.abs(Math.sin(k/n*Math.PI*(2+S.j%3)+S.i)))*Math.min(1,k/5+.2,(n-k)/8+.15)*38+2;b.push(`<rect x='${k*4}' y='${(20-v/2).toFixed(1)}' width='2.6' height='${v.toFixed(1)}' rx='1.3'/>`)}return`url("data:image/svg+xml,${encodeURIComponent(`<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 ${n*4} 40' preserveAspectRatio='none'>${b.join('')}</svg>`)}")`};
const paint=(keep)=>{const small=innerWidth<720,dev=small?'phone':S.dev;app.dataset.dev=dev;app.dataset.lay=S.lay;app.dataset.scr=S.scr;app.dataset.rad=S.rad;app.dataset.den=S.den;app.dataset.pal=S.pal;app.dataset.ty=S.ty||'';app.dataset.glow=S.glow||'';app.style.setProperty('--wv',wave());app.classList.toggle('real',small);if(document.documentElement.dataset.theme!==S.th)document.documentElement.dataset.theme=S.th;
app.style.setProperty('--al',A[S.i].l);app.style.setProperty('--ad',A[S.i].d);app.style.setProperty('--c',A[S.i].c);app.style.setProperty('--ct',A[S.i].t);
const v=$('.view'),y=v.scrollTop;$('.side').innerHTML=side();$('.right').innerHTML=right();$('.bar').innerHTML=bar();$('.tabs').innerHTML=NAV.map(n=>`<button data-scr="${n[0]}" class="${S.scr===n[0]?'on':''}">${ico(n[2])}<span>${n[1].split(' ')[0]}</span></button>`).join('');v.innerHTML=V[S.scr]();v.scrollTop=keep?y:0;
document.querySelectorAll('.strip button').forEach(b=>b.setAttribute('aria-pressed',S[b.dataset.k]===b.dataset.v));app.classList.toggle('playing',S.on);line()};
const line=()=>{const o=$('.lyr .on'),l=$('.lyr');if(o&&l)l.scrollTop=o.offsetTop-l.clientHeight/2+20};
const tick=()=>{const c=cur(),k=$('#seek');if(k){k.value=S.pos;k.style.setProperty('--p',S.pos/c.s*100+'%');$('.t0').textContent=mm(S.pos)}
if(S.scr==='now'){const n=Math.min(LYR.length-1,Math.floor(S.pos/c.s*LYR.length*1.02));document.querySelectorAll('.lyr p').forEach((p,i)=>p.className=i===n?'on':i<n?'was':'');line()}};
const play=k=>{[S.i,S.j]=k.split('-').map(Number);S.pos=0;S.on=true};
const step=d=>{if(d>0){const n=S.q.shift();S.q.push(cur());play(key(n))}else S.pos=0};
const DO={toggle(){S.on=!S.on},next(){step(1)},prev(){step(-1)},shuf(){S.shuf=!S.shuf},rep(){S.rep=!S.rep},rev(){S.rev=!S.rev},keep(){S.keep??=new Set;S.keep.has(S.al)?S.keep.delete(S.al):S.keep.add(S.al)}};
document.addEventListener('click',e=>{const b=e.target.closest('[data-k],[data-love],[data-do],[data-play],[data-al],[data-scr],[data-line]');if(!b)return;const d=b.dataset;
if(d.k){S[d.k]=d.v;return paint()}
if(d.love){S.love.has(d.love)?S.love.delete(d.love):S.love.add(d.love);return paint(1)}
if(d.do){DO[d.do]();return paint(1)}
if(d.play){play(d.play);return paint(1)}
if(d.line){S.pos=Math.ceil(+d.line/LYR.length/1.02*cur().s);return tick()}
if(d.al)S.al=+d.al,S.scr='album';else S.scr=d.scr;paint()});
document.addEventListener('input',e=>{const t=e.target;if(t.id==='seek'){S.pos=+t.value;tick()}if(t.id==='vol'){S.vol=+t.value;t.style.setProperty('--p',S.vol+'%')}if(t.id==='sort'){S.sort=t.value;S.rev=false;paint(1)}});
document.addEventListener('keydown',e=>{if(e.target.matches('input:not([type=range]),select'))return;const r=e.target.closest('.song');
if(r&&e.key==='Enter'&&e.target===r){play(r.dataset.play);return paint(1)}
if(e.key===' '&&!e.target.matches('button')){e.preventDefault();DO.toggle();paint(1)}
if(NAV[e.key-1]){S.scr=NAV[e.key-1][0];paint()}
if(e.key==='/'){e.preventDefault();$('#q')?.focus()}});
setInterval(()=>{if(!S.on)return;S.pos++;if(S.pos>=cur().s){step(1);paint(1)}else{tick();S.ontick?.()}},1000);
// The page around a mockup may set its own theme; the switch here wins.
new MutationObserver(()=>{if(document.documentElement.dataset.theme!==S.th)document.documentElement.dataset.theme=S.th}).observe(document.documentElement,{attributes:true,attributeFilter:['data-theme']});
addEventListener('resize',()=>paint(1));
// A mockup with its own screens (crate.js) replaces what it needs here.
if(window.MOD){const m=window.MOD({A,ART,S,V,IC,LYR,LIST,art,ico,mm,ab,cur,key,heart,song,src,play,paint,tick});Object.assign(V,m.V);({side=side,bar=bar,right=right,NAV=NAV}=m);m.start?.()}
paint();
}
