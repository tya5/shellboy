CREATE INDEX attempts_thread_adopted_cut ON model_attempt(thread_id,started_at)
 WHERE kind='conversation' AND state='completed' AND json_extract(input_manifest_json,'$.adoption.outcome')='adopted';
