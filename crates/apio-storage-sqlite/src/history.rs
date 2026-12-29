use crate::error::StorageError;
use apio_domain::{Request, UndoRedoState};
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};

const MAX_HISTORY_STEPS: i64 = 100;

/// Records a new undoable snapshot for a Request draft.
/// Seeds seq 0 with `committed_baseline` if no history exists yet so the user can always
/// undo all the way back to the last committed revision.
pub(crate) fn record_request_edit(
    tx: &Connection,
    request_id: &str,
    committed_baseline: &Request,
    new_draft: &Request,
) -> Result<UndoRedoState, StorageError> {
    let new_json = serde_json::to_string(new_draft)?;
    let now = Utc::now().to_rfc3339();

    let existing_cursor: Option<i64> = tx
        .query_row(
            "SELECT current_seq FROM edit_history_cursors
             WHERE entity_type = 'request' AND entity_id = ?1",
            params![request_id],
            |r| r.get(0),
        )
        .optional()?;

    let current_seq = match existing_cursor {
        Some(seq) => seq,
        None => {
            let base_json = serde_json::to_string(committed_baseline)?;
            tx.execute(
                "INSERT OR REPLACE INTO edit_history (entity_type, entity_id, seq, payload_json, created_at)
                 VALUES ('request', ?1, 0, ?2, ?3)",
                params![request_id, base_json, now],
            )?;
            tx.execute(
                "INSERT OR REPLACE INTO edit_history_cursors (entity_type, entity_id, current_seq)
                 VALUES ('request', ?1, 0)",
                params![request_id],
            )?;
            0
        }
    };

    // Skip duplicate consecutive snapshots
    let current_payload: Option<String> = tx
        .query_row(
            "SELECT payload_json FROM edit_history
             WHERE entity_type = 'request' AND entity_id = ?1 AND seq = ?2",
            params![request_id, current_seq],
            |r| r.get(0),
        )
        .optional()?;

    if current_payload.as_deref() == Some(new_json.as_str()) {
        return get_request_undo_redo_state(tx, request_id);
    }

    // Discard any redo tail ahead of the cursor
    tx.execute(
        "DELETE FROM edit_history
         WHERE entity_type = 'request' AND entity_id = ?1 AND seq > ?2",
        params![request_id, current_seq],
    )?;

    let next_seq = current_seq + 1;
    tx.execute(
        "INSERT INTO edit_history (entity_type, entity_id, seq, payload_json, created_at)
         VALUES ('request', ?1, ?2, ?3, ?4)",
        params![request_id, next_seq, new_json, now],
    )?;
    tx.execute(
        "INSERT OR REPLACE INTO edit_history_cursors (entity_type, entity_id, current_seq)
         VALUES ('request', ?1, ?2)",
        params![request_id, next_seq],
    )?;

    // Prune oldest snapshots beyond MAX_HISTORY_STEPS
    let min_keep = next_seq - MAX_HISTORY_STEPS;
    if min_keep > 0 {
        tx.execute(
            "DELETE FROM edit_history
             WHERE entity_type = 'request' AND entity_id = ?1 AND seq < ?2",
            params![request_id, min_keep],
        )?;
    }

    get_request_undo_redo_state(tx, request_id)
}

/// Steps the Request draft cursor backwards (`delta = -1`) or forwards (`delta = 1`).
/// Returns `Some(Request)` if a step was taken, or `None` if already at the boundary.
pub(crate) fn step_request_history(
    tx: &Connection,
    request_id: &str,
    delta: i64,
) -> Result<Option<(Request, bool)>, StorageError> {
    let cursor: Option<i64> = tx
        .query_row(
            "SELECT current_seq FROM edit_history_cursors
             WHERE entity_type = 'request' AND entity_id = ?1",
            params![request_id],
            |r| r.get(0),
        )
        .optional()?;

    let Some(current_seq) = cursor else {
        return Ok(None);
    };

    let target_seq = if delta < 0 {
        tx.query_row(
            "SELECT MAX(seq) FROM edit_history
             WHERE entity_type = 'request' AND entity_id = ?1 AND seq < ?2",
            params![request_id, current_seq],
            |r| r.get::<_, Option<i64>>(0),
        )?
    } else {
        tx.query_row(
            "SELECT MIN(seq) FROM edit_history
             WHERE entity_type = 'request' AND entity_id = ?1 AND seq > ?2",
            params![request_id, current_seq],
            |r| r.get::<_, Option<i64>>(0),
        )?
    };

    let Some(next_seq) = target_seq else {
        return Ok(None);
    };

    let payload_json: String = tx.query_row(
        "SELECT payload_json FROM edit_history
         WHERE entity_type = 'request' AND entity_id = ?1 AND seq = ?2",
        params![request_id, next_seq],
        |r| r.get(0),
    )?;

    tx.execute(
        "UPDATE edit_history_cursors SET current_seq = ?2
         WHERE entity_type = 'request' AND entity_id = ?1",
        params![request_id, next_seq],
    )?;

    let request: Request = serde_json::from_str(&payload_json)?;
    let is_at_committed_baseline = next_seq == 0;
    Ok(Some((request, is_at_committed_baseline)))
}

pub(crate) fn get_request_undo_redo_state(
    conn: &Connection,
    request_id: &str,
) -> Result<UndoRedoState, StorageError> {
    let cursor: Option<i64> = conn
        .query_row(
            "SELECT current_seq FROM edit_history_cursors
             WHERE entity_type = 'request' AND entity_id = ?1",
            params![request_id],
            |r| r.get(0),
        )
        .optional()?;

    let Some(current_seq) = cursor else {
        return Ok(UndoRedoState {
            can_undo: false,
            can_redo: false,
        });
    };

    let (min_seq, max_seq): (Option<i64>, Option<i64>) = conn.query_row(
        "SELECT MIN(seq), MAX(seq) FROM edit_history
         WHERE entity_type = 'request' AND entity_id = ?1",
        params![request_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;

    Ok(UndoRedoState {
        can_undo: min_seq.is_some_and(|m| current_seq > m),
        can_redo: max_seq.is_some_and(|m| current_seq < m),
    })
}

pub(crate) fn clear_request_history(tx: &Connection, request_id: &str) -> Result<(), StorageError> {
    tx.execute(
        "DELETE FROM edit_history WHERE entity_type = 'request' AND entity_id = ?1",
        params![request_id],
    )?;
    tx.execute(
        "DELETE FROM edit_history_cursors WHERE entity_type = 'request' AND entity_id = ?1",
        params![request_id],
    )?;
    Ok(())
}
