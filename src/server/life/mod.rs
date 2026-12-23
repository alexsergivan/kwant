//! kwant Life's HTTP side (spec autonomy/kwant-life/spec.md §5, §9). Every route is the person's
//! (`auth::person_only`), and each handler refuses a bot's turn token again on its own.

pub mod about;
pub mod onboarding_routes;
pub mod people_routes;
pub mod routes;
pub mod send_routes;
pub mod today_routes;
