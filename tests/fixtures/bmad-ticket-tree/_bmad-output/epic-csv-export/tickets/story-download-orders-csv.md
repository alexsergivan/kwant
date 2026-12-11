---
id: 1
type: story
title: "Download the orders table as CSV"
parent: epic-csv-export
covers: ["REQ-01"]
invariants: ["INV-1"]
context: ["_bmad-output/epic-csv-export/arch-epic-csv-export/arch-epic-csv-export.md"]
after: []
hitl: false
risk: low
refined: true
---

# Download the orders table as CSV

## Description

A person gets every order they see in a CSV file.

## Requirements

- **REQ-01 — Download:** WHEN a person selects Export CSV on Orders, the app shall download the shown orders as a CSV file.

## Invariants & Boundaries

- Binding invariants: `INV-1` (own orders only)
- Must not change: the sort and filter controls on Orders.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| REQ-01 | Orders shows 3 orders; select Export CSV | One header row and 3 order rows | Automated test |
| INV-1 | Another person's order exists | The file leaves that order out | Automated test |

Verify: Open Orders, select Export CSV; the file opens in a spreadsheet with the same rows and columns.

## References

- parent — _bmad-output/epic-csv-export/epic-csv-export.md, section Requirements
- architecture — _bmad-output/epic-csv-export/arch-epic-csv-export/arch-epic-csv-export.md (AD-1)
