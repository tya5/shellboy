//! Owner reads for visible browser tickets.
use super::*;
use crate::browser_schedule::Ticket;
use std::collections::BTreeSet;

pub(super) struct WatchDetailsBatch {
    pub details: Vec<crate::watch::PreparedWatchDetail>,
    pub missing_ids: Vec<String>,
}
pub(super) struct Observation<E> {
    pub patch: Option<crate::thread_patch::BrowserPatch>,
    pub details: Option<Result<WatchDetailsBatch, E>>,
}
pub(super) async fn observe_native<H: Host<Error: Send + 'static>>(
    owner: &crate::selected_history::Owner<'_, H>,
    ticket: &Ticket,
    language: shellboy_protocol::startup::UiLanguage,
) -> Result<(Observation<H::Error>, u64), H::Error> {
    let native = crate::selected_browser::Browser::from_owner(*owner);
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
        Some(crate::thread_patch::BrowserPatch {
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
    owner: &crate::selected_history::Owner<'_, H>,
    ticket: &Ticket,
) -> Result<Observation<H::Error>, H::Error> {
    let page = crate::selected_browser::Browser::from_owner(*owner)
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
        patch: Some(crate::thread_patch::BrowserPatch {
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
