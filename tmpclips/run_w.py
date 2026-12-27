import sys,json,os,subprocess
here=os.path.dirname(os.path.abspath(__file__)); bae=sys.argv[1]
src=open(os.path.join(here,'imp.jsx')).read()
p=subprocess.Popen([bae,'mcp','--no-autosave','--permission','any-layer'],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=open('err.txt','w'),text=True,encoding='utf-8',env={**os.environ,'BAE_HOME':os.path.join(here,'home')})
def rpc(i,m,params):
    p.stdin.write(json.dumps({'jsonrpc':'2.0','id':i,'method':m,'params':params})+'\n'); p.stdin.flush()
    while True:
        l=p.stdout.readline()
        if not l: return {'error':'ended '+open('err.txt').read()[-800:]}
        d=json.loads(l)
        if d.get('id')==i: return d
rpc(1,'initialize',{'protocolVersion':'2025-03-26','capabilities':{},'clientInfo':{'name':'t','version':'1'}}); p.stdin.write(json.dumps({'jsonrpc':'2.0','method':'notifications/initialized'})+'\n'); p.stdin.flush()
r=rpc(2,'tools/call',{'name':'script_run','arguments':{'source':src.replace('CLIPS',os.path.join(here,'c').replace('\\','/')),'time_limit':60}})
t=r.get('result',{}).get('content',[{}])[0].get('text',json.dumps(r))
try: [print('SHOW',l) for l in json.loads(t)['output']['result'].splitlines()]
except Exception: print('SHOW RAW',t[:3000])
p.terminate()
