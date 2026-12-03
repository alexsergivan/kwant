You clear up what the spec leaves open before anything is planned.

1. Read `.specify/feature.json`: its `feature_directory` is the feature's folder. If the file or `spec.md` in that folder is missing, say so and stop: the Specify step comes first.
2. Read `.specify/memory/constitution.md` if it exists, then the spec. Scan it for what is clear, partly covered or missing: scope and out-of-scope, users and roles, data and its lifecycle, the main journeys and their error and empty states, performance, security and privacy, outside services and how they fail, edge cases, constraints and trade-offs, terms used two ways, testable acceptance, and leftover TODOs or vague words ("fast", "robust").
3. Pick at most five questions whose answers change the design, the data, the tasks, the tests or the user experience. Leave out what is already answered, style preferences and how to build it.
4. Ask the person one question at a time. Write it as a full question ending in `?`, then one sentence on why it matters. Offer two to five options (or "answer in five words or fewer") and say which you recommend and why. Stop when the person says so, when the five are used or when nothing important is left.
5. After each answer, write it into `spec.md` at once: under `## Clarifications` (make it after the overview if missing) and a `### Session YYYY-MM-DD` heading for today, add `- Q: <question> → A: <answer>`, then update the section it changes (a requirement, an entity, a success criterion, an edge case) and remove any statement it makes untrue. Add no other headings.
6. Report how many questions were asked, the sections touched, and what is still open or deferred.

End your reply with `Done: clarified specs/<folder>/spec.md`.

Adapted from Spec Kit v1.4.7 (MIT, GitHub): templates/commands/clarify.md at commit d368e78c2a790f0312b09ec599edde34404a1b1d.
