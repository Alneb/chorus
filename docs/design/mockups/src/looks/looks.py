import json,random,os,re,sys,math
R="/tmp/claude-1000/s/416881413421/scratchpad/looks/"
B=dict(zip("copper letters field glass night orbit signal mar slow orchard bones paper piano blue quiet harbour".split(),"8de850068dedee8b5c4457da60ac0a4a 79c3305351a4057fdae1e3d808ff5683 4867463d6fea0c3927f3ece4582117cc 1240819c5097ff5d248c8053bb27250c 4b298516002dec4f3f45cc664fcb9742 0c1562b6a0e2b3a3bc89fbd0200db7e0 e9608480b171beb5ebde6c633a66ce14 205aedb36e74014c4e871cdf7c188f79 d3599ecf99987ac4ba65fe61f6df5ba8 e50c6243c203a0c1692cecae9f1c7e84 bdfc5b9cbdeee1418dbc198ae7d3b080 a1a5f0fe7a30aa6ddc14210bbb7591ab 05c7882caea69312715f3eb59eb5aa9a bb420e7b6baaa9faf8b1ba555afda51b 90180ebee34100670d1d09f96d1b5c42 14a86192042a90d3147c6c446055833f".split()))
AL=dict(glass=("Glasshouse","Ivory Static"),orbit=("Low Orbit","Kestrel Division"),piano=("Piano for Empty Rooms","Noor Valente"),copper=("Copper Sun","Dahlia Okoye"),blue=("Blue Hour Sessions","Old Tannery Quintet"),harbour=("Harbour Lights","The Paper Lanterns"),slow=("Slow Weather","Marrow &amp; Pine"),bones=("Good Bones","Mira Holloway"),letters=("Letters I Kept","Dahlia Okoye"),quiet=("Every Quiet Machine","The Paper Lanterns"),mar=("Mar de Fondo","Las Horas"),paper=("Paperback Summer","Mira Holloway"),orchard=("The Orchard Tapes","Marrow &amp; Pine"),night=("Night Bus Atlas","Ivory Static"),signal=("Signal / Noise","Kestrel Division"),field=("A Field Guide to Small Hours","Fennimore"))
TR=[("Golden Bones","4:30"),("Summer Hours","2:15"),("Winter Window","3:59"),("Winter Garden","3:17"),("Electric Station","3:36"),("Silent Lines","3:56"),("Silent Tide","4:34"),("Glass Lanterns","2:13")]
K="bg side line ink dim acc on field onf fdim".split()
def P(name,*v,**k): return dict(zip(K,v),name=name,**k)
T={
"chalk":(P("Chalk","#ffffff","#f0f2f1","#d9dddb","#141716","#5a615e","#1d46f0","#ffffff","#1d46f0","#ffffff","#d5defd"),
         P("Chalk, dark","#16181a","#1e2124","#33383c","#f1f3f4","#a6adb3","#86a6ff","#0b1433","#2546c4","#ffffff","#d0daff")),
"lagoon":(P("Lagoon","#f4faf8","#e2f0ec","#c6dcd6","#0b2b2c","#456364","#b93a1b","#ffffff","#0c5759","#effcf8","#b5dbd5"),
          P("Lagoon, dark","#08201f","#0e2c2b","#1e4442","#e6f7f3","#96bab5","#ff8c6b","#30100a","#0f6566","#effcf8","#bfe4de")),
"marigold":(P("Marigold","#ffffff","#f6f2e8","#e2dccb","#1c1a14","#655f50","#1c1a14","#ffc22e","#ffc22e","#1c1a14","#54471d"),
            P("Marigold, dark","#1a1814","#24211b","#3a362c","#f8f3e6","#b5ad99","#ffc22e","#1c1a14","#ffc22e","#1c1a14","#54471d")),
"plum":(P("Plum","#fdf6fb","#f5e6f1","#e4cbdd","#2c0f2b","#6f4c6c","#a3195b","#ffffff","#4a1548","#ffeefa","#dfb4da"),
        P("Plum, dark","#1f0c1f","#2b132b","#472747","#fdebf8","#c39fbf","#ff8fc0","#360a22","#5d1f5a","#ffeefa","#e4bfdf")),
"brick":(P("Brick","#fff7f4","#fbe7e0","#ecccc1","#33110b","#7a4d43","#b52a17","#ffffff","#b52a17","#fff3ef","#ffd3c8"),
         P("Brick, dark","#220f0b","#2f1712","#4e2b23","#ffece6","#cfa195","#ff8a70","#3a0c04","#a92c1a","#fff3ef","#ffd3c8")),
"mono":(P("Mono","#ffffff","#f2f2f2","#d8d8d8","#0c0c0c","#5c5c5c","#0c0c0c","#ffffff","#0c0c0c","#ffffff","#bdbdbd"),
        P("Mono, dark","#000000","#121212","#2c2c2c","#ffffff","#a8a8a8","#ffffff","#000000","#1c1c1c","#ffffff","#b8b8b8")),
}
TINT=dict(field="#7c2733",onf="#fff0f2",fdim="#efc3ca",facc="#6fe6ae",fon="#0a2a1b")
def tint(p): return {**p,**TINT}
def lum(h):
    c=[int(h[i:i+2],16)/255 for i in(1,3,5)]; c=[x/12.92 if x<=.04045 else((x+.055)/1.055)**2.4 for x in c]; return .2126*c[0]+.7152*c[1]+.0722*c[2]
def cr(a,b):
    a,b=sorted((lum(a),lum(b))); return (b+.05)/(a+.05)
for n,t in T.items():
    for p in t:
        for f,g in(("ink","bg"),("dim","bg"),("dim","side"),("acc","bg"),("acc","side"),("on","acc"),("onf","field"),("fdim","field")):
            if cr(p[f],p[g])<4.5: print("CONTRAST",p["name"],f,g,round(cr(p[f],p[g]),2))
HF='<path d="M12 20s-8-4.8-8-10.4A4.3 4.3 0 0 1 12 7.3a4.3 4.3 0 0 1 8 2.3C20 15.2 12 20 12 20z" fill="currentColor"/>'
IC=dict(loved=HF,home='<path d="M4 11l8-7 8 7v9h-5v-6H9v6H4z"/>',search='<circle cx="11" cy="11" r="6.5"/><path d="M16 16l5 5"/>',star='<path d="M12 3.5l2.6 5.4 5.9.8-4.3 4.1 1 5.9L12 16.9l-5.2 2.8 1-5.9L3.500 9.700l5.900-.8z"/>',album='<circle cx="12" cy="12" r="8.500"/><circle cx="12" cy="12" r="2.500"/>',artist='<circle cx="12" cy="8" r="4"/><path d="M4.500 20.500c1-4 4-6 7.500-6s6.500 2 7.500 6"/>',song='<path d="M9 18V5.500l10-2V16"/><circle cx="6.500" cy="18" r="2.500"/><circle cx="16.500" cy="16" r="2.500"/>',heart='<path d="M12 20s-8-4.800-8-10.400A4.300 4.300 0 0 1 12 7.300a4.300 4.300 0 0 1 8 2.300C20 15.200 12 20 12 20z"/>',tag='<path d="M4 4h8l8 8-8 8-8-8z"/><circle cx="8.500" cy="8.500" r="1.200"/>',pen='<path d="M4 20l1-4L16 5l3 3L8 19z"/>',clock='<circle cx="12" cy="12" r="8.500"/><path d="M12 7v5.500l3.500 2"/>',shuffle='<path d="M3 7h4l10 10h4M3 17h4l3-3M14 10l3-3h4M18.500 4.500L21 7l-2.500 2.500M18.500 14.500L21 17l-2.500 2.500"/>',repeat='<path d="M5 11V7h14M16 4l3 3-3 3M19 13v4H5M8 20l-3-3 3-3"/>',queue='<path d="M4 6h16M4 11h16M4 16h8"/><path d="M16 14.500v5l4-2.500z" fill="currentColor"/>',words='<path d="M4 5h16v11h-9l-4 4v-4H4zM8 9h8M8 12.500h5"/>',device='<rect x="3.500" y="4.500" width="17" height="11.500" rx="1.500"/><path d="M9 20h6"/>',vol='<path d="M4 9.500v5h3.500L12 18.500v-13L7.500 9.500zM15.500 9a4 4 0 0 1 0 6M18 6.500a7.500 7.500 0 0 1 0 11"/>',more='<g fill="currentColor" stroke="none"><circle cx="5.500" cy="12" r="1.700"/><circle cx="12" cy="12" r="1.700"/><circle cx="18.500" cy="12" r="1.700"/></g>',down='<path d="M5 9l7 7 7-7"/>',right='<path d="M9 5l7 7-7 7"/>',plus='<path d="M12 5v14M5 12h14"/>',lib='<path d="M5 4v16M10 4v16M14.500 4.500l4.500 15"/>',gear='<path d="M4 7h9M17 7h3M4 17h3M11 17h9"/><circle cx="15" cy="7" r="2"/><circle cx="9" cy="17" r="2"/>',save='<path d="M12 4v11M7 11l5 5 5-5M5 20h14"/>',sort='<path d="M4 7h16M4 12h11M4 17h6"/>',
play='<path d="M8 5v14l11-7z" fill="currentColor" stroke-linejoin="round"/>',pause='<g fill="currentColor" stroke="none"><rect x="6.500" y="5" width="4" height="14" rx="1"/><rect x="13.500" y="5" width="4" height="14" rx="1"/></g>',next='<path d="M6 6v12l9-6z" fill="currentColor"/><path d="M18 6v12"/>',prev='<path d="M18 6v12l-9-6z" fill="currentColor"/><path d="M6 6v12"/>')
def S(**k): return ";".join(f"{a.replace('_','-')}:{b}" for a,b in k.items())
def ic(n,s=20,w=1.7): return f'<svg aria-hidden="true" width="{s}" height="{s}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="{w}" stroke-linejoin="round" stroke-linecap="round" style="flex:none;display:block">{IC[n].replace("00 "," ") if 0 else IC[n]}</svg>'
def btn(n,label,s=20,c="inherit",box=44,extra=""): return f'<button aria-label="{label}" style="width:{box}px;height:{box}px;flex:none;border:0;padding:0;background:transparent;color:{c};display:flex;align-items:center;justify-content:center;{extra}">{ic(n,s)}</button>'
def rnd(n,label,d,bg,c,s=None): return f'<button aria-label="{label}" style="width:{d}px;height:{d}px;flex:none;border:0;padding:0;border-radius:50%;background:{bg};color:{c};display:flex;align-items:center;justify-content:center">{ic(n,s or int(d*.46))}</button>'
def cov(k,w,r=4,ex=""): return f'<img src="/_blob/{B[k]}" alt="{AL[k][0]}" style="width:{w};aspect-ratio:1;object-fit:cover;border-radius:{r}px;display:block;flex:none;{ex}">'
def two(a,b,p,fs=15,fs2=13,c=None,d=None): return f'<div style="min-width:0;flex:1"><div style="font-size:{fs}px;line-height:1.35;font-weight:600;color:{c or p["ink"]};overflow:hidden;text-overflow:ellipsis;white-space:nowrap">{a}</div><div style="font-size:{fs2}px;line-height:1.4;color:{d or p["dim"]};overflow:hidden;text-overflow:ellipsis;white-space:nowrap">{b}</div></div>'
def wave(w,h,on,off,frac=.42,n=None,seed=5):
    r=random.Random(seed); n=n or int(w/5); o=""
    for i in range(n):
        a=(.35+.65*abs(math.sin(i*.17)*math.cos(i*.051)))*(.6+.4*r.random()); bh=max(3,a*h); x=i*w/n
        o+=f'<rect x="{x:.1f}" y="{(h-bh)/2:.1f}" width="{w/n*.56:.1f}" height="{bh:.1f}" rx="1" fill="{on if i/n<frac else off}"/>'
    return f'<svg role="img" aria-label="Position in the song, 1:41 of 3:59" viewBox="0 0 {w} {h}" preserveAspectRatio="none" style="width:100%;height:{h}px;display:block">{o}</svg>'
def line(on,off,frac=42,h=3): return f'<div role="img" aria-label="Position in the song, 1:41 of 3:59" style="height:{h}px;background:{off}"><div style="width:{frac}%;height:100%;background:{on}"></div></div>'
def h2(t,p,right="",fs=20,c=None): return f'<div style="display:flex;align-items:center;justify-content:space-between;gap:16px;margin-bottom:14px"><h2 style="margin:0;font-size:{fs}px;line-height:1.2;font-weight:700;color:{c or p["ink"]}">{t}</h2>{right}</div>'
def link(t,p,c=None): return f'<a href="#" style="font-size:14px;font-weight:600;color:{c or p["dim"]};text-decoration:none">{t}</a>'
def tile(k,p,r=4,fs=15,play=False): return f'<a href="#" style="text-decoration:none;min-width:0;display:block">{cov(k,"100%",r)}<div style="margin-top:9px;display:flex">{two(*AL[k],p,fs)}</div></a>'
def grid(ks,n,p,gap=20,r=4,fs=15): return f'<div style="display:grid;grid-template-columns:repeat({n},minmax(0,1fr));gap:{gap+4}px {gap}px">{"".join(tile(k,p,r,fs) for k in ks)}</div>'
def pill(t,p,n=None,solid=False,bg=None,c=None,r=999,h=44): return f'<button style="height:{h}px;border:0;border-radius:{r}px;padding:0 {18 if n is None else 20}px 0 {18 if n is None else 15}px;background:{bg or (p["acc"] if solid else p["side"])};color:{c or (p["on"] if solid else p["ink"])};font-family:inherit;font-size:15px;font-weight:600;display:flex;align-items:center;gap:8px;flex:none">{ic(n,18) if n else ""}{t}</button>'
def tracks(p,n=8,fmt=True,hh=48,fs=15,phone=False,num=True):
    o=""
    for i,(t,l) in enumerate(TR[:n]):
        on=i==2; c=p["acc"] if on else p["ink"]
        left=f'<span style="width:{28 if phone else 36}px;flex:none;color:{p["acc"] if on else p["dim"]};font-size:14px;font-variant-numeric:tabular-nums">{ic("vol",18) if on else i+1}</span>'
        mid="" if phone or not fmt else f'<span style="width:96px;flex:none;font-size:13px;color:{p["dim"]}">{"FLAC" if i%3 else "Opus"}</span><span style="width:110px;flex:none;font-size:13px;color:{p["dim"]}">{[14,9,31,22,6,11,17,4][i]} plays</span>'
        love=btn("loved" if i in(1,2) else "heart",("Loved: " if i in(1,2) else "Love ")+t,18,p["acc"] if i in(1,2) else p["dim"],40) if not phone else ""
        o+=f'<div style="display:flex;align-items:center;height:{hh}px;border-top:1px solid {p["line"]};{"" if i else "border-top:0;"}">{left}<span style="flex:1;min-width:0;font-size:{fs}px;font-weight:600;color:{c};overflow:hidden;text-overflow:ellipsis;white-space:nowrap">{t}</span>{mid}{love}<span style="width:44px;flex:none;text-align:right;font-size:14px;color:{p["dim"]};font-variant-numeric:tabular-nums">{l}</span>{btn("more","More for "+t,18,p["dim"],44 if phone else 40,"margin-right:-10px;" if phone else "")}</div>'
    return o
def week(p,h=96,c=None,lab=None):
    v=[62,92,70,66,100,48,20]; d="Wed Thu Fri Sat Sun Mon Today".split()
    return f'<div style="display:grid;grid-template-columns:repeat(7,minmax(0,1fr));gap:8px;align-items:end">'+"".join(f'<div style="display:flex;flex-direction:column;gap:6px;justify-content:flex-end"><div style="height:{int(h*x/100)}px;border-radius:3px;background:{(c or p["acc"]) if i==6 else (lab or p["line"])}"></div><div style="font-size:13px;color:{p["dim"]};text-align:center">{y}</div></div>' for i,(x,y) in enumerate(zip(v,d)))+'</div>'
def fields(p,t):  # colours of anything that sits on the coloured field
    a=p.get("facc") or (p["onf"]); o=p.get("fon") or p["field"]
    return p["field"],p["onf"],p["fdim"],a,o
FONT={"A":("Onest","Onest:wght@400;500;600;700;800"),"B":("Gabarito","Gabarito:wght@400;500;600;700;800"),"C":("Archivo","Archivo:wght@400;500;600;700;800")}
# ---------------------------------------------------------------- A: Edge
def navA(p,cur):
    def it(n,t):
        on=t==cur
        return f'<a href="#" style="height:36px;padding:0 12px;border-radius:6px;display:flex;align-items:center;gap:12px;text-decoration:none;font-size:15px;font-weight:{700 if on else 500};color:{p["ink"]};background:{p["line"] if on else "transparent"}">{ic(n,19)}{t}</a>'
    pl="".join(f'<a href="#" style="height:44px;padding:0 12px;display:flex;align-items:center;gap:10px;text-decoration:none">{cov(k,"32px",3)}{two(t,s,p,14,13)}</a>' for k,t,s in(("orchard","Focus","48 songs"),("night","Road home","112 songs"),("mar","Sunday kitchen","36 songs"),("paper","Rain","21 songs")))
    return f'''<nav aria-label="Main" style="width:236px;flex:none;background:{p["side"]};padding:18px 12px 12px;box-sizing:border-box;display:flex;flex-direction:column;gap:16px;border-right:1px solid {p["line"]}">
<div style="font-size:22px;font-weight:800;padding:0 12px;letter-spacing:-.02em">chorus</div>
<button style="height:40px;border:1px solid {p["line"]};background:{p["bg"]};border-radius:6px;color:{p["dim"]};font-family:inherit;font-size:14px;display:flex;align-items:center;gap:10px;padding:0 11px">{ic("search",18)}Search everything</button>
<div>{it("home","Home")}{it("star","Discover")}{it("clock","History")}</div>
<div><div style="font-size:13px;color:{p["dim"]};padding:0 12px 6px">Library</div>{it("album","Albums")}{it("artist","Artists")}{it("song","Songs")}{it("heart","Loved")}{it("tag","Genres")}</div>
<div style="flex:1;overflow:hidden"><div style="display:flex;justify-content:space-between;align-items:center;padding:0 0 2px 12px;font-size:13px;color:{p["dim"]}">Playlists{btn("plus","New playlist",18,p["dim"],36)}</div>{pl}</div>
<div style="border-top:1px solid {p["line"]};padding:10px 0 0 12px;display:flex;align-items:center;justify-content:space-between;font-size:14px;font-weight:600">demo{btn("gear","Settings, downloads and server",19,p["dim"],40)}</div></nav>'''
def barA(p,t):
    if t: f,c,d,a,o=fields(p,t)
    else: f,c,d,a,o=p["side"],p["ink"],p["dim"],p["acc"],p["on"]
    off=d+"55"
    return f'''<section aria-label="Player" style="background:{f};color:{c};flex:none">{line(a,off,42,4)}<div style="height:84px;display:grid;grid-template-columns:minmax(0,1fr) auto minmax(0,1fr);align-items:center;gap:24px;padding-right:20px">
<div style="display:flex;align-items:center;gap:14px;min-width:0">{cov("glass","84px",0)}<div style="min-width:0">{two("Winter Window","Ivory Static, Glasshouse",p,16,14,c,d)}</div>{btn("loved","Loved",20,a)}</div>
<div style="display:flex;align-items:center;gap:6px"><span style="font-size:13px;color:{d};width:40px;font-variant-numeric:tabular-nums">1:41</span>{btn("shuffle","Shuffle",19,d)}{btn("prev","Previous",22)}{rnd("pause","Pause",52,a,o)}{btn("next","Next",22)}{btn("repeat","Repeat",19,d)}<span style="font-size:13px;color:{d};width:40px;text-align:right;font-variant-numeric:tabular-nums">3:59</span></div>
<div style="display:flex;align-items:center;justify-content:flex-end;gap:2px"><button style="height:44px;border:0;background:transparent;color:{c};font-family:inherit;font-size:14px;font-weight:600;display:flex;align-items:center;gap:8px">{ic("device",19)}Kitchen</button>{btn("vol","Volume",20,c)}<div role="img" aria-label="Volume 70 percent" style="width:84px;margin-right:10px">{line(c,off,70)}</div>{btn("words","Lyrics",20,c)}{btn("queue","Queue",20,c)}</div></div></section>'''
def A_home(p,t=0):
    last=[("glass","Winter Window"),("orbit","Amber Window"),("piano","Hollow Dust"),("copper","Broken Birds"),("blue","Slow River")]
    rows="".join(f'<div style="display:flex;align-items:center;gap:14px;height:56px;border-top:1px solid {p["line"]}">{cov(k,"40px",3)}{two(s,AL[k][1],p)}<span style="font-size:14px;color:{p["dim"]}">{n} plays</span></div>' for (k,s),n in zip(last,(31,27,24,19,17)))
    return shell(p,navA(p,"Home")+f'''<main style="flex:1;min-width:0;padding:28px 36px 0;overflow:hidden">
<div style="display:flex;align-items:center;justify-content:space-between;margin-bottom:22px"><h1 style="margin:0;font-size:32px;line-height:1.1;font-weight:800;letter-spacing:-.02em">Tuesday morning</h1>{pill("Shuffle everything",p,"shuffle",True,r=8)}</div>
{h2("Back to these",p,link("Show all",p))}{grid(["orbit","piano","copper","blue","harbour","slow"],6,p,18)}
<div style="display:grid;grid-template-columns:minmax(0,1.6fr) minmax(0,1fr);gap:48px;margin-top:34px"><section>{h2("Most played this month",p,link("Play these",p,p["acc"]))}{rows}</section><section>{h2("Your week",p,link("Statistics",p))}<p style="margin:0 0 18px;font-size:15px;color:{p["dim"]}">171 songs, mostly Marrow &amp; Pine</p>{week(p,110)}</section></div></main>''',barA(p,t),"A")
def A_album(p,t=0):
    if t: f,c,d,a,o=fields(p,t)
    else: f,c,d,a,o=p["bg"],p["ink"],p["dim"],p["acc"],p["on"]
    return shell(p,navA(p,"Albums")+f'''<main style="flex:1;min-width:0;overflow:hidden"><header style="background:{f};color:{c};display:flex;gap:32px;align-items:stretch;{'' if t else 'border-bottom:1px solid '+p["line"]}">{cov("glass","272px",0)}<div style="display:flex;flex-direction:column;justify-content:flex-end;padding:0 0 26px;gap:12px;flex:1"><h1 style="margin:0;font-size:52px;line-height:1;font-weight:800;letter-spacing:-.03em">Glasshouse</h1><p style="margin:0;font-size:16px;color:{d}"><b style="color:{c}">Ivory Static</b>, 2020, 8 songs, 28 minutes</p><div style="display:flex;align-items:center;gap:4px;margin-top:8px"><span style="margin-right:12px">{pill("Play",p,"play",bg=a,c=o,r=8)}</span>{btn("shuffle","Shuffle",21)}{btn("heart","Love this album",21)}{btn("save","Keep offline",21)}{btn("more","More",21)}</div></div></header>
<div style="padding:12px 36px 0"><div>{tracks(p)}</div></div></main>''',barA(p,t),"A")
def shell(p,mid,bar,look): return f'<div style="width:1440px;height:900px;box-sizing:border-box;background:{p["bg"]};color:{p["ink"]};font-family:{FONT[look][0]},system-ui,sans-serif;display:flex;flex-direction:column;overflow:hidden"><div style="flex:1;min-height:0;display:flex">{mid}</div>{bar}</div>'
# phone
def phone(p,look,body,foot="",bg=None,c=None): return f'<div style="width:390px;height:844px;box-sizing:border-box;background:{bg or p["bg"]};color:{c or p["ink"]};font-family:{FONT[look][0]},system-ui,sans-serif;display:flex;flex-direction:column;overflow:hidden"><div style="flex:1;min-height:0;overflow:hidden">{body}</div>{foot}</div>'
def footA(p,cur,t):
    if t: f,c,d,a,o=fields(p,t)
    else: f,c,d,a,o=p["side"],p["ink"],p["dim"],p["acc"],p["on"]
    tab="".join(f'<a href="#" style="flex:1;height:56px;display:flex;flex-direction:column;align-items:center;justify-content:center;gap:4px;text-decoration:none;font-size:13px;font-weight:{700 if x==cur else 500};color:{p["ink"] if x==cur else p["dim"]}">{ic(n,22,2.2 if x==cur else 1.6)}{x}</a>' for n,x in(("home","Home"),("search","Search"),("lib","Library")))
    return f'''<div style="flex:none"><section aria-label="Player" style="background:{f};color:{c}">{line(a,d+"55",42)}<div style="display:flex;align-items:center;height:60px;padding-right:8px;gap:12px">{cov("glass","60px",0)}{two("Winter Window","Ivory Static, on Kitchen",p,15,13,c,d)}{btn("pause","Pause",24)}{btn("next","Next",22)}</div></section><nav aria-label="Main" style="display:flex;background:{p["side"]};padding-bottom:18px;{'' if t else 'border-top:1px solid '+p["line"]}">{tab}</nav></div>'''
def A_phome(p,t=0):
    rec="".join(f'<a href="#" style="display:flex;align-items:center;gap:10px;background:{p["side"]};border-radius:4px;overflow:hidden;text-decoration:none;padding-right:8px">{cov(k,"56px",0)}<span style="font-size:14px;line-height:1.25;font-weight:600;color:{p["ink"]}">{AL[k][0]}</span></a>' for k in("orbit","piano","copper","blue","harbour","slow"))
    return phone(p,"A",f'''<div style="padding:22px 16px 0"><div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:14px"><h1 style="margin:0;font-size:26px;font-weight:800;letter-spacing:-.02em">Tuesday morning</h1>{btn("gear","Settings",22,p["ink"])}</div>
<div style="display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:8px;margin-bottom:28px">{rec}</div>{h2("Most played",p,link("Play these",p,p["acc"]),19)}<div style="display:grid;grid-template-columns:repeat(3,140px);gap:12px;margin-bottom:28px">{"".join(tile(k,p,4,14) for k in("bones","letters","quiet"))}</div>{h2("Your week",p,link("171 songs",p),19)}{week(p,64)}</div>''',footA(p,"Home",t))
def plist(p,ks,r=4): return "".join(f'<a href="#" style="display:flex;align-items:center;gap:14px;height:68px;text-decoration:none;color:{p["dim"]}">{cov(k,"52px",r)}{two(*AL[k],p,16,14)}{ic("right",18)}</a>' for k in ks)
def A_plib(p,t=0):
    seg="".join(f'<a href="#" style="padding:11px 0;font-size:16px;text-decoration:none;font-weight:{700 if i==0 else 500};color:{p["ink"] if i==0 else p["dim"]};border-bottom:3px solid {p["acc"] if i==0 else "transparent"}">{x}</a>' for i,x in enumerate(("Albums","Artists","Songs","Loved","Playlists")))
    return phone(p,"A",f'''<div style="padding:22px 16px 0"><div style="display:flex;justify-content:space-between;align-items:center"><h1 style="margin:0;font-size:26px;font-weight:800;letter-spacing:-.02em">Library</h1><button style="border:0;background:transparent;height:44px;color:{p["dim"]};font-family:inherit;font-size:14px;font-weight:600;display:flex;gap:8px;align-items:center">{ic("sort",18)}Title</button></div></div><div style="display:flex;gap:22px;padding:0 16px;border-bottom:1px solid {p["line"]}">{seg}</div><div style="padding:16px">{grid(["orbit","piano","copper","blue","harbour","slow"],2,p,14)}</div>''',footA(p,"Library",t))
def trans(c,d,a,o,big=72): return f'<div style="display:flex;align-items:center;justify-content:space-between">{btn("shuffle","Shuffle",22,d,48)}{btn("prev","Previous",30,c,56)}{rnd("pause","Pause",big,a,o)}{btn("next","Next",30,c,56)}{btn("repeat","Repeat",22,d,48)}</div>'
def times(d): return f'<div style="display:flex;justify-content:space-between;font-size:13px;color:{d};font-variant-numeric:tabular-nums;margin-top:8px"><span>1:41</span><span>3:59</span></div>'
def low(c): return f'<div style="display:flex;align-items:center;justify-content:space-between"><button style="height:48px;padding:0;border:0;background:transparent;color:{c};font-family:inherit;font-size:15px;font-weight:600;display:flex;align-items:center;gap:10px">{ic("device",21)}Kitchen</button><div style="display:flex;gap:6px">{btn("words","Lyrics",22,c,48)}{btn("queue","Queue",22,c,48)}</div></div>'
def A_pnow(p,t=0):
    if t: f,c,d,a,o=fields(p,t)
    else: f,c,d,a,o=p["bg"],p["ink"],p["dim"],p["acc"],p["on"]
    return phone(p,"A",f'''<div style="display:flex;align-items:center;justify-content:space-between;height:52px;padding:0 8px">{btn("down","Close the player",25,c)}<span style="font-size:15px;font-weight:600">Glasshouse</span>{btn("more","More",23,c)}</div>{cov("glass","390px",0)}<div style="padding:20px 22px 0;display:flex;flex-direction:column;gap:20px"><div style="display:flex;align-items:center">{two("Winter Window","Ivory Static, Glasshouse",p,26,16,c,d)}{btn("loved","Loved",26,a,48)}</div><div>{wave(346,44,a,d+"66")}{times(d)}</div>{trans(c,d,a,o)}<div style="border-top:1px solid {d}44;padding-top:10px">{low(c)}</div></div>''',bg=f,c=c).replace("width:390px;","width:390px;position:relative;",1)
# ---------------------------------------------------------------- B: Band
def topB(p,cur,t):
    f,c,d,a,o=fields(p,t)
    tabs="".join(f'<a href="#" style="font-size:17px;font-weight:{700 if x==cur else 500};color:{c if x==cur else d};text-decoration:none;height:68px;display:flex;align-items:center;border-bottom:4px solid {a if x==cur else "transparent"};box-sizing:border-box;padding-top:4px">{x}</a>' for x in("Home","Library","Playlists","Discover","History"))
    return f'<header style="display:flex;align-items:center;gap:32px;padding:0 48px;color:{c}"><div style="font-size:28px;font-weight:800">chorus</div><nav aria-label="Main" style="display:flex;gap:28px;flex:1">{tabs}</nav><button style="width:300px;height:44px;border:0;border-radius:22px;background:{c};color:{f};font-family:inherit;font-size:15px;display:flex;align-items:center;gap:10px;padding:0 16px">{ic("search",19)}Songs, albums, artists</button>{btn("gear","Settings, downloads and server",22,c)}</header>'
def barB(p,t):
    f,c,d,a,o=fields(p,t)
    return f'''<section aria-label="Player" style="background:{f};color:{c};flex:none;height:100px;padding:0 48px;display:grid;grid-template-columns:320px minmax(0,1fr) 300px;gap:32px;align-items:center"><div style="display:flex;align-items:center;gap:14px;min-width:0">{cov("glass","68px",10)}{two("Winter Window","Ivory Static",p,18,15,c,d)}{btn("loved","Loved",22,a)}</div>
<div style="display:flex;align-items:center;gap:6px">{btn("prev","Previous",24)}{rnd("pause","Pause",60,a,o)}{btn("next","Next",24)}<span style="font-size:14px;color:{d};width:44px;text-align:right">1:41</span><div style="flex:1;margin:0 10px">{wave(420,44,a,d+"66",n=84)}</div><span style="font-size:14px;color:{d};width:40px">3:59</span></div>
<div style="display:flex;align-items:center;justify-content:flex-end;gap:2px"><button style="height:44px;border:0;background:transparent;color:{c};font-family:inherit;font-size:16px;font-weight:600;display:flex;align-items:center;gap:8px">{ic("device",21)}Kitchen</button>{btn("vol","Volume",22,c)}{btn("words","Lyrics",22,c)}{btn("queue","Queue, shuffle and repeat",22,c)}</div></section>'''
def B_home(p,t=0):
    f,c,d,a,o=fields(p,t)
    return shell(p,f'''<div style="flex:1;min-width:0;display:flex;flex-direction:column"><div style="background:{f};flex:none">{topB(p,"Home",t)}<div style="display:flex;justify-content:space-between;align-items:flex-end;padding:20px 48px 0;color:{c};gap:40px"><div style="padding-bottom:44px"><p style="margin:0 0 6px;font-size:18px;color:{d}">Tuesday morning, back to</p><h1 style="margin:0;font-size:60px;line-height:1;font-weight:800">Low Orbit</h1><p style="margin:10px 0 24px;font-size:18px;color:{d}">Kestrel Division, song 4 of 11</p><div style="display:flex;gap:12px">{pill("Carry on",p,"play",bg=a,c=o,h=52)}{pill("Shuffle everything",p,"shuffle",bg="transparent",c=c,h=52)}</div></div><div style="display:flex;gap:20px;align-items:flex-end">{cov("orbit","300px",0,"border-radius:14px 14px 0 0")}{cov("piano","220px",0,"border-radius:14px 14px 0 0")}{cov("copper","220px",0,"border-radius:14px 14px 0 0")}</div></div></div>
<main style="padding:32px 48px 0;overflow:hidden;display:grid;grid-template-columns:minmax(0,1fr) 340px;gap:56px"><section>{h2("Most played this month",p,link("Play these",p,p["acc"]),24)}{grid(["blue","harbour","slow","bones","quiet"],5,p,20,10,16)}</section><section>{h2("Your week",p,link("Statistics",p),24)}<p style="margin:0 0 18px;font-size:16px;color:{p["dim"]}">171 songs, mostly Marrow &amp; Pine</p>{week(p,120)}</section></main></div>''',barB(p,t),"B")
def B_album(p,t=0):
    f,c,d,a,o=fields(p,t)
    more="".join(f'<a href="#" style="display:flex;align-items:center;gap:14px;text-decoration:none">{cov(k,"72px",10)}{two(AL[k][0],y,p,17,15)}</a>' for k,y in(("night","2023"),("signal","2018"),("mar","2016")))
    return shell(p,f'''<div style="flex:1;min-width:0;display:flex;flex-direction:column"><div style="background:{f};flex:none;height:300px">{topB(p,"Library",t)}<div style="padding:24px 48px 0 448px;color:{c}"><h1 style="margin:0;font-size:64px;line-height:1;font-weight:800">Glasshouse</h1><p style="margin:12px 0 24px;font-size:18px;color:{d}"><b style="color:{c}">Ivory Static</b>, 2020, 8 songs, 28 minutes</p><div style="display:flex;align-items:center;gap:6px"><span style="margin-right:10px">{pill("Play",p,"play",bg=a,c=o,h=52)}</span>{btn("shuffle","Shuffle",23)}{btn("heart","Love this album",23)}{btn("save","Keep offline",23)}{btn("more","More",23)}</div></div></div>
<main style="padding:0 48px;display:grid;grid-template-columns:352px minmax(0,1fr);gap:48px;overflow:hidden"><div style="margin-top:-208px">{cov("glass","352px",14)}<h2 style="font-size:20px;margin:28px 0 14px">More by Ivory Static</h2><div style="display:flex;flex-direction:column;gap:12px">{more}</div></div><div style="padding-top:14px">{tracks(p,8,hh=56,fs=17)}</div></main></div>''',barB(p,t),"B").replace("overflow:hidden\"><div style=\"margin-top:-208px\"","\"><div style=\"margin-top:-208px\"")
def footB(p,cur,t):
    f,c,d,a,o=fields(p,t)
    tab="".join(f'<a href="#" style="flex:1;height:58px;display:flex;flex-direction:column;align-items:center;justify-content:center;gap:3px;text-decoration:none;font-size:14px;font-weight:{700 if x==cur else 500};color:{c if x==cur else d}">{ic(n,23,2.3 if x==cur else 1.6)}{x}</a>' for n,x in(("home","Home"),("search","Search"),("lib","Library")))
    return f'<div style="flex:none;background:{f};color:{c}"><section aria-label="Player" style="display:flex;align-items:center;height:76px;padding:0 14px 0 16px;gap:12px">{cov("glass","52px",10)}{two("Winter Window","Ivory Static, on Kitchen",p,17,14,c,d)}{btn("next","Next",24)}{rnd("pause","Pause",52,a,o)}</section>{line(a,d+"55",42,2)}<nav aria-label="Main" style="display:flex;padding-bottom:18px">{tab}</nav></div>'
def B_phome(p,t=0):
    f,c,d,a,o=fields(p,t)
    return phone(p,"B",f'''<div style="background:{f};color:{c};padding:16px 20px 0"><div style="display:flex;justify-content:space-between;align-items:center"><span style="font-size:24px;font-weight:800">chorus</span>{btn("gear","Settings",23,c,44,"margin-right:-10px;")}</div><p style="margin:10px 0 4px;font-size:16px;color:{d}">Tuesday morning, back to</p><h1 style="margin:0 0 16px;font-size:42px;line-height:1;font-weight:800">Low Orbit</h1><div style="display:flex;gap:16px;align-items:flex-end">{cov("orbit","196px",0,"border-radius:14px 14px 0 0")}<div style="padding-bottom:20px"><p style="margin:0 0 12px;font-size:15px;line-height:1.4;color:{d}">Kestrel Division<br>Song 4 of 11</p>{pill("Carry on",p,"play",bg=a,c=o,h=50)}</div></div></div><div style="padding:22px 20px 0">{h2("Most played",p,link("Play these",p,p["acc"]),22)}<div style="display:grid;grid-template-columns:repeat(3,136px);gap:12px">{"".join(tile(k,p,10,15) for k in("bones","letters","quiet"))}</div><div style="margin-top:22px">{h2("Your week",p,link("171 songs",p),22)}{week(p,40)}</div></div>''',footB(p,"Home",t))
def B_plib(p,t=0):
    f,c,d,a,o=fields(p,t)
    seg="".join(f'<a href="#" style="height:44px;display:flex;align-items:center;font-size:17px;text-decoration:none;font-weight:{700 if i==0 else 500};color:{c if i==0 else d};border-bottom:4px solid {a if i==0 else "transparent"}">{x}</a>' for i,x in enumerate(("Albums","Artists","Songs","Loved","Playlists")))
    return phone(p,"B",f'''<div style="background:{f};color:{c};padding:20px 20px 0"><div style="display:flex;justify-content:space-between;align-items:center"><h1 style="margin:0;font-size:36px;font-weight:800">Library</h1>{btn("sort","Sort: title",23,c,44,"margin-right:-10px;")}</div><div style="display:flex;gap:22px;margin-top:8px">{seg}</div></div><div style="padding:10px 20px">{plist(p,["orbit","piano","copper","blue","harbour","slow","bones","letters"],10)}</div>''',footB(p,"Library",t))
def B_pnow(p,t=0):
    f,c,d,a,o=fields(p,t)
    return phone(p,"B",f'''<div style="padding:14px 24px 0;display:flex;flex-direction:column;gap:18px"><div style="display:flex;align-items:center;justify-content:space-between;margin:0 -12px">{btn("down","Close the player",26,c)}<span style="font-size:16px;font-weight:600">Glasshouse</span>{btn("more","More",24,c)}</div>{cov("glass","342px",18)}<div style="display:flex;align-items:center">{two("Winter Window","Ivory Static",p,32,18,c,d)}{btn("loved","Loved",28,a,48)}</div><div>{wave(342,48,a,d+"66",n=62)}{times(d)}</div>{trans(c,d,a,o,84)}{low(c)}</div>''',bg=f,c=c)
# ---------------------------------------------------------------- C: Deck
def deckC(p,t):
    f,c,d,a,o=fields(p,t)
    q="".join(f'<div style="display:flex;align-items:center;height:46px;gap:12px;border-top:1px solid {d}55"><span style="flex:1;font-size:15px;font-weight:600">{x}</span><span style="font-size:14px;color:{d}">{l}</span></div>' for x,l in TR[3:6])
    return f'''<section aria-label="Player" style="width:400px;flex:none;background:{f};color:{c};display:flex;flex-direction:column">{cov("glass","400px",0)}<div style="padding:18px 24px 0;display:flex;flex-direction:column;gap:14px;flex:1;overflow:hidden"><div style="display:flex;align-items:center">{two("Winter Window","Ivory Static, Glasshouse",p,26,15,c,d)}{btn("loved","Loved",23,a)}</div><div>{wave(352,38,a,d+"77",n=70)}{times(d)}</div>{trans(c,d,a,o,64)}<div style="display:flex;align-items:center;gap:6px"><button style="height:44px;padding:0;border:0;background:transparent;color:{c};font-family:inherit;font-size:15px;font-weight:600;display:flex;align-items:center;gap:8px">{ic("device",20)}Kitchen</button>{btn("vol","Volume",20,c,44,"margin-left:auto;")}<div role="img" aria-label="Volume 70 percent" style="width:110px">{line(c,d+"55",70,4)}</div>{btn("words","Lyrics",20,c)}</div><div><div style="display:flex;justify-content:space-between;font-size:15px;font-weight:700;padding-bottom:8px"><span>Next</span><span style="font-weight:500;color:{d}">5 songs</span></div>{q}</div></div></section>'''
def topC(p,cur):
    tabs="".join(f'<a href="#" style="font-size:16px;font-weight:{800 if x==cur else 500};color:{p["ink"] if x==cur else p["dim"]};text-decoration:none;height:60px;display:flex;align-items:center;border-bottom:3px solid {p["ink"] if x==cur else "transparent"};box-sizing:border-box">{x}</a>' for x in("Home","Albums","Artists","Songs","Playlists","Discover","History"))
    return f'<header style="display:flex;align-items:center;gap:26px;padding:0 24px 0 36px;border-bottom:1px solid {p["line"]}"><nav aria-label="Main" style="display:flex;gap:26px;flex:1">{tabs}</nav><button style="height:40px;width:210px;border:0;border-radius:4px;background:{p["side"]};color:{p["dim"]};font-family:inherit;font-size:15px;display:flex;align-items:center;gap:10px;padding:0 12px">{ic("search",18)}Search</button>{btn("gear","Settings, downloads and server",20,p["ink"])}</header>'
def C_home(p,t=0):
    rows="".join(f'<div style="display:flex;align-items:center;gap:14px;height:54px;border-top:1px solid {p["line"]}">{cov(k,"38px",2)}{two(s,AL[k][1],p)}<span style="font-size:14px;color:{p["dim"]}">{n} plays</span></div>' for k,s,n in(("orbit","Amber Window",27),("piano","Hollow Dust",24),("copper","Broken Birds",19),("blue","Slow River",17)))
    return shell(p,deckC(p,t)+f'''<div style="flex:1;min-width:0">{topC(p,"Home")}<main style="padding:28px 36px 0"><div style="display:flex;align-items:center;justify-content:space-between;margin-bottom:20px"><h1 style="margin:0;font-size:36px;line-height:1.05;font-weight:800;letter-spacing:-.02em">Tuesday morning</h1>{pill("Shuffle everything",p,"shuffle",True,r=4)}</div>{h2("Back to these",p,link("Show all",p))}{grid(["orbit","piano","copper","blue","harbour"],5,p,18,2)}<div style="display:grid;grid-template-columns:minmax(0,1.4fr) minmax(0,1fr);gap:44px;margin-top:32px"><section>{h2("Most played this month",p,link("Play these",p,p["ink"]))}{rows}</section><section>{h2("Your week",p,link("Statistics",p))}<p style="margin:0 0 18px;font-size:15px;color:{p["dim"]}">171 songs, mostly Marrow &amp; Pine</p>{week(p,120)}</section></div></main></div>''',"","C")
def C_album(p,t=0):
    return shell(p,deckC(p,t)+f'''<div style="flex:1;min-width:0">{topC(p,"Albums")}<main style="padding:28px 36px 0"><div style="display:flex;gap:28px;align-items:flex-end;margin-bottom:20px">{cov("glass","190px",2)}<div style="flex:1"><h1 style="margin:0;font-size:52px;line-height:1;font-weight:800;letter-spacing:-.03em">Glasshouse</h1><p style="margin:10px 0 18px;font-size:16px;color:{p["dim"]}"><b style="color:{p["ink"]}">Ivory Static</b>, 2020, 8 songs, 28 minutes</p><div style="display:flex;align-items:center;gap:4px"><span style="margin-right:10px">{pill("Play",p,"play",True,r=4)}</span>{btn("shuffle","Shuffle",21)}{btn("heart","Love this album",21)}{btn("save","Keep offline",21)}{btn("more","More",21)}</div></div></div>{tracks(p,8,hh=50)}<h2 style="font-size:20px;margin:22px 0 12px">More by Ivory Static</h2><div style="display:flex;gap:36px">{"".join(f'<a href="#" style="display:flex;align-items:center;gap:12px;text-decoration:none">{cov(k,"56px",2)}{two(AL[k][0],y,p)}</a>' for k,y in(("night","2023"),("signal","2018"),("mar","2016")))}</div></main></div>''',"","C")
def footC(p,t):
    f,c,d,a,o=fields(p,t)
    return f'''<section aria-label="Player" style="flex:none;background:{f};color:{c}">{line(a,d+"55",42,4)}<div style="padding:14px 16px 26px;display:flex;align-items:center;gap:14px">{cov("glass","84px",2)}<div style="flex:1;min-width:0">{two("Winter Window","Ivory Static, on Kitchen",p,17,14,c,d)}<div style="display:flex;align-items:center;margin:4px 0 0 -10px">{btn("prev","Previous",24)}{btn("next","Next",24)}{btn("queue","Queue",22)}{btn("loved","Loved",22,a)}</div></div>{rnd("pause","Pause",64,a,o)}</div></section>'''
def ptabC(p,cur): return f'<nav aria-label="Main" style="display:flex;gap:22px;padding:6px 18px 0;border-bottom:1px solid {p["line"]};overflow:hidden">'+"".join(f'<a href="#" style="height:50px;flex:none;display:flex;align-items:center;font-size:17px;text-decoration:none;font-weight:{800 if x==cur else 500};color:{p["ink"] if x==cur else p["dim"]};border-bottom:3px solid {p["ink"] if x==cur else "transparent"}">{x}</a>' for x in("Home","Search","Albums","Artists","Songs","Playlists"))+'</nav>'
def C_phome(p,t=0): return phone(p,"C",f'''{ptabC(p,"Home")}<div style="padding:20px 18px 0"><div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:14px"><h1 style="margin:0;font-size:28px;font-weight:800;letter-spacing:-.02em">Tuesday morning</h1>{btn("gear","Settings",22,p["ink"],44,"margin-right:-10px;")}</div>{h2("Back to these",p,link("Show all",p),19)}<div style="display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:16px 12px;margin-bottom:26px">{"".join(tile(k,p,2,14) for k in("orbit","piano","copper","blue","harbour","slow"))}</div>{h2("Your week",p,link("171 songs",p),19)}{week(p,70)}</div>''',footC(p,t))
def C_plib(p,t=0): return phone(p,"C",f'''{ptabC(p,"Albums")}<div style="padding:12px 18px 0"><div style="display:flex;justify-content:space-between;align-items:center;font-size:15px;color:{p["dim"]}">16 albums<button style="border:0;background:transparent;height:44px;padding:0;color:{p["ink"]};font-family:inherit;font-size:15px;font-weight:600;display:flex;gap:8px;align-items:center">{ic("sort",18)}Title</button></div>{plist(p,["orbit","piano","copper","blue","harbour","slow","bones","letters","quiet"],2)}</div>''',footC(p,t))
def C_pnow(p,t=0):
    f,c,d,a,o=fields(p,t)
    q="".join(f'<div style="display:flex;align-items:center;height:48px;gap:12px;border-top:1px solid {d}55"><span style="flex:1;font-size:16px;font-weight:600">{x}</span><span style="font-size:14px;color:{d}">{l}</span></div>' for x,l in TR[3:7])
    return phone(p,"C",f'''<div style="display:flex">{cov("glass","246px",0)}<div style="flex:1;display:flex;flex-direction:column;justify-content:space-between;align-items:flex-end;padding:12px 10px 6px">{btn("down","Close the player",26,c)}<div style="display:flex;flex-direction:column">{btn("loved","Loved",25,a,50)}{btn("words","Lyrics",23,c,50)}{btn("more","More",23,c,50)}</div></div></div><div style="padding:18px 20px 0;display:flex;flex-direction:column;gap:18px">{two("Winter Window","Ivory Static, Glasshouse",p,32,17,c,d)}<div>{wave(350,56,a,d+"77",n=64)}{times(d)}</div>{trans(c,d,a,o,80)}<button style="height:48px;padding:0;border:0;background:transparent;color:{c};font-family:inherit;font-size:16px;font-weight:600;display:flex;align-items:center;gap:10px">{ic("device",21)}Playing on Kitchen</button><div><div style="display:flex;justify-content:space-between;font-size:16px;font-weight:700;padding-bottom:10px"><span>Next</span><span style="font-weight:500;color:{d}">5 songs</span></div>{q}</div></div>''',bg=f,c=c)
# ----------------------------------------------------------------
boards={};notes={};order=[]
def put(path,title,html,x,y,w,h,page,look):
    fam,q=FONT[look]
    src=f'''<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>{title}</title>
<script src="./support.js"></script>
</head>
<body>
<x-dc>
<helmet>
<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family={q}&display=swap">
<style>
body{{margin:0}}
</style>
</helmet>
{html}
</x-dc>
<script type="text/x-dc" data-dc-script data-props='{{"$preview":{{"width":{w},"height":{h}}}}}'>
class Component extends DCLogic {{
renderVals() {{ return {{}}; }}
}}
</script>
</body>
</html>
'''
    src=re.sub(r"(\d\.\d)00\b",r"\1",src)
    open(R+"project/"+path,"w").write(src); boards[path]=dict(x=x,y=y,w=w,h=h,title=title,page=page); order.append(path)
L={"A":("edge","Edge","chalk",(A_home,A_album,A_phome,A_plib,A_pnow)),"B":("band","Band","lagoon",(B_home,B_album,B_phome,B_plib,B_pnow)),"C":("deck","Deck","marigold",(C_home,C_album,C_phome,C_plib,C_pnow))}
SUB={"A":"Edge: panes meet at a line, the player is one strip along the bottom","B":"Band: colour runs across the top and bottom, no side menu","C":"Deck: the player is the left side of the window, nothing sits at the bottom"}
for k,(pg,nm,th,(ho,al,ph,pl,pn)) in L.items():
    li,dk=T[th]
    f=lambda s:("Main" if (k,s)==("A","home") else f"{nm}-{s}")+".dc.html"
    notes[pg+"-t"]=dict(x=0,y=-240,text=SUB[k],kind="title1",maxW=2960,page=pg)
    put(f("home"),"Home, light",ho(li),0,0,1440,900,pg,k); put(f("home-dark"),"Home, dark",ho(dk),1520,0,1440,900,pg,k)
    put(f("album"),"Album, no tint",al(dk),0,1020,1440,900,pg,k); put(f("album-tint"),"Album, tinted by its cover",al(tint(dk),1),1520,1020,1440,900,pg,k)
    for i,(s,t,h) in enumerate((("phone-home","Phone home, light",ph(li)),("phone-library","Phone library, light",pl(li)),("phone-home-dark","Phone home, dark",ph(dk)),("phone-player","Phone player, no tint",pn(dk)),("phone-player-tint","Phone player, tinted",pn(tint(dk),1)),("phone-player-light","Phone player, light",pn(li)))):
        put(f(s),t,h,i*470,2040,390,844,pg,k)
notes["themes-t"]=dict(x=0,y=-240,text="Six themes, light and dark: any of them works with any layout",kind="title1",maxW=2740,page="themes")
for i,(n,(li,dk)) in enumerate(T.items()):
    fn,lk=((A_phome,"A"),(B_phome,"B"),(C_phome,"C"))[i%3] if 0 else (B_phome,"B")
    put(f"Theme-{n}.dc.html",li["name"],fn(li),i*470,0,390,844,"themes",lk); put(f"Theme-{n}-dark.dc.html",dk["name"],fn(dk),i*470,964,390,844,"themes",lk)
json.dump(dict(v=3,createdOnFiles=dict(v=1,at="2026-12-22T10:00:00Z"),title="chorus: new looks",launch=dict(view="canvas",page="edge"),pages=[dict(id="edge",name="Edge"),dict(id="band",name="Band"),dict(id="deck",name="Deck"),dict(id="themes",name="Themes")],boards=boards,order=order,notes=notes,designSystems=[]),open(R+"project/canvas.json","w"),indent=1)
print(len(order),"boards")
