-- LLM-based test classification, C-lite variant: classification is DB-only
-- side data that is populated by a background task spawned after commit
-- ingest finishes. It is NOT part of the sealed canonical JSON, so seal
-- chain is unaffected.
--
-- New rows land in `commit_test_cases` with classification_status='pending'
-- and get updated to 'classified' or 'failed' by the classifier service.

ALTER TABLE commit_test_cases
    ADD COLUMN test_class TEXT,
    ADD COLUMN classification_reasoning TEXT,
    ADD COLUMN classification_model TEXT,
    ADD COLUMN classification_prompt_version TEXT,
    ADD COLUMN classification_status TEXT NOT NULL DEFAULT 'pending';

CREATE INDEX idx_ctc_classification_status
    ON commit_test_cases(commit_id, classification_status);

-- Cache keyed by (model, prompt_version, body_hash). Lets re-ingest and
-- cherry-picks reuse prior classifications for free. Small table; we do not
-- expire rows — prompt bump changes cache_key so stale entries become unused
-- but harmless.
CREATE TABLE test_classification_cache (
    cache_key TEXT PRIMARY KEY,
    test_class TEXT NOT NULL,
    reasoning TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
