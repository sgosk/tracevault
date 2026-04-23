# Test identification + UI — subspec (E2E slice)

**Status:** draft
**Date:** 2026-04-23
**Parent spec:** [2026-04-23-test-tracking-design.md](./2026-04-23-test-tracking-design.md)
**Scope:** pierwsza faza, dostarcza e2e slice — wykrywanie test case'ów w Pythonie + prezentacja w UI. **Bez klasyfikacji typu** (unit/integration/e2e). Klasyfikacja LLM wchodzi w kolejnej fazie, zgodnie z parent spec'em.

## 1. Cel

Dla każdego commita widzieć listę test case'ów, które zostały dodane / zmodyfikowane / usunięte, i jaki procent z nich napisało AI. Bez rozbicia na typy — wszystkie traktujemy jako generyczne "test case'y". Pełny vertical slice: detekcja → storage → API → UI.

Ta faza dostarcza mierzalną wartość sama w sobie (*"AI napisało 62% test case'ów w ostatnim sprincie"*) i buduje fundament, na który dokłada się klasyfikacja w kolejnej iteracji.

## 2. Zakres

**W zakresie:**
- Detekcja Python test case'ów regexami (bez LLM, deterministyczne).
- Per‑commit tracking: `added` / `modified` / `deleted`.
- Atrybucja AI per case.
- UI: sekcja "Test changes" na widoku commita, widget "AI test contributions" w analytics repo.
- Pełne testy (unit + integration + frontend).

**Poza zakresem (przyszłe fazy):**
- Klasyfikacja typu testu (unit/integration/e2e) — parent spec.
- LLM provider, prompty, cache klasyfikacji — parent spec.
- Inne języki niż Python.
- Konfigurowalność (per‑repo / per‑org).
- Rename case'a między plikami (traktujemy jako D + A).
- Retry mechanism dla błędów parsowania.

## 3. Model danych

### 3.1. Nowa tabela (migracja)

Pola klasyfikacyjne **pominięte** — zostaną dołożone w kolejnej fazie w kolejnej migracji.

```sql
CREATE TABLE commit_test_cases (
  id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  commit_id UUID NOT NULL REFERENCES commits(id) ON DELETE CASCADE,
  file_path TEXT NOT NULL,
  suite_name TEXT,               -- None dla module-level testów
  case_name TEXT NOT NULL,
  start_line INT NOT NULL,
  end_line INT NOT NULL,
  body_hash TEXT NOT NULL,
  change_type CHAR(1) NOT NULL,  -- 'A' | 'M' | 'D'
  engine_version TEXT NOT NULL,  -- detector version, np. "1.0.0"
  ai_attributed BOOLEAN NOT NULL,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  UNIQUE(commit_id, file_path, suite_name, case_name)
);
CREATE INDEX idx_ctc_commit ON commit_test_cases(commit_id);
```

W kolejnej fazie migracja doda: `test_class`, `classification_reasoning`, `classification_model`, `classification_prompt_version`, `classification_status`.

### 3.2. Canonical JSON commita (sealed)

```json
"test_cases": {
  "engine_version": "1.0.0",
  "files": [
    {
      "path": "tests/test_validator.py",
      "cases": [
        {
          "suite": null,
          "name": "test_rejects_zero",
          "change_type": "A",
          "body_hash": "abc...",
          "lines": [12, 18]
        }
      ]
    }
  ]
}
```

Nazwa klucza: `test_cases` (nie `test_classification` — to zostanie dla parent spec'a jak dołączymy klasyfikację).

Gdy commit nie dotknął pliku `.py` — klucz w ogóle się nie pojawia, żeby seal commitów bez testów był identyczny jak dziś.

## 4. Detekcja

Nowy moduł: `crates/tracevault-core/src/test_classifier/python.rs` (nazwa `test_classifier` zostaje dla spójności z kolejną fazą, mimo że na razie nie klasyfikuje).

Szczegóły — patrz **parent spec, sekcja 4**. Skrót:

- Preprocessing: strip komentarzy `#` i docstringów `"""..."""` (pozostaje whitespace żeby numery linii były zachowane).
- Detekcja case'a:
  1. Module‑level funkcja `^def (test_\w+)\s*\(`
  2. Metoda `test_*` w klasie dziedziczącej z `TestCase` / `unittest.TestCase`
  3. Funkcja z dekoratorem `@pytest.mark.*`
- Suite: `None` dla module‑level, `<nazwa klasy>` dla metody.
- Body hash: SHA‑256 nad źródłem po normalizacji whitespace + usunięciu komentarzy.

## 5. Pipeline ingestu

Rozszerzenie `AttributionService::attribute_commit` w `crates/tracevault-server/src/service/attribution.rs`.

Przebieg dla każdego pliku `.py` w diff'ie:

1. `source_before` = blob z parent tree (pusty dla nowego pliku).
2. `source_after` = blob z current tree (pusty dla usuniętego).
3. `python::detect_cases(source_before)` i `python::detect_cases(source_after)` → zbiory.
4. `diff_cases()` → `{ added, modified, deleted }` po `(suite_name, case_name)` + body hash.
5. Dla każdego zmienionego case'a policz `ai_attributed` (sekcja 6).
6. Zagreguj wynik, włącz do canonical JSON pod `test_cases`.
7. Persystuj wiersze do `commit_test_cases` po sealu.

**Obsługa błędów:**
- Parse error na pliku → log warning, `parse_error: true` w canonical JSON dla pliku, commit ingest *nie failuje*.
- Non‑UTF‑8 blob → `String::from_utf8_lossy`, log warning.

## 6. Atrybucja AI

Identyczna jak w parent spec'u, sekcja 7:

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

Próg `0.5` zaszyty.

## 7. API

### 7.1. Test cases commita

```
GET /api/v1/repos/{repo_id}/commits/{commit_sha}/test-cases

Response 200:
{
  "summary": {
    "added": 5,
    "modified": 2,
    "deleted": 1,
    "ai_attributed": {
      "added": 3,
      "modified": 2,
      "deleted": 0
    }
  },
  "cases": [
    {
      "file_path": "tests/test_validator.py",
      "suite": null,
      "name": "test_rejects_zero",
      "change_type": "A",
      "start_line": 12,
      "end_line": 18,
      "ai_attributed": true
    }
  ],
  "engine_version": "1.0.0"
}
```

Uprawnienie: `TraceView`.

### 7.2. Analytics repo

```
GET /api/v1/repos/{repo_id}/analytics/test-cases?from=YYYY-MM-DD&to=YYYY-MM-DD

Response 200:
{
  "totals": {
    "added": 62,
    "modified": 18,
    "deleted": 4
  },
  "ai_totals": {
    "added": 38,
    "modified": 14,
    "deleted": 1
  },
  "time_series": [
    {
      "week_start": "2026-03-30",
      "added": 15, "modified": 4, "deleted": 1,
      "ai_added": 9, "ai_modified": 3, "ai_deleted": 0
    }
  ]
}
```

Uprawnienie: `AnalyticsView`.

## 8. Frontend

### 8.1. Widok commita

Nowa sekcja **"Test changes"** w istniejącym widoku szczegółów commita. Ukryta gdy commit nie dotknął żadnego pliku `.py`.

Layout:
- Nagłówek: `+5 tests (3 AI) • ~2 tests (2 AI) • −1 test`
- Lista case'ów (bez grupowania po typie — flat), sortowana: A → M → D, w obrębie grupy po ścieżce pliku.
- Każdy wiersz: ikona change_type (`+` / `~` / `−`), path, `ClassName::` jeśli suite non‑null, `case_name`, ikona `🤖` jeśli `ai_attributed`.
- Klik w case → skok do code browsera na `start_line`.

### 8.2. Widget analytics

Nowy widget w istniejącej stronie analytics repo:
- Linie / słupki: test case changes per tydzień, z nakładką AI vs human (dwa kolory).
- Karta summary: `"Last 30 days: 84 test case changes • 53 by AI (63%)"`.
- Podzielone proporcje A/M/D w karcie osobno.
- Respektuje istniejący filtr time range.

Nie dorzucamy osobnej zakładki "Tests".

## 9. Strategia testów

### 9.1. Unit — `tracevault-core`

Fixture'y w `crates/tracevault-core/tests/fixtures/test_classifier/python/`:
- `module_level_pytest.py`
- `unittest_class.py`
- `pytest_markers.py`
- `mixed_comments.py`

Testy:
- `detect_cases_*` — lokalizuje case'y, poprawna nazwa suite, start/end_line.
- `diff_cases_*` — table‑driven (empty before, empty after, body unchanged, whitespace only, meaningful change, rename pliku, duplikat nazwy).
- `body_hash_invariance_*` — whitespace i komentarze nie zmieniają hasha.

### 9.2. Integration — `tracevault-server`

Nowy test: `crates/tracevault-server/tests/test_identification.rs`.

Setup: realny git fixture repo, sekwencja commitów.

Assertions:
- Commit 1 (add test file): 3 rows w `commit_test_cases`, wszystkie `A`.
- Commit 2 (modify body): 1 row `M`, pozostałe bez zmian (nie duplikowane).
- Commit 3 (delete file): 3 rows `D`.
- Commit 4 (whitespace‑only edit): brak nowych rows (body_hash niezmieniony).
- `ai_attributed` poprawne dla case'a overlappingującego z attribution.
- Canonical JSON zawiera `test_cases` sekcję.
- `record_hash` deterministyczny (ten sam fixture → ten sam hash).

### 9.3. Frontend

Unit testy komponentów Svelte:
- Summary header formatuje poprawnie dla różnych kombinacji (same A, same M, wszystkie zero, failed edge case).
- Lista case'ów renderuje flat, sortowanie działa.
- `🤖` ikona dla `ai_attributed: true`.
- Klik w case triggeruje navigation do code browsera.
- Widget analytics renderuje time series.

## 10. Ryzyka i mitygacje

| Ryzyko | Mitygacja |
|---|---|
| Regex false negative (nietypowe dekoratory, metaklasy) | Akceptowane. Fixture corpus regresyjny. Dokumentujemy ograniczenia. |
| Body hash false M przez formatter | Strip whitespace + komentarze przed hashem. |
| Non‑UTF‑8 pliki | `String::from_utf8_lossy`, log warning. |
| Duplikat nazwy case'a w tej samej suite | Tie‑break po `start_line`. Udokumentowane. |
| Sekcja `test_cases` rośnie w dużych commitach | Akceptowane dla MVP. Parent spec adresuje w przyszłości. |
| Fragmentacja UI gdy dojdzie klasyfikacja | Sekcja "Test changes" zaprojektowana tak, żeby klasyfikacja dała się dołożyć jako grupowanie, bez redesign'u. |

## 11. Plan robót

1. Migracja DB: `commit_test_cases` (bez pól klasyfikacji).
2. `tracevault-core::test_classifier::python` — detector + body hash + diff_cases. Unit testy.
3. Rozszerzenie `sealing.rs` canonical JSON o `test_cases`.
4. Hook w `AttributionService::attribute_commit` — glue detector + persist + canonical JSON.
5. API endpoints: commit test‑cases + analytics.
6. Frontend: sekcja na widoku commita.
7. Frontend: widget w analytics repo.
8. Integration testy w `tracevault-server`.
9. Dokumentacja w README + docstrings.

## 12. Przejście do kolejnej fazy (klasyfikacja)

Po dostarczeniu tej fazy:
- Migracja dokładająca kolumny klasyfikacyjne do `commit_test_cases`.
- Nowa tabela `test_classification_cache`.
- LLM classifier pipeline (parent spec §5).
- UI upgrade: grupowanie po `test_class`, tooltip z `reasoning`, footer z `classifier metadata`.
- Baner dla org bez LLM.
- Eval set + prompt accuracy regression.

Parent spec opisuje tę fazę w całości. Subspec kończy się tak, żeby dołączenie klasyfikacji było *dodaniem kolumn i UI upgrade'm*, nie przebudową fundamentu.

## 13. Open questions

- Czy widok commita ma pokazywać total count case'ów w repo (kontekst), czy tylko delta w tym commicie? MVP: tylko delta.
- Próg confidence `0.5` dla AI attribution — do potwierdzenia z ownerem analytics.
- Czy widget analytics ma domyślny time range (30 dni?), czy follow istniejący filter UI repo'a? Preferencja: follow existing.
