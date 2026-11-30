CREATE TABLE IF NOT EXISTS businesses (
    id UUID PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    category TEXT NOT NULL DEFAULT '',
    description TEXT NOT NULL DEFAULT '',
    phone TEXT NOT NULL DEFAULT '',
    email TEXT NOT NULL DEFAULT '',
    website TEXT NOT NULL DEFAULT '',
    address TEXT NOT NULL DEFAULT '',
    town TEXT NOT NULL DEFAULT '',
    postcode TEXT NOT NULL DEFAULT '',
    area_served TEXT[] NOT NULL DEFAULT '{}',
    -- 7 entries Mon..Sun, "09:00-17:00" or "" for closed
    hours TEXT[] NOT NULL DEFAULT '{"09:00-17:00","09:00-17:00","09:00-17:00","09:00-17:00","09:00-17:00","",""}',
    booking_mode TEXT NOT NULL DEFAULT 'booking', -- booking | quote
    slot_minutes INT NOT NULL DEFAULT 60,
    plan TEXT NOT NULL DEFAULT 'free',
    published BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS users (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    email TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    password_hash TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS sessions (
    token TEXT PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    expires_at TIMESTAMPTZ NOT NULL
);

CREATE TABLE IF NOT EXISTS services (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    price_from_pence INT,
    price_note TEXT NOT NULL DEFAULT '',
    duration_min INT NOT NULL DEFAULT 60,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS faqs (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    question TEXT NOT NULL,
    answer TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS bookings (
    id UUID PRIMARY KEY,
    business_id UUID NOT NULL REFERENCES businesses(id) ON DELETE CASCADE,
    service_id UUID REFERENCES services(id) ON DELETE SET NULL,
    kind TEXT NOT NULL DEFAULT 'booking', -- booking | quote
    customer_name TEXT NOT NULL,
    customer_email TEXT NOT NULL DEFAULT '',
    customer_phone TEXT NOT NULL DEFAULT '',
    start_at TIMESTAMP,
    duration_min INT NOT NULL DEFAULT 60,
    details TEXT NOT NULL DEFAULT '',
    source TEXT NOT NULL DEFAULT 'web', -- web | api | mcp
    agent TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'pending', -- pending | accepted | declined
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS bookings_biz ON bookings(business_id, start_at);

CREATE TABLE IF NOT EXISTS agent_hits (
    id UUID PRIMARY KEY,
    business_id UUID REFERENCES businesses(id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    kind TEXT NOT NULL, -- page | llms | jsonld | api | mcp
    agent TEXT NOT NULL,
    user_agent TEXT NOT NULL DEFAULT '',
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS agent_hits_biz ON agent_hits(business_id, created_at DESC);

CREATE TABLE IF NOT EXISTS audits (
    id UUID PRIMARY KEY,
    url TEXT NOT NULL,
    score INT NOT NULL,
    report JSONB NOT NULL,
    email TEXT NOT NULL DEFAULT '',
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
