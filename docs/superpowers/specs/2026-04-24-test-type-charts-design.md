# Test type analytics — charts redesign

**Status:** draft
**Date:** 2026-04-24
**Parent:** [2026-04-24-test-analytics-charts-design.md](./2026-04-24-test-analytics-charts-design.md)
**Scope:** UI + backend thin slice. Redesign `/orgs/{slug}/analytics/tests` to promote `test_class` (unit/integration/e2e/other/unclassified) to a first-class narrative axis. Hackathon demo — priorytet "pokaż moc feature" nad kompletnością.

## 1. Cel

LLM klasyfikator (commity `5ea262f`, `ab34f56`) już zapisuje `test_class` na `commit_test_cases`, ale nic tego jeszcze nie wystawia do UI. Strona `/analytics/tests` pokazuje wyłącznie oś AI vs Human × A/M/D — mocna narracja "AI przejmuje testy" jest, ale unikalnego differentiatora feature'u (klasyfikacja typu testu × atrybucja AI) na stronie nie widać.

Redesign wykresów, tak żeby:

1. **Demo w 10s** — widz otwiera stronę i od razu widzi, że klasyfikujemy typy testów i widzimy różnicę w tym, co piszą AI i ludzie.
2. **Trzy narracje** (jak parent spec) dalej trzymają, ale zaktualizowane:
   - *Growth* — "AI przejmuje testy" → `Cumulative AI vs Human` (zostaje jako anchor).
   - *Fingerprint* — "AI i ludzie piszą różne rodzaje testów" → flagowy nowy wykres (AI vs Human × type).
   - *Evolution & distribution* — "AI awansuje w górę piramidy, różne repo mają różny kształt".
3. **Narracja feature** — klasyfikacja typu + atrybucja AI = unikalne połączenie, którego nie daje żaden konkurent. Strona ma to pokazywać, nie zasłaniać.

## 2. Zakres

**W zakresie:**
- Rozszerzenie `GET /api/v1/orgs/{slug}/analytics/test-cases` o agregaty po `test_class`: `classification_coverage`, `totals_by_class`, `ai_totals_by_class`, pola `by_class` w `time_series[]` i `by_repo[]`.
- Usunięcie `top_files` z response (przestaje być renderowany).
- Przebudowa `/analytics/tests/+page.svelte`: nowy układ, 6 wykresów + summary strip.
- Aktualizacja podpisów/captions pod wykresami o realne liczby (same zdanie "AI writes 73% of unit tests" ma większy impact niż sam wykres).
- Smoke-level integration test backendu: seed z mixem klas → response zawiera wszystkie nowe pola, liczby się zgadzają.

**Poza zakresem:**
- Mobile layout — kopiujemy przyjętą na stronie siatkę, bez osobnego tuningu.
- Drill-down z wykresów (klik w segment unit → filtrowana lista case'ów).
- Export.
- Odrodzenie widgetu na overview (`TestContributionsWidget` zostaje bez zmian — link `View all →` już tam jest).
- TDD — hackathon, full vertical slice + ręczna weryfikacja w przeglądarce.
- Re-renderowanie strony on-the-fly gdy klasyfikacja jest jeszcze `pending` — akceptujemy "part of the test cases are unclassified" jako segment.

## 3. Backend — rozszerzenie endpointu

### 3.1. Lokalizacja

Handler `get_analytics_test_cases` w `crates/tracevault-server/src/api/test_cases.rs`. Dokładamy 3 nowe zapytania (po jednym na każdy nowy wymiar), modyfikujemy istniejące time_series i by_repo (dokładamy kolumnę `test_class` do `GROUP BY`). `by_author` zostaje bez zmian. Query na `top_files` i odpowiadające struct/pole — usuwamy.

### 3.2. Nowe struktury

```rust
#[derive(Debug, Serialize, Default, Clone)]
pub struct TestClassCounts {
    pub unit: TestCaseByType,
    pub integration: TestCaseByType,
    pub e2e: TestCaseByType,
    pub other: TestCaseByType,
    pub unclassified: TestCaseByType,
}

#[derive(Debug, Serialize, Default, Clone)]
pub struct TestClassTotals {
    pub unit: i64,
    pub integration: i64,
    pub e2e: i64,
    pub other: i64,
    pub unclassified: i64,
}

#[derive(Debug, Serialize, Default, Clone)]
pub struct TestClassWithAi {
    pub total: i64,
    pub ai_total: i64,
}

#[derive(Debug, Serialize, Default, Clone)]
pub struct TestClassTimeBuckets {
    pub unit: TestClassWithAi,
    pub integration: TestClassWithAi,
    pub e2e: TestClassWithAi,
    pub other: TestClassWithAi,
    pub unclassified: TestClassWithAi,
}

#[derive(Debug, Serialize, Clone)]
pub struct ClassificationCoverage {
    pub classified: i64,
    pub pending: i64,
    pub failed: i64,
    pub total: i64,
}
```

Rozszerzenie istniejących:

```rust
pub struct TestCaseWeekBucket {
    // existing fields unchanged
    pub by_class: TestClassTimeBuckets,  // nowe
}

pub struct TestCaseByRepoEntry {
    pub repo: String,
    pub ai: TestCaseByType,
    pub human: TestCaseByType,
    pub by_class: TestClassTotals,  // nowe — sum across AI+Human; demo wykresu to 100% stacked per repo
}
```

Rozszerzenie `TestCaseAnalyticsResponse`:

```rust
pub struct TestCaseAnalyticsResponse {
    // existing: totals, ai_totals, time_series, by_repo, by_author
    pub totals_by_class: TestClassCounts,
    pub ai_totals_by_class: TestClassCounts,
    pub classification_coverage: ClassificationCoverage,
    // usuwane: top_files
}
```

### 3.3. Mapowanie `test_class`

- `'unit'`, `'integration'`, `'e2e'`, `'other'` — mapowane 1:1.
- `NULL` LUB `classification_status != 'classified'` — bucket `unclassified`.

Czyli w SQL używamy `COALESCE(ctc.test_class, 'unclassified')` **tylko dla wierszy z `classification_status='classified'`**; pozostałe dostają hard-coded `'unclassified'`. Prostsze zapytanie: `CASE WHEN classification_status='classified' THEN test_class ELSE 'unclassified' END`.

### 3.4. Zapytania SQL

Wszystkie filtrowane tym samym predykatem (org_id + opcjonalny repo + from/to). Szkice:

```sql
-- totals_by_class + ai_totals_by_class w jednym zapytaniu
SELECT CASE WHEN ctc.classification_status='classified'
            THEN COALESCE(ctc.test_class, 'unclassified')
            ELSE 'unclassified' END AS klass,
       ctc.change_type,
       ctc.ai_attributed,
       COUNT(*)
FROM commit_test_cases ctc
JOIN commits c ON c.id = ctc.commit_id
JOIN repos r   ON r.id = c.repo_id
WHERE <predicates>
GROUP BY klass, ctc.change_type, ctc.ai_attributed;

-- time_series (rozszerzone)
SELECT date_trunc('week', c.committed_at) AS week_start,
       CASE ... AS klass,
       ctc.change_type,
       ctc.ai_attributed,
       COUNT(*)
FROM commit_test_cases ctc
JOIN commits c ON c.id = ctc.commit_id
JOIN repos r   ON r.id = c.repo_id
WHERE <predicates> AND c.committed_at IS NOT NULL
GROUP BY week_start, klass, ctc.change_type, ctc.ai_attributed
ORDER BY week_start ASC;

-- by_repo (rozszerzone)
SELECT r.name,
       CASE ... AS klass,
       ctc.change_type,
       ctc.ai_attributed,
       COUNT(*)
FROM commit_test_cases ctc
JOIN commits c ON c.id = ctc.commit_id
JOIN repos r   ON r.id = c.repo_id
WHERE <predicates>
GROUP BY r.name, klass, ctc.change_type, ctc.ai_attributed;
-- agregacja do { ai, human, by_class } po stronie Rust;
-- sortowanie po total malejąco, top 10.

-- classification_coverage
SELECT ctc.classification_status, COUNT(*)
FROM commit_test_cases ctc
JOIN commits c ON c.id = ctc.commit_id
JOIN repos r   ON r.id = c.repo_id
WHERE <predicates>
GROUP BY ctc.classification_status;
-- mapowanie: 'classified' → classified, 'pending' → pending, 'failed' → failed;
-- total = suma wszystkich.

-- by_author — bez zmian.
```

Wszystkie 5 zapytań (istniejące totals/week/by_repo/by_author + nowe coverage) mogą latać równolegle via `tokio::try_join!`. Jeśli istniejący handler tego nie robi (jest sekwencyjny) — zostawiamy sekwencyjnie, hackathon.

### 3.5. Uprawnienia

Bez zmian — `AnalyticsView` przez `OrgAuth`.

## 4. Frontend — redesign strony

### 4.1. Plik

`web/src/routes/orgs/[slug]/analytics/tests/+page.svelte`. Nadpisujemy istniejący: tylko summary strip w postaci "tiles" strukturalnie zostaje, reszta wykresów przebudowana.

### 4.2. Kolory

Dodajemy stałą paletę typów (używaną w fingerprincie, type growth, top repos, AI share by type):

```ts
const AI_COLOR = '#8b5cf6';          // violet
const HUMAN_COLOR = '#10b981';       // green
const CLASS_UNIT = '#3b82f6';        // blue
const CLASS_INTEGRATION = '#8b5cf6'; // violet
const CLASS_E2E = '#f59e0b';         // amber
const CLASS_OTHER = '#64748b';       // slate
const CLASS_UNCLASSIFIED = '#cbd5e1';// light slate
```

Świadoma kolizja: `integration` = violet = `AI`. W fingerprincie i AI-share-by-type obie palety występują równolegle, więc legenda rozstrzyga; widz nie interpretuje tego samego słupka dwoma paletami naraz. Alternatywnie: `CLASS_INTEGRATION = '#14b8a6'` (teal) jeśli w przeglądzie wyjdzie mylące — decyzja przy implementacji po obejrzeniu na ekranie.

### 4.3. Layout (góra → dół)

**(a) Summary strip (4 kafelki, analog do attribution, zachowuje strukturę grid-col-4):**

1. **Total test changes** — `fmtNum(totals.added + .modified + .deleted)` — bez zmian.
2. **AI-written** — `fmtNum(aiTotalAll)` + `X%` akcent violet — bez zmian.
3. **Classification coverage** *(nowy)* — `${Math.round(100 * classified/total)}%` duże, pod spodem mała linia `"N test cases classified by LLM"`. Cel: odsłona, że to nie zgaduje — realnie przeszło przez LLM.
4. **Test pyramid mini** *(nowy, zastępuje "Top contributor")* — jeden poziomy 100%-stacked mini-bar (wys. ~6px) z 5 segmentami (unit/integration/e2e/other/unclassified) + trzy dominujące liczby pod spodem: `U: 60% · I: 25% · E2E: 10%`. "Other" i "Unclassified" nie pokazujemy w tekście, tylko na barze. Samodzielny kafelek tłumaczący kształt piramidy org'u.

**(b) Headline: Cumulative AI vs Human** *(zostaje)* — full-width, `h-[260px]`, stacked area (dzisiaj już tak jest). Caption pod spodem niezmieniony.

**(c) Fingerprint: AI vs Human — test type** *(nowy, full width, `h-[180px]`):*
- Horizontal bar, `indexAxis: 'y'`, 2 labele: `AI`, `Human`.
- 5 datasetów (unit/integration/e2e/other/unclassified), każdy `stack: 'x'`, kolory z palety typów.
- **100%-stacked** uzyskany przez **pre-computację**: dla każdego row (AI, Human) wyliczamy `rowTotal = sum(all class counts in that row)`, następnie każdy dataset wartość dzielimy przez `rowTotal` × 100 (wyjście w %). Skala X: `0–100`, tooltipy pokazują realne liczby (`datalabels` lub custom tooltip formatter). Chart.js nie ma built-in `normalize: true` dla stacked bars, dlatego ręczna transformacja.
- Legend pod wykresem.
- Caption auto: `"AI writes {X}% {dominantAiClass} tests; humans: {Y}% {dominantHumanClass}."` gdzie `dominantAiClass = argmax(ai_totals_by_class[class].total)`, analogicznie dla human (human = totals - ai per klasa). `X` = procent dominującej klasy w danym rowie.
- Edge case: jeśli `humanTotalAll === 0` → caption mówi `"No human tests in range"`, bar renderuje tylko wiersz AI; jeśli oba 0 lub `classification_coverage.classified === 0` → `"No data"` / `"Classification pending"` placeholder zamiast wykresu (patrz 4.4).

**(d) Time grid (2-col):**

- **Left — Test type growth over time** (`h-[220px]`): stacked area. Labels = `week_start` z `time_series`. 5 datasetów (typy), data = `by_class[<class>].total` per tydzień. Wszystkie `fill: 'stack'`, stacked. Legend bottom. Zastępuje stary `Weekly contributions`.
- **Right — AI share trend per type** (`h-[220px]`): 4 linie (unit/integration/e2e/other — `unclassified` pomijamy, bo AI% w nim jest trudne do interpretacji). Y: AI% (0–100). Data per tydzień per klasa = `ai_total / total * 100` (jeśli `total === 0` → skip punkt: `null` w datasecie, by Chart.js narysował gap). `pointRadius: 2`, `tension: 0.3`. Legend bottom.

**(e) Adoption & repos grid (2-col):**

- **Left — AI share by type** (`h-[220px]`): 4 poziome bary (unit/integration/e2e/other — `unclassified` pomijamy, AI% w tym bucket'cie nie jest miarodajny), każdy 100%-stacked: AI (violet) + Human (green). Labels = nazwy klas. Dla każdej klasy: `aiTotal = ai_totals_by_class[class].{added+modified+deleted}`, `humanTotal = totals_by_class[class].{a+m+d} - aiTotal`. Pre-compute do %: `aiPct = 100 * aiTotal / (aiTotal + humanTotal)`, `humanPct = 100 - aiPct`. Skala X: `0–100`, `indexAxis: 'y'`, `stacked: true`. Tooltip: realne liczby.
- **Right — Top repos — type profile** (`h-[240px]`): 10 poziomych barów, 100%-stacked, 5 datasetów (typy z palety). Labels = nazwy repo (trim do 24 znaków + tooltip z pełną nazwą, analogicznie do istniejącego `short()`). Data = `by_repo[<i>].by_class[<class>]`, pre-compute %: wartość każdej klasy / suma all klas w danym repo × 100. Skala X: `0–100`, tooltip pokazuje realne liczby. Zastępuje stary `Top repos by test changes`.

**(f) Top authors** *(zostaje)* — full width horizontal stacked AI vs Human. Bez zmian z obecnej wersji (poza przeniesieniem z `grid-cols-2` w osobny `div`).

### 4.4. Empty states

Per-wykres `{#if <relevant>.length > 0}` z fallbackiem `"No data"` — analogicznie do obecnej wersji.

Dodatkowy edge case dla **fingerprint**: jeśli `classification_coverage.classified === 0` (klasyfikator nie działał / świeża org) — wyświetl placeholder `"Classification pending — come back after LLM processes commits"` zamiast pustego wykresu.

### 4.5. Sidebar nav

Bez zmian — wpis "Tests" już jest (parent spec).

## 5. Error handling

- Backend: błędy SQL → 500 via `AppError`. Brak danych → wszystkie listy puste / zera, frontend renderuje `"No data"` placeholdery per wykres.
- Frontend: `LoadingState` / `ErrorState` na poziomie strony (istniejący wzorzec, bez zmian).
- Frontend: żaden wykres nie powinien rzucać wyjątku na pustych inputach — każda funkcja `chartData()` robi `length`/zero-checks przed zwrotem datasetów.

## 6. Testy

**Backend:**
- Rozszerzenie istniejącego integration testu w `test_identification.rs` (jeśli jest takiej miary agregacyjny) ALBO nowy `test_type_analytics.rs`. Seed: 1 repo, 2 autorów, 3 tygodnie commitów, test case'y z mixem:
  - 4 klas (`unit`, `integration`, `e2e`, `other`), plus 1–2 case'y z `classification_status='pending'` i 1 z `'failed'`.
  - mieszanka `ai_attributed = true/false`.
- Assert:
  - `totals_by_class` + `ai_totals_by_class` zsumowane odtwarzają `totals` / `ai_totals`.
  - `classification_coverage.classified + .pending + .failed === .total`.
  - `time_series[*].by_class.<class>.total` zsumowane po tygodniach = `totals_by_class.<class>.added + .modified + .deleted` (z uwzględnieniem `c.committed_at IS NOT NULL`).
  - `by_repo[].by_class.*` zsumowane = `by_repo[].ai + .human` w obrębie wiersza.
- Brak testów per-zapytanie SQL — end-to-end smoke wystarczy.

**Frontend:**
- Brak unit testów komponentów.
- Weryfikacja ręczna przy dev serverze:
  1. Otwarcie `/orgs/{slug}/analytics/tests` — wszystkie 6 wykresów + summary renderują, brak błędów w konsoli.
  2. Fingerprint: wizualnie widać różnicę między AI a Human rowem (zakładając realistyczny seed).
  3. "AI share trend per type" linie rysują gap'y w tygodniach bez danych danej klasy (nie tracą się).
  4. Edge case: świeża org bez żadnych test case'ów → cała strona pokazuje `"No data"` placeholdery bez crash'a.
  5. Edge case: repo z wyłącznie `classification_status='pending'` → fingerprint pokazuje "Classification pending" placeholder.

## 7. Ryzyka

| Ryzyko | Mitygacja |
|---|---|
| LLM classifier jeszcze nie przeklasyfikował backfilled fake commitów → fingerprint prawie cały w "unclassified" | Odpalić classifier przed demo (może jest background task?); w najgorszym razie placeholder "Classification pending" jest ok. |
| Zbyt dużo kolorów na stronie (AI/Human paleta + 5-klasowa paleta typów) → wizualny noise | Stałe kolory per klasa w całej stronie (legenda spójna). AI/Human paleta tylko w 3 wykresach (cumulative, AI share by type, top authors); paleta typów tylko w 3 (fingerprint, type growth, top repos). Rozdzielone wizualnie. |
| Kolizja violet: `AI` = violet, `integration` = violet | Jeśli w przeglądzie mylące — zamiana `CLASS_INTEGRATION` na teal (`#14b8a6`). Decyzja przy implementacji. |
| `test_class` NULL dla legacy rows (przed migracją 021) → cała historia w "unclassified" | Akceptujemy — to honest signal demo narracji. |
| Response rośnie ~3 kB względem dzisiejszego (dodatkowe struktury per-week, per-repo) | Akceptowalne; endpoint i tak nie jest high-traffic. |
| Chart.js stacked area z wieloma seriami i zerowymi buckets renderuje się dziwnie (skoki przez gap) | Dla "Test type growth": puste tygodnie = 0, nie null (pełny stack cały czas dotyka X-axis). Dla "AI share trend per type": null (gap), bo 0 myliłoby. |

## 8. Plan robót

1. **Backend:** dodać struktury `TestClassCounts`/`TestClassTotals`/`TestClassTimeBuckets`/`TestClassWithAi`/`ClassificationCoverage`, zaktualizować `TestCaseWeekBucket` i `TestCaseByRepoEntry`, rozszerzyć zapytania, usunąć `top_files`. Aktualizacja `TestCaseAnalyticsResponse`.
2. **Backend:** rozszerzyć / dopisać integration test.
3. **Frontend:** nadpisać `/analytics/tests/+page.svelte` nowym układem, dodać paletę kolorów typu, rozpisać `chartData()` helpery per wykres.
4. **Frontend:** zaktualizować interfejsy TS (`TestAnalyticsResponse`) o nowe pola, usunąć `top_files`.
5. **Ręczna weryfikacja w przeglądarce** — wszystkie sekcje, empty states.
6. `cargo fmt && cargo check && cargo clippy` (CLAUDE.md), test frontend lint jeśli istnieje.

## 9. Open questions

Brak blokerów — decyzje podjęte inline:
- Kolor integration = violet: zostawiamy do implementacji, z fallbackiem teal.
- `unclassified` w trendzie: pomijamy (4 linie zamiast 5, czystsze).
- `top_files`: usuwamy z response (nie renderujemy).
