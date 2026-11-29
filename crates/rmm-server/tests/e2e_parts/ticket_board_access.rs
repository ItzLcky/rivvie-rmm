// Included by e2e.rs (`include!`): restricted boards (docs/design/ticketing-revamp.md, T6).
// Works on its own boards ("Private desk", "Open desk"), teams and technicians; at the end the
// private board is no longer restricted and archived, so later sections see every ticket as before.

/// A restricted board's tickets reach admins and the people on its access list (through a team
/// or by name) and nobody else: not the list and its views, counts, groups, kanban or export, the
/// ticket and its peek, links and children, search, the meta a new ticket is made from, the desk
/// dashboard, the reports, approvals, recurring tickets, bulk edits, assignment, followers and
/// mentions, the status mail to a team or followers, Web Push, webhooks, or the API with a key.
async fn ticket_board_access(url: &str, admin: &Api, db: &sqlx::PgPool, a_id: &str) {
    use reqwest::Method;
    let (smtp_port, mail) = smtp_sink().await;
    admin
        .call(Method::PUT, "/settings/smtp", Some(json!({ "host": "127.0.0.1", "port": smtp_port, "security": "none", "from": "Help Desk <help@msp.example>" })))
        .await;
    let mails_to = |addr: &str| mail.lock().unwrap().iter().filter(|(to, _)| to.iter().any(|t| t.contains(addr))).count();

    // --- people: one outside, one in a team with access, one with access by name --------------------------
    let out = signed_in(url, admin, "ba-out@msp.example", "technician", None, false).await;
    let inn = signed_in(url, admin, "ba-in@msp.example", "technician", None, false).await;
    let solo = signed_in(url, admin, "ba-solo@msp.example", "technician", None, false).await;
    let id_of = |v: Value| v["id"].as_str().unwrap_or_else(|| panic!("no id in {v}")).to_string();
    let (out_id, inn_id, solo_id) = (id_of(out.get("/auth/me").await), id_of(inn.get("/auth/me").await), id_of(solo.get("/auth/me").await));
    let private_team = id_of(admin.post("/teams", json!({ "name": "BA private", "member_ids": [inn_id] })).await);
    let ops_team = id_of(admin.post("/teams", json!({ "name": "BA ops", "member_ids": [out_id, inn_id] })).await);

    // --- the boards ---------------------------------------------------------------------------------------
    let statuses = json!([{ "name": "New", "category": "new", "is_default": true }, { "name": "Working", "category": "open" },
                          { "name": "Fixed", "category": "resolved" }, { "name": "Closed", "category": "closed" }]);
    let pb = id_of(
        admin
            .post("/boards", json!({ "name": "Private desk", "statuses": statuses, "restricted": true,
                                     "access": { "team_ids": [private_team], "user_ids": [solo_id] } }))
            .await,
    );
    let ob = id_of(admin.post("/boards", json!({ "name": "Open desk", "statuses": statuses })).await);
    let boards = admin.get("/boards").await;
    let pboard = boards.as_array().unwrap().iter().find(|b| b["id"] == pb.as_str()).unwrap().clone();
    assert_eq!(pboard["restricted"], true);
    assert_eq!(pboard["access"], json!({ "team_ids": [private_team], "user_ids": [solo_id] }));
    let working = pboard["statuses"].as_array().unwrap().iter().find(|s| s["name"] == "Working").unwrap()["id"].as_str().unwrap().to_string();
    // An unknown team on the access list is refused.
    let (s, _) = admin.call(Method::PUT, &format!("/boards/{pb}"), Some(json!({ "name": "Private desk", "statuses": pboard["statuses"],
        "access": { "team_ids": [uuid::Uuid::new_v4()], "user_ids": [] } }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // --- tickets: R and R2 on the private board, N on the open one, linked and nested ------------------------
    let r = id_of(admin.post("/tickets", json!({ "subject": "Salary review zq9x", "client_id": a_id, "board_id": pb, "team_id": ops_team })).await);
    let n = id_of(admin.post("/tickets", json!({ "subject": "Printer zq9x", "client_id": a_id, "board_id": ob })).await);
    let r2 = id_of(admin.post("/tickets", json!({ "subject": "Payroll export zq9x", "client_id": a_id, "board_id": pb, "parent_id": n })).await);
    admin.post(&format!("/tickets/{n}/links"), json!({ "other_id": r, "kind": "related" })).await;
    admin.post(&format!("/tickets/{r}/approvals"), json!({ "approvers": [{ "kind": "user", "user_id": inn_id }] })).await;
    // An approver must be someone who may see the board.
    let (s, v) = admin.call(Method::POST, &format!("/tickets/{r2}/approvals"), Some(json!({ "approvers": [{ "kind": "user", "user_id": out_id }] }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "an approver without access: {v}");
    let sched = id_of(
        admin
            .post("/ticket-schedules", json!({ "name": "BA monthly payroll", "client_id": a_id, "board_id": pb, "subject": "Payroll run", "cron": "0 9 1 * *" }))
            .await,
    );
    // API keys for the two technicians.
    async fn key(name: &str, who: &Api) -> String {
        who.post("/api-keys", json!({ "name": format!("ba {name}"), "access": "write", "scopes": ["tickets"] })).await["token"].as_str().unwrap().to_string()
    }
    let (out_key, inn_key) = (key("out", &out).await, key("in", &inn).await);
    // A webhook made by someone without access, and one by the admin.
    let hook = |name: &str| admin.post("/webhooks", json!({ "name": name, "url": "http://127.0.0.1:9/ba", "events": ["ticket.updated"] }));
    let hook_admin = id_of(hook("BA admin").await["webhook"].clone());
    let hook_out = id_of(hook("BA out").await["webhook"].clone());
    sqlx::query("UPDATE webhook_subscriptions SET created_by = $1::uuid WHERE id = $2::uuid").bind(&out_id).bind(&hook_out).execute(db).await.unwrap();

    // --- what each person gets ----------------------------------------------------------------------------
    let has = |v: &Value, id: &str| v.as_array().unwrap().iter().any(|x| x["id"] == id || x["ticket_id"] == id);
    let names = |v: &Value| v.as_array().unwrap().iter().map(|x| x["name"].as_str().unwrap_or_default().to_string()).collect::<Vec<_>>();
    for (who, api, sees) in [("outsider", &out, false), ("team member", &inn, true), ("named user", &solo, true), ("admin", admin, true)] {
        let list = api.get("/tickets?view=all&q=zq9x&limit=50").await;
        assert_eq!(has(&list["items"], &r), sees, "{who}: list");
        assert_eq!(list["total"], if sees { 3 } else { 1 }, "{who}: list total");
        assert_eq!(api.get(&format!("/tickets?view=all&board_id={pb}")).await["total"], if sees { 2 } else { 0 }, "{who}: board filter");
        let (s, _) = api.call(Method::GET, &format!("/tickets/{r}"), None).await;
        assert_eq!(s.is_success(), sees, "{who}: detail {s}");
        let (s, _) = api.call(Method::GET, &format!("/tickets/{r}/context"), None).await;
        assert_eq!(s.is_success(), sees, "{who}: context {s}");
        let (s, _) = api.call(Method::GET, &format!("/tickets/{r}/approvals"), None).await;
        assert_eq!(s.is_success(), sees, "{who}: approvals of the ticket {s}");
        // The open ticket's links, children and parent naming.
        let nd = api.get(&format!("/tickets/{n}")).await;
        assert_eq!(has(&nd["links"], &r), sees, "{who}: links {}", nd["links"]);
        assert_eq!(has(&nd["children"], &r2), sees, "{who}: children");
        let summary = api.get("/tickets/summary").await;
        assert_eq!(summary["boards"].get(&pb).is_some(), sees, "{who}: summary {}", summary["boards"]);
        let groups = api.get("/tickets/groups?group=board&view=all&q=zq9x").await;
        assert_eq!(groups.as_array().unwrap().iter().any(|g| g["label"] == "Private desk"), sees, "{who}: groups {groups}");
        let (s, _) = api.call(Method::GET, &format!("/tickets/kanban?board_id={pb}"), None).await;
        assert_eq!(s.is_success(), sees, "{who}: kanban {s}");
        let csv = |res: reqwest::Response| async move { res.text().await.unwrap() };
        let text = csv(api.http.get(format!("{}/tickets/export?view=all&q=zq9x", api.base)).send().await.unwrap()).await;
        assert_eq!(text.contains("Salary review"), sees, "{who}: export");
        let text = csv(api.http.post(format!("{}/tickets/export", api.base)).json(&json!({ "ids": [r, n] })).send().await.unwrap()).await;
        assert_eq!(text.contains("Salary review"), sees, "{who}: export selected");
        assert!(text.contains("Printer zq9x"), "{who}: export selected keeps the rest");
        let found = api.get("/search?q=zq9x").await;
        assert_eq!(has(&found["tickets"], &r), sees, "{who}: search");
        let found = api.get("/search?q=Salary").await;
        assert_eq!(has(&found["tickets"], &r), sees, "{who}: search by subject");
        let meta = api.get("/tickets/meta").await;
        assert_eq!(has(&meta["boards"], &pb), sees, "{who}: meta boards");
        let dash = api.get("/tickets/dashboard").await;
        assert_eq!(has(&dash["by_board"], &pb), sees, "{who}: dashboard");
        let desk = api.get("/reports/service-desk").await;
        assert_eq!(names(&desk["by_board"]).contains(&"Private desk".to_string()), sees, "{who}: service desk report {}", desk["by_board"]);
        let analysis = api.get("/reports/tickets").await;
        assert_eq!(names(&analysis["ageing"]).contains(&"Private desk".to_string()), sees, "{who}: ticket analysis");
        assert_eq!(has(&api.get("/ticket-schedules").await, &sched), sees, "{who}: recurring");
        let (s, _) = api.call(Method::GET, &format!("/ticket-schedules/{sched}"), None).await;
        assert_eq!(s.is_success(), sees, "{who}: recurring by id");
    }
    // Approvals waiting: the team member's on R.
    assert!(has(&inn.get("/approvals").await, &r));
    assert!(!has(&out.get("/approvals").await, &r));
    // The board settings list them all for whoever configures the desk, and only what they may see otherwise.
    assert!(has(&admin.get("/boards").await, &pb));
    assert!(!has(&out.get("/boards").await, &pb));

    // --- writes the outsider can't make ----------------------------------------------------------------------
    let (s, _) = out.call(Method::POST, "/tickets/bulk", Some(json!({ "ids": [r], "priority": 2 }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "bulk on a hidden ticket");
    let (s, _) = inn.call(Method::POST, "/tickets/bulk", Some(json!({ "ids": [r], "priority": 2 }))).await;
    assert!(s.is_success(), "bulk with access: {s}");
    let (s, _) = out.call(Method::PATCH, &format!("/tickets/{n}"), Some(json!({ "board_id": pb }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "moving onto a hidden board");
    let (s, _) = out.call(Method::POST, "/tickets", Some(json!({ "subject": "Sneaky", "client_id": a_id, "board_id": pb }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "creating on a hidden board");
    let (s, _) = out.call(Method::POST, &format!("/tickets/{r}/events"), Some(json!({ "kind": "note", "body": "hi" }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "a note on a hidden ticket");
    let (s, _) = out.call(Method::POST, &format!("/tickets/{n}/links"), Some(json!({ "other_id": r2, "kind": "related" }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "linking to a hidden ticket");
    let (s, _) = out.call(Method::POST, "/ticket-schedules", Some(json!({ "name": "x", "client_id": a_id, "board_id": pb, "subject": "x", "cron": "0 9 1 * *" }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "a recurring ticket on a hidden board");
    // People without access can't be given the ticket, follow it or be mentioned on it.
    let (s, _) = admin.call(Method::PATCH, &format!("/tickets/{r}"), Some(json!({ "assignee_id": out_id }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "assigning to someone without access");
    let (s, _) = admin.call(Method::PUT, &format!("/tickets/{r}/assignees"), Some(json!({ "user_ids": [out_id] }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "a resource without access");
    let (s, _) = admin.call(Method::PUT, &format!("/tickets/{r}/followers"), Some(json!({ "user_ids": [out_id] }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "a follower without access");
    let (s, _) = admin.call(Method::POST, &format!("/tickets/{r}/events"), Some(json!({ "kind": "note", "body": "@ba-out", "mentions": [out_id] }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "mentioning someone without access");
    let (s, _) = admin.call(Method::PATCH, &format!("/tickets/{r}"), Some(json!({ "assignee_id": solo_id }))).await;
    assert!(s.is_success(), "assigning to the named user: {s}");
    admin.put(&format!("/tickets/{r}/followers"), json!({ "user_ids": [inn_id] })).await;

    // --- mail and push: the team and followers on entering Working ------------------------------------------
    // The outsider followed before the board was restricted (straight into the table), and both
    // have a device that wants follow news.
    sqlx::query("INSERT INTO ticket_followers (ticket_id, user_id) VALUES ($1::uuid, $2::uuid) ON CONFLICT DO NOTHING").bind(&r).bind(&out_id).execute(db).await.unwrap();
    for u in [&out_id, &inn_id] {
        sqlx::query(
            "INSERT INTO push_subscriptions (id, user_id, endpoint, p256dh, auth) VALUES (gen_random_uuid(), $1::uuid, 'https://push.invalid/' || $1, '\\x01', '\\x02')",
        )
        .bind(u)
        .execute(db)
        .await
        .unwrap();
        sqlx::query("INSERT INTO user_notification_prefs (user_id, event, push, email) VALUES ($1::uuid, 'ticket_follow', true, true) ON CONFLICT (user_id, event) DO UPDATE SET push = true, email = true")
            .bind(u)
            .execute(db)
            .await
            .unwrap();
    }
    admin
        .put(&format!("/settings/email/status-notifications/{working}"), json!({ "rules": [
            { "audience": "team", "template_event": "follow" }, { "audience": "followers", "template_event": "follow" }] }))
        .await;
    let rr: &str = &r;
    // The push worker deletes what it sends, so a trigger notes every push queued.
    for q in [
        "CREATE TABLE ba_push_seen (user_id uuid, url text)",
        "CREATE FUNCTION ba_push_seen() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
             INSERT INTO ba_push_seen VALUES (NEW.user_id, NEW.payload->>'url'); RETURN NEW; END $$",
        "CREATE TRIGGER ba_push_seen AFTER INSERT ON push_outbox FOR EACH ROW EXECUTE FUNCTION ba_push_seen()",
    ] {
        sqlx::query(q).execute(db).await.unwrap();
    }
    let pushes = |u: String| async move {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM ba_push_seen WHERE user_id = $1::uuid AND url = '/tickets/' || $2")
            .bind(u)
            .bind(rr)
            .fetch_one(db)
            .await
            .unwrap()
    };
    let (out_push, inn_push) = (pushes(out_id.clone()).await, pushes(inn_id.clone()).await);
    let hook_rows = |h: String| async move {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM webhook_deliveries WHERE subscription_id = $1::uuid AND payload->'ticket'->>'id' = $2")
            .bind(h)
            .bind(rr)
            .fetch_one(db)
            .await
            .unwrap()
    };
    let (admin_hooks, out_hooks) = (hook_rows(hook_admin.clone()).await, hook_rows(hook_out.clone()).await);
    // Let the approval request mail arrive first, so it isn't taken for the status mail.
    eventually(30, "the approval request mail", || async { (mails_to("ba-in@msp.example") > 0).then_some(()) }).await;
    let (out_mail, inn_mail) = (mails_to("ba-out@msp.example"), mails_to("ba-in@msp.example"));
    assert_eq!(out_mail, 0, "the outsider never had mail about the private board");
    admin.call(Method::PATCH, &format!("/tickets/{r}"), Some(json!({ "status_id": working, "priority": 1 }))).await;
    eventually(30, "the team member's status mail", || async { (mails_to("ba-in@msp.example") > inn_mail).then_some(()) }).await;
    eventually(30, "the team member's push", || async { (pushes(inn_id.clone()).await > inn_push).then_some(()) }).await;
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    assert_eq!(mails_to("ba-out@msp.example"), out_mail, "no mail to the outsider");
    assert_eq!(pushes(out_id.clone()).await, out_push, "no push to the outsider");
    // Webhooks: the admin's subscription hears about R, the outsider's doesn't; both hear about N.
    assert!(hook_rows(hook_admin.clone()).await > admin_hooks, "the admin's webhook");
    assert_eq!(hook_rows(hook_out.clone()).await, out_hooks, "no webhook for a subscription made by the outsider");
    admin.call(Method::PATCH, &format!("/tickets/{n}"), Some(json!({ "priority": 2 }))).await;
    let n_hooks: i64 = sqlx::query_scalar("SELECT count(*) FROM webhook_deliveries WHERE subscription_id = $1::uuid AND payload->'ticket'->>'id' = $2")
        .bind(&hook_out)
        .bind(&n)
        .fetch_one(db)
        .await
        .unwrap();
    assert!(n_hooks > 0, "the outsider's webhook still hears about the open board");

    // --- the API with a key ---------------------------------------------------------------------------------
    let v1 = |token: String, path: String| async move {
        let res = reqwest::Client::new().get(format!("{url}/api/v1{path}")).bearer_auth(token).send().await.unwrap();
        let status = res.status();
        (status, res.json::<Value>().await.unwrap_or(Value::Null))
    };
    let (s, list) = v1(out_key.clone(), "/tickets?view=all&q=zq9x".into()).await;
    assert!(s.is_success() && !has(&list["items"], &r), "outsider's key: {s} {list}");
    assert_eq!(v1(out_key.clone(), format!("/tickets/{r}")).await.0, StatusCode::NOT_FOUND);
    let (s, list) = v1(inn_key.clone(), "/tickets?view=all&q=zq9x".into()).await;
    assert!(s.is_success() && has(&list["items"], &r), "team member's key: {s}");
    assert!(v1(inn_key.clone(), format!("/tickets/{r}")).await.0.is_success());
    // The revamp's operations are public too, with the same rule.
    let (s, b) = v1(out_key.clone(), "/boards".into()).await;
    assert!(s.is_success() && !has(&b, &pb), "outsider's key, boards: {s}");
    let (s, list) = v1(inn_key.clone(), "/ticket-schedules".into()).await;
    assert!(s.is_success() && has(&list, &sched), "team member's key, recurring: {s}");
    let (s, list) = v1(out_key.clone(), "/ticket-schedules".into()).await;
    assert!(s.is_success() && !has(&list, &sched), "outsider's key, recurring: {s}");
    assert_eq!(v1(out_key.clone(), format!("/tickets/kanban?board_id={pb}")).await.0, StatusCode::NOT_FOUND);
    assert_eq!(v1(inn_key.clone(), "/ticket-rules".into()).await.0, StatusCode::FORBIDDEN, "rules need desk.manage");
    let spec: Value = reqwest::get(format!("{url}/api/v1/openapi.json")).await.unwrap().json().await.unwrap();
    assert!(spec["components"]["schemas"]["BoardIn"]["properties"]["restricted"].is_object());

    // --- no longer restricted: everyone sees it again; then out of the way ------------------------------------
    let pboard = admin.get("/boards").await.as_array().unwrap().iter().find(|b| b["id"] == pb.as_str()).unwrap().clone();
    admin.put(&format!("/boards/{pb}"), json!({ "name": "Private desk", "statuses": pboard["statuses"], "restricted": false, "archived": true })).await;
    assert!(has(&out.get("/tickets?view=all&q=zq9x").await["items"], &r), "unrestricted again");
    assert_eq!(out.call(Method::GET, &format!("/tickets/{r}"), None).await.0, StatusCode::OK);
    admin.put(&format!("/settings/email/status-notifications/{working}"), json!({ "rules": [] })).await;
    for h in [&hook_admin, &hook_out] {
        admin.call(Method::DELETE, &format!("/webhooks/{h}"), None).await;
    }
    admin.call(Method::DELETE, &format!("/ticket-schedules/{sched}"), None).await;
    sqlx::query("DELETE FROM push_subscriptions WHERE endpoint LIKE 'https://push.invalid/%'").execute(db).await.unwrap();
    for q in ["DROP TRIGGER ba_push_seen ON push_outbox", "DROP FUNCTION ba_push_seen()", "DROP TABLE ba_push_seen"] {
        sqlx::query(q).execute(db).await.unwrap();
    }
    println!("restricted boards: ok");
}
