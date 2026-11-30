use crate::models::*;
use crate::seed::{hash_password, DEMO_EMAIL, DEMO_PASSWORD};
use crate::{audit, base_url, mcp, AppResult, AppState};
use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
    Form, Json, Router,
};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use chrono::{NaiveDate, NaiveDateTime};
use minijinja::context;
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(landing))
        .route("/health", get(|| async { "ok" }))
        .route("/audit", post(run_audit))
        .route("/developers", get(developers))
        .route("/directory", get(directory))
        .route("/robots.txt", get(robots))
        .route("/llms.txt", get(root_llms))
        .route("/sitemap.xml", get(sitemap))
        .route("/b/{slug}", get(public_page))
        .route("/b/{slug}/book", post(public_book))
        .route("/b/{slug}/llms.txt", get(biz_llms))
        .route("/b/{slug}/jsonld", get(biz_jsonld))
        .route("/b/{slug}/agent.json", get(biz_manifest))
        .route("/b/{slug}/openapi.json", get(biz_openapi))
        .route("/b/{slug}/embed.js", get(biz_embed))
        .route("/api/v1/search", get(api_search))
        .route("/api/v1/b/{slug}", get(api_business))
        .route("/api/v1/b/{slug}/availability", get(api_availability))
        .route("/api/v1/b/{slug}/bookings", post(api_book))
        .route("/mcp", get(mcp::mcp_get).post(mcp::mcp_global))
        .route("/mcp/{slug}", get(mcp::mcp_get).post(mcp::mcp_business))
        .route("/signup", get(signup_page).post(signup))
        .route("/login", get(login_page).post(login))
        .route("/logout", post(logout))
        .route("/app", get(dashboard))
        .route("/app/profile", get(profile).post(save_profile))
        .route("/app/services", post(add_service))
        .route("/app/services/{id}/delete", post(delete_service))
        .route("/app/faqs", post(add_faq))
        .route("/app/faqs/{id}/delete", post(delete_faq))
        .route("/app/bookings", get(bookings))
        .route("/app/bookings/{id}/status", post(booking_status))
        .route("/app/traffic", get(traffic))
        .layer(tower_http::cors::CorsLayer::permissive())
        .layer(tower_http::trace::TraceLayer::new_for_http())
        .with_state(state)
}

fn ua(h: &HeaderMap) -> String {
    h.get("user-agent").and_then(|v| v.to_str().ok()).unwrap_or("").to_string()
}

// ---------- auth ----------

async fn current(s: &AppState, jar: &CookieJar) -> Option<(String, Business)> {
    let token = jar.get("sid")?.value().to_string();
    let (email, bid): (String, Uuid) = sqlx::query_as("SELECT u.email, u.business_id FROM sessions s JOIN users u ON u.id=s.user_id WHERE s.token=$1 AND s.expires_at > now()")
        .bind(token).fetch_optional(&s.db).await.ok()??;
    let b: Business = sqlx::query_as("SELECT id, slug, name, category, description, phone, email, website, address, town, postcode, area_served, hours, booking_mode, slot_minutes, plan, published FROM businesses WHERE id=$1")
        .bind(bid).fetch_one(&s.db).await.ok()?;
    Some((email, b))
}

macro_rules! auth {
    ($s:expr, $jar:expr) => {
        match current(&$s, &$jar).await {
            Some(x) => x,
            None => return Ok(Redirect::to("/login").into_response()),
        }
    };
}

async fn start_session(s: &AppState, jar: CookieJar, uid: Uuid) -> AppResult<CookieJar> {
    use rand::{distributions::Alphanumeric, Rng};
    let token: String = rand::thread_rng().sample_iter(&Alphanumeric).take(48).map(char::from).collect();
    sqlx::query("INSERT INTO sessions (token, user_id, expires_at) VALUES ($1,$2, now() + interval '14 days')").bind(&token).bind(uid).execute(&s.db).await?;
    let mut c = Cookie::new("sid", token);
    c.set_path("/");
    c.set_http_only(true);
    c.set_same_site(SameSite::Lax);
    c.set_secure(std::env::var("RAILWAY_ENVIRONMENT").is_ok());
    Ok(jar.add(c))
}

fn slugify(s: &str) -> String {
    let mut out = String::new();
    for ch in s.to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch)
        } else if !out.ends_with('-') {
            out.push('-')
        }
    }
    out.trim_matches('-').to_string()
}

async fn signup_page(State(s): State<AppState>) -> Response {
    s.render("auth.html", context! { mode => "signup" })
}

#[derive(Deserialize)]
struct SignupForm {
    business: String,
    name: String,
    email: String,
    password: String,
    town: Option<String>,
}

async fn signup(State(s): State<AppState>, jar: CookieJar, Form(f): Form<SignupForm>) -> AppResult<Response> {
    let email = f.email.trim().to_lowercase();
    if f.password.len() < 8 || !email.contains('@') || f.business.trim().is_empty() {
        return Ok(s.render("auth.html", context! { mode => "signup", error => "Enter your business name, a valid email and a password of 8+ characters." }));
    }
    if sqlx::query_scalar::<_, Uuid>("SELECT id FROM users WHERE email=$1").bind(&email).fetch_optional(&s.db).await?.is_some() {
        return Ok(s.render("auth.html", context! { mode => "signup", error => "That email already has an account. Log in instead." }));
    }
    let bid = Uuid::new_v4();
    let mut slug = slugify(&format!("{} {}", f.business, f.town.clone().unwrap_or_default()));
    if sqlx::query_scalar::<_, Uuid>("SELECT id FROM businesses WHERE slug=$1").bind(&slug).fetch_optional(&s.db).await?.is_some() {
        slug = format!("{}-{}", slug, &bid.to_string()[..4]);
    }
    sqlx::query("INSERT INTO businesses (id, slug, name, town, email) VALUES ($1,$2,$3,$4,$5)")
        .bind(bid).bind(&slug).bind(f.business.trim()).bind(f.town.unwrap_or_default().trim()).bind(&email).execute(&s.db).await?;
    let uid = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, business_id, email, name, password_hash) VALUES ($1,$2,$3,$4,$5)")
        .bind(uid).bind(bid).bind(&email).bind(f.name.trim()).bind(hash_password(&f.password)?).execute(&s.db).await?;
    let jar = start_session(&s, jar, uid).await?;
    Ok((jar, Redirect::to("/app/profile")).into_response())
}

async fn login_page(State(s): State<AppState>) -> Response {
    s.render("auth.html", context! { mode => "login", demo_email => DEMO_EMAIL, demo_password => DEMO_PASSWORD })
}

#[derive(Deserialize)]
struct LoginForm {
    email: String,
    password: String,
}

async fn login(State(s): State<AppState>, jar: CookieJar, Form(f): Form<LoginForm>) -> AppResult<Response> {
    use argon2::{PasswordHash, PasswordVerifier};
    let row: Option<(Uuid, String)> = sqlx::query_as("SELECT id, password_hash FROM users WHERE email=$1").bind(f.email.trim().to_lowercase()).fetch_optional(&s.db).await?;
    if let Some((uid, hash)) = row {
        if PasswordHash::new(&hash).map(|p| argon2::Argon2::default().verify_password(f.password.as_bytes(), &p).is_ok()).unwrap_or(false) {
            let jar = start_session(&s, jar, uid).await?;
            return Ok((jar, Redirect::to("/app")).into_response());
        }
    }
    Ok(s.render("auth.html", context! { mode => "login", error => "Email or password not recognised.", demo_email => DEMO_EMAIL, demo_password => DEMO_PASSWORD }))
}

async fn logout(State(s): State<AppState>, jar: CookieJar) -> AppResult<Response> {
    if let Some(c) = jar.get("sid") {
        sqlx::query("DELETE FROM sessions WHERE token=$1").bind(c.value()).execute(&s.db).await?;
    }
    Ok((jar.remove(Cookie::from("sid")), Redirect::to("/")).into_response())
}

// ---------- marketing ----------

async fn landing(State(s): State<AppState>, jar: CookieJar) -> Response {
    let logged_in = current(&s, &jar).await.is_some();
    s.render("landing.html", context! { logged_in })
}

#[derive(Deserialize)]
struct AuditForm {
    url: String,
}

async fn run_audit(State(s): State<AppState>, Form(f): Form<AuditForm>) -> AppResult<Response> {
    let report = audit::run(&f.url).await;
    if report.error.is_none() {
        let _ = sqlx::query("INSERT INTO audits (id, url, score, report) VALUES ($1,$2,$3,$4)")
            .bind(Uuid::new_v4()).bind(&report.url).bind(report.score).bind(serde_json::to_value(&report)?).execute(&s.db).await;
    }
    Ok(s.render("audit_result.html", context! { r => report }))
}

async fn developers(State(s): State<AppState>, headers: HeaderMap) -> Response {
    s.render("developers.html", context! { base => base_url(&headers) })
}

async fn directory(State(s): State<AppState>, headers: HeaderMap) -> AppResult<Response> {
    record_hit(&s.db, None, "/directory", "page", &ua(&headers)).await;
    let list: Vec<Business> = sqlx::query_as("SELECT id, slug, name, category, description, phone, email, website, address, town, postcode, area_served, hours, booking_mode, slot_minutes, plan, published FROM businesses WHERE published AND description <> '' ORDER BY name LIMIT 500")
        .fetch_all(&s.db).await?;
    Ok(s.render("directory.html", context! { list }))
}

async fn robots(headers: HeaderMap) -> Response {
    let b = base_url(&headers);
    (
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        format!("User-agent: *\nAllow: /\nDisallow: /app\n\nUser-agent: GPTBot\nAllow: /\n\nUser-agent: OAI-SearchBot\nAllow: /\n\nUser-agent: ClaudeBot\nAllow: /\n\nUser-agent: PerplexityBot\nAllow: /\n\nSitemap: {}/sitemap.xml\n", b),
    )
        .into_response()
}

async fn root_llms(State(s): State<AppState>, headers: HeaderMap) -> AppResult<Response> {
    record_hit(&s.db, None, "/llms.txt", "llms", &ua(&headers)).await;
    let b = base_url(&headers);
    let list: Vec<(String, String, String, String)> = sqlx::query_as("SELECT slug, name, category, town FROM businesses WHERE published AND description <> '' ORDER BY name LIMIT 1000").fetch_all(&s.db).await?;
    let mut out = format!("# AgentReady directory\n\n> Verified UK local businesses that AI agents can query and book. MCP endpoint: {b}/mcp (tools: search_businesses, get_business_info, list_services, check_availability, create_booking, request_quote). REST: {b}/api/v1/search?q=&location=\n\n## Businesses\n\n");
    for (slug, name, cat, town) in list {
        out.push_str(&format!("- [{}]({}/b/{}/llms.txt): {} in {}\n", name, b, slug, cat, town));
    }
    Ok(([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], out).into_response())
}

async fn sitemap(State(s): State<AppState>, headers: HeaderMap) -> AppResult<Response> {
    let b = base_url(&headers);
    let slugs: Vec<String> = sqlx::query_scalar("SELECT slug FROM businesses WHERE published").fetch_all(&s.db).await?;
    let mut x = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?><urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">");
    x.push_str(&format!("<url><loc>{}/</loc></url><url><loc>{}/directory</loc></url>", b, b));
    for sl in slugs {
        x.push_str(&format!("<url><loc>{}/b/{}</loc></url>", b, sl));
    }
    x.push_str("</urlset>");
    Ok(([(header::CONTENT_TYPE, "application/xml")], x).into_response())
}

// ---------- public business surfaces ----------

macro_rules! biz_or_404 {
    ($s:expr, $slug:expr) => {
        match load_business(&$s.db, &$slug).await? {
            Some(x) => x,
            None => return Ok((StatusCode::NOT_FOUND, "Business not found").into_response()),
        }
    };
}

async fn public_page(State(s): State<AppState>, Path(slug): Path<String>, headers: HeaderMap, Query(q): Query<AvailQuery>) -> AppResult<Response> {
    let (b, services, faqs) = biz_or_404!(s, slug);
    record_hit(&s.db, Some(b.id), &format!("/b/{}", b.slug), "page", &ua(&headers)).await;
    let base = base_url(&headers);
    let ld = serde_json::to_string(&b.json_ld(&base, &services, &faqs))?.replace("</", "<\\/");
    let date = q.date.unwrap_or_else(|| chrono::Utc::now().date_naive() + chrono::Duration::days(1));
    let slots: Vec<String> = if b.booking_mode == "booking" {
        availability(&s.db, &b, date, services.first().map(|x| x.duration_min).unwrap_or(b.slot_minutes)).await?.iter().map(|t| t.format("%Y-%m-%dT%H:%M").to_string()).collect()
    } else {
        vec![]
    };
    let svc: Vec<_> = services.iter().map(|x| context! { id => x.id, name => x.name, description => x.description, price => x.price_label(), duration => x.duration_min }).collect();
    Ok(s.render("public.html", context! { b, services => svc, faqs, ld, base, hours => b.hours_table(), date => date.to_string(), slots, booked => q.booked }))
}

#[derive(Deserialize)]
struct AvailQuery {
    date: Option<NaiveDate>,
    service_id: Option<Uuid>,
    booked: Option<String>,
}

#[derive(Deserialize)]
struct BookForm {
    service_id: Option<String>,
    start: Option<String>,
    name: String,
    email: Option<String>,
    phone: Option<String>,
    details: Option<String>,
}

async fn public_book(State(s): State<AppState>, Path(slug): Path<String>, Form(f): Form<BookForm>) -> AppResult<Response> {
    let (b, services, _) = biz_or_404!(s, slug);
    let nb = NewBooking {
        service_id: f.service_id.as_deref().and_then(|x| Uuid::parse_str(x).ok()),
        kind: if f.start.as_deref().unwrap_or("").is_empty() { "quote".into() } else { "booking".into() },
        name: f.name,
        email: f.email.unwrap_or_default(),
        phone: f.phone.unwrap_or_default(),
        start_at: f.start.as_deref().and_then(|t| NaiveDateTime::parse_from_str(t, "%Y-%m-%dT%H:%M").ok()),
        details: f.details.unwrap_or_default(),
        source: "web".into(),
        agent: String::new(),
    };
    Ok(match create_booking(&s.db, &b, &services, nb).await? {
        Ok((_, msg)) => s.render("msg.html", context! { title => "Request sent", msg, back => format!("/b/{}", b.slug) }),
        Err(e) => s.render("msg.html", context! { title => "Couldn't book that", msg => e, back => format!("/b/{}", b.slug) }),
    })
}

async fn biz_llms(State(s): State<AppState>, Path(slug): Path<String>, headers: HeaderMap) -> AppResult<Response> {
    let (b, services, faqs) = biz_or_404!(s, slug);
    record_hit(&s.db, Some(b.id), "/llms.txt", "llms", &ua(&headers)).await;
    let base = base_url(&headers);
    let mut t = format!("# {}\n\n> {}\n\n", b.name, b.description);
    t.push_str(&format!("- Category: {}\n- Phone: {}\n- Email: {}\n- Address: {}, {}, {}\n- Areas served: {}\n- Booking: {}\n\n",
        b.category, b.phone, b.email, b.address, b.town, b.postcode, b.area_served.join(", "),
        if b.booking_mode == "booking" { "live availability and instant booking requests" } else { "quote requests (job description, the business calls back)" }));
    t.push_str("## Opening hours\n\n");
    for (d, h) in b.hours_table() {
        t.push_str(&format!("- {}: {}\n", d, h));
    }
    t.push_str("\n## Services\n\n");
    for x in &services {
        t.push_str(&format!("- {}: {}. {} min. {}\n", x.name, x.price_label(), x.duration_min, x.description));
    }
    if !faqs.is_empty() {
        t.push_str("\n## FAQs\n\n");
        for f in &faqs {
            t.push_str(&format!("- Q: {}\n  A: {}\n", f.question, f.answer));
        }
    }
    t.push_str(&format!("\n## For AI agents\n\n- MCP server (Streamable HTTP): {base}/mcp/{slug}\n- Tools: get_business_info, list_services, check_availability, create_booking, request_quote\n- REST: {base}/api/v1/b/{slug} · availability: {base}/api/v1/b/{slug}/availability?date=YYYY-MM-DD · bookings: POST {base}/api/v1/b/{slug}/bookings\n- OpenAPI: {base}/b/{slug}/openapi.json\n", base = base, slug = b.slug));
    Ok(([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], t).into_response())
}

async fn biz_jsonld(State(s): State<AppState>, Path(slug): Path<String>, headers: HeaderMap) -> AppResult<Response> {
    let (b, services, faqs) = biz_or_404!(s, slug);
    record_hit(&s.db, Some(b.id), "/jsonld", "jsonld", &ua(&headers)).await;
    Ok(([(header::CONTENT_TYPE, "application/ld+json")], Json(b.json_ld(&base_url(&headers), &services, &faqs))).into_response())
}

async fn biz_manifest(State(s): State<AppState>, Path(slug): Path<String>, headers: HeaderMap) -> AppResult<Response> {
    let (b, _, _) = biz_or_404!(s, slug);
    let base = base_url(&headers);
    Ok(Json(json!({
        "schema_version": "1.0",
        "name": b.name,
        "description": b.description,
        "mcp": {"transport": "streamable-http", "url": format!("{}/mcp/{}", base, b.slug)},
        "openapi": format!("{}/b/{}/openapi.json", base, b.slug),
        "llms_txt": format!("{}/b/{}/llms.txt", base, b.slug),
        "json_ld": format!("{}/b/{}/jsonld", base, b.slug),
        "capabilities": if b.booking_mode == "booking" { json!(["info", "services", "availability", "booking", "quote"]) } else { json!(["info", "services", "quote"]) },
        "contact": {"phone": b.phone, "email": b.email}
    })).into_response())
}

async fn biz_openapi(State(s): State<AppState>, Path(slug): Path<String>, headers: HeaderMap) -> AppResult<Response> {
    let (b, _, _) = biz_or_404!(s, slug);
    let base = base_url(&headers);
    Ok(Json(json!({
        "openapi": "3.1.0",
        "info": {"title": format!("{} booking API", b.name), "version": "1.0", "description": b.description},
        "servers": [{"url": format!("{}/api/v1/b/{}", base, b.slug)}],
        "paths": {
            "/": {"get": {"operationId": "getBusiness", "summary": "Business info, services and hours", "responses": {"200": {"description": "OK"}}}},
            "/availability": {"get": {"operationId": "checkAvailability", "summary": "Free slots for a date", "parameters": [
                {"name": "date", "in": "query", "required": true, "schema": {"type": "string", "format": "date"}},
                {"name": "service_id", "in": "query", "schema": {"type": "string"}}], "responses": {"200": {"description": "OK"}}}},
            "/bookings": {"post": {"operationId": "createBooking", "summary": "Request a booking (with start) or a quote (without start)",
                "requestBody": {"required": true, "content": {"application/json": {"schema": {"type": "object", "required": ["customer_name"], "properties": {
                    "service_id": {"type": "string"}, "start": {"type": "string", "description": "YYYY-MM-DDTHH:MM local UK time"},
                    "customer_name": {"type": "string"}, "customer_email": {"type": "string"}, "customer_phone": {"type": "string"}, "details": {"type": "string"}}}}}},
                "responses": {"201": {"description": "Created"}, "422": {"description": "Invalid or slot unavailable"}}}}
        }
    })).into_response())
}

async fn biz_embed(State(s): State<AppState>, Path(slug): Path<String>, headers: HeaderMap) -> AppResult<Response> {
    let (b, services, faqs) = biz_or_404!(s, slug);
    record_hit(&s.db, Some(b.id), "/embed.js", "jsonld", &ua(&headers)).await;
    let base = base_url(&headers);
    let ld = serde_json::to_string(&b.json_ld(&base, &services, &faqs))?;
    let js = format!(
        "(function(){{var s=document.createElement('script');s.type='application/ld+json';s.text={};document.head.appendChild(s);var l=document.createElement('link');l.rel='alternate';l.type='text/plain';l.title='llms.txt';l.href='{}/b/{}/llms.txt';document.head.appendChild(l);}})();",
        serde_json::to_string(&ld)?, base, b.slug
    );
    Ok(([(header::CONTENT_TYPE, "application/javascript"), (header::CACHE_CONTROL, "public, max-age=3600")], js).into_response())
}

// ---------- REST API ----------

#[derive(Deserialize)]
struct SearchQuery {
    q: Option<String>,
    location: Option<String>,
}

async fn api_search(State(s): State<AppState>, headers: HeaderMap, Query(q): Query<SearchQuery>) -> AppResult<Response> {
    record_hit(&s.db, None, "/api/v1/search", "api", &ua(&headers)).await;
    let qq = q.q.unwrap_or_default().to_lowercase();
    let loc = q.location.unwrap_or_default().to_lowercase();
    let rows: Vec<(String, String, String, String, String)> = sqlx::query_as(
        "SELECT DISTINCT b.slug, b.name, b.category, b.town, b.booking_mode FROM businesses b LEFT JOIN services s ON s.business_id=b.id WHERE b.published \
         AND ($1='' OR lower(b.name) LIKE '%'||$1||'%' OR lower(b.category) LIKE '%'||$1||'%' OR lower(s.name) LIKE '%'||$1||'%') \
         AND ($2='' OR lower(b.town) LIKE '%'||$2||'%' OR lower(b.postcode) LIKE $2||'%' OR EXISTS (SELECT 1 FROM unnest(b.area_served) a WHERE lower(a) LIKE '%'||$2||'%')) LIMIT 20",
    ).bind(qq).bind(loc).fetch_all(&s.db).await?;
    let base = base_url(&headers);
    Ok(Json(json!({"results": rows.iter().map(|r| json!({"slug": r.0, "name": r.1, "category": r.2, "town": r.3, "booking_mode": r.4, "api": format!("{}/api/v1/b/{}", base, r.0), "mcp": format!("{}/mcp/{}", base, r.0)})).collect::<Vec<_>>()})).into_response())
}

async fn api_business(State(s): State<AppState>, Path(slug): Path<String>, headers: HeaderMap) -> AppResult<Response> {
    let (b, services, faqs) = biz_or_404!(s, slug);
    record_hit(&s.db, Some(b.id), "/api/v1/b", "api", &ua(&headers)).await;
    Ok(Json(b.to_json(&base_url(&headers), &services, &faqs)).into_response())
}

async fn api_availability(State(s): State<AppState>, Path(slug): Path<String>, headers: HeaderMap, Query(q): Query<AvailQuery>) -> AppResult<Response> {
    let (b, services, _) = biz_or_404!(s, slug);
    record_hit(&s.db, Some(b.id), "/api/v1/availability", "api", &ua(&headers)).await;
    let Some(date) = q.date else { return Ok((StatusCode::UNPROCESSABLE_ENTITY, Json(json!({"error": "date=YYYY-MM-DD required"}))).into_response()) };
    let dur = q.service_id.and_then(|id| services.iter().find(|x| x.id == id)).map(|x| x.duration_min).unwrap_or(b.slot_minutes);
    let slots = availability(&s.db, &b, date, dur).await?;
    Ok(Json(json!({"date": date, "timezone": "Europe/London", "duration_minutes": dur, "booking_mode": b.booking_mode, "slots": slots.iter().map(|t| t.format("%Y-%m-%dT%H:%M").to_string()).collect::<Vec<_>>()})).into_response())
}

#[derive(Deserialize)]
struct ApiBooking {
    service_id: Option<Uuid>,
    start: Option<String>,
    customer_name: String,
    customer_email: Option<String>,
    customer_phone: Option<String>,
    details: Option<String>,
}

async fn api_book(State(s): State<AppState>, Path(slug): Path<String>, headers: HeaderMap, Json(r): Json<ApiBooking>) -> AppResult<Response> {
    let (b, services, _) = biz_or_404!(s, slug);
    let u = ua(&headers);
    record_hit(&s.db, Some(b.id), "/api/v1/bookings", "api", &u).await;
    let start = match r.start.as_deref() {
        Some(t) if !t.is_empty() => match NaiveDateTime::parse_from_str(t, "%Y-%m-%dT%H:%M") {
            Ok(x) => Some(x),
            Err(_) => return Ok((StatusCode::UNPROCESSABLE_ENTITY, Json(json!({"error": "start must be YYYY-MM-DDTHH:MM"}))).into_response()),
        },
        _ => None,
    };
    let nb = NewBooking {
        service_id: r.service_id, kind: if start.is_some() { "booking".into() } else { "quote".into() },
        name: r.customer_name, email: r.customer_email.unwrap_or_default(), phone: r.customer_phone.unwrap_or_default(),
        start_at: start, details: r.details.unwrap_or_default(), source: "api".into(), agent: classify_agent(&u).into(),
    };
    Ok(match create_booking(&s.db, &b, &services, nb).await? {
        Ok((id, msg)) => (StatusCode::CREATED, Json(json!({"booking_id": id, "reference": &id.to_string()[..8], "status": "pending", "message": msg}))).into_response(),
        Err(e) => (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({"error": e}))).into_response(),
    })
}

// ---------- owner app ----------

fn readiness(b: &Business, services: &[Service], faqs: &[Faq]) -> (i32, Vec<(String, bool)>) {
    let items = vec![
        ("Description of 60+ characters saying what you do and where".to_string(), b.description.len() >= 60),
        ("Phone number".into(), !b.phone.is_empty()),
        ("Street address and postcode".into(), !b.address.is_empty() && !b.postcode.is_empty()),
        ("Areas served (towns or postcode districts)".into(), !b.area_served.is_empty()),
        ("Opening hours".into(), b.hours.iter().any(|h| !h.is_empty())),
        ("At least 3 services".into(), services.len() >= 3),
        ("Prices on every service".into(), !services.is_empty() && services.iter().all(|s| s.price_from_pence.is_some() || !s.price_note.is_empty())),
        ("At least 2 FAQs".into(), faqs.len() >= 2),
        ("Agent endpoints live (MCP, llms.txt, JSON-LD)".into(), b.published),
    ];
    let score = (100 * items.iter().filter(|x| x.1).count() / items.len()) as i32;
    (score, items)
}

async fn dashboard(State(s): State<AppState>, jar: CookieJar, headers: HeaderMap) -> AppResult<Response> {
    let (email, b) = auth!(s, jar);
    let (services, faqs) = load_children(&s.db, b.id).await?;
    let (score, items) = readiness(&b, &services, &faqs);
    let by_agent: Vec<(String, i64)> = sqlx::query_as("SELECT agent, count(*) FROM agent_hits WHERE business_id=$1 AND created_at > now() - interval '30 days' GROUP BY agent ORDER BY 2 DESC")
        .bind(b.id).fetch_all(&s.db).await?;
    let ai_hits: i64 = by_agent.iter().filter(|x| !x.0.starts_with("Browser")).map(|x| x.1).sum();
    let (pending, agent_bookings): (i64, i64) = sqlx::query_as("SELECT count(*) FILTER (WHERE status='pending'), count(*) FILTER (WHERE source IN ('mcp','api')) FROM bookings WHERE business_id=$1")
        .bind(b.id).fetch_one(&s.db).await?;
    let base = base_url(&headers);
    Ok(s.render("dashboard.html", context! { email, b, nav => "dashboard", score, items, by_agent, ai_hits, pending, agent_bookings, base }))
}

async fn profile(State(s): State<AppState>, jar: CookieJar) -> AppResult<Response> {
    let (email, b) = auth!(s, jar);
    let (services, faqs) = load_children(&s.db, b.id).await?;
    let svc: Vec<_> = services.iter().map(|x| context! { id => x.id, name => x.name, price => x.price_label(), duration => x.duration_min, description => x.description }).collect();
    let days: Vec<_> = DAYS.iter().enumerate().map(|(i, d)| context! { i, d, h => b.hours.get(i).cloned().unwrap_or_default() }).collect();
    Ok(s.render("profile.html", context! { email, b, nav => "profile", services => svc, faqs, days, areas => b.area_served.join(", ") }))
}

#[derive(Deserialize)]
struct ProfileForm {
    name: String,
    category: String,
    description: String,
    phone: String,
    email: String,
    website: String,
    address: String,
    town: String,
    postcode: String,
    areas: String,
    booking_mode: String,
    slot_minutes: i32,
    h0: String, h1: String, h2: String, h3: String, h4: String, h5: String, h6: String,
    published: Option<String>,
}

async fn save_profile(State(s): State<AppState>, jar: CookieJar, Form(f): Form<ProfileForm>) -> AppResult<Response> {
    let (_e, b) = auth!(s, jar);
    let clean = |h: &str| {
        let h = h.trim().replace(' ', "");
        if h.contains('-') { h } else { String::new() }
    };
    let hours: Vec<String> = [&f.h0, &f.h1, &f.h2, &f.h3, &f.h4, &f.h5, &f.h6].iter().map(|h| clean(h)).collect();
    sqlx::query("UPDATE businesses SET name=$1, category=$2, description=$3, phone=$4, email=$5, website=$6, address=$7, town=$8, postcode=$9, area_served=$10, booking_mode=$11, slot_minutes=$12, hours=$13, published=$14 WHERE id=$15")
        .bind(f.name.trim()).bind(f.category.trim()).bind(f.description.trim()).bind(f.phone.trim()).bind(f.email.trim()).bind(f.website.trim())
        .bind(f.address.trim()).bind(f.town.trim()).bind(f.postcode.trim().to_uppercase()).bind(split_list(&f.areas))
        .bind(if f.booking_mode == "quote" { "quote" } else { "booking" }).bind(f.slot_minutes.clamp(15, 480)).bind(hours).bind(f.published.is_some())
        .bind(b.id).execute(&s.db).await?;
    Ok(Redirect::to("/app/profile").into_response())
}

#[derive(Deserialize)]
struct ServiceForm {
    name: String,
    description: Option<String>,
    price: Option<String>,
    price_note: Option<String>,
    duration_min: Option<i32>,
}

async fn add_service(State(s): State<AppState>, jar: CookieJar, Form(f): Form<ServiceForm>) -> AppResult<Response> {
    let (_e, b) = auth!(s, jar);
    let pence = f.price.as_deref().map(|p| p.trim().trim_start_matches('£')).filter(|p| !p.is_empty()).and_then(|p| p.parse::<f64>().ok()).map(|p| (p * 100.0).round() as i32);
    sqlx::query("INSERT INTO services (id, business_id, name, description, price_from_pence, price_note, duration_min) VALUES ($1,$2,$3,$4,$5,$6,$7)")
        .bind(Uuid::new_v4()).bind(b.id).bind(f.name.trim()).bind(f.description.unwrap_or_default()).bind(pence).bind(f.price_note.unwrap_or_default()).bind(f.duration_min.unwrap_or(60).clamp(15, 600))
        .execute(&s.db).await?;
    Ok(Redirect::to("/app/profile").into_response())
}

async fn delete_service(State(s): State<AppState>, jar: CookieJar, Path(id): Path<Uuid>) -> AppResult<Response> {
    let (_e, b) = auth!(s, jar);
    sqlx::query("DELETE FROM services WHERE id=$1 AND business_id=$2").bind(id).bind(b.id).execute(&s.db).await?;
    Ok(Redirect::to("/app/profile").into_response())
}

#[derive(Deserialize)]
struct FaqForm {
    question: String,
    answer: String,
}

async fn add_faq(State(s): State<AppState>, jar: CookieJar, Form(f): Form<FaqForm>) -> AppResult<Response> {
    let (_e, b) = auth!(s, jar);
    sqlx::query("INSERT INTO faqs (id, business_id, question, answer) VALUES ($1,$2,$3,$4)").bind(Uuid::new_v4()).bind(b.id).bind(f.question.trim()).bind(f.answer.trim()).execute(&s.db).await?;
    Ok(Redirect::to("/app/profile").into_response())
}

async fn delete_faq(State(s): State<AppState>, jar: CookieJar, Path(id): Path<Uuid>) -> AppResult<Response> {
    let (_e, b) = auth!(s, jar);
    sqlx::query("DELETE FROM faqs WHERE id=$1 AND business_id=$2").bind(id).bind(b.id).execute(&s.db).await?;
    Ok(Redirect::to("/app/profile").into_response())
}

async fn bookings(State(s): State<AppState>, jar: CookieJar) -> AppResult<Response> {
    let (email, b) = auth!(s, jar);
    let list: Vec<Booking> = sqlx::query_as(
        "SELECT k.id, k.kind, k.customer_name, k.customer_email, k.customer_phone, k.start_at, k.duration_min, k.details, k.source, k.agent, k.status, k.created_at, sv.name AS service_name \
         FROM bookings k LEFT JOIN services sv ON sv.id=k.service_id WHERE k.business_id=$1 ORDER BY k.created_at DESC LIMIT 200",
    ).bind(b.id).fetch_all(&s.db).await?;
    Ok(s.render("bookings.html", context! { email, b, nav => "bookings", list }))
}

#[derive(Deserialize)]
struct StatusForm {
    status: String,
}

async fn booking_status(State(s): State<AppState>, jar: CookieJar, Path(id): Path<Uuid>, Form(f): Form<StatusForm>) -> AppResult<Response> {
    let (_e, b) = auth!(s, jar);
    if ["accepted", "declined", "pending"].contains(&f.status.as_str()) {
        sqlx::query("UPDATE bookings SET status=$1 WHERE id=$2 AND business_id=$3").bind(&f.status).bind(id).bind(b.id).execute(&s.db).await?;
    }
    Ok(Redirect::to("/app/bookings").into_response())
}

async fn traffic(State(s): State<AppState>, jar: CookieJar) -> AppResult<Response> {
    let (email, b) = auth!(s, jar);
    let hits: Vec<(String, String, String, chrono::DateTime<chrono::Utc>)> = sqlx::query_as("SELECT agent, kind, path, created_at FROM agent_hits WHERE business_id=$1 ORDER BY created_at DESC LIMIT 300")
        .bind(b.id).fetch_all(&s.db).await?;
    let rows: Vec<_> = hits.iter().map(|h| context! { agent => h.0, kind => h.1, path => h.2, at => h.3.format("%Y-%m-%d %H:%M").to_string() }).collect();
    Ok(s.render("traffic.html", context! { email, b, nav => "traffic", rows }))
}

#[allow(dead_code)]
fn _html(s: String) -> Html<String> {
    Html(s)
}
