use super::*;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn artifact_list_seeks_across_equal_update_times() {
    let mut db = rusqlite::Connection::open_in_memory().unwrap();
    crate::storage::bootstrap_current(&db).unwrap();
    let tx = db.transaction().unwrap();
    tx.execute_batch(
        "INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)
         VALUES ('t','/','','p','m','now'), ('other','/','','p','m','now');
         INSERT INTO artifact(id,thread_id,created_at,updated_at) VALUES
         ('z','t','2026-11-01','2026-11-04'), ('a','t','2026-11-03','2026-11-03'),
         ('b','t','2026-11-03','2026-11-03'), ('c','t','2026-11-03','2026-11-03'),
         ('d','t','2026-11-02','2026-11-02'), ('other','other','2026-11-05','2026-11-05');
         INSERT INTO artifact_version(artifact_id,version,uri,title,created_at)
         SELECT id,1,'opaque:path','Output',created_at FROM artifact;",
    )
    .unwrap();
    let mut args = ArtifactListArgs {
        thread_id: Some("t".into()),
        scheme: None,
        limit: 2,
        cursor: None,
    };
    for expected in [["z", "a"], ["b", "c"]] {
        let result = list(&tx, &args).unwrap();
        assert_eq!(
            result
                .items
                .iter()
                .map(|a| a.artifact_id.as_str())
                .collect::<Vec<_>>(),
            expected
        );
        args.cursor = Some(result.next_cursor.unwrap());
    }
    let mut other = args.clone();
    other.thread_id = Some("other".into());
    assert_eq!(
        list(&tx, &other).unwrap_err().code,
        ErrorCode::CursorExpired
    );
    let result = list(&tx, &args).unwrap();
    assert_eq!(result.items.len(), 1);
    assert_eq!(result.items[0].artifact_id, "d");
    assert_eq!(result.items[0].owner_title, None);
    assert!(result.next_cursor.is_none());
    let old = page(
        vec!["a", "b"],
        1,
        "artifact.list",
        "t",
        ArtifactListFilter {
            thread_id: Some("t".into()),
            scheme: None,
        },
        |id| (*id).into(),
    )
    .unwrap();
    args.cursor = old.next_cursor;
    assert_eq!(list(&tx, &args).unwrap_err().code, ErrorCode::CursorExpired);
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn artifact_scheme_pages_resume_after_bounded_filtered_candidates() {
    let mut db = Connection::open_in_memory().unwrap();
    crate::storage::bootstrap_current(&db).unwrap();
    let tx = db.transaction().unwrap();
    tx.execute_batch(
        "INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at,archived_at)
         VALUES ('live','/','','p','m','now',NULL);
         UPDATE thread SET title='Live owner' WHERE id='live';",
    )
    .unwrap();
    let add = |thread: &str, uri: &str, updated: &str| {
        super::add(
            &tx,
            &ArtifactAddArgs {
                thread_id: thread.into(),
                uri: uri.into(),
                title: "Fixture".into(),
                mime: None,
            },
            updated,
        )
        .unwrap()
        .artifact_id
    };
    let expected = add("live", "shellboy-app:/live", "2026-11-01");
    let mut args = ArtifactListArgs {
        thread_id: Some("live".into()),
        scheme: Some("shellboy-app".into()),
        limit: 2,
        cursor: None,
    };
    let scoped = list(&tx, &args).unwrap();
    assert_eq!(scoped.items[0].artifact_id, expected);
    assert_eq!(scoped.items[0].owner_title.as_deref(), Some("Live owner"));
    for _ in 0..SCHEME_CANDIDATE_LIMIT {
        add("live", "file:///other", "2026-11-02");
    }
    let empty = list(&tx, &args).unwrap();
    assert!(empty.items.is_empty());
    args.cursor = Some(empty.next_cursor.unwrap());
    let continued = list(&tx, &args).unwrap();
    assert_eq!(continued.items[0].artifact_id, expected);
    assert!(continued.next_cursor.is_none());
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn owner_artifact_pages_keep_creation_order_when_an_older_artifact_is_updated() {
    let mut db = Connection::open_in_memory().unwrap();
    crate::storage::bootstrap_current(&db).unwrap();
    let tx = db.transaction().unwrap();
    tx.execute_batch(
        "INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)
         VALUES ('older','/','','p','m','now'), ('newer','/','','p','m','now');",
    )
    .unwrap();
    let add_app = |thread: &str, created: &str| {
        add(
            &tx,
            &ArtifactAddArgs {
                thread_id: thread.into(),
                uri: "shellboy-app:/app".into(),
                title: "App".into(),
                mime: None,
            },
            created,
        )
        .unwrap()
        .artifact_id
    };
    let older = add_app("older", "2026-11-01T00:00:00Z");
    let newer = add_app("newer", "2026-11-02T00:00:00Z");
    let mut args = ArtifactListArgs {
        thread_id: None,
        scheme: Some("shellboy-app".into()),
        limit: 1,
        cursor: None,
    };
    let first = list(&tx, &args).unwrap();
    assert_eq!(first.items[0].artifact_id, newer);
    args.cursor = first.next_cursor;
    assert!(args.cursor.is_some());
    update(
        &tx,
        &ArtifactUpdateArgs {
            artifact_id: older.clone(),
            uri: "shellboy-app:/updated".into(),
            title: None,
            mime: None,
        },
        "2026-11-03T00:00:00Z",
    )
    .unwrap();
    let continued = list(&tx, &args).unwrap();
    assert_eq!(continued.items[0].artifact_id, older);
    assert!(continued.next_cursor.is_none());
    args.cursor = None;
    assert_eq!(list(&tx, &args).unwrap().items[0].artifact_id, newer);
    args.scheme = None;
    assert_eq!(list(&tx, &args).unwrap().items[0].artifact_id, newer);
}
