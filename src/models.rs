use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Business {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    pub category: String,
    pub description: String,
    pub phone: String,
    pub email: String,
    pub website: String,
    pub address: String,
    pub town: String,
    pub postcode: String,
    pub area_served: Vec<String>,
    pub hours: Vec<String>,
    pub booking_mode: String,
    pub slot_minutes: i32,
    pub plan: String,
    pub published: bool,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Service {
    pub id: Uuid,
    pub business_id: Uuid,
    pub name: String,
    pub description: String,
    pub price_from_pence: Option<i32>,
    pub price_note: String,
    pub duration_min: i32,
}

impl Service {
    pub fn price_label(&self) -> String {
        match self.price_from_pence {
            Some(p) => format!("from £{}.{:02}{}", p / 100, p % 100, if self.price_note.is_empty() { String::new() } else { format!(" ({})", self.price_note) }),
            None if !self.price_note.is_empty() => self.price_note.clone(),
            None => "price on request".into(),
        }
    }
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id, "name": self.name, "description": self.description,
            "price_from_gbp": self.price_from_pence.map(|p| p as f64 / 100.0),
            "price": self.price_label(), "duration_minutes": self.duration_min
        })
    }
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Faq {
    pub id: Uuid,
    pub question: String,
    pub answer: String,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Booking {
    pub id: Uuid,
    pub kind: String,
    pub customer_name: String,
    pub customer_email: String,
    pub customer_phone: String,
    pub start_at: Option<NaiveDateTime>,
    pub duration_min: i32,
    pub details: String,
    pub source: String,
    pub agent: String,
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub service_name: Option<String>,
}

pub const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const SCHEMA_DAYS: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];

impl Business {
    pub fn hours_for(&self, date: NaiveDate) -> Option<(NaiveTime, NaiveTime)> {
        let h = self.hours.get(date.weekday().num_days_from_monday() as usize)?;
        let (a, b) = h.split_once('-')?;
        Some((NaiveTime::parse_from_str(a.trim(), "%H:%M").ok()?, NaiveTime::parse_from_str(b.trim(), "%H:%M").ok()?))
    }

    pub fn opening_hours_schema(&self) -> Vec<String> {
        self.hours
            .iter()
            .enumerate()
            .filter(|(_, h)| !h.is_empty())
            .map(|(i, h)| format!("{} {}", SCHEMA_DAYS[i], h))
            .collect()
    }

    pub fn hours_table(&self) -> Vec<(String, String)> {
        DAYS.iter()
            .enumerate()
            .map(|(i, d)| (d.to_string(), self.hours.get(i).filter(|h| !h.is_empty()).cloned().unwrap_or_else(|| "Closed".into())))
            .collect()
    }

    /// schema.org JSON-LD: LocalBusiness + OfferCatalog + FAQPage + ReserveAction.
    pub fn json_ld(&self, base: &str, services: &[Service], faqs: &[Faq]) -> Value {
        let url = format!("{}/b/{}", base, self.slug);
        let offers: Vec<Value> = services
            .iter()
            .map(|s| {
                let mut o = json!({"@type": "Offer", "itemOffered": {"@type": "Service", "name": s.name, "description": s.description}});
                if let Some(p) = s.price_from_pence {
                    o["priceSpecification"] = json!({"@type": "PriceSpecification", "minPrice": p as f64 / 100.0, "priceCurrency": "GBP"});
                }
                o
            })
            .collect();
        let mut biz = json!({
            "@context": "https://schema.org",
            "@type": "LocalBusiness",
            "@id": url,
            "name": self.name,
            "description": self.description,
            "url": if self.website.is_empty() { url.clone() } else { self.website.clone() },
            "telephone": self.phone,
            "email": self.email,
            "address": {"@type": "PostalAddress", "streetAddress": self.address, "addressLocality": self.town, "postalCode": self.postcode, "addressCountry": "GB"},
            "areaServed": self.area_served,
            "openingHours": self.opening_hours_schema(),
            "hasOfferCatalog": {"@type": "OfferCatalog", "name": format!("{} services", self.name), "itemListElement": offers},
            "potentialAction": {
                "@type": "ReserveAction",
                "target": {"@type": "EntryPoint", "urlTemplate": format!("{}/api/v1/b/{}/bookings", base, self.slug), "httpMethod": "POST", "contentType": "application/json"}
            },
            "additionalProperty": {"@type": "PropertyValue", "name": "mcpEndpoint", "value": format!("{}/mcp/{}", base, self.slug)}
        });
        if !self.category.is_empty() {
            biz["keywords"] = json!(self.category);
        }
        if faqs.is_empty() {
            biz
        } else {
            let faq = json!({
                "@context": "https://schema.org", "@type": "FAQPage",
                "mainEntity": faqs.iter().map(|f| json!({"@type": "Question", "name": f.question, "acceptedAnswer": {"@type": "Answer", "text": f.answer}})).collect::<Vec<_>>()
            });
            json!([biz, faq])
        }
    }

    pub fn to_json(&self, base: &str, services: &[Service], faqs: &[Faq]) -> Value {
        json!({
            "slug": self.slug, "name": self.name, "category": self.category, "description": self.description,
            "phone": self.phone, "email": self.email, "website": self.website,
            "address": {"street": self.address, "town": self.town, "postcode": self.postcode, "country": "GB"},
            "area_served": self.area_served,
            "opening_hours": self.hours_table().into_iter().map(|(d, h)| json!({"day": d, "hours": h})).collect::<Vec<_>>(),
            "booking_mode": self.booking_mode,
            "services": services.iter().map(|s| s.to_json()).collect::<Vec<_>>(),
            "faqs": faqs.iter().map(|f| json!({"q": f.question, "a": f.answer})).collect::<Vec<_>>(),
            "profile_url": format!("{}/b/{}", base, self.slug),
            "mcp_endpoint": format!("{}/mcp/{}", base, self.slug),
        })
    }
}

pub async fn load_business(db: &PgPool, slug: &str) -> anyhow::Result<Option<(Business, Vec<Service>, Vec<Faq>)>> {
    let b: Option<Business> = sqlx::query_as("SELECT id, slug, name, category, description, phone, email, website, address, town, postcode, area_served, hours, booking_mode, slot_minutes, plan, published FROM businesses WHERE slug=$1 AND published")
        .bind(slug)
        .fetch_optional(db)
        .await?;
    let Some(b) = b else { return Ok(None) };
    let (s, f) = load_children(db, b.id).await?;
    Ok(Some((b, s, f)))
}

pub async fn load_children(db: &PgPool, id: Uuid) -> anyhow::Result<(Vec<Service>, Vec<Faq>)> {
    let s: Vec<Service> = sqlx::query_as("SELECT id, business_id, name, description, price_from_pence, price_note, duration_min FROM services WHERE business_id=$1 ORDER BY created_at")
        .bind(id)
        .fetch_all(db)
        .await?;
    let f: Vec<Faq> = sqlx::query_as("SELECT id, question, answer FROM faqs WHERE business_id=$1 ORDER BY question").bind(id).fetch_all(db).await?;
    Ok((s, f))
}

/// Free slots on a date for a given duration.
pub async fn availability(db: &PgPool, b: &Business, date: NaiveDate, duration: i32) -> anyhow::Result<Vec<NaiveDateTime>> {
    let Some((open, close)) = b.hours_for(date) else { return Ok(vec![]) };
    let taken: Vec<(NaiveDateTime, i32)> = sqlx::query_as(
        "SELECT start_at, duration_min FROM bookings WHERE business_id=$1 AND start_at::date=$2 AND status IN ('pending','accepted') AND start_at IS NOT NULL",
    )
    .bind(b.id)
    .bind(date)
    .fetch_all(db)
    .await?;
    let now = (Utc::now() + Duration::hours(1)).naive_utc();
    let step = Duration::minutes(b.slot_minutes.max(15) as i64);
    let dur = Duration::minutes(duration.max(15) as i64);
    let mut out = vec![];
    let mut t = date.and_time(open);
    let end = date.and_time(close);
    while t + dur <= end {
        let clash = taken.iter().any(|(s, d)| t < *s + Duration::minutes(*d as i64) && *s < t + dur);
        if !clash && t > now {
            out.push(t);
        }
        t += step;
    }
    Ok(out)
}

pub struct NewBooking {
    pub service_id: Option<Uuid>,
    pub kind: String,
    pub name: String,
    pub email: String,
    pub phone: String,
    pub start_at: Option<NaiveDateTime>,
    pub details: String,
    pub source: String,
    pub agent: String,
}

/// Validates and stores a booking or quote request. Returns (id, message) or an error message.
pub async fn create_booking(db: &PgPool, b: &Business, services: &[Service], nb: NewBooking) -> anyhow::Result<Result<(Uuid, String), String>> {
    if nb.name.trim().is_empty() || (nb.email.trim().is_empty() && nb.phone.trim().is_empty()) {
        return Ok(Err("customer_name and at least one of customer_email or customer_phone are required".into()));
    }
    let svc = nb.service_id.and_then(|id| services.iter().find(|s| s.id == id));
    if nb.service_id.is_some() && svc.is_none() {
        return Ok(Err("service_id not found for this business; call list_services first".into()));
    }
    let duration = svc.map(|s| s.duration_min).unwrap_or(b.slot_minutes);
    let kind = if nb.kind == "quote" || b.booking_mode == "quote" || nb.start_at.is_none() { "quote" } else { "booking" };
    if kind == "booking" {
        let start = nb.start_at.unwrap();
        let free = availability(db, b, start.date(), duration).await?;
        if !free.contains(&start) {
            return Ok(Err(format!(
                "{} is not available. Call check_availability for {} and pick one of the returned slots.",
                start.format("%Y-%m-%d %H:%M"),
                start.date()
            )));
        }
    }
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO bookings (id, business_id, service_id, kind, customer_name, customer_email, customer_phone, start_at, duration_min, details, source, agent) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)")
        .bind(id).bind(b.id).bind(svc.map(|s| s.id)).bind(kind)
        .bind(nb.name.trim()).bind(nb.email.trim()).bind(nb.phone.trim())
        .bind(if kind == "booking" { nb.start_at } else { None }).bind(duration)
        .bind(nb.details.trim()).bind(&nb.source).bind(&nb.agent)
        .execute(db).await?;
    let msg = if kind == "booking" {
        format!(
            "Booking request received for {} at {}. Reference {}. Status: pending confirmation by {} (usually within a few hours).",
            svc.map(|s| s.name.as_str()).unwrap_or("an appointment"),
            nb.start_at.unwrap().format("%A %d %B %Y %H:%M"),
            &id.to_string()[..8],
            b.name
        )
    } else {
        format!("Quote request sent to {}. Reference {}. They will contact the customer directly.", b.name, &id.to_string()[..8])
    };
    Ok(Ok((id, msg)))
}

pub fn classify_agent(ua: &str) -> &'static str {
    let u = ua.to_lowercase();
    if u.contains("gptbot") || u.contains("oai-searchbot") || u.contains("chatgpt") || u.contains("openai") {
        "ChatGPT / OpenAI"
    } else if u.contains("claude") || u.contains("anthropic") {
        "Claude / Anthropic"
    } else if u.contains("perplexity") {
        "Perplexity"
    } else if u.contains("google-extended") || u.contains("googleother") || u.contains("gemini") {
        "Gemini / Google AI"
    } else if u.contains("googlebot") {
        "Google Search"
    } else if u.contains("bingbot") || u.contains("copilot") {
        "Bing / Copilot"
    } else if u.contains("applebot") {
        "Apple"
    } else if u.contains("mcp") || u.contains("python") || u.contains("node") || u.contains("curl") || u.contains("axios") || u.contains("httpx") {
        "Other agent / API client"
    } else {
        "Browser / other"
    }
}

pub async fn record_hit(db: &PgPool, business_id: Option<Uuid>, path: &str, kind: &str, ua: &str) {
    let _ = sqlx::query("INSERT INTO agent_hits (id, business_id, path, kind, agent, user_agent) VALUES ($1,$2,$3,$4,$5,$6)")
        .bind(Uuid::new_v4())
        .bind(business_id)
        .bind(path)
        .bind(kind)
        .bind(classify_agent(ua))
        .bind(ua.chars().take(300).collect::<String>())
        .execute(db)
        .await;
}

pub fn split_list(s: &str) -> Vec<String> {
    s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()
}
