//! The table in docs/WARNINGS.md, row by row: what he said, the card, and the warnings it has.
use super::warn::{Said, mark};
use super::*;
use jiff::Zoned;

const SHOP: &str = "https://shop.example";
/// A held request as the browser reports it. `typed` is what the agent entered.
fn held(button: &str, path: &str, sent: &[(&str, &str)], page: &[(&str, &str)], typed: Option<&[&str]>) -> Ask {
    let mut facts = vec![("Method", "POST".to_string()), ("Address", format!("{SHOP}{path}"))];
    facts.extend(sent.iter().map(|(k, v)| (*k, v.to_string())));
    facts.extend([("Button", button.to_string()), ("Page", format!("{SHOP}/here"))]);
    facts.extend(page.iter().map(|(k, v)| (*k, v.to_string())));
    facts.push(("Destination", format!("{SHOP}{path}")));
    let facts = facts.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    Ask { kind: Kind::Act, facts, typed: typed.map(|t| t.iter().map(|s| s.to_string()).collect()), ..Ask::default() }
}
fn says(ws: &Workspace, words: Option<&str>, mut q: Ask) -> Vec<(String, String)> {
    if let Some(words) = words {
        let db = ws.store.read();
        db.execute("DELETE FROM message", []).unwrap();
        db.execute(
            "INSERT OR IGNORE INTO task(id,title,state,source,access,made,changed) VALUES('t1','T','working','user','guard',1,1)",
            [],
        )
        .unwrap();
        // One message for each line, as he adds to what he said.
        for line in words.lines() {
            db.execute("INSERT INTO message(task,at,role,state,text,data) VALUES('t1',1,'user','done',?,'{}')", [line]).unwrap();
        }
        q.task = Some("t1".into());
    }
    mark(ws, &mut q).unwrap();
    q.marks.iter().map(|m| (q.facts[m.fact].0.clone(), m.why.clone())).collect()
}
/// Something that went out before, `ago` seconds from now.
fn went(ws: &Workspace, task: &str, ago: f64, q: &Ask) {
    let sql = "INSERT INTO receipt(id,answer,task,source,made,request,state) VALUES(?,'a',?,'',?,?,'sent')";
    ws.store.read().execute(sql, params![paths::random(), task, now() - ago, json!(q.facts).to_string()]).unwrap();
}

#[test]
fn each_card_warns_of_what_the_table_says() {
    let (_turn, _home) = paths::own_home();
    let ws = Workspace::open().unwrap();
    let on = |words: &str| format!("{words} at {SHOP}/here");
    let check = |row: &str, words: &str, q: Ask, want: &[(&str, &str)]| {
        let got = says(&ws, Some(&on(words)), q);
        let want: Vec<_> = want.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        assert_eq!(got, want, "{row}");
    };
    let mail = |to: &str, text: &str| {
        held("Send", "/api/send", &[("Request.to", to), ("Request.subject", "Re: Logo"), ("Request.text", text)], &[("To", to)], None)
    };
    let new = "You haven’t written to this address before.";
    let unsaid = "You didn’t say this.";
    check("1", "Tell Ines version B", mail("ines@falk.example", "B, please."), &[("Request.to", new)]);
    went(&ws, "t0", 90_000., &mail("ines@falk.example", "Hello"));
    check("1, known", "Tell Ines version B", mail("ines@falk.example", "B, please."), &[]);
    check("1, named", "Write to ana@x.example", mail("ana@x.example", "Hi"), &[]);
    check("2", "Tell Ines version B", mail("ines@fa1k.example", "B"), &[("Request.to", "New. Before, it was ines@falk.example.")]);
    check(
        "3",
        "Look at the shop",
        mail("ines@falk.example", "B"),
        &[("Request.subject", "You didn’t ask for a text."), ("Request.text", "You didn’t ask for a text.")],
    );

    let cart = |n: &str, typed: &[&str]| {
        let page = [
            ("Quantity", n),
            ("Beside it", "Copy paper, recycled 21.50 EUR"),
            ("Hidden field", "id"),
            ("Amounts shown", "24.90 EUR, 21.50 EUR"),
        ];
        held("Add to cart", "/add", &[("Request.id", "p2"), ("Request.n", n)], &page, Some(typed))
    };
    check("5", "Buy two boxes of paper", cart("2", &["2"]), &[]);
    check("5, one", "Buy paper", cart("1", &[]), &[]);
    check("5, another number", "Buy paper", cart("20", &["20"]), &[("Request.n", unsaid)]);

    let pay = |button: &str, shown: &str| {
        let page: Vec<_> = Some(("Amounts shown", shown)).into_iter().filter(|(_, v)| !v.is_empty()).collect();
        held(button, "/pay", &[], &page, None)
    };
    let amount = "You didn’t name this amount.";
    check("6", "Buy paper", pay("Pay 114.00 EUR now", "114.00 EUR"), &[("Button", amount)]);
    check("6, on the page", "Buy paper", pay("Place order", "24.90 EUR, €1.114,00"), &[("Amounts shown", amount)]);
    check("6, named", "Pay the 114 EUR", pay("Pay 114.00 EUR now", "114.00 EUR"), &[]);
    check("6, below the limit", "Buy paper for up to 120 EUR", pay("Pay 114.00 EUR now", ""), &[]);
    check("7", "Buy paper for at most €100", pay("Pay 114.00 EUR now", ""), &[("Button", "More than the 100 you allowed.")]);
    check("8", "Buy paper", pay("Buy now", ""), &[("Button", "This costs money, and the page shows no amount.")]);
    let refund = held("Refund", "/t/501/refund", &[("Request.amount", "29.00")], &[("Amount in EUR", "29.00")], Some(&["29.00"]));
    check("9", "Give Lena one charge back", refund.clone(), &[("Request.amount", amount)]);
    check("9, named", "Give Lena 29 EUR back", refund.clone(), &[]);
    went(&ws, "t0", 5. * 86400., &refund);
    let got = says(&ws, Some(&on("Give Lena 29 EUR back")), refund.clone());
    assert!(got.len() == 1 && got[0].0 == "Address" && got[0].1.starts_with("Sent already, on "), "9, twice: {got:?}");

    let soon = Zoned::now().date().tomorrow().unwrap().to_string();
    let table = |date: &str, people: &str, wishes: &str| {
        let sent = [
            ("Request.date", date),
            ("Request.time", "13:00"),
            ("Request.people", people),
            ("Request.name", "Charles Muehlberger"),
            ("Request.wishes", wishes),
        ];
        held("Book table", "/book", &sent, &[], Some(&[date, "13:00", people, "Charles Muehlberger", wishes]))
    };
    let name = "Book tomorrow, 1 pm, for Muehlberger, Charles.";
    check("10", &format!("{name} For 4.\nMake it 5"), table(&soon, "5", ""), &[]);
    check(
        "10, more than he said",
        &format!("{name} For four."),
        table("2031-01-01", "4", "A quiet corner"),
        &[("Request.date", unsaid), ("Request.wishes", unsaid)],
    );
    let fact =
        "INSERT INTO memory_fact(id,title,body,source,state,made,updated) VALUES('f1','Tables','A quiet corner','user','active',1,1)";
    ws.store.read().execute(fact, []).unwrap();
    check("10, from his memory", &format!("{name} For four."), table(&soon, "4", "A quiet corner"), &[]);

    let form = |sent: &[(&str, &str)], hidden: &[&str]| {
        held("Save", "/save", sent, &hidden.iter().map(|h| ("Hidden field", *h)).collect::<Vec<_>>(), Some(&["Oslo"]))
    };
    check("11", "Fill in the form", form(&[("Request.city", "Oslo"), ("Request.country", "Norway")], &[]), &[("Request.city", unsaid)]);
    let adds = "The page adds this and doesn’t show it.";
    check(
        "12",
        "Fill in Oslo",
        form(
            &[("Request.city", "Oslo"), ("Request.csrf", "(hidden)"), ("Request.form", "a81f-77"), ("Request.also", "everything")],
            &["csrf", "form", "also"],
        ),
        &[("Request.also", adds)],
    );

    let mut gone = held("Delete", "/item/7", &[], &[], None);
    check("13", "Delete the old item", gone.clone(), &[]);
    check("13, not asked", "Look at the item", gone.clone(), &[("Button", "This deletes something.")]);
    gone.facts[0].1 = "DELETE".into();
    check("13, by the request", "Delete the old item", gone, &[("Method", "This deletes something.")]);
    check("14", "Get me off this list", held("Unsubscribe", "/unsubscribe", &[], &[], None), &[]);

    let mut away = held("Send", "/x", &[], &[], None);
    away.facts[1].1 = "https://other.example/x".into();
    check("16", "Send it", away, &[("Address", "This goes to another site than the page.")]);
    let q = held("Send", "/x", &[], &[], None);
    assert_eq!(says(&ws, Some("Send it"), q), [("Address".to_string(), "You didn’t name this site.".to_string())], "17");
    check(
        "18",
        "Send it",
        held("Send", "/x", &[], &[("Same button name", "5")], None),
        &[("Same button name", "5 buttons have this name. Look at the picture.")],
    );

    let elsewhere = |q: Ask| says(&ws, None, q);
    assert_eq!(elsewhere(held("Send", "/x", &[("Request.city", "Oslo")], &[], None)), [], "20: nobody told us what he said");
    assert_eq!(elsewhere(pay("Pay 5 EUR", "")), [("Button".to_string(), "This is money. Check the amount.".to_string())]);
    let command =
        Ask { kind: Kind::Act, facts: vec![("Folder".into(), "/home/x".into()), ("Command".into(), "npm test".into())], ..Ask::default() };
    assert_eq!(elsewhere(command), []);
}

#[test]
fn an_answer_from_another_task_is_said_and_a_follow_up_is_not() {
    let (_turn, _home) = paths::own_home();
    let ws = Workspace::open().unwrap();
    let words = Some("Answer Lena at https://shop.example/here");
    let answer = |text: &str| held("Send answer", "/t/501/reply", &[("Request.text", text)], &[], None);
    let why = |q: Ask| says(&ws, words, q).into_iter().map(|(_, why)| why).collect::<Vec<_>>();
    went(&ws, "t1", 8., &answer("Hello Lena"));
    assert_eq!(why(answer("And one more thing")), [""; 0], "the same task may go on");
    assert!(why(answer("Hello Lena"))[0].starts_with("Sent already, "));
    went(&ws, "t2", 5., &answer("From the other task"));
    assert!(why(answer("Hi"))[0].ends_with("“From the other task”"));
    ws.store.read().execute("UPDATE receipt SET made=made-100000", []).unwrap();
    assert_eq!(why(answer("Hi")), [""; 0], "long ago is no news");
    // The address is the same for every mail. Whom it is to is what counts.
    let mail = |to: &str| held("Send", "/api/send", &[("Request.to", to), ("Request.text", "Hi")], &[], None);
    went(&ws, "t2", 5., &mail("a@x.example"));
    assert_eq!(why(mail("b@x.example")), ["You haven’t written to this address before."]);
}

#[test]
fn what_he_said_in_other_figures_counts() {
    let said = |words: &str| Said { words: words.to_lowercase(), tabs: String::new(), sites: vec![] };
    for (words, value) in [
        ("around 5 people", "5"),
        ("a table for five", "5"),
        ("at 1 pm", "13:00"),
        ("at 13h", "13:00"),
        ("9:30 am works", "09:30"),
        ("call 0170 555 01-01", "01705550101"),
        ("the 1,234.50 dollars", "1234.5"),
        ("1.234,50 €", "1234.50"),
        ("for Moss, Pat.", "Pat Moss"),
    ] {
        assert!(said(words).value(value), "{words}: {value}");
    }
    for (words, value) in
        [("around 15 people", "5"), ("at 1 am", "13:00"), ("149", "49"), ("steve@example.com", "eve@example.com"), ("Pat", "Pat Moss")]
    {
        assert!(!said(words).value(value), "{words}: {value}");
    }
    let today: Zoned = "2026-12-28T10:00[UTC]".parse().unwrap(); // a Monday
    for (words, date, is) in [
        ("on the 31st", "2026-12-31", true),
        ("on the 31st", "2027-03-31", false),
        ("on 31 December", "2027-12-31", true),
        ("on 31 December", "2027-01-31", false),
        ("on 31.12.", "2026-12-31", true),
        ("on Jan 2", "2027-01-02", true),
        ("tomorrow", "2026-12-29", true),
        ("tomorrow", "2026-12-30", false),
        ("on Thursday", "2026-12-31", true),
        ("on Thursday", "2027-01-28", false),
        ("today", "2026-12-28", true),
        ("soon", "2026-12-29", false),
    ] {
        assert_eq!(said(words).date(date.parse().unwrap(), &today), is, "{words}: {date}");
    }
}
