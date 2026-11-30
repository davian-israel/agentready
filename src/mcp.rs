//! Model Context Protocol server (JSON-RPC 2.0 over Streamable HTTP, stateless).
//! Global endpoint POST /mcp  -> directory-wide tools (search + per-business tools with `business` arg)
//! Business endpoint POST /mcp/{slug} -> same tools, business fixed.

use crate::models::*;
use crate::AppState;
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use chrono::{NaiveDate, NaiveDateTime};
use serde_json::{json, Value};
use uuid::Uuid;

const PROTOCOL: &str = "2025-06-18";

fn tools(global: bool) -> Value {
    let biz = |mut props: Value, mut req: Vec<&str>| {
        if global {
            props["business"] = json!({"type": "string", "description": "Business slug from search_businesses"});
            req.insert(0, "business");
        }
        json!({"type": "object", "properties": props, "required": req})
    };
    let mut list = vec![];
    if global {
        list.push(json!({
            "name": "search_businesses",
            "description": "Find UK local businesses (trades, clinics, salons, tutors, cleaners...) that accept bookings or quote requests from AI agents. Filter by what the customer needs and where.",
            "inputSchema": {"type": "object", "properties": {
                "query": {"type": "string", "description": "Service or trade, e.g. 'boiler service', 'electrician', 'dog grooming'"},
                "location": {"type": "string", "description": "Town or postcode area, e.g. 'Ipswich' or 'IP4'"}
            }}
        }));
    }
    list.push(json!({"name": "get_business_info", "description": "Get verified details for the business: description, contact, address, area served, opening hours, FAQs, booking mode.", "inputSchema": biz(json!({}), vec![])}));
    list.push(json!({"name": "list_services", "description": "List services with prices (GBP) and durations. Use the service id when booking.", "inputSchema": biz(json!({}), vec![])}));
    list.push(json!({"name": "check_availability", "description": "Get free appointment start times (local UK time) for a date.", "inputSchema": biz(json!({
        "date": {"type": "string", "description": "YYYY-MM-DD"},
        "service_id": {"type": "string", "description": "Optional service id, sets the appointment length"}
    }), vec!["date"])}));
    list.push(json!({"name": "create_booking", "description": "Request an appointment at one of the free slots from check_availability. Always confirm the details with the customer first. The business confirms the booking.", "inputSchema": biz(json!({
        "service_id": {"type": "string"},
        "start": {"type": "string", "description": "YYYY-MM-DDTHH:MM local UK time, must be a slot returned by check_availability"},
        "customer_name": {"type": "string"},
        "customer_email": {"type": "string"},
        "customer_phone": {"type": "string"},
        "notes": {"type": "string"}
    }), vec!["start", "customer_name"])}));
    list.push(json!({"name": "request_quote", "description": "Send a quote / call-back request describing the job. Use when the business works on quotes or the job needs a site visit.", "inputSchema": biz(json!({
        "service_id": {"type": "string"},
        "job_description": {"type": "string"},
        "customer_name": {"type": "string"},
        "customer_email": {"type": "string"},
        "customer_phone": {"type": "string"},
        "postcode": {"type": "string"}
    }), vec!["job_description", "customer_name"])}));
    json!({"tools": list})
}

fn ok(id: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}
fn err(id: &Value, code: i64, msg: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": msg}})
}
fn text_result(v: Value, is_error: bool) -> Value {
    let text = if let Some(s) = v.as_str() { s.to_string() } else { serde_json::to_string_pretty(&v).unwrap_or_default() };
    let mut r = json!({"content": [{"type": "text", "text": text}], "isError": is_error});
    if v.is_object() {
        r["structuredContent"] = v;
    }
    r
}

pub async fn mcp_get() -> Response {
    (StatusCode::METHOD_NOT_ALLOWED, Json(json!({
        "error": "This MCP server uses stateless Streamable HTTP. Send JSON-RPC 2.0 requests with POST.",
        "docs": "/developers"
    }))).into_response()
}

pub async fn mcp_global(State(s): State<AppState>, headers: HeaderMap, Json(req): Json<Value>) -> Response {
    handle(s, headers, None, req).await
}

pub async fn mcp_business(State(s): State<AppState>, Path(slug): Path<String>, headers: HeaderMap, Json(req): Json<Value>) -> Response {
    handle(s, headers, Some(slug), req).await
}

async fn handle(s: AppState, headers: HeaderMap, slug: Option<String>, req: Value) -> Response {
    let ua = headers.get("user-agent").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let base = crate::base_url(&headers);
    if let Some(arr) = req.as_array() {
        let mut out = vec![];
        for r in arr {
            if let Some(v) = one(&s, &base, &ua, slug.clone(), r.clone()).await {
                out.push(v);
            }
        }
        return Json(Value::Array(out)).into_response();
    }
    match one(&s, &base, &ua, slug, req).await {
        Some(v) => Json(v).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}

async fn one(s: &AppState, base: &str, ua: &str, slug: Option<String>, req: Value) -> Option<Value> {
    let id = req.get("id").cloned();
    let method = req["method"].as_str().unwrap_or("").to_string();
    let id = match id {
        None => return None, // notification
        Some(i) => i,
    };
    let global = slug.is_none();
    Some(match method.as_str() {
        "initialize" => {
            let client = req["params"]["clientInfo"]["name"].as_str().unwrap_or("unknown").to_string();
            let biz_id = match &slug { Some(sl) => load_business(&s.db, sl).await.ok().flatten().map(|b| b.0.id), None => None };
            record_hit(&s.db, biz_id, &format!("mcp:initialize:{}", client), "mcp", &format!("{} {}", ua, client)).await;
            let name = match &slug { Some(sl) => format!("agentready-{}", sl), None => "agentready-directory".into() };
            ok(&id, json!({
                "protocolVersion": PROTOCOL,
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": name, "title": "AgentReady", "version": env!("CARGO_PKG_VERSION")},
                "instructions": "Verified UK local business data with live availability. Use search_businesses (directory only), then list_services, check_availability and create_booking or request_quote. Always confirm details with the user before booking."
            }))
        }
        "ping" => ok(&id, json!({})),
        "tools/list" => ok(&id, tools(global)),
        "tools/call" => {
            let name = req["params"]["name"].as_str().unwrap_or("").to_string();
            let args = req["params"]["arguments"].clone();
            match call(s, base, ua, slug.as_deref(), &name, &args).await {
                Ok(v) => ok(&id, text_result(v, false)),
                Err(e) => ok(&id, text_result(Value::String(e), true)),
            }
        }
        "resources/list" => ok(&id, json!({"resources": []})),
        "prompts/list" => ok(&id, json!({"prompts": []})),
        _ => err(&id, -32601, &format!("Method not found: {}", method)),
    })
}

async fn call(s: &AppState, base: &str, ua: &str, slug: Option<&str>, name: &str, args: &Value) -> Result<Value, String> {
    if name == "search_businesses" {
        if slug.is_some() {
            return Err("search_businesses is only available on the directory endpoint /mcp".into());
        }
        let q = args["query"].as_str().unwrap_or("").trim().to_lowercase();
        let loc = args["location"].as_str().unwrap_or("").trim().to_lowercase();
        let rows: Vec<Business> = sqlx::query_as(
            "SELECT DISTINCT b.id, b.slug, b.name, b.category, b.description, b.phone, b.email, b.website, b.address, b.town, b.postcode, b.area_served, b.hours, b.booking_mode, b.slot_minutes, b.plan, b.published \
             FROM businesses b LEFT JOIN services s ON s.business_id=b.id \
             WHERE b.published \
             AND ($1 = '' OR lower(b.name) LIKE '%'||$1||'%' OR lower(b.category) LIKE '%'||$1||'%' OR lower(b.description) LIKE '%'||$1||'%' OR lower(s.name) LIKE '%'||$1||'%') \
             AND ($2 = '' OR lower(b.town) LIKE '%'||$2||'%' OR lower(b.postcode) LIKE $2||'%' OR EXISTS (SELECT 1 FROM unnest(b.area_served) a WHERE lower(a) LIKE '%'||$2||'%')) \
             LIMIT 10",
        )
        .bind(&q)
        .bind(&loc)
        .fetch_all(&s.db)
        .await
        .map_err(|e| e.to_string())?;
        record_hit(&s.db, None, &format!("mcp:search:{}:{}", q, loc), "mcp", ua).await;
        return Ok(json!({
            "results": rows.iter().map(|b| json!({"business": b.slug, "name": b.name, "category": b.category, "town": b.town, "postcode": b.postcode, "summary": b.description.chars().take(200).collect::<String>(), "booking_mode": b.booking_mode})).collect::<Vec<_>>(),
            "count": rows.len()
        }));
    }
    let slug = match slug {
        Some(sl) => sl.to_string(),
        None => args["business"].as_str().ok_or("missing required argument: business")?.to_string(),
    };
    let (b, services, faqs) = load_business(&s.db, &slug).await.map_err(|e| e.to_string())?.ok_or_else(|| format!("No business with slug '{}'", slug))?;
    record_hit(&s.db, Some(b.id), &format!("mcp:{}", name), "mcp", ua).await;
    let agent = crate::models::classify_agent(ua).to_string();
    match name {
        "get_business_info" => Ok(b.to_json(base, &services, &faqs)),
        "list_services" => Ok(json!({"business": b.name, "services": services.iter().map(|s| s.to_json()).collect::<Vec<_>>(), "booking_mode": b.booking_mode})),
        "check_availability" => {
            let date = args["date"].as_str().and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()).ok_or("date must be YYYY-MM-DD")?;
            let dur = args["service_id"].as_str().and_then(|x| Uuid::parse_str(x).ok()).and_then(|id| services.iter().find(|s| s.id == id)).map(|s| s.duration_min).unwrap_or(b.slot_minutes);
            if b.booking_mode == "quote" {
                return Ok(json!({"note": format!("{} works on quotes, not fixed slots. Use request_quote.", b.name), "slots": []}));
            }
            let slots = availability(&s.db, &b, date, dur).await.map_err(|e| e.to_string())?;
            Ok(json!({"date": date, "duration_minutes": dur, "timezone": "Europe/London", "slots": slots.iter().map(|t| t.format("%Y-%m-%dT%H:%M").to_string()).collect::<Vec<_>>(),
                      "note": if slots.is_empty() { "No free slots on this date. Try another date." } else { "Pick one slot and confirm with the customer before create_booking." }}))
        }
        "create_booking" | "request_quote" => {
            let svc = args["service_id"].as_str().and_then(|x| Uuid::parse_str(x).ok());
            let start = if name == "create_booking" {
                Some(args["start"].as_str().and_then(|t| NaiveDateTime::parse_from_str(t, "%Y-%m-%dT%H:%M").ok()).ok_or("start must be YYYY-MM-DDTHH:MM")?)
            } else {
                None
            };
            let mut details = args["notes"].as_str().or(args["job_description"].as_str()).unwrap_or("").to_string();
            if let Some(pc) = args["postcode"].as_str() {
                details = format!("{} (postcode {})", details, pc);
            }
            let nb = NewBooking {
                service_id: svc,
                kind: if name == "request_quote" { "quote".into() } else { "booking".into() },
                name: args["customer_name"].as_str().unwrap_or("").into(),
                email: args["customer_email"].as_str().unwrap_or("").into(),
                phone: args["customer_phone"].as_str().unwrap_or("").into(),
                start_at: start,
                details,
                source: "mcp".into(),
                agent,
            };
            match create_booking(&s.db, &b, &services, nb).await.map_err(|e| e.to_string())? {
                Ok((id, msg)) => Ok(json!({"status": "pending", "reference": id.to_string()[..8], "booking_id": id, "message": msg})),
                Err(e) => Err(e),
            }
        }
        other => Err(format!("Unknown tool: {}", other)),
    }
}
