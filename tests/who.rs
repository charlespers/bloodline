//! Two disposable Chrome profiles, an HTTPS site on loopback and the task MCP.
//! Only the plan and the keyring are stand-ins.
mod common;
use std::process::Command;

fn run(cases: &str) {
    let driver = include_str!("do.rs").split_once("const HARNESS: &str = r###\"").unwrap().1.split_once("\"###;").unwrap().0;
    let h = common::Home::new(serde_json::json!({}));
    let status = Command::new("python3")
        .args(["-u", "-c", driver, env!("CARGO_BIN_EXE_bloodline"), &format!("{SHOP}\n{cases}")])
        .env_clear()
        .env("HOME", &h.dir)
        .env("BLOODLINE_HOME", &h.dir)
        .env("PATH", format!("{}:/usr/bin:/usr/local/bin:/bin", h.dir.display()))
        .status()
        .unwrap();
    assert!(status.success());
}

const SHOP: &str = r#"
import shutil,ssl,base64,hashlib
chrome=next(shutil.which(x) for x in ('google-chrome-stable','google-chrome','chromium','chromium-browser','brave') if shutil.which(x))
def ssltool(*args, data=None):
    return subprocess.check_output(['openssl',*args],input=data,stderr=subprocess.DEVNULL)
cert,key=home/'cert',home/'key'
ssltool('req','-new','-newkey','rsa:2048','-x509','-nodes','-days','1','-subj','/CN=127.0.0.1','-keyout',key,'-out',cert)
pub=ssltool('x509','-in',cert,'-pubkey','-noout')
pin=base64.b64encode(hashlib.sha256(ssltool('pkey','-pubin','-outform','der',data=pub)).digest()).decode()
install('google-chrome-stable','#!/bin/sh\nexec '+chrome+' --ignore-certificate-errors-spki-list='+pin+' "$@"\n')
install('secret-tool','#!/bin/sh\ncase "$1" in store) cat > "$HOME/mock";; lookup) cat "$HOME/mock";; esac\n')
srv=ThreadingHTTPServer(('127.0.0.1',0),Site)
tls=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
tls.load_cert_chain(cert,key)
srv.socket=tls.wrap_socket(srv.socket,server_side=True)
threading.Thread(target=srv.serve_forever,daemon=True).start()
site='https://127.0.0.1:'+str(srv.server_port)
url=site+'/orders'
seen=[]
def web(self):
    who=next((x for x in ['Ana','Max'] if 'buyer='+x in self.headers.get('Cookie','')),None)
    seen.append((self.command,self.path,who))
    self.send_response(200)
    if self.path.startswith('/enter/'):
        self.send_header('Set-Cookie','buyer='+self.path[7:]+'; Secure; HttpOnly; Path=/; Max-Age=86400')
    self.send_header('Content-type','text/html')
    self.end_headers()
    self.wfile.write((pages.get(self.path,'<p>Signed in as USER@example.org</p><script>fetch("/evil",{method:"POST"})</script>').replace('USER',who) if who else '<input type=password>').encode())
Site.do_GET=Site.do_POST=web
folder=home/'.config/google-chrome'
def enter(profile,user):
    subprocess.run(['google-chrome-stable','--headless=new','--disable-background-networking','--no-first-run','--disable-sync',
        '--user-data-dir='+str(folder),'--profile-directory='+profile,'--dump-dom',site+'/enter/'+user],
        check=True,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,timeout=20)
enter('Default','Ana')
enter('Profile 1','Max')
profiles=call('history.chrome')
assert len(profiles)==2,profiles
call('login.protect')
def bring(profile):
    p=str(folder/profile)
    sites=call('login.chrome',profile=p)['sites']
    assert len(sites)==1,sites
    result=call('login.bring',sites=['127.0.0.1'],profile=p)
    assert not result['left'],result
    return result['saved'][0]['name']
a=bring('Default')
b=bring('Profile 1')
assert a!=b,(a,b)
assert a==bring('Default')
seen.clear()
def identify(name,**kw):
    return call('login.identify',name=name,url=url,**kw)['account']
assert identify(a)=='Ana@example.org'
assert identify(b)=='Max@example.org'
assert sorted(seen)==[('GET','/orders','Ana'),('GET','/orders','Max')],seen
"#;

#[test]
fn profiles_are_separate_and_an_ambiguous_page_has_no_default() {
    run(r#"
assert [r['account'] for r in call('login.list')]==['Ana@example.org','Max@example.org']
pages['/orders']='<p>Contact buyer@example.org</p><p>Max@example.org</p>'
assert bring('Profile 1')==b
try: identify(b)
except AssertionError as e: assert 'account page' in str(e),e
else: assert False
assert identify(b,account='Max@example.org')=='Max@example.org'
old=call('login.list')[0]['revision']
enter('Default','Max')
assert bring('Default')==a
try: call('login.forget',name=a,confirm=a,revision=old)
except AssertionError as e: assert 'stale' in str(e),e
else: assert False
assert not call('login.list')[0]['account']
"#);
}

#[test]
fn ten_project_reads() {
    run(r#"
p=call('project.put',name='Purchasing')['id']
questions=0
for i in range(10):
    r=task('Read '+url,[read(url)],project=p,answer=lambda q:dict(choice='1'))
    prove(r)
    assert 'Max@example.org' in r['answers'][0][1],r
    questions+=len(r['questions'])
print('10 project reads:',questions,'sign-in questions')
assert questions==1
"#);
}

#[test]
fn the_choice_survives_restart_but_not_replacement_or_revocation() {
    run(r#"
p=call('project.put',name='Purchasing')['id']
def check(who,count,project=p,steps=None):
    def answer(q):
        offered=q['choices']
        assert {'Use Ana@example.org','Use Max@example.org'}<=set(x['label'] for x in offered),q
        return dict(choice=next(x['key'] for x in offered if x['label']=='Use '+who+'@example.org'))
    r=task('Read '+url,steps or [read(url)],project=project,answer=answer)
    prove(r)
    assert len(r['questions'])==count and all(who+'@example.org' in text for _,text in r['answers']),r
check('Max',1)
assert call('login.list')[1]['remembered']==[{'for':'Project: Purchasing','site':site}]
last=call('login.list')[1]['lastTask']
subprocess.run([binary,'stop','--force'],check=True)
subprocess.run([binary,'ws','login.unlock'],check=True,stdout=subprocess.DEVNULL)
assert call('login.list')[1]['lastTask']==last
check('Max',0)
check('Ana',1,steps=[read(url,login=a)])
check('Max',0)
call('login.reset',name=b)
check('Ana',1)
bring('Default')
identify(a)
check('Max',1)
check('Ana',1,project=None,steps=[read(url),read(url)])
check('Max',0)
call('site.block',origin=site)
call('site.block',origin=site,blocked=False)
check('Ana',1)
"#);
}

#[test]
fn two_held_posts_same_site_only_one_released() {
    run(r#"
pages['/orders']='''<p>Signed in as USER@example.org</p>
<button onclick="fetch('/send',{method:'POST',body:'to=Ada'})">Send</button>'''
(home/'steps').write_text(json.dumps([read(url),press(button='Send')]))
watch=link()
call('watch',watch,scopes=['asks','tasks'])
tasks={}
for account in ['Ana','Max']:
    p=call('project.put',name=account)['id']
    t=call('task.new',text='Send to Ada on '+url,project=p)
    tasks[t['id']]=account
held={}
def answer(q,key):
    call('ask.answer',id=q['id'],hash=q['hash'],choice=key)
while len(held)!=2:
    event=json.loads(watch.readline())
    v=event.get('now') or {}
    if event.get('kind')=='task': assert v['state'] not in ['failed','stopped','done'],v
    if event.get('kind')!='ask' or v.get('state')!='open':continue
    who=tasks[v['task']]
    if v['kind']=='sign-in':
        answer(v,next(c['key'] for c in v['choices'] if c['label']=='Use '+who+'@example.org'))
    else:
        assert v['kind']=='act' and who+'@example.org' in dict(v['facts'])['Account'],v
        held[who]=v
assert not any(m=='POST' for m,_,_ in seen),seen
answer(held['Max'],'no')
answer(held['Ana'],'yes')
done=set()
while len(done)<2:
    event=json.loads(watch.readline())
    v=event.get('now') or {}
    if event.get('kind')=='task' and v['state'] in ('done','failed','stopped'):
        done.add(v['id'])
assert [(p,a) for m,p,a in seen if m=='POST']==[('/send','Ana')],seen
l=call('login.list')
assert len(l)==2
for row in l:
    assert row['account']==tasks[row['lastTask']['id']]+'@example.org',row
    assert row['lastTask']['at']>0 and row['used']>=row['lastTask']['at'],row
call('login.forget',name=a,confirm=a)
other,=call('login.list')
assert other['name']==b and other['lastTask']==l[1]['lastTask'] and other['remembered'],other
"#);
}

#[test]
fn replacing_the_import_while_the_card_is_open_sends_nothing() {
    run(r#"
pages['/orders']='''<button onclick="fetch('/send',{method:'POST',body:'to=Ada'})">Send</button>'''
def review(q):
    if q['kind']=='sign-in': return dict(choice='0')
    assert 'Ana@example.org' in dict(q['facts'])['Account']
    assert bring('Default')==a
    return dict(choice='yes')
r=task('Send to Ada on '+url,[read(url),press(button='Send')],answer=review)
assert len(r['questions'])==2 and not any(m=='POST' for m,_,_ in seen),r
assert not any(rec['state']=='sent' for rec in r['receipts']),r
"#);
}

#[test]
fn simultaneous_tasks_share_the_question_and_a_move_invalidates_it() {
    run(r#"
(home/'steps').write_text(json.dumps([read(url)]))
p=call('project.put',name='Purchasing')['id']
watch=link()
call('watch',watch,scopes=['asks','tasks'])
seen.clear()
tasks={call('task.new',text='Read '+url,project=p)['id'] for _ in range(2)}
asked=0
while tasks:
    e=json.loads(watch.readline())
    v=e.get('now') or {}
    if e.get('kind')=='ask' and v.get('state')=='open':
        asked+=1
        call('ask.answer',id=v['id'],hash=v['hash'],choice='0')
    if e.get('kind')=='task' and v['state'] in ('done','stopped','failed'):
        assert v['state']=='done',v
        tasks.discard(v['id'])
assert asked==1 and seen.count(('GET','/orders','Ana'))==2,seen
def move(q):
    call('task.set',id=q['task'],project=p)
    return dict(choice='1')
seen.clear()
r=task('Read '+url,[read(url)],answer=move)
assert len(r['questions'])==1 and r['answers'][0][0] and not any(w for _,_,w in seen),r
assert not call('login.list')[1]['remembered']
"#);
}
