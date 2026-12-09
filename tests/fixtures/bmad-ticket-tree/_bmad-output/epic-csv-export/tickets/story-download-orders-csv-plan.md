---
ticket: 1
status: draft
risk: low
context: ["_bmad-output/epic-csv-export/epic-csv-export.md", "_bmad-output/epic-csv-export/tickets/story-download-orders-csv.md"]
---

# Plan: Download the orders table as CSV

<frozen-after-approval>
## Intent

Add an Export CSV button to Orders that downloads the rows shown. Success: the file opens with the same rows.
**Traces:** FR-01

## Boundaries

- **Always:** quote fields that hold commas.
- **Never:** reach into filters (story 2).
</frozen-after-approval>

## Tasks and acceptance

- [ ] Export CSV button on Orders.

## Verification

- `npm test -- orders-csv`

## Code Review

### 2026-12-08

- No findings yet.
