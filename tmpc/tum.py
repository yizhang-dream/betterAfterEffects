import urllib.request,tarfile,sys,os
u,out,skip,n=sys.argv[1],sys.argv[2],int(sys.argv[3]),int(sys.argv[4]); os.makedirs(out,exist_ok=True)
r=urllib.request.urlopen(urllib.request.Request(u,headers={'User-Agent':'Mozilla/5.0'}),timeout=60); k=0
with tarfile.open(fileobj=r,mode='r|gz') as t:
    for m in t:
        if '/rgb/' in m.name and m.name.endswith('.png'):
            k+=1
            if k>skip: open('%s/%05d.png'%(out,k-skip),'wb').write(t.extractfile(m).read())
            if k>=skip+n: break
print(out,len(os.listdir(out)))
