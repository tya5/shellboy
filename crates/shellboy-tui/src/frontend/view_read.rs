//! Visible browser and descendant observations use independent owner read sequences.
//! Owner reads and error policy stay in Core; TUI controls read admission.
use super::{Host, browser};
use crate::ui_update::UiUpdate;
use crate::{lineage_observer, selected_lineage::Prepared as PreparedLineage};

use crate::browser_schedule::Tickets;

pub(super) struct Prepared<E> {
    pub browser: Option<Result<browser::Observation<E>, E>>,
    pub descendants: Option<Result<PreparedLineage, E>>,
    descendant_sequence: Option<u64>,
}
pub(super) async fn complete<H: Host<Error: Clone>>(
    diagnostics: &H::Diagnostics,
    browser: &mut crate::browser_schedule::Browser,
    descendants: &mut lineage_observer::Observer,
    updates: &(impl super::UpdateTarget<H::Error, H::ContentFilterFacts> + ?Sized),
    tickets: Tickets,
    result: Result<(Prepared<H::Error>, u64), H::Error>,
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
            Err(H::error(
                shellboy_protocol::states::ErrorCode::InvalidState,
                "Descendant observation unavailable",
            ))
        });
        if let Ok(prepared) = &result {
            H::record_client_lineage(diagnostics, prepared);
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
pub(super) async fn read<H: Host<Error: Send + 'static>>(
    owner: &crate::selected_history::Owner<'_, H>,
    tickets: &Tickets,
    language: shellboy_protocol::startup::UiLanguage,
    progress_slots: std::sync::Arc<tokio::sync::Semaphore>,
    stop: tokio_util::sync::CancellationToken,
) -> Result<(Prepared<H::Error>, u64), H::Error> {
    use crate::admission::{ReadClosed, run_read};
    run_read(progress_slots, &stop, tickets.closed(), async {
        let (descendants, browser) = tokio::join!(
            async {
                match &tickets.descendants {
                    Some(ticket) => Some(
                        crate::selected_lineage::read(owner, &ticket.roots, &ticket.stop).await,
                    ),
                    None => None,
                }
            },
            async {
                match &tickets.browser {
                    Some(ticket) if ticket.mode == crate::watch::BrowserMode::List => {
                        Some(browser::observe_list(owner, ticket).await.map(|p| (p, 0)))
                    }
                    Some(ticket) => Some(browser::observe_native(owner, ticket, language).await),
                    None => None,
                }
            }
        );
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
        (
            Prepared {
                browser,
                descendants,
                descendant_sequence,
            },
            sequence,
        )
    })
    .await
    .map_err(|closed| {
        H::error(
            shellboy_protocol::states::ErrorCode::InvalidState,
            match closed {
                ReadClosed::Cancelled => "Visible read closed",
                ReadClosed::Admission => "Visible read admission closed",
            },
        )
    })
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod cancellation_tests {
    use super::*;
    use crate::ui::test_host::TestHost;
    use std::{
        future::Future,
        task::{Context, Poll, Waker},
    };
    use tokio::sync::Semaphore;
    use tokio_util::sync::CancellationToken;

    #[tokio::test]
    #[allow(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "Supplies a timestamp for the initial scheduling ticket; cancellation is witnessed by polling the slot future"
    )]
    async fn closed_visible_consumers_do_not_wait_for_read_admission() {
        use crate::selected_history::Owner;
        use shellboy_protocol::{startup::UiLanguage, states::ErrorCode};

        let selected = Owner::<TestHost>::new(std::path::Path::new("."), "fixture");
        let slots = std::sync::Arc::new(Semaphore::new(0));
        let stop = CancellationToken::new();
        let empty = Tickets::default();
        let mut context = Context::from_waker(Waker::noop());
        let mut pending = std::pin::pin!(read(
            &selected,
            &empty,
            UiLanguage::En,
            slots.clone(),
            stop.clone()
        ));
        assert!(
            matches!(pending.as_mut().poll(&mut context), Poll::Ready(Err(error)) if TestHost::<std::convert::Infallible>::error_code(&error) == ErrorCode::InvalidState)
        );

        let mut browser = crate::browser_schedule::Browser::default();
        browser
            .observe_view(
                1,
                "".into(),
                Some("t".into()),
                true,
                crate::watch::BrowserMode::List,
                None,
                vec![],
                vec![],
            )
            .unwrap();
        let mut descendants = lineage_observer::Observer::default();
        descendants.observe(1, vec!["t".into()]).unwrap();
        let tickets = Tickets {
            browser: Some(browser.take(tokio::time::Instant::now()).unwrap()),
            descendants: Some(descendants.take(tokio::time::Instant::now()).unwrap()),
        };
        let mut pending = std::pin::pin!(read(
            &selected,
            &tickets,
            UiLanguage::En,
            slots.clone(),
            stop
        ));
        assert!(pending.as_mut().poll(&mut context).is_pending());
        tickets.browser.as_ref().unwrap().stop.cancel();
        assert!(
            pending.as_mut().poll(&mut context).is_pending(),
            "a remaining visible consumer still owns the shared read"
        );
        tickets.descendants.as_ref().unwrap().stop.cancel();
        assert!(
            matches!(pending.as_mut().poll(&mut context), Poll::Ready(Err(error)) if TestHost::<std::convert::Infallible>::error_code(&error) == ErrorCode::InvalidState),
            "closing all consumers must retire a slot waiter immediately"
        );
        assert_eq!(slots.available_permits(), 0);
    }
    #[tokio::test]
    #[allow(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "Supplies a timestamp for the initial scheduling ticket; cancellation is witnessed by polling the slot future"
    )]
    async fn closed_watch_does_not_discard_a_visible_descendant_count() {
        let mut browser = crate::browser_schedule::Browser::default();
        browser
            .observe_view(
                1,
                "".into(),
                Some("independent".into()),
                true,
                crate::watch::BrowserMode::Watch,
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
        let result = Ok((
            Prepared {
                browser: Some(Err(TestHost::<std::convert::Infallible>::error(
                    shellboy_protocol::states::ErrorCode::InvalidState,
                    "Watch closed",
                ))),
                descendants: Some(Ok(PreparedLineage {
                    snapshots: vec![crate::selected_lineage::DescendantCount {
                        root: "thread".into(),
                        available: true,
                        active: 1,
                        recovery: 0,
                        truncated: false,
                        cycle: false,
                    }],
                    elapsed: std::time::Duration::ZERO,
                    queried_roots: 1,
                    discovered: 1,
                    truncated: false,
                })),
                descendant_sequence: Some(1),
            },
            0,
        ));
        let (updates, received) = std::sync::mpsc::sync_channel(8);
        complete::<TestHost>(
            &Default::default(),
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
    }
}
