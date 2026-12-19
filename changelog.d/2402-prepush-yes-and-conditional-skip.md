### Fixed
- When a bot plainly asks whether to let a push kwant held for you go through and you say yes, the push now goes ahead for that commit, as Push anyway does (a rebased or squashed commit is still checked again); a new test that only skips when a tool is missing or on another platform no longer blocks a push as "a test was switched off" (#2402)
