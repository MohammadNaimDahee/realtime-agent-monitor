//! OTLP/HTTP receiver: `POST /v1/logs`, `/v1/traces`, `/v1/metrics` on the dashboard's
//! 127.0.0.1 port, in JSON (`application/json`) or protobuf (`application/x-protobuf`).
//!
//! Agents' OTLP exporters send no browser `Origin` and no FleetPerch token, so these paths are
//! the one place the token is not required. The server's guard still checks the Host header,
//! and rejects any request that carries an `Origin` (only browsers send one), so a web page
//! cannot post here. Bodies are capped; gzip is decompressed with the same cap.
//!
//! Mapping to normalized events lives in `fleetperch_adapters::otlp` (pure, tested there).

use crate::server::Shared;
use crate::tailer::lock;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use fleetperch_adapters::otlp::{self, OtelRecord, OtlpPrefs, Signal, PREFS_KEY};
use fleetperch_core::now_ms;
use opentelemetry_proto::tonic::collector::{
    logs::v1::ExportLogsServiceRequest, metrics::v1::ExportMetricsServiceRequest,
    trace::v1::ExportTraceServiceRequest,
};
use opentelemetry_proto::tonic::common::v1::{any_value, AnyValue, KeyValue};
use prost::Message;
use serde_json::{Map, Value};
use std::io::Read;

/// Largest accepted request body, compressed or not. OTLP exporters batch, but agent events
/// are small; this leaves room for large prompts and tool output.
pub const MAX_BODY: usize = 16 * 1024 * 1024;

/// Paths served here, so the guard can recognize them.
pub const PATHS: &[&str] = &["/v1/logs", "/v1/traces", "/v1/metrics"];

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

/// The body, gunzipped when `Content-Encoding: gzip`. `Err` holds the HTTP status to return.
fn body(headers: &HeaderMap, raw: Bytes) -> Result<Vec<u8>, StatusCode> {
    let enc = headers
        .get(header::CONTENT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("identity")
        .trim()
        .to_ascii_lowercase();
    match enc.as_str() {
        "" | "identity" => Ok(raw.to_vec()),
        "gzip" => {
            let mut out = Vec::new();
            let limit = u64::try_from(MAX_BODY).unwrap_or(u64::MAX) + 1;
            flate2::read::GzDecoder::new(raw.as_ref())
                .take(limit)
                .read_to_end(&mut out)
                .map_err(|_| StatusCode::BAD_REQUEST)?;
            if out.len() > MAX_BODY {
                return Err(StatusCode::PAYLOAD_TOO_LARGE);
            }
            Ok(out)
        }
        _ => Err(StatusCode::UNSUPPORTED_MEDIA_TYPE),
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

async fn receive(st: Shared, headers: &HeaderMap, raw: Bytes, kind: Kind) -> Response {
    let Some(enc) = encoding(headers) else {
        return StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response();
    };
    let bytes = match body(headers, raw) {
        Ok(b) => b,
        Err(code) => return code.into_response(),
    };
    let records = match decode(kind, enc, &bytes) {
        Some(r) => r,
        None => return StatusCode::BAD_REQUEST.into_response(),
    };
    if records.is_empty() {
        return success(enc);
    }
    let now = now_ms();
    let st2 = st.clone();
    let res = tokio::task::spawn_blocking(move || {
        let mut store = lock(&st2.store);
        let prefs: OtlpPrefs = store.setting(PREFS_KEY).ok().flatten().unwrap_or_default();
        let tailed: Vec<&str> = st2.adapters.iter().map(|a| a.id()).collect();
        let mapped = otlp::map(&records, &prefs, &tailed, now);
        if mapped.dropped_tailed > 0 {
            tracing::debug!(
                "otlp: dropped {} records from agents already read from their logs",
                mapped.dropped_tailed
            );
        }
        let mut batch = mapped.batch;
        batch.events.retain(|e| st2.monitored(&e.agent));
        batch.sessions.retain(|s| st2.monitored(&s.agent));
        store.ingest(batch, now)
    })
    .await;
    match res {
        Ok(Ok(out)) => {
            st.publish(out);
            success(enc)
        }
        Ok(Err(e)) => {
            tracing::warn!("otlp ingest: {e:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
        Err(e) => {
            tracing::warn!("otlp task: {e}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Decode a request body into records. `None` when it does not parse at all.
fn decode(kind: Kind, enc: Encoding, bytes: &[u8]) -> Option<Vec<OtelRecord>> {
    match (kind, enc) {
        (Kind::Logs, Encoding::Json) => Some(otlp::decode::logs(&json(bytes)?)),
        (Kind::Traces, Encoding::Json) => Some(otlp::decode::traces(&json(bytes)?)),
        (Kind::Metrics, Encoding::Json) => {
            let n = otlp::decode::metric_points(&json(bytes)?);
            tracing::trace!("otlp: {n} metric points accepted (not stored)");
            Some(Vec::new())
        }
        (Kind::Logs, Encoding::Protobuf) => {
            Some(proto_logs(ExportLogsServiceRequest::decode(bytes).ok()?))
        }
        (Kind::Traces, Encoding::Protobuf) => {
            Some(proto_traces(ExportTraceServiceRequest::decode(bytes).ok()?))
        }
        (Kind::Metrics, Encoding::Protobuf) => {
            ExportMetricsServiceRequest::decode(bytes).ok()?;
            Some(Vec::new())
        }
    }
}

fn json(bytes: &[u8]) -> Option<Value> {
    serde_json::from_slice::<Value>(bytes)
        .ok()
        .filter(Value::is_object)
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

fn proto_logs(req: ExportLogsServiceRequest) -> Vec<OtelRecord> {
    let mut out = Vec::new();
    for rl in req.resource_logs {
        let resource = rl
            .resource
            .map(|r| attrs(&r.attributes))
            .unwrap_or_default();
        for sl in rl.scope_logs {
            let scope = sl.scope.map(|s| s.name).unwrap_or_default();
            for lr in sl.log_records {
                let ts = if lr.time_unix_nano > 0 {
                    lr.time_unix_nano
                } else {
                    lr.observed_time_unix_nano
                };
                out.push(OtelRecord {
                    signal: Signal::Log,
                    event_name: lr.event_name,
                    ts: ns_to_ms(ts),
                    end_ts: None,
                    attrs: attrs(&lr.attributes),
                    resource: resource.clone(),
                    scope: scope.clone(),
                    body: lr.body.as_ref().map_or(Value::Null, any),
                    trace_id: hex(&lr.trace_id),
                    span_id: hex(&lr.span_id),
                    status_error: None,
                });
            }
        }
    }
    out
}

fn proto_traces(req: ExportTraceServiceRequest) -> Vec<OtelRecord> {
    use opentelemetry_proto::tonic::trace::v1::status::StatusCode as Code;
    let mut out = Vec::new();
    for rs in req.resource_spans {
        let resource = rs
            .resource
            .map(|r| attrs(&r.attributes))
            .unwrap_or_default();
        for ss in rs.scope_spans {
            let scope = ss.scope.map(|s| s.name).unwrap_or_default();
            for sp in ss.spans {
                let status_error = sp
                    .status
                    .as_ref()
                    .filter(|s| s.code == Code::Error as i32)
                    .map(|s| s.message.clone());
                out.push(OtelRecord {
                    signal: Signal::Span,
                    event_name: sp.name,
                    ts: ns_to_ms(sp.start_time_unix_nano),
                    end_ts: (sp.end_time_unix_nano > 0).then(|| ns_to_ms(sp.end_time_unix_nano)),
                    attrs: attrs(&sp.attributes),
                    resource: resource.clone(),
                    scope: scope.clone(),
                    body: Value::Null,
                    trace_id: hex(&sp.trace_id),
                    span_id: hex(&sp.span_id),
                    status_error,
                });
            }
        }
    }
    out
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
        assert_eq!(r.scope, "scope");
        assert_eq!(r.trace_id, "ab01");
        assert!(decode(Kind::Logs, Encoding::Protobuf, b"\xff\xff\xff").is_none());
        assert!(decode(Kind::Logs, Encoding::Json, b"[1]").is_none());
    }

    fn state() -> Shared {
        let store = fleetperch_core::store::Store::open_in_memory().unwrap();
        std::sync::Arc::new(crate::server::AppState::new(
            std::sync::Arc::new(std::sync::Mutex::new(store)),
            "secret-token".into(),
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
        ];
        // No token needed; a generic GenAI agent is stored.
        let ok = send(
            &st,
            "POST",
            "/v1/traces",
            &json,
            fixture("genai-traces.json"),
        )
        .await;
        assert_eq!(ok, StatusCode::OK);
        let s = lock(&st.store).session("conv-1").unwrap().unwrap();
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
            .session("cccccccc-0000-4000-8000-000000000003")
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
        assert!(lock(&st.store)
            .session("cccccccc-0000-4000-8000-000000000003")
            .unwrap()
            .is_some());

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
        let text = [("host", "127.0.0.1:7420"), ("content-type", "text/plain")];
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
        // The rest of the API still needs the token.
        assert_eq!(
            send(&st, "POST", "/api/shutdown", &json, Vec::new()).await,
            StatusCode::UNAUTHORIZED
        );
        // Over the body cap.
        let big = vec![b' '; MAX_BODY + 1];
        assert_eq!(
            send(&st, "POST", "/v1/logs", &json, big).await,
            StatusCode::PAYLOAD_TOO_LARGE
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
        assert_eq!(body(&h, packed).unwrap(), b"{\"resourceLogs\":[]}");
        h.insert(header::CONTENT_ENCODING, "br".parse().unwrap());
        assert_eq!(
            body(&h, Bytes::new()),
            Err(StatusCode::UNSUPPORTED_MEDIA_TYPE)
        );
        assert_eq!(
            body(&h, Bytes::from_static(b"x")).unwrap_err(),
            StatusCode::UNSUPPORTED_MEDIA_TYPE
        );
    }
}
