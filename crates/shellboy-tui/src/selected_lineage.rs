//! Bounded lineage facts from the exact selected owner.
use crate::{host::Host, selected_browser::Browser, selected_history::Owner};
use shellboy_protocol::{
    command_args::{ThreadListArgs, ThreadListState},
    startup::UiLanguage,
    states::ErrorCode,
};
use std::time::Duration;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

/// Bounded lineage facts for a root; no membership IDs or lifecycle authority.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DescendantCount {
    pub root: String,
    pub available: bool,
    pub active: u64,
    pub recovery: u64,
    pub truncated: bool,
    pub cycle: bool,
}
impl DescendantCount {
    pub fn label(&self) -> Option<String> {
        self.label_in(UiLanguage::Ja)
    }
    pub fn label_in(&self, language: UiLanguage) -> Option<String> {
        if !self.available {
            return Some(DescendantMessage::DescendantsUnknown.render(language));
        }
        if self.active == 0 && self.recovery == 0 {
            return if self.truncated || self.cycle {
                Some(DescendantMessage::DescendantsUncertain.render(language))
            } else {
                None
            };
        }
        Some(
            DescendantMessage::Descendants {
                active: self.active,
                recovery: self.recovery,
                lower: self.truncated || self.cycle,
                cycle: self.cycle,
            }
            .render(language),
        )
    }
}
enum DescendantMessage {
    Descendants {
        active: u64,
        recovery: u64,
        lower: bool,
        cycle: bool,
    },
    DescendantsUnknown,
    DescendantsUncertain,
}
impl DescendantMessage {
    fn render(self, language: UiLanguage) -> String {
        use UiLanguage::{En, Ja};
        match (language, self) {
            (
                En,
                Self::Descendants {
                    active,
                    recovery,
                    lower,
                    cycle,
                },
            ) => crate::text_width::glyphs::formatted!(
                "Descendants · Active {}{active} · Recovery {}{recovery} · Cycle: {}",
                "Descendants | Active {}{active} | Recovery {}{recovery} | Cycle: {}",
                if lower {
                    crate::text_width::glyphs::select("≥", ">=")
                } else {
                    ""
                },
                if lower {
                    crate::text_width::glyphs::select("≥", ">=")
                } else {
                    ""
                },
                if cycle { "yes" } else { "no" }
            ),
            (
                Ja,
                Self::Descendants {
                    active,
                    recovery,
                    lower,
                    cycle,
                },
            ) => {
                let lower = if lower {
                    crate::text_width::glyphs::select("≥", ">=")
                } else {
                    ""
                };
                let mut labels = Vec::new();
                if active > 0 {
                    labels.push(format!("稼働{lower}{active}"));
                }
                if recovery > 0 {
                    labels.push(format!("復旧{lower}{recovery}"));
                }
                format!(
                    "子孫 {}{}",
                    labels.join(crate::text_width::glyphs::separator()),
                    if cycle {
                        crate::text_width::glyphs::select(" · 循環あり", " | 循環あり")
                    } else {
                        ""
                    }
                )
            }
            (En, Self::DescendantsUnknown) => "Descendant counts unavailable".into(),
            (Ja, Self::DescendantsUnknown) => "子孫数は未取得".into(),
            (En, Self::DescendantsUncertain) => "Descendant counts uncertain".into(),
            (Ja, Self::DescendantsUncertain) => "子孫数は未確定".into(),
        }
    }
}

pub struct Prepared {
    pub snapshots: Vec<DescendantCount>,
    pub elapsed: Duration,
    pub queried_roots: usize,
    pub discovered: usize,
    pub truncated: bool,
}
pub async fn read<H: Host>(
    owner: &Owner<'_, H>,
    roots: &[String],
    stop: &CancellationToken,
) -> Result<(Prepared, u64), H::Error> {
    let began = Instant::now();
    let page = Browser::<H>::new(owner.data_dir, owner.instance)
        .list(
            ThreadListArgs {
                thread_ids: Some(roots.to_vec()),
                include_descendant_count: true,
                ..Default::default()
            },
            stop,
        )
        .await?;
    let mut snapshots = Vec::with_capacity(roots.len());
    for root in roots {
        let row = page.items.iter().find(|row| &row.thread_id == root);
        let facts = row
            .map(|row| {
                row.descendants.as_ref().ok_or_else(|| {
                    H::error(
                        ErrorCode::InvalidState,
                        "Missing requested descendant counts",
                    )
                })
            })
            .transpose()?;
        let count = |state| {
            facts
                .and_then(|facts| facts.by_state.get(&state))
                .copied()
                .unwrap_or(0)
        };
        snapshots.push(DescendantCount {
            root: root.clone(),
            available: facts.is_some(),
            active: count(ThreadListState::ActiveWork),
            recovery: count(ThreadListState::RecoveryWait),
            truncated: facts.is_some_and(|facts| facts.capped),
            cycle: facts.is_some_and(|facts| facts.cycle),
        });
    }
    let truncated = snapshots.iter().any(|row| row.truncated);
    let discovered = page
        .items
        .iter()
        .filter_map(|row| row.descendants.as_ref())
        .map(|facts| facts.total as usize)
        .sum();
    Ok((
        Prepared {
            snapshots,
            elapsed: began.elapsed(),
            queried_roots: roots.len(),
            discovered,
            truncated,
        },
        page.read_sequence,
    ))
}
