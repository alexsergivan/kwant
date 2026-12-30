### Fixed
- When kwant can't read an earlier fix attempt and a goal gets no new fix for an hour because of it, the goal's timeline now says so. If deleting another goal lets fixes start again, it names that goal (#3376)
- When a goal waits for another goal's fix, or another goal's fix broke it, its timeline now names that other goal, in older entries too (#3376)
