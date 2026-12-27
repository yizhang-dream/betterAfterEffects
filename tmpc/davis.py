import urllib.request,zipfile,io,sys,os
U='https://data.vision.ee.ethz.ch/csergi/share/davis/DAVIS-2017-trainval-Full-Resolution.zip'
class R(io.RawIOBase):
    def __init__(s):
        r=urllib.request.Request(U,method='HEAD'); s.n=int(urllib.request.urlopen(r,timeout=30).headers['Content-Length']); s.p=0; s.b=b''; s.a=0
    def seekable(s): return True
    def readable(s): return True
    def seek(s,o,w=0): s.p=o if w==0 else s.p+o if w==1 else s.n+o; return s.p
    def tell(s): return s.p
    def read(s,k=-1):
        if k<0: k=s.n-s.p
        if not(s.a<=s.p and s.p+k<=s.a+len(s.b)):
            e=min(s.n,s.p+max(k,4<<20))-1; r=urllib.request.Request(U,headers={'Range':'bytes=%d-%d'%(s.p,e)}); s.b=urllib.request.urlopen(r,timeout=120).read(); s.a=s.p
        o=s.b[s.p-s.a:s.p-s.a+k]; s.p+=len(o); return o
z=zipfile.ZipFile(R()); names=[n for n in z.namelist() if n.endswith('.jpg')]
from collections import Counter
c=Counter(n.split('/')[-2] for n in names); print(len(c),dict(c))
for q in sys.argv[1:]:
    os.makedirs('davis/'+q,exist_ok=True)
    for n in sorted(x for x in names if x.split('/')[-2]==q): open('davis/%s/%s'%(q,n.split('/')[-1]),'wb').write(z.read(n))
    print(q,len(os.listdir('davis/'+q)))
