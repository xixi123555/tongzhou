-- 云端审计账本只追加表：触发器禁止 UPDATE、DELETE 与 TRUNCATE。
CREATE TABLE IF NOT EXISTS audit_records (
  ledger_seq BIGSERIAL PRIMARY KEY,
  session_id TEXT NOT NULL,
  record_id TEXT NOT NULL,
  record_seq BIGINT NOT NULL,
  record_hash TEXT NOT NULL,
  prev_record_hash TEXT NOT NULL,
  record_json BYTEA NOT NULL,
  ledger_head_hash TEXT NOT NULL,
  ledger_signature BYTEA NOT NULL,
  anchored_ts_ms BIGINT NOT NULL,
  received_ts_ms BIGINT NOT NULL DEFAULT (EXTRACT(EPOCH FROM now()) * 1000)::BIGINT,
  UNIQUE (session_id, record_seq)
);

CREATE OR REPLACE FUNCTION audit_records_append_only() RETURNS trigger AS $$
BEGIN
  RAISE EXCEPTION 'audit_records is append-only';
END;
$$ LANGUAGE plpgsql;

DROP TRIGGER IF EXISTS audit_records_no_update ON audit_records;
CREATE TRIGGER audit_records_no_update
  BEFORE UPDATE OR DELETE ON audit_records
  FOR EACH ROW EXECUTE FUNCTION audit_records_append_only();

DROP TRIGGER IF EXISTS audit_records_no_truncate ON audit_records;
CREATE TRIGGER audit_records_no_truncate
  BEFORE TRUNCATE ON audit_records
  FOR EACH STATEMENT EXECUTE FUNCTION audit_records_append_only();
