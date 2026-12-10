CREATE TABLE IF NOT EXISTS native_chat_names (
    service_id TEXT PRIMARY KEY NOT NULL,
    display_name TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS native_thread_message_timestamp
    ON thread_messages (thread_id, ts DESC);
