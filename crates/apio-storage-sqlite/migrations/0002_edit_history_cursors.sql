-- ApiOTeam Migration Version 2: Persisted Undo/Redo cursor per entity.

CREATE TABLE IF NOT EXISTS edit_history_cursors (
    entity_type TEXT NOT NULL CHECK (entity_type IN ('project', 'collection', 'request')),
    entity_id   TEXT NOT NULL,
    current_seq INTEGER NOT NULL,
    PRIMARY KEY (entity_type, entity_id)
);
