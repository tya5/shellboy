ALTER TABLE thread ADD COLUMN attachment_order_watermark INTEGER NOT NULL DEFAULT 0 CHECK(attachment_order_watermark >= 0);
UPDATE thread SET attachment_order_watermark = COALESCE((
    SELECT MAX(selected_order) + 1 FROM attachment_selection WHERE thread_id = thread.id
), 0);
