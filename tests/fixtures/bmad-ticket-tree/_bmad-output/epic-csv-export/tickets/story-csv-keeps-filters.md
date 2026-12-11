---
id: 2
type: story
title: "The CSV keeps the table's filters"
parent: epic-csv-export
covers: ["REQ-02"]
invariants: ["INV-1"]
context: ["_bmad-output/epic-csv-export/arch-epic-csv-export/arch-epic-csv-export.md"]
after: [1]
hitl: false
risk: medium
refined: true
---

# The CSV keeps the table's filters

## Description

With filters set, the export holds only the rows the table shows.

## Requirements

- **REQ-02 — Filters kept:** WHILE filters are set on Orders, the app shall export only the orders those filters show.

## Invariants & Boundaries

- Binding invariants: `INV-1` (own orders only)

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| REQ-02 | Filter Paid; select Export CSV | Only paid orders in the file | Automated test |

Verify: Filter Orders to status Paid, export; the file holds only paid orders.

## References

- parent — _bmad-output/epic-csv-export/epic-csv-export.md, section Requirements
- architecture — _bmad-output/epic-csv-export/arch-epic-csv-export/arch-epic-csv-export.md (AD-1)
