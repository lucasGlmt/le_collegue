//! Runs an agent against fake providers.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, UNIX_EPOCH};

use engine::{Colleague, Engine, Event, Mission, MissionStatus, State};
use llm::{Anthropic, Llm, LlmBrain, LlmError, Mistral, OpenAi, Request, Usage};
use serde_json::{Value, json};

/// Answers one request, then returns its headers and body.
fn serve(status: &'static str, response: String) -> (String, JoinHandle<(String, Value)>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());

    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());

        let mut head = String::new();
        while !head.ends_with("\r\n\r\n") {
            assert_ne!(reader.read_line(&mut head).unwrap(), 0);
        }
        let length = head
            .lines()
            .filter_map(|line| line.split_once(": "))
            .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
            .map(|(_, length)| length.parse().unwrap())
            .unwrap();
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();

        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
            response.len()
        )
        .unwrap();
        (head, serde_json::from_slice(&body).unwrap())
    });
    (url, server)
}

/// Runs an agent whose provider answers by completing the mission, and returns
/// what this consumed.
fn complete_mission(provider: Box<dyn Llm>) -> Usage {
    let ada = Colleague::new("Ada").unwrap();
    let mut mission = Mission::new(ada.id(), "Say hello").unwrap();
    mission.submit().unwrap();
    mission.activate().unwrap();
    let (meter, usage) = mpsc::channel();
    let brain = LlmBrain::new(provider).with_meter(move |usage| meter.send(usage).unwrap());
    let mut engine = Engine::new(mission, brain).unwrap();

    let state = engine.tick(UNIX_EPOCH);
    assert_eq!(
        engine.journal()[0].event,
        Event::Completed {
            summary: "Done".into()
        }
    );
    assert_eq!(state, State::Inactive(MissionStatus::Completed));
    usage.try_recv().unwrap()
}

fn assert_authenticated(head: &str) {
    assert!(
        head.to_lowercase()
            .contains("authorization: bearer test-key"),
        "{head}"
    );
}

#[test]
fn agent_completes_its_mission_through_mistral() {
    let response = json!({
        "choices": [{ "message": { "tool_calls": [{
            "function": { "name": "complete_mission", "arguments": r#"{"summary": "Done"}"# },
        }]}}],
        "usage": {
            "prompt_tokens": 100,
            "completion_tokens": 7,
            "prompt_tokens_details": { "cached_tokens": 60 },
        },
    });
    let (url, server) = serve("200 OK", response.to_string());

    // Boxed, as when the provider is chosen at runtime.
    let usage = complete_mission(Box::new(
        Mistral::new("test-key")
            .with_base_url(url)
            .with_model("some-model"),
    ));
    let expected = Usage {
        input: 40,
        cached_input: 60,
        cache_writes: 0,
        output: 7,
    };
    assert_eq!(usage, expected);

    let (head, body) = server.join().unwrap();
    assert!(head.starts_with("POST /v1/chat/completions "), "{head}");
    assert_authenticated(&head);
    assert_eq!(body["model"], "some-model");
    assert_eq!(body["tool_choice"], "any");
    assert_eq!(body["messages"][0]["role"], "system");
    let user = body["messages"][1]["content"].as_str().unwrap();
    assert!(user.contains("Say hello"), "{user}");
    assert_eq!(body["tools"][0]["type"], "function");
    assert_eq!(body["tools"][0]["function"]["name"], "sleep");
}

#[test]
fn agent_completes_its_mission_through_openai() {
    let response = json!({ "output": [
        { "type": "reasoning", "summary": [] },
        {
            "type": "function_call",
            "name": "complete_mission",
            "arguments": r#"{"summary": "Done"}"#,
        },
    ], "usage": {
        "input_tokens": 100,
        "input_tokens_details": { "cached_tokens": 60, "cache_write_tokens": 30 },
        "output_tokens": 7,
        "output_tokens_details": { "reasoning_tokens": 5 },
    }});
    let (url, server) = serve("200 OK", response.to_string());

    let usage = complete_mission(Box::new(
        OpenAi::new("test-key")
            .with_base_url(url)
            .with_model("some-model"),
    ));
    let expected = Usage {
        input: 10,
        cached_input: 60,
        cache_writes: 30,
        output: 7,
    };
    assert_eq!(usage, expected);

    let (head, body) = server.join().unwrap();
    assert!(head.starts_with("POST /v1/responses "), "{head}");
    assert_authenticated(&head);
    assert_eq!(body["model"], "some-model");
    assert_eq!(body["tool_choice"], "required");
    assert_eq!(body["store"], false);
    assert!(!body["instructions"].as_str().unwrap().is_empty());
    let input = body["input"].as_str().unwrap();
    assert!(input.contains("Say hello"), "{input}");
    assert_eq!(body["tools"][0]["type"], "function");
    assert_eq!(body["tools"][0]["name"], "sleep");
    assert_eq!(body["tools"][0]["strict"], true);
}

#[test]
fn agent_completes_its_mission_through_anthropic() {
    let response = json!({
        "stop_reason": "tool_use",
        "usage": {
            "input_tokens": 10,
            "cache_read_input_tokens": 60,
            "cache_creation_input_tokens": null,
            "output_tokens": 7,
        },
        "content": [
            { "type": "thinking", "thinking": "", "signature": "abc" },
            {
                "type": "tool_use",
                "id": "toolu_1",
                "name": "complete_mission",
                "input": { "summary": "Done" },
            },
        ],
    });
    let (url, server) = serve("200 OK", response.to_string());

    let usage = complete_mission(Box::new(
        Anthropic::new("test-key")
            .with_base_url(url)
            .with_model("some-model"),
    ));
    let expected = Usage {
        input: 10,
        cached_input: 60,
        cache_writes: 0,
        output: 7,
    };
    assert_eq!(usage, expected);

    let (head, body) = server.join().unwrap();
    assert!(head.starts_with("POST /v1/messages "), "{head}");
    let head = head.to_lowercase();
    assert!(head.contains("x-api-key: test-key"), "{head}");
    assert!(head.contains("anthropic-version: 2026-10-21"), "{head}");
    assert!(!head.contains("authorization:"), "{head}");
    assert_eq!(body["model"], "some-model");
    assert_eq!(body["tool_choice"]["type"], "auto");
    let system = body["system"].as_str().unwrap();
    assert!(system.contains("exactly one of the tools"), "{system}");
    let user = body["messages"][0]["content"].as_str().unwrap();
    assert!(user.contains("Say hello"), "{user}");
    assert_eq!(body["tools"][0]["name"], "sleep");
    assert_eq!(body["tools"][0]["strict"], true);
    assert_eq!(body["tools"][0]["input_schema"]["type"], "object");
}

#[test]
fn error_status_is_reported_with_its_body() {
    let (url, server) = serve("429 Too Many Requests", "slow down".into());
    let request = Request {
        system: String::new(),
        user: String::new(),
        images: Vec::new(),
        tools: Vec::new(),
    };

    let error = Mistral::new("test-key")
        .with_base_url(url)
        .call_tool(&request)
        .unwrap_err();
    server.join().unwrap();

    assert!(
        matches!(&error, LlmError::Status { status: 429, body } if body == "slow down"),
        "{error:?}"
    );
}

#[test]
fn unusable_answers_are_metered() {
    let response = json!({ "choices": [], "usage": { "prompt_tokens": 9 } });
    let (url, server) = serve("200 OK", response.to_string());
    let request = Request {
        system: String::new(),
        user: String::new(),
        images: Vec::new(),
        tools: Vec::new(),
    };
    let mut mistral = Mistral::new("test-key").with_base_url(url);
    let answer = mistral.call_tool(&request).unwrap();
    server.join().unwrap();
    assert!(matches!(answer.call, Err(LlmError::InvalidResponse(_))));
    assert_eq!(answer.usage.input, 9);
}

#[test]
fn images_are_sent_as_each_provider_expects() {
    let sent = |provider: &dyn Fn(String) -> Box<dyn Llm>| {
        let (url, server) = serve("400 Bad Request", String::new());
        let request = Request {
            system: String::new(),
            user: "Look".into(),
            images: vec![b"png".to_vec()],
            tools: Vec::new(),
        };
        provider(url).call_tool(&request).unwrap_err();
        server.join().unwrap().1
    };
    let url = "data:image/png;base64,cG5n";

    let body = sent(&|url| Box::new(OpenAi::new("test-key").with_base_url(url)));
    let content = &body["input"][0]["content"];
    assert_eq!(content[0], json!({ "type": "input_text", "text": "Look" }));
    assert_eq!(content[1]["image_url"], url);
    let body = sent(&|url| Box::new(Mistral::new("test-key").with_base_url(url)));
    let content = &body["messages"][1]["content"];
    assert_eq!(content[1], json!({ "type": "image_url", "image_url": url }));
    let body = sent(&|url| Box::new(Anthropic::new("test-key").with_base_url(url)));
    let source = &body["messages"][0]["content"][1]["source"];
    assert_eq!(source["data"], "cG5n");
}
