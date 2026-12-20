//! RED PROOF ONLY, NOT FOR MERGE: the API shell `tests/life_people_test.rs` compiles against
//! (G1d life-people, round 2). Nothing here is built: the import writes nothing and answers Ok.

use super::{Database, DbError};

/// One contact a .vcf import keeps.
pub struct ImportedPerson {
    pub name: String,
    pub birthday: String,
    pub origin_ref: String,
}

impl Database {
    /// Shell: not built.
    pub async fn life_people_import(&self, _space: &str, _source_id: &str, _people: &[ImportedPerson]) -> Result<(usize, usize), DbError> {
        Ok((0, 0))
    }
}
