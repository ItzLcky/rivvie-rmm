// Included by e2e.rs (`include!`): the ticket list as a workspace (docs/design/ticketing-revamp.md, T2).
// Works on its own board ("Views") and closes its tickets at the end, so later sections see the
// open counts they expect.

/// The ids of a list response's items, in order.
fn view_ids(page: &Value) -> Vec<String> {
    page["items"].as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap().to_string()).collect()
}

/// Filters (lists, me/none, ranges, flags, SLA, tags, custom fields), the old parameters,
/// grouping, the kanban board and its moves (with the resolution gate), unread markers, tags,
/// bulk changes, CSV export, saved views with order and defaults, and the client scope.
async fn ticket_views(url: &str, admin: &Api, db: &sqlx::PgPool, a_id: &str, b_id: &str) {
    use reqwest::Method;
    let me = admin.get("/auth/me").await["id"].as_str().unwrap().to_string();
    let board = admin
        .post(
            "/boards",
            json!({ "name": "Views", "statuses": [
                { "name": "New", "category": "new", "is_default": true },
                { "name": "Doing", "category": "open" },
                { "name": "Waiting", "category": "waiting_client" },
                { "name": "Fixed", "category": "resolved", "require_resolution": true },
                { "name": "Closed", "category": "closed" }
            ] }),
        )
        .await;
    let vb = board["id"].as_str().unwrap().to_string();
    let board = admin.get("/boards").await.as_array().unwrap().iter().find(|b| b["id"] == vb.as_str()).unwrap().clone();
    let st = |name: &str| board["statuses"].as_array().unwrap().iter().find(|s| s["name"] == name).unwrap()["id"].as_str().unwrap().to_string();
    let (new, doing, fixed) = (st("New"), st("Doing"), st("Fixed"));
    let mk = |subject: &str, client: &str, prio: i64| {
        let body = json!({ "subject": subject, "client_id": client, "board_id": vb, "priority": prio });
        async move { admin.post("/tickets", body).await["id"].as_str().unwrap().to_string() }
    };
    let t1 = mk("Views one", a_id, 1).await;
    let t2 = mk("Views two", a_id, 2).await;
    let t3 = mk("Views three", b_id, 3).await;
    let board_q = format!("view=all&board_id={vb}");
    let list = |q: String| async move { admin.get(&format!("/tickets?{q}")).await };

    // --- the old parameters still work, and the lists take several values ----------------------------
    assert_eq!(list(format!("{board_q}&priority=1")).await["total"], 1);
    assert_eq!(list(format!("{board_q}&priority=1,2")).await["total"], 2);
    assert_eq!(list(format!("{board_q}&client_id={a_id}")).await["total"], 2);
    assert_eq!(list(format!("{board_q}&client_id={a_id},{b_id}")).await["total"], 3);
    assert_eq!(list(format!("{board_q}&status_id={new}")).await["total"], 3);
    assert_eq!(list(format!("{board_q}&status_category=new,open")).await["total"], 3);
    assert_eq!(list(format!("{board_q}&status_name=NEW")).await["total"], 3, "status names on any board, any case");
    assert_eq!(list(format!("{board_q}&q=Views+two")).await["items"][0]["id"], t2.as_str());
    let (s, v) = admin.call(Method::GET, &format!("/tickets?{board_q}&priority=urgent"), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    let (s, _) = admin.call(Method::GET, "/tickets?view=nope", None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = admin.call(Method::GET, "/tickets?view=triage", None).await;
    assert!(s.is_success(), "links to /tickets?view=triage keep working");

    // Owner and resource: me, none, ids.
    admin.call(Method::PATCH, &format!("/tickets/{t1}"), Some(json!({ "assignee_id": me }))).await;
    admin.put(&format!("/tickets/{t2}/assignees"), json!({ "user_ids": [me] })).await;
    assert_eq!(view_ids(&list(format!("{board_q}&assignee=me")).await), vec![t1.clone()]);
    assert_eq!(list(format!("{board_q}&assignee=none")).await["total"], 2);
    assert_eq!(list(format!("{board_q}&assignee={me},none")).await["total"], 3);
    assert_eq!(view_ids(&list(format!("{board_q}&resource=me")).await), vec![t2.clone()]);
    assert_eq!(list(format!("{board_q}&person=me")).await["total"], 2, "owner or resource");
    assert_eq!(view_ids(&list(format!("{board_q}&person=none")).await), vec![t3.clone()]);

    // Ranges: relative, dates, and a bad one.
    assert_eq!(list(format!("{board_q}&created_from=-1h")).await["total"], 3);
    assert_eq!(list(format!("{board_q}&created_to=-1h")).await["total"], 0);
    assert_eq!(list(format!("{board_q}&created_from=2000-01-01&created_to=2999-12-31")).await["total"], 3);
    let (s, _) = admin.call(Method::GET, &format!("/tickets?{board_q}&created_from=yesterday"), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    admin.call(Method::PATCH, &format!("/tickets/{t3}"), Some(json!({ "due_at": "2001-01-01T00:00:00Z" }))).await;
    assert_eq!(view_ids(&list(format!("{board_q}&due_to=now")).await), vec![t3.clone()], "overdue");

    // Parent and child; source; VIP.
    admin.call(Method::PATCH, &format!("/tickets/{t2}"), Some(json!({ "parent_id": t1 }))).await;
    assert_eq!(view_ids(&list(format!("{board_q}&has_parent=1")).await), vec![t2.clone()]);
    assert_eq!(view_ids(&list(format!("{board_q}&is_parent=1")).await), vec![t1.clone()]);
    assert_eq!(list(format!("{board_q}&source=dashboard")).await["total"], 3);
    assert_eq!(list(format!("{board_q}&vip=1")).await["total"], 0);

    // --- tags: set on one, filter (all must match), bulk add and remove ---------------------------------
    let tag = |name: &str| {
        let name = name.to_string();
        async move { admin.post("/tags", json!({ "name": name })).await["id"].as_str().unwrap().to_string() }
    };
    let (red, blue) = (tag("views-red").await, tag("views-blue").await);
    let tags = admin.put(&format!("/tickets/{t1}/tags"), json!({ "tag_ids": [red, blue] })).await;
    assert_eq!(tags.as_array().unwrap().len(), 2, "{tags}");
    let detail = admin.get(&format!("/tickets/{t1}")).await;
    assert_eq!(detail["tags"].as_array().unwrap().len(), 2, "the row carries its tags");
    assert!(detail["events"].as_array().unwrap().iter().any(|e| e["data"]["field"] == "tags"), "on the timeline");
    assert_eq!(view_ids(&list(format!("{board_q}&tag={red},{blue}")).await), vec![t1.clone()]);
    admin.post("/tickets/bulk", json!({ "ids": [t2, t3], "add_tags": [red] })).await;
    assert_eq!(list(format!("{board_q}&tag={red}")).await["total"], 3);
    assert_eq!(list(format!("{board_q}&tag={red},{blue}")).await["total"], 1);
    admin.post("/tickets/bulk", json!({ "ids": [t2, t3], "remove_tags": [red] })).await;
    assert_eq!(list(format!("{board_q}&tag={red}")).await["total"], 1);
    let (s, _) = admin.call(Method::PUT, &format!("/tickets/{t1}/tags"), Some(json!({ "tag_ids": [uuid::Uuid::new_v4()] }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // --- custom fields: ticket fields only (none exist until T4 adds the definitions) ----------------
    let agent_field = admin.post("/custom-fields", json!({ "entity": "agent", "name": "views_asset", "label": "Asset", "kind": "text" })).await;
    let (s, v) = admin.call(Method::GET, &format!("/tickets?{board_q}&cf={}", agent_field["id"].as_str().unwrap()), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "an agent field: {v}");
    admin.call(Method::DELETE, &format!("/custom-fields/{}", agent_field["id"].as_str().unwrap()), None).await;
    let field = uuid::Uuid::new_v4();
    sqlx::query("INSERT INTO custom_fields (id, entity, name, label, kind) VALUES ($1, 'ticket', 'views_site_code', 'Site code', 'text')")
        .bind(field)
        .execute(db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO custom_field_values (field_id, ticket_id, value) VALUES ($1, $2::uuid, '\"North-7\"')")
        .bind(field)
        .bind(&t3)
        .execute(db)
        .await
        .unwrap();
    assert_eq!(view_ids(&list(format!("{board_q}&cf={field}")).await), vec![t3.clone()]);
    assert_eq!(view_ids(&list(format!("{board_q}&cf={field}&cfv=north")).await), vec![t3.clone()], "text: a substring, any case");
    assert_eq!(list(format!("{board_q}&cf={field}&cfv=south")).await["total"], 0);
    let row = list(format!("{board_q}&cf={field}")).await["items"][0].clone();
    assert_eq!(row["custom_fields"][field.to_string()], "North-7", "{row}");
    sqlx::query("DELETE FROM custom_fields WHERE id = $1").bind(field).execute(db).await.unwrap();

    // --- unread: a client message after the owner's last look --------------------------------------------
    let vb_ref = &vb;
    let unread = |id: String| async move {
        let page = admin.get(&format!("/tickets?view=all&board_id={vb_ref}")).await;
        page["items"].as_array().unwrap().iter().find(|t| t["id"] == id.as_str()).unwrap()["unread"].as_bool().unwrap()
    };
    admin.get(&format!("/tickets/{t1}")).await;
    assert!(!unread(t1.clone()).await);
    sqlx::query("INSERT INTO ticket_events (ticket_id, kind, public, author_name, body, data) VALUES ($1::uuid, 'message', true, 'Client', 'Any news?', '{}')")
        .bind(&t1)
        .execute(db)
        .await
        .unwrap();
    assert!(unread(t1.clone()).await, "the client wrote after the owner looked");
    assert_eq!(view_ids(&list(format!("{board_q}&unread=1")).await), vec![t1.clone()]);
    let row = list(format!("{board_q}&unread=1")).await["items"][0].clone();
    assert_eq!(row["last_reply_by"], "client", "{row}");
    admin.get(&format!("/tickets/{t1}")).await;
    assert!(!unread(t1.clone()).await, "opening it marks it read");
    let read: i64 = sqlx::query_scalar("SELECT count(*) FROM ticket_reads WHERE ticket_id = $1::uuid").bind(&t1).fetch_one(db).await.unwrap();
    assert_eq!(read, 1);

    // --- grouping: totals, then each group's rows -------------------------------------------------------
    let groups = admin.get(&format!("/tickets/groups?{board_q}&group=priority")).await;
    let g: Vec<(String, i64)> = groups.as_array().unwrap().iter().map(|g| (g["value"].as_str().unwrap().into(), g["count"].as_i64().unwrap())).collect();
    assert_eq!(g, vec![("1".into(), 1), ("2".into(), 1), ("3".into(), 1)], "{groups}");
    let groups = admin.get(&format!("/tickets/groups?{board_q}&group=owner")).await;
    assert_eq!(groups[0]["value"], "none", "unassigned first: {groups}");
    assert_eq!(groups[0]["count"], 2);
    assert_eq!(list(format!("{board_q}&group=owner&group_value=none")).await["total"], 2);
    assert_eq!(view_ids(&list(format!("{board_q}&group=owner&group_value={me}")).await), vec![t1.clone()]);
    let (s, _) = admin.call(Method::GET, &format!("/tickets/groups?{board_q}&group=colour"), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // --- kanban: columns, manual order, moves through the status gate ----------------------------------
    let kb = admin.get(&format!("/tickets/kanban?board_id={vb}&view=all")).await;
    let cols = kb["columns"].as_array().unwrap();
    assert_eq!(cols.len(), 5, "every status: {kb}");
    assert_eq!(cols[0]["status"]["id"], new.as_str());
    assert_eq!(cols[0]["total"], 3);
    // Never-moved cards: newest activity first.
    let order = |kb: &Value, col: usize| view_ids(&kb["columns"][col]);
    let before = order(&kb, 0);
    // Drag the bottom card to the top.
    let bottom = before.last().unwrap().clone();
    let moved = admin.post(&format!("/tickets/{bottom}/move"), json!({ "below": before[0] })).await;
    assert!(moved["board_rank"].is_number(), "{moved}");
    let kb = admin.get(&format!("/tickets/kanban?board_id={vb}&view=all")).await;
    assert_eq!(order(&kb, 0)[0], bottom, "dropped on top");
    // Between the other two.
    let now = order(&kb, 0);
    admin.post(&format!("/tickets/{}/move", now[0]), json!({ "above": now[1], "below": now[2] })).await;
    let kb = admin.get(&format!("/tickets/kanban?board_id={vb}&view=all")).await;
    assert_eq!(order(&kb, 0), vec![now[1].clone(), now[0].clone(), now[2].clone()]);
    // Another column: a status change on the timeline.
    admin.post(&format!("/tickets/{t3}/move"), json!({ "status_id": doing })).await;
    assert_eq!(admin.get(&format!("/tickets/{t3}")).await["status_name"], "Doing");
    // Fixed needs a resolution: the error names the field, and once it's there the move works.
    let (s, v) = admin.call(Method::POST, &format!("/tickets/{t3}/move"), Some(json!({ "status_id": fixed }))).await;
    assert_eq!((s, v["field"].as_str()), (StatusCode::BAD_REQUEST, Some("resolution")), "{v}");
    admin.post(&format!("/tickets/{t3}/events"), json!({ "kind": "resolution", "body": "Swapped the cable." })).await;
    admin.post(&format!("/tickets/{t3}/move"), json!({ "status_id": fixed })).await;
    let kb = admin.get(&format!("/tickets/kanban?board_id={vb}&view=all")).await;
    assert_eq!(order(&kb, 3), vec![t3.clone()]);
    // A column pages: one card at a time, then the rest after the cursor.
    let one = admin.get(&format!("/tickets/kanban?board_id={vb}&view=all&status_id={new}&limit=1")).await;
    assert_eq!(one["columns"].as_array().unwrap().len(), 1);
    let next = one["columns"][0]["next"].as_str().unwrap().to_string();
    let rest = admin.get(&format!("/tickets/kanban?board_id={vb}&view=all&status_id={new}&limit=5&after={next}")).await;
    assert_eq!(rest["columns"][0]["items"].as_array().unwrap().len(), 1);
    let (s, _) = admin.call(Method::GET, &format!("/tickets/kanban?board_id={}", uuid::Uuid::new_v4()), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // --- bulk: board, category, snooze, resources, reply, close with a resolution ------------------------
    admin.post("/tickets/bulk", json!({ "ids": [t1, t2], "add_resources": [me], "follow_up_at": "2999-01-01T00:00:00Z" })).await;
    assert_eq!(list(format!("view=snoozed&board_id={vb}")).await["total"], 2);
    let d2 = admin.get(&format!("/tickets/{t2}")).await;
    assert_eq!(d2["resources"].as_array().unwrap().len(), 1, "already a resource: unchanged {d2}");
    admin.post("/tickets/bulk", json!({ "ids": [t1, t2], "follow_up_at": null, "reply": "We're on it." })).await;
    let d1 = admin.get(&format!("/tickets/{t1}")).await;
    assert!(d1["events"].as_array().unwrap().iter().any(|e| e["kind"] == "reply" && e["body"] == "We're on it."), "a reply on each");
    assert_eq!(d1["resources"].as_array().unwrap().len(), 0, "the owner isn't also a resource");
    let (s, v) = admin.call(Method::POST, "/tickets/bulk", Some(json!({ "ids": [t1, t2], "parent_id": t1 }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");

    // --- export -----------------------------------------------------------------------------------------
    let http = reqwest::Client::builder().cookie_store(true).build().unwrap();
    let res = admin.http.get(format!("{url}/api/tickets/export?{board_q}&sort=number&dir=asc")).send().await.unwrap();
    assert!(res.status().is_success());
    assert!(res.headers()["content-type"].to_str().unwrap().starts_with("text/csv"));
    let csv = res.text().await.unwrap();
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(lines.len(), 4, "a header and three tickets: {csv}");
    assert!(lines[0].starts_with("Number,Subject,Client"), "{csv}");
    assert!(lines[1].contains("Views one") && lines[3].contains("Views three"), "{csv}");
    let res = admin.http.post(format!("{url}/api/tickets/export")).json(&json!({ "ids": [t2] })).send().await.unwrap();
    let csv = res.text().await.unwrap();
    assert_eq!(csv.lines().count(), 2, "{csv}");
    let res = http.get(format!("{url}/api/tickets/export")).send().await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "signed in only");

    // --- the client scope: a technician for client B sees B's tickets only --------------------------------
    let tech = signed_in(url, admin, "views-tech@e2e.test", "technician", Some(b_id), false).await;
    let theirs = tech.get(&format!("/tickets?{board_q}")).await;
    assert_eq!(view_ids(&theirs), vec![t3.clone()]);
    assert_eq!(tech.get(&format!("/tickets/groups?{board_q}&group=priority")).await.as_array().unwrap().len(), 1);
    let kb = tech.get(&format!("/tickets/kanban?board_id={vb}&view=all")).await;
    let seen: usize = kb["columns"].as_array().unwrap().iter().map(|c| c["items"].as_array().unwrap().len()).sum();
    assert_eq!(seen, 1, "{kb}");
    let (s, _) = tech.call(Method::POST, &format!("/tickets/{t1}/move"), Some(json!({ "status_id": doing }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = tech.call(Method::PUT, &format!("/tickets/{t1}/tags"), Some(json!({ "tag_ids": [] }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let res = tech.http.post(format!("{url}/api/tickets/export")).json(&json!({ "ids": [t1, t3] })).send().await.unwrap();
    assert_eq!(res.text().await.unwrap().lines().count(), 2, "only what they can see");

    // --- saved views: ticket keys, order, column order, defaults -----------------------------------------
    let (s, v) = admin.call(Method::POST, "/saved-views", Some(json!({ "page": "tickets", "name": "Bad", "query": "after=x" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    let a = admin
        .post("/saved-views", json!({ "page": "tickets", "name": "Views A", "query": format!("board={vb}&priority=1,2&group=status&layout=board"), "column_order": ["subject", "number"] }))
        .await;
    let b = admin.post("/saved-views", json!({ "page": "tickets", "name": "Views B", "query": "view=mine" })).await;
    assert_eq!(a["column_order"], json!(["subject", "number"]));
    assert!(b["position"].as_i64() > a["position"].as_i64(), "new views go last");
    let names = |v: &Value| v.as_array().unwrap().iter().map(|x| x["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(names(&admin.get("/saved-views?page=tickets").await), vec!["Views A", "Views B"]);
    admin.put("/saved-views/order", json!({ "page": "tickets", "ids": [b["id"], a["id"]] })).await;
    assert_eq!(names(&admin.get("/saved-views?page=tickets").await), vec!["Views B", "Views A"]);
    assert_eq!(admin.get("/saved-views/default?page=tickets").await, json!({}));
    admin.put("/saved-views/default", json!({ "page": "tickets", "view_id": a["id"] })).await;
    let d = admin.get("/saved-views/default?page=tickets").await;
    assert_eq!(d["view"]["id"], a["id"]);
    assert!(admin.get("/saved-views?page=tickets").await.as_array().unwrap().iter().any(|v| v["id"] == a["id"] && v["is_default"] == true));
    admin.put("/saved-views/default", json!({ "page": "tickets", "builtin": "mine" })).await;
    assert_eq!(admin.get("/saved-views/default?page=tickets").await, json!({ "builtin": "mine" }));
    let (s, _) = admin.call(Method::PUT, "/saved-views/default", Some(json!({ "page": "tickets", "builtin": "nonsense" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = admin.call(Method::PUT, "/saved-views/default", Some(json!({ "page": "agents", "view_id": a["id"] }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "a tickets view isn't the agents page's default");
    admin.put("/saved-views/default", json!({ "page": "tickets" })).await;
    assert_eq!(admin.get("/saved-views/default?page=tickets").await, json!({}));
    // Someone else's private view can't be their default, nor reordered by them.
    let (s, _) = tech.call(Method::PUT, "/saved-views/default", Some(json!({ "page": "tickets", "view_id": a["id"] }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // --- the views' counts --------------------------------------------------------------------------------
    let sum = admin.get("/tickets/summary").await;
    for k in ["due_soon", "recent", "boards", "open", "mine", "following"] {
        assert!(!sum[k].is_null(), "{k}: {sum}");
    }
    assert_eq!(sum["boards"][&vb], 2, "the board's open tickets: {sum}");
    assert!(sum["recent"].as_i64().unwrap() >= 1, "{sum}");

    // --- leave things as found: close the tickets, drop the views and tags ---------------------------------
    for v in [&a, &b] {
        admin.call(Method::DELETE, &format!("/saved-views/{}", v["id"].as_str().unwrap()), None).await;
    }
    admin.post("/tickets/bulk", json!({ "ids": [t1, t2, t3], "status_category": "closed", "remove_tags": [red, blue] })).await;
    for t in [&red, &blue] {
        admin.call(Method::DELETE, &format!("/tags/{t}"), None).await;
    }
    assert_eq!(admin.get("/tickets/summary").await["boards"][&vb], Value::Null);
    println!("ticket views: ok");
}
