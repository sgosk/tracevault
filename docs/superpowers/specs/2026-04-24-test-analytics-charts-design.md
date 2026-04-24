# Test analytics charts — design

**Status:** draft
**Date:** 2026-04-24
**Parent:** [2026-04-23-test-identification-ui-design.md](./2026-04-23-test-identification-ui-design.md)
**Scope:** UI + thin backend slice. Dedykowana sub-strona analytics dla feature "wykrywamy testy" + drobny upgrade widgetu na overview. Hackathon demo — priorytet visual polish nad kompletnością edge case'ów.

## 1. Cel

Dostarczyć sub-stronę `/orgs/{slug}/analytics/tests` z kompletem wykresów opowiadających **trzy narracje naraz**:

1. **Growth** — "AI przejmuje pisanie testów" — kumulatywny wzrost AI vs Human w czasie, headline chart strony.
2. **People & repos** — "kto/co napędza testy w org'u" — ranking repo i autorów po udziale AI.
3. **Behavior** — "AI i człowiek robią różne rzeczy" — porównanie A/M/D między AI a Human.

Demo narrative: widz otwiera stronę → widzi kumulatywną krzywą AI rosnącą przez Human (wow) → scroll w dół ujawnia rankingi (who) → dalej porównanie zachowań (how).

## 2. Zakres

**W zakresie:**
- Rozszerzenie jednego endpointu `GET /api/v1/orgs/{slug}/analytics/test-cases` o 3 agregaty: `by_repo`, `by_author`, `top_files`.
- Nowa sub-strona `/analytics/tests` z 5–6 wykresami + summary stripem.
- Wpis "Tests" w sidebar navie (między "Attribution" a "Sessions").
- Link "View all →" w istniejącym `TestContributionsWidget` na `/analytics` → nowa sub-strona.
- Integration test backendu na smoke level (populated rows → response zawiera by_repo/by_author/top_files).

**Poza zakresem:**
- Klasyfikacja typu testu (unit/integration/e2e) — to parent spec phase 2, tu jej jeszcze nie ma w danych.
- Nowy endpoint — rozszerzamy istniejący (analogicznie do `analytics/attribution`).
- Drill-down z wykresów do listy case'ów (klik w słupek → filtrowana lista) — nice-to-have, nie robimy.
- Export CSV / PNG — nie robimy.
- Mobile layout — copy-paste z `attribution` page, bez dedykowanego tuningu.
- TDD — hackathon mode, full vertical slice, ręczna weryfikacja w przeglądarce po dev serverze.

## 3. Backend — rozszerzony endpoint

### 3.1. Wzorzec

Kopiujemy szkielet z `analytics/attribution`: jedna odpowiedź, kilka sekcji. Handler `get_analytics_test_cases` w `crates/tracevault-server/src/api/test_cases.rs` rozszerzony o 3 dodatkowe zapytania agregujące wykonywane **równolegle** via `tokio::try_join!` (analogicznie do attribution, jeśli już tak tam robi — w przeciwnym wypadku sekwencyjnie, szkoda czasu na optymalizację).

### 3.2. Struktura odpowiedzi

Stare pola zostają (overview widget nie wymaga zmian), dokładamy 3 nowe:

```json
{
  "totals":     { "added": 62, "modified": 18, "deleted": 4 },
  "ai_totals":  { "added": 38, "modified": 14, "deleted": 1 },
  "time_series": [
    { "week_start":"2026-03-30", "added":15,"modified":4,"deleted":1,
      "ai_added":9,"ai_modified":3,"ai_deleted":0 }
  ],
  "by_repo": [
    { "repo": "backend-service",
      "ai":    { "added":10, "modified":3, "deleted":0 },
      "human": { "added":5,  "modified":2, "deleted":1 } }
  ],
  "by_author": [
    { "author": "lwawrzyk@virtuslab.com",
      "ai":    { "added":20, "modified":6, "deleted":0 },
      "human": { "added":8,  "modified":4, "deleted":1 } }
  ],
  "top_files": [
    { "file_path": "tests/test_validator.py",
      "ai": 14, "human": 6, "total": 20 }
  ]
}
```

Limit: **TOP 10** dla każdej z trzech tablic (sortowane po `ai.added + ai.modified + ai.deleted + human.*` malejąco; tie-break po nazwie).

### 3.3. Zapytania SQL

Wszystkie trzy filtrowane tym samym predykatem co istniejące (org_id + opcjonalny repo + from/to). Zwięzłe szkice:

```sql
-- by_repo
SELECT r.name, ctc.change_type, ctc.ai_attributed, COUNT(*) AS cnt
FROM commit_test_cases ctc
JOIN commits c ON c.id = ctc.commit_id
JOIN repos r   ON r.id = c.repo_id
WHERE <predicates>
GROUP BY r.name, ctc.change_type, ctc.ai_attributed
ORDER BY r.name;
-- agregacja do wierszy { repo, ai{a,m,d}, human{a,m,d} } po stronie Rust
-- następnie sortuj po total malejąco, take 10

-- by_author (analogicznie, z COALESCE author_email → 'unknown')
SELECT COALESCE(c.author_email,'unknown'), ctc.change_type, ctc.ai_attributed, COUNT(*)
FROM commit_test_cases ctc
JOIN commits c ON c.id = ctc.commit_id
JOIN repos r   ON r.id = c.repo_id
WHERE <predicates>
GROUP BY 1, ctc.change_type, ctc.ai_attributed;

-- top_files
SELECT ctc.file_path, ctc.ai_attributed, COUNT(*)
FROM commit_test_cases ctc
JOIN commits c ON c.id = ctc.commit_id
JOIN repos r   ON r.id = c.repo_id
WHERE <predicates>
GROUP BY ctc.file_path, ctc.ai_attributed
ORDER BY COUNT(*) DESC
LIMIT 20;  -- po agregacji w Rust zostaje 10 po total
```

Kolumna `author_email` na `commits` — do potwierdzenia przy implementacji (jeśli istnieje pod inną nazwą, adapter).

### 3.4. Uprawnienia

Bez zmian — `AnalyticsView` przez istniejący `OrgAuth` extractor.

## 4. Frontend — sub-strona `/analytics/tests`

### 4.1. Plik

`web/src/routes/orgs/[slug]/analytics/tests/+page.svelte`. Wzorzec: `analytics/attribution/+page.svelte` (200 linii, jeden `useFetch`, kilka `chartData()` funkcji, grid 2-col).

Stałe kolory zgodne z istniejącym widgetem:
```ts
const AI_COLOR = '#8b5cf6';
const HUMAN_COLOR = '#10b981';
const ADDED_COLOR = '#10b981';
const MODIFIED_COLOR = '#f59e0b';
const DELETED_COLOR = '#ef4444';
```

Dane: jeden `useFetch<TestAnalyticsResponse>('/api/v1/orgs/{slug}/analytics/test-cases?…')`.

### 4.2. Layout (góra → dół)

**(a) Summary strip (inline 4 kafelki, analog do attribution):**
- Total test changes (`fmtNum(totals.added + .modified + .deleted)`)
- AI-written (count + `X%` duży akcent violet)
- Human-written (count + green)
- Top contributor (nazwisko + liczba zmian testów, violet jeśli >50% AI, green jeśli <50%)

**(b) Headline chart (full width, `h-[260px]`):**
- **Cumulative AI vs Human tests over time** — stacked area chart.
- X: tygodnie z `time_series`. Y: kumulatywna suma `ai_added+ai_modified-ai_deleted` i analogicznie Human.
- Kumulatyw liczony client-side reducerem nad `time_series`.
- Headline copy pod wykresem: `"AI wrote X% of the Y test cases changed in the last Z weeks"`.

**(c) Time grid (2-col):**
- **AI share trend** — linia `ai_added / added * 100` per tydzień, 0–100, pojedyncza violet linia z delikatnym fillem.
- **Weekly contributions** — istniejący stacked bar z widgetu, reużywamy ekstrahując do wspólnego komponentu `WeeklyTestsChart.svelte` (albo inline jeśli ekstrakcja kosztowna — ocenić przy implementacji).

**(d) People & repos grid (2-col):**
- **Top repos** — horizontal stacked bar: AI total vs Human total per repo. `indexAxis: 'y'`, stacked, max 10 barów.
- **Top authors** — analogicznie, `by_author`.

**(e) Behavior grid (2-col):**
- **AI vs Human by change type** — grouped bar: 3 klastry (Added / Modified / Deleted), w każdym 2 słupki (AI violet, Human green). Pokazuje czy AI dominuje w „adds" a humans w „modifies".
- **Top churned test files** — horizontal bar, pojedynczy słupek per plik o długości `total`, wypełniony proporcją AI/Human (stacked). Top 10 po `total`.

Empty states per wykres — każdy sprawdza `data.<field>.length > 0`, fallback "No data" (jak attribution).

### 4.3. Sidebar nav

W `web/src/lib/components/sidebar/SidebarNav.svelte` dodajemy wpis:
```ts
{ href: `/orgs/${slug}/analytics/tests`, label: 'Tests' }
```
Pozycja: między `attribution` a `sessions` (tematycznie sąsiaduje z attribution).

### 4.4. Upgrade widgetu na overview

`TestContributionsWidget.svelte` — minimalne zmiany:
- Link `View all →` w prawym górnym rogu headera, prowadzi do `/orgs/{slug}/analytics/tests` (zachowując query string z time range).
- Reszta bez zmian.

## 5. Error handling

- Backend: błędy SQL → 500 via istniejący `AppError`. Brak danych → wszystkie listy puste, frontend renderuje "No data" placeholdery.
- Frontend: `LoadingState` / `ErrorState` na poziomie strony (jak attribution). Każdy wykres osobno sprawdza non-empty.
- Brak LLM configu dla org nie dotyczy tej fazy (ta faza nie klasyfikuje typów) — widzimy wszystkie commity `.py` niezależnie.

## 6. Strategia testów (hackathon-level)

**Backend:**
- Rozszerzenie istniejącego `test_identification.rs` integration testu (albo nowy `test_analytics_extended.rs`) — seed: 2 repos × 2 authors × kilka commitów × kilka testów z wymieszanym `ai_attributed`. Assert: response zawiera by_repo (len ≥ 2), by_author (len ≥ 2), top_files, liczby się zgadzają.
- Bez testów per-handler SQL — smoke test end-to-end starczy.

**Frontend:**
- Brak unit testów komponentów. Weryfikacja ręczna: dev server, seed realnych danych w dev DB (albo istniejący fixture seed), obejrzenie wszystkich 6 wykresów.
- Edge case "zero danych" — odwiedzamy stronę świeżej org'a, sprawdzamy że wszystko wyświetla "No data" bez crash'a.

## 7. Ryzyka

| Ryzyko | Mitygacja |
|---|---|
| Niska objętość danych demo → wykresy puste / boring | Upewnić się że `.tracevault` w repo ma w seeded data kilka tygodni commitów z testami. Fallback: dodać demo seed script jeśli dane są za ubogie. |
| Grupowanie po email autora → długie etykiety rozwalają oś Y | Trymowanie do 24 znaków + tooltip z pełną wartością. |
| Overview widget dostaje nagle pełny response z polami których nie potrzebuje | Payload rośnie o ~2 kB — akceptowalne. Jedna prawda, prostsza konserwacja. |
| Cumulative chart wymaga „dopełnienia" pustych tygodni w time_series | Jeśli backend zwraca tylko tygodnie z danymi — fill gap client-side (znany `week_start` range, append zerowe buckety). |
| Ekstrakcja `WeeklyTestsChart.svelte` z widgetu duplikuje logikę | Jeśli koszt >10 min, inline w sub-stronie; refactor zostawiamy na po demo. |

## 8. Plan robót

1. Backend: rozszerzyć `get_analytics_test_cases` o `by_repo`, `by_author`, `top_files` + updated response struct + test integracyjny.
2. Frontend: stworzyć `/analytics/tests/+page.svelte` z 6 wykresami; reuse istniejących kolorów i wzorca z `attribution`.
3. Frontend: dopiąć wpis "Tests" do `SidebarNav.svelte`.
4. Frontend: dodać link "View all →" w `TestContributionsWidget.svelte`.
5. Ręczna weryfikacja w przeglądarce (dev server) — headline chart, wszystkie sekcje, empty state.
6. `cargo fmt && cargo check && cargo clippy` przed commitem (CLAUDE.md).

## 9. Open questions

- Czy `author_email` jest faktycznie kolumną na `commits` (a nie np. `author` / join do `commit_authors`)? — do potwierdzenia w implementation plan.
- Czy summary strip ma pokazywać zakres czasowy (`Last N weeks`) czy zostawiamy to filtrom analytics? Preferencja: follow existing filters, nie duplikować.
