---
status: final
---

# Technical design: export the orders table as CSV

## Context

Serves REQ-01, REQ-02 and INV-1 from the requirements.

## Invariants and decisions

### AD-1 — One query for the table and the file

- Binds: REQ-01, REQ-02, INV-1.
- Prevents: a file that differs from the table.
- Rule: The export handler reuses the Orders query with the same filters and permission scope.
