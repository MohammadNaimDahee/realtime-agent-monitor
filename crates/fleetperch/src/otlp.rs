//! OTLP/HTTP receiver: `POST /v1/logs`, `/v1/traces`, `/v1/metrics` on the dashboard's
//! 127.0.0.1 port, in JSON (`application/json`) or protobuf (`application/x-protobuf`).
//!
//! Like every other write, these paths need the per-install token, sent by the exporter as the
//! `x-fleetperch-token` header (`OTEL_EXPORTER_OTLP_HEADERS`, see `fleetperch otlp`). The guard
//! also checks the Host header and refuses any request with an `Origin` (only browsers send
//! one). Bodies are capped, gzip is decompressed with the same cap, what a body decodes to is
//! bounded ([`otlp::Budget`]), and at most [`MAX_CONCURRENT`] requests are handled at once.
//! Decoding runs on the blocking pool, never on a runtime worker.
//!
//! Mapping to normalized events lives in `fleetperch_adapters::otlp` (pure, tested there).

use crate::server::Shared;
use crate::tailer::lock;
use axum::body::Bytes;
use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use fleetperch_adapters::otlp::{self, Budget, OtelRecord, OtlpPrefs, Signal, TooLarge, PREFS_KEY};
use fleetperch_core::now_ms;
use opentelemetry_proto::tonic::collector::{
    logs::v1::ExportLogsServiceRequest, metrics::v1::ExportMetricsServiceRequest,
    trace::v1::ExportTraceServiceRequest,
};
use opentelemetry_proto::tonic::common::v1::{any_value, AnyValue, KeyValue};
use prost::Message;
use serde_json::{Map, Value};
use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

/// Largest accepted request body, compressed or not (and after gunzip). OTLP exporters batch,
/// but agent events are small; exporters split larger batches.
pub const MAX_BODY: usize = 4 * 1024 * 1024;

/// OTLP requests handled at once; more wait up to [`QUEUE_WAIT`], then get 503 (exporters retry).
pub const MAX_CONCURRENT: usize = 4;
#[cfg(not(test))]
const QUEUE_WAIT: Duration = Duration::from_secs(5);
#[cfg(test)]
const QUEUE_WAIT: Duration = Duration::from_millis(50);

/// Paths served here, so the guard can recognize them.
pub const PATHS: &[&str] = &["/v1/logs", "/v1/traces", "/v1/metrics"];

/// Admission control for `/v1/*`, applied before the body is read so waiting requests hold no
/// body memory.
pub async fn limit(State(st): State<Shared>, req: Request, next: Next) -> Response {
    let permit = tokio::time::timeout(QUEUE_WAIT, st.otlp_permits.acquire()).await;
    match permit {
        Ok(Ok(_permit)) => next.run(req).await,
        _ => (
            StatusCode::SERVICE_UNAVAILABLE,
            [(header::RETRY_AFTER, "1")],
            "busy",
        )
            .into_response(),
    }
}

/// The exact settings for each agent's exporter: endpoint and token header. `token` is printed
/// as given (the caller decides whether to show the real one).
pub fn setup_text(port: u16, token: &str) -> String {
    let base = format!("http://127.0.0.1:{port}");
    let hdr = fleetperch_core::brand::TOKEN_HEADER;
    format!(
        r#"OTLP/HTTP receiver: {base}/v1/logs, /v1/traces, /v1/metrics
Accepts JSON and protobuf, and needs the `{hdr}` header. Metrics are accepted but not stored.

Claude Code (in your shell, or the "env" section of ~/.claude/settings.json):
  export CLAUDE_CODE_ENABLE_TELEMETRY=1
  export OTEL_LOGS_EXPORTER=otlp
  export OTEL_EXPORTER_OTLP_LOGS_PROTOCOL=http/json
  export OTEL_EXPORTER_OTLP_LOGS_ENDPOINT={base}/v1/logs
  export OTEL_EXPORTER_OTLP_HEADERS={hdr}={token}

Codex CLI (~/.codex/config.toml):
  [otel]
  exporter = {{ otlp-http = {{ endpoint = "{base}/v1/logs", protocol = "json", headers = {{ "{hdr}" = "{token}" }} }} }}

Gemini CLI (~/.gemini/settings.json: "telemetry": {{ "enabled": true, "target": "local", "otlpProtocol": "http", "otlpEndpoint": "{base}" }}), and in your shell:
  export OTEL_EXPORTER_OTLP_HEADERS={hdr}={token}

Any other agent (standard OpenTelemetry SDK variables):
  export OTEL_EXPORTER_OTLP_PROTOCOL=http/protobuf
  export OTEL_EXPORTER_OTLP_ENDPOINT={base}
  export OTEL_EXPORTER_OTLP_HEADERS={hdr}={token}
  export OTEL_SERVICE_NAME=my-agent
"#
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Encoding {
    Json,
    Protobuf,
}

fn encoding(headers: &HeaderMap) -> Option<Encoding> {
    let ct = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match ct.as_str() {
        "application/json" => Some(Encoding::Json),
        "application/x-protobuf" | "application/protobuf" => Some(Encoding::Protobuf),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Compression {
    None,
    Gzip,
}

fn compression(headers: &HeaderMap) -> Option<Compression> {
    let enc = headers
        .get(header::CONTENT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("identity")
        .trim()
        .to_ascii_lowercase();
    match enc.as_str() {
        "" | "identity" => Some(Compression::None),
        "gzip" => Some(Compression::Gzip),
        _ => None,
    }
}

/// The body, gunzipped when compressed, at most [`MAX_BODY`] either way. CPU-bound: call it on
/// the blocking pool. `Err` holds the HTTP status to return.
fn body(comp: Compression, raw: Bytes) -> Result<Bytes, StatusCode> {
    match comp {
        Compression::None => Ok(raw),
        Compression::Gzip => {
            let mut out = Vec::new();
            let limit = u64::try_from(MAX_BODY).unwrap_or(u64::MAX) + 1;
            flate2::read::GzDecoder::new(raw.as_ref())
                .take(limit)
                .read_to_end(&mut out)
                .map_err(|_| StatusCode::BAD_REQUEST)?;
            if out.len() > MAX_BODY {
                return Err(StatusCode::PAYLOAD_TOO_LARGE);
            }
            Ok(Bytes::from(out))
        }
    }
}

/// An empty `Export*ServiceResponse` (full success) in the request's encoding.
fn success(enc: Encoding) -> Response {
    match enc {
        Encoding::Json => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/json")],
            "{}",
        )
            .into_response(),
        Encoding::Protobuf => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/x-protobuf")],
            Vec::<u8>::new(),
        )
            .into_response(),
    }
}

pub async fn logs(State(st): State<Shared>, headers: HeaderMap, raw: Bytes) -> Response {
    receive(st, &headers, raw, Kind::Logs).await
}

pub async fn traces(State(st): State<Shared>, headers: HeaderMap, raw: Bytes) -> Response {
    receive(st, &headers, raw, Kind::Traces).await
}

pub async fn metrics(State(st): State<Shared>, headers: HeaderMap, raw: Bytes) -> Response {
    receive(st, &headers, raw, Kind::Metrics).await
}

#[derive(Debug, Clone, Copy)]
enum Kind {
    Logs,
    Traces,
    Metrics,
}

/// Why a body could not be turned into records.
#[derive(Debug, PartialEq, Eq)]
enum DecodeError {
    /// Not valid OTLP in the declared encoding.
    Malformed,
    /// Valid, but decodes to more than [`otlp::Budget`] allows.
    TooLarge,
}

impl From<TooLarge> for DecodeError {
    fn from(_: TooLarge) -> Self {
        Self::TooLarge
    }
}

async fn receive(st: Shared, headers: &HeaderMap, raw: Bytes, kind: Kind) -> Response {
    let Some(enc) = encoding(headers) else {
        return StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response();
    };
    let Some(comp) = compression(headers) else {
        return StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response();
    };
    let st2 = st.clone();
    // Gunzip, decode, map and store are all CPU or disk work: off the runtime workers.
    let res = tokio::task::spawn_blocking(move || -> Result<_, StatusCode> {
        let bytes = body(comp, raw)?;
        let records = decode(kind, enc, &bytes).map_err(|e| match e {
            DecodeError::Malformed => StatusCode::BAD_REQUEST,
            DecodeError::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
        })?;
        drop(bytes);
        if records.is_empty() {
            return Ok(None);
        }
        let now = now_ms();
        let mut store = lock(&st2.store);
        let prefs: OtlpPrefs = store.setting(PREFS_KEY).ok().flatten().unwrap_or_default();
        let tailed: Vec<&str> = st2.adapters.iter().map(|a| a.id()).collect();
        let mapped = otlp::map(&records, &prefs, &tailed, now);
        if mapped.dropped_tailed > 0 || mapped.skipped_counted > 0 {
            tracing::debug!(
                "otlp: dropped {} records from agents already read from their logs, skipped {} usage/end events they already count",
                mapped.dropped_tailed,
                mapped.skipped_counted
            );
        }
        let mut batch = mapped.batch;
        batch.events.retain(|e| st2.monitored(&e.agent));
        batch.sessions.retain(|s| st2.monitored(&s.agent));
        store.ingest(batch, now).map(Some).map_err(|e| {
            tracing::warn!("otlp ingest: {e:#}");
            StatusCode::INTERNAL_SERVER_ERROR
        })
    })
    .await;
    match res {
        Ok(Ok(Some(out))) => {
            st.publish(out);
            success(enc)
        }
        Ok(Ok(None)) => success(enc),
        Ok(Err(code)) => code.into_response(),
        Err(e) => {
            tracing::warn!("otlp task: {e}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Decode a request body into records.
fn decode(kind: Kind, enc: Encoding, bytes: &[u8]) -> Result<Vec<OtelRecord>, DecodeError> {
    let malformed = |_| DecodeError::Malformed;
    match (kind, enc) {
        (Kind::Logs, Encoding::Json) => Ok(otlp::decode::logs(&json(bytes)?)?),
        (Kind::Traces, Encoding::Json) => Ok(otlp::decode::traces(&json(bytes)?)?),
        (Kind::Metrics, Encoding::Json) => {
            let n = otlp::decode::metric_points(&json(bytes)?);
            tracing::trace!("otlp: {n} metric points accepted (not stored)");
            Ok(Vec::new())
        }
        (Kind::Logs, Encoding::Protobuf) => Ok(proto_logs(
            ExportLogsServiceRequest::decode(bytes).map_err(malformed)?,
        )?),
        (Kind::Traces, Encoding::Protobuf) => Ok(proto_traces(
            ExportTraceServiceRequest::decode(bytes).map_err(malformed)?,
        )?),
        (Kind::Metrics, Encoding::Protobuf) => {
            ExportMetricsServiceRequest::decode(bytes).map_err(malformed)?;
            Ok(Vec::new())
        }
    }
}

fn json(bytes: &[u8]) -> Result<Value, DecodeError> {
    serde_json::from_slice::<Value>(bytes)
        .ok()
        .filter(Value::is_object)
        .ok_or(DecodeError::Malformed)
}

fn any(v: &AnyValue) -> Value {
    use any_value::Value as V;
    match &v.value {
        Some(V::StringValue(s)) => Value::from(s.as_str()),
        Some(V::BoolValue(b)) => Value::from(*b),
        Some(V::IntValue(i)) => Value::from(*i),
        Some(V::DoubleValue(d)) => Value::from(*d),
        Some(V::ArrayValue(a)) => Value::Array(a.values.iter().map(any).collect()),
        Some(V::KvlistValue(kv)) => Value::Object(attrs(&kv.values)),
        Some(V::BytesValue(b)) => Value::from(hex(b)),
        // String tables (profiles only) carry no meaning outside a dictionary.
        Some(V::StringValueStrindex(_)) | None => Value::Null,
    }
}

fn attrs(kvs: &[KeyValue]) -> Map<String, Value> {
    kvs.iter()
        .map(|kv| (kv.key.clone(), kv.value.as_ref().map_or(Value::Null, any)))
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

fn ns_to_ms(ns: u64) -> i64 {
    i64::try_from(ns / 1_000_000).unwrap_or(i64::MAX)
}

/// A resource's attributes, decoded once and shared by its records.
fn shared_resource(
    r: Option<opentelemetry_proto::tonic::resource::v1::Resource>,
    budget: &mut Budget,
) -> Result<Arc<Map<String, Value>>, TooLarge> {
    let m = r.map(|r| attrs(&r.attributes)).unwrap_or_default();
    budget.resource(&m)?;
    Ok(Arc::new(m))
}

fn proto_logs(req: ExportLogsServiceRequest) -> Result<Vec<OtelRecord>, TooLarge> {
    let mut budget = Budget::default();
    let mut out = Vec::new();
    for rl in req.resource_logs {
        let resource = shared_resource(rl.resource, &mut budget)?;
        for sl in rl.scope_logs {
            let scope: Arc<str> = sl.scope.map(|s| s.name).unwrap_or_default().into();
            for lr in sl.log_records {
                let ts = if lr.time_unix_nano > 0 {
                    lr.time_unix_nano
                } else {
                    lr.observed_time_unix_nano
                };
                let rec = OtelRecord {
                    signal: Signal::Log,
                    event_name: lr.event_name,
                    ts: ns_to_ms(ts),
                    end_ts: None,
                    attrs: attrs(&lr.attributes),
                    resource: Arc::clone(&resource),
                    scope: Arc::clone(&scope),
                    body: lr.body.as_ref().map_or(Value::Null, any),
                    trace_id: hex(&lr.trace_id),
                    span_id: hex(&lr.span_id),
                    status_error: None,
                };
                budget.record(&rec)?;
                out.push(rec);
            }
        }
    }
    Ok(out)
}

fn proto_traces(req: ExportTraceServiceRequest) -> Result<Vec<OtelRecord>, TooLarge> {
    use opentelemetry_proto::tonic::trace::v1::status::StatusCode as Code;
    let mut budget = Budget::default();
    let mut out = Vec::new();
    for rs in req.resource_spans {
        let resource = shared_resource(rs.resource, &mut budget)?;
        for ss in rs.scope_spans {
            let scope: Arc<str> = ss.scope.map(|s| s.name).unwrap_or_default().into();
            for sp in ss.spans {
                let status_error = sp
                    .status
                    .as_ref()
                    .filter(|s| s.code == Code::Error as i32)
                    .map(|s| s.message.clone());
                let rec = OtelRecord {
                    signal: Signal::Span,
                    event_name: sp.name,
                    ts: ns_to_ms(sp.start_time_unix_nano),
                    end_ts: (sp.end_time_unix_nano > 0).then(|| ns_to_ms(sp.end_time_unix_nano)),
                    attrs: attrs(&sp.attributes),
                    resource: Arc::clone(&resource),
                    scope: Arc::clone(&scope),
                    body: Value::Null,
                    trace_id: hex(&sp.trace_id),
                    span_id: hex(&sp.span_id),
                    status_error,
                };
                budget.record(&rec)?;
                out.push(rec);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use opentelemetry_proto::tonic::common::v1::{any_value::Value as V, InstrumentationScope};
    use opentelemetry_proto::tonic::logs::v1::{LogRecord, ResourceLogs, ScopeLogs};
    use opentelemetry_proto::tonic::resource::v1::Resource;

    fn kv(k: &str, v: V) -> KeyValue {
        KeyValue {
            key: k.into(),
            value: Some(AnyValue { value: Some(v) }),
            ..Default::default()
        }
    }

    #[test]
    fn decodes_protobuf_logs() {
        let req = ExportLogsServiceRequest {
            resource_logs: vec![ResourceLogs {
                resource: Some(Resource {
                    attributes: vec![kv("service.name", V::StringValue("gemini-cli".into()))],
                    ..Default::default()
                }),
                scope_logs: vec![ScopeLogs {
                    scope: Some(InstrumentationScope {
                        name: "scope".into(),
                        ..Default::default()
                    }),
                    log_records: vec![LogRecord {
                        time_unix_nano: 1_765_360_800_000_000_000,
                        event_name: "gemini_cli.user_prompt".into(),
                        attributes: vec![
                            kv("session.id", V::StringValue("s-1".into())),
                            kv("prompt_length", V::IntValue(12)),
                        ],
                        trace_id: vec![0xab, 0x01],
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            }],
        };
        let recs = decode(Kind::Logs, Encoding::Protobuf, &req.encode_to_vec()).unwrap();
        assert_eq!(recs.len(), 1);
        let r = &recs[0];
        assert_eq!(r.ts, 1_765_360_800_000);
        assert_eq!(r.event_name, "gemini_cli.user_prompt");
        assert_eq!(r.attrs["prompt_length"], 12);
        assert_eq!(r.resource["service.name"], "gemini-cli");
        assert_eq!(&*r.scope, "scope");
        assert_eq!(r.trace_id, "ab01");
        assert_eq!(
            decode(Kind::Logs, Encoding::Protobuf, b"\xff\xff\xff").unwrap_err(),
            DecodeError::Malformed
        );
        assert_eq!(
            decode(Kind::Logs, Encoding::Json, b"[1]").unwrap_err(),
            DecodeError::Malformed
        );
    }

    #[test]
    fn protobuf_resources_are_shared_and_records_capped() {
        let record = LogRecord {
            event_name: "x".into(),
            ..Default::default()
        };
        let req = |n: usize| ExportLogsServiceRequest {
            resource_logs: vec![ResourceLogs {
                resource: Some(Resource {
                    attributes: vec![kv("big", V::StringValue("r".repeat(100_000)))],
                    ..Default::default()
                }),
                scope_logs: vec![ScopeLogs {
                    log_records: vec![record.clone(); n],
                    ..Default::default()
                }],
                ..Default::default()
            }],
        };
        let recs = decode(Kind::Logs, Encoding::Protobuf, &req(50).encode_to_vec()).unwrap();
        assert_eq!(recs.len(), 50);
        assert!(Arc::ptr_eq(&recs[0].resource, &recs[49].resource));
        // Tiny records, many of them: refused, not decoded into memory without bound.
        let many = req(otlp::MAX_RECORDS + 1).encode_to_vec();
        assert!(many.len() < MAX_BODY);
        assert_eq!(
            decode(Kind::Logs, Encoding::Protobuf, &many).unwrap_err(),
            DecodeError::TooLarge
        );
    }

    fn state() -> Shared {
        let store = fleetperch_core::store::Store::open_in_memory().unwrap();
        std::sync::Arc::new(crate::server::AppState::new(
            std::sync::Arc::new(std::sync::Mutex::new(store)),
            "secret-token".into(),
            "ui-secret".into(),
            7420,
            false,
            3,
        ))
    }

    async fn send(
        st: &Shared,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Vec<u8>,
    ) -> StatusCode {
        use tower::ServiceExt;
        let mut req = axum::http::Request::builder().method(method).uri(path);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let resp = crate::server::router(st.clone())
            .oneshot(req.body(axum::body::Body::from(body)).unwrap())
            .await
            .unwrap();
        resp.status()
    }

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/otlp")
                .join(name),
        )
        .unwrap()
    }

    #[tokio::test]
    async fn receiver_guard_and_ingest() {
        let st = state();
        let json = [
            ("host", "127.0.0.1:7420"),
            ("content-type", "application/json"),
            ("x-fleetperch-token", "secret-token"),
        ];
        // Without the token (or with a wrong one), nothing is stored.
        for tok in [None, Some("wrong")] {
            let mut h = json[..2].to_vec();
            if let Some(t) = tok {
                h.push(("x-fleetperch-token", t));
            }
            let code = send(&st, "POST", "/v1/traces", &h, fixture("genai-traces.json")).await;
            assert_eq!(code, StatusCode::UNAUTHORIZED);
        }
        assert!(lock(&st.store)
            .session("otel:my-agent:conv-1")
            .unwrap()
            .is_none());
        // A generic GenAI agent is stored, in its own namespaced session.
        let ok = send(
            &st,
            "POST",
            "/v1/traces",
            &json,
            fixture("genai-traces.json"),
        )
        .await;
        assert_eq!(ok, StatusCode::OK);
        let s = lock(&st.store)
            .session("otel:my-agent:conv-1")
            .unwrap()
            .unwrap();
        assert_eq!(s.agent, "my-agent");
        assert_eq!(s.tokens_in, 500);

        // Agents already read from logs: accepted, dropped by default.
        let gem = send(
            &st,
            "POST",
            "/v1/logs",
            &json,
            fixture("gemini-cli-logs.json"),
        )
        .await;
        assert_eq!(gem, StatusCode::OK);
        assert!(lock(&st.store)
            .session("otel:gemini:cccccccc-0000-4000-8000-000000000003")
            .unwrap()
            .is_none());
        // ... and kept once the user opts in.
        let prefs = OtlpPrefs {
            include_tailed: ["gemini".to_owned()].into(),
        };
        lock(&st.store).set_setting(PREFS_KEY, &prefs).unwrap();
        send(
            &st,
            "POST",
            "/v1/logs",
            &json,
            fixture("gemini-cli-logs.json"),
        )
        .await;
        let kept = lock(&st.store)
            .session("otel:gemini:cccccccc-0000-4000-8000-000000000003")
            .unwrap()
            .unwrap();
        // ... without the token usage the chat recordings already count.
        assert_eq!(kept.tokens_in, 0);

        // A browser page (any Origin, even our own) is refused.
        for origin in ["http://evil.example", "http://127.0.0.1:7420"] {
            let mut h = json.to_vec();
            h.push(("origin", origin));
            let code = send(&st, "POST", "/v1/logs", &h, b"{}".to_vec()).await;
            assert_eq!(code, StatusCode::FORBIDDEN);
        }
        // DNS rebinding: a foreign Host is refused.
        let rebound = [
            ("host", "evil.example:7420"),
            ("content-type", "application/json"),
        ];
        assert_eq!(
            send(&st, "POST", "/v1/logs", &rebound, b"{}".to_vec()).await,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            send(&st, "GET", "/v1/logs", &json, Vec::new()).await,
            StatusCode::METHOD_NOT_ALLOWED
        );
        let text = [
            ("host", "127.0.0.1:7420"),
            ("content-type", "text/plain"),
            ("x-fleetperch-token", "secret-token"),
        ];
        assert_eq!(
            send(&st, "POST", "/v1/logs", &text, b"{}".to_vec()).await,
            StatusCode::UNSUPPORTED_MEDIA_TYPE
        );
        assert_eq!(
            send(&st, "POST", "/v1/logs", &json, b"not json".to_vec()).await,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            send(
                &st,
                "POST",
                "/v1/metrics",
                &json,
                b"{\"resourceMetrics\":[]}".to_vec()
            )
            .await,
            StatusCode::OK
        );
        // The OTLP token is the install's token, accepted on the rest of the API too.
        assert_eq!(
            send(&st, "POST", "/api/shutdown", &json[..2], Vec::new()).await,
            StatusCode::UNAUTHORIZED
        );
        // Over the body cap.
        let big = vec![b' '; MAX_BODY + 1];
        assert_eq!(
            send(&st, "POST", "/v1/logs", &json, big).await,
            StatusCode::PAYLOAD_TOO_LARGE
        );
    }

    #[tokio::test]
    async fn concurrent_requests_are_limited() {
        let st = state();
        let json = [
            ("host", "127.0.0.1:7420"),
            ("content-type", "application/json"),
            ("x-fleetperch-token", "secret-token"),
        ];
        let held = st
            .otlp_permits
            .acquire_many(u32::try_from(MAX_CONCURRENT).unwrap())
            .await
            .unwrap();
        assert_eq!(
            send(&st, "POST", "/v1/logs", &json, b"{}".to_vec()).await,
            StatusCode::SERVICE_UNAVAILABLE
        );
        drop(held);
        assert_eq!(
            send(&st, "POST", "/v1/logs", &json, b"{}".to_vec()).await,
            StatusCode::OK
        );
    }

    #[test]
    fn content_type_and_gzip() {
        let mut h = HeaderMap::new();
        h.insert(
            header::CONTENT_TYPE,
            "application/json; charset=utf-8".parse().unwrap(),
        );
        assert_eq!(encoding(&h), Some(Encoding::Json));
        h.insert(header::CONTENT_TYPE, "text/plain".parse().unwrap());
        assert_eq!(encoding(&h), None);

        use std::io::Write;
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(b"{\"resourceLogs\":[]}").unwrap();
        let packed = Bytes::from(gz.finish().unwrap());
        h.insert(header::CONTENT_ENCODING, "gzip".parse().unwrap());
        assert_eq!(compression(&h), Some(Compression::Gzip));
        assert_eq!(
            body(Compression::Gzip, packed).unwrap(),
            &b"{\"resourceLogs\":[]}"[..]
        );
        h.insert(header::CONTENT_ENCODING, "br".parse().unwrap());
        assert_eq!(compression(&h), None);
        assert_eq!(
            body(Compression::Gzip, Bytes::from_static(b"x")).unwrap_err(),
            StatusCode::BAD_REQUEST
        );
        // A gzip bomb stops at the cap.
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
        gz.write_all(&vec![b' '; MAX_BODY + 10]).unwrap();
        let bomb = Bytes::from(gz.finish().unwrap());
        assert!(bomb.len() < 64 * 1024);
        assert_eq!(
            body(Compression::Gzip, bomb).unwrap_err(),
            StatusCode::PAYLOAD_TOO_LARGE
        );
    }

    #[test]
    fn setup_text_names_endpoint_and_token_header_for_each_agent() {
        let t = setup_text(7421, "TOK");
        assert!(t.contains("OTEL_EXPORTER_OTLP_LOGS_ENDPOINT=http://127.0.0.1:7421/v1/logs"));
        assert!(t.contains("OTEL_EXPORTER_OTLP_ENDPOINT=http://127.0.0.1:7421\n"));
        assert_eq!(
            t.matches("OTEL_EXPORTER_OTLP_HEADERS=x-fleetperch-token=TOK")
                .count(),
            3
        );
        assert!(t.contains(r#"headers = { "x-fleetperch-token" = "TOK" }"#));
    }
}
