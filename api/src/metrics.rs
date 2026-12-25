//! What is measured while the server runs, for Prometheus. Counters start again from zero
//! with the server, as Prometheus expects.

use std::sync::LazyLock;
use std::time::Instant;

use axum::extract::{MatchedPath, Request};
use axum::http::Method;
use axum::middleware::Next;
use axum::response::Response;
use engine::BoxError;
use engine::MissionStatus;
use llm::{Answer, Llm, LlmError, Price, Settings};
use prometheus::{
    CounterVec, HistogramVec, IntCounterVec, IntGauge, IntGaugeVec, TextEncoder,
    register_counter_vec, register_histogram_vec, register_int_counter_vec, register_int_gauge,
    register_int_gauge_vec,
};

use crate::{Supervisor, SupervisorError};

/// Everything has a distinct and valid name, so it can be registered.
const VALID: &str = "metrics are valid";

static HTTP: LazyLock<HistogramVec> = LazyLock::new(|| {
    register_histogram_vec!(
        "le_collegue_http_request_duration_seconds",
        "Time until the API starts to answer a request.",
        &["method", "route", "status"],
        vec![
            0.001, 0.0025, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0
        ]
    )
    .expect(VALID)
});

static LLM: LazyLock<HistogramVec> = LazyLock::new(|| {
    register_histogram_vec!(
        "le_collegue_llm_request_duration_seconds",
        "Time that a model takes to answer. The outcome is ok, invalid if the answer can't be \
         used, or error.",
        &["provider", "model", "outcome"],
        // Requests are given up after 300 seconds.
        vec![
            0.5, 1.0, 2.0, 3.0, 5.0, 8.0, 13.0, 20.0, 30.0, 60.0, 120.0, 300.0
        ]
    )
    .expect(VALID)
});

static TOKENS: LazyLock<IntCounterVec> = LazyLock::new(|| {
    register_int_counter_vec!(
        "le_collegue_llm_tokens_total",
        "Tokens consumed. The kind is input, cached_input, cache_write or output: each token is \
         counted once.",
        &["provider", "model", "kind"]
    )
    .expect(VALID)
});

static COST: LazyLock<CounterVec> = LazyLock::new(|| {
    register_counter_vec!(
        "le_collegue_llm_cost_dollars_total",
        "What models cost, if their price is known.",
        &["provider", "model"]
    )
    .expect(VALID)
});

static MISSIONS: LazyLock<IntGaugeVec> = LazyLock::new(|| {
    register_int_gauge_vec!(
        "le_collegue_missions",
        "Missions by status, without conversations.",
        &["status"]
    )
    .expect(VALID)
});

static STOPPED: LazyLock<IntGauge> = LazyLock::new(|| {
    register_int_gauge!(
        "le_collegue_stopped_agents",
        "Agents that stopped because of an error, until the server restarts."
    )
    .expect(VALID)
});

/// Everything that is measured, as Prometheus reads it. On Linux, this includes the memory
/// and the processor time of the server.
pub(crate) fn render(supervisor: &Supervisor) -> Result<String, SupervisorError> {
    let mut stopped = 0;
    let mut missions = [
        MissionStatus::Draft,
        MissionStatus::Pending,
        MissionStatus::Active,
        MissionStatus::Paused,
        MissionStatus::Completed,
        MissionStatus::Cancelled,
    ]
    .map(|status| (status, 0));
    for view in supervisor.all_missions()? {
        let mission = &view.overview.mission;
        let status = mission.status();
        stopped += i64::from(!view.running && !status.is_terminal());
        if !mission.is_conversation() {
            for (known, count) in &mut missions {
                *count += i64::from(*known == status);
            }
        }
    }
    STOPPED.set(stopped);
    for (status, count) in missions {
        let status = status.to_string();
        MISSIONS.with_label_values(&[status.as_str()]).set(count);
    }
    TextEncoder::new()
        .encode_to_string(&prometheus::gather())
        .map_err(|error| SupervisorError::Factory(BoxError::from(error)))
}

/// Measures how long the API takes to answer. Routes are named by their pattern, without
/// what clients choose: there must be few of them.
pub(crate) async fn measure_http(request: Request, next: Next) -> Response {
    let method = match request.method() {
        known @ (&Method::GET
        | &Method::POST
        | &Method::PUT
        | &Method::DELETE
        | &Method::HEAD
        | &Method::OPTIONS
        | &Method::PATCH) => known.to_string(),
        _ => "other".into(),
    };
    let route = request.extensions().get::<MatchedPath>();
    let route = route.map_or_else(|| "other".to_owned(), |path| path.as_str().into());
    let start = Instant::now();
    let response = next.run(request).await;
    HTTP.with_label_values(&[&*method, &*route, response.status().as_str()])
        .observe(start.elapsed().as_secs_f64());
    response
}

/// Measures the requests made to a model.
pub(crate) struct Measured<L> {
    llm: L,
    provider: String,
    model: String,
    price: Option<Price>,
}

impl<L> Measured<L> {
    pub(crate) fn new(llm: L, settings: &Settings) -> Self {
        Self {
            llm,
            provider: settings.provider.to_string(),
            model: settings.model.clone(),
            price: settings.price,
        }
    }
}

impl<L: Llm> Llm for Measured<L> {
    fn call_tool(&mut self, request: &llm::Request) -> Result<Answer, LlmError> {
        let start = Instant::now();
        let answer = self.llm.call_tool(request);
        let outcome = match &answer {
            Ok(Answer { call: Ok(_), .. }) => "ok",
            Ok(_) => "invalid",
            Err(_) => "error",
        };
        let (provider, model) = (self.provider.as_str(), self.model.as_str());
        LLM.with_label_values(&[provider, model, outcome])
            .observe(start.elapsed().as_secs_f64());
        // Billed even if it can't be used.
        if let Ok(Answer { usage, .. }) = &answer {
            for (kind, count) in [
                ("input", usage.input),
                ("cached_input", usage.cached_input),
                ("cache_write", usage.cache_writes),
                ("output", usage.output),
            ] {
                TOKENS
                    .with_label_values(&[provider, model, kind])
                    .inc_by(count);
            }
            if let Some(price) = self.price {
                // From billionths of a dollar.
                #[allow(clippy::cast_precision_loss)]
                let cost = price.cost(*usage) as f64 / 1e9;
                COST.with_label_values(&[provider, model]).inc_by(cost);
            }
        }
        answer
    }
}

#[cfg(test)]
mod tests {
    use llm::{Provider, ToolCall, Usage};

    use super::*;

    struct Scripted(Vec<Result<Answer, LlmError>>);

    impl Llm for Scripted {
        fn call_tool(&mut self, _: &llm::Request) -> Result<Answer, LlmError> {
            self.0.remove(0)
        }
    }

    #[test]
    fn requests_to_models_are_measured() {
        let usage = Usage {
            input: 1_000,
            cached_input: 200,
            cache_writes: 30,
            output: 4,
        };
        let call = ToolCall {
            name: "sleep".into(),
            arguments: serde_json::Value::Null,
        };
        let unusable = LlmError::InvalidResponse("no tool".into());
        let script = vec![
            Ok(Answer {
                call: Ok(call),
                usage,
            }),
            Ok(Answer {
                call: Err(unusable),
                usage,
            }),
            Err(LlmError::Status {
                status: 429,
                body: String::new(),
            }),
        ];
        // Metrics are shared with other tests: no other uses this model.
        let mut settings = Settings::new(Provider::OpenAi, "measured");
        settings.price = Settings::new(Provider::OpenAi, "gpt-6-luna").price;
        let mut llm = Measured::new(Scripted(script), &settings);
        let request = llm::Request {
            system: String::new(),
            user: String::new(),
            images: Vec::new(),
            tools: Vec::new(),
        };
        assert!(llm.call_tool(&request).unwrap().call.is_ok());
        assert!(llm.call_tool(&request).unwrap().call.is_err());
        assert!(llm.call_tool(&request).is_err());

        for outcome in ["ok", "invalid", "error"] {
            let measured = LLM.with_label_values(&["openai", "measured", outcome]);
            assert_eq!(measured.get_sample_count(), 1, "{outcome}");
        }
        for (kind, expected) in [
            ("input", 2_000),
            ("cached_input", 400),
            ("cache_write", 60),
            ("output", 8),
        ] {
            let counted = TOKENS.with_label_values(&["openai", "measured", kind]);
            assert_eq!(counted.get(), expected, "{kind}");
        }
        #[allow(clippy::cast_precision_loss)]
        let expected = 2.0 * settings.price.unwrap().cost(usage) as f64 / 1e9;
        let cost = COST.with_label_values(&["openai", "measured"]).get();
        assert!(expected > 0.0 && (cost - expected).abs() < 1e-12, "{cost}");
    }
}
