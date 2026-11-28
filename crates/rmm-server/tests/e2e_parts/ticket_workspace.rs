// Included by e2e.rs (`include!`): the ticket workspace (docs/design/ticketing-revamp.md, T4).
// Works on its own board ("Workspace") and removes the custom fields it adds, so later sections
// that open tickets aren't held to them.

/// Ticket custom fields (scope, required on create and on resolve, values on the timeline, in
/// `/tickets/meta`), ticket links, presence, client alert notes, the internal summary, pinned
/// entries, tags, duplicates, the contact's context and devices, a logged call, a template's
/// checklist with owners and due dates, and turning a ticket into an article or a project task.
async fn ticket_workspace(url: &str, admin: &Api, db: &sqlx::PgPool, id1: &str, a_id: &str, b_id: &str) {
    let call = |m: reqwest::Method, p: String, b: Option<Value>| async move { admin.call(m, &p, b).await };
    let board = admin
        .post(
            "/boards",
            json!({ "name": "Workspace", "statuses": [
                { "name": "New", "category": "new", "is_default": true }, { "name": "Working", "category": "open" },
                { "name": "Solved", "category": "resolved" }, { "name": "Closed", "category": "closed" }] }),
        )
        .await;
    let ws = board["id"].as_str().unwrap().to_string();
    let board = admin.get("/boards").await.as_array().unwrap().iter().find(|b| b["id"] == ws.as_str()).unwrap().clone();
    let st = |name: &str| board["statuses"].as_array().unwrap().iter().find(|s| s["name"] == name).unwrap()["id"].as_str().unwrap().to_string();
    let incident = admin.get("/tickets/meta").await["types"].as_array().unwrap().iter().find(|t| t["name"] == "Incident").unwrap()["id"].as_str().unwrap().to_string();

    // --- custom fields: scope and rules --------------------------------------------------------------
    let (s, v) = call(reqwest::Method::POST, "/custom-fields".into(), Some(json!({ "entity": "agent", "name": "ws_x", "label": "X", "kind": "text", "board_ids": [ws] }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "boards are for ticket fields: {v}");
    let (s, v) = call(
        reqwest::Method::POST,
        "/custom-fields".into(),
        Some(json!({ "entity": "ticket", "name": "ws_x", "label": "X", "kind": "text", "portal_editable": true })),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "editable needs visible: {v}");
    let (s, v) = call(reqwest::Method::POST, "/custom-fields".into(), Some(json!({ "entity": "ticket", "name": "ws_x", "label": "X", "kind": "text", "client_id": a_id }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "ticket fields aren't per client: {v}");
    let po = admin
        .post("/custom-fields", json!({ "entity": "ticket", "name": "ws_po", "label": "PO number", "kind": "text", "board_ids": [ws], "required_on": "create", "portal_visible": true }))
        .await;
    assert_eq!((po["required_on"].as_str(), po["board_ids"].clone()), (Some("create"), json!([ws])), "{po}");
    let room = admin
        .post("/custom-fields", json!({ "entity": "ticket", "name": "ws_room", "label": "Room", "kind": "select", "options": ["A1", "B2"], "board_ids": [ws], "type_ids": [incident], "required_on": "resolve" }))
        .await;
    let meta = admin.get("/tickets/meta").await;
    let names: Vec<&str> = meta["custom_fields"].as_array().unwrap().iter().filter_map(|f| f["name"].as_str()).collect();
    assert!(names.contains(&"ws_po") && names.contains(&"ws_room"), "meta lists ticket fields: {names:?}");

    // Required on create, only on its board.
    let (s, v) = call(reqwest::Method::POST, "/tickets".into(), Some(json!({ "subject": "Needs a PO", "client_id": a_id, "board_id": ws }))).await;
    assert_eq!((s, v["field"].as_str()), (StatusCode::BAD_REQUEST, Some("custom_fields")), "{v}");
    assert!(v["error"].as_str().unwrap().contains("PO number"), "{v}");
    let (s, v) = call(reqwest::Method::POST, "/tickets".into(), Some(json!({ "subject": "x", "client_id": a_id, "board_id": ws, "custom_fields": { "nope": 1, "ws_po": "1" } }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "unknown field: {v}");
    let none: i64 = sqlx::query_scalar("SELECT count(*) FROM tickets WHERE subject IN ('Needs a PO', 'x') AND board_id = $1::uuid").bind(&ws).fetch_one(db).await.unwrap();
    assert_eq!(none, 0, "refused tickets roll back");
    let contact = admin.post("/contacts", json!({ "client_id": a_id, "name": "Wanda Space", "email": "wanda@client-a.example", "phone": "+1 555 0100" })).await;
    let cid = contact["id"].as_str().unwrap().to_string();
    let t = admin
        .post(
            "/tickets",
            json!({ "subject": "Projector in B2 is dead", "client_id": a_id, "contact_id": cid, "board_id": ws, "type_id": incident, "custom_fields": { "ws_po": "PO-77" } }),
        )
        .await;
    let tid = t["id"].as_str().unwrap().to_string();
    let d = admin.get(&format!("/tickets/{tid}")).await;
    let fv = |d: &Value, name: &str| d["custom_fields"].as_array().unwrap().iter().find(|f| f["name"] == name).cloned().unwrap_or(Value::Null);
    assert_eq!(fv(&d, "ws_po")["value"], "PO-77", "{d}");
    assert_eq!((fv(&d, "ws_room")["applies"].as_bool(), fv(&d, "ws_room")["value"].clone()), (Some(true), Value::Null));
    assert_eq!(d["contact"]["phone"], "+1 555 0100", "the contact card: {}", d["contact"]);
    assert!(d["client"]["name"].is_string() && d["summary"] == "" && d["links"] == json!([]) && d["tags"] == json!([]), "{d}");
    // A field outside the ticket's scope can't be set; a wrong choice is refused.
    let other_t = admin.post("/tickets", json!({ "subject": "Elsewhere", "client_id": a_id })).await;
    let other = other_t["id"].as_str().unwrap().to_string();
    let (s, v) = call(reqwest::Method::PUT, format!("/tickets/{other}/fields"), Some(json!({ "values": { "ws_po": "1" } }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "not on that board: {v}");
    let (s, v) = call(reqwest::Method::PUT, format!("/tickets/{tid}/fields"), Some(json!({ "values": { "ws_room": "C3" } }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "not a choice: {v}");
    // Required to resolve.
    let (s, v) = call(reqwest::Method::PATCH, format!("/tickets/{tid}"), Some(json!({ "status_id": st("Solved") }))).await;
    assert_eq!((s, v["field"].as_str()), (StatusCode::BAD_REQUEST, Some("custom_fields")), "{v}");
    assert!(v["error"].as_str().unwrap().contains("Room"), "{v}");
    let r = admin.put(&format!("/tickets/{tid}/fields"), json!({ "values": { "ws_room": "b2" } })).await;
    assert_eq!(r.as_array().unwrap().iter().find(|f| f["name"] == "ws_room").unwrap()["value"], "B2", "choices ignore case: {r}");
    let (s, v) = call(reqwest::Method::PATCH, format!("/tickets/{tid}"), Some(json!({ "status_id": st("Solved") }))).await;
    assert!(s.is_success(), "{v}");
    let d = admin.get(&format!("/tickets/{tid}")).await;
    assert!(events_of(&d, "change").iter().any(|e| e["data"]["custom_field"] == "ws_room" && e["data"]["to"] == "B2"), "on the timeline: {d}");
    call(reqwest::Method::PATCH, format!("/tickets/{tid}"), Some(json!({ "status_id": st("Working") }))).await;
    // Moving to another board keeps the value visible, no longer required.
    let (s, v) = call(reqwest::Method::PATCH, format!("/tickets/{other}"), Some(json!({ "board_id": ws }))).await;
    assert!(s.is_success(), "{v}");
    let d = admin.get(&format!("/tickets/{other}")).await;
    assert_eq!(fv(&d, "ws_po")["applies"], true);
    assert!(fv(&d, "ws_room").is_null(), "Room is for incidents only");

    // --- links ------------------------------------------------------------------------------------------
    let n_other = other_t["number"].as_i64().unwrap();
    let l = admin.post(&format!("/tickets/{tid}/links"), json!({ "number": n_other, "kind": "blocks" })).await;
    assert_eq!(l["kind"], "blocks", "{l}");
    let (s, _) = call(reqwest::Method::POST, format!("/tickets/{tid}/links"), Some(json!({ "other_id": tid }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "not to itself");
    let (s, _) = call(reqwest::Method::POST, format!("/tickets/{tid}/links"), Some(json!({ "other_id": other, "kind": "friends" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let a = admin.get(&format!("/tickets/{tid}")).await;
    let b = admin.get(&format!("/tickets/{other}")).await;
    assert_eq!((a["links"][0]["label"].as_str(), b["links"][0]["label"].as_str()), (Some("Blocks"), Some("Blocked by")), "{} / {}", a["links"], b["links"]);
    assert!(!events_of(&b, "link").is_empty(), "both timelines");
    admin.post(&format!("/tickets/{other}/links"), json!({ "other_id": tid, "kind": "related" })).await;
    assert_eq!(admin.get(&format!("/tickets/{tid}")).await["links"].as_array().unwrap().len(), 1, "one link per pair");
    let (s, _) = call(reqwest::Method::DELETE, format!("/tickets/{tid}/links/{other}"), None).await;
    assert!(s.is_success());
    assert_eq!(admin.get(&format!("/tickets/{other}")).await["links"], json!([]));
    let (s, _) = call(reqwest::Method::DELETE, format!("/tickets/{tid}/links/{other}"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // --- presence: in memory, scoped like the ticket -----------------------------------------------------------
    let p = admin.post(&format!("/tickets/{tid}/presence"), json!({ "state": "replying" })).await;
    assert_eq!((p["viewers"].as_array().unwrap().len(), p["viewers"][0]["state"].as_str()), (1, Some("replying")), "{p}");
    let (s, _) = call(reqwest::Method::POST, format!("/tickets/{tid}/presence"), Some(json!({ "state": "typing" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let scoped = signed_in(url, admin, "ws-tech@e2e.test", "technician", Some(b_id), false).await;
    let (s, _) = scoped.call(reqwest::Method::POST, &format!("/tickets/{tid}/presence"), Some(json!({}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "a client B technician can't see client A's ticket");
    let p = admin.call(reqwest::Method::DELETE, &format!("/tickets/{tid}/presence"), None).await.1;
    assert_eq!(p["viewers"], json!([]), "{p}");

    // --- client alert notes -----------------------------------------------------------------------------------
    let n1 = admin.post(&format!("/clients/{a_id}/alert-notes"), json!({ "body": "No work without a PO", "severity": "danger" })).await;
    let n2 = admin.post(&format!("/clients/{a_id}/alert-notes"), json!({ "body": "Old note", "show_on_tickets": false })).await;
    let (s, _) = call(reqwest::Method::POST, format!("/clients/{a_id}/alert-notes"), Some(json!({ "body": "x", "severity": "loud" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = scoped.call(reqwest::Method::GET, &format!("/clients/{a_id}/alert-notes"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "scoped to the client");
    let d = admin.get(&format!("/tickets/{tid}")).await;
    assert_eq!(d["alert_notes"].as_array().unwrap().len(), 1, "only the ones shown on tickets: {}", d["alert_notes"]);
    assert_eq!(d["alert_notes"][0]["body"], "No work without a PO");
    let u = admin.put(&format!("/clients/{a_id}/alert-notes/{}", n2["id"].as_str().unwrap()), json!({ "body": "Call first", "severity": "info", "show_on_tickets": true })).await;
    assert_eq!(u["body"], "Call first");
    assert_eq!(admin.get(&format!("/tickets/{tid}")).await["alert_notes"].as_array().unwrap().len(), 2);
    for n in [&n1, &n2] {
        let (s, _) = call(reqwest::Method::DELETE, format!("/clients/{a_id}/alert-notes/{}", n["id"].as_str().unwrap()), None).await;
        assert!(s.is_success());
    }
    assert_eq!(admin.get(&format!("/clients/{a_id}/alert-notes")).await, json!([]));

    // --- summary, pins, tags ----------------------------------------------------------------------------------
    admin.put(&format!("/tickets/{tid}/summary"), json!({ "summary": "Lamp ordered; swap Friday." })).await;
    let d = admin.get(&format!("/tickets/{tid}")).await;
    assert_eq!(d["summary"], "Lamp ordered; swap Friday.");
    assert!(events_of(&d, "change").iter().any(|e| e["data"]["field"] == "summary"));
    let created = events_of(&d, "created")[0]["id"].as_i64().unwrap();
    admin.put(&format!("/tickets/{tid}/events/{created}/pin"), json!({ "pinned": true })).await;
    let d = admin.get(&format!("/tickets/{tid}")).await;
    assert_eq!(events_of(&d, "created")[0]["data"]["pinned"], true, "{d}");
    admin.put(&format!("/tickets/{tid}/events/{created}/pin"), json!({ "pinned": false })).await;
    assert!(events_of(&admin.get(&format!("/tickets/{tid}")).await, "created")[0]["data"]["pinned"].is_null());
    let (s, _) = call(reqwest::Method::PUT, format!("/tickets/{tid}/events/999999999/pin"), Some(json!({ "pinned": true }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let tag = admin.post("/tags", json!({ "name": "WS on site" })).await;
    let tags = admin.put(&format!("/tickets/{tid}/tags"), json!({ "tag_ids": [tag["id"], tag["id"]] })).await;
    assert_eq!(tags.as_array().unwrap().len(), 1, "{tags}");
    assert_eq!(admin.get(&format!("/tickets/{tid}")).await["tags"][0]["name"], "WS on site");
    admin.put(&format!("/tickets/{tid}/tags"), json!({ "tag_ids": [] })).await;

    // --- duplicates, context, devices ---------------------------------------------------------------------------------
    let dup = admin.get(&format!("/tickets/duplicates?client_id={a_id}&contact_id={cid}&subject=whatever")).await;
    assert!(dup.as_array().unwrap().iter().any(|x| x["id"] == tid.as_str() && x["same_contact"] == true), "same contact: {dup}");
    let dup = admin.get(&format!("/tickets/duplicates?client_id={a_id}&subject=Projector%20in%20B2%20dead")).await;
    assert!(dup.as_array().unwrap().iter().any(|x| x["id"] == tid.as_str()), "similar subject: {dup}");
    assert_eq!(admin.get(&format!("/tickets/duplicates?client_id={a_id}&subject=xyz")).await, json!([]), "too short to compare");
    // The contact's earlier ticket on id1 makes id1 one of their devices.
    admin.post(&format!("/tickets/{tid}/agents"), json!({ "agent_id": id1 })).await;
    let second = admin
        .post("/tickets", json!({ "subject": "Projector again", "client_id": a_id, "contact_id": cid, "board_id": ws, "custom_fields": { "ws_po": "PO-78" } }))
        .await;
    let sid = second["id"].as_str().unwrap().to_string();
    let ctx = admin.get(&format!("/tickets/{sid}/context")).await;
    assert!(ctx["contact_open"].as_array().unwrap().iter().any(|x| x["id"] == tid.as_str()), "their other open ticket: {ctx}");
    let dev = ctx["devices"].as_array().unwrap().iter().find(|x| x["id"] == id1).cloned().unwrap_or(Value::Null);
    assert_eq!((dev["on_tickets"].as_i64(), dev["linked"].as_bool()), (Some(1), Some(false)), "{ctx}");
    // A logged-in user named after the contact's address.
    sqlx::query("INSERT INTO agent_search_terms (agent_id, kind, term) VALUES ($1::uuid, 'user', 'CLIENTA\\wanda') ON CONFLICT DO NOTHING").bind(id1).execute(db).await.unwrap();
    let devs = admin.get(&format!("/tickets/devices?contact_id={cid}")).await;
    assert_eq!(devs.as_array().unwrap().iter().find(|x| x["id"] == id1).unwrap()["by_login"], "CLIENTA\\wanda", "{devs}");
    sqlx::query("DELETE FROM agent_search_terms WHERE agent_id = $1::uuid AND term = 'CLIENTA\\wanda'").bind(id1).execute(db).await.unwrap();
    let (s, _) = scoped.call(reqwest::Method::GET, &format!("/tickets/devices?contact_id={cid}"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // Tickets on the same device.
    admin.post(&format!("/tickets/{sid}/agents"), json!({ "agent_id": id1 })).await;
    let ctx = admin.get(&format!("/tickets/{sid}/context")).await;
    assert!(ctx["device_tickets"].as_array().unwrap().iter().any(|x| x["id"] == tid.as_str()), "{ctx}");

    // --- a logged call, a template's checklist with owners -----------------------------------------------------------
    let tpl = admin.post("/ticket-templates", json!({ "name": "WS swap", "subject": "Swap", "checklist": [{ "text": "Order the lamp" }, { "text": "Fit it" }] })).await;
    let t = admin
        .post(
            "/tickets",
            json!({ "subject": "Phoned about the lamp", "client_id": a_id, "contact_id": cid, "board_id": ws, "source": "phone",
                    "template_id": tpl["id"], "custom_fields": { "ws_po": "PO-79" } }),
        )
        .await;
    assert_eq!(t["source"], "phone", "{t}");
    let pid = t["id"].as_str().unwrap().to_string();
    let (s, _) = call(reqwest::Method::POST, "/tickets".into(), Some(json!({ "subject": "x", "client_id": a_id, "source": "email" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "only dashboard or phone");
    let cl = admin.get(&format!("/tickets/{pid}/checklist")).await;
    assert_eq!(cl["items"].as_array().unwrap().len(), 2, "{cl}");
    let admin_id = admin.get("/auth/me").await["id"].clone();
    let items: Vec<Value> = cl["items"].as_array().unwrap().iter().map(|i| json!({ "id": i["id"], "text": i["text"] })).collect();
    let mut owned = items.clone();
    owned[0]["assignee_id"] = admin_id.clone();
    owned[0]["due_at"] = json!("2030-05-01T17:00:00Z");
    let cl = admin.put(&format!("/tickets/{pid}/checklist"), json!({ "items": owned })).await;
    assert_eq!((cl["items"][0]["assignee_id"].clone(), cl["items"][0]["due_at"].as_str()), (admin_id.clone(), Some("2030-05-01T17:00:00Z")), "{cl}");
    let cl = admin.put(&format!("/tickets/{pid}/checklist"), json!({ "items": items })).await;
    assert_eq!(cl["items"][0]["assignee_id"], admin_id, "left out: kept");

    // --- convert -------------------------------------------------------------------------------------------------
    let kb = admin.post(&format!("/tickets/{tid}/kb"), json!({})).await;
    let art = admin.get(&format!("/kb/{}", kb["id"].as_str().unwrap())).await;
    assert_eq!((art["title"].as_str(), art["public"].as_bool()), (Some("Projector in B2 is dead"), Some(false)), "{art}");
    assert!(art["body"].as_str().unwrap().contains("## Solution"), "{art}");
    let project = admin.post("/projects", json!({ "client_id": a_id, "name": "WS rollout" })).await;
    let pj = project["id"].as_str().unwrap().to_string();
    admin.post(&format!("/tickets/{tid}/project-task"), json!({ "project_id": pj })).await;
    let (s, _) = call(reqwest::Method::POST, format!("/tickets/{tid}/project-task"), Some(json!({ "project_id": pj }))).await;
    assert_eq!(s, StatusCode::CONFLICT, "already a task");
    let p = admin.get(&format!("/projects/{pj}")).await;
    assert!(p.to_string().contains(&tid), "the task links the ticket: {p}");
    let (s, _) = call(reqwest::Method::POST, format!("/tickets/{other}/project-task"), Some(json!({ "project_id": uuid::Uuid::new_v4() }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // --- leave things as found ----------------------------------------------------------------------------------------
    for f in [&po, &room] {
        let (s, v) = call(reqwest::Method::DELETE, format!("/custom-fields/{}", f["id"].as_str().unwrap()), None).await;
        assert!(s.is_success(), "{v}");
    }
    call(reqwest::Method::DELETE, format!("/kb/{}", kb["id"].as_str().unwrap()), None).await;
    call(reqwest::Method::DELETE, format!("/projects/{pj}"), None).await;
    call(reqwest::Method::DELETE, format!("/ticket-templates/{}", tpl["id"].as_str().unwrap()), None).await;
    call(reqwest::Method::DELETE, format!("/tags/{}", tag["id"].as_str().unwrap()), None).await;
    for t in [&tid, &sid] {
        call(reqwest::Method::DELETE, format!("/tickets/{t}/agents/{id1}"), None).await;
    }
    assert!(admin.get("/tickets/meta").await["custom_fields"].as_array().unwrap().iter().all(|f| !f["name"].as_str().unwrap().starts_with("ws_")));
    println!("ticket workspace: ok");
}
