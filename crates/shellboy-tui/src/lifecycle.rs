//! One UI-owned shutdown display lifetime; core shutdown remains in Control.
use crate::{
    action_channel::ActionStream,
    i18n,
    pending_updates::{UpdateTarget, update},
    ui_action::UiAction,
    ui_update::UiUpdate,
};
use shellboy_protocol::startup::UiLanguage;
use std::{fmt::Display, future::Future, time::Duration};
use tokio::time::MissedTickBehavior;

type Progress = (u64, String, bool);
#[derive(Default)]
pub enum Lifecycle {
    #[default]
    Running,
    Quitting {
        progress: Option<Progress>,
    },
    Stopped {
        forced: bool,
    },
}
impl Lifecycle {
    pub fn begin(&mut self) {
        if matches!(self, Self::Running) {
            *self = Self::Quitting { progress: None };
        }
    }
    pub fn accept_progress(&mut self, progress: Progress) {
        if !self.is_stopped() {
            *self = Self::Quitting {
                progress: Some(progress),
            };
        }
    }
    pub fn reject_unaccepted(&mut self) {
        if matches!(self, Self::Quitting { progress: None }) {
            *self = Self::Running;
        }
    }
    pub fn stop(&mut self, forced: bool) {
        *self = Self::Stopped {
            forced: forced || self.is_forced(),
        };
    }
    pub fn progress(&self) -> Option<&Progress> {
        match self {
            Self::Quitting { progress } => progress.as_ref(),
            _ => None,
        }
    }
    pub fn blocks_input(&self) -> bool {
        !matches!(self, Self::Running)
    }
    pub fn is_quitting(&self) -> bool {
        matches!(self, Self::Quitting { .. })
    }
    pub fn is_stopped(&self) -> bool {
        matches!(self, Self::Stopped { .. })
    }
    pub fn is_forced(&self) -> bool {
        matches!(self, Self::Stopped { forced: true })
    }
}

/// Observe owned shutdown from the terminal without transferring shutdown ownership.
pub async fn wait_for_shutdown<C, E: Display, F>(
    actions: &mut impl ActionStream<C>,
    updates: &(impl UpdateTarget<E, F> + ?Sized),
    grace: Duration,
    shutdown: impl Future<Output = Result<(), E>>,
    language: UiLanguage,
) -> Result<Result<(), E>, &'static str> {
    let started = tokio::time::Instant::now();
    let mut next_choice = started + grace;
    let mut force_available = false;
    let mut actions_open = true;
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    tokio::pin!(shutdown);
    loop {
        tokio::select! {biased;
            result=&mut shutdown=>{
                return finish_shutdown_updates(actions, updates, result).await;
            },
            action=actions.next_action(),if actions_open=>match action {
                Some(UiAction::ForceQuit) if force_available=>{
                    // Force is explicit: reporting it must never wait for a stalled UI.
                    let _ = updates.defer(UiUpdate::ForceShutdown);
                    return Err("Forced shutdown selected; saved data and owned process collection may be incomplete");
                },
                Some(UiAction::WaitForShutdown)=>{
                    force_available=false;next_choice=tokio::time::Instant::now()+grace;
                    update(updates,UiUpdate::ShutdownProgress{elapsed_ms:started.elapsed().as_millis().min(u64::MAX as u128)as u64,detail:i18n::local!(language, "停止・保存を継続しています", "Continuing shutdown and saving").into(),force_available:false}).await;
                },
                None=>actions_open=false,
                _=>{},
            },
            _=tick.tick()=>{

                if tokio::time::Instant::now()>=next_choice{force_available=true;}
                update(updates,UiUpdate::ShutdownProgress{elapsed_ms:started.elapsed().as_millis().min(u64::MAX as u128)as u64,detail:if force_available{i18n::local!(language, "停止・保存が猶予時間を超えました。待機継続または強制終了を選択してください。強制終了では未保存・未回収が残る可能性があります", "Shutdown exceeded its grace period. Keep waiting or force quit. Force quit may leave unsaved data and uncollected processes").into()}else{i18n::local!(language, "新規受付を停止し、所有処理・下書き・出力を保存して解放しています", "New requests stopped. Saving and releasing owned work, drafts, and output").into()},force_available}).await;
            },
        }
    }
}

// Owned work has finished. Retain at most its error status and terminal marker;
// waiting for presentation capacity must still honor one explicit ForceQuit.
async fn finish_shutdown_updates<C, E: Display, F>(
    actions: &mut impl ActionStream<C>,
    updates: &(impl UpdateTarget<E, F> + ?Sized),
    result: Result<(), E>,
) -> Result<Result<(), E>, &'static str> {
    let terminal = result
        .as_ref()
        .err()
        .map(|error| UiUpdate::Status {
            thread_id: None,
            text: error.to_string(),
        })
        .into_iter()
        .chain(std::iter::once(UiUpdate::Shutdown));
    for mut value in terminal {
        while let Some(retained) = updates.defer(value) {
            value = retained;
            updates.flush_pending();
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(5)) => {},
                action = actions.next_action() => {
                    if matches!(action, Some(UiAction::ForceQuit) | None) {
                        return Err("Forced shutdown while terminal UI delivery was pending");
                    }
                }
            }
        }
    }
    Ok(result)
}
