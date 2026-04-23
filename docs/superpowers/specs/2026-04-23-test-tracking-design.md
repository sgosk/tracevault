# Test tracking per commit — MVP design

**Status:** draft
**Date:** 2026-04-23
**Scope:** MVP, Python only, LLM-based classification

## 1. Cel

Dla każdego commita w repo widzieć: ile test case'ów zostało dodanych, zmodyfikowanych, usuniętych, jakiego typu (unit / integration / e2e / other_test), i jaki procent z tego napisało AI. Dane testowe są w sealed canonical JSON — wpinają się w chain hash i podpis Ed25519.

Klasyfikacja typu testu robiona jest przez LLM (nie przez path rules), bo rzeczywiste projekty nie trzymają się konwencji na tyle, żeby path‑based dawało sensowne wyniki.

## 2. Zakres MVP

**W zakresie:**
- Język: **tylko Python**. Reszta wspieranych przez `code_nav.rs` języków dochodzi w kolejnych iteracjach.
- Detekcja case'ów: **proste regexy**. Detekcja jest deterministyczna, bez LLM.
- Klasyfikacja typu: **LLM call per case** z wynikiem zamrożonym w canonical JSON (snapshot‑based reprodukowalność).
- Tracking zmian per commit: `added` / `modified` / `deleted`.
- Atrybucja AI per case: boolean + agregaty procentowe.
- UI: sekcja "Test changes" na stronie commita + widget w analytics repo.
- Brak per‑repo konfiguracji w MVP — defaults (model, prompt) shippowane z produktem.

**Poza zakresem:**
- Inne języki niż Python.
- Tree‑sitter / AST detection.
- Grammar v15 fix.
- Async classification worker / osobny seal chain (robimy synchronicznie w commit ingest).
- Runtime validation (parsowanie outputu `pytest`).
- Nowe `PolicyCondition` variants zasilane testami.
- `is_test` flag w `CodeScope`.
- Rename case'a między plikami (traktujemy jako D + A).
- Retry mechanism dla nieudanych LLM calli (manual admin reclassify przyjdzie w fazie 2).
- Per‑repo override modelu / promptu klasyfikatora.

**Świadome kompromisy:**
- **LLM required.** Org bez skonfigurowanego `TRACEVAULT_LLM_*` dostaje feature *off* z bannerem "configure LLM to enable test classification". Brak fallbacku do path rules w MVP.
- **Sync LLM w commit ingest.** Ingest się wydłuża o czas klasyfikacji (typowo kilka sekund dla commitu z kilkoma zmianami testów). Akceptowane, bo commit ingest leci post‑commit, nie w hot‑pathie `git push`.
- **Best‑effort klasyfikacji.** Jeśli LLM zawiedzie dla konkretnego case'a (timeout, 5xx, malformed output) — case jest zapisywany z `test_class = 'unknown'`, `status = 'failed'`, commit ingest *nie failuje*.
- **Reprodukowalność przez snapshot, nie replay.** LLM nie jest deterministyczny, więc nie odtwarzamy klasyfikacji. Zapisujemy `model_id`, `prompt_version`, `reasoning` w canonical JSON razem z klasą — audyt weryfikuje seal, nie powtarza wywołania.

## 3. Model danych

### 3.1. Nowa tabela (migracja)

```sql
CREATE TABLE commit_test_cases (
  id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  commit_id UUID NOT NULL REFERENCES commits(id) ON DELETE CASCADE,
  file_path TEXT NOT NULL,
  suite_name TEXT,                        -- None dla module-level testów
  case_name TEXT NOT NULL,
  start_line INT NOT NULL,
  end_line INT NOT NULL,
  body_hash TEXT NOT NULL,
  change_type CHAR(1) NOT NULL,           -- 'A' | 'M' | 'D'
  test_class TEXT NOT NULL,               -- 'unit' | 'integration' | 'e2e' | 'other_test' | 'unknown'
  classification_reasoning TEXT,          -- LLM's one-sentence justification (null dla 'unknown')
  classification_model TEXT NOT NULL,     -- np. "claude-haiku-4-5-20251001"
  classification_prompt_version TEXT NOT NULL, -- np. "v1.0"
  classification_status TEXT NOT NULL,    -- 'classified' | 'failed' | 'skipped'
  engine_version TEXT NOT NULL,           -- detector version, np. "1.0.0"
  ai_attributed BOOLEAN NOT NULL,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  UNIQUE(commit_id, file_path, suite_name, case_name)
);
CREATE INDEX idx_ctc_commit ON commit_test_cases(commit_id);
CREATE INDEX idx_ctc_class ON commit_test_cases(commit_id, test_class);
CREATE INDEX idx_ctc_status ON commit_test_cases(commit_id, classification_status);
```

### 3.2. Canonical JSON commita (sealed)

Rozszerzenie canonical record w `sealing.rs`. Dodawane **przed** obliczeniem `record_hash`.

```json
{
  "commit_sha": "...",
  "diff_data": { ... },
  "attribution": { ... },
  "test_classification": {
    "engine_version": "1.0.0",
    "classifier_model": "claude-haiku-4-5-20251001",
    "classifier_prompt_version": "v1.0",
    "files": [
      {
        "path": "tests/unit/test_validator.py",
        "cases": [
          {
            "suite": null,
            "name": "test_rejects_zero",
            "change_type": "A",
            "body_hash": "abc...",
            "lines": [12, 18],
            "class": "unit",
            "reasoning": "Test isolates function behavior, no external dependencies.",
            "status": "classified"
          }
        ]
      }
    ]
  }
}
```

Gdy commit nie dotknął żadnego pliku `.py` — klucz `test_classification` w ogóle się nie pojawia (żeby seal commitów bez testów był identyczny jak dziś).

## 4. Detekcja (regex, deterministic)

Nowy moduł: `crates/tracevault-core/src/test_classifier/python.rs`.

### 4.1. Preprocessing

Przed wyszukiwaniem — strip komentarzy i docstringów (zastąpione pustymi liniami, żeby numery linii się zgadzały):

- Linie zaczynające się od `#` (po stripie wiodących whitespace'ów).
- Stringi trójcudzysłowowe (`"""..."""`, `'''...'''`) na początku funkcji / klasy / modułu.

### 4.2. Detekcja case'ów

Case to funkcja `test_*` w jednym z kontekstów:

1. **Module‑level**: `^def (test_\w+)\s*\(` (po stripie komentarzy).
2. **Method w klasie dziedziczącej z `TestCase`**: klasa z baz'ą zawierającą `TestCase` albo `unittest.TestCase`. Wszystkie metody `test_*` w środku.
3. **Funkcja z dekoratorem pytest**: funkcja / metoda bezpośrednio poprzedzona dekoratorem `@pytest.mark.*`. `@pytest.fixture` → *nie* case, pomijamy.

Zakres case'a (`start_line` / `end_line`) — od `def` do ostatniej linii ciała (heurystyka po wcięciach: kolejna linia o wcięciu ≤ wcięcie `def`).

### 4.3. Suite

- Module‑level function → `suite_name = None`.
- Method w klasie → `suite_name = <nazwa klasy>`.

### 4.4. Body hash

1. Weź źródło case'a od `def` do końca ciała.
2. Zamień każdy whitespace run na pojedynczą spację.
3. Usuń wiodący / kończący whitespace per linia.
4. Usuń puste linie.
5. SHA‑256 nad wynikiem.

## 5. Klasyfikacja (LLM)

### 5.1. Flow

Dla każdego case'a ze statusem `'A'` lub `'M'` (added lub modified):

1. Sprawdź cache klasyfikacji (sekcja 5.4). Cache hit → użyj.
2. Zbierz kontekst:
   - `file_path`
   - `suite_name`
   - `case_name`
   - Źródło case'a (od `def` do końca ciała, z komentarzami — przywrócone z oryginału, nie z preprocessed)
   - Top‑level importy w pliku (pierwsze ≤30 linii `import` / `from ... import`)
3. Zrenderuj prompt (sekcja 5.2), zawołaj LLM.
4. Sparsuj response JSON: `{ class, reasoning }`.
5. Jeśli parsing OK i `class ∈ {unit, integration, e2e, other_test}` → status `'classified'`.
6. Każda awaria (timeout, 5xx, malformed JSON, unknown class, rate limit) → status `'failed'`, `class = 'unknown'`, `reasoning = null`. Log warning. Commit ingest kontynuuje.

Dla case'ów `'D'` (deleted): **nie klasyfikujemy**, bierzemy `class` z poprzedniego wiersza dla tego samego `(file_path, suite_name, case_name)`. Jeśli brak historii — `class = 'unknown'`, `status = 'skipped'`.

### 5.2. Prompt

Lokalizacja: `crates/tracevault-server/src/test_classifier/prompts/python_v1.txt`.

```
You are classifying a Python test. Choose exactly one type:
- unit: isolated, no DB / network / filesystem. Mocks and in-memory fakes are OK.
- integration: uses real DB (testcontainers, in-memory sqlite, real ORM), HTTP mocks with pact/wiremock, subprocess, or real message broker.
- e2e: full system flow (browser automation, requests to a running server process, Selenium, Playwright).
- other_test: benchmark, fixture, helper, smoke test, or anything that does not fit above.

Test:
  Path: {file_path}
  Suite: {suite_name_or_module_level}
  Name: {case_name}

Imports in file:
{imports}

Source:
{source}

Respond with JSON and nothing else:
{"class": "<unit|integration|e2e|other_test>", "reasoning": "<one sentence citing specific signals from the code>"}
```

Prompt wersjonowany — każda zmiana treści to nowy plik `python_v2.txt` i bump `CLASSIFIER_PROMPT_VERSION` w kodzie.

### 5.3. Model

Default: `claude-haiku-4-5-20251001` (cost / speed sweet spot dla klasyfikacji).

Wywołanie przez istniejący `LlmProvider` infrastruktury w `tracevault-server/src/llm.rs`. Reuse org‑level LLM (`TRACEVAULT_LLM_*`).

Brak per‑repo override modelu w MVP.

### 5.4. Cache

Klucz: SHA‑256(`classifier_model` + `prompt_version` + `body_hash` + `file_path`).

Wartość: `{ class, reasoning }`.

Tabela:

```sql
CREATE TABLE test_classification_cache (
  cache_key TEXT PRIMARY KEY,
  test_class TEXT NOT NULL,
  reasoning TEXT NOT NULL,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
```

Hit rate: wysoki dla `M` case'ów, gdzie tylko whitespace / formatowanie zmienione (bo `body_hash` się nie zmieni). Dla `A` zazwyczaj miss.

### 5.5. Brak LLM skonfigurowanego dla org

Jeśli `LlmProvider` nie jest skonfigurowany dla org, test_classification pipeline jest **w całości pomijany** — commit ingest nie pisze żadnych wierszy do `commit_test_cases`, nie dodaje `test_classification` do canonical JSON. Commit wygląda jak dotąd.

UI w takiej sytuacji pokazuje baner: *"Configure LLM for this organization to enable test classification."*

## 6. Pipeline ingestu

Rozszerzenie `AttributionService::attribute_commit` w `crates/tracevault-server/src/service/attribution.rs` (lub nowy sąsiadujący service — decyzja implementacyjna).

```
for file in diff_data.files where path ends with ".py":
    source_before = git2 blob at parent tree (empty if new)
    source_after  = git2 blob at current tree (empty if deleted)
    cases_before  = python::detect_cases(source_before)
    cases_after   = python::detect_cases(source_after)
    diff          = diff_cases(cases_before, cases_after)   # A/M/D sets

    for case in diff.added + diff.modified:
        cache_key = compute_cache_key(case)
        result = cache.get(cache_key) or classify_via_llm(case)
        cache.set(cache_key, result)
        persist(case, class=result.class, reasoning=result.reasoning, status=result.status)

    for case in diff.deleted:
        last_class = query_last_seen_class(repo, file_path, suite, case_name)
        persist(case, class=last_class or 'unknown', reasoning=null, status='skipped')

# after all files processed:
include test_classification in canonical JSON
compute record_hash, sign, write commit_seals
```

Obsługa błędów:
- Parse error w regex detectorze → pomiń plik, log warning, `parse_error: true` w canonical JSON dla tego pliku, commit ingest kontynuuje.
- Non‑UTF‑8 blob → `String::from_utf8_lossy`, log warning.
- LLM error → per‑case fail (patrz 5.1), commit ingest kontynuuje.
- LLM totalnie niedostępny przez całą paczkę → wszystkie case'y `status='failed'`, commit się zapieczętuje z sekcją `test_classification` zawierającą same `failed` wpisy.

## 7. Atrybucja AI

Dla każdego wiersza `commit_test_cases` (dowolny `change_type`):

```sql
ai_attributed := EXISTS (
  SELECT 1
  FROM commit_attributions ca
  WHERE ca.commit_id = $commit_id
    AND ca.file_path  = $file_path
    AND ca.confidence > 0.5
    AND ca.line_end   >= $start_line
    AND ca.line_start <= $end_line
)
```

Wartość obliczana przy zapisie, trzymana w kolumnie.

Próg `0.5` zaszyty w MVP.

## 8. API

### 8.1. Szczegóły testów dla commita

```
GET /api/v1/repos/{repo_id}/commits/{commit_sha}/test-cases

Response 200:
{
  "summary": {
    "added":    { "unit": 5, "integration": 2, "e2e": 0, "other_test": 0, "unknown": 0 },
    "modified": { "unit": 0, "integration": 1, "e2e": 0, "other_test": 0, "unknown": 0 },
    "deleted":  { "unit": 0, "integration": 0, "e2e": 1, "other_test": 0, "unknown": 0 },
    "ai_attributed": {
      "added":    { "unit": 3, "integration": 2, "e2e": 0, "other_test": 0 },
      "modified": { "unit": 0, "integration": 1, "e2e": 0, "other_test": 0 },
      "deleted":  { "unit": 0, "integration": 0, "e2e": 0, "other_test": 0 }
    },
    "failed_classifications": 0
  },
  "cases": [
    {
      "file_path": "tests/unit/test_validator.py",
      "suite": null,
      "name": "test_rejects_zero",
      "class": "unit",
      "reasoning": "Test isolates function without DB or network access.",
      "change_type": "A",
      "start_line": 12,
      "end_line": 18,
      "ai_attributed": true,
      "status": "classified"
    }
  ],
  "classifier": {
    "model": "claude-haiku-4-5-20251001",
    "prompt_version": "v1.0"
  }
}
```

Uprawnienie: `TraceView`.

### 8.2. Analytics repo

```
GET /api/v1/repos/{repo_id}/analytics/test-cases?from=YYYY-MM-DD&to=YYYY-MM-DD

Response 200:
{
  "totals": {
    "added":    { "unit": 47, "integration": 12, "e2e": 0, "other_test": 3, "unknown": 1 },
    "modified": { ... },
    "deleted":  { ... }
  },
  "ai_totals": {
    "added":    { "unit": 30, "integration": 8, "e2e": 0, "other_test": 1 },
    ...
  },
  "time_series": [
    { "week_start": "2026-03-30", "added": {...}, "ai_added": {...} }
  ]
}
```

Uprawnienie: `AnalyticsView` (istniejące).

## 9. Frontend

### 9.1. Widok commita

Nowa sekcja **"Test changes"** w istniejącym widoku szczegółów commita. Jeśli commit nie dotknął żadnego pliku `.py` — sekcja ukryta.

Layout:
- Nagłówek: `+5 unit (3 AI) • ~2 integration (2 AI) • −1 e2e` + ewentualnie `⚠ 1 failed classification`.
- Expandable lista zgrupowana po `test_class` → case (file:line, suite prefix jeśli non‑null, ikona `🤖` jeśli `ai_attributed`).
- Hover / tooltip na klasie case'a pokazuje `reasoning`.
- Klik w case → skok do code browsera na `start_line`.
- Classifier metadata (mały footer sekcji): `"Classified by claude-haiku-4-5 (prompt v1.0)"`.

### 9.2. Widget w analytics

Nowy widget w istniejącej stronie analytics repo:
- Stacked bar chart: added per tydzień, ułożony typami, z rozróżnieniem AI vs human (overlay albo osobne kolory per typ).
- Karta summary: "Last 30 days: AI added 47 unit, 12 integration, 0 e2e • Humans added 23 / 8 / 4".
- Respektuje istniejący filtr time range.

Nie dorzucamy osobnej zakładki "Tests" w MVP.

### 9.3. Baner dla org bez LLM

Jeśli user otwiera widok commita w repo org'a bez LLM, a sekcja "Test changes" jest ukryta — zamiast tego mały baner:

> *"Test classification unavailable. Configure an LLM for this organization to enable."*

Link do ustawień org.

## 10. Konfiguracja

**W MVP** — wszystko zaszyte w kodzie:
- Default model klasyfikatora: `claude-haiku-4-5-20251001`.
- Prompt version: `v1.0`.
- Confidence threshold dla AI attribution: `0.5`.
- Detector version: `1.0.0`.

Brak per‑repo i per‑org overrides w MVP. Future work: konfig per org (model, confidence), per repo (włącz/wyłącz klasyfikację).

## 11. Strategia testów

### 11.1. Unit testy — `tracevault-core`

Katalog fixture'ów: `crates/tracevault-core/tests/fixtures/test_classifier/python/`.

Pliki (≥ 4):
- `module_level_pytest.py` — `def test_*` na top level.
- `unittest_class.py` — klasa `TestCase` z metodami `test_*`.
- `pytest_markers.py` — funkcje z `@pytest.mark.parametrize` itp.
- `mixed_comments.py` — case'y z docstringami, komentarzami zawierającymi `def test_`.

Testy:
- `detect_cases_*` — detekcja znajduje oczekiwane case'y, nazwy, sygnatury linii, `suite_name`.
- `diff_cases_*` — table‑driven (empty before / empty after / body unchanged / body whitespace‑only change → not modified / body meaningful change → modified / rename pliku / duplikat nazwy case'a).
- `body_hash_invariance_*` — whitespace i komentarze nie zmieniają hash'a.

### 11.2. Classifier testy — `tracevault-server`

Mock LLM provider (implementuje trait `LlmProvider` zwracając z góry ustawione odpowiedzi).

Testy:
- `classify_case_unit` / `classify_case_integration` / `classify_case_e2e` — given mock, assertion że spec zbiera kontekst, renderuje prompt, parsuje response, persystuje.
- `classify_case_malformed_response` — mock zwraca JSON bez `class` → status `'failed'`, case zapisany.
- `classify_case_unknown_class` — mock zwraca `"class": "wtf"` → status `'failed'`.
- `classify_case_timeout` — mock zwraca `Err(Timeout)` → status `'failed'`.
- `classify_case_cache_hit` — drugi call z tymi samymi parametrami nie uderza w LLM, używa cache'a.
- `classify_case_cache_miss_after_prompt_bump` — prompt version się zmienia → cache miss.

### 11.3. Integration test — `tracevault-server`

Nowy test: `crates/tracevault-server/tests/test_tracking.rs`.

Setup: realny git fixture repo z plikami `.py`, mock LLM provider, sekwencja commitów (add test file → modify test → delete test → skip: brak LLM configu).

Assertions:
- Commit 1: 3 case'y dodane z oczekiwanymi klasami (mock zwraca kontrolowane odpowiedzi).
- Commit 2: 1 case `'M'`, `ai_attributed` zgodny z overlapping attribution.
- Commit 3: 1 case `'D'`, `test_class` z ostatniej klasyfikacji historycznej.
- Commit 4: brak LLM configu → `test_classification` nie istnieje w canonical JSON, `commit_test_cases` bez wierszy.
- Canonical JSON zawiera `test_classification` (dla commitów 1‑3).
- `record_hash` deterministyczny: ten sam fixture + ten sam mock = ten sam hash.

### 11.4. Eval set dla promptu

Plik: `crates/tracevault-server/tests/fixtures/test_classifier/eval_set.json`.

30‑50 ręcznie oklasyfikowanych przykładów Python testów (source + ground truth class).

Osobny test `prompt_accuracy_regression` (ignorowany domyślnie, uruchamiany ręcznie lub na flaga env):
- Puszcza realny LLM (gate za `TRACEVAULT_EVAL_LLM=1` + API key).
- Klasyfikator przechodzi przez eval set.
- Accuracy ≥ 90% na Haiku, ≥ 95% na Sonnecie (baseline do ustawienia po pierwszym runie).
- Każda zmiana promptu → ręczny re‑run tego testu przed merge.

### 11.5. Frontend

Unit testy komponentów Svelte:
- Summary header renderuje poprawnie dla każdego typu.
- Grupowanie case'ów po klasie działa.
- `🤖` ikona dla `ai_attributed: true`.
- Tooltip pokazuje `reasoning`.
- Banner pokazuje się gdy `test_classification` jest pusta a org ma commity `.py`.

## 12. Ryzyka i mitygacje

| Ryzyko | Mitygacja |
|---|---|
| LLM hallucinuje klasę albo reasoning | Structured output (JSON), validation że `class ∈ enum`, reasoning storowany obok — audytor widzi "dlaczego". |
| Model zmienia odpowiedzi w czasie | Snapshot model_id + prompt_version w seal'u. Reprodukcja audit to weryfikacja podpisu, nie re‑klasyfikacja. |
| LLM niedostępny / rate limit | `status='failed'`, commit ingest nie failuje. Admin może triggerować reclassify w fazie 2. |
| Koszt | Haiku default ~\$0.001 / case. 1000 commitów × 5 case'ów dziennie ≈ \$5/dzień. Monitorowane w istniejącym LLM usage tracking. Cache redukuje powtórki. |
| Regex false negative (nietypowe dekoratory, metaklasy) | Akceptowane. Fixture corpus z popularnych projektów jako regresja. |
| Body hash false M przez formatter | Strip whitespace + komentarze przed hashem (sekcja 4.4). |
| Sync LLM wydłuża ingest | Commit ingest jest post‑commit, nie w hot‑pathie `git push`. Timeout per case (10s), log + `status='failed'` przy przekroczeniu. |
| Prompt drift między wersjami | `prompt_version` w seal'u. Eval set jako gate przed bumpem. |
| Non‑UTF‑8 pliki | `String::from_utf8_lossy`, log warning. |
| Canonical JSON bloat przy bardzo dużych commitach | Akceptowane dla MVP. Jeśli problem — sumarium do canonical JSON, szczegóły tylko do tabeli, w przyszłej iteracji. |

## 13. Versioning

W seal'u commita:
- `engine_version` — detector (regex) wersja. Bump przy zmianie logiki detekcji.
- `classifier_model` — model ID z LLM providera, np. `"claude-haiku-4-5-20251001"`.
- `classifier_prompt_version` — prompt file wersja, np. `"v1.0"`.

Bump któregokolwiek ⇒ cache miss dla wszystkich case'ów. Historyczne commity zachowują swoje wersje — analytics może pokazać "classified by different model/prompt" jako info.

## 14. Plan robót

1. Migracja DB: `commit_test_cases`, `test_classification_cache`.
2. `tracevault-core::test_classifier::python`: detector + body hash + diff_cases. Pełne unit testy.
3. `tracevault-server::test_classifier::classifier`: LLM wrapper, prompt rendering, response parsing, cache. Testy z mock LLM.
4. Rozszerzenie `sealing.rs` canonical JSON o `test_classification`.
5. Hook w `AttributionService::attribute_commit` — glue detector + classifier + persist + canonical JSON.
6. Endpointy API: commit test‑cases + analytics.
7. Frontend: sekcja na widoku commita (z reasoning tooltipem i banerem "no LLM").
8. Frontend: widget w analytics repo.
9. Integration testy w `tracevault-server` (w tym deterministic seal z mock LLM).
10. Eval set + prompt accuracy regression test.
11. Dokumentacja w README + docstrings w kodzie.

## 15. Open questions

- Czy widget analytics powinien też pokazywać "total cases in repo at HEAD" (stan bieżący)? MVP: nie, tylko added/modified/deleted w zakresie czasowym.
- Próg confidence `0.5` dla AI attribution — do potwierdzenia z ownerem analytics.
- Eval set accuracy baseline — do ustawienia po pierwszym runie, nie z góry.
- Czy retry dla `status='failed'` ma być automatic (cron) czy manual (admin action)? MVP: żadne, faza 2.
