# На потом: свои цифры для виджета часов

Пользователю понравились (29.12.2026) цифры с макета экрана блокировки: `clock-digits-*.jpg` рядом.
Сделать из них стили виджета часов (`CLOCK_STYLES` в `src/widgets.rs`).

- **Жирный час, тонкие минуты**, без двоеточия: толщина 62 и 15 при высоте 400 и ширине цифры 190.
- **Одной толщины**: 40 и 40.
- Цвет — почти белый с оттенком обоев (0.90 + 0.10 от их среднего цвета), мягкая тень 0.20.
- Объект обоев заходит на цифры: маска уже есть, `src/cutout.rs`, слой — `wallclock`. Цифру нельзя прятать
  больше чем на треть (`> 0.38` площади часа или минут) — тогда часы целиком впереди объекта.

Цифры не из шрифта: у каждой есть скелет, линия толщины `s` с круглыми концами. `a` — полуширина скелета,
`h` — его рост. Рисовать как расстояние до ломаной (`src/smooth.rs`). На низких часах (рост меньше
примерно двух ширин) 6, 8 и 9 разваливаются: петли надо сжимать.

```python
def arc(cx,cy,rx,ry,a0,a1,n=28): return [(cx+rx*math.cos(math.radians(t)),cy+ry*math.sin(math.radians(t))) for t in np.linspace(a0,a1,n)]
def bez(p0,p1,p2,p3,n=24): return [tuple((1-t)**3*np.array(p0)+3*(1-t)**2*t*np.array(p1)+3*(1-t)*t*t*np.array(p2)+t**3*np.array(p3)) for t in np.linspace(0,1,n)]
def skel(d,a,h):
    m=h*.47; b=a*1.0
    if d=='0': return [arc(0,a,a,a,180,360)+arc(0,h-a,a,a,0,180)+[(-a,a)]]
    if d=='1': return [[(-a*.62,a*.78),(a*.1,0),(a*.1,h)]]
    if d=='2': return [arc(0,a,a,a,188,360)+bez((a,a),(a,h*.46),(-a,h*.62),(-a,h))+[(a,h)]]
    if d=='3':
        r1=min(a,m/2); r2=min(a,(h-m)/2)
        return [arc(0,a,a,a,195,360)+[(a,m-a*.8)]+arc(a*.2,m-a*.8,a*.8,a*.8,0,90)+[(-a*.12,m)],[(a*.2,m)]+arc(a*.2,m+a*.8,a*.8,a*.8,-90,0)+arc(0,h-a,a,a,0,165)]
    if d=='4': return [[(a*.12,0),(-a*1.08,h*.72),(a*1.1,h*.72)],[(a*.55,h*.40),(a*.55,h)]]
    if d=='5': return [[(a*.85,0),(-a*.8,0),(-a*.9,m*.98)]+arc(0,m+a*.62,a,a,215,360)+arc(0,h-a,a,a,0,165)]
    if d=='6': return [arc(0,a,a,a,345,180)+arc(0,h-a,a,a,180,0)+arc(0,m+a*.7,a,a,0,-180)]
    if d=='9': return [[(-x,h-y) for x,y in p] for p in skel('6',a,h)]
    if d=='7': return [[(-a,0),(a,0)]+bez((a,0),(a*.55,h*.3),(-a*.2,h*.55),(-a*.28,h))]
    if d=='8':
        t=a*.9; 
        return [arc(0,t,t,t,180,360)+arc(0,m-t,t,t,0,180)+[(-t,t)],arc(0,m+a,a,a,180,360)+arc(0,h-a,a,a,0,180)+[(-a,m+a)]]

def digits(groups,cx,cy,h,ow,gap,sep):
    """groups: (цифры, толщина); своя толщина у каждой группы, наружный размер один"""
    items=[];x=0
    for gi,(txt,s) in enumerate(groups):
        for c in txt:
            w=ow*(.62 if c=='1' else 1); items.append((c,s,x,w)); x+=w+gap
        x+=sep-gap if gi<len(groups)-1 else -gap
    x0=cx-x/2; D=[np.full((H,W),1e4,np.float32) for _ in groups]; it=0
    for gi,(txt,s) in enumerate(groups):
        for c in txt:
            _,s,xx,w=items[it]; it+=1; a=(ow-s)/2; hh=h-s; ox=x0+xx+w/2+(a*.26 if c=='1' else 0)
            for P in skel(c,a,hh):
                P=np.array([(ox+px,cy-hh/2+py) for px,py in P]); lo=np.maximum(np.floor(P.min(0)-s/2-4),0).astype(int); hi=np.ceil(P.max(0)+s/2+4).astype(int); hi=np.minimum(hi,[W,H])
                Y,X=np.mgrid[lo[1]:hi[1],lo[0]:hi[0]].astype(np.float32)+.5; b=np.full(X.shape,1e9,np.float32)
                for (ax,ay),(bx,by) in zip(P[:-1],P[1:]):
                    dx,dy=bx-ax,by-ay;L=dx*dx+dy*dy
                    if L<1e-6: continue
                    t=np.clip(((X-ax)*dx+(Y-ay)*dy)/L,0,1); b=np.minimum(b,(X-ax-t*dx)**2+(Y-ay-t*dy)**2)
                R=D[gi][lo[1]:hi[1],lo[0]:hi[0]]; np.minimum(R,np.sqrt(b)-s/2,out=R)
    return D,x
```
