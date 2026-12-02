-- Ableton Skin Lab Workshop D1 schema

CREATE TABLE IF NOT EXISTS meta (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS skins (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  author TEXT NOT NULL,
  description TEXT NOT NULL DEFAULT '',
  tags TEXT NOT NULL DEFAULT '',
  colors_json TEXT NOT NULL DEFAULT '[]',
  preview_key TEXT NOT NULL,
  preview_type TEXT NOT NULL DEFAULT 'image/jpeg',
  package_key TEXT NOT NULL,
  package_size INTEGER NOT NULL,
  package_sha256 TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'pending',
  downloads INTEGER NOT NULL DEFAULT 0,
  likes INTEGER NOT NULL DEFAULT 0,
  owner_token_hash TEXT NOT NULL DEFAULT '',
  tg_message_id INTEGER,
  created_at INTEGER NOT NULL,
  approved_at INTEGER
);

CREATE INDEX IF NOT EXISTS idx_skins_status_created ON skins(status, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_skins_status_downloads ON skins(status, downloads DESC);
CREATE INDEX IF NOT EXISTS idx_skins_status_likes ON skins(status, likes DESC);

CREATE TABLE IF NOT EXISTS skin_likes (
  skin_id TEXT NOT NULL,
  install_id TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  PRIMARY KEY (skin_id, install_id)
);

CREATE TABLE IF NOT EXISTS reports (
  id TEXT PRIMARY KEY,
  skin_id TEXT NOT NULL,
  reason TEXT NOT NULL,
  created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS installs (
  install_id TEXT PRIMARY KEY,
  first_seen INTEGER NOT NULL,
  last_seen INTEGER NOT NULL,
  version TEXT NOT NULL DEFAULT '',
  lang TEXT NOT NULL DEFAULT ''
);

CREATE INDEX IF NOT EXISTS idx_installs_last_seen ON installs(last_seen DESC);

CREATE TABLE IF NOT EXISTS rate_limits (
  bucket TEXT PRIMARY KEY,
  count INTEGER NOT NULL,
  reset_at INTEGER NOT NULL
);
