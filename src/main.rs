mod audit;
mod mcp;
mod models;
mod seed;
mod web;

use axum::{
    http::{HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
};
use minijinja::Environment;
use sqlx::postgres::PgPoolOptions;
use std::sync::Arc;

#[derive(Clone)]
pub struct AppState {
    pub db: sqlx::PgPool,
    pub tpl: Arc<Environment<'static>>,
}

impl AppState {
    pub fn render(&self, name: &str, ctx: minijinja::Value) -> Response {
        match self.tpl.get_template(name).and_then(|t| t.render(ctx)) {
            Ok(html) => Html(html).into_response(),
            Err(e) => {
                tracing::error!("template {}: {:#}", name, e);
                (StatusCode::INTERNAL_SERVER_ERROR, format!("template error: {}", e)).into_response()
            }
        }
    }
}

pub struct AppError(anyhow::Error);
impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        tracing::error!("{:#}", self.0);
        (StatusCode::INTERNAL_SERVER_ERROR, format!("Something went wrong: {}", self.0)).into_response()
    }
}
impl<E: Into<anyhow::Error>> From<E> for AppError {
    fn from(e: E) -> Self {
        AppError(e.into())
    }
}
pub type AppResult<T> = Result<T, AppError>;

/// Public base URL: PUBLIC_URL env, else derived from proxy headers.
pub fn base_url(h: &HeaderMap) -> String {
    if let Ok(u) = std::env::var("PUBLIC_URL") {
        if !u.is_empty() {
            return u.trim_end_matches('/').to_string();
        }
    }
    let host = h.get("x-forwarded-host").or(h.get("host")).and_then(|v| v.to_str().ok()).unwrap_or("localhost:8080");
    let proto = h.get("x-forwarded-proto").and_then(|v| v.to_str().ok()).unwrap_or(if host.starts_with("localhost") || host.starts_with("127.") { "http" } else { "https" });
    format!("{}://{}", proto, host)
}

fn templates() -> Environment<'static> {
    let mut env = Environment::new();
    macro_rules! t {
        ($($n:literal),*) => { $( env.add_template($n, include_str!(concat!("../templates/", $n))).expect($n); )* };
    }
    t!(
        "base.html", "landing.html", "audit_result.html", "auth.html", "dashboard.html", "profile.html",
        "bookings.html", "traffic.html", "public.html", "directory.html", "developers.html", "msg.html"
    );
    env
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(std::env::var("RUST_LOG").unwrap_or_else(|_| "info,sqlx=warn".into()))
        .init();
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL must be set");
    let db = PgPoolOptions::new().max_connections(10).connect(&url).await?;
    sqlx::raw_sql(include_str!("../migrations/001_init.sql")).execute(&db).await?;
    if std::env::var("SEED_DEMO").map(|v| v != "false").unwrap_or(true) {
        if let Err(e) = seed::ensure_demo(&db).await {
            tracing::warn!("demo seed failed: {:#}", e);
        }
    }
    let state = AppState { db, tpl: Arc::new(templates()) };
    let app = web::router(state);
    let port = std::env::var("PORT").unwrap_or_else(|_| "8080".into());
    let listener = tokio::net::TcpListener::bind(format!("0.0.0.0:{}", port)).await?;
    tracing::info!("AgentReady listening on :{}", port);
    axum::serve(listener, app).await?;
    Ok(())
}
