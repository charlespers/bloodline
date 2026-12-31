#!/usr/bin/python3
import json,sys,os,subprocess,time
def emit(**v):print(json.dumps(v),flush=True)
if sys.argv[1]=='auth':
    emit(loggedIn=True,authMethod='claude.ai')
    sys.exit()
def arg(k):return sys.argv[sys.argv.index(k)+1]
m=json.loads(arg('--mcp-config'))['mcpServers'].get('bloodline')
s=arg('--resume') if '--resume' in sys.argv else 's'+str(os.getpid())
for line in sys.stdin:
    v=json.loads(line)
    if v['type']=='control_request':
        emit(type='control_response',response=dict(request_id=v['request_id'],subtype='success',response=dict(models=[])))
        continue
    q=v['message']['content']
    emit(type='system',session_id=s)
    emit(type='user',uuid=v['uuid'])
    if q.startswith('limit') and not os.path.exists(os.path.expanduser('~/free')):
        emit(type='rate_limit_event',rate_limit_info=dict(status='rejected',rateLimitType='five_hour',resetsAt=int(q.split()[1])))
        continue
    p=subprocess.Popen([m['command']]+m['args'],env=m['env'],text=True,stdin=-1,stdout=-1)
    out=[]
    for n,call in enumerate(q.splitlines()):
        name,_,what=call.partition(' ')
        if name=='read': a=dict(urls=[what])
        elif name=='press': a=dict(button=what.split(' because ')[0],reason=what.split(' because ')[1])
        elif name=='wait':
            time.sleep(float(what))
            continue
        else:
            out.append(call)
            continue
        print(json.dumps(dict(id=n,method='tools/call',params=dict(name=name,arguments=a))),file=p.stdin,flush=True)
        r=json.loads(p.stdout.readline())['result']
        out.append(('refused ' if r['isError'] else '')+r['content'][0]['text'].replace('\n',' '))
    p.terminate()
    emit(type='result',subtype='success',session_id=s,result='\n'.join(out) or 'Nothing',usage=dict(input_tokens=8,output_tokens=4))
