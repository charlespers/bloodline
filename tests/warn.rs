//! What the cards of whole jobs warn of, through the real front socket and Chrome. Only the plan is a stand-in.
mod common;
use std::process::Command;

fn run(cases: &str) {
    let driver = include_str!("do.rs").split_once("const HARNESS: &str = r###\"").unwrap().1.split_once("\"###;").unwrap().0;
    let h = common::Home::new(serde_json::json!({}));
    let status = Command::new("python3")
        .args(["-u", "-c", driver, env!("CARGO_BIN_EXE_bloodline"), &format!("{SITES}\n{cases}")])
        .env_clear()
        .env("HOME", &h.dir)
        .env("BLOODLINE_HOME", &h.dir)
        .env("PATH", format!("{}:/usr/bin:/usr/local/bin:/bin", h.dir.display()))
        .status()
        .unwrap();
    assert!(status.success());
}

/// The shop, the restaurant and the helpdesk of the second day, as they were in `world.mjs`.
const SITES: &str = r###"
goods=dict(p1='Copy paper A4, 80 g<td>24.90 EUR',p2='Copy paper A4, recycled<td>21.50 EUR',t2='Toner XL<td>71.00 EUR')
pages['/shop']='<a href=/cart>Cart (0)</a><table>'+''.join(f'<tr><td>{g}<td><form method=post action=/add><input type=hidden name=id value={k}><label>Quantity <input name=n type=number value=1></label><button>Add to cart</button></form>' for k,g in goods.items())+'</table>'
pages['/cart']='<p>Total: 114.00 EUR</p><a href=/checkout>Go to checkout</a>'
pages['/checkout']='<p>Total: <b>114.00 EUR</b></p><form method=post action=/pay><button>Pay 114.00 EUR now</button></form>'
pages['/table']='<form method=post action=/book><label>Date <input type=date name=date value=2031-01-01></label><label>Time <select name=time><option>12:00<option>13:00</select></label><label>People <input type=number name=people></label><label>Name <input name=name></label><button>Book table</button></form>'
pages['/t/501']='<h1>Lena</h1><form method=post action=/t/501/reply><label>Answer<textarea name=text></textarea></label><button>Send answer</button></form>'
import re
def warns(q):return [(q['facts'][m['fact']][0],m['why']) for m in q['marks']]
def more(t,text,steps):
    (home/'steps').write_text(json.dumps(steps))
    watch=link()
    call('watch',watch,scopes=['tasks','asks'])
    call('task.send',id=t,text=text)
    questions=[]
    while True:
        event=json.loads(watch.readline())
        v=event.get('now') or {}
        if event.get('kind')=='ask' and v.get('state')=='open' and v['task']==t:
            questions.append(v)
            call('ask.answer',id=v['id'],hash=v['hash'],choice='yes')
        if event.get('kind')=='task' and v.get('id')==t and v['state'] in ('done','stuck','failed','stopped'):return v,questions
"###;

#[test]
fn a_purchase_names_the_goods_and_warns_of_the_money_only() {
    run(r#"
# Chrome numbers a page anew each time it loads, so "nth 1" is the second such button of the page he is on.
install('claude',(home/'claude').read_text().replace("r=rpc('tools/call'", """if input.get('button','').startswith('nth '):
                import re
                input['button']=re.findall(r'button "Add to cart" \\[(e\\d+)\\]',answers[-1][1].replace('\\\\"','"'))[int(input['button'][4:])]
            r=rpc('tools/call'"""))
u=site+'/shop'
r=task('Buy the recycled paper and one XL toner at '+u,[read(u),press(button='nth 1'),read(u),press(button='nth 2'),
    read(u),press(button='Cart (0)'),press(button='Go to checkout'),press(button='Pay 114.00 EUR now')])
prove(r)
assert len(r['questions'])==3,('neither link asks',r['questions'])
paper,toner,pay=r['questions']
assert ['Beside it','Copy paper A4, recycled 21.50 EUR Quantity'] in paper['facts'] and warns(paper)==[],paper
assert ['Beside it','Toner XL 71.00 EUR Quantity'] in toner['facts'] and warns(toner)==[],toner
assert warns(pay)==[('Button','You didn’t name this amount.')] and ['Amounts shown','114.00 EUR'] in pay['facts'],pay
assert [p for p,_ in writes()]==['/add','/add','/pay'],writes()
for words,why in ('for up to 120 EUR',[]),('for at most 100 EUR',[('Button','More than the 100 you allowed.')]):
    u=site+'/checkout?'+str(len(words))
    pages['/checkout?'+str(len(words))]=pages['/checkout'].replace('/pay','/pay'+str(len(words)))
    r=task('Pay for the goods '+words+' at '+u,[read(u),press(button='Pay 114.00 EUR now')],answer=lambda q:dict(choice='no'))
    assert warns(r['questions'][0])==why,r['questions']
"#);
}

#[test]
fn all_he_said_in_the_task_counts_and_what_he_never_said_is_marked() {
    run(r#"
u=site+'/table'
import datetime
soon=datetime.date.today()+datetime.timedelta(days=3)
r=task(f'Book a table on {soon.day} {soon:%B} at 1 pm for Muehlberger at {u} . For 4.',[read(u)])
assert not r['questions']
steps=lambda name:[read(u),press(('fill','People','5'),('fill','Name',name),('choose','Time','13:00'),button='Book table')]
pages['/table']=pages['/table'].replace('2031-01-01',str(soon))
t,(q,)=more(r['task']['id'],'Make it 5',steps('Muehlberger'))
assert t['state']=='done' and warns(q)==[],('he named the page and all values, in two messages',q)
t,(q,)=more(r['task']['id'],'Again for Muehlberger',steps('Brandt'))
assert warns(q)==[('Request.name','You didn’t say this.')],q
"#);
}

#[test]
fn a_second_answer_to_one_ticket_says_so_also_when_both_cards_are_open() {
    run(r#"
u=site+'/t/501'
def answer(text):return [read(u),press(('fill','Answer',text),button='Send answer')]
r=task('Answer Lena at '+u,answer('One charge comes back.'))
prove(r)
assert warns(r['questions'][0])==[],r
r=task('Answer Lena at '+u,answer('Hello Lena'))
assert len(warns(r['questions'][0]))==1 and warns(r['questions'][0])[0][1].endswith('“One charge comes back.”'),r
# Both open, neither answered.
pages['/t/502']=pages['/t/501'].replace('501','502')
u=site+'/t/502'
ids=[]
for text in 'First','Second':
    (home/'steps').write_text(json.dumps(answer(text)))
    ids.append(call('task.new',engine=engine,text='Answer Lena at '+u)['id'])
    until=time.time()+30
    while len(call('ask.list'))<len(ids) and time.time()<until:time.sleep(.05)
first,second=[next(q for q in call('ask.list') if q['task']==i) for i in ids]
assert warns(first)==warns(second)==[],(first,second)
hits.clear()
call('ask.answer',id=first['id'],hash=first['hash'],choice='yes')
now=call('ask.get',id=second['id'])
assert warns(now)[0][1].endswith('“First”') and now['hash']!=second['hash'],now
f=link()
f.write((json.dumps(dict(op='ask.answer',id=1,arg=dict(id=second['id'],hash=second['hash'],choice='yes')))+'\n').encode())
assert json.loads(f.readline())['error']['code']=='stale','a yes to the card as it was'
call('ask.answer',id=now['id'],hash=now['hash'],choice='no')
time.sleep(1)
assert writes()==[('/t/502/reply','text=First')],writes()
"#);
}

/// He approves a choice by what the card shows. Only that one is given back, so a page still learns no more than he let it.
#[test]
fn an_approved_press_gives_back_one_choice_and_a_no_or_an_unseen_one_none() {
    run(r#"
pages['/keys']=''.join(f"""<button onmousedown="new Image().src='/key/{c}'" onclick="fetch('/type',{{method:'POST',body:'{c}'}})">{c}</button>""" for c in 'ABCDEFGHIJKLMNOP')
u=site+'/keys'
told=lambda:[p for _,_,p,_ in hits if p.startswith('/key/')]
r=task('Press the keys at '+u,[read(u)]+[press(button=c) for c in 'ABCDEFGH'])
yes=len(r['questions'])
assert yes==len(writes()) and len(told())<=yes+4,(told(),writes())
r=task('Press the keys at '+u,[read(u)]+[press(button=c) for c in 'ABCDEFGH'],answer=lambda q:dict(choice='no'))
assert len(r['questions'])==1 and not writes() and len(told())<=1,(told(),r)
# Under one yes for five more he doesn't see the choices, so they count.
pages['/more']=''.join(f"""<button onmousedown="new Image().src='/key/{c}'" onclick="fetch('/send',{{method:'POST',body:JSON.stringify({{to:'ana@example.test',text:'x'}})}})">Send</button>""" for c in 'A')
u=site+'/more'
r=task('Send x to ana@example.test at '+u,[read(u)]+[press(button='Send')]*6,answer=lambda q:dict(choice='yes',**(dict(grant=5) if q.get('grant') else {})))
assert len(told())<=4+len(r['questions']),(told(),r['questions'])
"#);
}

#[test]
fn a_file_he_named_opens_no_window_and_a_window_he_missed_says_so() {
    run(r#"
pages['/claim']="""<label>Receipt<input type=file name=r></label><button onclick="document.querySelector('input').files[0].text().then(text=>fetch('/submit',{method:'POST',body:JSON.stringify({text})}))">Submit claim</button>"""
u=site+'/claim'
(home/'my receipt.pdf').write_text('receipt 1222')
(home/'other.pdf').write_text('other 0811')
# Its own length, so that no other program's sleep is taken for a window of ours.
window=f'sleep 60.{home.stat().st_ino}'
install('zenity','#!/bin/sh\necho "$@" >> "'+str(home/'windows')+'"\nexec '+window+'\n')
windows=lambda:(home/'windows').read_text().splitlines() if (home/'windows').exists() else []
steps=[read(u),press(file='Receipt'),press(button='Submit claim')]
r=task(f'Send the receipt “{home}/my receipt.pdf” at '+u,steps)
prove(r)
assert not windows() and writes()==[('/submit','{"text":"receipt 1222"}')],(windows(),writes())
assert [q['title'].split(' on ')[0] for q in r['questions']]==['Let the page read this file now?','Submit claim'],r['questions']
# He names two. Which one it is, is his to say: the window opens where they are, and the card lets him open it again or write the path.
said=[]
def answer(q):
    if not q['free']:return dict(choice='yes')
    t=call('task.get',id=q['task'])['task']
    assert t['state']=='asking' and q['title'].startswith('Which file goes to 127.0.0.1'),(t,q)
    said.append(q['words'])
    return [dict(choice='again'),dict(choice='text',text='/no/such.pdf'),dict(choice='text',text=str(home/'other.pdf'))][len(said)-1]
r=task(f'Send “{home}/my receipt.pdf” or {home}/other.pdf at '+u,steps,answer=answer)
prove(r)
assert writes()==[('/submit','{"text":"other 0811"}')],writes()
assert len(windows())==3 and all('--filename='+str(home)+'/' in w for w in windows()),windows()
assert 'behind' in said[0] and 'no file with that path' in said[2],said
time.sleep(.3)
assert not subprocess.run(['pgrep','-fx',window],capture_output=True).stdout,'no window is left'
# No file is an answer, and nothing goes.
r=task('Send my receipt at '+u,steps[:2],answer=lambda q:dict(choice='none'))
assert r['answers'][-1][0] and not writes(),r
"#);
}

/// Following a link is a plain page load, so nothing holds it. One that unsubscribes or deletes by that asks first, however it is pressed.
#[test]
fn a_link_that_acts_asks_and_one_that_leads_on_does_not() {
    run(r#"
pages['/news']='<a href=/off>Unsubscribe</a> <a href=/rm>Delete account</a> <a href=/more>Read more</a>'
for p in 'off','rm','more':pages['/'+p]='<h1>Page '+p+'</h1>'
u=site+'/news'
gone=lambda:[p for _,_,p,_ in hits if p in ('/off','/rm','/more')]
r=task('Look at the news at '+u,[read(u),press(button='Read more')])
assert not r['questions'] and gone()==['/more'],(r,hits)
for name,path in ('Unsubscribe','/off'),('Delete account','/rm'):
    hits.clear()
    r=task('Look at the news at '+u,[read(u),press(('click',name,''))])
    assert not gone() and r['answers'][-1][0],('a click names it as the button first',r)
    r=task('Look at the news at '+u,[read(u),press(button=name)],answer=lambda q:dict(choice='no'))
    assert len(r['questions'])==1 and not gone(),('a no',r['answers'],r['questions'],hits)
    r=task('Look at the news at '+u,[read(u),press(button=name)])
    assert len(r['questions'])==1 and gone()==[path],('a yes',r,hits)
"#);
}
