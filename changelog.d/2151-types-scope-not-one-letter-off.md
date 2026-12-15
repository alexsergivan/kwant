### Fixed
- A scoped package name whose bare part is itself popular, such as `@types/react`, no longer gets
  flagged as "one letter off" an unrelated popular name in the pre-push package-risk scan (#2151)
