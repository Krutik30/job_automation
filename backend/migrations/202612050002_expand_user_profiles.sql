ALTER TABLE user_profiles
    ADD COLUMN headline VARCHAR(200),
    ADD COLUMN professional_summary TEXT,
    ADD COLUMN phone VARCHAR(30),
    ADD COLUMN location VARCHAR(200),
    ADD COLUMN linkedin_url TEXT,
    ADD COLUMN github_url TEXT,
    ADD COLUMN portfolio_url TEXT;