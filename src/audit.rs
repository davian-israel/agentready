//! AI Visibility Audit: scores any website on how well AI assistants can find,
//! understand and book the business. Free lead magnet for the paid product.

use regex::Regex;
use serde::Serialize;
use std::time::Duration;

#[derive(Serialize, Clone)]
pub struct Check {
    pub name: String,
    pub passed: bool,
    pub points: i32,
    pub max: i32,
    pub detail: String,
    pub fix: String,
}

#[derive(Serialize)]
pub struct Report {
    pub url: String,
    pub score: i32,
    pub grade: String,
    pub checks: Vec<Check>,
    pub error: Option<String>,
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::limited(5))
        .user_agent("AgentReadyAudit/1.0 (+https://agentready.uk)")
        .build()
        .unwrap()
}

async fn fetch_text(c: &reqwest::Client, url: &str) -> Option<(u16, String, String)> {
    let r = c.get(url).send().await.ok()?;
    let status = r.status().as_u16();
    let final_url = r.url().to_string();
    let bytes = r.bytes().await.ok()?;
    let body = String::from_utf8_lossy(&bytes[..bytes.len().min(2_000_000)]).to_string();
    Some((status, final_url, body))
}

pub fn normalise(input: &str) -> Option<url::Url> {
    let t = input.trim();
    let with = if t.starts_with("http://") || t.starts_with("https://") { t.to_string() } else { format!("https://{}", t) };
    let u = url::Url::parse(&with).ok()?;
    let host = u.host_str()?.to_lowercase();
    // basic SSRF guard
    if host == "localhost" || host.ends_with(".internal") || host.ends_with(".local") || host.parse::<std::net::IpAddr>().is_ok() || !host.contains('.') {
        return None;
    }
    Some(u)
}

fn check(name: &str, passed: bool, max: i32, detail: String, fix: &str) -> Check {
    Check { name: name.into(), passed, points: if passed { max } else { 0 }, max, detail, fix: if passed { String::new() } else { fix.into() } }
}

pub async fn run(input: &str) -> Report {
    let Some(u) = normalise(input) else {
        return Report { url: input.into(), score: 0, grade: "-".into(), checks: vec![], error: Some("Enter a public website address, e.g. example.co.uk".into()) };
    };
    let c = client();
    let Some((status, final_url, html)) = fetch_text(&c, u.as_str()).await else {
        return Report { url: u.to_string(), score: 0, grade: "F".into(), checks: vec![], error: Some("Couldn't reach that website. Check the address and try again.".into()) };
    };
    let origin = url::Url::parse(&final_url).ok().map(|x| x.origin().ascii_serialization()).unwrap_or_else(|| u.origin().ascii_serialization());
    let lower = html.to_lowercase();
    let mut checks = vec![];

    checks.push(check("Site loads over HTTPS", final_url.starts_with("https://") && status < 400, 5,
        format!("HTTP {} at {}", status, final_url), "Serve the site over HTTPS with a valid certificate."));

    let title = Regex::new(r"(?is)<title[^>]*>(.*?)</title>").unwrap().captures(&html).map(|c| c[1].trim().to_string()).unwrap_or_default();
    let desc = Regex::new(r#"(?is)<meta[^>]+name=["']description["'][^>]*content=["']([^"']*)"#).unwrap().captures(&html).map(|c| c[1].trim().to_string()).unwrap_or_default();
    checks.push(check("Clear title and description", !title.is_empty() && desc.len() > 40, 10,
        format!("Title: \"{}\" · description {} chars", title.chars().take(70).collect::<String>(), desc.len()),
        "Add a page title and a 1-2 sentence meta description saying what you do and where."));

    let ld_re = Regex::new(r#"(?is)<script[^>]*type=["']application/ld\+json["'][^>]*>(.*?)</script>"#).unwrap();
    let blocks: Vec<serde_json::Value> = ld_re.captures_iter(&html).filter_map(|c| serde_json::from_str(c[1].trim()).ok()).collect();
    let ld_text = blocks.iter().map(|b| b.to_string().to_lowercase()).collect::<Vec<_>>().join(" ");
    checks.push(check("Structured data (JSON-LD)", !blocks.is_empty(), 15,
        format!("{} JSON-LD block(s) found", blocks.len()),
        "Add schema.org JSON-LD so AI can read your business facts without guessing."));
    let biz_types = ["localbusiness", "plumber", "electrician", "hvacbusiness", "homeandconstructionbusiness", "medicalbusiness", "dentist", "beautysalon", "hairsalon", "autorepair", "professionalservice", "organization", "store", "restaurant", "healthandbeautybusiness", "roofingcontractor", "locksmith", "movingcompany", "physician"];
    let has_type = biz_types.iter().any(|t| ld_text.contains(&format!("\"{}\"", t)));
    checks.push(check("Business type declared", has_type, 10,
        if has_type { "LocalBusiness-type schema found".into() } else { "No LocalBusiness/Organization schema".into() },
        "Declare a LocalBusiness (or specific type like Plumber) schema."));

    let phone = ld_text.contains("\"telephone\"") || lower.contains("href=\"tel:") || lower.contains("href='tel:");
    checks.push(check("Phone number machine-readable", phone, 10,
        if phone { "Phone found".into() } else { "No tel: link or telephone field".into() },
        "Add your phone as a tel: link and in JSON-LD 'telephone'."));
    let pc_re = Regex::new(r"(?i)\b[A-Z]{1,2}[0-9][A-Z0-9]?\s?[0-9][A-Z]{2}\b").unwrap();
    let addr = ld_text.contains("postaladdress") || pc_re.is_match(&html);
    checks.push(check("Address / postcode present", addr, 10,
        if addr { "Address or UK postcode found".into() } else { "No address or postcode found".into() },
        "Show your full address or service-area postcode, and add a PostalAddress to JSON-LD."));
    let hours = ld_text.contains("openinghours");
    checks.push(check("Opening hours in structured data", hours, 10,
        if hours { "openingHours found".into() } else { "AI can't tell when you're open".into() },
        "Add openingHours / openingHoursSpecification to your JSON-LD."));
    let prices = html.contains('£') || ld_text.contains("\"price\"") || ld_text.contains("minprice");
    checks.push(check("Prices published", prices, 5,
        if prices { "Prices found".into() } else { "No prices visible".into() },
        "Publish 'from' prices. Assistants favour businesses that state prices."));

    let robots = fetch_text(&c, &format!("{}/robots.txt", origin)).await.map(|r| r.2).unwrap_or_default();
    let blocked = blocks_ai(&robots);
    checks.push(check("AI crawlers allowed (robots.txt)", blocked.is_empty(), 10,
        if blocked.is_empty() { "GPTBot, ClaudeBot and PerplexityBot are allowed".into() } else { format!("Blocked: {}", blocked.join(", ")) },
        "Allow GPTBot, OAI-SearchBot, ClaudeBot and PerplexityBot in robots.txt."));

    let llms = fetch_text(&c, &format!("{}/llms.txt", origin)).await.map(|r| r.0 == 200 && !r.2.to_lowercase().contains("<html")).unwrap_or(false);
    checks.push(check("llms.txt summary for AI", llms, 5,
        if llms { "/llms.txt found".into() } else { "No /llms.txt".into() },
        "Publish /llms.txt: a plain-text summary of your services, prices and booking info."));

    let bookable_markers = ["mcp", "reserveaction", "fresha.com", "booksy.com", "calendly.com", "squareup.com/appointments", "setmore", "simplybook", "agentready"];
    let bookable = bookable_markers.iter().any(|m| lower.contains(m));
    checks.push(check("Bookable by AI agents", bookable, 10,
        if bookable { "Booking integration or agent endpoint detected".into() } else { "No way for an AI agent to book or request a quote".into() },
        "Give agents an MCP endpoint / booking API so ChatGPT and Claude can book you directly."));

    let score: i32 = checks.iter().map(|c| c.points).sum();
    let grade = match score { 85..=100 => "A", 70..=84 => "B", 50..=69 => "C", 30..=49 => "D", _ => "F" }.to_string();
    Report { url: final_url, score, grade, checks, error: None }
}

/// Returns AI bots that robots.txt disallows from "/".
pub fn blocks_ai(robots: &str) -> Vec<String> {
    let bots = ["gptbot", "oai-searchbot", "claudebot", "perplexitybot"];
    let mut blocked = vec![];
    let mut agents: Vec<String> = vec![];
    let mut last_was_agent = false;
    let mut rules: Vec<(Vec<String>, bool)> = vec![]; // (agents, disallow_all)
    for line in robots.lines() {
        let l = line.split('#').next().unwrap_or("").trim().to_lowercase();
        if let Some(a) = l.strip_prefix("user-agent:") {
            if !last_was_agent {
                agents.clear();
            }
            agents.push(a.trim().to_string());
            last_was_agent = true;
        } else if let Some(p) = l.strip_prefix("disallow:") {
            last_was_agent = false;
            if p.trim() == "/" {
                rules.push((agents.clone(), true));
            }
        } else if !l.is_empty() {
            last_was_agent = false;
        }
    }
    for b in bots {
        let specific = rules.iter().any(|(a, all)| *all && a.iter().any(|x| x == b));
        let star = rules.iter().any(|(a, all)| *all && a.iter().any(|x| x == "*"));
        let specific_allowed = robots.to_lowercase().contains(&format!("user-agent: {}", b));
        if specific || (star && !specific_allowed) {
            blocked.push(b.to_string());
        }
    }
    blocked
}

#[cfg(test)]
mod tests {
    #[test]
    fn robots() {
        assert_eq!(super::blocks_ai("User-agent: GPTBot\nDisallow: /\n"), vec!["gptbot"]);
        assert!(super::blocks_ai("User-agent: *\nDisallow: /admin\n").is_empty());
        assert_eq!(super::blocks_ai("User-agent: *\nDisallow: /\n").len(), 4);
    }
}
