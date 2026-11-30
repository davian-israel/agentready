# AgentReady: get small businesses found and booked by AI agents

Customers increasingly ask ChatGPT, Claude, Gemini and Perplexity to find a plumber, electrician or physio, yet most small businesses are unreadable to AI and can't be booked by an agent. AgentReady fixes that for trades, clinics and local services outside the beauty marketplaces.

## What it does
- **Free AI Visibility Audit** (`/`): scans any website for HTTPS, meta, JSON-LD, LocalBusiness type, phone, address/postcode, opening hours, prices, robots.txt AI-crawler access, llms.txt and agent bookability. Gives a score out of 100 with fixes. Lead magnet.
- **Verified business profile**: services, prices, hours, areas served, FAQs, and quote mode or slot-booking mode.
- **Agent surfaces for every business**, generated automatically:
  - `/b/{slug}` public page with schema.org `LocalBusiness` + `OfferCatalog` + `FAQPage` + `ReserveAction`
  - `/b/{slug}/llms.txt`, `/b/{slug}/jsonld`, `/b/{slug}/agent.json`, `/b/{slug}/openapi.json`
  - `/b/{slug}/embed.js`: one script tag that injects the structured data into the owner's own website
- **MCP server** (Streamable HTTP, stateless JSON-RPC 2.0, protocol 2025-06-18)
  - `/mcp`: directory-wide (`search_businesses` plus all business tools with a `business` argument)
  - `/mcp/{slug}`: a single business
  - tools: `get_business_info`, `list_services`, `check_availability`, `create_booking`, `request_quote`
- **REST API**: `/api/v1/search`, `/api/v1/b/{slug}`, `/availability`, `POST /bookings`
- **Owner dashboard**: profile score checklist, bookings and quote inbox (accept/decline), and AI-agent traffic analytics showing which AI read or booked you (ChatGPT, Claude, Perplexity, Gemini, Bing).
- `robots.txt` that welcomes AI crawlers, a root `llms.txt` directory and `sitemap.xml`.

Every booking is a *request*. Slots are validated against opening hours and existing bookings, double-booking is rejected, and the owner confirms.

## Stack
Rust (Axum 0.8, Tokio) · minijinja + HTMX · PostgreSQL (sqlx) · reqwest/rustls for audits · Docker → Railway.

## Run locally
```bash
export DATABASE_URL=postgres://postgres@localhost/agentready
cargo run
# http://localhost:8080  demo login: demo@agentready.uk / demo1234
```

## Try the MCP server
```bash
curl -s localhost:8080/mcp -H 'content-type: application/json' \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"search_businesses","arguments":{"query":"boiler","location":"Ipswich"}}}'
```
To add it to Claude or ChatGPT as a custom connector, use `https://<your-domain>/mcp`.

## Environment
| Var | Purpose |
|---|---|
| `DATABASE_URL` | Postgres (required) |
| `PORT` | HTTP port |
| `PUBLIC_URL` | Canonical base URL used in generated links (otherwise taken from request headers) |
| `SEED_DEMO` | `false` to skip the three demo businesses |

## Roadmap
Stripe billing (Pro £49, Agency £299) · email/SMS alerts on new bookings · Google Calendar and Outlook sync · Google Business Profile import · OAuth for MCP write tools · UCP/ACP checkout for product sellers · white-label agency workspace · bulk audits from the Companies House / CQC lists.
