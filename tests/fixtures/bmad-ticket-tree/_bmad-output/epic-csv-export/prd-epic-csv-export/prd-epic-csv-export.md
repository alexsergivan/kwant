---
status: final
---

# Requirements: export the orders table as CSV

## Context

People copy the orders table by hand into a spreadsheet. Excel files are out for this change.

## Invariants

- **INV-1 — Own orders only:** The export shall hold only orders the signed-in person can see on Orders.

## Requirements

- **REQ-01 — Download:** WHEN a person selects Export CSV on Orders, the app shall download the shown orders as a CSV file.
- **REQ-02 — Filters kept:** WHILE filters are set on Orders, the app shall export only the orders those filters show.
- **REQ-03 — Scheduled export:** WHERE weekly export is switched on, the app shall email the person the CSV every Monday.
