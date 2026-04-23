-- Per-commit Python test case tracking. Rows are deterministic output of the
-- regex detector in tracevault-core; one row per added/modified/deleted case.
-- Classification columns are intentionally absent in this MVP - they land in a
-- follow-up migration together with the LLM classifier.
CREATE TABLE commit_test_cases (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    commit_id UUID NOT NULL REFERENCES commits(id) ON DELETE CASCADE,
    file_path TEXT NOT NULL,
    -- NULL for module-level tests; class name for methods.
    suite_name TEXT,
    case_name TEXT NOT NULL,
    start_line INT NOT NULL,
    end_line INT NOT NULL,
    body_hash TEXT NOT NULL,
    change_type CHAR(1) NOT NULL, -- 'A' | 'M' | 'D'
    engine_version TEXT NOT NULL,
    ai_attributed BOOLEAN NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- A single case is uniquely identified within a commit by its location.
    -- suite_name is part of the key; NULLs are treated as distinct in UNIQUE,
    -- which is fine here because at most one module-level case with a given
    -- name can appear per file.
    UNIQUE (commit_id, file_path, suite_name, case_name)
);

CREATE INDEX idx_ctc_commit ON commit_test_cases(commit_id);
