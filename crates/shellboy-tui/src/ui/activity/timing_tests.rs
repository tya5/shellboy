use super::*;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity_model::SavedTiming;
    fn snapshot(id: &str, age: i64) -> crate::activity_model::ActivitySnapshot<()> {
        let wall = chrono::DateTime::parse_from_rfc3339("2026-10-31T10:00:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc);
        crate::activity_model::ActivitySnapshot::<()> {
            run_id: Some("r".into()),
            turn_id: Some("u".into()),
            attempt_id: Some(id.into()),
            phase: ActivityPhase::AwaitingModel,
            turn_in_progress: true,
            timing: SavedTiming {
                attempt_started_at: Some((wall - chrono::Duration::seconds(age)).to_rfc3339()),
                wall_at: Some(wall),
                ..Default::default()
            },
            ..Default::default()
        }
    }
    #[test]
    #[allow(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "Supplies fixture time for explicitly ordered activity snapshots and saved-phase ages"
    )]
    fn saved_request_age_resets_with_attempt_not_turn_and_equal_facts_do_not_redraw() {
        let at = Instant::now();
        let mut view = ActivityView::default();
        let a = snapshot("a", 120);
        view.accept_at(1, a.clone(), at);
        assert_eq!(
            view.phase_time_note(at + Duration::from_secs(3)).as_deref(),
            Some("2分3秒")
        );
        let mut later = a;
        later.timing.wall_at = Some(later.timing.wall_at.unwrap() + chrono::Duration::seconds(3));
        assert!(!view.accept_at(1, later, at + Duration::from_secs(3)));
        view.accept_at(2, snapshot("b", 7), at + Duration::from_secs(4));
        assert_eq!(
            view.phase_time_note(at + Duration::from_secs(5)).as_deref(),
            Some("8秒")
        );
        assert!(!view.accept_at(1, snapshot("a", 999), at));
    }
    #[test]
    #[allow(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "Supplies fixture time for explicitly ordered activity snapshots and saved-phase ages"
    )]
    fn automatic_compaction_uses_the_saved_start_and_restores_phase_clock_afterwards() {
        let at = Instant::now();
        let mut view = ActivityView::default();
        let mut s = snapshot("a", 120);
        s.phase = ActivityPhase::Preparing;
        s.automatic_compaction = Some(AutomaticCompactionSnapshot {
            input_tokens: 203000,
            threshold: 200000,
            started_at: (s.timing.wall_at.unwrap() - chrono::Duration::seconds(12)).to_rfc3339(),
        });
        view.accept_at(1, s.clone(), at);
        assert_eq!(
            view.phase_time_note(at + Duration::from_secs(3)).as_deref(),
            Some("15秒")
        );
        s.automatic_compaction = None;
        view.accept_at(2, s, at + Duration::from_secs(4));
        assert_eq!(
            view.phase_time_note(at + Duration::from_secs(5)).as_deref(),
            Some("観測 1秒")
        );
    }
    #[test]
    #[allow(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "Supplies fixture time for explicitly ordered activity snapshots and saved-phase ages"
    )]
    fn receive_before_snapshot_survives_old_phase_and_is_transport_not_generated_output() {
        let at = Instant::now();
        let mut view = ActivityView::default();
        view.receive_at("a", at);
        view.accept_at(
            1,
            crate::activity_model::ActivitySnapshot::<()> {
                phase: ActivityPhase::Completed,
                ..Default::default()
            },
            at,
        );
        view.accept_at(2, snapshot("a", 120), at + Duration::from_secs(2));
        assert_eq!(view.phase(), ActivityPhase::Receiving);
        assert_eq!(
            view.phase_time_note(at + Duration::from_secs(5)).as_deref(),
            Some("観測 5秒")
        );
        assert!(!view.receive_at("b", at + Duration::from_secs(5)));
        view.accept_at(3, snapshot("b", 4), at + Duration::from_secs(6));
        assert_eq!(view.phase(), ActivityPhase::Receiving);
        assert!(!view.receive_at("a", at + Duration::from_secs(7)));
    }
    #[test]
    #[allow(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "Supplies fixture time for explicitly ordered activity snapshots and saved-phase ages"
    )]
    fn tools_and_attempt_have_separate_named_ages_and_terminal_facts_win() {
        let at = Instant::now();
        let mut view = ActivityView::default();
        let mut s = snapshot("a", 120);
        s.tool_running = true;
        s.timing.tool_started_at =
            Some((s.timing.wall_at.unwrap() - chrono::Duration::seconds(15)).to_rfc3339());
        view.accept_at(1, s, at);
        assert_eq!(view.phase(), ActivityPhase::Tools);
        assert_eq!(view.phase_time_note(at).as_deref(), Some("15秒"));
        assert!(view.secondary_note(at).unwrap().contains("2分0秒"));
        view.receive_at("a", at + Duration::from_secs(1));
        assert_eq!(view.phase(), ActivityPhase::Tools);
        assert!(
            view.secondary_note(at + Duration::from_secs(2))
                .unwrap()
                .contains("観測 1秒")
        );
        let mut end = snapshot("a", 122);
        end.phase = ActivityPhase::Completed;
        end.tool_running = true;
        view.accept_at(2, end, at + Duration::from_secs(3));
        assert_eq!(view.phase(), ActivityPhase::Completed);
        assert!(view.phase_time_note(at).is_none());
    }
    #[test]
    #[allow(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "Supplies fixture time for explicitly ordered activity snapshots and saved-phase ages"
    )]
    fn bad_saved_timestamp_is_unknown_and_unavailable_does_not_keep_counting() {
        let at = Instant::now();
        let mut view = ActivityView::default();
        let mut s = snapshot("a", 1);
        s.timing.attempt_started_at = Some("not-a-date".into());
        view.accept_at(1, s, at);
        assert_eq!(
            view.phase_time_note(at).as_deref(),
            Some(FooterText::UnknownAge.text())
        );
        view.unavailable_at(2, at);
        assert!(
            view.phase_time_note(at + Duration::from_secs(100))
                .is_none()
        );
        assert_eq!(FooterText::Observed.key(), "ui.activity.age.observed");
    }
    #[test]
    #[allow(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "Supplies fixture time for explicitly ordered activity snapshots and saved-phase ages"
    )]
    fn observation_loss_does_not_invent_a_new_first_byte_or_count_the_unknown_gap() {
        let at = Instant::now();
        let mut view = ActivityView::default();
        let s = snapshot("a", 120);
        view.accept_at(1, s.clone(), at);
        view.receive_at("a", at + Duration::from_secs(1));
        view.unavailable_at(2, at + Duration::from_secs(3));
        view.accept_at(3, s, at + Duration::from_secs(4));
        assert_eq!(view.phase(), ActivityPhase::Receiving);
        assert_eq!(
            view.phase_time_note(at + Duration::from_secs(5)).as_deref(),
            Some(FooterText::UnknownAge.text())
        );
        view.receive_at("a", at + Duration::from_secs(6));
        assert_eq!(
            view.phase_time_note(at + Duration::from_secs(7)).as_deref(),
            Some("観測 1秒")
        );
    }
    #[test]
    #[allow(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "Supplies fixture time for explicitly ordered activity snapshots and saved-phase ages"
    )]
    fn receive_before_inflight_survives_repeated_preparing_or_running_snapshots() {
        for phase in [ActivityPhase::Preparing, ActivityPhase::Running] {
            let at = Instant::now();
            let mut view = ActivityView::default();
            let mut pending = snapshot("a", 10);
            pending.phase = phase;
            view.accept_at(1, pending.clone(), at);
            view.receive_at("a", at + Duration::from_secs(1));
            assert_eq!(
                view.phase(),
                phase,
                "do not infer inflight from bytes alone"
            );
            view.accept_at(2, pending, at + Duration::from_secs(2));
            view.accept_at(3, snapshot("a", 13), at + Duration::from_secs(3));
            assert_eq!(view.phase(), ActivityPhase::Receiving);
            assert_eq!(
                view.phase_time_note(at + Duration::from_secs(4)).as_deref(),
                Some("観測 3秒")
            );
        }
    }
}
