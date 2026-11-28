// Included by e2e.rs (`include!`): workflow and automation (docs/design/ticketing-revamp.md, T3).
// Works on its own board ("Rules") and leaves no rule, pool, transition or schedule behind, so the
// later sections see today's behaviour. The sweeper runs every 2 s here (RMM_RULES_SWEEP_SECS);
// time is moved by backdating rows.

/// The rule's id, after creating it.
async fn rule(api: &Api, body: Value) -> String {
    api.post("/ticket-rules", body).await["id"].as_str().unwrap().to_string()
}

/// Rules, assignment pools and away, transitions and approval holds, approvals by a colleague
/// and by a contact's one-click link, recurring tickets, waiting-on-client reminders and closing,
/// resolved → closed per board, and the rule triggers: created, updated, staff and client
/// replies, incoming mail (drop and triage), time, approval decided.
async fn ticket_rules(url: &str, admin: &Api, db: &sqlx::PgPool, a_id: &str) {
    let http = reqwest::Client::new();
    let (smtp_port, mail) = smtp_sink().await;
    admin
        .call(
            reqwest::Method::PUT,
            "/settings/smtp",
            Some(json!({ "host": "127.0.0.1", "port": smtp_port, "security": "none", "from": "Help Desk <help@msp.example>" })),
        )
        .await;

    // --- the seeds are there and off ------------------------------------------------------------------
    let seeded = admin.get("/ticket-rules").await;
    let seeds: Vec<&Value> = seeded.as_array().unwrap().iter().filter(|r| r["created_by_name"].is_null()).collect();
    assert_eq!(seeds.len(), 3, "three seeded rules: {seeded}");
    assert!(seeds.iter().all(|r| r["enabled"] == false), "seeds start off");
    assert!(seeds.iter().any(|r| r["trigger"] == "time" && r["trigger_config"]["kind"] == "unassigned"));

    // --- a board, two technicians in a team ---------------------------------------------------------------
    let board = admin
        .post(
            "/boards",
            json!({ "name": "Rules", "statuses": [
                { "name": "New", "category": "new", "is_default": true },
                { "name": "Working", "category": "open" },
                { "name": "Waiting", "category": "waiting_client" },
                { "name": "Fixed", "category": "resolved" },
                { "name": "Closed", "category": "closed" }
            ], "waiting_remind_days": 1, "waiting_reminders": 1, "waiting_close": true, "auto_close_days": 1 }),
        )
        .await;
    let rb = board["id"].as_str().unwrap().to_string();
    let boards = admin.get("/boards").await;
    let rboard = boards.as_array().unwrap().iter().find(|b| b["id"] == rb.as_str()).unwrap().clone();
    let st = |name: &str| rboard["statuses"].as_array().unwrap().iter().find(|s| s["name"] == name).unwrap()["id"].as_str().unwrap().to_string();
    for (email, name) in [("rules-ann@e2e.test", "Rules Ann"), ("rules-bob@e2e.test", "Rules Bob")] {
        admin.post("/users", json!({ "email": email, "name": name, "password": "rules-tech-password", "role": "technician", "all_clients": true })).await;
    }
    let users = admin.get("/users").await;
    let uid = |email: &str| users.as_array().unwrap().iter().find(|u| u["email"] == email).unwrap()["id"].as_str().unwrap().to_string();
    let (ann, bob) = (uid("rules-ann@e2e.test"), uid("rules-bob@e2e.test"));
    let ann_api = Api::new(url);
    ann_api.post("/auth/login", json!({ "email": "rules-ann@e2e.test", "password": "rules-tech-password" })).await;
    let team = admin.post("/teams", json!({ "name": "Rules team", "member_ids": [ann, bob] })).await["id"].as_str().unwrap().to_string();
    let new_ticket = |subject: &'static str, extra: Value| {
        let (api, rb, a_id) = (admin, rb.clone(), a_id.to_string());
        async move {
            let mut body = json!({ "subject": subject, "client_id": a_id, "board_id": rb });
            for (k, v) in extra.as_object().unwrap() {
                body[k] = v.clone();
            }
            api.post("/tickets", body).await
        }
    };

    // --- settings are for desk.manage -----------------------------------------------------------------------
    let (s, _) = ann_api.call(reqwest::Method::GET, "/ticket-rules", None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = ann_api.call(reqwest::Method::POST, "/assignment-pools", Some(json!({ "name": "x", "team_id": team }))).await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    // --- assignment pools and away ----------------------------------------------------------------------
    let (s, v) = admin.call(reqwest::Method::POST, "/assignment-pools", Some(json!({ "name": "Night", "team_id": team, "method": "on_call" }))).await;
    assert_eq!((s, v["field"].as_str()), (StatusCode::BAD_REQUEST, Some("schedule_id")), "{v}");
    let pool = admin.post("/assignment-pools", json!({ "name": "Rules pool", "team_id": team, "method": "round_robin", "board_ids": [rb] })).await;
    let pool_id = pool["id"].as_str().unwrap().to_string();
    assert_eq!(pool["board_ids"], json!([rb]), "{pool}");
    assert_eq!(pool["members"].as_array().unwrap().len(), 2);
    let mut owners = vec![];
    for _ in 0..3 {
        let t = new_ticket("Round robin", json!({})).await;
        owners.push(t["assignee_id"].as_str().unwrap_or_default().to_string());
    }
    assert_eq!(owners, [ann.clone(), bob.clone(), ann.clone()], "turns, by name");
    let t = admin.get(&format!("/tickets/{}", new_ticket("Pool event", json!({})).await["id"].as_str().unwrap())).await;
    assert!(events_of(&t, "change").iter().any(|e| e["data"]["field"] == "assignee" && e["author_name"] == "Pool: Rules pool"), "{t}");
    assert_eq!(t["assignee_id"], bob.as_str());
    // Ann is away: Bob gets everything until she's back.
    let (s, v) = ann_api.call(reqwest::Method::PUT, "/account/away", Some(json!({ "away_until": "2000-01-01T00:00:00Z" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "a past time: {v}");
    ann_api.put("/account/away", json!({ "away_until": (chrono::Utc::now() + chrono::Duration::hours(4)).to_rfc3339() })).await;
    assert!(ann_api.get("/account/away").await["away_until"].is_string());
    for _ in 0..2 {
        assert_eq!(new_ticket("While Ann is away", json!({})).await["assignee_id"], bob.as_str());
    }
    ann_api.put("/account/away", json!({ "away_until": null })).await;
    assert_eq!(new_ticket("Ann is back", json!({})).await["assignee_id"], ann.as_str());
    // An owner given by hand is kept.
    assert_eq!(new_ticket("Mine", json!({ "assignee_id": bob })).await["assignee_id"], bob.as_str());
    // A cap of one open ticket each: nobody can take another.
    admin.put(&format!("/assignment-pools/{pool_id}"), json!({ "name": "Rules pool", "team_id": team, "method": "least_open", "max_open": 1, "board_ids": [rb] })).await;
    assert!(new_ticket("Over the cap", json!({})).await["assignee_id"].is_null(), "everyone is at the cap");
    admin.put(&format!("/assignment-pools/{pool_id}"), json!({ "name": "Rules pool", "team_id": team, "method": "least_open", "board_ids": [] })).await;
    assert!(new_ticket("No default pool", json!({})).await["assignee_id"].is_null(), "the board no longer has a default pool");

    // --- rules: validation ----------------------------------------------------------------------------------
    for (body, why) in [
        (json!({ "name": "x", "trigger": "created", "actions": [] }), "no actions"),
        (json!({ "name": "x", "trigger": "created", "actions": [{ "type": "drop" }] }), "drop outside mail"),
        (json!({ "name": "x", "trigger": "created", "conditions": { "match": "all", "items": [{ "field": "subject", "op": "regex", "value": "(" }] },
                "actions": [{ "type": "add_note", "body": "x" }] }), "a bad pattern"),
        (json!({ "name": "x", "trigger": "time", "trigger_config": { "kind": "in_status", "minutes": 0 }, "actions": [{ "type": "add_note", "body": "x" }] }), "no time"),
        (json!({ "name": "x", "trigger": "created", "actions": [{ "type": "explode" }] }), "unknown action"),
        (json!({ "name": "x", "trigger": "created", "actions": [{ "type": "send_mail", "to": "contact", "template": "nope" }] }), "no such email template"),
    ] {
        let (s, v) = admin.call(reqwest::Method::POST, "/ticket-rules", Some(body)).await;
        assert!(s == StatusCode::BAD_REQUEST || s == StatusCode::UNPROCESSABLE_ENTITY, "{why}: {s} {v}");
    }

    // --- created: conditions, actions, the timeline, the run log, a child ticket -------------------------------------
    let tag = admin.post("/tags", json!({ "name": "rules-printer", "color": "blue" })).await["id"].as_str().unwrap().to_string();
    let printer = rule(
        admin,
        json!({ "name": "Printers", "enabled": true, "trigger": "created", "board_ids": [rb],
                "conditions": { "match": "all", "items": [
                    { "field": "subject", "op": "contains", "value": "printer" },
                    { "match": "any", "items": [{ "field": "priority", "op": "is", "value": 3 }, { "field": "priority", "op": "is", "value": 4 }] }] },
                "actions": [{ "type": "set_priority", "step": -1 }, { "type": "add_tags", "tag_ids": [tag] }, { "type": "set_team", "team_id": team },
                            { "type": "add_note", "body": "Check the toner first." },
                            { "type": "create_child", "subject": "Order toner for {{ticket.number}}" },
                            { "type": "send_mail", "to": "address", "address": "printers@msp.example", "subject": "Printer {{ticket.number}}", "body": "About {{ticket.subject}}." }] }),
    )
    .await;
    let skipped = rule(admin, json!({ "name": "Never on other boards", "enabled": true, "trigger": "created", "board_ids": [uuid::Uuid::new_v4()],
                                      "actions": [{ "type": "add_note", "body": "wrong board" }] }))
    .await;
    let p = new_ticket("The printer prints blank pages", json!({ "priority": 3 })).await;
    let pid = p["id"].as_str().unwrap().to_string();
    assert_eq!((p["priority"].as_i64(), p["team_id"].as_str()), (Some(2), Some(team.as_str())), "the rule ran before the response: {p}");
    let d = admin.get(&format!("/tickets/{pid}")).await;
    let rule_events = events_of(&d, "rule");
    assert_eq!(rule_events.len(), 6, "one rule event per action: {rule_events:?}");
    assert!(rule_events.iter().all(|e| e["author_name"] == "Rule: Printers" && e["data"]["rule"] == "Printers"));
    assert!(events_of(&d, "note").iter().any(|e| e["body"] == "Check the toner first."));
    assert!(!events_of(&d, "note").iter().any(|e| e["body"] == "wrong board"), "board scope");
    let children = admin.get(&format!("/tickets?view=all&parent_id={pid}")).await;
    assert_eq!(children["total"], 1, "{children}");
    assert_eq!(children["items"][0]["subject"], format!("Order toner for T-{}", d["number"]));
    assert_eq!(children["items"][0]["source"], "rule");
    // The rule's own wording, through the email layout (HTML and text).
    let raw = wait_mail(&mail, "the rule's mail", |to, data| to == ["printers@msp.example"] && mail_text(data).contains("blank pages")).await;
    assert!(raw.contains("text/html") && header(&raw, "Subject").unwrap_or("").contains(&format!("Printer T-{}", d["number"])), "{raw}");
    let tagged: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM ticket_tags WHERE ticket_id = $1::uuid AND tag_id = $2::uuid)")
        .bind(&pid)
        .bind(&tag)
        .fetch_one(db)
        .await
        .unwrap();
    assert!(tagged);
    let runs = admin.get(&format!("/ticket-rules/{printer}/runs")).await;
    assert_eq!((runs[0]["ok"].as_bool(), runs[0]["ticket_id"].as_str()), (Some(true), Some(pid.as_str())), "{runs}");
    assert_eq!(runs[0]["did"].as_array().unwrap().len(), 6);
    // Not a printer, or a P1: no match (the child itself didn't match either: rules don't trigger rules).
    let other = new_ticket("The printer is on fire", json!({ "priority": 1 })).await;
    assert_eq!(other["priority"], 1);
    assert_eq!(admin.get(&format!("/ticket-rules/{printer}/runs")).await.as_array().unwrap().len(), 1);
    // The dry run finds it among recent tickets.
    let dry = admin
        .post("/ticket-rules/dry-run", json!({ "name": "t", "trigger": "created", "conditions": { "match": "all", "items": [{ "field": "subject", "op": "contains", "value": "blank pages" }] },
                                                "actions": [{ "type": "add_note", "body": "x" }] }))
        .await;
    assert!(dry["matched"].as_array().unwrap().iter().any(|t| t["id"] == pid.as_str()), "{dry}");
    // A failing rule is recorded and changes nothing.
    let broken = rule(admin, json!({ "name": "Broken", "enabled": true, "trigger": "created", "board_ids": [rb],
                                     "actions": [{ "type": "set_priority", "priority": 4 }, { "type": "set_status", "status_id": uuid::Uuid::new_v4() }] }))
    .await;
    let b = new_ticket("Broken rule", json!({ "priority": 3 })).await;
    assert_eq!(b["priority"], 3, "all or nothing");
    let runs = admin.get(&format!("/ticket-rules/{broken}/runs")).await;
    assert_eq!(runs[0]["ok"], false, "{runs}");
    assert!(runs[0]["error"].as_str().unwrap().contains("status"), "{runs}");
    let listed = admin.get("/ticket-rules").await;
    assert!(listed.as_array().unwrap().iter().any(|r| r["id"] == broken.as_str() && r["failures"] == 1), "{listed}");
    for id in [&printer, &skipped, &broken] {
        admin.call(reqwest::Method::DELETE, &format!("/ticket-rules/{id}"), None).await;
    }

    // --- stop: the first matching rule ends the run ---------------------------------------------------------
    let first = rule(admin, json!({ "name": "First", "enabled": true, "trigger": "created", "board_ids": [rb], "stop": true,
                                    "actions": [{ "type": "add_note", "body": "first" }] }))
    .await;
    let second = rule(admin, json!({ "name": "Second", "enabled": true, "trigger": "created", "board_ids": [rb], "actions": [{ "type": "add_note", "body": "second" }] })).await;
    let t = new_ticket("Stop", json!({})).await;
    let d = admin.get(&format!("/tickets/{}", t["id"].as_str().unwrap())).await;
    let notes: Vec<String> = events_of(&d, "note").iter().map(|e| e["body"].as_str().unwrap().to_string()).collect();
    assert_eq!(notes, ["first"], "{notes:?}");
    // Reordered, the other one runs first and doesn't stop.
    admin.put("/ticket-rules/order", json!({ "ids": [second, first] })).await;
    let t = new_ticket("Stop again", json!({})).await;
    let d = admin.get(&format!("/tickets/{}", t["id"].as_str().unwrap())).await;
    assert_eq!(events_of(&d, "note").len(), 2);
    for id in [&first, &second] {
        admin.call(reqwest::Method::DELETE, &format!("/ticket-rules/{id}"), None).await;
    }

    // --- updated (one field), staff replied ------------------------------------------------------------------------
    let waiting_note = rule(
        admin,
        json!({ "name": "Waiting note", "enabled": true, "trigger": "updated", "trigger_config": { "fields": ["status"] }, "board_ids": [rb],
                "conditions": { "match": "all", "items": [{ "field": "status_category", "op": "is", "value": "waiting_client" }] },
                "actions": [{ "type": "add_note", "body": "Now waiting." }] }),
    )
    .await;
    let replied = rule(admin, json!({ "name": "Reply waits", "enabled": true, "trigger": "staff_replied", "board_ids": [rb],
                                      "actions": [{ "type": "set_status", "status_id": st("Waiting") }] }))
    .await;
    let w = new_ticket("Updated triggers", json!({})).await["id"].as_str().unwrap().to_string();
    core_patch(admin, &format!("/tickets/{w}"), json!({ "priority": 1 })).await;
    core_patch(admin, &format!("/tickets/{w}"), json!({ "status_id": st("Working") })).await;
    let count_notes = |d: &Value| events_of(d, "note").iter().filter(|e| e["body"] == "Now waiting.").count();
    assert_eq!(count_notes(&admin.get(&format!("/tickets/{w}")).await), 0, "priority isn't a watched field; Working isn't waiting");
    core_patch(admin, &format!("/tickets/{w}"), json!({ "status_id": st("Waiting") })).await;
    assert_eq!(count_notes(&admin.get(&format!("/tickets/{w}")).await), 1);
    core_patch(admin, &format!("/tickets/{w}"), json!({ "status_id": st("Working") })).await;
    // A public reply: the staff_replied rule moves it to Waiting, and that move (a rule's) doesn't run the updated rule.
    admin.post(&format!("/tickets/{w}/events"), json!({ "kind": "reply", "body": "Can you try again?" })).await;
    let d = admin.get(&format!("/tickets/{w}")).await;
    assert_eq!(d["status_name"], "Waiting", "{d}");
    assert_eq!(count_notes(&d), 1, "a rule's change doesn't trigger rules");
    // An internal note isn't a reply.
    core_patch(admin, &format!("/tickets/{w}"), json!({ "status_id": st("Working") })).await;
    admin.post(&format!("/tickets/{w}/events"), json!({ "kind": "note", "body": "internal" })).await;
    assert_eq!(admin.get(&format!("/tickets/{w}")).await["status_name"], "Working");
    for id in [&waiting_note, &replied] {
        admin.call(reqwest::Method::DELETE, &format!("/ticket-rules/{id}"), None).await;
    }

    // --- incoming mail: drop, triage, client replied -----------------------------------------------------------------
    let mb = admin.post("/mailboxes", json!({ "name": "Rules", "address": "rules@msp.example", "kind": "webhook", "board_id": rb })).await;
    let hook = mb["webhook_url"].as_str().unwrap().to_string();
    let contact = admin.post("/contacts", json!({ "client_id": a_id, "name": "Rules Contact", "email": "rules-contact@client-a.example" })).await;
    let drop = rule(admin, json!({ "name": "Out of office", "enabled": true, "trigger": "email_received",
                                   "conditions": { "match": "any", "items": [{ "field": "subject", "op": "regex", "value": "(?i)^(automatic reply|out of office)" }] },
                                   "actions": [{ "type": "drop" }] }))
    .await;
    let triage = rule(admin, json!({ "name": "Triage the urgent", "enabled": true, "trigger": "email_received",
                                     "conditions": { "match": "all", "items": [{ "field": "recipient", "op": "is", "value": "rules@msp.example" },
                                                                               { "field": "subject", "op": "matches", "value": "*urgent*" }] },
                                     "actions": [{ "type": "triage" }, { "type": "set_priority", "priority": 1 }] }))
    .await;
    let client_replied = rule(admin, json!({ "name": "Client wrote", "enabled": true, "trigger": "client_replied", "board_ids": [rb],
                                             "actions": [{ "type": "add_note", "body": "The client wrote back." }] }))
    .await;
    let msg = |id: &str, subject: &str| {
        format!("From: Rules Contact <rules-contact@client-a.example>\r\nTo: rules@msp.example\r\nSubject: {subject}\r\nMessage-ID: <{id}@client-a.example>\r\n\r\nHello.\r\n")
    };
    let v = inbound(&http, &hook, msg("rules-ooo-1", "Automatic reply: away until Monday")).await;
    assert_eq!((v["result"].as_str(), v["reason"].as_str()), (Some("ignored"), Some("dropped by a rule")), "{v}");
    let runs = admin.get(&format!("/ticket-rules/{drop}/runs")).await;
    assert!(runs[0]["ticket_id"].is_null() && runs[0]["did"][0].as_str().unwrap().contains("rules-contact@client-a.example"), "{runs}");
    let v = inbound(&http, &hook, msg("rules-urgent-1", "URGENT: the server is down")).await;
    assert_eq!(v["result"], "created", "{v}");
    let urgent = admin.get(&format!("/tickets/{}", v["ticket_id"].as_str().unwrap())).await;
    assert!(urgent["client_id"].is_null(), "filed to triage though the sender is a known contact: {urgent}");
    assert_eq!(urgent["priority"], 1);
    assert!(events_of(&urgent, "rule").iter().any(|e| e["body"] == "Filed to triage"));
    let v = inbound(&http, &hook, msg("rules-normal-1", "Please reset my password")).await;
    let normal = admin.get(&format!("/tickets/{}", v["ticket_id"].as_str().unwrap())).await;
    assert_eq!(normal["client_id"], a_id, "the usual filing: {normal}");
    let n = normal["number"].as_i64().unwrap();
    inbound(&http, &hook, msg("rules-normal-2", &format!("Re: Please reset my password [T-{n}]"))).await;
    let normal = admin.get(&format!("/tickets/{}", normal["id"].as_str().unwrap())).await;
    assert!(events_of(&normal, "note").iter().any(|e| e["body"] == "The client wrote back."), "{normal}");
    for id in [&drop, &triage, &client_replied] {
        admin.call(reqwest::Method::DELETE, &format!("/ticket-rules/{id}"), None).await;
    }
    let normal_id = normal["id"].as_str().unwrap().to_string();

    // --- time: unassigned for a minute, once per clock ----------------------------------------------------------
    let timer = rule(
        admin,
        json!({ "name": "Unassigned a minute", "enabled": true, "trigger": "time", "trigger_config": { "kind": "unassigned", "minutes": 1 }, "board_ids": [rb],
                "conditions": { "match": "all", "items": [{ "field": "subject", "op": "is", "value": "Nobody picked me" }] },
                "actions": [{ "type": "add_note", "body": "Still unassigned." }, { "type": "send_mail", "to": "address", "address": "dispatch@msp.example", "template": "ticket_created" }] }),
    )
    .await;
    let lonely = new_ticket("Nobody picked me", json!({})).await["id"].as_str().unwrap().to_string();
    let fresh = new_ticket("Nobody picked me", json!({})).await["id"].as_str().unwrap().to_string();
    sqlx::query("UPDATE tickets SET created_at = now() - interval '5 minutes' WHERE id = $1::uuid").bind(&lonely).execute(db).await.unwrap();
    let still = |d: &Value| events_of(d, "note").iter().filter(|e| e["body"] == "Still unassigned.").count();
    eventually(30, "the time rule", || async { (still(&admin.get(&format!("/tickets/{lonely}")).await) == 1).then_some(()) }).await;
    // An email template chosen in the rule (here the auto-reply's wording).
    wait_mail(&mail, "the time rule's templated mail", |to, data| to == ["dispatch@msp.example"] && mail_text(data).contains("opened ticket T-")).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(still(&admin.get(&format!("/tickets/{lonely}")).await), 1, "once per clock");
    assert_eq!(still(&admin.get(&format!("/tickets/{fresh}")).await), 0, "its minute isn't up");
    admin.call(reqwest::Method::DELETE, &format!("/ticket-rules/{timer}"), None).await;

    // --- transitions and approval holds --------------------------------------------------------------------------
    let moves = [("New", "Working"), ("Working", "Waiting"), ("Waiting", "Working"), ("Working", "Fixed"), ("Fixed", "Closed"), ("Fixed", "Working")];
    let (s, _) = ann_api.call(reqwest::Method::PUT, &format!("/boards/{rb}/transitions"), Some(json!({ "transitions": [] }))).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    admin
        .put(
            &format!("/boards/{rb}/transitions"),
            json!({ "transitions": moves.iter().map(|(f, t)| json!({ "from_status_id": st(f), "to_status_id": st(t) })).collect::<Vec<_>>(),
                    "approval_holds": [st("New")] }),
        )
        .await;
    let meta = admin.get("/tickets/meta").await;
    assert_eq!(meta["workflow"]["transitions"][&rb][st("New")], json!([st("Working")]), "{}", meta["workflow"]);
    assert_eq!(meta["workflow"]["approval_holds"], json!([st("New")]));
    let tr = new_ticket("Transitions", json!({})).await["id"].as_str().unwrap().to_string();
    let (s, v) = core_patch(&ann_api, &format!("/tickets/{tr}"), json!({ "status_id": st("Fixed") })).await;
    assert_eq!((s, v["field"].as_str()), (StatusCode::BAD_REQUEST, Some("status")), "New → Fixed isn't allowed: {v}");
    let (s, v) = core_patch(&ann_api, &format!("/tickets/{tr}"), json!({ "status_id": st("Working") })).await;
    assert!(s.is_success(), "no approval asked, and the type doesn't need one: {v}");
    let (s, _) = core_patch(&ann_api, &format!("/tickets/{tr}"), json!({ "status_id": st("Closed") })).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, v) = core_patch(admin, &format!("/tickets/{tr}"), json!({ "status_id": st("Closed") })).await;
    assert!(s.is_success(), "admins make any move: {v}");

    // --- approvals: a colleague, then the contact's link -----------------------------------------------------------
    let ap = new_ticket("New laptop for finance", json!({ "contact_id": contact["id"], "description": "Two laptops for the new starters." })).await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let decided_rule = rule(
        admin,
        json!({ "name": "Approved: get going", "enabled": true, "trigger": "approval_decided", "board_ids": [rb],
                "conditions": { "match": "all", "items": [{ "field": "approval", "op": "is", "value": "approved" }] },
                "actions": [{ "type": "set_status", "status_id": st("Working") }] }),
    )
    .await;
    let (s, v) = admin
        .call(reqwest::Method::POST, &format!("/tickets/{ap}/approvals"), Some(json!({ "approvers": [{ "kind": "contact", "contact_id": uuid::Uuid::new_v4() }] })))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "another client's (or no) contact: {v}");
    let chain = admin
        .post(&format!("/tickets/{ap}/approvals"), json!({ "approvers": [{ "kind": "user", "user_id": ann }, { "kind": "contact", "contact_id": contact["id"] }] }))
        .await;
    assert_eq!(chain["state"], "pending", "{chain}");
    let rows = chain["approvals"].as_array().unwrap();
    assert_eq!(rows.iter().map(|r| r["step"].as_i64().unwrap()).collect::<Vec<_>>(), [1, 2]);
    assert!(rows[0]["asked_at"].is_string() && rows[1]["asked_at"].is_null(), "step two waits for step one: {chain}");
    let (s, _) = admin.call(reqwest::Method::POST, &format!("/tickets/{ap}/approvals"), Some(json!({ "approvers": [{ "kind": "user", "user_id": bob }] }))).await;
    assert_eq!(s, StatusCode::CONFLICT, "one chain at a time");
    // Held in New while it waits.
    let (s, v) = core_patch(admin, &format!("/tickets/{ap}"), json!({ "status_id": st("Working") })).await;
    assert_eq!((s, v["field"].as_str()), (StatusCode::BAD_REQUEST, Some("status")), "held for approval: {v}");
    assert!(ann_api.get("/tickets?view=approvals").await["items"].as_array().unwrap().iter().any(|t| t["id"] == ap.as_str()), "Ann's approvals view");
    assert_eq!(ann_api.get("/approvals").await.as_array().unwrap().len(), 1);
    wait_mail(&mail, "Ann's approval request (the approval_request template)", |to, data| {
        to == ["rules-ann@e2e.test"] && mail_text(data).contains("needs your approval") && mail_text(data).contains("/approve/")
    })
    .await;
    // Bob isn't the approver (and has no desk.manage).
    let bob_api = Api::new(url);
    bob_api.post("/auth/login", json!({ "email": "rules-bob@e2e.test", "password": "rules-tech-password" })).await;
    let (s, _) = bob_api.call(reqwest::Method::POST, &format!("/tickets/{ap}/approvals/{}", rows[1]["id"].as_str().unwrap()), Some(json!({ "decision": "approve" }))).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, v) = ann_api.call(reqwest::Method::POST, &format!("/tickets/{ap}/approvals/{}", rows[1]["id"].as_str().unwrap()), Some(json!({ "decision": "approve" }))).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "not hers: {v}");
    let chain = ann_api.post(&format!("/tickets/{ap}/approvals/{}", rows[0]["id"].as_str().unwrap()), json!({ "decision": "approve", "comment": "Budget is fine." })).await;
    assert!(chain["approvals"][1]["asked_at"].is_string(), "step two asked: {chain}");
    let raw = wait_mail(&mail, "the contact's approval request", |to, data| to == ["rules-contact@client-a.example"] && mail_text(data).contains("/approve/")).await;
    let token = token_after(&mail_text(&raw), "/approve/");
    assert_eq!(token.len(), 64);
    let page: Value = http.get(format!("{url}/api/approve/{token}")).send().await.unwrap().json().await.unwrap();
    assert_eq!((page["state"].as_str(), page["approver_name"].as_str(), page["expired"].as_bool()), (Some("pending"), Some("Rules Contact"), Some(false)), "{page}");
    assert!(page["description"].as_str().unwrap().contains("Two laptops"));
    let res = http.post(format!("{url}/api/approve/{token}")).json(&json!({ "decision": "approve", "comment": "Go ahead" })).send().await.unwrap();
    assert!(res.status().is_success(), "{}", res.text().await.unwrap());
    let res = http.post(format!("{url}/api/approve/{token}")).json(&json!({ "decision": "reject" })).send().await.unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND, "single use");
    let d = admin.get(&format!("/tickets/{ap}")).await;
    assert_eq!(d["status_name"], "Working", "the approval_decided rule moved it on: {d}");
    let approvals = events_of(&d, "approval");
    assert!(approvals.iter().any(|e| e["body"].as_str().unwrap().contains("Rules Contact approved step 2")), "{approvals:?}");
    assert_eq!(admin.get(&format!("/tickets/{ap}/approvals")).await["state"], "approved");
    wait_mail(&mail, "the result to whoever asked (approval_result)", |to, data| to == ["admin@e2e.test"] && mail_text(data).contains("Rules Contact approved ticket")).await;
    // A rejection ends the chain and cancels the rest.
    let rj = new_ticket("Rejected purchase", json!({ "contact_id": contact["id"] })).await["id"].as_str().unwrap().to_string();
    let chain = admin
        .post(&format!("/tickets/{rj}/approvals"), json!({ "approvers": [{ "kind": "user", "user_id": ann }, { "kind": "user", "user_id": bob, "step": 2 }] }))
        .await;
    let chain = ann_api.post(&format!("/tickets/{rj}/approvals/{}", chain["approvals"][0]["id"].as_str().unwrap()), json!({ "decision": "reject" })).await;
    assert_eq!(chain["state"], "rejected", "{chain}");
    assert!(chain["approvals"].as_array().unwrap().iter().any(|a| a["state"] == "cancelled"));
    assert_eq!(admin.get(&format!("/tickets/{rj}")).await["status_name"], "New", "the rule wants approved");
    // A type that needs approval asks the client's primary contact by itself.
    let types = admin.get("/tickets/meta").await["types"].clone();
    let with = |needs: bool| {
        types.as_array().unwrap().iter().map(|t| json!({ "id": t["id"], "name": t["name"], "requires_approval": needs && t["name"] == "Change" })).collect::<Vec<_>>()
    };
    admin.put("/ticket-types", json!({ "types": with(true) })).await;
    let change_type = types.as_array().unwrap().iter().find(|t| t["name"] == "Change").unwrap()["id"].clone();
    // The client's primary contact for now (put back afterwards: later sections count on theirs).
    let primaries: Vec<uuid::Uuid> =
        sqlx::query_scalar("SELECT id FROM contacts WHERE client_id = $1::uuid AND is_primary").bind(a_id).fetch_all(db).await.unwrap();
    sqlx::query("UPDATE contacts SET is_primary = (id = $2::uuid) WHERE client_id = $1::uuid")
        .bind(a_id)
        .bind(contact["id"].as_str().unwrap())
        .execute(db)
        .await
        .unwrap();
    let ch = new_ticket("Firewall change", json!({ "type_id": change_type })).await["id"].as_str().unwrap().to_string();
    let a = admin.get(&format!("/tickets/{ch}/approvals")).await;
    assert_eq!(a["state"], "pending", "{a}");
    assert_eq!((a["approvals"][0]["approver_kind"].as_str(), a["approvals"][0]["approver_name"].as_str()), (Some("primary_contact"), Some("Rules Contact")), "{a}");
    sqlx::query("UPDATE contacts SET is_primary = (id = ANY($2)) WHERE client_id = $1::uuid").bind(a_id).bind(&primaries).execute(db).await.unwrap();
    admin.call(reqwest::Method::DELETE, &format!("/tickets/{ch}/approvals"), None).await;
    let (s, _) = core_patch(admin, &format!("/tickets/{ch}"), json!({ "status_id": st("Working") })).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "cancelled, the type still needs approval");
    admin.put("/ticket-types", json!({ "types": with(false) })).await;
    admin.call(reqwest::Method::DELETE, &format!("/ticket-rules/{decided_rule}"), None).await;
    admin.put(&format!("/boards/{rb}/transitions"), json!({ "transitions": [], "approval_holds": [] })).await;
    assert!(admin.get("/tickets/meta").await["workflow"]["transitions"].get(&rb).is_none(), "no transitions: any move");

    // --- recurring tickets -----------------------------------------------------------------------------------------
    let (s, v) = admin
        .call(reqwest::Method::POST, "/ticket-schedules", Some(json!({ "name": "Bad", "client_id": a_id, "subject": "x", "cron": "every day" })))
        .await;
    assert_eq!((s, v["field"].as_str()), (StatusCode::BAD_REQUEST, Some("cron")), "{v}");
    let sched = admin
        .post(
            "/ticket-schedules",
            json!({ "name": "Monthly review", "client_id": a_id, "board_id": rb, "subject": "Review {{date}}", "body": "Look at the backups.",
                    "cron": "0 9 1 * *", "timezone": "UTC", "lead_minutes": 1440, "pool_id": pool_id, "priority": 2 }),
        )
        .await;
    let sid = sched["id"].as_str().unwrap().to_string();
    let next = sched["next_run_at"].as_str().unwrap().to_string();
    assert!(next.contains("T09:00:00"), "{sched}");
    sqlx::query("UPDATE ticket_schedules SET next_run_at = date_trunc('day', now()) + interval '9 hours' WHERE id = $1::uuid")
        .bind(&sid)
        .execute(db)
        .await
        .unwrap();
    let opened = eventually(30, "the recurring ticket", || async {
        let s = admin.get(&format!("/ticket-schedules/{sid}")).await;
        s["last_ticket_id"].as_str().map(str::to_string).map(|t| (t, s))
    })
    .await;
    let rt = admin.get(&format!("/tickets/{}", opened.0)).await;
    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    assert_eq!((rt["source"].as_str(), rt["subject"].as_str(), rt["priority"].as_i64()), (Some("recurring"), Some(format!("Review {today}").as_str()), Some(2)), "{rt}");
    assert!(rt["due_at"].as_str().unwrap().contains("T09:00:00"), "due at the occurrence: {rt}");
    assert!(rt["assignee_id"].is_string(), "from the pool: {rt}");
    assert!(opened.1["next_run_at"].as_str().unwrap() > rt["due_at"].as_str().unwrap(), "moved on: {}", opened.1);
    let now = admin.post(&format!("/ticket-schedules/{sid}/run"), json!({})).await;
    assert!(now["number"].is_number(), "{now}");
    assert_eq!(admin.get(&format!("/ticket-schedules/{sid}")).await["next_run_at"], opened.1["next_run_at"], "run now keeps the schedule");
    admin.call(reqwest::Method::DELETE, &format!("/ticket-schedules/{sid}"), None).await;

    // --- waiting on the client: one reminder, then resolved; resolved → closed after the board's day -------------------
    core_patch(admin, &format!("/tickets/{normal_id}"), json!({ "status_id": st("Waiting") })).await;
    sqlx::query("UPDATE tickets SET waiting_since = now() - interval '50 hours' WHERE id = $1::uuid").bind(&normal_id).execute(db).await.unwrap();
    let d = eventually(30, "the waiting sweep", || async {
        let d = admin.get(&format!("/tickets/{normal_id}")).await;
        (d["status_name"] == "Fixed").then_some(d)
    })
    .await;
    let reminders = events_of(&d, "reminder");
    assert!(reminders.iter().any(|e| e["data"]["reason"] == "waiting_client" && e["body"].as_str().unwrap().contains("Reminder 1 of 1")), "{reminders:?}");
    assert!(reminders.iter().any(|e| e["data"]["reason"] == "waiting_closed"), "{reminders:?}");
    let to_contact = |to: &[String]| to == ["rules-contact@client-a.example"];
    wait_mail(&mail, "the waiting reminder (waiting_reminder)", |to, data| to_contact(to) && mail_text(data).contains("waiting for your reply")).await;
    wait_mail(&mail, "the waiting-closed mail (waiting_closed)", |to, data| to_contact(to) && mail_text(data).contains("we've resolved it")).await;
    // The board's Resolved status mail isn't sent as well: waiting_closed said it.
    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    let resolved_line = format!("resolved ticket T-{}:", d["number"]);
    let resolved_mail = mail.lock().unwrap().iter().filter(|(to, raw)| to_contact(to) && mail_text(raw).contains(&resolved_line)).count();
    assert_eq!(resolved_mail, 0, "no second 'resolved' mail");
    sqlx::query("UPDATE tickets SET resolved_at = now() - interval '2 days' WHERE id = $1::uuid").bind(&normal_id).execute(db).await.unwrap();
    eventually(30, "resolved → closed after the board's day", || async {
        (admin.get(&format!("/tickets/{normal_id}")).await["status_name"] == "Closed").then_some(())
    })
    .await;

    // --- leave nothing running -----------------------------------------------------------------------------------
    admin.call(reqwest::Method::DELETE, &format!("/assignment-pools/{pool_id}"), None).await;
    admin.call(reqwest::Method::DELETE, &format!("/mailboxes/{}", mb["id"].as_str().unwrap()), None).await;
    let left = admin.get("/ticket-rules").await;
    assert!(left.as_array().unwrap().iter().all(|r| r["enabled"] == false), "no rule left on: {left}");
    assert_eq!(admin.get("/ticket-schedules").await.as_array().unwrap().len(), 0);
    println!("ticket rules: ok");
}
