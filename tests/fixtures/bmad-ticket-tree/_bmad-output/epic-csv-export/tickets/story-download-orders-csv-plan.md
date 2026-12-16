---
ticket: 1
status: draft
risk: low
context: ["_bmad-output/epic-csv-export/epic-csv-export.md", "_bmad-output/epic-csv-export/tickets/story-download-orders-csv.md", "_bmad-output/epic-csv-export/arch-epic-csv-export/arch-epic-csv-export.md"]
---

# Plan: Download the orders table as CSV

<frozen-after-approval>
## Intent

**Traces:** REQ-01, INV-1

Add an Export CSV button to Orders that downloads the rows shown. Success: the file opens with the same rows.

## Boundaries

- **Always:** INV-1; quote fields that hold commas.
- **Never:** reach into filters (story 2).

## I/O and edge-case matrix

| ID | Scenario | Input / State | Expected | Error handling |
|----|----------|---------------|----------|----------------|
| REQ-01 | Three orders shown | Export CSV | Header and 3 rows | None expected |
| INV-1 | Another person's order | Export CSV | That order is left out | None expected |
</frozen-after-approval>

## Tasks and acceptance

- [ ] Export CSV button on Orders.

**Acceptance criteria:**

- REQ-01: WHEN a person selects Export CSV, the system shall download one header row and one row per order shown.

## Verification

- `npm test -- orders-csv`

## Code Review

### 2026-12-08

- No findings yet.
