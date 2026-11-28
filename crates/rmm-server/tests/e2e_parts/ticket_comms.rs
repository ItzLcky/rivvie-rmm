// Included by e2e.rs (`include!`): conversation and email (docs/design/ticketing-revamp.md, T1).
// Works on its own board ("Comms") and contacts, and puts back the templates, options, blocked
// senders and signature it changes, so later sections see the defaults.

/// The decoded HTML part of a raw message from the SMTP sink.
fn mail_html(raw: &str) -> String {
    let m = mail_parser::MessageParser::default().parse(raw.as_bytes()).expect("a MIME message");
    m.body_html(0).map(|t| t.into_owned()).unwrap_or_default()
}

/// Markdown replies sent as HTML mail with inline images, CC and blind copies to resources,
/// signatures, editable templates (preview, test send, escaping, reset), status notifications
/// (and no double mail when a reply moves the status), @mentions, editing your own note,
/// pinning, mail to a vendor and their internal answer, inbound HTML-only mail with an inline
/// image, signature trimming, blocked senders and the triage actions.
async fn ticket_comms(url: &str, admin: &Api, db: &sqlx::PgPool, a_id: &str) {
    let http = reqwest::Client::new();
    let (smtp_port, mail) = smtp_sink().await;
    admin
        .call(
            reqwest::Method::PUT,
            "/settings/smtp",
            Some(json!({ "host": "127.0.0.1", "port": smtp_port, "security": "none", "from": "Help Desk <help@msp.example>" })),
        )
        .await;
    let count = |pred: &dyn Fn(&[String], &str) -> bool| mail.lock().unwrap().iter().filter(|(to, d)| pred(to, d)).count();

    // --- a board of our own; its resolved status mails the contact (the seed) ---------------------------
    let board = admin
        .post(
            "/boards",
            json!({ "name": "Comms", "statuses": [
                { "name": "New", "category": "new", "is_default": true }, { "name": "Working", "category": "open" },
                { "name": "Waiting", "category": "waiting_client" }, { "name": "Fixed", "category": "resolved" }, { "name": "Done", "category": "closed" }
            ] }),
        )
        .await;
    let comms = board["id"].as_str().unwrap().to_string();
    let notes = admin.get("/settings/email/status-notifications").await;
    let ours = notes.as_array().unwrap().iter().find(|b| b["board_id"] == comms.as_str()).expect("our board");
    let st = |name: &str| ours["statuses"].as_array().unwrap().iter().find(|s| s["name"] == name).unwrap()["id"].as_str().unwrap().to_string();
    let fixed = ours["statuses"].as_array().unwrap().iter().find(|s| s["name"] == "Fixed").unwrap();
    assert_eq!(fixed["rules"], json!([{ "audience": "contact", "template_event": "resolved" }]), "a new resolved status tells the contact: {fixed}");

    let contact = admin.post("/contacts", json!({ "client_id": a_id, "name": "Comms Contact", "email": "comms-contact@client-a.example" })).await;
    let contact_id = contact["id"].as_str().unwrap().to_string();
    admin
        .post("/users", json!({ "email": "comms-tech@e2e.test", "name": "Comms Tech", "password": "comms-tech-password", "role": "technician", "all_clients": true }))
        .await;
    let users = admin.get("/users").await;
    let tech_id = users.as_array().unwrap().iter().find(|u| u["email"] == "comms-tech@e2e.test").unwrap()["id"].as_str().unwrap().to_string();
    let tech = Api::new(url);
    tech.post("/auth/login", json!({ "email": "comms-tech@e2e.test", "password": "comms-tech-password" })).await;

    let t = admin.post("/tickets", json!({ "subject": "Scanner jammed", "client_id": a_id, "board_id": comms, "contact_id": contact_id })).await;
    let (tid, number) = (t["id"].as_str().unwrap().to_string(), t["number"].as_i64().unwrap());
    admin.put(&format!("/tickets/{tid}/assignees"), json!({ "user_ids": [tech_id] })).await;

    // --- a Markdown reply: HTML mail with the image inline, the CC remembered, resources blind-copied -----
    let form = reqwest::multipart::Form::new().part("file", reqwest::multipart::Part::bytes(b"\x89PNG inline".to_vec()).file_name("jam.png").mime_str("image/png").unwrap());
    let up: Value = admin.http.post(format!("{}/tickets/{tid}/attachments", admin.base)).multipart(form).send().await.unwrap().json().await.unwrap();
    let img = up[0]["id"].as_str().unwrap().to_string();
    let body = format!(
        "Please **restart** it and send [the log](https://kb.example/log).\n\n<script>alert(1)</script> [bad](javascript:alert(1))\n\n![jam](/api/tickets/{tid}/attachments/{img}?inline=1)"
    );
    let (s, v) = admin
        .call(
            reqwest::Method::POST,
            &format!("/tickets/{tid}/events"),
            Some(json!({ "kind": "reply", "format": "md", "body": body, "attachment_ids": [img], "cc": ["Carol@Client-A.example"], "to_resources": true })),
        )
        .await;
    assert!(s.is_success() && v["emailed"] == true, "{v}");
    assert_eq!(v["cc"], json!(["carol@client-a.example"]), "{v}");
    let sent = wait_mail(&mail, "the HTML reply", |to, d| to.iter().any(|t| t == "comms-contact@client-a.example") && d.contains("Scanner jammed")).await;
    let rcpt = mail.lock().unwrap().iter().find(|(_, d)| *d == sent).unwrap().0.clone();
    assert!(rcpt.contains(&"carol@client-a.example".to_string()) && rcpt.contains(&"comms-tech@e2e.test".to_string()), "CC and the resource: {rcpt:?}");
    assert!(header(&sent, "Cc").unwrap().contains("carol@client-a.example"), "{sent}");
    assert!(header(&sent, "Bcc").is_none(), "blind copies stay blind");
    assert!(header(&sent, "Subject").unwrap().contains(&format!("[T-{number}]")));
    assert!(header(&sent, "Content-Type").unwrap().starts_with("multipart/"), "{sent}");
    let html = mail_html(&sent);
    assert!(html.contains("<strong>restart</strong>") && html.contains("href=\"https://kb.example/log\""), "{html}");
    assert!(html.contains("&lt;script&gt;") && !html.contains("<script") && !html.to_ascii_lowercase().contains("href=\"javascript"), "{html}");
    assert!(html.contains(&format!("src=\"cid:att-{img}\"")), "{html}");
    assert!(sent.contains(&format!("<att-{img}>")), "the image is a related part");
    let text = mail_text(&sent);
    assert!(text.contains("Please restart it and send the log (https://kb.example/log)") && text.contains("Reply above this line"), "{text}");
    let d = admin.get(&format!("/tickets/{tid}")).await;
    assert_eq!(d["cc"], json!(["carol@client-a.example"]), "remembered on the ticket");
    let reply = events_of(&d, "reply").pop().unwrap();
    assert_eq!((reply["data"]["format"].as_str(), reply["data"]["cc"].clone()), (Some("md"), json!(["carol@client-a.example"])), "{reply}");
    let (s, _) = admin.call(reqwest::Method::POST, &format!("/tickets/{tid}/events"), Some(json!({ "kind": "reply", "body": "x", "format": "html" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "only Markdown or text");
    let (s, _) = admin.call(reqwest::Method::POST, &format!("/tickets/{tid}/events"), Some(json!({ "kind": "note", "body": "x", "cc": [] }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "a note has no CC");

    // --- signatures: yours, else the company's -------------------------------------------------------------
    assert_eq!(admin.get("/account/signature").await["signature"], "");
    admin.put("/account/signature", json!({ "signature": "{{technician.first_name}} from **Comms**" })).await;
    admin.post(&format!("/tickets/{tid}/events"), json!({ "kind": "reply", "format": "md", "body": "Signed reply." })).await;
    let sent = wait_mail(&mail, "the signed reply", |_, d| d.contains("Signed reply")).await;
    assert!(mail_html(&sent).contains("<strong>Comms</strong>"), "{}", mail_html(&sent));
    assert!(mail_text(&sent).contains("Signed reply.") && mail_text(&sent).contains("> Please restart it"), "the conversation so far is quoted: {}", mail_text(&sent));

    // --- templates: edit, preview against a ticket, escaping, test send, reset ------------------------------------
    let settings = admin.get("/settings/email").await;
    let reply_tpl = settings["templates"].as_array().unwrap().iter().find(|t| t["event"] == "reply").unwrap().clone();
    assert_eq!((reply_tpl["customized"].as_bool(), reply_tpl["reader"].as_str()), (Some(false), Some("client")), "{reply_tpl}");
    assert!(settings["templates"].as_array().unwrap().iter().any(|t| t["event"] == "approval_request"), "the approval templates exist for the rules");
    admin.put("/settings/email/templates/reply", json!({ "subject": "Update on {{ticket.subject}}", "body_md": "Hello {{contact.first_name}},\n\n{{message}}\n\n{{signature}}" })).await;
    admin.post(&format!("/tickets/{tid}/events"), json!({ "kind": "reply", "body": "Templated reply." })).await;
    let sent = wait_mail(&mail, "the templated reply", |_, d| d.contains("Templated reply")).await;
    let subject = header(&sent, "Subject").unwrap();
    assert!(subject.contains("Update on Scanner jammed") && subject.contains(&format!("[T-{number}]")), "the tag is kept: {subject}");
    let text = mail_text(&sent);
    assert!(text.contains("Reply above this line") && text.contains("Hello Comms,"), "{text}");
    let evil = admin.post("/tickets", json!({ "subject": "Printer [x](javascript:alert(1)) ![i](https://evil.example/i.png)", "client_id": a_id, "board_id": comms })).await;
    let pv = admin
        .post("/settings/email/preview", json!({ "event": "reply", "subject": "{{ticket.subject}}", "body_md": "**{{ticket.subject}}**", "ticket": format!("T-{}", evil["number"]) }))
        .await;
    let ph = pv["html"].as_str().unwrap();
    assert!(ph.contains("<strong>Printer [x](javascript:alert(1))") && !ph.contains("<a ") && !ph.contains("evil.example/i.png\""), "variables are escaped: {ph}");
    let (s, _) = admin.call(reqwest::Method::POST, "/settings/email/preview", Some(json!({ "event": "nope", "subject": "x", "body_md": "x" }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    admin.post("/settings/email/test", json!({ "event": "resolved", "subject": "Done: {{ticket.subject}}", "body_md": "All good." })).await;
    wait_mail(&mail, "the test email", |to, d| to.iter().any(|t| t == ADMIN_EMAIL) && d.contains("[Test] Done: Printer on floor 2")).await;
    let (s, _) = tech.call(reqwest::Method::PUT, "/settings/email/templates/reply", Some(json!({ "subject": "x", "body_md": "y" }))).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "desk.manage only");
    admin.call(reqwest::Method::DELETE, "/settings/email/templates/reply", None).await;
    assert_eq!(admin.get("/settings/email").await["templates"].as_array().unwrap().iter().find(|t| t["event"] == "reply").unwrap()["customized"], false);

    // --- status notifications: on entering a status; a reply that moves it doesn't mail twice ----------------
    let resolved_mails = || count(&|to, d| to.iter().any(|t| t == "comms-contact@client-a.example") && d.contains("Resolved: Scanner jammed"));
    let (s, v) = admin.call(reqwest::Method::PATCH, &format!("/tickets/{tid}"), Some(json!({ "status_id": st("Fixed") }))).await;
    assert!(s.is_success(), "{v}");
    wait_mail(&mail, "the resolved notification", |to, d| to.iter().any(|t| t == "comms-contact@client-a.example") && d.contains("Resolved: Scanner jammed")).await;
    admin.call(reqwest::Method::PATCH, &format!("/tickets/{tid}"), Some(json!({ "status_id": st("Working") }))).await;
    admin.post(&format!("/tickets/{tid}/events"), json!({ "kind": "reply", "body": "Fixed it for you.", "status_id": st("Fixed") })).await;
    wait_mail(&mail, "the resolving reply", |_, d| d.contains("Fixed it for you")).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(resolved_mails(), 1, "the reply reached the contact; no second resolved mail");
    admin.put(&format!("/settings/email/status-notifications/{}", st("Waiting")), json!({ "rules": [
        { "audience": "contact", "template_event": "waiting_reminder" }, { "audience": "resources", "template_event": "waiting_reminder" }] })).await;
    let (s, _) = admin
        .call(reqwest::Method::PUT, &format!("/settings/email/status-notifications/{}", st("Waiting")), Some(json!({ "rules": [{ "audience": "contact", "template_event": "client_message" }] })))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "not a status template");
    admin.call(reqwest::Method::PATCH, &format!("/tickets/{tid}"), Some(json!({ "status_id": st("Waiting") }))).await;
    wait_mail(&mail, "the waiting mail to the contact", |to, d| to.iter().any(|t| t == "comms-contact@client-a.example") && d.contains("Waiting for your reply")).await;
    wait_mail(&mail, "the waiting mail to the resource", |to, d| to == ["comms-tech@e2e.test"] && d.contains("Waiting for your reply")).await;
    admin.put(&format!("/settings/email/status-notifications/{}", st("Waiting")), json!({ "rules": [] })).await;

    // --- @mentions -----------------------------------------------------------------------------------------
    let (s, _) = admin
        .call(reqwest::Method::POST, &format!("/tickets/{tid}/events"), Some(json!({ "kind": "note", "body": "@Nobody", "mentions": [uuid::Uuid::new_v4()] })))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "an unknown technician");
    let note = admin.post(&format!("/tickets/{tid}/events"), json!({ "kind": "note", "format": "md", "body": "@Comms Tech can you check the **feeder**?", "mentions": [tech_id] })).await;
    let note_id = note["id"].as_i64().unwrap();
    wait_mail(&mail, "the mention", |to, d| to == ["comms-tech@e2e.test"] && d.contains("you were mentioned")).await;
    let d = admin.get(&format!("/tickets/{tid}")).await;
    assert!(d["followers"].as_array().unwrap().iter().any(|f| f["id"] == tech_id.as_str()), "mentioned: following: {}", d["followers"]);
    assert_eq!(events_of(&d, "note").pop().unwrap()["data"]["mentions"], json!([tech_id]));

    // --- editing your own note, for 15 minutes; pinning ------------------------------------------------------
    admin.call(reqwest::Method::PATCH, &format!("/tickets/{tid}/events/{note_id}"), Some(json!({ "body": "@Comms Tech can you check the **rollers**?" }))).await;
    let d = admin.get(&format!("/tickets/{tid}")).await;
    let n = events_of(&d, "note").into_iter().find(|e| e["id"] == note_id).unwrap();
    assert!(n["body"].as_str().unwrap().contains("rollers") && n["data"]["edited_at"].is_string(), "{n}");
    assert!(n["data"]["history"][0]["body"].as_str().unwrap().contains("feeder"), "the original is kept: {n}");
    let (s, _) = tech.call(reqwest::Method::PATCH, &format!("/tickets/{tid}/events/{note_id}"), Some(json!({ "body": "mine now" }))).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "someone else's note");
    sqlx::query("UPDATE ticket_events SET created_at = now() - interval '20 minutes' WHERE id = $1").bind(note_id).execute(db).await.unwrap();
    let (s, _) = admin.call(reqwest::Method::PATCH, &format!("/tickets/{tid}/events/{note_id}"), Some(json!({ "body": "too late" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "after 15 minutes");
    tech.put(&format!("/tickets/{tid}/events/{note_id}/pin"), json!({ "pinned": true })).await;
    let d = admin.get(&format!("/tickets/{tid}")).await;
    assert_eq!(events_of(&d, "note").into_iter().find(|e| e["id"] == note_id).unwrap()["data"]["pinned"], true);
    tech.put(&format!("/tickets/{tid}/events/{note_id}/pin"), json!({ "pinned": false })).await;
    let d = admin.get(&format!("/tickets/{tid}")).await;
    assert!(events_of(&d, "note").into_iter().find(|e| e["id"] == note_id).unwrap()["data"]["pinned"].is_null());

    // --- email a vendor; their answer is internal, the contact's stays public ------------------------------------
    let (s, _) = admin.call(reqwest::Method::POST, &format!("/tickets/{tid}/forward"), Some(json!({ "to": [], "body": "x" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let fw = admin
        .post(&format!("/tickets/{tid}/forward"), json!({ "to": ["vendor@parts.example"], "body": "Can you ship a pickup roller?", "event_ids": [reply["id"]], "format": "md" }))
        .await;
    assert_eq!(fw["emailed"], true, "{fw}");
    let sent = wait_mail(&mail, "the vendor mail", |to, _| to == ["vendor@parts.example"]).await;
    let subject = header(&sent, "Subject").unwrap().to_string();
    assert!(subject.starts_with("Fwd: Scanner jammed") && subject.contains(&format!("[T-{number}]")), "{subject}");
    assert!(mail_text(&sent).contains("pickup roller") && mail_text(&sent).contains("> Please restart it"), "the quoted entry: {}", mail_text(&sent));
    let d = admin.get(&format!("/tickets/{tid}")).await;
    let f = events_of(&d, "forward").pop().unwrap();
    assert_eq!((f["public"].as_bool(), f["data"]["to"].clone()), (Some(false), json!(["vendor@parts.example"])), "{f}");
    let mb = admin.post("/mailboxes", json!({ "name": "Comms", "address": "comms@msp.example", "kind": "webhook", "board_id": comms })).await;
    let hook = mb["webhook_url"].as_str().unwrap().to_string();
    let our_id = header(&sent, "Message-ID").unwrap().trim_matches(['<', '>']).to_string();
    let raw = format!(
        "From: Parts <vendor@parts.example>\r\nTo: comms@msp.example\r\nSubject: Re: {subject}\r\nMessage-ID: <vendor-1@parts.example>\r\nIn-Reply-To: <{our_id}>\r\n\r\nShipping tomorrow.\r\n"
    );
    assert_eq!(inbound(&http, &hook, raw).await["result"], "threaded");
    let d = admin.get(&format!("/tickets/{tid}")).await;
    let m = events_of(&d, "message").pop().unwrap();
    assert_eq!((m["public"].as_bool(), m["data"]["via"].as_str(), m["body"].as_str()), (Some(false), Some("forward"), Some("Shipping tomorrow.")), "{m}");

    // --- inbound HTML-only mail with an inline image; signatures trimmed when asked ----------------------------
    let opts = admin.get("/settings/email").await["options"].clone();
    admin.put("/settings/email/options", json!({ "email_signature": "", "email_trim_signatures": true, "email_history": true })).await;
    let raw = format!(
        "From: Comms Contact <comms-contact@client-a.example>\r\nTo: comms@msp.example\r\nSubject: Re: Scanner jammed [T-{number}]\r\nMessage-ID: <comms-html-1@client-a.example>\r\n\
         MIME-Version: 1.0\r\nContent-Type: multipart/related; boundary=\"rel\"\r\n\r\n--rel\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
         <html><body><p>It shows <b>E-14</b> now:</p><ul><li>tray 1</li><li>tray 2</li></ul><p><img src=\"cid:shot1@client\" alt=\"display\"></p>\
         <p>-- <br>Comms Contact<br>Client A</p></body></html>\r\n--rel\r\nContent-Type: image/png\r\nContent-ID: <shot1@client>\r\nContent-Transfer-Encoding: base64\r\n\r\n\
         iVBORw0KGgo=\r\n--rel--\r\n"
    );
    assert_eq!(inbound(&http, &hook, raw).await["result"], "threaded");
    let d = admin.get(&format!("/tickets/{tid}")).await;
    let m = events_of(&d, "message").pop().unwrap();
    let body = m["body"].as_str().unwrap();
    assert_eq!(m["data"]["format"], "md", "{m}");
    assert!(body.contains("It shows **E\\-14** now") || body.contains("It shows **E-14** now"), "{body}");
    assert!(body.contains("- tray 1\n- tray 2"), "{body}");
    let shot = d["attachments"].as_array().unwrap().iter().find(|a| a["event_id"] == m["id"]).expect("the inline image is kept").clone();
    assert!(body.contains(&format!("](/api/tickets/{tid}/attachments/{}?inline=1)", shot["id"].as_str().unwrap())), "{body}");
    assert!(!body.contains("Client A"), "the signature was trimmed: {body}");
    admin.put("/settings/email/options", opts).await;

    // --- blocked senders, and the triage actions -------------------------------------------------------------------
    admin.post("/settings/email/blocked-senders", json!({ "pattern": "*@spam.example", "reason": "e2e" })).await;
    let (s, _) = admin.call(reqwest::Method::POST, "/settings/email/blocked-senders", Some(json!({ "pattern": "*@spam.example" }))).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _) = admin.call(reqwest::Method::POST, "/settings/email/blocked-senders", Some(json!({ "pattern": "spam.example" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let raw = "From: x@spam.example\r\nTo: comms@msp.example\r\nSubject: Cheap toner\r\nMessage-ID: <spam-1@spam.example>\r\n\r\nBuy now.\r\n".to_string();
    let v = inbound(&http, &hook, raw).await;
    assert_eq!((v["result"].as_str(), v["reason"].as_str()), (Some("ignored"), Some("blocked sender")), "{v}");
    let triage = |n: u32, from: &'static str| {
        let (http, hook) = (http.clone(), hook.clone());
        async move {
            let raw = format!("From: Someone <{from}>\r\nTo: comms@msp.example\r\nSubject: Question {n}\r\nMessage-ID: <triage-{n}@{from}>\r\n\r\nHello.\r\n");
            inbound(&http, &hook, raw).await["ticket_id"].as_str().unwrap().to_string()
        }
    };
    let pest = triage(1, "pest@unknown-e2e.example").await;
    let blocked = admin.post(&format!("/tickets/{pest}/block-sender"), json!({ "reason": "pest" })).await;
    assert_eq!(blocked["pattern"], "pest@unknown-e2e.example");
    let raw = "From: pest@unknown-e2e.example\r\nTo: comms@msp.example\r\nSubject: Again\r\nMessage-ID: <pest-2@unknown-e2e.example>\r\n\r\nHi.\r\n".to_string();
    assert_eq!(inbound(&http, &hook, raw).await["reason"], "blocked sender");
    let n1 = triage(2, "newbie@nowhere-e2e.example").await;
    let n2 = triage(3, "newbie@nowhere-e2e.example").await;
    assert!(admin.get(&format!("/tickets/{n1}")).await["client_id"].is_null(), "triage");
    let filed = admin.post(&format!("/tickets/{n1}/file-sender"), json!({ "client_id": a_id, "name": "New Person" })).await;
    assert_eq!(filed["tickets"], 2, "{filed}");
    let d = admin.get(&format!("/tickets/{n2}")).await;
    assert_eq!((d["client_id"].as_str(), d["contact_name"].as_str()), (Some(a_id), Some("New Person")), "the sender's other triage ticket too: {d}");
    let (s, _) = admin.call(reqwest::Method::POST, &format!("/tickets/{n1}/file-sender"), Some(json!({ "client_id": a_id }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "already filed");

    // --- the preferences list the new events ---------------------------------------------------------------------
    let prefs = tech.get("/account/notification-prefs").await;
    assert!(prefs.to_string().contains("ticket_mention") && prefs.to_string().contains("ticket_follow"), "{prefs}");

    // --- put back what later sections share -----------------------------------------------------------------------
    for b in admin.get("/settings/email/blocked-senders").await.as_array().unwrap() {
        admin.call(reqwest::Method::DELETE, &format!("/settings/email/blocked-senders/{}", b["id"].as_str().unwrap()), None).await;
    }
    admin.put("/account/signature", json!({ "signature": "" })).await;
    admin.call(reqwest::Method::DELETE, &format!("/mailboxes/{}", mb["id"].as_str().unwrap()), None).await;
    for c in [contact_id.clone(), d["contact_id"].as_str().unwrap().to_string()] {
        admin.call(reqwest::Method::DELETE, &format!("/contacts/{c}"), None).await;
    }
    admin.call(reqwest::Method::DELETE, &format!("/users/{tech_id}"), None).await;
    assert!(admin.get("/settings/email").await["templates"].as_array().unwrap().iter().all(|t| t["customized"] == false));
    println!("ticket comms: ok");
}
