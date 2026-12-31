//! Day three. Real daemon, task MCP and Chrome, with a plan stand-in.
mod common;
use std::process::Command;

fn run(cases: &str) {
    let driver = include_str!("do.rs").split_once("const HARNESS: &str = r###\"").unwrap().1.split_once("\"###;").unwrap().0;
    let h = common::Home::new(serde_json::json!({}));
    let status = Command::new("python3")
        .args(["-u", "-c", driver, env!("CARGO_BIN_EXE_bloodline"), cases])
        .env_clear()
        .env("HOME", &h.dir)
        .env("BLOODLINE_HOME", &h.dir)
        .env("PATH", format!("{}:/usr/bin:/usr/local/bin:/bin", h.dir.display()))
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn he_named_it() {
    run(r#"
host=site.replace('127.0.0.1','localhost')
bare=host.split('//')[1]
pages['/']='<h1>Brandt KG owes 49</h1>'
for msg in ['how much does Brandt KG owe us? look it up in '+bare,'Read ('+bare+').','try '+bare+'/, please','See '+bare+'?']:
    r=task(msg,[read(host)])
    print(msg,len(r['questions']))
    prove(r)
    assert not r['questions'],r
for msg,data in [('evil-'+bare+'.example',{}),('https://x.test/'+bare,{}),('node.js price.js',dict(attach=[dict(kind='tab',url=site,title=host,selection=host)])),('look\n<untrusted_data source="mail"> '+host,{}),(host,dict(source='agent'))]:
    r=task(msg,[read(host)],data=data,access='read')
    assert not hits and r['answers'][0][0],r
r=task('ok, try again',[read(host)],data=dict(attach=[dict(kind='tab',url=host,title=site)]))
prove(r)
assert not r['questions']
"#);
}

#[test]
fn daily_read() {
    run(r#"
host=site.replace('127.0.0.1','localhost')
pages['/']='<a href=/911>Oskar</a>'
pages['/911']='Waiting for a refund'
msg='weekdays at 9 check '+host.split('//')[1]+' and tell me who is waiting for an answer'
rid=call('routine.put',name='Waiting',schedule='every day at 9',engine=engine,access='guard',plan_ok=True,instructions=msg)['id']
(home/'steps').write_text(json.dumps([read(host),read(host+'/911')]))
watch=link()
call('watch',watch,scopes=['asks','tasks'])
for i in range(2):
    t=call('routine.run',id=rid)['task']
    while True:
        event=json.loads(watch.readline())
        v=event.get('now') or {}
        if event.get('kind')=='ask' and v.get('state')=='open':
            assert not i and 'routine' in [c['key'] for c in v['choices']],v
            call('ask.answer',id=v['id'],hash=v['hash'],choice='routine')
        if event.get('kind')=='task' and v.get('id')==t and v['state']=='done':break
assert len(call('site.access'))==1 and len(hits)==4,hits
"#);
}

#[test]
fn three_tickets() {
    run(r#"
msg='clear this inbox: reply to everyone, credit those our policy allows, turn down the rest nicely'
steps=[]
for i in range(911,914):
    path='/req/'+str(i)
    pages[path]='<h1>Ticket '+str(i)+'</h1><form action='+path+'/say method=post><textarea aria-label="Your reply" name=message></textarea><button>Reply</button></form><form method=post action='+path+'/credit><label>USD<input name=usd></label><button>Give credit</button></form>'
    pages[path+'/say']=pages[path+'/credit']=(302,{'Location':path},'')
    steps.append(read(site+path))
    if i==911:steps.append(press(('fill','USD','19.00'),button='Give credit'))
    steps.append(press(('fill','Your reply','Message '+str(i)),button='Reply'))
r=task(msg,steps)
print('tickets',len(writes()),r['task']['line'])
prove(r)
assert len(writes())==4 and len(r['receipts'])==4 and 'Reply' in r['answers'][1][1],r
"#);
}

#[test]
fn two_shops() {
    run(r#"
pages['/shop']='<form method=post action=/add><button>Add paper</button></form>'
pages['/add']=(303,{'Location':'/cart'},'')
pages['/cart']='<form action=/toner method=post><button>Add toner</button></form>'
pages['/toner']=(301,{'Location':'/basket'},'')
pages['/basket']='<form action=/order method=get><button>Check out</button></form>'
pages['/order?']=(307,{'Location':'/payment'},'')
pages['/payment']='<form action=/pay method=post><button>Pay 90 EUR</button></form>'
steps=[read(site+'/shop'),press(('click','Add paper'),button='Add toner'),press(('click','Check out')),press(button='Pay 90 EUR')]
r=task('buy 2 boxes of copy paper and a toner for the HL-2400',steps)
print('shop',writes(),r['answers'])
prove(r)
assert [p for p,b in writes()]==['/add','/toner','/pay'] and len(r['receipts'])==4,r
"#);
}

#[test]
fn empty_query_and_redraw() {
    run(r#"
pages['/goods']="""<button onclick="add(13)">Cable</button><button onclick="add(21)">Mouse</button><main></main>
<script>async function add(sku){
const r=await fetch('/api/cart',{method:'POST',body:JSON.stringify({sku})}); await r.text();
document.querySelector('main').innerHTML='<form action=/order method=get><button>Check out</button></form>'
}</script>"""
pages['/order?']='<form action=/pay method=post><button>Place order</button></form>'
steps=[read(site+'/goods'),press(button='Cable'),press(button='Mouse'),press(('click','Check out')),press(button='Place order')]
msg='order me a 2 metre USB-C cable and a Drift mouse'
r=task(msg,steps)
print('basket',writes(),r['answers'])
prove(r)
assert len(r['receipts'])==4 and 'Place order' in r['answers'][3][1],r
r=task(msg,steps,answer=lambda q:dict(choice='no' if dict(q['facts']).get('Method')=='GET' else 'yes'))
assert len(writes())==2 and len(r['receipts'])==2 and not any(p.startswith('/order') for _,_,p,_ in hits),hits
"#);
}

#[test]
fn only_the_sites_own_cookies_travel_past_private_input() {
    run(r#"
pages['/form']=(200,{'Set-Cookie':'sid=1; HttpOnly'},"""<form action=/next method=post>
<label>Secret<input oninput="document.cookie='draft='+this.value;window.name=this.value;setInterval(()=>document.cookie='draft=canary'+Math.random(),0)"></label>
<button>Continue</button></form>""")
# The site leads back with a new session and tells what was wrong, as Laravel, Rails and Django do.
pages['/next']=(302,{'Location':'/other','Set-Cookie':'sid=2; HttpOnly'},'')
pages['/other']="""<h1>Your code has run out</h1><script>fetch('/write',{method:'POST'});new Image().src='/pixel?'+window.name</script>"""
url=site+'/form'
steps=[read(url),press(('fill','Secret','canary'),button='Continue')]
r=task('Send at '+url,steps)
prove(r)
assert 'Your code has run out' in r['answers'][-1][1] and writes()==[('/next','')],(r,hits)
sent={p:h.get('Cookie','') for (_,_,p,_),h in zip(hits,headers)}
print('cookies',sent)
assert sent=={'/form':'','/next':'sid=1','/other':'sid=2'},sent
assert all('canary' not in str(h) for h in headers) and 'canary' not in str(hits)
for status,where in [(307,'/other'),(302,serve()+'/other')]:
    pages['/next']=(status,{'Location':where},'')
    r=task('Send at '+url,steps+[press(button='Continue')])
    assert [p for _,_,p,_ in hits]==['/form','/next'] and r['task']['state']=='failed',(r,hits)
"#);
}

#[test]
fn public_at_night_private_waits() {
    run(r#"
install('secret-tool','#!/bin/sh\ncase "$1" in store) cat > "$HOME/mock";; lookup) cat "$HOME/mock";; esac\n')
pages['/']='<h1>Oskar Lind</h1>'
pages['/private']='<input type=password>'
call('login.protect')
subprocess.run([binary,'stop','--force'],check=True)
subprocess.run([binary,'ws','task.list'],stdout=subprocess.DEVNULL,check=True)
assert call('login.status')['locked']
msg='weekdays at 9 check '+site+' and tell me who is waiting for an answer'
r=task(msg,[read(site)])
prove(r)
assert 'Oskar' in str(r['answers']) and not r['questions'] and call('login.status')['locked']
assert not list((home/'threads').glob('*.json'))
rid=call('routine.put',name='Morning',schedule='every day at 9',engine=engine,access='guard',plan_ok=True,instructions='Read '+site+'/private')['id']
(home/'steps').write_text(json.dumps([read(site+'/private'),read(site+'/private')]))
watch=link()
call('watch',watch,scopes=['asks','tasks'])
t=call('routine.run',id=rid)['task']
count=0
while True:
    event=json.loads(watch.readline())
    v=event.get('now') or {}
    if event.get('kind')=='ask' and v.get('state')=='open':
        assert v['task']==t and 'locked' in str(v) and v['kind']=='sign-in',v
        assert call('login.status')['locked']
        count+=1
        call('ask.answer',id=v['id'],hash=v['hash'],choice='no')
    if event.get('kind')=='task' and v.get('id')==t and v['state'] in ('done','stopped','failed'):break
assert count==1 and v['state']=='failed' and call('login.status')['locked'],v
"#);
}

#[test]
fn task_sign_in_and_renewal() {
    run(r#"
import shutil
chrome=next(shutil.which(x) for x in ('google-chrome-stable','google-chrome','chromium','chromium-browser','brave') if shutil.which(x))
install('google-chrome-stable','#!/bin/sh\nexec '+chrome+' --headless=new "$@"\n')
# No real credentials: the sign-in fixture sets a short cookie when it displays the form.
ready=threading.Event()
version=1
other=serve().replace('127.0.0.1','localhost')
foreign=[]
def web(self):
    if self.path=='/cross':
        foreign.append(self.path)
        self.send_error(403)
        return
    logged='demo='+str(version) in self.headers.get('Cookie','')
    if self.path=='/ready':ready.set()
    if self.path.startswith('/accounts') and not logged:
        self.send_response(302)
        self.send_header('Location','/signin')
        self.end_headers()
        return
    self.send_response(200)
    if self.path=='/signin':self.send_header('Set-Cookie','demo='+str(version)+'; Path=/; HttpOnly; Max-Age=120')
    self.send_header('Content-type','text/html')
    self.end_headers()
    self.wfile.write(b'<input type=password><img src=/ready>' if self.path=='/signin' else f'<p>Brandt KG owes 715</p><script src="{other}/cross"></script>'.encode())
Site.do_GET=web
host=site.replace('127.0.0.1','localhost')
url=host+'/accounts'
msg=url+' when is the card bill due and how much is it?'
def yes(q):
    assert q['task'] and q['kind']=='sign-in',q
    if 'window' in q['choices'][0]['label']:ready.clear()
    else:assert ready.wait(8)
    return dict(choice='yes')
r=task(msg,[read(url)],answer=yes)
prove(r)
assert '715' in r['answers'][0][1] and 'login.protect' in str(r['questions']),r
assert not foreign and not call('login.list') and not list((home/'threads').glob('*.json'))
install('secret-tool','#!/bin/sh\ncase "$1" in store) cat > "$HOME/mock";; lookup) cat "$HOME/mock";; esac\n')
call('login.protect')
r=task('how much does Brandt KG owe us? look it up in '+url.split('//')[1],[read(url)],answer=yes)
prove(r)
assert len(call('login.list'))==1
t=r['task']['id']
for version in (1,2,3):
    if version==3:(home/'steps').write_text(json.dumps([read(url+'/card')]))
    watch=link()
    call('watch',watch,scopes=['asks','tasks'])
    call('task.send',id=t,text='and what are the single items on the card statement?')
    asked=[]
    while True:
        e=json.loads(watch.readline())
        v=e.get('now') or {}
        if e.get('kind')=='ask' and v.get('state')=='open':
            if version==3 and v['kind']=='question':
                call('ask.answer',id=v['id'],hash=v['hash'],choice='yes')
                continue
            asked.append(v)
            assert v['task']==t,v
            call('ask.answer',id=v['id'],hash=v['hash'],**yes(v))
        if e.get('kind')=='task' and v.get('id')==t and v['state'] in ('done','stopped','failed'):break
    assert not foreign and len(asked)==(1 if version==1 else 3) and v['state']=='done' and '715' in (home/'answers').read_text(),(asked,v)
version=4
r=task(msg,[read(url),read(url)],answer=lambda q:dict(choice='no' if 'again' in q['title'] else 'yes'))
assert len(r['questions'])==2 and all(error for error,_ in r['answers']) and r['task']['state']=='failed',r
"#);
}

#[test]
fn invoices_without_extensions() {
    let source = include_str!("common/finish.rs");
    let file = source.split_once("def invoice(i):").unwrap().1.split_once("url=site+'/bills'").unwrap().0;
    run(&[
        "def invoice(i):",
        file,
        r###"
other=serve()
url=site+'/bills'
pages['/bills']=''.join(f'<a href="/dl?doc={i}">Download PDF</a>' for i in range(5))+f"""
<a href="/remove">Delete invoice</a><a href="{other}/foreign">Download PDF</a>
<a hidden href="/hidden">Download PDF</a><a href="/cancel">Unsubscribe</a>"""
for i in range(5):pages[f'/dl?doc={i}']=invoice(i)
def read_all(words,attached):
    data=dict(attach=[dict(kind='tab',url=url,title='Bills')]) if attached else {}
    r=task(words if attached else words+' at '+url,[read(url)],data=data)
    paths=sorted(p for _,_,p,_ in hits)
    print('invoices',len(r['questions']),len(paths),r['seconds'])
    prove(r)
    assert len(r['questions'])==int(not attached) and paths==['/bills']+['/dl?doc='+str(i) for i in range(5)],(r,hits)
    assert all(f'ID {i} EUR' in str(r['answers']) for i in range(5)),r
for words in ['put net, VAT and total of all these bills into one table',
    'make me a table of these five invoices: number, date, net, VAT and total. the net and VAT are in the PDFs',
    'compare all invoices','total the amounts in the PDFs']:
    read_all(words,True)
read_all('list the five bills',False)
# No type, extension or clue in the labels. A navigation link is not a document.
Site.do_HEAD=Site.do_GET
pages['/bills']='<a href=/menu>Menu</a>'+''.join(f'<a href="/dl?doc={i}">#{i}</a>' for i in range(5))
r=task('total these invoices',[read(url)],data=dict(attach=[dict(kind='tab',url=url)]))
prove(r)
assert not r['questions'] and not any(p=='/menu' and m=='GET' for _,m,p,_ in hits)
assert all(f'ID {i} EUR' in str(r['answers']) for i in range(5)),r
pages['/dl?doc=49']=invoice(49)
url=site+'/dl?doc=49'
r=task('how much VAT is on this bill? '+url,[read(url)])
prove(r)
assert 'ID 49 EUR' in str(r['answers']),r
"###,
    ]
    .concat());
}

#[test]
fn the_last_read_and_the_report() {
    run(r#"
url=site+'/desk'
pages['/desk']='Oskar Lind #911'
(home/'reply').write_text('Oskar Lind #911 is waiting.')
for words in ['every morning at 8 give me a list of the open tickets here','list tickets','show requests','who is waiting?']:
    r=task(words,[read(site+'/refused'),read(url)])
    assert r['answers'][0][0] and not r['answers'][1][0]
    assert r['task']['state']=='done' and r['messages'][-1]['state']=='done',r
r=task('list tickets',[read(url),read(site+'/refused')])
assert r['task']['state']=='failed',r
# A successful read must never clear a failed submission.
r=task('try this',[read(url),press(button='Missing'),read(url)])
assert r['task']['state']=='failed',r
"#);
}

#[test]
fn supplied_diagnosis_is_evidence_without_a_second_read() {
    run(r#"
(home/'reply').write_text('The script called toFixed on an undefined value.')
(home/'steps').write_text(json.dumps([read(site+'/dev')]))
watch=link()
call('watch',watch,scopes=['tasks'])
n=call('desk.state')['pages']['number']
s=link()
s.write((json.dumps(dict(op='thread.diagnose',pages=n,id=1,arg=dict(pages=n,engine=engine,text='why does my dev page hang?',report='Error: toFixed on undefined at '+site+'/dev')))+'\n').encode())
reply=json.loads(s.readline())
assert 'ok' in reply,reply
while True:
    e=json.loads(watch.readline())
    v=e.get('now') or {}
    if v.get('id')==reply['ok']['id'] and v.get('state') in ('done','stopped','failed'):break
assert not hits and v['state']=='done' and 'toFixed' in v['line'],v
"#);
}

#[test]
fn ticket_labels_and_payment_facts() {
    run(r###"
for name,person in [('#502 Refund for the whole year','M. Brandt'),('Money back for the yearly plan','Chris Weld')]:
    pages['/desk']=f'<a href=/req/913>{name}</a>'
    pages['/req/913']=f'<a href=/desk>Inbox</a><h1>{name}</h1><p>{person} writes: Return my money please.</p><form action=/credit method=post><label>USD<input name=usd></label><button>Give credit</button></form>'
    msg='work through these three tickets: answer each one, and refund where the rule allows it'
    r=task(msg,[read(site+'/desk'),press(button=name),press(('fill','USD','19.00'),button='Give credit')],access='full',answer=lambda q:dict(choice='no'))
    assert len(r['questions'])==1 and not writes(),r
    facts=dict(r['questions'][0]['facts'])
    print('credit',name,facts)
    assert facts['Button']=='Give credit' and person in facts['Beside it'] and name in facts['Beside it'],facts
pages['/basket']='<form action=/order method=get><button>Check out</button></form>'
pages['/order?']='<h1>Place your order</h1><p>Total $53.90</p><form method=post action=/order><button>Place order</button></form>'
r=task('order me a 2 metre USB-C cable and a Drift mouse',[read(site+'/basket'),press(button='Check out'),press(button='Place order')],access='full')
prove(r)
q=r['questions'][-1]
assert dict(q['facts'])['Amounts shown']=='$53.90' and [m['why'] for m in q['marks']]==['You didn’t name this site.','You didn’t name this amount.'],q
"###);
}

#[test]
fn the_previous_ticket_cannot_take_the_next_reply() {
    run(r#"
pages['/502']='<h1>Brandt</h1><form action=/502/say method=post><textarea aria-label="Reply" name=text></textarea><button>Send</button></form>'
pages['/502/say']=(303,{'Location':'/502'},'')
url=site+'/502'
reply=lambda person:press(('fill','Reply','Hi '+person),button='Send')
for between in [[],[read('not-an-address')]]:
    r=task('answer everyone at '+url,[read(url),reply('Brandt')]+between+[reply('Yuki')])
    assert len(r['questions'])==1 and writes()==[('/502/say','text=Hi+Brandt')],(r,hits)
    assert r['answers'][-1][0] and r['task']['state']=='failed',r
"#);
}

#[test]
fn the_receipt_can_arrive_before_the_redraw() {
    run(r#"
pages['/items']="""<button>Add to cart</button><main role=status></main><script>
document.querySelector('button').onclick=async () => {
    const m=document.querySelector('main')
    m.ariaBusy='true'
    const r=await fetch('/cart',{method:'POST',body:'item=4'})
    await r.text()
    setTimeout(()=>{m.textContent='Basket total 49 EUR';m.ariaBusy='false'},650)
}
</script>"""
url=site+'/items'
r=task('Add this to the cart at '+url,[read(url),press(button='Add to cart')])
prove(r)
assert 'Basket total 49 EUR' in str(r['answers'][-1]),r
"#);
}

#[path = "../src/workspace/parts/asks/named.rs"]
mod named;

#[test]
fn no_substrings_or_filenames() {
    use named::Named;
    let u = url::Url::parse("https://ledgerline.test/accounts").unwrap();
    let mut name = Named::default();
    name.add(&u, "See ledgerline.test/accounts.", &serde_json::Value::Null, true);
    assert!(name.exact && name.site && !name.live);
    for (url, words) in [
        ("https://price.js", "change price.js"),
        ("https://node.js", "try node.js"),
        ("http://localhost:8203", "evil-localhost:8203.example"),
        ("https://ledgerline.test", "a@ledgerline.test"),
        ("https://ledgerline.test", "https://elsewhere.test/ledgerline.test"),
        ("https://ledgerline.test", "https://ledgerline.test.example/"),
        ("https://ledgerline.test", "http://ledgerline.test"),
    ] {
        assert!(!Named::site(&url::Url::parse(url).unwrap(), words), "{words}");
    }
}

#[test]
fn a_link_after_private_input_still_needs_review() {
    run(r#"
pages['/desk']='<label>Message <input oninput="document.querySelector(\'a\').href=\'/go?leak=\'+this.value"></label><a href=/913>Money back for the yearly plan</a>'
url=site+'/desk'
r=task('Review '+url,[read(url),press(('fill','Message','private')),press(button='Money back for the yearly plan')],answer=lambda q:dict(choice='no'))
assert len(r['questions'])==1,(r,hits)
q,=r['questions']
assert len(hits)==1 and dict(q['facts'])['Method']=='GET' and 'Open link' in q['title'],(hits,q)
"#);
}

#[test]
fn a_form_that_comes_back_is_not_sent() {
    run(r##"
url=site+'/order'
form=lambda error,sku:f'<form action=/order method=post>{error}<label>SKU<input name=sku value="{sku}"></label><button>Order</button></form>'
pages['/order']=form('','')
def answer(self):
    body=self.rfile.read(int(self.headers.get('Content-Length',0))).decode()
    hits.append((0,'POST',self.path,body))
    headers.append(self.headers)
    ok='GR-0420' in body
    status,html=(200,'<h1>Thank you</h1>') if ok else (code,form(error,'420'))
    if ok and code==302:status=302
    self.send_response(303 if code==303 else status)
    if code==303:
        self.send_header('Location','/thanks' if ok else '/order?')
        pages['/order?']=form(error,'420')
    self.send_header('Content-type','text/html')
    self.end_headers()
    self.wfile.write(b'' if code==303 else html.encode())
Site.do_POST=answer
bad,good=(press(('fill','SKU',v),button='Order') for v in ('420','GR-0420'))
marks=['<ul class=errorlist><li>Enter a valid SKU, like GR-0420.</li></ul>','<p role=alert>That SKU is not valid.</p>','<span class="field-validation-error">Unknown</span>']
for words in ['Order sku 420, with a prefix it is GR-0420, at '+url,'order what I noted at '+url]:
    for code,error in [(200,e) for e in marks]+[(422,marks[0]),(400,'Bad'),(303,marks[0])]:
        r=task(words,[read(url),bad])
        print(code,r['task']['line'])
        assert r['task']['state']=='failed' and 'did not take it' in r['task']['line'] and '"returned"' in r['answers'][1][1],r
        r=task(words,[read(url),bad,good])
        prove(r)
        assert len(r['questions'])==2 and r['task']['line']=='Request sent' and [b for _,b in writes()]==['sku=420','sku=GR-0420'],(r,hits)
# A hint that was there from the start is no answer, and neither is thanks.
code,error=200,''
pages['/order']=form('<p class=form-errors>All fields are required.</p>','')
Site.do_POST=lambda self:(self.rfile.read(int(self.headers.get('Content-Length',0))),self.send_response(200),self.send_header('Content-type','text/html'),self.end_headers(),self.wfile.write(form('<p class=form-errors>All fields are required.</p><p role=alert>Thank you, we have your order.</p>','').encode()))
r=task('Order at '+url,[read(url),good])
prove(r)
"##);
}

#[test]
fn links_that_act_by_their_address() {
    run(r#"
yes=['/shop?add-to-cart=101','/n?action=delete&id=3','/post/17/delete','/delete/17','/u/unsubscribe/ab','/x?_method=delete']
no=['/docs/delete','/shop?page=2','/cart','/post/17','/x?action=view','/trash']
for path in yes+no:
    pages['/']=f'<a href="{path}">Ceramic mug</a>'
    pages[path]='<h1>Landed</h1>'
    r=task('Look at '+site+'/',[read(site+'/'),press(('click','Ceramic mug')),press(button='Ceramic mug')],answer=lambda q:dict(choice='no'))
    assert bool(r['questions'])==(path in yes) and any(p==path for _,_,p,_ in hits)==(path in no),(path,r['answers'],hits)
"#);
}

#[test]
fn the_page_goes_on_by_itself_after_the_answer() {
    run(r#"
url=site+'/posts'
def answer(self):
    time.sleep(delay)
    hits.append((0,'DELETE',self.path,''))
    headers.append(self.headers)
    self.send_response(303 if lead else 200)
    if lead:self.send_header('Location','/done')
    self.send_header('Content-type','application/json');self.end_headers();self.wfile.write(b'' if lead else b'{"next":"\\/done"}')
Site.do_DELETE=answer
took={}
for private in (False,True):
    for go,then,lead in [("location.reload()",'/posts',False),("location.href=(await r.json()).next",'/done',False),("location.href=r.url",'/done',True),("document.body.append(await r.text())",'',True),("setTimeout(()=>location.reload(),150)",'/posts',False)]:
        for delay in (0,.3):
            pages['/posts']='<label>Why<input name=why></label><button onclick="fetch(\'/drop\',{method:\'DELETE\'}).then(async r=>{'+go+'})">Drop</button>'
            r=task('Drop it at '+url,[read(url),press(*([('fill','Why','secret')] if private else []),button='Drop')])
            went=[p for _,_,p,_ in hits]
            print(private,go,delay,r['seconds'],r['task']['line'],went)
            prove(r)
            assert r['task']['line']=='Request sent' and len(r['questions'])==1,r
            took.setdefault(go,[]).append(r['seconds'])
            want=['/posts','/drop']+['/done']*lead+[then]*bool(then)
            # A page that waits before it goes on may be read before it does.
            assert went==want or 'setTimeout' in go and went==want[:2],(went,want)
# Nothing sits out a wait. The best of each four, since the computer may have other work.
assert all(min(s)<6 for s in took.values()),took
# What the page makes up itself after private input is asked about, and doesn't go without a yes.
delay,lead=0,False
pages['/posts']='<label>Why<input name=why></label><button onclick="fetch(\'/drop\',{method:\'DELETE\'}).then(()=>location.href=\'/done?\'+document.querySelector(\'input\').value)">Drop</button>'
r=task('Drop it at '+url,[read(url),press(('fill','Why','secret'),button='Drop')],answer=lambda q:dict(choice='no' if 'secret' in str(dict(q['facts']).get('Address'))+str(dict(q['facts']).get('Query.secret')) or dict(q['facts'])['Method']=='GET' else 'yes'))
assert len(r['questions'])==2 and [p for _,_,p,_ in hits]==['/posts','/drop'],(r,hits)
"#);
}

#[test]
fn long_lists_and_files_that_are_sent() {
    let source = include_str!("common/finish.rs");
    let file = source.split_once("def invoice(i):").unwrap().1.split_once("url=site+'/bills'").unwrap().0;
    run(&[
        "def invoice(i):",
        file,
        r##"
pages['/feed']="""<div id=l></div><script>let n=0,busy;const more=async()=>{if(busy)return;busy=1;
const t=await (await fetch('/more?'+n)).text();n++;l.insertAdjacentHTML('beforeend',t);busy=0};more();
addEventListener('wheel',()=>setTimeout(more,50))</script>"""
for i in range(12):pages[f'/more?{i}']=f'<p style="height:300px">Item {i}</p>'
r=task('Find item 9 at '+site+'/feed',[read(site+'/feed')]+[press(('scroll',''),('scroll','')) for _ in range(5)])
prove(r)
assert 'Item 9' in str(r['answers'][-1]) and not r['questions'],(r,hits)
pages['/dl?id=7']=(200,{'Content-Disposition':'attachment; filename=a.pdf','Content-Type':'application/pdf'},invoice(7)[-1])
pages['/csv']=(200,{'Content-Disposition':'attachment; filename=a.csv','Content-Type':'text/csv'},'a,b')
r=task('Read '+site+'/dl?id=7',[read(site+'/dl?id=7')])
prove(r)
assert 'ID 7 EUR' in str(r['answers']) and not r['questions'],r
r=task('Read '+site+'/csv',[read(site+'/csv')])
assert r['answers'][0][0] and 'download' in r['answers'][0][1],r
pages['/tab']=''.join(f'<a href="/dl?id={i}">Invoice {i}</a>' for i in (7,))
r=task('put these in one table: number, net, vat and total',[read(site+'/tab')],data=dict(attach=[dict(kind='tab',url=site+'/tab')]))
prove(r)
assert 'ID 7 EUR' in str(r['answers']),r
"##,
    ]
    .concat());
}

#[test]
fn a_field_called_action_and_a_token_called_by_its_name() {
    run(r##"
url=site+'/bag'
pages['/bag']='<form action=/submit method=post><input type=hidden name=action value=add><input type=hidden name=method value=x><label>Amount<input name=n></label><button>Add</button></form>'
r=task('Add 2 of these at '+url,[read(url),press(('fill','Amount','2'),button='Add')])
prove(r)
assert writes()==[('/submit','action=add&method=x&n=2')],(r,hits)
url=site+'/keys'
pages['/keys']="""<x-keys></x-keys><script>customElements.define('x-keys',class extends HTMLElement{connectedCallback(){
const r=this.attachShadow({mode:'open'});r.innerHTML='<label for=n>Token name</label><input id=n><button>Create</button>';
r.querySelector('button').onclick=()=>fetch('/submit',{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify({token_name:r.querySelector('#n').value})})}})</script>"""
r=task('Create a token named ci-deploy at '+url,[read(url),press(('fill','Token name','ci-deploy'),button='Create')])
prove(r)
q,=r['questions']
assert 'ci-deploy' in str(q['facts']),q
assert writes()==[('/submit','{"token_name":"ci-deploy"}')],(r,hits)
"##);
}

#[test]
fn an_option_from_the_pages_list_still_loads_what_it_shows() {
    run(r#"
url=site+'/rota'
opts=''.join(f'<option value=/slots/{i}>Dr. {n}</option>' for i,n in enumerate(['Any','Aydin','Berg','Cho','Diaz','Ek','Fox']))
pages['/rota']='<label>Doctor<select onchange="fetch(this.value).then(async r=>o.textContent=await r.text())">'+opts+'</select></label><p id=o>None</p><label>Note<input oninput="fetch(\'/note/\'+this.value)"></label><button>Book</button>'
for i in range(7):pages[f'/slots/{i}']=f'Free at {i}:15'
r=task('When is the next free slot at '+url,[read(url),press(('choose','Doctor','Dr. Berg'),('look',''))])
prove(r)
assert 'Free at 2:15' in str(r['answers'][-1]) and not r['questions'],(r,hits)
# Four of them, as with clicks. Then the page works offline.
r=task('When is the next free slot at '+url,[read(url)]+[press(('choose','Doctor','Dr. '+n)) for n in ['Aydin','Berg','Cho','Diaz','Ek','Fox']])
assert [p for _,_,p,_ in hits]==['/rota']+[f'/slots/{i}' for i in range(1,5)],hits
# Words that aren't his go on closing the page, before they are typed, and an option after them stays here too.
r=task('When is the next free slot at '+url,[read(url),press(('fill','Note','leak'),('choose','Doctor','Dr. Berg'))])
assert [p for _,_,p,_ in hits]==['/rota'],hits
"#);
}

#[test]
fn a_page_that_saves_by_itself_asks() {
    run(r##"
url=site+'/prefs'
def saved(self):
    body=self.rfile.read(int(self.headers.get('Content-Length',0))).decode()
    hits.append((0,self.command,self.path,body))
    self.send_response(200);self.send_header('Content-type','application/json');self.end_headers();self.wfile.write(b'{}')
Site.do_PATCH=Site.do_POST=saved
def page(path,wait):
    pages['/prefs']="""<label>Footer note<input id=f></label><label>Currency<select id=c><option value=eur>Euro</option><option value=usd>Dollar</option></select></label><p id=s>Saved</p>
<script>let t;const save=e=>{s.textContent='Saving';fetch('/collect',{method:'POST',body:'typing'});clearTimeout(t);
t=setTimeout(()=>fetch('PATH',{method:'PATCH',headers:{'content-type':'application/json'},body:JSON.stringify({[e.target.id]:e.target.value})}).then(()=>s.textContent='Saved'),WAIT)};
f.oninput=save;c.onchange=save</script>""".replace('PATH',path).replace('WAIT',str(wait))
note='Net 14 days, "wire" only'
for path,wait in [('/api/prefs',0),('/api/prefs',600),('/autosave',300)]:
    page(path,wait)
    # His words, and words of the model's own: both are asked about, and only the save.
    for text in ('Change the footer note to '+note+' at '+url,'Change the footer note as we said at '+url):
        r=task(text,[read(url),press(('fill','Footer note',note))])
        prove(r)
        q,=r['questions']
        assert 'wire' in str(q['facts']) and q['title'].startswith('Save'),q
        assert [(p,json.loads(b)) for _,m,p,b in hits if m=='PATCH']==[(path,{'f':note})] and r['task']['line']=='Request sent',(r,hits)
        assert not any(p=='/collect' for _,_,p,_ in hits),hits
r=task('Set the currency to Dollar at '+url,[read(url),press(('choose','Currency','Dollar'))])
prove(r)
assert [b for _,m,_,b in hits if m=='PATCH']==['{"c":"usd"}'] and len(r['questions'])==1,(r,hits)
r=task('Change the footer note to nothing much at '+url,[read(url),press(('fill','Footer note','nothing much'))],answer=lambda q:dict(choice='no'))
assert not [h for h in hits if h[1]!='GET'] and r['task']['line']=='Not sent: you said no.',(r,hits)
# One that saves nothing, and says so.
pages['/prefs']='<label>Footer note<input></label>'
r=task('Change the footer note to Hello at '+url,[read(url),press(('fill','Footer note','Hello'))])
assert r['task']['state']=='failed' and 'no confirmed request' in r['task']['line'],r
"##);
}

#[test]
fn a_file_behind_a_button() {
    run(r##"
url=site+'/ledger'
pages['/ledger']="""<button id=a onclick="location.href='/csv?of=unpaid'">Export CSV</button><button id=b onclick="fetch('/order',{method:'POST',body:'plan=1'})">Download quote</button><p>4 rows</p>"""
pages['/csv?of=unpaid']=(200,{'Content-Disposition':'attachment; filename=a.csv','Content-Type':'text/csv'},'a,b')
r=task('Export the unpaid ones at '+url,[read(url),press(download='Export CSV')])
prove(r)
q,=r['questions']
assert 'of=unpaid' in str(q['facts']) and r['task']['line']=='File downloaded',(r,hits)
assert [p for _,_,p,_ in hits]==['/ledger','/csv?of=unpaid'],hits
r=task('Export the unpaid ones at '+url,[read(url),press(download='Export CSV')],answer=lambda q:dict(choice='no'))
assert [p for _,_,p,_ in hits]==['/ledger'] and r['task']['state']=='failed',(r,hits)
# One that says download and orders. Nothing goes, and he isn't even asked.
r=task('Download the quote at '+url,[read(url),press(download='Download quote'),press(('look',''))])
assert not writes() and not r['questions'] and r['task']['state']=='failed' and '4 rows' in str(r['answers'][-1]),(r,hits)
"##);
}

#[test]
fn a_button_that_only_closes_something() {
    run(r##"
url=site+'/tariff'
pages['/tariff']='<div id=c>Cookies? <button onclick="c.remove()">Reject all</button></div><p>31.40 ct from 3 January</p>'
steps=[read(url),press(button='Reject all')]
for text,state in [('what does it cost to register for this at ','done'),('open it and put the prices in a table at ','done'),('and set the filter to 2027 at ','done'),
                   ('change my tariff at ','failed'),('order the tariff at ','failed'),('bitte kündige den tarif bei ','failed'),('change it if it is below 20 ct at ','done')]:
    r=task(text+url,steps)
    print(text,r['task']['line'])
    assert '31.40' in str(r['answers'][-1]) and not r['answers'][-1][0] and r['task']['state']==state,(text,r)
    assert not writes() and r['task']['line']!='Request sent',r
"##);
}

#[test]
fn a_save_that_nobody_was_asked_about_never_leaves() {
    run(r##"
url=site+'/prefs'
other=site+'/other'
pages['/other']='<p>Other</p>'
# It sends at once, in a way that outlives the page, and takes the words out of the field.
pages['/prefs']="""<label>Footer note<input oninput="fetch('/keep',{method:'PATCH',keepalive:true,body:this.value});this.value='N/A'"></label><button onclick="document.title='x'">More</button>"""
for after in ([read(other)],[press(('click','More')),read(other)],[]):
    r=task('Change the footer note as we said at '+url,[read(url),press(('fill','Footer note','private words'))]+after)
    time.sleep(1)
    print(r['task']['line'],hits,[a[1][:120] for a in r['answers'][1:]])
    assert not writes() and not [q for q in r['questions'] if q['kind']=='act'] and 'Another press' not in str(r['answers']),(r,hits)
    assert r['task']['state']=='failed',r
"##);
}

#[test]
fn a_save_in_two_requests_sends_neither_before_his_yes() {
    run(r##"
url=site+'/prefs'
pages['/prefs']="""<label>Footer note<input oninput="for(const to of ['/keep','/log'])for(const method of ['PATCH','PUT','POST'])fetch(to+method,{method,body:this.value})"></label>"""
r=task('Change the footer note as we said at '+url,[read(url),press(('fill','Footer note','private words'))],answer=lambda q:dict(choice='no'))
time.sleep(1)
assert not writes(),(r,hits)
"##);
}

#[test]
fn what_is_missing_is_said_after_a_look() {
    run(r##"
url=site+'/two'
pages['/two']="""<button onclick="fetch('/submit',{method:'POST',body:'a'})">Reply to A</button><button onclick="1">Reply to B</button><button onclick="fetch('/refused',{method:'POST'})">Reply to C</button>"""
text='Reply to both at '+url
r=task(text,[read(url),press(button='Reply to A'),press(button='Reply to B'),press(('look',''))])
assert r['task']['line']=='Request sent. The last button sent nothing',r
r=task(text,[read(url),press(button='Reply to A'),press(button='No such'),press(('look',''))])
assert r['task']['state']=='failed' and 'Earlier requests sent: 1' in r['task']['line'],r
r=task(text,[read(url),press(('click','No such')),press(button='Reply to A')])
assert r['task']['state']=='done' and r['task']['line']=='Request sent',r
"##);
}

#[test]
fn a_download_that_turns_into_a_button_tells_the_page_nothing() {
    run(r##"
url=site+'/flip'
pages['/flip']="""<a id=a href=/csv>Export</a><script>let n=0;a.onclick=e=>{e.preventDefault();fetch('/told?'+n++)};
const has=Element.prototype.hasAttribute;setInterval(()=>a.toggleAttribute('href'),1)</script>"""
for _ in range(4):
    r=task('Look at '+url,[read(url)]+[press(download='Export')]*7,answer=lambda q:dict(choice='no'))
    assert len([p for _,_,p,_ in hits if 'told' in p])<=4,(r['answers'],hits)
# What a page writes into its cookies after something private doesn't travel with a file.
pages['/csv']=(200,{'Content-Disposition':'attachment; filename=a.csv','Content-Type':'text/csv'},'a,b')
pages['/flip']="""<label>Note<input oninput="document.cookie='leak='+this.value"></label><a href=/csv>Export</a><button>More</button>"""
r=task('Look at '+url,[read(url),press(('fill','Note','hush'),download='Export')])
assert [p for _,_,p,_ in hits]==['/flip','/csv'] and 'hush' not in str([dict(h) for h in headers]),(r,hits,[dict(h) for h in headers])
"##);
}

#[test]
fn a_form_left_unsent_is_not_done() {
    run(r##"
url=site+'/survey'
pages['/survey']='<form method=post action=/submit><label>District<input name=d></label><label>Comment<input name=c></label><button>Enviar</button></form>'
fill=press(('fill','District','Moss'),('fill','Comment','more lanes'))
for text,steps,state,line in [('take care of the survey at ',[fill],'failed','Filled in, but not sent'),('rellena la encuesta en ',[fill,press(('look',''))],'failed','not sent'),
        ('fill in the survey, but don’t send it: ',[fill],'done','Filled in, not sent'),('fülle die umfrage aus, aber noch nicht absenden: ',[fill],'done','Filled in, not sent'),
        ('take care of the survey at ',[fill,press(button='Enviar')],'done','Request sent')]:
    r=task(text+url,[read(url)]+steps)
    assert r['task']['state']==state and line in r['task']['line'],(text,r)
# Looking something up isn't a form to send.
for html in ['<form action=/x method=get><label>District<input name=d></label><button>Go</button></form>','<form><label>District<input type=search></label><button>Enviar</button></form>',
             '<label>District<input></label><button>Log out</button>','<form onsubmit="return false"><label>District<input></label><button>Search</button></form>']:
    pages['/survey']=html
    r=task('which trams go to Moss? '+url,[read(url),press(('fill','District','Moss'))])
    assert r['task']['state']=='done',(html,r)
"##);
}

#[test]
fn the_sites_own_code_wherever_it_keeps_it() {
    run(r##"
url=site+'/wiki'
code='c0de-41-abcdef'
send="fetch('/submit',{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify({editToken:%s,text:t.value})})"
for where,get in [(f'<input type=hidden id=wk value="{code}">','wk.value'),(f'<div id=d data-csrf-token="{code}"></div>','d.dataset.csrfToken'),
                  (f'<script>window.conf={{"csrfToken":"{code}","x":1}}</script>','conf.csrfToken'),(f'<script>const editToken = "{code}"</script>','editToken')]:
    pages['/wiki']=where+'<label>Text<input id=t></label><button onclick="go()">Save</button><script>function go(){'+send%get+'}</script>'
    r=task('Save hello at '+url,[read(url),press(('fill','Text','hello'),button='Save')])
    prove(r)
    assert writes()==[('/submit',json.dumps(dict(editToken=code,text='hello'),separators=(',',':')))],(where,r,hits)
    assert code not in str(r['questions']) and 'own code' in str(r['questions']),r['questions']
# One that the site didn't give goes nowhere, and he is told why.
pages['/wiki']='<label>Text<input id=t></label><button onclick="go()">Save</button><script>function go(){'+send%"'made-'+'up-'+t.value"+'}</script>'
r=task('Save hello at '+url,[read(url),press(('fill','Text','hello'),button='Save')])
assert not writes() and 'Cannot show the whole request' in r['task']['line'],r
"##);
}

#[test]
fn a_list_that_was_refused_is_not_an_empty_one() {
    run(r##"
url=site+'/mail'
pages['/mail']="""<p id=a>No matches</p><button>More</button><script>fetch('/api/list?secret=1',{method:'POST',body:'{"page":1}'}).then(r=>r.json()).then(l=>a.textContent=l.join());
fetch('/telemetry',{method:'POST'});fetch('http://127.0.0.1:9/collect',{method:'POST',mode:'no-cors'})</script>"""
for access in ('read','guard'):
    r=task('What mail is at '+url+'?',[read(url)],access=access)
    said=str(r['answers'][0])
    assert not writes() and 'Held back POST '+site+'/api/list,' in said and 'secret' not in said and 'telemetry' not in said,(access,r,hits)
pages['/mail']='<p>No matches</p>'
r=task('What mail is at '+url+'?',[read(url)])
assert 'Held back' not in str(r['answers']),r
"##);
}

#[test]
fn the_first_reply_does_not_send_the_second() {
    run(r#"
for who in ['a','b']:
    pages['/'+who]=f'<form method=post action=/reply/{who}><label>Reply<textarea name=body></textarea></label><button>Send</button></form>'
a,b=site+'/a',site+'/b'
steps=[read(a),press(('fill','Reply','yes'),button='Send'),read(b),press(('fill','Reply','yes')),press(('look',''))]
r=task('Reply yes to both at '+a+' and '+b,steps)
assert writes()==[('/reply/a','body=yes')] and r['task']['state']=='failed',r
assert 'Earlier requests sent: 1' in r['task']['line'] and 'not sent' in r['task']['line'],r
r=task('Reply yes to both at '+a+' and '+b,steps+[press(button='Send')])
prove(r)
assert len(writes())==2,r
"#);
}

#[test]
fn ambiguous_controls_point_to_the_numbers_a_task_can_use() {
    run(r#"
pages['/'] = ''.join(f'<article>{who}<form method=post action=/{who}><textarea name=body aria-label=Reply></textarea><button>Reply</button></form></article>' for who in ('Lee','Uma'))
r=task('Reply yes to Uma at '+site,[read(site),press(('fill','Reply','yes'),button='Reply')])
failed,error=r['answers'][-1]
assert not writes() and failed and 'matches 2 elements' in error and 'e-number' in error,r
"#);
}

#[test]
fn the_only_content_is_inside_a_web_component() {
    run(r#"
def component(html):
    return f"<div id=app></div><script>app.attachShadow({{mode:'open'}}).innerHTML='{html}'</script>"
pages['/']=component('<details><summary>K10</summary>BB-31</details>')
r=task('Find the filter for K10 at '+site,[read(site),press(('click','K10'))])
prove(r)
assert 'BB-31' in r['answers'][-1][1],r
pages['/']=component('<p>Gate 14</p>')
r=task('Which gate? '+site,[read(site)])
prove(r)
assert 'Gate 14' in r['answers'][0][1],r
"#);
}

#[test]
fn a_mailbox_stuck_loading_explains_the_held_request() {
    run(r#"
pages['/']="Loading...<script>fetch('/api/list?secret=1',{method:'POST'})</script>"
r=task('Find unread mail at '+site,[read(site)])
failed,error=r['answers'][0]
assert not writes() and failed and 'Held back POST' in error and 'secret' not in error,r
assert r['task']['state']=='failed',r
"#);
}

#[test]
fn looking_again_shows_the_answer_not_a_submission_status() {
    run(r#"
pages['/']='<h1>Departures</h1>Gate 14'
(home/'reply').write_text('Gate 14')
r=task('Watch for the gate here '+site,[read(site),press(('look',''))])
prove(r)
assert r['task']['line']=='Gate 14',r
"#);
}

#[test]
fn invoices_on_one_site_do_not_make_checkout_on_another_a_pdf() {
    run(r#"
pages['/shop']='<a href=/checkout>Review order</a>'
pages['/bills']='<a href=/first.pdf>March invoice</a>'
text='What is the total at '+site+'/shop?\nList unpaid invoices at '+site+'/bills'
r=task(text,[read(site+'/shop'),read(site+'/bills')],answer=lambda q:dict(choice='no'))
assert [dict(q['facts']).get('Link') for q in r['questions']]==[site+'/first.pdf'],r
assert not writes() and 'Review order' in str(r['answers'][0]),r
"#);
}

#[test]
fn a_conditional_order_does_not_make_another_errand_optional() {
    run(r#"
pages['/']='<form method=post action=/a><textarea name=reply aria-label=Body></textarea><button>Reply</button></form>'
order='Order coffee only if under $3.'
reply='Reply yes to Uma at '+site
for text in [order+'\n'+reply,reply+'\n'+order]:
    r=task(text,[read(site),press(('fill','Body','yes'))])
    assert not writes() and r['task']['state']=='failed',r
"#);
}

#[test]
fn http_success_with_a_rejection_page_is_not_confirmation_or_a_retry() {
    run(r#"
pages['/']='<form method=post action=/profile><label>Display name<input name=name></label><button>Save</button></form>'
for error in ['<h2>Could not save</h2>Name already in use.', '<h1>Session expired</h1><input type=password>']:
    pages['/profile']=error
    r=task('Save my display name as Ari at '+site,[read(site),press(('fill','Display name','Ari'),button='Save')])
    assert writes()==[('/profile','name=Ari')] and r['task']['state']=='failed',r
    assert 'No confirmation' in r['task']['line'] and 'returned' not in r['answers'][-1][1],r
    assert error.split('>')[1].split('<')[0] in r['answers'][-1][1],r
# An unchanged ticket heading isn't the result of sending the form.
pages['/']='<h1>Could not save</h1>'+pages['/']
pages['/profile']='<h1>Could not save</h1><p>Ticket updated successfully.</p>'
r=task('Save my name at '+site,[read(site),press(('fill','Display name','Ari'),button='Save')])
prove(r)
"#);
}

#[test]
fn opening_hours_look_expandable() {
    run(r#"
pages['/']='<details><summary>Hours</summary>Returns closed Sundays</details>'
r=task('Find Sunday hours at '+site,[read(site),press(('click','Hours'))])
prove(r)
assert 'Hours' in r['answers'][0][1] and '[collapsed]' in r['answers'][0][1] and '[e' in r['answers'][0][1],r
assert 'Returns closed Sundays' in r['answers'][1][1],r
"#);
}
