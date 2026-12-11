//! OTLP/JSON decoding into [`OtelRecord`]s.
//!
//! Follows the OTLP/HTTP JSON encoding: lowerCamelCase keys (snake_case also accepted, as the
//! protobuf JSON mapping allows both), 64-bit integers as strings or numbers, trace and span
//! ids as hex strings, enums as numbers or names. Anything malformed is skipped, never fatal.

use super::{Budget, OtelRecord, Signal, TooLarge};
use serde_json::{Map, Value};
use std::sync::Arc;

/// Field by its camelCase or snake_case name.
fn field<'a>(v: &'a Value, camel: &str, snake: &str) -> Option<&'a Value> {
    v.get(camel).or_else(|| v.get(snake))
}

fn list<'a>(v: &'a Value, camel: &str, snake: &str) -> &'a [Value] {
    field(v, camel, snake)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// A uint64/int64 that may be encoded as a JSON string or number.
fn int64(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_u64().map(|u| i64::try_from(u).unwrap_or(i64::MAX))),
        Value::String(s) => s.parse::<i64>().ok().or_else(|| {
            s.parse::<u64>()
                .ok()
                .map(|u| i64::try_from(u).unwrap_or(i64::MAX))
        }),
        _ => None,
    }
}

/// Nanoseconds since the epoch to milliseconds; 0 when absent.
fn nanos_to_ms(v: Option<&Value>) -> i64 {
    int64(v).map_or(0, |n| n / 1_000_000)
}

/// An OTLP `AnyValue` as plain JSON.
pub fn any_value(v: &Value) -> Value {
    if let Some(s) = field(v, "stringValue", "string_value") {
        return s.clone();
    }
    if let Some(b) = field(v, "boolValue", "bool_value") {
        return b.clone();
    }
    if let Some(i) = field(v, "intValue", "int_value") {
        return int64(Some(i)).map_or(Value::Null, Value::from);
    }
    if let Some(d) = field(v, "doubleValue", "double_value") {
        return match d {
            Value::String(s) => s.parse::<f64>().map_or(Value::Null, Value::from),
            other => other.clone(),
        };
    }
    if let Some(a) = field(v, "arrayValue", "array_value") {
        return Value::Array(list(a, "values", "values").iter().map(any_value).collect());
    }
    if let Some(kv) = field(v, "kvlistValue", "kvlist_value") {
        return Value::Object(attributes(list(kv, "values", "values")));
    }
    if let Some(b) = field(v, "bytesValue", "bytes_value") {
        // Base64 in JSON: kept as the encoded string.
        return b.clone();
    }
    Value::Null
}

/// `[{key, value}]` as a JSON object. Later duplicates win.
pub fn attributes(kvs: &[Value]) -> Map<String, Value> {
    let mut out = Map::new();
    for kv in kvs {
        let Some(key) = kv.get("key").and_then(Value::as_str) else {
            continue;
        };
        let value = kv.get("value").map(any_value).unwrap_or(Value::Null);
        out.insert(key.to_owned(), value);
    }
    out
}

/// A resource's attributes, decoded once and shared by its records.
fn resource_attrs(group: &Value, budget: &mut Budget) -> Result<Arc<Map<String, Value>>, TooLarge> {
    let attrs = group
        .get("resource")
        .map(|r| attributes(list(r, "attributes", "attributes")))
        .unwrap_or_default();
    budget.resource(&attrs)?;
    Ok(Arc::new(attrs))
}

fn hex_id(v: Option<&Value>) -> String {
    v.and_then(Value::as_str)
        .filter(|s| s.chars().all(|c| c.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase)
        .unwrap_or_default()
}

/// `ExportLogsServiceRequest` in JSON. `Err` when it decodes to more than the [`Budget`] allows.
pub fn logs(req: &Value) -> Result<Vec<OtelRecord>, TooLarge> {
    let mut budget = Budget::default();
    let mut out = Vec::new();
    for rl in list(req, "resourceLogs", "resource_logs") {
        let resource = resource_attrs(rl, &mut budget)?;
        for sl in list(rl, "scopeLogs", "scope_logs") {
            let scope = scope_name(sl);
            for lr in list(sl, "logRecords", "log_records") {
                let mut ts = nanos_to_ms(field(lr, "timeUnixNano", "time_unix_nano"));
                if ts == 0 {
                    ts = nanos_to_ms(field(lr, "observedTimeUnixNano", "observed_time_unix_nano"));
                }
                let rec = OtelRecord {
                    signal: Signal::Log,
                    event_name: field(lr, "eventName", "event_name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    ts,
                    end_ts: None,
                    attrs: attributes(list(lr, "attributes", "attributes")),
                    resource: resource.clone(),
                    scope: scope.clone(),
                    body: lr.get("body").map(any_value).unwrap_or(Value::Null),
                    trace_id: hex_id(field(lr, "traceId", "trace_id")),
                    span_id: hex_id(field(lr, "spanId", "span_id")),
                    status_error: None,
                };
                budget.record(&rec)?;
                out.push(rec);
            }
        }
    }
    Ok(out)
}

/// `ExportTraceServiceRequest` in JSON. `Err` when it decodes to more than the [`Budget`] allows.
pub fn traces(req: &Value) -> Result<Vec<OtelRecord>, TooLarge> {
    let mut budget = Budget::default();
    let mut out = Vec::new();
    for rs in list(req, "resourceSpans", "resource_spans") {
        let resource = resource_attrs(rs, &mut budget)?;
        for ss in list(rs, "scopeSpans", "scope_spans") {
            let scope = scope_name(ss);
            for sp in list(ss, "spans", "spans") {
                let status = sp.get("status");
                let is_error = status
                    .and_then(|s| s.get("code"))
                    .is_some_and(|c| c == 2 || c == "STATUS_CODE_ERROR");
                let status_error = is_error.then(|| {
                    status
                        .and_then(|s| s.get("message"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned()
                });
                let end = nanos_to_ms(field(sp, "endTimeUnixNano", "end_time_unix_nano"));
                let rec = OtelRecord {
                    signal: Signal::Span,
                    event_name: sp
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    ts: nanos_to_ms(field(sp, "startTimeUnixNano", "start_time_unix_nano")),
                    end_ts: (end > 0).then_some(end),
                    attrs: attributes(list(sp, "attributes", "attributes")),
                    resource: resource.clone(),
                    scope: scope.clone(),
                    body: Value::Null,
                    trace_id: hex_id(field(sp, "traceId", "trace_id")),
                    span_id: hex_id(field(sp, "spanId", "span_id")),
                    status_error,
                };
                budget.record(&rec)?;
                out.push(rec);
            }
        }
    }
    Ok(out)
}

/// Number of data points in an `ExportMetricsServiceRequest` (metrics are accepted, not stored).
pub fn metric_points(req: &Value) -> usize {
    let mut n = 0;
    for rm in list(req, "resourceMetrics", "resource_metrics") {
        for sm in list(rm, "scopeMetrics", "scope_metrics") {
            for m in list(sm, "metrics", "metrics") {
                for kind in [
                    "sum",
                    "gauge",
                    "histogram",
                    "exponentialHistogram",
                    "summary",
                ] {
                    if let Some(d) = m.get(kind) {
                        n += list(d, "dataPoints", "data_points").len();
                    }
                }
            }
        }
    }
    n
}

fn scope_name(group: &Value) -> Arc<str> {
    Arc::from(
        group
            .get("scope")
            .and_then(|s| s.get("name"))
            .and_then(Value::as_str)
            .unwrap_or_default(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn decodes_any_values_and_string_int64() {
        let v = json!({ "kvlistValue": { "values": [
            { "key": "n", "value": { "intValue": "9007199254740993" } },
            { "key": "d", "value": { "doubleValue": 1.5 } },
            { "key": "b", "value": { "boolValue": true } },
            { "key": "a", "value": { "arrayValue": { "values": [{ "stringValue": "x" }] } } },
            { "key": "empty", "value": {} }
        ] } });
        assert_eq!(
            any_value(&v),
            json!({ "n": 9007199254740993_i64, "d": 1.5, "b": true, "a": ["x"], "empty": null })
        );
    }

    #[test]
    fn decodes_logs_with_snake_case_and_garbage() {
        let req = json!({ "resource_logs": [
            { "resource": { "attributes": [{ "key": "service.name", "value": { "string_value": "svc" } }] },
              "scope_logs": [{ "log_records": [
                  { "time_unix_nano": 1_700_000_000_123_000_000_u64, "event_name": "x.y",
                    "trace_id": "ABCDEF", "span_id": "not hex!" },
                  "garbage"
              ] }] },
            42
        ] });
        let recs = logs(&req).unwrap();
        assert_eq!(recs.len(), 2);
        assert_eq!(recs[0].ts, 1_700_000_000_123);
        assert_eq!(recs[0].event_name, "x.y");
        assert_eq!(recs[0].resource["service.name"], "svc");
        assert_eq!(recs[0].trace_id, "abcdef");
        assert_eq!(recs[0].span_id, "");
        assert_eq!(recs[1].ts, 0, "garbage record decodes to an empty one");
    }

    #[test]
    fn resources_are_shared_and_requests_are_bounded() {
        let big = "r".repeat(100_000);
        let records: Vec<Value> = (0..100).map(|_| json!({ "eventName": "x" })).collect();
        let req = json!({ "resourceLogs": [{
            "resource": { "attributes": [{ "key": "k", "value": { "stringValue": big } }] },
            "scopeLogs": [{ "logRecords": records }]
        }] });
        let recs = logs(&req).unwrap();
        assert_eq!(recs.len(), 100);
        assert!(Arc::ptr_eq(&recs[0].resource, &recs[99].resource));

        let many: Vec<Value> = (0..=super::super::MAX_RECORDS).map(|_| json!({})).collect();
        let req = json!({ "resourceLogs": [{ "scopeLogs": [{ "logRecords": many }] }] });
        assert_eq!(logs(&req).unwrap_err(), TooLarge);

        let huge = "a".repeat(super::super::MAX_DECODED_BYTES / 4);
        let spans: Vec<Value> = (0..5)
            .map(|_| json!({ "name": "s", "attributes": [{ "key": "k", "value": { "stringValue": huge } }] }))
            .collect();
        let req = json!({ "resourceSpans": [{ "scopeSpans": [{ "spans": spans }] }] });
        assert_eq!(traces(&req).unwrap_err(), TooLarge);
    }
}
