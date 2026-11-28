// Included by e2e.rs (`include!`): the ticketing core (docs/design/ticketing-revamp.md, T0).
// Works on its own board ("Core") so the other service desk sections see the defaults.

/// `PATCH` through the dashboard API, returning the status and body.
async fn core_patch(api: &Api, path: &str, body: Value) -> (StatusCode, Value) {
    api.call(reqwest::Method::PATCH, path, Some(body)).await
}

/// Categories, type and category defaults, per-status behaviour (default status, SLA pause,
/// required resolution and time), parent and child tickets with cascade and replies to the
/// children, follow-up snoozing and its sweeper, resources and followers, CC (set and merged
/// from inbound mail), reopens, `desk.manage`, the API v1 document and the webhook payload.
async fn ticketing_core(url: &str, admin: &Api, db: &sqlx::PgPool, a_id: &str, b_id: &str) {
    let http = reqwest::Client::new();
    let (smtp_port, mail) = smtp_sink().await;
    admin
        .call(
            reqwest::Method::PUT,
            "/settings/smtp",
            Some(json!({ "host": "127.0.0.1", "port": smtp_port, "security": "none", "from": "Help Desk <help@msp.example>" })),
        )
        .await;

    // --- the upgrade's seeds: the built-in boards start in New and pause like before ------------
    let meta = admin.get("/tickets/meta").await;
    assert!(meta["categories"].is_array() && meta["tags"].is_array(), "{meta}");
    for b in meta["boards"].as_array().unwrap() {
        for s in b["statuses"].as_array().unwrap() {
            let cat = s["category"].as_str().unwrap();
            assert_eq!(s["sla_pause"], matches!(cat, "waiting_client" | "resolved" | "closed"), "seeded from the category: {s}");
        }
        let defaults: Vec<&Value> = b["statuses"].as_array().unwrap().iter().filter(|s| s["is_default"] == true).collect();
        assert_eq!(defaults.len(), 1, "one default per board: {b}");
        assert_eq!(defaults[0]["category"], "new");
    }

    // --- a board with per-status behaviour ---------------------------------------------------
    let board = admin
        .post(
            "/boards",
            json!({ "name": "Core", "statuses": [
                { "name": "Triage", "category": "new" },
                { "name": "Ready", "category": "new", "is_default": true },
                { "name": "Working", "category": "open" },
                { "name": "On hold", "category": "open", "sla_pause": true, "portal_label": "Paused" },
                { "name": "Waiting", "category": "waiting_client" },
                { "name": "Fixed", "category": "resolved", "require_resolution": true },
                { "name": "Done", "category": "closed", "require_time": true }
            ], "waiting_remind_days": 3, "waiting_reminders": 2, "auto_close_days": 5 }),
        )
        .await;
    let core = board["id"].as_str().unwrap().to_string();
    let (s, v) = admin
        .call(reqwest::Method::POST, "/boards", Some(json!({ "name": "Two defaults", "statuses": [
            { "name": "A", "category": "new", "is_default": true }, { "name": "B", "category": "new", "is_default": true },
            { "name": "R", "category": "resolved" }, { "name": "C", "category": "closed" }] })))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    let other = admin
        .post("/boards", json!({ "name": "Core projects", "statuses": [{ "name": "New", "category": "new" }, { "name": "Resolved", "category": "resolved" }, { "name": "Closed", "category": "closed" }] }))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let boards = admin.get("/boards").await;
    let core_board = boards.as_array().unwrap().iter().find(|b| b["id"] == core.as_str()).unwrap().clone();
    assert_eq!((core_board["waiting_remind_days"].as_i64(), core_board["auto_close_days"].as_i64()), (Some(3), Some(5)), "{core_board}");
    let st = |name: &str| core_board["statuses"].as_array().unwrap().iter().find(|s| s["name"] == name).unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(core_board["statuses"].as_array().unwrap().iter().find(|s| s["name"] == "On hold").unwrap()["portal_label"], "Paused");
    // Saving the board again without the options keeps them.
    let statuses: Vec<Value> = core_board["statuses"].as_array().unwrap().iter().map(|s| json!({ "id": s["id"], "name": s["name"], "category": s["category"] })).collect();
    admin.put(&format!("/boards/{core}"), json!({ "name": "Core", "statuses": statuses })).await;
    let again = admin.get("/boards").await.as_array().unwrap().iter().find(|b| b["id"] == core.as_str()).unwrap().clone();
    assert_eq!(again["statuses"], core_board["statuses"], "options kept when left out");
    assert_eq!(again["auto_close_days"], 5);

    // --- categories: a three-level tree, limited to boards, with defaults ---------------------------
    let (s, v) = admin
        .call(reqwest::Method::PUT, "/ticket-categories", Some(json!({ "categories": [
            { "key": "a", "name": "A" }, { "key": "b", "parent": "a", "name": "B" }, { "key": "c", "parent": "b", "name": "C" }, { "key": "d", "parent": "c", "name": "D" }] })))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "three levels at most: {v}");
    let teams = admin.get("/teams").await;
    let team = match teams.as_array().unwrap().first() {
        Some(t) => t["id"].clone(),
        None => admin.post("/teams", json!({ "name": "Core team", "member_ids": [] })).await["id"].clone(),
    };
    let cats = admin
        .put(
            "/ticket-categories",
            json!({ "categories": [
                { "key": "hw", "name": "Hardware", "board_ids": [core] },
                { "key": "printer", "parent": "hw", "name": "Printer" },
                { "key": "toner", "parent": "printer", "name": "Toner", "default_priority": 2, "default_team_id": team },
                { "key": "sw", "name": "Software" },
                { "key": "old", "name": "Old stuff", "archived": true }
            ] }),
        )
        .await;
    let cat = |name: &str| cats.as_array().unwrap().iter().find(|c| c["name"] == name).unwrap()["id"].as_str().unwrap().to_string();
    let toner = cat("Toner");
    assert_eq!(cats.as_array().unwrap().iter().find(|c| c["name"] == "Toner").unwrap()["depth"], 3);
    assert_eq!(admin.get("/tickets/meta").await["categories"].as_array().unwrap().len(), 5);

    // Type defaults: board and priority for what the caller leaves out.
    let types = admin.get("/tickets/meta").await["types"].clone();
    let mut list: Vec<Value> = types.as_array().unwrap().iter().map(|t| json!({ "id": t["id"], "name": t["name"] })).collect();
    let request = types.as_array().unwrap().iter().find(|t| t["name"] == "Service request").unwrap()["id"].as_str().unwrap().to_string();
    for t in list.iter_mut() {
        if t["id"] == request.as_str() {
            t["default_board_id"] = json!(core);
            t["default_priority"] = json!(4);
            t["description"] = json!("Something new, not something broken.");
        }
    }
    admin.put("/ticket-types", json!({ "types": list })).await;
    let ty = admin.get("/tickets/meta").await["types"].as_array().unwrap().iter().find(|t| t["id"] == request.as_str()).unwrap().clone();
    assert_eq!((ty["default_priority"].as_i64(), ty["default_board_id"].as_str(), ty["portal_visible"].as_bool()), (Some(4), Some(core.as_str()), Some(true)), "{ty}");
    let t = admin.post("/tickets", json!({ "subject": "Need a new monitor", "client_id": a_id, "type_id": request })).await;
    assert_eq!((t["board_id"].as_str(), t["priority"].as_i64(), t["status_name"].as_str()), (Some(core.as_str()), Some(4), Some("Ready")), "type defaults, the default status: {t}");

    // A category's defaults win over the type's; given values win over both.
    let t = admin.post("/tickets", json!({ "subject": "Toner low", "client_id": a_id, "board_id": core, "type_id": request, "category_id": toner })).await;
    assert_eq!((t["priority"].as_i64(), t["team_id"].clone(), t["category_name"].as_str()), (Some(2), team.clone(), Some("Hardware › Printer › Toner")), "{t}");
    let t = admin.post("/tickets", json!({ "subject": "Toner gone", "client_id": a_id, "board_id": core, "category_id": toner, "priority": 1 })).await;
    assert_eq!(t["priority"], 1);
    let (s, v) = admin.call(reqwest::Method::POST, "/tickets", Some(json!({ "subject": "x", "client_id": a_id, "board_id": other, "category_id": toner }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "Hardware is only for the Core board: {v}");
    let (s, _) = admin.call(reqwest::Method::POST, "/tickets", Some(json!({ "subject": "x", "client_id": a_id, "category_id": cat("Old stuff") }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "archived");
    // Moving to a board where the category isn't used clears it, on the timeline.
    let moved = t["id"].as_str().unwrap().to_string();
    let (s, v) = core_patch(admin, &format!("/tickets/{moved}"), json!({ "board_id": other })).await;
    assert!(s.is_success(), "{v}");
    assert!(v["category_id"].is_null(), "{v}");
    let d = admin.get(&format!("/tickets/{moved}")).await;
    assert!(events_of(&d, "change").iter().any(|e| e["data"]["field"] == "category" && e["data"]["to"].is_null()), "{d}");
    let hits = admin.get(&format!("/tickets?view=all&category_id={}", cat("Hardware"))).await;
    assert!(hits["total"].as_i64().unwrap() >= 1 && hits["items"].as_array().unwrap().iter().all(|t| t["category_name"].as_str().unwrap().starts_with("Hardware")), "{hits}");

    // --- the new fields on create and update ---------------------------------------------------------
    let contract = admin
        .post("/contracts", json!({ "client_id": a_id, "name": "Core support", "kind": "time_materials", "start_date": "2026-01-01" }))
        .await;
    let t = admin
        .post(
            "/tickets",
            json!({ "subject": "Quarterly patching window", "client_id": a_id, "board_id": core, "due_at": "2030-01-01T09:00:00Z",
                    "estimated_minutes": 90, "contract_id": contract["id"], "billing": "no_charge", "cc": ["Boss@Client-A.example"] }),
        )
        .await;
    let fid = t["id"].as_str().unwrap().to_string();
    assert_eq!(
        (t["due_at"].as_str(), t["estimated_minutes"].as_i64(), t["contract_name"].as_str(), t["billing"].as_str(), t["cc"].clone()),
        (Some("2030-01-01T09:00:00Z"), Some(90), Some("Core support"), Some("no_charge"), json!(["boss@client-a.example"])),
        "{t}"
    );
    for (body, why) in [
        (json!({ "billing": "free" }), "billing"),
        (json!({ "cc": ["not an address"] }), "cc"),
        (json!({ "estimated_minutes": -1 }), "estimate"),
        (json!({ "cc": (0..21).map(|i| format!("u{i}@client-a.example")).collect::<Vec<_>>() }), "21 cc"),
    ] {
        let (s, v) = core_patch(admin, &format!("/tickets/{fid}"), body).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{why}: {v}");
    }
    let other_contract = admin
        .post("/contracts", json!({ "client_id": b_id, "name": "B support", "kind": "time_materials", "start_date": "2026-01-01" }))
        .await;
    let (s, _) = core_patch(admin, &format!("/tickets/{fid}"), json!({ "contract_id": other_contract["id"] })).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "another client's contract");
    let (s, v) = core_patch(admin, &format!("/tickets/{fid}"), json!({ "due_at": null, "estimated_minutes": 30, "billing": "billable", "cc": [] })).await;
    assert!(s.is_success(), "{v}");
    assert_eq!((v["due_at"].clone(), v["estimated_minutes"].as_i64(), v["billing"].as_str(), v["cc"].clone()), (Value::Null, Some(30), Some("billable"), json!([])));
    let d = admin.get(&format!("/tickets/{fid}")).await;
    let fields: Vec<String> = events_of(&d, "change").iter().filter_map(|e| e["data"]["field"].as_str().map(str::to_string)).collect();
    for f in ["due", "estimate", "billing", "cc"] {
        assert!(fields.iter().any(|x| x == f), "{f} recorded: {fields:?}");
    }
    assert_eq!(d["contracts"].as_array().unwrap().len(), 1, "the client's contracts only: {}", d["contracts"]);

    // --- SLA pause per status, and reopens ---------------------------------------------------------
    let (s, v) = core_patch(admin, &format!("/tickets/{fid}"), json!({ "status_id": st("On hold") })).await;
    assert!(s.is_success() && v["sla_paused"] == true, "On hold pauses the clock: {v}");
    let (_, v) = core_patch(admin, &format!("/tickets/{fid}"), json!({ "status_id": st("Working") })).await;
    assert_eq!(v["sla_paused"], false);
    let (_, v) = core_patch(admin, &format!("/tickets/{fid}"), json!({ "status_id": st("Waiting") })).await;
    assert_eq!(v["sla_paused"], true, "the seeded waiting status pauses");
    let waiting_since: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("SELECT waiting_since FROM tickets WHERE id = $1::uuid").bind(&fid).fetch_one(db).await.unwrap();
    assert!(waiting_since.is_some(), "waiting since is kept");

    // --- required resolution and time ---------------------------------------------------------------------
    let (s, v) = core_patch(admin, &format!("/tickets/{fid}"), json!({ "status_id": st("Fixed") })).await;
    assert_eq!((s, v["field"].as_str()), (StatusCode::BAD_REQUEST, Some("resolution")), "{v}");
    let r = admin.post(&format!("/tickets/{fid}/events"), json!({ "kind": "resolution", "body": "Patched in the quokka window.", "status_id": st("Fixed") })).await;
    assert!(r["id"].is_number(), "{r}");
    let d = admin.get(&format!("/tickets/{fid}")).await;
    assert_eq!((d["status_name"].as_str(), d["resolution"].as_str()), (Some("Fixed"), Some("Patched in the quokka window.")), "{d}");
    assert!(events_of(&d, "resolution")[0]["public"] == true);
    assert_eq!(admin.get("/tickets?view=all&q=quokka").await["items"][0]["id"], fid.as_str(), "the resolution is searchable");
    let (s, v) = core_patch(admin, &format!("/tickets/{fid}"), json!({ "status_id": st("Done") })).await;
    assert_eq!((s, v["field"].as_str()), (StatusCode::BAD_REQUEST, Some("time")), "{v}");
    let (_, v) = core_patch(admin, &format!("/tickets/{fid}"), json!({ "status_id": st("Working") })).await;
    assert_eq!(v["reopens"], 1, "done → not done counts a reopen: {v}");
    // Bulk moves are held to it too.
    let (s, v) = admin.call(reqwest::Method::POST, "/tickets/bulk", Some(json!({ "ids": [fid], "status_category": "closed" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");

    // --- parent and child ----------------------------------------------------------------------------------
    let ann = admin.post("/contacts", json!({ "client_id": a_id, "name": "Core Contact", "email": "core-contact@client-a.example" })).await;
    let parent = admin.post("/tickets", json!({ "subject": "Office move", "client_id": a_id, "board_id": core })).await["id"].as_str().unwrap().to_string();
    let child = |subject: &'static str| {
        let (api, parent, core, a_id, ann) = (admin, parent.clone(), core.clone(), a_id.to_string(), ann["id"].clone());
        async move {
            api.post("/tickets", json!({ "subject": subject, "client_id": a_id, "board_id": core, "parent_id": parent, "contact_id": ann }))
                .await["id"]
                .as_str()
                .unwrap()
                .to_string()
        }
    };
    let c1 = child("Move the printers").await;
    let c2 = child("Move the switch").await;
    let (s, v) = admin.call(reqwest::Method::POST, "/tickets", Some(json!({ "subject": "x", "client_id": a_id, "parent_id": c1 }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "one level: {v}");
    let (s, v) = core_patch(admin, &format!("/tickets/{parent}"), json!({ "parent_id": fid })).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "a parent can't become a child: {v}");
    let (s, _) = admin.call(reqwest::Method::POST, "/tickets", Some(json!({ "subject": "x", "client_id": b_id, "parent_id": parent }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "same client");
    let d = admin.get(&format!("/tickets/{parent}")).await;
    assert_eq!((d["child_count"].as_i64(), d["open_children"].as_i64(), d["children"].as_array().unwrap().len()), (Some(2), Some(2), 2), "{d}");
    assert_eq!(admin.get(&format!("/tickets?view=all&parent_id={parent}")).await["total"], 2);
    // A reply to the children reaches each child's contact.
    let r = admin.post(&format!("/tickets/{parent}/events"), json!({ "kind": "reply", "body": "The movers come on Friday.", "to_children": true })).await;
    assert_eq!(r["children"], 2, "{r}");
    let c = admin.get(&format!("/tickets/{c1}")).await;
    assert_eq!(events_of(&c, "reply")[0]["data"]["from_parent"], parent.as_str(), "{c}");
    wait_mail(&mail, "the copied reply", |to, data| to == ["core-contact@client-a.example"] && data.contains("movers")).await;
    // Resolving the parent with cascade takes the open children along, with its resolution.
    admin.post(&format!("/tickets/{parent}/events"), json!({ "kind": "resolution", "body": "Everything moved." })).await;
    let (s, v) = core_patch(admin, &format!("/tickets/{parent}"), json!({ "status_id": st("Fixed"), "cascade": true })).await;
    assert!(s.is_success(), "{v}");
    for c in [&c1, &c2] {
        let d = admin.get(&format!("/tickets/{c}")).await;
        assert_eq!((d["status_category"].as_str(), d["resolution"].as_str()), (Some("resolved"), Some("Everything moved.")), "{d}");
    }
    assert_eq!(admin.get(&format!("/tickets/{parent}")).await["open_children"], 0);
    // Merging a parent moves its children to the surviving ticket.
    let keep = admin.post("/tickets", json!({ "subject": "Office move (dup)", "client_id": a_id, "board_id": core })).await["id"].as_str().unwrap().to_string();
    admin.post(&format!("/tickets/{parent}/merge"), json!({ "into": keep })).await;
    assert_eq!(admin.get(&format!("/tickets/{c1}")).await["parent_id"], keep.as_str(), "children follow the merge");

    // --- resources, followers, "mine" -------------------------------------------------------------------------
    admin
        .post("/users", json!({ "email": "core-tech@e2e.test", "name": "Core Tech", "password": "core-tech-password", "role": "technician", "all_clients": true }))
        .await;
    let users = admin.get("/users").await;
    let uid = |email: &str| users.as_array().unwrap().iter().find(|u| u["email"] == email).unwrap()["id"].as_str().unwrap().to_string();
    let (core_tech, admin_id) = (uid("core-tech@e2e.test"), uid("admin@e2e.test"));
    let tech = Api::new(url);
    tech.post("/auth/login", json!({ "email": "core-tech@e2e.test", "password": "core-tech-password" })).await;
    let mine_before = tech.get("/tickets/summary").await["mine"].as_i64().unwrap();
    let rows = admin.put(&format!("/tickets/{fid}/assignees"), json!({ "user_ids": [core_tech] })).await;
    assert_eq!(rows[0]["name"], "Core Tech", "{rows}");
    assert_eq!(tech.get("/tickets/summary").await["mine"].as_i64().unwrap(), mine_before + 1, "mine: owner or resource");
    assert!(tech.get("/tickets?view=mine").await["items"].as_array().unwrap().iter().any(|t| t["id"] == fid.as_str()));
    let (s, _) = admin.call(reqwest::Method::PUT, &format!("/tickets/{fid}/assignees"), Some(json!({ "user_ids": [uuid::Uuid::new_v4()] }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "an unknown user");
    let (_, v) = core_patch(admin, &format!("/tickets/{fid}"), json!({ "assignee_id": core_tech })).await;
    assert_eq!(v["resources"], json!([]), "the owner isn't also a resource: {v}");
    tech.post(&format!("/tickets/{fid}/follow"), json!({})).await;
    assert_eq!(tech.get(&format!("/tickets/{fid}")).await["following"], true);
    assert!(tech.get("/tickets?view=following").await["items"].as_array().unwrap().iter().any(|t| t["id"] == fid.as_str()));
    tech.call(reqwest::Method::DELETE, &format!("/tickets/{fid}/follow"), None).await;
    assert_eq!(tech.get(&format!("/tickets/{fid}")).await["following"], false);
    admin.post(&format!("/tickets/{fid}/events"), json!({ "kind": "note", "body": "Looking." })).await;
    let d = admin.get(&format!("/tickets/{fid}")).await;
    assert!(d["followers"].as_array().unwrap().iter().any(|f| f["id"] == admin_id.as_str()), "writing makes you a follower: {}", d["followers"]);
    admin.put(&format!("/tickets/{fid}/followers"), json!({ "user_ids": [] })).await;
    assert_eq!(admin.get(&format!("/tickets/{fid}")).await["followers"], json!([]));

    // --- follow-up: snoozed tickets leave the open views until the sweeper wakes them ---------------------
    let soon = (chrono::Utc::now() + chrono::Duration::seconds(6)).to_rfc3339();
    let (s, v) = core_patch(admin, &format!("/tickets/{fid}"), json!({ "follow_up_at": soon })).await;
    assert!(s.is_success() && v["snoozed"] == true, "{v}");
    let open = |q: &'static str| {
        let (api, fid) = (admin, fid.clone());
        async move { api.get(&format!("/tickets?{q}&limit=200")).await["items"].as_array().unwrap().iter().any(|t| t["id"] == fid.as_str()) }
    };
    assert!(!open("view=open").await, "hidden from Open");
    assert!(open("view=open&snoozed=1").await && open("view=snoozed").await);
    assert!(admin.get("/tickets/summary").await["snoozed"].as_i64().unwrap() >= 1);
    let (api, f) = (admin, fid.as_str());
    let d = eventually(60, "the follow-up to come due", move || async move {
        let d = api.get(&format!("/tickets/{f}")).await;
        d["follow_up_at"].is_null().then_some(d)
    })
    .await;
    assert_eq!(events_of(&d, "reminder")[0]["data"]["reason"], "follow_up", "{d}");
    assert!(open("view=open").await, "back in Open");

    // --- CC from inbound mail, and a client message wakes a snoozed ticket ---------------------------------
    let mb = admin.post("/mailboxes", json!({ "name": "Core", "address": "core@msp.example", "kind": "webhook", "board_id": core })).await;
    let hook = mb["webhook_url"].as_str().unwrap().to_string();
    let n: i64 = admin.get(&format!("/tickets/{c2}")).await["number"].as_i64().unwrap();
    core_patch(admin, &format!("/tickets/{c2}"), json!({ "follow_up_at": "2031-01-01T00:00:00Z" })).await;
    let raw = format!(
        "From: Core Contact <core-contact@client-a.example>\r\nTo: core@msp.example\r\nCc: Carol <carol@client-a.example>, core@msp.example, Help <help@msp.example>, core-contact@client-a.example\r\n\
         Subject: Re: Move the switch [T-{n}]\r\nMessage-ID: <core-cc-1@client-a.example>\r\n\r\nOne more thing.\r\n"
    );
    let v = inbound(&http, &hook, raw).await;
    assert_eq!(v["result"], "threaded", "{v}");
    let d = admin.get(&format!("/tickets/{c2}")).await;
    assert_eq!(d["cc"], json!(["carol@client-a.example"]), "Cc merged without our mailboxes or the contact: {d}");
    assert!(d["follow_up_at"].is_null(), "the client wrote: awake again");
    assert_eq!(d["status_category"], "open", "and reopened");
    assert!(d["reopens"].as_i64().unwrap() >= 1);

    // --- desk.manage: settings for a technician who holds it ---------------------------------------------------
    let (s, _) = tech.call(reqwest::Method::PUT, "/ticket-categories", Some(json!({ "categories": [] }))).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = tech.call(reqwest::Method::POST, "/boards", Some(json!({ "name": "Nope", "statuses": [] }))).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, v) = admin
        .call(reqwest::Method::PUT, &format!("/users/{core_tech}/permissions"), Some(json!({ "permissions": ["desk.manage", "security.read"] })))
        .await;
    assert!(s.is_success(), "{v}");
    assert!(tech.get("/auth/me").await["permissions"].as_array().unwrap().iter().any(|p| p == "desk.manage"));
    let cats = tech.put("/ticket-categories", json!({ "categories": [
        { "id": toner, "key": toner, "name": "Toner and drums", "default_priority": 2 }, { "key": "net", "name": "Network" }] })).await;
    assert_eq!(cats.as_array().unwrap().len(), 2, "moved to the top, the rest deleted: {cats}");
    let t = admin.get(&format!("/tickets/{}", moved)).await;
    assert!(t["category_id"].is_null());
    assert!(!tech.get("/mailboxes").await.as_array().unwrap().is_empty(), "mailboxes too");

    // --- API v1 and webhooks carry the new fields ----------------------------------------------------------------
    let doc: Value = http.get(format!("{url}/api/v1/openapi.json")).send().await.unwrap().json().await.unwrap();
    for p in ["/tickets/{id}/assignees", "/tickets/{id}/followers", "/tickets/{id}/follow", "/ticket-categories"] {
        assert!(doc["paths"][p].is_object(), "{p} in the API document");
    }
    assert!(doc["components"]["schemas"]["Ticket"]["properties"]["resolution"].is_object());
    let hook_sub = admin
        .post("/webhooks", json!({ "name": "Core hook", "url": "https://hooks.example.com/core", "events": ["ticket.updated"], "client_id": a_id }))
        .await;
    core_patch(admin, &format!("/tickets/{fid}"), json!({ "estimated_minutes": 45 })).await;
    let payload: Value = sqlx::query_scalar("SELECT payload FROM webhook_deliveries WHERE subscription_id = $1::uuid ORDER BY id DESC LIMIT 1")
        .bind(hook_sub["webhook"]["id"].as_str().unwrap())
        .fetch_one(db)
        .await
        .unwrap();
    assert_eq!((payload["ticket"]["estimated_minutes"].as_i64(), payload["ticket"]["billing"].as_str()), (Some(45), Some("billable")), "{payload}");
    assert!(payload["ticket"]["resources"].is_array() && payload["ticket"]["cc"].is_array(), "{payload}");
    admin.call(reqwest::Method::DELETE, &format!("/webhooks/{}", hook_sub["webhook"]["id"].as_str().unwrap()), None).await;
    admin.call(reqwest::Method::DELETE, &format!("/mailboxes/{}", mb["id"].as_str().unwrap()), None).await;
    // Later sections see the types as they were.
    let list: Vec<Value> = types.as_array().unwrap().iter().map(|t| json!({ "id": t["id"], "name": t["name"], "default_board_id": null, "default_priority": null, "description": "" })).collect();
    admin.put("/ticket-types", json!({ "types": list })).await;
    // The billing section counts on client A's own contracts only.
    for c in [&contract, &other_contract] {
        let (s, v) = admin.call(reqwest::Method::DELETE, &format!("/contracts/{}", c["id"].as_str().unwrap()), None).await;
        assert!(s.is_success(), "removing the test contract: {v}");
    }
    println!("ticketing core: ok");
}
