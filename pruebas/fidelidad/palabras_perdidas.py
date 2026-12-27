#!/usr/bin/env python3
"""Palabras perdidas: las del original que faltan en el docx renderizado Y en cuyo sitio el
resultado no tiene tinta (así no cuentan las que pasaron a un dibujo ni las pegadas o partidas).

    python3 -I palabras_perdidas.py CORPUS DIR_TRABAJO [id,id...]

DIR_TRABAJO es la carpeta `<run>_trabajo` que deja `medir.py`. Una línea por documento: cuántas,
el id y las primeras (página, palabra, x, y). Sin el paquete `libreoffice-math`, LibreOffice no
pinta las fórmulas (`m:oMath`): las palabras de fórmulas que salgan entonces no están perdidas.
"""
import sys,re,subprocess,collections,os,glob,html
import numpy as np
from PIL import Image
import io
corpus,trabajo=sys.argv[1:3]; solo=set(sys.argv[3].split(',')) if len(sys.argv)>3 else None
def bbox(p):
    x=subprocess.run(['pdftotext','-q','-bbox',p,'-'],capture_output=True).stdout.decode('utf8','replace'); out=[]
    for pg in x.split('<page ')[1:]:
        out.append([(html.unescape(m[4]),*map(float,m[:4])) for m in re.findall(r'<word xMin="([\d.-]+)" yMin="([\d.-]+)" xMax="([\d.-]+)" yMax="([\d.-]+)">(.*?)</word>',pg)])
    return out
def pag(p,i):
    d=subprocess.run(['pdftoppm','-r','72','-gray','-f',str(i),'-l',str(i),p],capture_output=True).stdout
    try: return np.asarray(Image.open(io.BytesIO(d))).astype(float)
    except Exception: return None
def tinta(a,x0,y0,x1,y1):
    b=a[max(0,int(y0)):int(y1)+1,max(0,int(x0)):int(x1)+1]
    return 0 if b.size==0 else float(b.max()-b.min())
n=lambda w:re.sub(r'\W','',w.lower())
tot=[]
for p in sorted(glob.glob(corpus+'/*.pdf')):
    k=os.path.basename(p)[:-4]
    if '.verdad' in k or solo and k not in solo: continue
    rp=f'{trabajo}/{k}/docx/{k}.pdf'
    if not os.path.exists(rp): continue
    O,R=bbox(p),bbox(rp); todo=''.join(n(w[0]) for pg in R for w in pg); cnt=collections.Counter(n(w[0]) for pg in O for w in pg)
    mal=[]
    for i,pg in enumerate(O):
        falta=[w for w in pg if len(n(w[0]))>=2 and todo.count(n(w[0]))<cnt[n(w[0])]]
        if not falta: continue
        a,b=pag(p,i+1),pag(rp,i+1)
        aqui=collections.Counter(n(w[0]) for w in (R[i] if i<len(R) else []))
        loc=''.join(aqui)
        for w in falta:
            if n(w[0]) in loc: continue
            to=tinta(a,*w[1:]) if a is not None else 0
            if to<60: continue
            if b is None or tinta(b,w[1]-3,w[2]-6,w[3]+3,w[4]+6)<0.4*to: mal.append((i+1,w[0],round(w[1]),round(w[2])))
    if mal: tot.append((len(mal),k,mal))
for t in sorted(tot,reverse=True): print(t[0],t[1],str(t[2][:9])[:330])
