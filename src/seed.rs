use sqlx::PgPool;
use uuid::Uuid;

pub const DEMO_EMAIL: &str = "demo@agentready.uk";
pub const DEMO_PASSWORD: &str = "demo1234";

pub fn hash_password(pw: &str) -> anyhow::Result<String> {
    use argon2::password_hash::{rand_core::OsRng, PasswordHasher, SaltString};
    let salt = SaltString::generate(&mut OsRng);
    Ok(argon2::Argon2::default().hash_password(pw.as_bytes(), &salt).map_err(|e| anyhow::anyhow!("{e}"))?.to_string())
}

struct Demo {
    slug: &'static str,
    name: &'static str,
    category: &'static str,
    desc: &'static str,
    phone: &'static str,
    address: &'static str,
    town: &'static str,
    postcode: &'static str,
    areas: &'static [&'static str],
    hours: [&'static str; 7],
    mode: &'static str,
    services: &'static [(&'static str, &'static str, Option<i32>, &'static str, i32)],
    faqs: &'static [(&'static str, &'static str)],
}

const DEMOS: &[Demo] = &[
    Demo {
        slug: "orwell-plumbing-heating", name: "Orwell Plumbing & Heating", category: "Plumber, heating engineer, boiler service",
        desc: "Gas Safe registered plumbing and heating engineers covering Ipswich and East Suffolk. Boiler servicing, repairs, landlord gas safety certificates and emergency call-outs.",
        phone: "01473 555 010", address: "14 Fore Street", town: "Ipswich", postcode: "IP4 1JU",
        areas: &["Ipswich", "Felixstowe", "Woodbridge", "Kesgrave", "IP1", "IP2", "IP3", "IP4", "IP5"],
        hours: ["08:00-18:00", "08:00-18:00", "08:00-18:00", "08:00-18:00", "08:00-18:00", "09:00-13:00", ""], mode: "booking",
        services: &[
            ("Annual boiler service", "Full service of gas boiler with Gas Safe record.", Some(8500), "", 60),
            ("Landlord gas safety certificate (CP12)", "Gas safety check of all appliances, certificate same day.", Some(7000), "up to 3 appliances", 60),
            ("Leak or blockage repair", "Diagnosis and repair of leaks, taps, toilets and blockages.", Some(9000), "first hour, parts extra", 60),
        ],
        faqs: &[("Are you Gas Safe registered?", "Yes, all our engineers are Gas Safe registered."), ("Do you do emergency call-outs?", "Yes, 7 days a week across IP postcodes; call 01473 555 010.")],
    },
    Demo {
        slug: "deben-electrical", name: "Deben Electrical Services", category: "Electrician, EICR, EV charger installer",
        desc: "NICEIC approved electricians for homes and landlords in Suffolk. Rewires, consumer units, EICR reports and EV charger installation.",
        phone: "01394 555 020", address: "3 Thoroughfare", town: "Woodbridge", postcode: "IP12 1AA",
        areas: &["Woodbridge", "Ipswich", "Felixstowe", "IP12", "IP13", "IP4"],
        hours: ["08:00-17:00", "08:00-17:00", "08:00-17:00", "08:00-17:00", "08:00-16:00", "", ""], mode: "quote",
        services: &[
            ("EICR (landlord electrical report)", "Electrical installation condition report for rental properties.", Some(15000), "1-2 bed", 120),
            ("EV charger installation", "Supply and fit of a 7kW smart home charger, OZEV approved.", Some(85000), "", 240),
            ("Consumer unit upgrade", "Replace old fuse box with a modern RCBO consumer unit.", Some(55000), "", 360),
        ],
        faqs: &[("Are you NICEIC approved?", "Yes, registration number available on request."), ("How quickly can you quote?", "Usually within 24 hours, often from photos.")],
    },
    Demo {
        slug: "felixstowe-physio", name: "Felixstowe Physio Clinic", category: "Physiotherapist, sports massage",
        desc: "HCPC registered physiotherapists treating back pain, sports injuries and post-operative rehab. Self-referral welcome, insurance accepted.",
        phone: "01394 555 030", address: "22 Hamilton Road", town: "Felixstowe", postcode: "IP11 7AX",
        areas: &["Felixstowe", "Ipswich", "Trimley", "IP11"],
        hours: ["09:00-19:00", "09:00-19:00", "09:00-19:00", "09:00-19:00", "09:00-17:00", "09:00-13:00", ""], mode: "booking",
        services: &[
            ("Initial physio assessment", "45-minute assessment and first treatment.", Some(6500), "", 45),
            ("Follow-up physio session", "30-minute follow-up treatment.", Some(4800), "", 30),
            ("Sports massage", "Deep tissue sports massage.", Some(5000), "", 60),
        ],
        faqs: &[("Do I need a GP referral?", "No, you can book directly."), ("Do you accept health insurance?", "Yes, Bupa, AXA and Vitality.")],
    },
];

pub async fn ensure_demo(db: &PgPool) -> anyhow::Result<()> {
    let exists: Option<Uuid> = sqlx::query_scalar("SELECT id FROM users WHERE email=$1").bind(DEMO_EMAIL).fetch_optional(db).await?;
    if exists.is_some() {
        return Ok(());
    }
    for (i, d) in DEMOS.iter().enumerate() {
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO businesses (id, slug, name, category, description, phone, email, address, town, postcode, area_served, hours, booking_mode, slot_minutes, plan) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,'pro') ON CONFLICT (slug) DO NOTHING")
            .bind(id).bind(d.slug).bind(d.name).bind(d.category).bind(d.desc).bind(d.phone)
            .bind(format!("hello@{}.example", d.slug)).bind(d.address).bind(d.town).bind(d.postcode)
            .bind(d.areas.iter().map(|s| s.to_string()).collect::<Vec<_>>())
            .bind(d.hours.iter().map(|s| s.to_string()).collect::<Vec<_>>())
            .bind(d.mode).bind(if d.mode == "booking" { 30 } else { 60 })
            .execute(db).await?;
        for (n, desc, p, note, dur) in d.services {
            sqlx::query("INSERT INTO services (id, business_id, name, description, price_from_pence, price_note, duration_min) VALUES ($1,$2,$3,$4,$5,$6,$7)")
                .bind(Uuid::new_v4()).bind(id).bind(n).bind(desc).bind(p).bind(note).bind(dur).execute(db).await?;
        }
        for (q, a) in d.faqs {
            sqlx::query("INSERT INTO faqs (id, business_id, question, answer) VALUES ($1,$2,$3,$4)").bind(Uuid::new_v4()).bind(id).bind(q).bind(a).execute(db).await?;
        }
        if i == 0 {
            sqlx::query("INSERT INTO users (id, business_id, email, name, password_hash) VALUES ($1,$2,$3,'Demo Owner',$4)")
                .bind(Uuid::new_v4()).bind(id).bind(DEMO_EMAIL).bind(hash_password(DEMO_PASSWORD)?).execute(db).await?;
            for (agent, kind, path) in [("ChatGPT / OpenAI", "mcp", "mcp:check_availability"), ("Claude / Anthropic", "mcp", "mcp:list_services"), ("Perplexity", "llms", "/llms.txt"), ("ChatGPT / OpenAI", "page", "/b/orwell-plumbing-heating"), ("Gemini / Google AI", "jsonld", "/jsonld")] {
                sqlx::query("INSERT INTO agent_hits (id, business_id, path, kind, agent, user_agent, created_at) VALUES ($1,$2,$3,$4,$5,'seed', now() - (random() * interval '10 days'))")
                    .bind(Uuid::new_v4()).bind(id).bind(path).bind(kind).bind(agent).execute(db).await?;
            }
            sqlx::query("INSERT INTO bookings (id, business_id, kind, customer_name, customer_email, customer_phone, details, source, agent) VALUES ($1,$2,'quote','Helen Ward','helen@example.com','07700 900123','Radiator not heating upstairs, combi boiler 8 years old (postcode IP4 3AB)','mcp','ChatGPT / OpenAI')")
                .bind(Uuid::new_v4()).bind(id).execute(db).await?;
        }
    }
    Ok(())
}
