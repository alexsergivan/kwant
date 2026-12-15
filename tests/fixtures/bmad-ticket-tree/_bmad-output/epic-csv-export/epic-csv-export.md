---
type: epic
title: "People export the orders they see as CSV"
invariants: ["INV-1"]
sources: ["_bmad-output/epic-csv-export/prd-epic-csv-export/prd-epic-csv-export.md", "_bmad-output/epic-csv-export/arch-epic-csv-export/arch-epic-csv-export.md"]
after: []
refined: true
risk: medium
---

# People export the orders they see as CSV

People take the orders table out of the app as a CSV file, filters and all.

## Invariants

- **INV-1 — Own orders only:** The export shall hold only orders the signed-in person can see on Orders.

## Requirements

- **REQ-01 — Download:** WHEN a person selects Export CSV on Orders, the app shall download the shown orders as a CSV file.
- **REQ-02 — Filters kept:** WHILE filters are set on Orders, the app shall export only the orders those filters show.
- **REQ-03 — Scheduled export:** WHERE weekly export is switched on, the app shall email the person the CSV every Monday.

## Boundaries

- AD-1 (one query for the table and the file) binds the build.
- Non-goal: Excel files.

## Notes

- Parked: REQ-03 — weekly email waits until the app sends mail.
