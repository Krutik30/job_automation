-- Multi-provider AI gateway (docs/ai/AI_GATEWAY.md). Additive only.
-- Ollama (direct or workers) keeps working exactly as before: every task
-- route below starts as 'ollama_default' and online providers start
-- disabled with no key.

-- Online providers. API keys are stored only encrypted (AES-256-GCM, key in
-- AI_CREDENTIALS_KEY, provider id as associated data) and never returned.
CREATE TABLE ai_providers (
    id VARCHAR(20) PRIMARY KEY,
    enabled BOOLEAN NOT NULL DEFAULT FALSE,
    api_key_ciphertext BYTEA,
    api_key_nonce BYTEA,
    default_model VARCHAR(120),
    -- Models an administrator allows (empty = only the default model).
    models TEXT[] NOT NULL DEFAULT '{}',
    timeout_secs INTEGER NOT NULL DEFAULT 120,
    max_retries INTEGER NOT NULL DEFAULT 1,
    max_output_tokens INTEGER NOT NULL DEFAULT 8192,
    requests_per_minute INTEGER NOT NULL DEFAULT 30,
    max_concurrency INTEGER NOT NULL DEFAULT 2,
    -- Prices are entered by the administrator (USD per million tokens) and
    -- only used to estimate cost; check the provider's pricing page.
    input_usd_per_mtok NUMERIC(10, 4) NOT NULL DEFAULT 0,
    output_usd_per_mtok NUMERIC(10, 4) NOT NULL DEFAULT 0,
    -- Administrator's statement that this key is on a paid/billed plan
    -- (data-use terms differ between free and paid tiers).
    paid_tier BOOLEAN NOT NULL DEFAULT FALSE,
    last_test_at TIMESTAMPTZ,
    last_test_ok BOOLEAN,
    last_error TEXT,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_by UUID REFERENCES users(id) ON DELETE SET NULL,
    CHECK (id IN ('gemini', 'openai', 'anthropic')),
    CHECK (timeout_secs BETWEEN 10 AND 600),
    CHECK (max_retries BETWEEN 0 AND 5),
    CHECK (max_output_tokens BETWEEN 256 AND 64000),
    CHECK (requests_per_minute BETWEEN 1 AND 10000),
    CHECK (max_concurrency BETWEEN 1 AND 32),
    CHECK (input_usd_per_mtok >= 0 AND output_usd_per_mtok >= 0)
);
INSERT INTO ai_providers (id, default_model, max_output_tokens) VALUES
    ('gemini', 'gemini-2.5-flash', 8192),
    ('openai', NULL, 8192),
    ('anthropic', 'claude-opus-5-5', 16000);

-- Per-task routing (configurable defaults, not hard-coded restrictions).
CREATE TABLE ai_task_routes (
    task VARCHAR(30) PRIMARY KEY,
    -- ollama_default: the existing Ollama behaviour (AI_EXECUTION and the
    -- worker routing policy). Strict modes never use another target.
    mode VARCHAR(20) NOT NULL DEFAULT 'ollama_default',
    -- Optional model per target for this task, e.g. {"gemini": "…"}.
    models JSONB NOT NULL DEFAULT '{}'::jsonb,
    -- Preferred / any-available modes only use further targets when TRUE.
    allow_fallback BOOLEAN NOT NULL DEFAULT FALSE,
    -- Order of fallback targets: ollama_local, ollama_oracle, gemini, openai, anthropic.
    fallback_order TEXT[] NOT NULL DEFAULT '{}',
    -- Users may pick their own provider for this task (Account page).
    user_selectable BOOLEAN NOT NULL DEFAULT FALSE,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_by UUID REFERENCES users(id) ON DELETE SET NULL,
    CHECK (task IN ('default', 'job_analysis_bulk', 'job_analysis', 'resume', 'resume_import', 'cover_letter', 'interview')),
    CHECK (mode IN ('ollama_default', 'local_only', 'oracle_only', 'gemini_only', 'openai_only', 'anthropic_only',
                    'local_preferred', 'cloud_preferred', 'any_available'))
);
INSERT INTO ai_task_routes (task, user_selectable) VALUES
    ('default', FALSE),
    ('job_analysis_bulk', FALSE),
    ('job_analysis', FALSE),
    ('resume', TRUE),
    ('resume_import', FALSE),
    ('cover_letter', TRUE),
    ('interview', TRUE);

-- Per-user privacy and limits.
ALTER TABLE user_settings ADD COLUMN external_ai_consent BOOLEAN NOT NULL DEFAULT FALSE;
ALTER TABLE user_settings ADD COLUMN external_ai_consent_at TIMESTAMPTZ;
-- Online providers this user allows (subset of gemini/openai/anthropic).
ALTER TABLE user_settings ADD COLUMN external_ai_providers TEXT[] NOT NULL DEFAULT '{}';
-- The user's choice for tasks whose route is user_selectable (NULL = route default).
ALTER TABLE user_settings ADD COLUMN ai_preferred_target VARCHAR(20);
-- Administrator override of the monthly online-AI limit (NULL = instance default).
ALTER TABLE user_settings ADD COLUMN ai_monthly_limit_usd NUMERIC(10, 2);

-- Usage accounting: metadata only, never prompts or responses.
CREATE TABLE ai_usage (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    task VARCHAR(30) NOT NULL,
    -- ollama | gemini | openai | anthropic
    provider VARCHAR(20) NOT NULL,
    model VARCHAR(120),
    -- ok | error | rate_limited | blocked | timeout
    status VARCHAR(20) NOT NULL,
    error_kind VARCHAR(40),
    input_tokens INTEGER NOT NULL DEFAULT 0,
    output_tokens INTEGER NOT NULL DEFAULT 0,
    est_cost_usd NUMERIC(12, 6) NOT NULL DEFAULT 0,
    latency_ms INTEGER NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX idx_ai_usage_created ON ai_usage (created_at);
CREATE INDEX idx_ai_usage_user_month ON ai_usage (user_id, created_at);
