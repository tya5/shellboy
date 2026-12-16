//! Durable admission and terminal observation serialize on the existing DB worker.
use super::*;
use rusqlite::OptionalExtension;
const NONTERMINAL: &str = "SELECT CASE WHEN e.kind='context_changed' AND octet_length(e.semantic_json)<=?3 THEN e.semantic_json END FROM model_attempt a JOIN turn u ON u.id=a.turn_id JOIN thread t ON t.id=u.thread_id LEFT JOIN event e ON e.id=u.id WHERE a.id=?1 AND t.id=?2 AND a.state IN ('preparing','inflight') AND t.deleted_at IS NULL";
impl Control {
    pub(super) async fn admit_live_stream<'a>(
        &'a self,
        thread: &'a str,
        attempt: &'a str,
        input_through_node_id: Option<&str>,
    ) -> change_clock::LiveTextGuard<'a> {
        let guard = self.change_clock.reserve_live(thread, attempt);
        let (token, alive) = guard.reservation();
        let clock = self.change_clock.clone();
        let t = thread.to_owned();
        let a = attempt.to_owned();
        let boundary = input_through_node_id.map(str::to_owned);
        let _ = self
            .store
            .database
            .call(move |db| {
                let semantic = db
                    .query_row(
                        NONTERMINAL,
                        rusqlite::params![
                            a,
                            t,
                            crate::protocol::MAX_TURN_STARTED_SNAPSHOT_BYTES as i64
                        ],
                        |r| r.get::<_, Option<String>>(0),
                    )
                    .optional()?;
                if let Some(semantic) = semantic {
                    let input_operation_id = semantic
                        .as_deref()
                        .and_then(crate::history::notification::decode)
                        .and_then(|fact| match fact {
                            crate::protocol::NotificationDescriptor::TurnStarted {
                                input_operation_id,
                            } => input_operation_id,
                            _ => None,
                        });
                    clock.admit_live(&t, &a, &token, &alive, boundary, input_operation_id);
                }
                Ok(())
            })
            .await;
        guard
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn abandoned_queued_admission_cannot_register_after_cleanup() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        std::fs::write(&config, "").unwrap();
        let owner = DataOwner::start(
            Some(config),
            Some(root.path().join("data")),
            root.path().into(),
        )
        .await
        .unwrap();
        let control = Control::new(&owner, root.path().into());
        let guard = control.change_clock.reserve_live("t", "a");
        let (token, alive) = guard.reservation();
        let clock = control.change_clock.clone();
        let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = std::sync::mpsc::sync_channel(0);
        let db = control.store.database.clone();
        let task = tokio::spawn(async move {
            db.call(move |_| {
                let _ = ready_tx.send(());
                release_rx.recv().unwrap();
                clock.admit_live("t", "a", &token, &alive, None, None);
                Ok(())
            })
            .await
        });
        ready_rx.await.unwrap();
        // Simulates cancellation/lost return while the already queued worker is paused.
        drop(guard);
        release_tx.send(()).unwrap();
        task.await.unwrap().unwrap();
        assert!(control.change_clock.snapshot(&[], true, true).1.is_empty());
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }
}
