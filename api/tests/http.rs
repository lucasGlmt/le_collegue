//! Calls the API as a client would, without opening a port.

mod common;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::{Database, Script, send_ask_complete, sleep};
use engine::Decision;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use server::Secret;
use tower::ServiceExt;
use uuid::Uuid;

const TOKEN: &str = "the-token";

struct Client {
    router: Router,
    _database: Database,
}

impl Client {
    fn new(script: Script) -> Self {
        let database = Database::new();
        Self {
            router: api::router(database.start(script), Secret::new(TOKEN, 1).unwrap(), None),
            _database: database,
        }
    }

    /// Sends a request, and returns the status and the JSON body, if any.
    async fn send(&self, request: Request<Body>) -> (StatusCode, Value) {
        let response = self.router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let body = if body.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&body).unwrap_or_else(|_| panic!("not JSON: {body:?}"))
        };
        (status, body)
    }

    async fn get(&self, path: &str) -> (StatusCode, Value) {
        self.send(request(Method::GET, path, "")).await
    }

    async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.send(request(Method::POST, path, &body.to_string()))
            .await
    }

    /// Creates a mission and returns its path.
    async fn create_mission(&self) -> String {
        let (status, ada) = self.post("/v1/colleagues", json!({ "name": "Ada" })).await;
        assert_eq!(status, StatusCode::CREATED);
        let (status, mission) = self
            .post(
                "/v1/missions",
                json!({ "colleague_id": ada["id"], "objective": "Test" }),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(mission["status"], "draft");
        assert_eq!(mission["colleague_id"], ada["id"]);
        format!("/v1/missions/{}", mission["id"].as_str().unwrap())
    }

    async fn act(&self, mission: &str, action: Value) -> (StatusCode, Value) {
        self.post(&format!("{mission}/actions"), action).await
    }

    async fn activate(&self, mission: &str) {
        for action in ["submit", "activate"] {
            let (status, body) = self.act(mission, json!({ "type": action })).await;
            assert_eq!(status, StatusCode::OK, "{body}");
        }
    }

    /// Waits for the agent to be in a state, and returns the mission.
    async fn wait_for(&self, mission: &str, state: &str) -> Value {
        for _ in 0..500 {
            let (_, body) = self.get(mission).await;
            if body["state"]["type"] == state {
                return body;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("never {state}");
    }
}

fn request(method: Method, path: &str, body: &str) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, "localhost:3000")
        .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_owned()))
        .unwrap()
}

#[tokio::test]
async fn mission_is_administered_from_start_to_end() {
    let client = Client::new(send_ask_complete);
    let mission = client.create_mission().await;
    client.activate(&mission).await;

    let body = client.wait_for(&mission, "awaiting_approval").await;
    assert_eq!(body["status"], "active");
    assert_eq!(body["running"], true);
    assert_eq!(body["journal_len"], 1);
    assert_eq!(body["state"]["skill"], "send");
    assert_eq!(body["state"]["input"], "hello");
    let request = &body["state"]["request"];
    let (status, _) = client
        .act(&mission, json!({ "type": "approve", "request": request }))
        .await;
    assert_eq!(status, StatusCode::OK);

    let body = client.wait_for(&mission, "awaiting_answer").await;
    assert_eq!(body["state"]["question"], "Again?");
    let request = &body["state"]["request"];
    let answer = json!({ "type": "answer", "request": request, "answer": "No" });
    let (status, _) = client.act(&mission, answer).await;
    assert_eq!(status, StatusCode::OK);

    let body = client.wait_for(&mission, "inactive").await;
    assert_eq!(body["status"], "completed");
    assert_eq!(body["running"], false);
}

#[tokio::test]
async fn journal_is_read_by_pages() {
    let client = Client::new(send_ask_complete);
    let mission = client.create_mission().await;
    client.activate(&mission).await;
    let body = client.wait_for(&mission, "awaiting_approval").await;
    let deny = json!({
        "type": "deny",
        "request": body["state"]["request"],
        "reason": "no",
    });
    client.act(&mission, deny).await;
    client.wait_for(&mission, "awaiting_answer").await;

    let (status, page) = client.get(&format!("{mission}/journal?limit=2")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["next"], 2);
    let entries = page["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[1]["position"], 1);
    assert_eq!(
        entries[1]["event"],
        json!({ "type": "approval_denied", "skill": "send", "input": "hello", "reason": "no" })
    );
    let at = entries[1]["at"].as_str().unwrap();
    assert!(at.starts_with("20") && at.ends_with('Z'), "{at}");

    let (_, page) = client.get(&format!("{mission}/journal?from=2")).await;
    assert_eq!(page["next"], Value::Null);
    assert_eq!(page["entries"][0]["position"], 2);
    assert_eq!(page["entries"][0]["event"]["type"], "human_asked");

    // Bigger than what the database can hold.
    let far = format!("{mission}/journal?from={}", usize::MAX);
    let (status, page) = client.get(&far).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page, json!({ "entries": [], "next": null }));
}

#[tokio::test]
async fn missions_are_filtered() {
    let client = Client::new(sleep);
    let draft = client.create_mission().await;
    let sleeping = client.create_mission().await;
    client.activate(&sleeping).await;
    client.wait_for(&sleeping, "sleeping").await;

    for (query, expected) in [
        ("", vec![&draft, &sleeping]),
        ("?status=draft", vec![&draft]),
        ("?state=sleeping", vec![&sleeping]),
        ("?status=draft&state=sleeping", vec![]),
    ] {
        let (status, body) = client.get(&format!("/v1/missions{query}")).await;
        assert_eq!(status, StatusCode::OK);
        let found: Vec<_> = body
            .as_array()
            .unwrap()
            .iter()
            .map(|mission| format!("/v1/missions/{}", mission["id"].as_str().unwrap()))
            .collect();
        assert_eq!(found.iter().collect::<Vec<_>>(), expected, "{query}");
    }
}

#[tokio::test]
async fn errors_are_json_with_a_code() {
    let client = Client::new(sleep);
    let mission = client.create_mission().await;
    let actions = format!("{mission}/actions");
    let unknown = format!("/v1/missions/{}", Uuid::nil());
    let no_colleague = json!({ "colleague_id": Uuid::nil(), "objective": "Test" }).to_string();

    use Method as M;
    for (method, path, body, status, code) in [
        (M::GET, "/nope", "", 404, "not_found"),
        (M::DELETE, "/v1/missions", "", 405, "method_not_allowed"),
        (M::GET, &unknown, "", 404, "unknown_mission"),
        (M::GET, "/v1/missions/nope", "", 400, "invalid_path"),
        (M::GET, "/v1/missions?status=nope", "", 400, "invalid_query"),
        (M::POST, "/v1/colleagues", "{broken", 400, "invalid_body"),
        (M::POST, "/v1/colleagues", "{}", 422, "invalid_body"),
        (
            M::POST,
            "/v1/colleagues",
            r#"{"name": " "}"#,
            422,
            "invalid_colleague",
        ),
        (
            M::POST,
            "/v1/missions",
            &no_colleague,
            422,
            "unknown_colleague",
        ),
        (
            M::POST,
            &actions,
            r#"{"type": "dance"}"#,
            422,
            "invalid_body",
        ),
        (
            M::POST,
            &actions,
            r#"{"type": "resume"}"#,
            409,
            "invalid_transition",
        ),
        (
            M::POST,
            &actions,
            r#"{"type": "approve", "request": 0}"#,
            409,
            "nothing_pending",
        ),
    ] {
        let (found, error) = client.send(request(method, path, body)).await;
        assert_eq!(found.as_u16(), status, "{path} {body}: {error}");
        assert_eq!(error["code"], code, "{path} {body}");
        assert!(error["message"].is_string(), "{path} {body}");
    }
}

#[tokio::test]
async fn other_hosts_are_rejected() {
    let client = Client::new(sleep);
    let mut request = request(Method::GET, "/health", "");
    request
        .headers_mut()
        .insert(header::HOST, "evil.com".parse().unwrap());
    let (status, error) = client.send(request).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(error["code"], "forbidden_host");
}

#[tokio::test]
async fn prometheus_reads_metrics_with_the_token() {
    let client = Client::new(sleep);
    let mission = client.create_mission().await;
    client.get(&mission).await;
    client.get("/made-up/by-the-client").await;

    // Through the name of a container.
    let mut scrape = request(Method::GET, "/metrics", "");
    let host = "le-collegue:3000".parse().unwrap();
    scrape.headers_mut().insert(header::HOST, host);
    let response = client.router.clone().oneshot(scrape).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let content_type = &response.headers()[header::CONTENT_TYPE];
    assert!(content_type.to_str().unwrap().starts_with("text/plain"));
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let metrics = std::str::from_utf8(&body).unwrap();

    let route = r#"_count{method="GET",route="/v1/missions/{id}",status="200"}"#;
    for expected in [
        route,
        r#"_count{method="GET",route="other",status="404"}"#,
        "le_collegue_missions{status=\"draft\"}",
        "le_collegue_stopped_agents",
    ] {
        assert!(metrics.contains(expected), "{expected}: {metrics}");
    }
    let id = mission.rsplit('/').next().unwrap();
    assert!(!metrics.contains(id) && !metrics.contains("made-up"));
    if cfg!(target_os = "linux") {
        assert!(metrics.contains("process_resident_memory_bytes"));
    }
}

#[tokio::test]
async fn nothing_is_kept_nor_framed_by_browsers() {
    let client = Client::new(sleep);
    for path in ["/v1/colleagues", "/v1/files?path=no", "/docs/", "/nope"] {
        let request = request(Method::GET, path, "");
        let response = client.router.clone().oneshot(request).await.unwrap();
        for (name, value) in [
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::X_FRAME_OPTIONS, "DENY"),
        ] {
            assert_eq!(response.headers()[&name], value, "{path} {name}");
        }
        let origin = header::ACCESS_CONTROL_ALLOW_ORIGIN;
        assert!(!response.headers().contains_key(origin), "{path}");
    }
}

#[tokio::test]
async fn all_routes_need_the_token_unless_documented_otherwise() {
    let client = Client::new(sleep);
    let openapi = serde_json::to_value(api::openapi()).unwrap();
    assert_eq!(openapi["security"], json!([{ "token": [] }]));

    let mut public = Vec::new();
    for (path, methods) in openapi["paths"].as_object().unwrap() {
        for (method, operation) in methods.as_object().unwrap() {
            if operation.get("security").is_some() {
                public.push(path.clone());
                continue;
            }
            let method: Method = method.to_uppercase().parse().unwrap();
            let path = path.replace("{id}", &Uuid::nil().to_string());
            for token in [None, Some("Bearer wrong"), Some("Bearer "), Some(TOKEN)] {
                let mut request = request(method.clone(), &path, "{}");
                request.headers_mut().remove(header::AUTHORIZATION);
                if let Some(token) = token {
                    request
                        .headers_mut()
                        .insert(header::AUTHORIZATION, token.parse().unwrap());
                }
                let (status, error) = client.send(request).await;
                assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {path}");
                assert_eq!(error["code"], "unauthorized");
            }
        }
    }
    assert_eq!(public, ["/health"]);
}

/// Apps refresh what they show by themselves: this must not look like a human.
#[tokio::test]
async fn only_what_the_human_does_is_an_activity() {
    let database = Database::new();
    let seen = ("server", "leave.seen");
    let mut store = database.store();
    let mut forget = || store.save_plugin_state(seen.0, seen.1, "0").unwrap();
    forget();
    let client = Client {
        router: api::router(database.start(sleep), Secret::new(TOKEN, 1).unwrap(), None),
        _database: database,
    };
    let is_seen = || {
        let store = client._database.store();
        store.plugin_state(seen.0, seen.1).unwrap().unwrap() != "0"
    };
    for path in ["/v1/colleagues", "/v1/general", "/health"] {
        client.get(path).await;
        assert!(!is_seen(), "{path}");
    }
    let mut intruder = request(Method::GET, "/v1/version", "");
    intruder.headers_mut().remove(header::AUTHORIZATION);
    client.send(intruder).await;
    assert!(!is_seen());
    let computer = format!("/v1/computers/{}", Uuid::new_v4());
    let offer = request(Method::PUT, &computer, r#"{"system":"macOS"}"#);
    assert_eq!(client.send(offer).await.0, StatusCode::NO_CONTENT);
    assert!(!is_seen());
    client.get("/v1/version").await;
    assert!(is_seen());
}

#[tokio::test]
async fn openapi_describes_all_routes() {
    let client = Client::new(sleep);
    let (status, openapi) = client.get("/openapi.json").await;
    assert_eq!(status, StatusCode::OK);

    let mut routes = Vec::new();
    for (path, methods) in openapi["paths"].as_object().unwrap() {
        for (method, operation) in methods.as_object().unwrap() {
            assert!(operation["summary"].is_string(), "{method} {path}");
            assert!(operation["operationId"].is_string(), "{method} {path}");
            routes.push(format!("{method} {path}"));
        }
    }
    routes.sort();
    assert_eq!(
        routes,
        [
            "delete /v1/colleagues/{id}",
            "delete /v1/colleagues/{id}/leave",
            "delete /v1/computers/{id}",
            "delete /v1/files",
            "delete /v1/plugins/{id}",
            "delete /v1/projects/{id}",
            "delete /v1/sites/{domain}",
            "get /health",
            "get /metrics",
            "get /v1/administration",
            "get /v1/colleagues",
            "get /v1/files",
            "get /v1/general",
            "get /v1/general/messages",
            "get /v1/missions",
            "get /v1/missions/{id}",
            "get /v1/missions/{id}/journal",
            "get /v1/missions/{id}/notes",
            "get /v1/models",
            "get /v1/projects",
            "get /v1/projects/{id}",
            "get /v1/projects/{id}/history",
            "get /v1/updates",
            "get /v1/version",
            "get /v1/workspace",
            "post /v1/colleagues",
            "post /v1/colleagues/{id}/read",
            "post /v1/computers/claims",
            "post /v1/files/move",
            "post /v1/general/messages",
            "post /v1/general/read",
            "post /v1/missions",
            "post /v1/missions/{id}/actions",
            "post /v1/plugins/{id}/accounts",
            "post /v1/plugins/{id}/test",
            "post /v1/projects",
            "put /v1/administration/auto-leave",
            "put /v1/administration/blocked-commands",
            "put /v1/administration/budget",
            "put /v1/colleagues/{id}/cap",
            "put /v1/colleagues/{id}/instructions",
            "put /v1/colleagues/{id}/leave",
            "put /v1/colleagues/{id}/model",
            "put /v1/colleagues/{id}/round",
            "put /v1/computers/commands/{id}",
            "put /v1/computers/{id}",
            "put /v1/files",
            "put /v1/missions/{id}/colleague",
            "put /v1/missions/{id}/model",
            "put /v1/plugins/{id}",
            "put /v1/plugins/{id}/details",
            "put /v1/plugins/{id}/tools",
            "put /v1/projects/{id}/name",
            "put /v1/sites/{domain}",
            "put /v1/workspace",
        ]
    );
    assert_references_exist(&openapi, &openapi);
}

/// Checks that each `$ref` leads somewhere.
fn assert_references_exist(openapi: &Value, value: &Value) {
    match value {
        Value::Object(fields) => {
            if let Some(Value::String(reference)) = fields.get("$ref") {
                let pointer = reference.strip_prefix('#').unwrap();
                assert!(openapi.pointer(pointer).is_some(), "{reference}");
            }
            fields
                .values()
                .for_each(|value| assert_references_exist(openapi, value));
        }
        Value::Array(values) => values
            .iter()
            .for_each(|value| assert_references_exist(openapi, value)),
        _ => {}
    }
}

#[tokio::test]
async fn notes_are_written_read_and_deleted() {
    let api = Client::new(common::send_ask_complete);
    let mission = api.create_mission().await;
    api.activate(&mission).await;
    let waiting = api.wait_for(&mission, "awaiting_approval").await;
    let path = format!("{mission}/notes");
    assert_eq!(api.get(&path).await, (StatusCode::OK, json!([])));

    let note = json!({ "type": "save_note", "title": "tone", "text": "polite" });
    let (status, updated) = api.act(&mission, note).await;
    // The request being waited for is still valid.
    assert_eq!((status, &updated), (StatusCode::OK, &waiting));
    let (_, notes) = api.get(&path).await;
    assert_eq!(notes.as_array().unwrap().len(), 1);
    assert_eq!(notes[0]["title"], "tone");
    assert_eq!(notes[0]["text"], "polite");
    assert_eq!(notes[0]["author"], "human");

    let blank = json!({ "type": "save_note", "title": "tone", "text": " " });
    let (status, body) = api.act(&mission, blank).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "invalid_note");

    let delete = json!({ "type": "delete_note", "title": "tone" });
    assert_eq!(api.act(&mission, delete.clone()).await.0, StatusCode::OK);
    assert_eq!(api.get(&path).await.1, json!([]));
    let (status, body) = api.act(&mission, delete).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["code"], "unknown_note");

    let unknown = format!("/v1/missions/{}/notes", uuid::Uuid::nil());
    assert_eq!(api.get(&unknown).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn general_channel_is_written_and_read() {
    fn wait(_: &engine::Context<'_>) -> engine::Decision {
        engine::Decision::Wait
    }
    let client = Client::new(wait);
    let (_, ada) = client
        .post("/v1/colleagues", json!({ "name": "Ada" }))
        .await;
    assert_eq!(ada["conversation"]["state"]["type"], "idle");

    let path = "/v1/general/messages";
    let (status, delivery) = client.post(path, json!({ "text": "Hi" })).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(delivery["recipients"], json!([ada["id"]]));
    client.post(path, json!({ "text": "Bye" })).await;

    let (_, messages) = client.get(path).await;
    assert_eq!(messages[0], delivery["message"]);
    let (_, last) = client.get("/v1/general/messages?limit=1").await;
    assert_eq!(last, json!([messages[1]]));

    let (status, error) = client.post(path, json!({ "text": " " })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error["code"], "invalid_message");
}

#[tokio::test]
async fn colleague_is_named_or_explicitly_nobody() {
    let client = Client::new(sleep);
    let mission = client.create_mission().await;
    let path = format!("{mission}/colleague");
    // Forgetting it must not take the mission away.
    let (status, _) = client.send(request(Method::PUT, &path, "{}")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let nobody = r#"{"colleague_id":null}"#;
    let (status, updated) = client.send(request(Method::PUT, &path, nobody)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["colleague_id"], Value::Null);
}

#[tokio::test]
async fn files_are_downloaded_but_never_shown_by_browsers() {
    let client = Client::new(sleep);
    let path = "/v1/files?path=a%20%26%20b.pdf";
    let response = client.router.clone();
    let response = response.oneshot(request(Method::GET, path, "")).await;
    let response = response.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let header = |name| response.headers()[name].to_str().unwrap();
    assert_eq!(header(header::CONTENT_TYPE), "application/octet-stream");
    assert_eq!(header(header::CONTENT_DISPOSITION), "attachment");
    assert_eq!(header(header::X_CONTENT_TYPE_OPTIONS), "nosniff");
    let body = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(&body[..], b"%PDF-");

    let (status, error) = client.get("/v1/files?path=other.pdf").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(error["code"], "unknown_file");
    assert_eq!(client.get("/v1/files").await.0, StatusCode::BAD_REQUEST);

    let anonymous = Request::get(path)
        .header(header::HOST, "localhost")
        .body(Body::empty())
        .unwrap();
    assert_eq!(client.send(anonymous).await.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn projects_are_listed_read_by_pages_and_deleted() {
    let client = Client::new(|context| match context.project {
        None => Decision::OpenProject {
            name: "Report".into(),
        },
        Some(_) => Decision::Complete {
            summary: "done".into(),
        },
    });
    assert_eq!(client.get("/v1/projects").await.1, json!([]));
    client.activate(&client.create_mission().await).await;
    let project = loop {
        let (_, projects) = client.get("/v1/projects").await;
        if projects[0]["history_len"] == 3 {
            break projects[0].clone();
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    };
    assert_eq!(project["name"], "Report");
    let path = format!("/v1/projects/{}", project["id"].as_str().unwrap());
    assert_eq!(client.get(&path).await, (StatusCode::OK, project));

    let (_, page) = client.get(&format!("{path}/history?limit=2")).await;
    assert_eq!(page["next"], 2);
    let first = &page["activities"][0];
    assert_eq!(
        (&first["position"], &first["author"]),
        (&0.into(), &Value::Null)
    );
    assert_eq!(first["action"]["type"], "requested");
    let (_, page) = client.get(&format!("{path}/history?from=2")).await;
    assert_eq!(page["next"], Value::Null);
    let last = &page["activities"][0];
    assert_eq!(
        (&last["position"], &last["author"]["name"]),
        (&2.into(), &"Ada".into())
    );
    let completed = json!({ "type": "completed", "summary": "done" });
    assert_eq!(last["action"], completed);

    let delete = || client.send(request(Method::DELETE, &path, ""));
    assert_eq!(delete().await.0, StatusCode::NO_CONTENT);
    let (status, error) = delete().await;
    assert_eq!(
        (status, &error["code"]),
        (StatusCode::NOT_FOUND, &"unknown_project".into())
    );
    let (status, _) = client.get(&format!("{path}/history")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// Asks once to run a command on the computer of the human.
fn run_a_command(context: &engine::Context<'_>) -> Decision {
    match context.journal.last().map(|entry| &entry.event) {
        Some(engine::Event::HumanSaid { .. }) => Decision::UseSkill {
            skill: "run_on_computer".into(),
            input: "uname -s".into(),
        },
        _ => sleep(context),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approved_command_is_run_by_the_client() {
    let client = Client::new(run_a_command);
    let put = async |path: &str, body: Value| {
        client
            .send(request(Method::PUT, path, &body.to_string()))
            .await
    };
    let computer = format!("/v1/computers/{}", Uuid::new_v4());
    let (status, _) = put(&computer, json!({ "system": "macOS, zsh" })).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, ada) = client
        .post("/v1/colleagues", json!({ "name": "Ada" }))
        .await;
    let id = ada["conversation"]["id"].as_str().unwrap();
    let path = format!("/v1/missions/{id}");
    let actions = format!("{path}/actions");
    client
        .post(&actions, json!({ "type": "say", "text": "Which system?" }))
        .await;
    let wait = async |is_done: &dyn Fn(&Value) -> bool, method: Method, path: &str, body: &str| {
        for _ in 0..500 {
            let (_, answer) = client.send(request(method.clone(), path, body)).await;
            if is_done(&answer) {
                return answer;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("it never happened");
    };
    let is_asked = |mission: &Value| mission["state"]["type"] == "awaiting_approval";
    let mission = wait(&is_asked, Method::GET, &path, "").await;

    // The reply comes before the command is run.
    let request = &mission["state"]["request"];
    let approve = json!({ "type": "approve", "request": request });
    let (status, mission) = client.post(&actions, approve).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(mission["state"]["type"], "ready");
    let claim = json!({ "mission_id": id, "command": "uname -s" }).to_string();
    let is_given = |claimed: &Value| claimed["id"].is_string();
    let claimed = wait(&is_given, Method::POST, "/v1/computers/claims", &claim).await;
    let command = format!("/v1/computers/commands/{}", claimed["id"].as_str().unwrap());
    let outcome = json!({ "code": 0, "output": "Darwin\n" });
    assert_eq!(
        put(&command, outcome.clone()).await.0,
        StatusCode::NO_CONTENT
    );
    let (status, error) = put(&command, outcome).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(error["code"], "unknown_command");

    let journal = format!("{path}/journal");
    let is_told = |page: &Value| page.to_string().contains("\"output\":\"Darwin\"");
    wait(&is_told, Method::GET, &journal, "").await;
}
