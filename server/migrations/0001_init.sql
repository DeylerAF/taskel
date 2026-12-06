-- Initial migration of Taskel. Migrations are forward-only (SPEC section 3).
-- citext: case-insensitive text (for example e-mail addresses). pg_trgm: trigram indexes for text search.
CREATE EXTENSION IF NOT EXISTS citext;
CREATE EXTENSION IF NOT EXISTS pg_trgm;
