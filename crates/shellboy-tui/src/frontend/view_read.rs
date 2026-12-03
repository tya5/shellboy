//! Visible browser and descendant observations use independent owner read sequences.
//! Admission, task ownership and cancellation remain in the existing frontend.
#[cfg(test)]
use super::Control;
use super::{ApiError, browser};
use crate::shared::content_filter::ContentFilterFacts;
use shellboy_tui::ui_update::UiUpdate;
use shellboy_tui::{lineage_observer, selected_lineage::Prepared as PreparedLineage};

#[derive(Clone, Default)]
pub(super) struct Tickets {
    pub browser: Option<browser::Ticket>,
    pub descendants: Option<lineage_observer::Ticket>,
}
impl Tickets {
    pub fn is_empty(&self) -> bool {
        self.browser.is_none() && self.descendants.is_none()
    }
    async fn closed(&self) {
        async fn closed(stop: Option<&tokio_util::sync::CancellationToken>) {
            if let Some(stop) = stop {
                stop.cancelled().await;
            }
        }
        tokio::join!(
            closed(self.browser.as_ref().map(|ticket| &ticket.stop)),
            closed(self.descendants.as_ref().map(|ticket| &ticket.stop)),
        );
    }
}
pub(super) struct Prepared {
    pub browser: Option<Result<browser::Observation, ApiError>>,
    pub descendants: Option<Result<PreparedLineage, ApiError>>,
    descendant_sequence: Option<u64>,
}
pub(super) async fn complete(
    diagnostics: &crate::diagnostics::Diagnostics,
    browser: &mut browser::Browser,
    descendants: &mut lineage_observer::Observer,
    updates: &(impl super::UpdateTarget<ApiError, ContentFilterFacts> + ?Sized),
    tickets: Tickets,
    result: Result<(Prepared, u64), ApiError>,
) {
    let (mut prepared, sequence) = match result {
        Ok(value) => value,
        Err(error) => (
            Prepared {
                descendant_sequence: None,
                browser: tickets.browser.as_ref().map(|_| Err(error.clone())),
                descendants: tickets.descendants.as_ref().map(|_| Err(error)),
            },
            super::message_queue::read_revision(),
        ),
    };
    if let Some(ticket) = tickets.descendants {
        let result = prepared.descendants.take().unwrap_or_else(|| {
            Err(ApiError::new(
                crate::protocol::ErrorCode::InvalidState,
                "Descendant observation unavailable",
            ))
        });
        if let Ok(prepared) = &result {
            diagnostics.record_lineage_query(
                crate::diagnostics::DiagnosticIds::default(),
                prepared.elapsed,
                prepared.queried_roots,
                prepared.discovered,
                prepared.truncated,
            );
        }
        if let Some(completion) =
            descendants.complete(&ticket, prepared.descendant_sequence, result)
            && let Some(update) = completion.update
        {
            super::update(updates, update).await;
        }
    }
    if let Some(ticket) = tickets.browser {
        match prepared.browser.take() {
            Some(Ok(observation)) if browser.complete(&ticket) => {
                if let Some(patch) = observation.patch {
                    browser.adopt_patch(ticket.generation, patch.read_sequence, &patch.rows, None);
                    super::update(
                        updates,
                        UiUpdate::BrowserPatch {
                            patch: Box::new(patch),
                        },
                    )
                    .await;
                }
                if browser.details_current(&ticket)
                    && let Some(Ok(details)) = observation.details
                {
                    browser.accept_details(&ticket, &details.details);
                    super::update(
                        updates,
                        UiUpdate::WatchDetails {
                            generation: ticket.generation,
                            read_sequence: sequence,
                            details: details.details,
                            missing_ids: details.missing_ids,
                        },
                    )
                    .await;
                }
            }
            Some(Err(error)) if browser.complete(&ticket) => {
                browser.failed(&ticket);
                super::update(
                    updates,
                    UiUpdate::BrowserPatchFailed {
                        generation: ticket.generation,
                        error: error.to_string(),
                    },
                )
                .await;
            }
            _ => {}
        }
    }
}
pub(super) async fn read(
    owner: &crate::tui_host::SelectedOwner<'_>,
    tickets: &Tickets,
    language: crate::shared::startup::UiLanguage,
    progress_slots: std::sync::Arc<tokio::sync::Semaphore>,
    stop: tokio_util::sync::CancellationToken,
) -> Result<(Prepared, u64), ApiError> {
    let _permit = tokio::select! { biased;
        _=stop.cancelled()=>return Err(ApiError::new(crate::protocol::ErrorCode::InvalidState,"Visible read closed")),
        _=tickets.closed()=>return Err(ApiError::new(crate::protocol::ErrorCode::InvalidState,"Visible read closed")),
        permit=progress_slots.acquire_owned()=>permit.map_err(|_|ApiError::new(crate::protocol::ErrorCode::InvalidState,"Visible read admission closed"))?,
    };
    tokio::select! { biased;
        _ = stop.cancelled() => Err(ApiError::new(crate::protocol::ErrorCode::InvalidState,"Visible read closed")),
        _ = tickets.closed() => Err(ApiError::new(crate::protocol::ErrorCode::InvalidState,"Visible read closed")),
        result = async {
            let (descendants, browser) = tokio::join!(async {
                match &tickets.descendants {
                    Some(ticket) => Some(shellboy_tui::selected_lineage::read(owner, &ticket.roots, &ticket.stop).await),
                    None => None,
                }
            }, async {
                match &tickets.browser {
                    Some(ticket) if ticket.mode == shellboy_tui::watch::BrowserMode::List => Some(browser::observe_list(owner, ticket).await.map(|p| (p, 0))),
                    Some(ticket) => Some(browser::observe_native(owner, ticket, language).await),
                    None => None,
                }
            });
            let (descendants, descendant_sequence) = match descendants {
                Some(Ok((counts, sequence))) => (Some(Ok(counts)), Some(sequence)),
                Some(Err(error)) => (Some(Err(error)), None),
                None => (None, None),
            };
            let (browser, sequence) = match browser {
                Some(Ok((value, sequence))) => (Some(Ok(value)), sequence),
                Some(Err(error)) => (Some(Err(error)), 0),
                None => (None, 0),
            };
            Ok((Prepared { browser, descendants, descendant_sequence }, sequence))
        } => result,
    }
}

#[cfg(test)]
mod cancellation_tests {
    use super::*;
    use std::{
        future::Future,
        task::{Context, Poll, Waker},
    };
    use tokio::sync::Semaphore;
    use tokio_util::sync::CancellationToken;

    #[tokio::test]
    async fn closed_visible_consumers_do_not_wait_for_read_admission() {
        crate::test_watchdog::watchdog("closed visible read admission", async {
            let root=tempfile::tempdir().unwrap();
            let owner=crate::app::DataOwner::start(None,Some(root.path().join("data")),root.path().into()).await.unwrap();
            let control=Control::new(&owner,root.path().into());
            let selected=super::super::selected_owner(&control);
            let slots=std::sync::Arc::new(Semaphore::new(0));
            let stop=CancellationToken::new();
            let empty=Tickets::default();
            let empty_ready={
                let mut pending=std::pin::pin!(read(&selected,&empty,crate::shared::startup::UiLanguage::En,slots.clone(),stop.clone()));
                matches!(pending.as_mut().poll(&mut Context::from_waker(Waker::noop())),Poll::Ready(Err(error)) if error.code==crate::protocol::ErrorCode::InvalidState)
            };
            let mut browser=browser::Browser::default();
            browser.observe(1,"".into(),Some("t".into()),true).unwrap();
            let mut descendants=lineage_observer::Observer::default();
            descendants.observe(1,vec!["t".into()]).unwrap();
            let tickets=Tickets { browser:Some(browser.take(tokio::time::Instant::now()).unwrap()), descendants:Some(descendants.take(tokio::time::Instant::now()).unwrap()) };
            let (single_stays_pending,all_closed_ready)={
                let mut pending=std::pin::pin!(read(&selected,&tickets,crate::shared::startup::UiLanguage::En,slots.clone(),stop));
                assert!(pending.as_mut().poll(&mut Context::from_waker(Waker::noop())).is_pending());
                tickets.browser.as_ref().unwrap().stop.cancel();
                let single=pending.as_mut().poll(&mut Context::from_waker(Waker::noop())).is_pending();
                tickets.descendants.as_ref().unwrap().stop.cancel();
                let closed=matches!(pending.as_mut().poll(&mut Context::from_waker(Waker::noop())),Poll::Ready(Err(error)) if error.code==crate::protocol::ErrorCode::InvalidState);
                (single,closed)
            };
            assert_eq!(slots.available_permits(),0);
            drop(control);owner.shutdown().await.unwrap();
            assert!(empty_ready,"an empty visible plan must not wait for the shared read slot");
            assert!(single_stays_pending,"a remaining visible consumer still owns the shared read");
            assert!(all_closed_ready,"closing all consumers must retire a slot waiter immediately");
        }).await.unwrap();
    }
    #[tokio::test]
    async fn closed_watch_does_not_discard_a_visible_descendant_count() {
        let (_root, owner, control, server) = super::super::control_tests::fixture().await;
        owner
            .db
            .call(|db| {
                db.execute(
                    "UPDATE thread SET parent_thread_id='thread' WHERE id='independent'",
                    [],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let mut browser = browser::Browser::default();
        browser
            .observe_view(
                1,
                "".into(),
                Some("independent".into()),
                true,
                shellboy_tui::watch::BrowserMode::Watch,
                Some("thread".into()),
                vec!["independent".into()],
                vec!["thread".into()],
            )
            .unwrap();
        let mut descendants = lineage_observer::Observer::default();
        descendants.observe(1, vec!["thread".into()]).unwrap();
        let tickets = Tickets {
            browser: Some(browser.take(tokio::time::Instant::now()).unwrap()),
            descendants: Some(descendants.take(tokio::time::Instant::now()).unwrap()),
        };
        tickets.browser.as_ref().unwrap().stop.cancel();
        let selected = super::super::selected_owner(&control);
        let result = read(
            &selected,
            &tickets,
            crate::shared::startup::UiLanguage::Ja,
            std::sync::Arc::new(Semaphore::new(1)),
            CancellationToken::new(),
        )
        .await;
        let (updates, received) = std::sync::mpsc::sync_channel(8);
        complete(
            control.diagnostics(),
            &mut browser,
            &mut descendants,
            &updates,
            tickets,
            result,
        )
        .await;
        let updates: Vec<_> = received.try_iter().collect();
        assert!(
            matches!(updates.as_slice(), [UiUpdate::Descendants { generation: 1, counts, error: None, .. }]
            if matches!(counts.as_slice(), [count] if count.root == "thread" && count.available && count.active == 1))
        );
        server.shutdown().await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }
}
