use super::*;
use std::future::ready;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn thread_export_trailer_counts_and_hashes_exact_written_lines() {
    let record = |kind, role, id| {
        json!({
            "type":kind,"role":role,"node":{"id":id,"order":1,"current_ordinal":null,
                "provenance":{"kind":"assistant_response","created_at":"2026-12-06T04:00:00Z","source_revision":1}},
            "relations":{"previous":[],"next":[],"replacement_groups":[],"replaced_by":[]},
            "owner_thread_id":null,
        })
    };
    let mut node = record("node", "current", "first");
    node["node"]["payload_json"] = json!("{ \"text\": \"saved\" }");
    let mut tombstone = record("tombstone", "replaced_source", "second");
    tombstone["reason"] = json!("pruned_unreachable");
    let pages = [
        json!({"items":[node.clone()],"next_cursor":"continuation","change_position":21}),
        json!({"items":[tombstone.clone()],"next_cursor":null,"change_position":42}),
    ];
    let mut requests = Vec::new();
    let mut bytes = Vec::new();
    let trailer = stream(
        "exact-thread".into(),
        || "2026-12-06T04:00:00+00:00".into(),
        96,
        |command| {
            let value = match &command {
                Command::ThreadGet(args) if args.thread_id.as_deref() == Some("exact-thread") => {
                    json!({"thread_id":"exact-thread"})
                }
                Command::HistoryExport(args)
                    if args.thread_id == "exact-thread" && args.cursor.is_none() =>
                {
                    pages[0].clone()
                }
                Command::HistoryExport(args)
                    if args.thread_id == "exact-thread"
                        && args.cursor.as_deref() == Some("continuation") =>
                {
                    pages[1].clone()
                }
                _ => panic!("unexpected owner command"),
            };
            requests.push(command);
            ready(Ok::<_, ()>(value))
        },
        |line| {
            bytes.extend(line);
            ready(Ok::<_, ()>(()))
        },
    )
    .await
    .unwrap();
    assert_eq!(requests.len(), 3);
    assert_eq!(bytes.last(), Some(&b'\n'));
    let mut lines = bytes.split_inclusive(|byte| *byte == b'\n');
    let header = lines.next().unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(header).unwrap(),
        json!({
            "change_position":21,
            "core_protocol":96,
            "exported_at":"2026-12-06T04:00:00+00:00",
            "format":"shellboy-thread-export",
            "thread":{"thread_id":"exact-thread"},
            "type":"header",
            "version":1,
        })
    );
    let node_line = lines.next().unwrap();
    let tombstone_line = lines.next().unwrap();
    assert_eq!(serde_json::from_slice::<Value>(node_line).unwrap(), node);
    assert_eq!(
        serde_json::from_slice::<Value>(tombstone_line).unwrap(),
        tombstone
    );
    assert_eq!(
        trailer.sha256,
        crate::digest::sha256_hex([header, node_line, tombstone_line].concat())
    );
    assert_eq!(
        serde_json::from_slice::<Value>(lines.next().unwrap()).unwrap(),
        json!({"type":"trailer","lines":3,"change_position":42,"sha256":trailer.sha256})
    );
    assert!(lines.next().is_none());
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn thread_export_sink_failure_stops_before_reading_the_next_page() {
    let mut requests = Vec::new();
    let mut writes = 0;
    let result = stream(
        "exact-thread".into(),
        || "2026-12-06T04:00:00+00:00".into(),
        96,
        |command| {
            let reply = match &command {
                Command::ThreadGet(_) => json!({"thread_id":"exact-thread"}),
                Command::HistoryExport(args) if args.cursor.is_none() => {
                    json!({"items":[],"next_cursor":"continuation","change_position":7})
                }
                _ => panic!("sink refusal must prevent further owner reads"),
            };
            requests.push(command);
            ready(Ok::<_, ()>(reply))
        },
        |line| {
            writes += 1;
            assert_eq!(line.last(), Some(&b'\n'));
            assert_eq!(
                serde_json::from_slice::<Value>(&line).unwrap()["type"],
                "header"
            );
            ready(Err("download closed"))
        },
    )
    .await;
    assert!(matches!(result, Err(ExportError::Sink("download closed"))));
    assert_eq!(requests.len(), 2);
    assert_eq!(writes, 1);
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn dropping_thread_export_leaves_destination_and_removes_temporary_file() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("thread.jsonl");
    std::fs::write(&path, b"previous export").unwrap();
    let mut output = new_output(&path).unwrap();
    output.file().write_all(b"partial export\n").unwrap();
    let temporary = output.path().to_owned();
    drop(output);
    assert!(!temporary.exists());
    assert_eq!(std::fs::read(path).unwrap(), b"previous export");
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(windows)]
#[test]
fn busy_export_destination_keeps_previous_contents_and_reports_sharing_conflict() {
    use std::os::windows::fs::OpenOptionsExt;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("thread.jsonl");
    std::fs::write(&path, b"previous export").unwrap();
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&path)
        .unwrap();
    let mut output = new_output(&path).unwrap();
    output.file().write_all(b"partial export\n").unwrap();
    let temporary = output.path().to_owned();
    let Err(error) = output.publish(&path).map_err(write_error) else {
        panic!("Windows must reject replacement while target is held");
    };
    assert_eq!(error.code, crate::protocol::ErrorCode::IoFailed);
    let details = error.details.as_ref().unwrap_or_else(|| panic!("{error}"));
    assert_eq!(details["reason"], "file_in_use");
    assert_eq!(details["written"], false);
    assert!(!temporary.exists());
    assert_eq!(std::fs::read(&path).unwrap(), b"previous export");
    drop(lock);
}
