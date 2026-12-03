//! Owner reads for visible browser tickets.
use super::*;
#[cfg(test)]
use shellboy_tui::browser_schedule::Browser;
use shellboy_tui::browser_schedule::Ticket;
use std::collections::BTreeSet;

pub(super) struct WatchDetailsBatch {
    pub details: Vec<shellboy_tui::watch::PreparedWatchDetail>,
    pub missing_ids: Vec<String>,
}
pub(super) struct Observation<E> {
    pub patch: Option<shellboy_tui::thread_patch::BrowserPatch>,
    pub details: Option<Result<WatchDetailsBatch, E>>,
}
#[cfg(test)]
pub(super) struct RawObservation {
    mode: BrowserMode,
    patch: Option<super::browser_read::RawPatch>,
    title_only: BTreeSet<String>,
}

#[cfg(test)]
pub(super) fn read_tx(
    db: &rusqlite::Connection,
    ticket: &Ticket,
    allowed_scope: Option<(bool, Vec<String>)>,
    detail_parent_ids: &[String],
) -> Result<RawObservation, crate::storage::StorageError> {
    use crate::control::db::thread_summary;
    const LIMIT: usize = 128;
    if ticket.ids.len() > LIMIT
        || ticket.detail_ids.len() > LIMIT
        || detail_parent_ids.len() > LIMIT
    {
        return Err(ApiError::new(ErrorCode::InputLimit, "Browser scope exceeds128 IDs").into());
    }
    if allowed_scope
        .as_ref()
        .is_some_and(|(_, ids)| ids.len() > 256)
    {
        return Err(ApiError::new(ErrorCode::InputLimit, "Browser lineage exceeds256 IDs").into());
    }
    let scoped = ticket.mode == BrowserMode::Watch && ticket.descendant_root.is_some();
    let permitted = |id: &String| {
        !scoped
            || allowed_scope.as_ref().is_some_and(|(available, ids)| {
                *available && ids.contains(id) && Some(id) != ticket.descendant_root.as_ref()
            })
    };
    let requested = ticket
        .ids
        .iter()
        .filter(|id| permitted(id) || detail_parent_ids.contains(id))
        .cloned()
        .collect::<Vec<_>>();
    // Watch still needs raw run/answer identities and titles for its Unit 2 enrichment.
    let rows = if ticket.mode == BrowserMode::Watch {
        thread_summary::read_ids_tx(db, &requested)?
    } else {
        Vec::new()
    };
    let found = rows
        .iter()
        .map(|row| row.thread_id.clone())
        .collect::<BTreeSet<_>>();
    let missing = ticket
        .ids
        .iter()
        .filter(|id| !found.contains(*id))
        .cloned()
        .collect();
    let mut title_only = BTreeSet::new();
    if ticket.mode == BrowserMode::Watch {
        // Watch observes the same Threads as List; only parent-title
        // dependencies outside the permitted scope are title-only.
        for row in &rows {
            if detail_parent_ids.contains(&row.thread_id) && !permitted(&row.thread_id) {
                title_only.insert(row.thread_id.clone());
            }
        }
    }
    let patch = if ticket.ids.is_empty() {
        None
    } else {
        Some(super::browser_read::read_shared_tx(
            db,
            rows,
            missing,
            if ticket.mode == BrowserMode::List {
                ticket.selected.as_deref()
            } else {
                None
            },
        )?)
    };
    Ok(RawObservation {
        mode: ticket.mode,
        patch,
        title_only,
    })
}
#[cfg(test)]
pub(super) fn prepare(
    raw: RawObservation,
    read_sequence: u64,
    generation: u64,
) -> Observation<ApiError> {
    let prepared = raw.patch.map(|patch| {
        super::browser_read::prepare_with_watch(patch, raw.mode == BrowserMode::Watch)
    });
    let patch = prepared.map(|mut p| {
        p.rows
            .retain(|row| !raw.title_only.contains(&row.thread_id));
        p.watch_summaries
            .retain(|row| !raw.title_only.contains(&row.thread_id));
        shellboy_tui::thread_patch::BrowserPatch {
            generation,
            read_sequence,
            display_times: thread_display_times(&p.rows),
            rows: p.rows,
            missing_ids: p.missing_ids,
            limited_titles: p.limited_title_ids,
            excerpt: p.selected_excerpt,
            watch_summaries: p.watch_summaries,
        }
    });
    Observation {
        patch,
        details: None,
    }
}

pub(super) async fn observe_native<H: Host<Error: Send + 'static>>(
    owner: &shellboy_tui::selected_history::Owner<'_, H>,
    ticket: &Ticket,
    language: shellboy_protocol::startup::UiLanguage,
) -> Result<(Observation<H::Error>, u64), H::Error> {
    let native = shellboy_tui::selected_browser::Browser::from_owner(*owner);
    let patch = if ticket.ids.is_empty() {
        None
    } else {
        let page = native
            .list(
                ThreadListArgs {
                    root: ticket.descendant_root.clone(),
                    thread_ids: Some(ticket.ids.clone()),
                    include_activity: true,
                    ..Default::default()
                },
                &ticket.stop,
            )
            .await?;
        let found: BTreeSet<_> = page.items.iter().map(|r| r.thread_id.as_str()).collect();
        Some(shellboy_tui::thread_patch::BrowserPatch {
            generation: ticket.generation,
            read_sequence: page.read_sequence,
            missing_ids: ticket
                .ids
                .iter()
                .filter(|id| !found.contains(id.as_str()))
                .cloned()
                .collect(),
            display_times: thread_display_times(&page.items),
            watch_summaries: page.items.iter().map(super::watch_page::summary).collect(),
            limited_titles: super::limited_thread_titles(&page.items),
            rows: page.items,
            excerpt: None,
        })
    };
    let (details, sequence) = if ticket.detail_ids.is_empty() || ticket.detail_stop.is_cancelled() {
        (None, 0)
    } else {
        let result = native
            .list(
                ThreadListArgs {
                    root: ticket.descendant_root.clone(),
                    thread_ids: Some(ticket.detail_ids.clone()),
                    include_activity: true,
                    ..Default::default()
                },
                &ticket.detail_stop,
            )
            .await;
        match result {
            _ if ticket.detail_stop.is_cancelled() => (None, 0),
            Err(error) => (Some(Err(error)), 0),
            Ok(page) => {
                let requested = ticket.detail_ids.clone();
                let sequence = page.read_sequence;
                let evidence = tokio::select! { biased;
                    _ = ticket.detail_stop.cancelled() => return Ok((Observation { patch, details: None }, 0)),
                    result = H::read_watch_facts(*owner, &page.items, language) => result,
                };
                let details = H::projection_work(move || {
                    let details = page
                        .items
                        .iter()
                        .map(|row| super::watch_read::prepare_native::<H>(row, &evidence, language))
                        .collect::<Vec<_>>();
                    let found: BTreeSet<_> = details
                        .iter()
                        .map(|d| d.facts().thread_id.as_str())
                        .collect();
                    let missing_ids = requested
                        .into_iter()
                        .filter(|id| !found.contains(id.as_str()))
                        .collect();
                    WatchDetailsBatch {
                        details,
                        missing_ids,
                    }
                })
                .await?;
                (Some(Ok(details)), sequence)
            }
        }
    };
    Ok((Observation { patch, details }, sequence))
}

pub(super) async fn observe_list<H: Host>(
    owner: &shellboy_tui::selected_history::Owner<'_, H>,
    ticket: &Ticket,
) -> Result<Observation<H::Error>, H::Error> {
    let page = shellboy_tui::selected_browser::Browser::from_owner(*owner)
        .list(
            ThreadListArgs {
                thread_ids: Some(ticket.ids.clone()),
                ..Default::default()
            },
            &ticket.stop,
        )
        .await?;
    let found = page
        .items
        .iter()
        .map(|item| item.thread_id.as_str())
        .collect::<BTreeSet<_>>();
    let missing_ids = ticket
        .ids
        .iter()
        .filter(|id| !found.contains(id.as_str()))
        .cloned()
        .collect();
    let excerpt = ticket.selected.as_ref().map(|id| {
        let result = match page.items.iter().find(|item| &item.thread_id == id) {
            Some(item) if item.excerpt_complete => Ok(item.excerpt.clone()),
            Some(_) => Err("Selected preview is outside its finite membership prefix".into()),
            None => Err("Selected Thread is unavailable".into()),
        };
        (id.clone(), result)
    });
    Ok(Observation {
        patch: Some(shellboy_tui::thread_patch::BrowserPatch {
            generation: ticket.generation,
            read_sequence: page.read_sequence,
            display_times: thread_display_times(&page.items),
            limited_titles: super::limited_thread_titles(&page.items),
            rows: page.items,
            missing_ids,
            excerpt,
            watch_summaries: Vec::new(),
        }),
        details: None,
    })
}

#[cfg(test)]
mod watch_tests {
    use super::*;
    use shellboy_protocol::activity::ActivityPhase;
    fn observe(browser: &mut Browser, ids: &[&str], parents: &[&str]) {
        browser
            .observe_view(
                1,
                "".into(),
                None,
                true,
                BrowserMode::Watch,
                None,
                ids.iter().map(|id| (*id).into()).collect(),
                parents.iter().map(|id| (*id).into()).collect(),
            )
            .unwrap();
    }
    fn fixture() -> rusqlite::Connection {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(crate::storage::CURRENT_SCHEMA).unwrap();
        for id in [
            "parent", "child", "failed", "idle", "stopped", "noanswer", "answered",
        ] {
            db.execute("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at)VALUES(?1,?1,'/','','p','m','now')",[id]).unwrap();
        }
        for (id, state) in [
            ("parent", "failed"),
            ("child", "live"),
            ("failed", "failed"),
            ("stopped", "stopped"),
            ("noanswer", "completed"),
            ("answered", "completed"),
        ] {
            db.execute("INSERT INTO run(id,thread_id,state,created_at)VALUES(?1,?2,?3,'2020-01-01T00:00:00Z')",rusqlite::params![format!("r-{id}"),id,state]).unwrap();
        }
        db.execute_batch("UPDATE thread SET parent_thread_id='parent' WHERE id='child'; INSERT INTO node(id,kind,created_at,payload_json)VALUES('answer','assistant','now','{}'); INSERT INTO turn(id,thread_id,run_id,state,created_at,answer_node_id)VALUES('u','answered','r-answered','completed','now','answer');").unwrap();
        db
    }
    #[test]
    fn list_observation_keeps_the_e_read_shape_without_watch_projection() {
        let db = fixture();
        let mut browser = Browser::default();
        browser
            .observe_view(
                1,
                String::new(),
                Some("child".into()),
                true,
                BrowserMode::List,
                None,
                vec![],
                vec![],
            )
            .unwrap();
        browser.changed("failed");
        let ticket = browser.take(tokio::time::Instant::now()).unwrap();
        let raw = read_tx(&db, &ticket, None, &[]).unwrap();
        let observation = prepare(raw, 1, 1);
        assert!(observation.details.is_none());
        let patch = observation.patch.unwrap();
        assert!(patch.watch_summaries.is_empty());
        assert!(
            patch.rows.is_empty(),
            "summaries come only from the native adapter"
        );
        assert_eq!(patch.excerpt.as_ref().unwrap().0, "child");
    }
    #[tokio::test(start_paused = true)]
    async fn new_global_changes_admit_every_saved_thread_like_list() {
        let db = fixture();
        // This parent contributes a title, but has no saved answer/work of its own.
        db.execute(
            "UPDATE run SET state='completed' WHERE thread_id='parent'",
            [],
        )
        .unwrap();
        let mut browser = Browser::default();
        observe(&mut browser, &["child"], &["parent"]);
        for id in [
            "parent", "child", "failed", "idle", "stopped", "noanswer", "answered",
        ] {
            browser.changed(id);
        }
        let ticket = browser.take(tokio::time::Instant::now()).unwrap();
        let result = prepare(
            read_tx(&db, &ticket, None, &["parent".into()]).unwrap(),
            1,
            1,
        );
        let patch = result.patch.unwrap();
        assert_eq!(
            patch
                .rows
                .iter()
                .map(|row| row.thread_id.as_str())
                .collect::<BTreeSet<_>>(),
            BTreeSet::from([
                "parent", "child", "failed", "idle", "stopped", "noanswer", "answered"
            ])
        );
        browser.adopt_patch(1, 1, &patch.rows, None);
        browser.complete(&ticket);
        browser.changed("stopped");
        tokio::time::advance(Duration::from_millis(500)).await;
        let ticket = browser.take(tokio::time::Instant::now()).unwrap();
        let patch = prepare(
            read_tx(&db, &ticket, None, &["parent".into()]).unwrap(),
            2,
            1,
        )
        .patch
        .unwrap();
        assert_eq!(patch.rows[0].activity, ActivityPhase::Stopped);
    }
    #[test]
    fn watch_selected_row_does_not_read_conversation_excerpt_and_resumes_details() {
        let db = fixture();
        let mut browser = Browser::default();
        browser
            .observe_view(
                1,
                "".into(),
                Some("child".into()),
                true,
                BrowserMode::Watch,
                None,
                vec!["child".into()],
                vec!["parent".into()],
            )
            .unwrap();
        let now = tokio::time::Instant::now();
        let ticket = browser.take(now).unwrap();
        let raw = read_tx(&db, &ticket, None, &["parent".into()]).unwrap();
        let observation = prepare(raw, 1, 1);
        assert!(observation.patch.unwrap().excerpt.is_none());
        browser.complete(&ticket);
        browser
            .observe_view(
                1,
                "".into(),
                Some("child".into()),
                false,
                BrowserMode::Watch,
                None,
                vec!["child".into()],
                vec!["parent".into()],
            )
            .unwrap();
        browser
            .observe_view(
                1,
                "".into(),
                Some("child".into()),
                true,
                BrowserMode::Watch,
                None,
                vec!["child".into()],
                vec!["parent".into()],
            )
            .unwrap();
        let resumed=browser.take(now+Duration::from_millis(500)).expect("resuming refetches details even when an old completed delivery was discarded by the UI");
        assert_eq!(resumed.detail_ids, ["child"]);
    }
    #[test]
    fn eligible_parent_dependency_is_also_a_global_watch_candidate() {
        let db = fixture();
        let mut browser = Browser::default();
        observe(&mut browser, &["child"], &["parent"]);
        browser.changed("parent");
        let ticket = browser.take(tokio::time::Instant::now()).unwrap();
        let observation = prepare(
            read_tx(&db, &ticket, None, &["parent".into()]).unwrap(),
            1,
            1,
        );
        let patch = observation.patch.unwrap();
        assert_eq!(patch.rows.len(), 1);
        assert_eq!(patch.rows[0].thread_id, "parent");
        assert_eq!(patch.rows[0].activity, ActivityPhase::Failed);
    }
    #[test]
    fn scoped_reads_exclude_root_and_unrelated_metadata() {
        let db = fixture();
        let mut browser = Browser::default();
        browser
            .observe_view(
                1,
                "".into(),
                None,
                true,
                BrowserMode::Watch,
                Some("parent".into()),
                vec!["child".into(), "failed".into()],
                vec!["parent".into()],
            )
            .unwrap();
        for id in ["parent", "child", "failed"] {
            browser.changed(id);
        }
        let loaded =
            crate::control::db::thread_summary::read_ids_tx(&db, &["failed".into()]).unwrap();
        browser.adopt_patch(
            1,
            0,
            &loaded
                .into_iter()
                .map(|row| {
                    crate::control::db::thread_summary::prepare(row, String::new(), String::new())
                })
                .collect::<Vec<_>>(),
            None,
        );
        let ticket = browser.take(tokio::time::Instant::now()).unwrap();
        let result = prepare(
            read_tx(
                &db,
                &ticket,
                Some((true, vec!["child".into()])),
                &["parent".into()],
            )
            .unwrap(),
            1,
            1,
        );
        assert!(
            result
                .patch
                .as_ref()
                .unwrap()
                .missing_ids
                .contains(&"failed".into()),
            "new scope explicitly retires the previously loaded row"
        );
        assert_eq!(
            result
                .patch
                .unwrap()
                .rows
                .iter()
                .map(|row| row.thread_id.as_str())
                .collect::<Vec<_>>(),
            ["child"]
        );
    }
    #[test]
    fn oversized_tickets_fail_and_empty_watch_has_no_result() {
        let db = fixture();
        let mut browser = Browser::default();
        observe(&mut browser, &[], &[]);
        browser.changed("child");
        let mut ticket = browser.take(tokio::time::Instant::now()).unwrap();
        ticket.ids = vec!["child".into(); 129];
        assert!(read_tx(&db, &ticket, None, &[]).is_err());
        ticket.ids.clear();
        let raw = read_tx(&db, &ticket, None, &[]).unwrap();
        let result = prepare(raw, 1, 1);
        assert!(result.patch.is_none() && result.details.is_none());
    }
}
