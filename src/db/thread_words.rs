//! lead-hears-what-you-told-a-teammate: which of the person's messages in hand-offs' threads the
//! lead still has to hear about (see `crate::server::thread_words`). It is noted on the message
//! itself, under the meta key [`FOR_LEAD`]: `{"answer": <message id>, "turn": <turn id>, "told": true}`,
//! each part once it is known. A message without the key was never meant for a lead.

use super::models::Message;
use super::{Database, DbError};

/// The meta key on the person's message in a hand-off's thread.
pub const FOR_LEAD: &str = "for_lead";

impl Database {
    /// The lead of message `id`'s hand-off is to hear it.
    pub async fn note_for_lead(&self, id: &str) -> Result<(), DbError> {
        sqlx::query(&format!(
            "UPDATE messages SET meta = json_set(CASE WHEN json_valid(meta) THEN meta ELSE '{{}}' END, '$.{FOR_LEAD}', json('{{}}')) WHERE id = ?"
        ))
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Which reply answered the message. Nothing for a message no lead is to hear.
    pub async fn note_answer_for_lead(&self, id: &str, answer: &str) -> Result<(), DbError> {
        self.set_for_lead(id, "answer", answer).await
    }

    /// Turn `turn` of the lead quotes the message.
    pub async fn note_turn_for_lead(&self, id: &str, turn: &str) -> Result<(), DbError> {
        self.set_for_lead(id, "turn", turn).await
    }

    async fn set_for_lead(&self, id: &str, part: &str, value: &str) -> Result<(), DbError> {
        // Only below the key: json_set would add it to a message no lead is to hear
        sqlx::query(&format!(
            "UPDATE messages SET meta = json_set(meta, '$.{FOR_LEAD}.{part}', ?) \
             WHERE id = ? AND CASE WHEN json_valid(meta) THEN json_type(meta, '$.{FOR_LEAD}') = 'object' ELSE 0 END"
        ))
            .bind(value)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// The lead heard the message: no later turn quotes it.
    pub async fn told_the_lead(&self, id: &str) -> Result<(), DbError> {
        sqlx::query(&format!("UPDATE messages SET meta = json_set(meta, '$.{FOR_LEAD}.told', json('true')) WHERE id = ? AND json_valid(meta)"))
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// The messages `lead` still has to hear about in chat `context`: those in the threads of what
    /// it handed on from there, oldest first (by row: `created_at` has whole seconds only).
    pub async fn untold_for_lead(&self, lead: &str, context: &str) -> Result<Vec<Message>, DbError> {
        Ok(sqlx::query_as::<_, Message>(&format!(
            "SELECT * FROM messages WHERE thread_id IN (SELECT thread_id FROM delegations WHERE lead_kwant_id = ?1 \
               AND COALESCE(origin_channel_id, origin_thread_id, origin_kwant_id, lead_kwant_id) = ?2) \
             AND sender_role = 'user' \
             AND CASE WHEN json_valid(meta) THEN json_type(meta, '$.{FOR_LEAD}') = 'object' AND json_type(meta, '$.{FOR_LEAD}.told') IS NULL ELSE 0 END \
             ORDER BY rowid"
        ))
        .bind(lead)
        .bind(context)
        .fetch_all(&self.pool)
        .await?)
    }
}
