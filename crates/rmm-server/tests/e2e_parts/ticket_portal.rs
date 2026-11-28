// Included by e2e.rs (`include!`): portal, knowledge and reporting (docs/design/ticketing-revamp.md,
// T5). Works on its own board ("Portal desk") and contacts; removes the request forms, custom
// fields and articles it adds and puts the satisfaction setting back, so later sections (the
// portal's knowledge base counts, ticket creation) see what they expect.

/// A portal session for a contact, through a sign-in link written straight into the database.
async fn portal_as(url: &str, db: &sqlx::PgPool, contact: &str) -> Api {
    let token = format!("t5e2e{}", uuid::Uuid::new_v4().simple());
    sqlx::query(
        "INSERT INTO contact_login_links (token_hash, contact_id, purpose, expires_at)
         VALUES (sha256(convert_to($1, 'UTF8')), $2::uuid, 'login', now() + interval '10 minutes')",
    )
    .bind(&token)
    .bind(contact)
    .execute(db)
    .await
    .unwrap();
    let api = Api::new(url);
    api.post("/portal/auth/verify", json!({ "token": token })).await;
    api
}

/// The request catalog (settings, the portal's cards and forms, every kind of answer), knowledge
/// base suggestions and usage counts, the portal ticket page (portal labels, Markdown, CC, the
/// fields a client sees and edits, approvals, reopening, the inline rating), the service desk
/// dashboard and the ticket analysis report (JSON, CSV, PDF, schedules) — and that the portal
/// never shows internal entries, the summary, staff-only fields or other people's tickets, and
/// never reaches the technician API.
async fn ticket_portal(url: &str, admin: &Api, db: &sqlx::PgPool, a_id: &str, b_id: &str) {
    use reqwest::Method;
    let call = |m: Method, p: String, b: Option<Value>| async move { admin.call(m, &p, b).await };
    let desk_before = admin.get("/settings/service-desk").await;

    // --- a board, a type, contacts ----------------------------------------------------------------------
    let board = admin
        .post(
            "/boards",
            json!({ "name": "Portal desk", "statuses": [
                { "name": "New", "category": "new", "is_default": true }, { "name": "Working", "category": "open", "portal_label": "We're on it" },
                { "name": "Fixed", "category": "resolved" }, { "name": "Closed", "category": "closed" }] }),
        )
        .await;
    let pb = board["id"].as_str().unwrap().to_string();
    let boards = admin.get("/boards").await;
    let pboard = boards.as_array().unwrap().iter().find(|b| b["id"] == pb.as_str()).unwrap().clone();
    let st = |name: &str| pboard["statuses"].as_array().unwrap().iter().find(|s| s["name"] == name).unwrap()["id"].as_str().unwrap().to_string();
    let meta = admin.get("/tickets/meta").await;
    let incident = meta["types"].as_array().unwrap().iter().find(|t| t["name"] == "Incident").unwrap()["id"].as_str().unwrap().to_string();
    let contact = |client: &str, name: &str, email: &str, primary: bool| {
        let body = json!({ "client_id": client, "name": name, "email": email, "portal_enabled": true, "is_primary": primary });
        async move { admin.post("/contacts", body).await["id"].as_str().unwrap().to_string() }
    };
    let pia = contact(a_id, "Pia Portal", "pia@client-a.example", false).await;
    let pete = contact(a_id, "Pete Primary", "pete@client-a.example", true).await;
    let olga = contact(b_id, "Olga Other", "olga@client-b.example", false).await;
    let pia_api = portal_as(url, db, &pia).await;
    let pete_api = portal_as(url, db, &pete).await;
    let olga_api = portal_as(url, db, &olga).await;
    assert_eq!(pete_api.get("/portal/me").await["sees_all_tickets"], true);
    assert_eq!(pia_api.get("/portal/me").await["approvals_pending"], 0);

    // Ticket fields: one the client edits, one they only see, one for staff only.
    let asset = admin
        .post("/custom-fields", json!({ "entity": "ticket", "name": "pt_asset", "label": "Asset tag", "kind": "text", "board_ids": [pb], "portal_visible": true, "portal_editable": true }))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let cost = admin
        .post("/custom-fields", json!({ "entity": "ticket", "name": "pt_cost", "label": "Cost centre", "kind": "text", "board_ids": [pb], "portal_visible": true }))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let secret = admin
        .post("/custom-fields", json!({ "entity": "ticket", "name": "pt_margin", "label": "Staff margin", "kind": "number", "board_ids": [pb] }))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();

    // --- the catalog: desk.manage only, checked --------------------------------------------------------------
    admin.post("/users", json!({ "email": "t5-tech@e2e.test", "name": "T5 Tech", "password": "t5-tech-password", "role": "technician", "all_clients": true })).await;
    let tech = Api::new(url);
    tech.post("/auth/login", json!({ "email": "t5-tech@e2e.test", "password": "t5-tech-password" })).await;
    let (s, _) = tech.call(Method::POST, "/request-forms", Some(json!({ "name": "Nope" }))).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "the catalog needs desk.manage");
    assert!(tech.get("/request-forms").await.is_array(), "any technician reads it");
    let (s, v) = call(Method::POST, "/request-forms".into(), Some(json!({ "name": "Bad", "questions": [{ "label": "Pick", "kind": "select" }] }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "a choice needs options: {v}");
    let (s, v) = call(Method::POST, "/request-forms".into(), Some(json!({ "name": "Bad", "questions": [{ "label": "Pic", "kind": "file", "field_id": asset }] }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "files don't go into fields: {v}");
    let (s, v) = call(Method::POST, "/request-forms".into(), Some(json!({ "name": "Bad", "questions": [{ "label": "A", "kind": "text", "field_id": secret }, { "label": "B", "kind": "text", "field_id": secret }] }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "one question per field: {v}");
    let laptop = admin
        .post(
            "/request-forms",
            json!({ "name": "New laptop", "description": "Order a laptop for someone.", "icon": "laptop", "type_id": incident, "board_id": pb,
                    "questions": [
                        { "label": "Asset to replace", "kind": "long", "field_id": asset },
                        { "label": "Model", "kind": "select", "options": ["Small", "Large"], "required": true },
                        { "label": "Manager agrees", "kind": "checkbox", "required": true },
                        { "label": "Margin", "kind": "text", "field_id": secret },
                        { "label": "Photo of the old one", "kind": "file" }] }),
        )
        .await;
    let lf = laptop["id"].as_str().unwrap().to_string();
    assert_eq!(laptop["questions"][0]["kind"], "long", "a text field may be asked on several lines: {laptop}");
    assert_eq!(laptop["questions"][3]["kind"], "number", "the field decides the kind: {laptop}");
    let only_b = admin.post("/request-forms", json!({ "name": "B only", "client_ids": [b_id] })).await["id"].as_str().unwrap().to_string();
    let hidden = admin.post("/request-forms", json!({ "name": "Hidden one", "enabled": false })).await["id"].as_str().unwrap().to_string();
    let order = admin.put("/request-forms/order", json!({ "ids": [hidden, only_b, lf] })).await;
    assert_eq!(order[0]["id"], hidden.as_str());
    let (s, _) = call(Method::PUT, "/request-forms/order".into(), Some(json!({ "ids": [lf] }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "every form once");

    // --- the portal's catalog ----------------------------------------------------------------------------
    let cat = pia_api.get("/portal/catalog").await;
    let names: Vec<&str> = cat.as_array().unwrap().iter().filter_map(|f| f["name"].as_str()).collect();
    assert_eq!(names, vec!["New laptop"], "not another client's, not a hidden one: {cat}");
    assert!(!cat.to_string().contains("field_id") && !cat.to_string().contains("Staff margin"), "no staff detail in the catalog: {cat}");
    assert_eq!(pia_api.get("/portal/me").await["catalog"], true);
    assert!(olga_api.get("/portal/catalog").await.as_array().unwrap().iter().any(|f| f["name"] == "B only"));
    let q = |i: usize| format!("q:{}", laptop["questions"][i]["id"].as_str().unwrap());
    let fq = format!("file:{}", laptop["questions"][4]["id"].as_str().unwrap());
    let form = |model: &str, agrees: &str| {
        reqwest::multipart::Form::new()
            .text("form_id", lf.clone())
            .text("description", "For the new starter.")
            .text(q(0), "LT-0042")
            .text(q(1), model.to_string())
            .text(q(2), agrees.to_string())
            .text(q(3), "12.5")
    };
    let (s, v) = portal_form(&pia_api, "/portal/tickets", form("Large", "false")).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "a required tick: {v}");
    let (s, v) = portal_form(&pia_api, "/portal/tickets", form("Huge", "true")).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "not a choice: {v}");
    let none: i64 = sqlx::query_scalar("SELECT count(*) FROM tickets WHERE board_id = $1::uuid").bind(&pb).fetch_one(db).await.unwrap();
    assert_eq!(none, 0, "refused requests leave nothing");
    let (s, _) = portal_form(&pia_api, "/portal/tickets", reqwest::multipart::Form::new().text("form_id", only_b.clone())).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "a form for another client");
    let f = form("Large", "true").part(fq.clone(), reqwest::multipart::Part::bytes(b"jpeg".to_vec()).file_name("old.jpg"));
    let (s, created) = portal_form(&pia_api, "/portal/tickets", f).await;
    assert_eq!(s, StatusCode::OK, "{created}");
    let tid = created["id"].as_str().unwrap().to_string();
    let t = admin.get(&format!("/tickets/{tid}")).await;
    assert_eq!((t["board_id"].as_str(), t["type_id"].as_str(), t["subject"].as_str()), (Some(pb.as_str()), Some(incident.as_str()), Some("New laptop")), "{t}");
    let first = &t["events"][0];
    assert_eq!((first["data"]["format"].as_str(), first["data"]["request_form_id"].as_str()), (Some("md"), Some(lf.as_str())), "{first}");
    let body = first["body"].as_str().unwrap();
    assert!(body.contains("For the new starter.") && body.contains("**Model**") && body.contains("Large") && body.contains("old.jpg"), "{body}");
    assert!(!body.contains("LT-0042"), "a mapped answer goes to its field, not the description: {body}");
    let fv = |d: &Value, name: &str| d["custom_fields"].as_array().unwrap().iter().find(|f| f["name"] == name).unwrap()["value"].clone();
    assert_eq!((fv(&t, "pt_asset"), fv(&t, "pt_margin")), (json!("LT-0042"), json!(12.5)));
    assert_eq!(t["attachments"].as_array().unwrap().len(), 1);
    assert_eq!(admin.get("/request-forms").await.as_array().unwrap().iter().find(|f| f["id"] == lf.as_str()).unwrap()["used"], 1);

    // --- the portal ticket page: what it shows, and what it never shows -------------------------------------
    admin.put(&format!("/tickets/{tid}/summary"), json!({ "summary": "SUMMARY-SECRET: margin is thin" })).await;
    admin.post(&format!("/tickets/{tid}/events"), json!({ "kind": "note", "body": "NOTE-SECRET internal only" })).await;
    admin.post(&format!("/tickets/{tid}/events"), json!({ "kind": "reply", "body": "**Ordered** it today.", "format": "md" })).await;
    admin.call(Method::PATCH, &format!("/tickets/{tid}"), Some(json!({ "status_id": st("Working") }))).await;
    let v = pia_api.get(&format!("/portal/tickets/{tid}")).await;
    let text = v.to_string();
    for leak in ["SUMMARY-SECRET", "NOTE-SECRET", "Staff margin", "pt_margin", "12.5"] {
        assert!(!text.contains(leak), "{leak} reached the portal: {v}");
    }
    assert!(v["events"].as_array().unwrap().iter().all(|e| ["created", "reply", "message"].contains(&e["kind"].as_str().unwrap())), "no change, rule or note entries: {v}");
    assert_eq!(v["portal_label"], "We're on it");
    let reply = v["events"].as_array().unwrap().iter().find(|e| e["kind"] == "reply").unwrap();
    assert_eq!((reply["format"].as_str(), reply["body"].as_str()), (Some("md"), Some("**Ordered** it today.")));
    let fields: Vec<(String, bool)> = v["fields"].as_array().unwrap().iter().map(|f| (f["name"].as_str().unwrap().to_string(), f["editable"].as_bool().unwrap())).collect();
    assert_eq!(fields, vec![("pt_asset".to_string(), true), ("pt_cost".to_string(), false)], "{v}");
    assert!(pia_api.get("/portal/tickets").await.as_array().unwrap()[0]["portal_label"] == "We're on it");

    // Fields: only the editable one, and its value checked.
    let edited = pia_api.put(&format!("/portal/tickets/{tid}/fields"), json!({ "values": { "pt_asset": "LT-0099" } })).await;
    assert_eq!(edited["fields"][0]["value"], "LT-0099");
    for (name, value) in [("pt_cost", json!("CC-1")), ("pt_margin", json!(1)), ("nope", json!(1))] {
        let (s, v) = pia_api.call(Method::PUT, &format!("/portal/tickets/{tid}/fields"), Some(json!({ "values": { name: value } }))).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{name}: {v}");
    }
    let t = admin.get(&format!("/tickets/{tid}")).await;
    assert_eq!(fv(&t, "pt_asset"), "LT-0099");
    assert!(events_of(&t, "change").iter().any(|e| e["data"]["custom_field"] == "pt_asset" && e["author_contact_id"] == pia.as_str()), "the change is on the timeline");

    // CC: checked, the contact's own address left out, and the staff side sees it.
    let (s, _) = pia_api.call(Method::PUT, &format!("/portal/tickets/{tid}/cc"), Some(json!({ "cc": ["not an address"] }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let cc = pia_api.put(&format!("/portal/tickets/{tid}/cc"), json!({ "cc": ["Boss@Client-A.example", "pia@client-a.example"] })).await;
    assert_eq!(cc["cc"], json!(["boss@client-a.example"]));
    assert_eq!(admin.get(&format!("/tickets/{tid}")).await["cc"], json!(["boss@client-a.example"]));

    // Who sees what: the primary contact sees it, another client's contact doesn't; Pete's own
    // ticket isn't Pia's.
    assert_eq!(pete_api.get(&format!("/portal/tickets/{tid}")).await["id"], tid.as_str());
    let pete_t = admin.post("/tickets", json!({ "subject": "Pete's own", "client_id": a_id, "contact_id": pete, "board_id": pb })).await["id"].as_str().unwrap().to_string();
    for (who, api, id) in [("Pia", &pia_api, &pete_t), ("Olga", &olga_api, &tid)] {
        for (m, path, body) in [
            (Method::GET, format!("/portal/tickets/{id}"), None),
            (Method::PUT, format!("/portal/tickets/{id}/cc"), Some(json!({ "cc": [] }))),
            (Method::PUT, format!("/portal/tickets/{id}/fields"), Some(json!({ "values": { "pt_asset": "x" } }))),
            (Method::POST, format!("/portal/tickets/{id}/reopen"), Some(json!({}))),
            (Method::POST, format!("/portal/tickets/{id}/csat"), Some(json!({ "rating": "good" }))),
        ] {
            let (s, _) = api.call(m.clone(), &path, body).await;
            assert_eq!(s, StatusCode::NOT_FOUND, "{who}: {m} {path}");
        }
    }
    assert!(pia_api.get("/portal/tickets?state=all").await.as_array().unwrap().iter().all(|t| t["id"] != pete_t.as_str()));

    // A portal session never reaches the technician API.
    for path in ["/tickets/dashboard", "/request-forms", "/reports/tickets", &format!("/tickets/{tid}/kb-suggestions"), &format!("/tickets/{tid}")] {
        let (s, _) = pia_api.call(Method::GET, path, None).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{path}");
    }

    // --- approvals: the contact decides in the portal ----------------------------------------------------------
    admin.post(&format!("/tickets/{tid}/approvals"), json!({ "approvers": [{ "kind": "contact", "contact_id": pia }] })).await;
    let mine = pia_api.get("/portal/approvals").await;
    assert_eq!(mine.as_array().unwrap().len(), 1, "{mine}");
    assert_eq!((mine[0]["ticket_id"].as_str(), mine[0]["can_open"].as_bool()), (Some(tid.as_str()), Some(true)));
    assert!(!mine.to_string().contains("NOTE-SECRET"));
    assert_eq!(pia_api.get("/portal/me").await["approvals_pending"], 1);
    assert_eq!(pete_api.get("/portal/approvals").await, json!([]), "only the approver's");
    let aid = mine[0]["id"].as_str().unwrap().to_string();
    let (s, _) = pete_api.call(Method::POST, &format!("/portal/approvals/{aid}"), Some(json!({ "decision": "approve" }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "someone else's approval");
    let (s, _) = olga_api.call(Method::POST, &format!("/portal/approvals/{aid}"), Some(json!({ "decision": "approve" }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = pia_api.call(Method::POST, &format!("/portal/approvals/{aid}"), Some(json!({ "decision": "maybe" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let d = pia_api.post(&format!("/portal/approvals/{aid}"), json!({ "decision": "approve", "comment": "Fine by me" })).await;
    assert_eq!(d["chain"], "approved");
    let (s, _) = pia_api.call(Method::POST, &format!("/portal/approvals/{aid}"), Some(json!({ "decision": "reject" }))).await;
    assert_eq!(s, StatusCode::CONFLICT, "decided once");
    let v = pia_api.get(&format!("/portal/tickets/{tid}")).await;
    assert_eq!((v["approval_state"].as_str(), v["approvals"][0]["state"].as_str()), (Some("approved"), Some("approved")));
    assert!(events_of(&admin.get(&format!("/tickets/{tid}")).await, "approval").iter().any(|e| e["body"].as_str().unwrap().contains("Fine by me")));

    // --- resolved: rate inline, reopen within the window, not once closed -------------------------------------
    let (s, _) = pia_api.call(Method::POST, &format!("/portal/tickets/{tid}/csat"), Some(json!({ "rating": "good" }))).await;
    assert_eq!(s, StatusCode::CONFLICT, "not resolved yet");
    admin.call(Method::PATCH, &format!("/tickets/{tid}"), Some(json!({ "status_id": st("Fixed") }))).await;
    let v = pia_api.get(&format!("/portal/tickets/{tid}")).await;
    assert_eq!((v["can_reopen"].as_bool(), v["can_rate"].as_bool()), (Some(true), Some(desk_before["csat_enabled"].as_bool().unwrap())), "{v}");
    admin.put("/settings/service-desk", json!({ "portal_board_id": desk_before["portal_board_id"], "portal_welcome": desk_before["portal_welcome"], "csat_enabled": true, "tray_board_id": desk_before["tray_board_id"] })).await;
    assert_eq!(pia_api.get(&format!("/portal/tickets/{tid}")).await["can_rate"], true);
    let (s, _) = pia_api.call(Method::POST, &format!("/portal/tickets/{tid}/csat"), Some(json!({ "rating": "meh" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    pia_api.post(&format!("/portal/tickets/{tid}/csat"), json!({ "rating": "good", "comment": "Quick, thanks" })).await;
    let rating: Option<String> = sqlx::query_scalar("SELECT rating FROM csat_surveys WHERE ticket_id = $1::uuid").bind(&tid).fetch_one(db).await.unwrap();
    assert_eq!(rating.as_deref(), Some("good"));
    assert_eq!(pia_api.get(&format!("/portal/tickets/{tid}")).await["csat"]["comment"], "Quick, thanks");
    let csat = events_of(&admin.get(&format!("/tickets/{tid}")).await, "csat");
    assert!(csat.len() == 1 && csat[0]["public"] == false, "{csat:?}");
    pia_api.post(&format!("/portal/tickets/{tid}/reopen"), json!({ "reason": "It won't boot" })).await;
    let t = admin.get(&format!("/tickets/{tid}")).await;
    assert_eq!((t["status_category"].as_str(), t["reopens"].as_i64()), (Some("open"), Some(1)), "reopened");
    assert!(events_of(&t, "message").iter().any(|e| e["body"] == "Reopened: It won't boot" && e["public"] == true));
    let (s, _) = pia_api.call(Method::POST, &format!("/portal/tickets/{tid}/reopen"), Some(json!({}))).await;
    assert_eq!(s, StatusCode::CONFLICT, "only a resolved request");
    admin.call(Method::PATCH, &format!("/tickets/{tid}"), Some(json!({ "status_id": st("Closed") }))).await;
    let v = pia_api.get(&format!("/portal/tickets/{tid}")).await;
    assert_eq!((v["can_reopen"].as_bool(), v["can_edit_cc"].as_bool(), v["fields"][0]["editable"].as_bool()), (Some(false), Some(false), Some(false)));
    let (s, _) = pia_api.call(Method::PUT, &format!("/portal/tickets/{tid}/cc"), Some(json!({ "cc": [] }))).await;
    assert_eq!(s, StatusCode::CONFLICT, "closed");

    // --- knowledge: suggestions for the client and for the ticket, usage counts ---------------------------------
    let guide = admin.post("/kb", json!({ "title": "Laptop setup guide", "body": "Unbox the laptop and sign in.", "category": "Hardware", "public": true })).await;
    let internal = admin.post("/kb", json!({ "title": "Laptop imaging internals", "body": "Staff only laptop notes.", "category": "Runbooks" })).await;
    let b_art = admin.post("/kb", json!({ "title": "Laptop policy for B", "body": "B laptop.", "public": true, "client_id": b_id })).await;
    let gid = guide["id"].as_str().unwrap().to_string();
    let sug = pia_api.get("/portal/kb/suggest?q=my%20new%20laptops%20won%27t%20start").await;
    let titles: Vec<&str> = sug.as_array().unwrap().iter().filter_map(|a| a["title"].as_str()).collect();
    assert_eq!(titles, vec!["Laptop setup guide"], "public and the client's only: {sug}");
    assert_eq!(pia_api.get("/portal/kb/suggest?q=the%20and").await, json!([]));
    pia_api.post(&format!("/portal/kb/{gid}/opened"), json!({})).await;
    pia_api.post(&format!("/portal/kb/{gid}/opened"), json!({})).await;
    let (s, _) = pia_api.call(Method::POST, &format!("/portal/kb/{}/opened", internal["id"].as_str().unwrap()), Some(json!({}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "an internal article");
    let lt = admin.post("/tickets", json!({ "subject": "Laptop screen flickers", "client_id": a_id, "board_id": pb })).await["id"].as_str().unwrap().to_string();
    let ks = admin.get(&format!("/tickets/{lt}/kb-suggestions")).await;
    let ktitles: Vec<&str> = ks.as_array().unwrap().iter().filter_map(|a| a["title"].as_str()).collect();
    assert!(ktitles.contains(&"Laptop setup guide") && ktitles.contains(&"Laptop imaging internals") && !ktitles.contains(&"Laptop policy for B"), "{ks}");
    admin.post(&format!("/tickets/{lt}/kb-uses"), json!({ "article_id": gid, "kind": "link" })).await;
    admin.post(&format!("/tickets/{lt}/kb-uses"), json!({ "article_id": gid, "kind": "link" })).await;
    admin.post(&format!("/tickets/{tid}/kb-uses"), json!({ "article_id": gid, "kind": "content" })).await;
    let (s, _) = call(Method::POST, format!("/tickets/{lt}/kb-uses"), Some(json!({ "article_id": b_art["id"], "kind": "link" }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "another client's article on this client's ticket");
    let art = admin.get(&format!("/kb/{gid}")).await;
    assert_eq!((art["uses"].as_i64(), art["suggested"].as_i64()), (Some(2), Some(1)), "two tickets; one opening a day: {art}");
    assert_eq!(admin.get(&format!("/tickets/{lt}/kb-suggestions")).await.as_array().unwrap().iter().find(|a| a["id"] == gid.as_str()).unwrap()["used_here"], true);

    // --- the dashboard: scoped, counted --------------------------------------------------------------------------
    admin.post("/tickets", json!({ "subject": "Waiting one", "client_id": a_id, "board_id": pb })).await;
    let dash = admin.get(&format!("/tickets/dashboard?client_id={a_id}&days=7&tz=Europe/London")).await;
    assert_eq!(dash["daily"].as_array().unwrap().len(), 7);
    assert!(dash["open"].as_i64().unwrap() >= 3 && dash["unassigned"].as_i64().unwrap() >= 1, "{dash}");
    let ours = dash["by_board"].as_array().unwrap().iter().find(|b| b["id"] == pb.as_str()).cloned().expect("our board");
    assert_eq!(ours["open"], 3, "{ours}");
    let today = dash["daily"].as_array().unwrap().last().unwrap().clone();
    assert!(today["opened"].as_i64().unwrap() >= 4 && today["resolved"].as_i64().unwrap() >= 1, "{today}");
    let (s, _) = call(Method::GET, "/tickets/dashboard?days=3".into(), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = call(Method::GET, "/tickets/dashboard?tz=Mars/Base".into(), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    admin.post("/users", json!({ "email": "t5-scoped@e2e.test", "name": "T5 Scoped", "password": "t5-scoped-password", "role": "technician", "all_clients": false, "client_ids": [b_id] })).await;
    let scoped = Api::new(url);
    scoped.post("/auth/login", json!({ "email": "t5-scoped@e2e.test", "password": "t5-scoped-password" })).await;
    let sd = scoped.get("/tickets/dashboard").await;
    assert!(sd["by_board"].as_array().unwrap().iter().all(|b| b["id"] != pb.as_str()), "client A's board isn't counted for a client B technician: {sd}");
    let (s, _) = scoped.call(Method::GET, &format!("/tickets/dashboard?client_id={a_id}"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "another client");
    let (s, _) = scoped.call(Method::GET, &format!("/tickets/{lt}/kb-suggestions"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // --- the ticket analysis report: JSON, CSV, PDF, scheduled -----------------------------------------------------
    let r = admin.get(&format!("/reports/tickets?client_id={a_id}")).await;
    assert!(r["opened"].as_i64().unwrap() >= 4, "{r}");
    assert!(r["reopen"]["reopened"].as_i64().unwrap() >= 1 && r["resolved"].as_i64().unwrap() >= 1, "{r}");
    assert!(r["by_type"].as_array().unwrap().iter().any(|x| x["name"] == "Incident"), "{r}");
    assert!(r["ageing"].as_array().unwrap().iter().any(|x| x["name"] == "Portal desk" && x["open"] == 3), "{r}");
    assert!(r["first_response_mins"]["p50"].is_number(), "{r}");
    let sr = scoped.get("/reports/tickets").await;
    assert!(sr["ageing"].as_array().unwrap().iter().all(|x| x["name"] != "Portal desk"), "scoped: {sr}");
    let (s, _) = scoped.call(Method::GET, &format!("/reports/tickets?client_id={a_id}"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "another client");
    let res = admin.http.get(format!("{}/reports/tickets?client_id={a_id}&format=csv&table=categories", admin.base)).send().await.unwrap();
    assert_eq!(res.headers()["content-type"], "text/csv; charset=utf-8");
    let csv = res.text().await.unwrap();
    assert!(csv.trim_start_matches('\u{feff}').starts_with("Category,Opened,Resolved"), "{csv}");
    let res = admin.http.get(format!("{}/reports/tickets?format=csv&table=nope", admin.base)).send().await.unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let res = admin.http.get(format!("{}/reports/tickets?format=pdf", admin.base)).send().await.unwrap();
    assert_eq!(res.headers()["content-type"], "application/pdf");
    assert!(res.bytes().await.unwrap().starts_with(b"%PDF"));
    let (s, v) = call(
        Method::POST,
        "/report-schedules".into(),
        Some(json!({ "name": "T5 tickets", "report": "tickets", "client_id": a_id, "cron": "0 7 1 * *", "contact_ids": [pia] })),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "staff figures never go to contacts: {v}");
    let sched = admin.post("/report-schedules", json!({ "name": "T5 tickets", "report": "tickets", "cron": "0 7 1 * *", "extra_emails": ["ops@e2e.test"] })).await;
    let run = admin.post(&format!("/report-schedules/{}/run", sched["id"].as_str().unwrap()), json!({})).await;
    // Rendered with the owner's access and kept (sending needs a mail server, which this section doesn't set up).
    assert!(run["stored"] == true && run["bytes"].as_i64().unwrap() > 1000, "{run}");
    call(Method::DELETE, format!("/report-schedules/{}", sched["id"].as_str().unwrap()), None).await;

    // --- leave things as they were -----------------------------------------------------------------------------------
    for f in [&lf, &only_b, &hidden] {
        call(Method::DELETE, format!("/request-forms/{f}"), None).await;
    }
    for f in [&asset, &cost, &secret] {
        call(Method::DELETE, format!("/custom-fields/{f}"), None).await;
    }
    for a in [&guide, &internal, &b_art] {
        call(Method::DELETE, format!("/kb/{}", a["id"].as_str().unwrap()), None).await;
    }
    admin
        .put(
            "/settings/service-desk",
            json!({ "portal_board_id": desk_before["portal_board_id"], "portal_welcome": desk_before["portal_welcome"],
                    "csat_enabled": desk_before["csat_enabled"], "tray_board_id": desk_before["tray_board_id"] }),
        )
        .await;
    assert_eq!(pia_api.get("/portal/catalog").await, json!([]));
}
