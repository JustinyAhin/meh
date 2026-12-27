CREATE TABLE kv (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL,
  updated_ms INTEGER NOT NULL
);

CREATE TABLE orgs (
  slug TEXT PRIMARY KEY,
  region_url TEXT NOT NULL,
  organization_url TEXT NOT NULL DEFAULT '',
  fetched_ms INTEGER NOT NULL
);

CREATE TABLE projects (
  org_slug TEXT NOT NULL,
  project_id TEXT NOT NULL,
  slug TEXT NOT NULL,
  name TEXT NOT NULL DEFAULT '',
  platform TEXT NOT NULL DEFAULT '',
  fetched_ms INTEGER NOT NULL,
  PRIMARY KEY (org_slug, project_id)
);

CREATE TABLE environments (
  org_slug TEXT NOT NULL,
  project_id TEXT NOT NULL,
  name TEXT NOT NULL,
  fetched_ms INTEGER NOT NULL,
  PRIMARY KEY (org_slug, project_id, name)
);

CREATE TABLE cache (
  cache_key TEXT PRIMARY KEY,
  payload TEXT NOT NULL,
  fetched_ms INTEGER NOT NULL,
  expires_ms INTEGER NOT NULL
);

CREATE INDEX idx_cache_expires_ms ON cache (expires_ms);
CREATE INDEX idx_cache_fetched_ms ON cache (fetched_ms);
