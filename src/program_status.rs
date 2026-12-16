//! Core identity and configuration for OSC7501 status.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use shellboy_protocol::activity::ActivityPhase;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use {
    base64::{Engine, engine::general_purpose::STANDARD},
    shellboy_tui::program_status::{
        Counts, MSG_BYTES, Record, SEQUENCE_BYTES, State, TITLE_BYTES, encode, format_char,
        map_phase, valid_id,
    },
    std::collections::BTreeMap,
};

pub fn thread_id(id: &str) -> String {
    let short = uuid::Uuid::parse_str(id)
        .map(|id| id.simple().to_string())
        .unwrap_or_else(|_| crate::digest::sha256_hex(id)[..32].to_owned());
    format!("thread/{short}")
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    fn record(id: Option<String>, state: State) -> Record {
        Record {
            id,
            state,
            auth: false,
            title: "title".into(),
            msg: "message".into(),
        }
    }
    fn fields(bytes: &[u8]) -> BTreeMap<String, String> {
        let text = std::str::from_utf8(bytes)
            .unwrap()
            .strip_prefix("\x1b]7501;")
            .unwrap()
            .strip_suffix("\x1b\\")
            .unwrap();
        text.split(':')
            .map(|pair| {
                let (key, value) = pair.split_once('=').unwrap();
                assert!(key.len() <= 16 && key.bytes().all(|c| c.is_ascii_lowercase()));
                assert!(
                    value
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"_.,+/=-".contains(&c))
                );
                (key.into(), value.into())
            })
            .collect()
    }
    #[test]
    fn encoder_cleans_text_and_bounds_every_wire_value_without_splitting_utf8() {
        let mut item = record(Some(thread_id("synthetic")), State::Blocked);
        item.auth = true;
        item.title = format!(
            "a\n\t\x1b]7501;state=error:app=evil\x1b\\\u{0085}\u{202e}\u{2066}\u{200b}\u{feff}{}",
            "🙂".repeat(1000)
        );
        item.msg = format!("msg\u{2028}\u{2029}\u{2069}{}", "界".repeat(2000));
        let bytes = encode(&item).unwrap();
        assert!(bytes.len() <= SEQUENCE_BYTES);
        let values = fields(&bytes);
        assert_eq!(values["state"], "blocked");
        assert_eq!(values["kind"], "auth");
        assert_eq!(values["app"], "shellboy");
        assert!(!values.contains_key("progress"));
        for (key, limit) in [("title", TITLE_BYTES), ("msg", MSG_BYTES)] {
            let text = String::from_utf8(STANDARD.decode(&values[key]).unwrap()).unwrap();
            assert!(text.len() <= limit);
            assert!(!text.chars().any(|c| c.is_control() || format_char(c)));
            assert!(!text.contains("app=evil"));
        }
        assert!(values["title"].len() <= 256 && values["msg"].len() <= 2732);
        item.state = State::Working;
        assert!(!fields(&encode(&item).unwrap()).contains_key("kind"));
    }
    #[test]
    fn ids_are_strict_and_never_fall_back_to_root() {
        let max = [
            "a".repeat(32),
            "b".repeat(32),
            "c".repeat(32),
            "d".repeat(29),
        ]
        .join("/");
        assert_eq!(max.len(), 128);
        assert!(valid_id(&max));
        assert!(valid_id("A_+.-/b"));
        assert!(valid_id(&["x"; 8].join("/")));
        for bad in [
            "".into(),
            "/a".into(),
            "a/".into(),
            "a//b".into(),
            "a:b".into(),
            "a;b".into(),
            "a=b".into(),
            "x".repeat(33),
            ["x"; 9].join("/"),
            format!("{max}x"),
            "日本語".into(),
        ] {
            assert!(!valid_id(&bad));
            assert!(encode(&record(Some(bad), State::Working)).is_err());
        }
        assert_eq!(
            thread_id("550e8400-e29b-41d4-a716-446655440000"),
            "thread/550e8400e29b41d4a716446655440000"
        );
    }
    #[test]
    fn every_shared_activity_maps_and_root_priority_is_explicit() {
        use ActivityPhase::*;
        for phase in [
            Sending,
            Reflecting,
            Preparing,
            AwaitingModel,
            Retrying,
            Receiving,
            Tools,
            Running,
            Waiting,
            Background,
            Continuing,
            Stopping,
        ] {
            assert_eq!(map_phase(phase, false), State::Working);
        }
        for phase in [Idle, Stopped] {
            assert_eq!(map_phase(phase, true), State::Idle);
        }
        assert_eq!(map_phase(Completed, true), State::Done);
        assert_eq!(map_phase(Completed, false), State::Idle);
        assert_eq!(map_phase(Recovery, false), State::Blocked);
        assert_eq!(map_phase(Failed, false), State::Error);
        let mut counts = Counts::default();
        assert_eq!(counts.state(), State::Idle);
        for state in [State::Done, State::Working, State::Error, State::Blocked] {
            counts.add(state, false);
            assert_eq!(counts.state(), state);
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod setting_tests {
    #[test]
    fn setting_is_on_by_default_and_off_is_strict_string_configuration() {
        use crate::config::{Config, ProgramStatus};
        assert_eq!(Config::default().ui.program_status, ProgramStatus::On);
        assert_eq!(
            Config::parse("[ui]\nprogram_status='off'")
                .unwrap()
                .ui
                .program_status,
            ProgramStatus::Off
        );
        for bad in ["true", "false", "'auto'", "'ON'", "1"] {
            assert!(Config::parse(&format!("[ui]\nprogram_status={bad}")).is_err());
        }
    }
}
