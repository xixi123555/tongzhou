-- Playbook 持久化（P7-1）：Postgres + pgvector；payload 存完整 Playbook JSON，向量用于检索。
CREATE EXTENSION IF NOT EXISTS vector;

CREATE TABLE IF NOT EXISTS playbooks (
  playbook_id TEXT PRIMARY KEY,
  payload JSONB NOT NULL,
  vector vector(256) NOT NULL,
  status TEXT NOT NULL,
  visibility_scope TEXT NOT NULL,
  org_id TEXT,
  owner_id TEXT,
  updated_ts_ms BIGINT NOT NULL
);

CREATE INDEX IF NOT EXISTS playbooks_status_idx ON playbooks (status);
CREATE INDEX IF NOT EXISTS playbooks_visibility_idx ON playbooks (visibility_scope, org_id, owner_id);
