// The same real front, plan stand-in, Chrome and local sites as do.rs.
use super::run;

#[test]
fn keep_the_answer_but_end_with_the_browser_verdict() {
    run(r#"
url=site+'/desk'
r=task('Send at '+url,[read(url)])
print('missing send',r['seconds'],len(r['questions']))
assert r['task']['state']=='failed' and not writes()
agent,note=r['messages'][-2:]
assert agent['role']=='agent' and agent['text']=='Done' and agent['state']=='cut',r
assert note['role']=='note' and note['text']==r['task']['line'] and 'no confirmed request' in note['text']
r=task('Inspect '+url,[read(url)])
prove(r)
assert r['task']['line']=='No request sent',r
(home/'reply').write_text('**Oslo** opens at nine.')
r=task('When does it open? '+url,[read(url)])
assert r['task']['line']=='Oslo opens at nine.',r
(home/'reply').unlink()
"#);
}

#[test]
fn three_tickets_with_redirects_even_after_traffic_stops() {
    run(r#"
urls=[site+'/t/'+str(i) for i in range(501,504)]
steps=[]
for i,url in enumerate(urls):
    path='/t/'+str(i+501)
    pages[path]=f'<form method=post action={path}/reply><label>Answer<textarea name=text></textarea></label><button>Send answer</button></form>'
    pages[path+'/reply']=(303,{'Location':path},'')
    steps.extend([read(url),press(('fill','Answer','Reply '+str(i)),button='Send answer')])
r=task('Send replies at '+' '.join(urls),steps)
print('tickets',r['seconds'],len(r['questions']),len(writes()),r['answers'][-1])
prove(r)
assert writes()==[('/t/'+str(i+501)+'/reply','text=Reply+'+str(i)) for i in range(3)]
assert len(r['questions'])==len(r['receipts'])==3 and all(x['status']==303 for x in r['receipts'])
# The site leads back to each ticket, and its own page after the reply is read. Nothing else is loaded.
assert [(m,p) for _,m,p,_ in hits]==[x for i in range(501,504) for x in (('GET',f'/t/{i}'),('POST',f'/t/{i}/reply'),('GET',f'/t/{i}'))],hits
r=task('Send Reply 0 at '+urls[0],steps[:2])
prove(r)
assert [p for _,_,p,_ in hits]==['/t/501','/t/501/reply','/t/501'],hits
# A form sent in the background is led on too. Only a page of the site at the end is an answer, not its sign-in or an error.
for end in ('/sign-in','/refused'):
    pages['/lost']=(303,{'Location':end},'')
    pages['/js']='<button onclick="fetch(\'/lost\',{method:\'POST\'})">Submit</button>'
    r=task('Send at '+site+'/js',[read(site+'/js'),press(button='Submit')])
    assert len(writes())==1 and r['task']['state']=='failed',r
pages['/js']="""<button onclick="fetch('/t/501/reply',{method:'POST'})">Submit</button>"""
r=task('Send at '+site+'/js',[read(site+'/js'),press(button='Submit')])
prove(r)
assert len(writes())==1 and r['task']['line']=='Request sent',r
"#);
}

#[test]
fn multipart_needs_the_chosen_bytes_and_a_separate_send_yes() {
    run(r#"
from email import policy
from email.parser import BytesParser
# Chrome can encode binary postData with an unpaired UTF-16 surrogate.
payload=bytes.fromhex('ed a0 80 00 d8 01 df 08 08')*2000+bytes(range(256))*400
(home/'sheet.txt').write_bytes(payload)
url=site+'/claim'
pages['/claim']="""<form method=post enctype=multipart/form-data>
<label>Name <input name=name></label><label>Amount <input name=amount type=number step=.01></label>
<label>Receipt <input name=receipt type=file></label><button>Submit claim</button></form>"""
def receive(self):
    body=self.rfile.read(int(self.headers['content-length']))
    hits.append((0,'POST',self.path,BytesParser(policy=policy.default).parsebytes(
        b'Content-Type: '+self.headers['Content-Type'].encode()+b'\r\n\r\n'+body)))
    self.send_response(200)
    self.end_headers()
    self.wfile.write(b'Received')
Site.do_POST=receive
steps=[read(url),press(('fill','Name','Jo'),('fill','Amount','12.50'),file='Receipt'),press(button='Submit claim')]
r=task('Send claim at '+url,steps)
print('claim',r['seconds'],len(r['questions']),len(writes()),r['answers'][-1])
prove(r)
assert len(writes())==1 and len(r['questions'])==2
path,message=writes()[0]
assert path=='/claim'
parts=list(message.iter_parts())
assert [(p.get_param('name',header='content-disposition'),p.get_payload(decode=True)) for p in parts]==[
    ('name',b'Jo'),('amount',b'12.50'),('receipt',payload)]
assert parts[-1].get_filename()=='sheet.txt'
facts=dict(r['questions'][1]['facts'])
assert facts['Request.name']=='Jo' and facts['Request.amount']=='12.50' and 'sheet.txt' in facts['Request.receipt']
r=task('Send claim at '+url,steps,answer=lambda q:dict(choice='yes' if 'File' in dict(q['facts']) else 'no'))
assert len(r['questions'])==2 and not writes() and r['task']['state']=='failed',r
# Replace it after selection with a different file of identical name and size.
pages['/claim']+="""<script>document.forms[0].onformdata=e=>{
  const f=e.formData.get('receipt')
  e.formData.set('receipt',new File([new Uint8Array(f.size)],f.name))
}</script>"""
r=task('Send claim at '+url,steps)
assert len(r['questions'])==1 and not writes() and r['task']['state']=='failed',r
"#);
}

#[test]
fn the_outline_points_to_whole_fields_and_pickers() {
    run(r#"
url=site+'/calendar'
values=dict(date='2028-02-29',time='13:00',month='2028-02',week='2028-W09')
values['datetime-local']='2028-02-29T13:00'
pages['/calendar']='<form method=post action=/book>'+''.join(f'<label>{k}<input name={k} type={k}></label>' for k in values)+"""
<label>Table<input role=combobox readonly onclick="document.querySelector('section').hidden=false"></label>
<section hidden><div role=option onclick="document.querySelector('[name=table]').value=3">Garden</div></section>
<input type=hidden name=table><button>Book</button></form>"""
r=task('Book at '+url,[read(url),press(*[('fill',k,v) for k,v in values.items()],('choose','Table','Garden'),button='Book')])
print('calendar',r['seconds'],len(r['questions']),r['answers'])
outline=r['answers'][0][1]
assert 'spinbutton' not in outline and 'Show date picker' not in outline and outline.count('[e')==7
prove(r)
assert parse_qs(writes()[0][1])=={k:[v] for k,v in dict(values,table='3').items()}
r=task('Book at '+url,[read(url),press(('fill','date','2027-02-29'),button='Book')])
assert not writes() and 'date' in r['task']['line'] and 'outside your message' not in str(r['answers']),r
"#);
}

#[test]
fn date_ref_fills_the_input() {
    let h = super::common::Home::new(serde_json::json!({}));
    h.cli("date", &["session", "--engine", "chrome"]);
    let out = h.run(
        "date",
        r#"await open('SITE');await page.evaluate(()=>document.body.innerHTML='<label>Arrival<input type=date></label>')
    const id=(await snap()).match(/Date "Arrival" \[(e\d+)\]/)[1]
    await ref(id).fill('2028-02-29');return page.inputValue('input')"#,
    );
    assert!(out.contains("2028-02-29"), "{out}");
}

#[test]
fn invoices_are_read_together_and_only_on_the_reviewed_site() {
    run(r###"
def invoice(i):
    return (200,{'Content-Type':'application/pdf'},f"""%PDF-1.4
1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj
3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >> endobj
4 0 obj << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> endobj
5 0 obj << /Length 51 >>
stream
BT /F1 12 Tf 50 700 Td (ID {i} EUR {i*9}.50) Tj ET
endstream
endobj
trailer << /Root 1 0 R >>
%%EOF""")
url=site+'/bills'
other=serve()
pages['/bills']=''.join(f'<a href="/{i}.pdf">Invoice</a>' for i in range(5))+f'<a href="{other}/other.pdf">PDF</a>'
for i in range(5):pages[f'/{i}.pdf']=invoice(i)
# The plan can only build rows from text it actually got.
install('claude',(home/'claude').read_text().replace("result='Done'",r"""result='id,eur\n'+'\n'.join(','.join(row) for row in __import__('re').findall(r'ID (\d+) EUR ([0-9.]+)',str(answers)))"""))
def invoices(choice):
    return task('Put all five PDF invoices in CSV from '+url,[read(url)],answer=lambda q:dict(choice=choice))
r=invoices('yes')
print('invoices',r['seconds'],len(r['questions']),r['messages'][-1]['text'])
prove(r)
assert r['messages'][-1]['text']=='id,eur\n0,0.50\n1,9.50\n2,18.50\n3,27.50\n4,36.50',r
assert len(r['questions'])==1 and len(hits)==6 and all(not p.endswith('other.pdf') for _,_,p,_ in hits),hits
r=invoices('no')
assert len(hits)==1,hits
pages['/1.pdf']=(302,{'Location':other+'/other.pdf'},'')
r=invoices('yes')
assert not any(p.endswith('other.pdf') for _,_,p,_ in hits) and r['task']['state']=='failed',r
"###);
}

#[test]
fn routine_site_reads_survive_new_tasks_not_revocation() {
    run(r#"
url=site+'/desk'
pages['/desk']='<a href=/ticket>Ticket</a>'
pages['/ticket']='<form method=post action=/submit><button>Send</button></form>'
def new(access):
    return call('routine.put',name='Morning',schedule='every 2 hours',engine='claude',access=access,plan_ok=True,instructions='Read tickets at '+url)['id']
watch=link()
call('watch',watch,scopes=['asks','tasks'])
def morning(routine,choice=None,attempt=False):
    hits.clear()
    start=time.monotonic()
    (home/'steps').write_text(json.dumps([read(url),read(site+'/ticket')]+([press(button='Send')] if attempt else [])))
    u=call('routine.run',id=routine)
    asked=[]
    while True:
        event=json.loads(watch.readline())
        v=event.get('now') or {}
        if event.get('kind')=='ask' and v.get('state')=='open' and v['task']==u['task']:
            asked.append(v)
            options=[x['key'] for x in v['choices']]
            print('morning question',options)
            assert choice in options,v
            call('ask.answer',id=v['id'],hash=v['hash'],choice=choice)
        if event.get('kind')=='task' and v.get('id')==u['task'] and v.get('state') in ('done','stuck','failed','stopped'):break
    print('morning',round(time.monotonic()-start,2),len(asked))
    assert len(asked)==int(choice is not None) and not writes(),(asked,hits)
    assert (v['state']=='done')==(choice!='no' and not attempt),v
    assert ('/ticket' in [p for _,_,p,_ in hits])==(choice!='no'),hits
    return u['task']
r=new('guard')
a=morning(r,'routine')
watch.close()
subprocess.run([binary,'stop','--force'],check=True)
subprocess.run([binary,'ws','task.list'],stdout=subprocess.DEVNULL,check=True)
watch=link()
call('watch',watch,scopes=['asks','tasks'])
assert morning(r)!=a
morning(r,attempt=True)
right,=call('site.access')
assert right['routine']==r and right['origin']==site
other=new('read')
morning(other,'no')
call('site.revoke',id=right['id'])
assert not call('site.access')
morning(r,'no')
s=new('read')
morning(s,'routine')
morning(s)
call('site.block',origin=site)
call('site.block',origin=site,blocked=False)
assert not call('site.access')
"#);
}

#[test]
fn one_read_waits_for_sign_in_and_returns_the_private_page() {
    run(r###"
# A fresh Chrome plays the user window. The fixture site signs it in
# automatically. The image request proves the page loaded before Save.
import shutil
chrome=next(shutil.which(x) for x in ('google-chrome-stable','google-chrome','chromium','chromium-browser','brave') if shutil.which(x))
install('google-chrome-stable','#!/bin/sh\nexec '+chrome+' --headless=new "$@"\n')
url=site+'/private'
ready=threading.Event()
def web(self):
    hits.append((0,'GET',self.path,''))
    if self.path=='/ready':ready.set()
    if self.path=='/private' and 'fixture=mock' not in self.headers.get('Cookie',''):
        self.send_response(303)
        self.send_header('Location','/login')
        self.end_headers()
        return
    self.send_response(200)
    if self.path=='/login':self.send_header('Set-Cookie','fixture=mock; Path=/; Max-Age=120')
    self.send_header('Content-type','text/html')
    self.end_headers()
    self.wfile.write(b'<input type=password><img src=/ready>' if self.path=='/login' else b'<p>Invoice 7721</p>')
Site.do_GET=web
def yes(q):
    assert q['kind']=='sign-in' and ['Site',site] in q['facts'],q
    if len(accepted)==0:ready.clear()
    else:assert ready.wait(8)
    accepted.append(q)
    return dict(choice='yes')
for n in [2,1]:
    accepted=[]
    r=task('Read '+url,[read(url)],answer=yes)
    print('sign in',r['seconds'],len(accepted))
    prove(r)
    assert 'Invoice 7721' in r['answers'][0][1] and len(accepted)==n,(r,hits)
r=task('Read '+url,[read(url),read(url)],answer=lambda q:dict(choice='no'))
assert len(r['questions'])==1 and r['task']['state']=='failed' and '7721' not in str(r['answers']),r
"###);
}

#[test]
fn booking_waits_for_the_time_and_looks_it_up_like_any_option() {
    run(r#"
url=site+'/table'
pages['/table']="""<form method=post action=/book><label>Date<input type=date name=date></label>
<label>Time<select name=time onchange="fetch('/live?'+this.value)">
<option disabled>12:30<option>13:00<option>19:00</select></label>
<label>People<input name=people type=number min=1 max=8></label>
<label>Name<input name=name></label><label>Phone<input name=phone type=tel></label>
<label><input name=news type=checkbox checked>Offers</label><button>Book</button></form>"""
# Only the user's reply supplies the time.
install('claude',(home/'claude').read_text().replace("r=rpc('tools/call'", """if name=='press':input['steps'][0]['value']=answers[-1][1]
            r=rpc('tools/call'"""))
steps=[read(url),('ask',dict(text='12:30 is full. What time instead?')),
    press(('choose','Time',''),('fill','Date','2026-12-31'),('fill','People','4'),('fill','Name','Jo'),
          ('fill','Phone','0123'),('click','Offers'),button='Book')]
r=task('Book 4 at 12:30 on 31 December, Jo 0123, no offers. '+url,steps,
    answer=lambda q:dict(choice='text',text='19:00') if q['free'] else dict(choice='yes'))
print('booking',r['seconds'],len(r['questions']),len(writes()))
prove(r)
assert [path for _,_,path,_ in hits]==['/table','/live?19:00','/book'],hits
assert parse_qs(writes()[0][1])==dict(time=['19:00'],date=['2026-12-31'],people=['4'],name=['Jo'],phone=['0123'])
_,card=r['questions']
marked=[card['facts'][m['fact']][0] for m in card['marks']]
assert marked==[],('he said all of it, the date in his own way',marked)
"#);
}

#[test]
fn the_browser_is_working_while_the_site_answers() {
    run(r#"
url=site+'/send'
pages['/send']='<form method=post action=/wait><button>Send</button></form>'
state=[]
def received(self):
    # The answer has committed. The response has not started yet.
    state.append(call('task.list')[0]['state'])
    self.send_response(200)
    self.end_headers()
    self.wfile.write(b'Received')
Site.do_POST=received
r=task('Send at '+url,[read(url),press(button='Send')])
prove(r)
assert state==['working'],state
"#);
}

#[test]
fn an_answer_is_not_a_receipt_for_an_earlier_step() {
    run(r#"
url=site+'/two'
pages['/two']="""<button onclick="fetch('/refused',{method:'POST'})">Start</button>
<button onclick="fetch('/submit',{method:'POST'})">Send</button>"""
r=task('Send at '+url,[read(url),press(('click','Start'),button='Send')])
assert len(r['questions'])==1 and writes()==[('/refused','')],(r,hits)
assert r['task']['state']=='failed' and '403' in r['task']['line'],r
"#);
}

#[test]
fn an_order_left_to_what_the_page_says_may_end_without_one() {
    run(r#"
url=site+'/monitor'
pages['/monitor']='<p>Total with shipping: $185.00</p><form method=post action=/pay><button>Buy</button></form>'
for text,state,line in [('buy this monitor only if the total with shipping is under 100','done','Nothing was sent'),
                        ('buy this monitor','failed','no confirmed request')]:
    r=task(text+' '+url,[read(url)])
    assert not writes() and r['task']['state']==state and line in r['task']['line'],r
# One he said no to, or that couldn't be sent, is no such answer.
r=task('buy this if it is under 200 '+url,[read(url),press(button='Pay')])
assert not writes() and r['task']['state']=='failed',r
"#);
}
