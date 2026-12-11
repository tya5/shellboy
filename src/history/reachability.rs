//! Current roots shared by GC and history visibility.
macro_rules! saved_reply_node {
    () => { "CASE WHEN json_valid(r.result_json) THEN CASE WHEN json_type(r.result_json,'$.reply.node_id')='text' THEN json_extract(r.result_json,'$.reply.node_id') END END" };
}

// Eligibility is shared; Thread attribution and single-node probes choose
// their joins and lookup keys independently.
macro_rules! live_thread {
    ($alias:literal) => {
        concat!($alias, ".deleted_at IS NULL")
    };
}

macro_rules! live_attachment_delivery {
    () => {
        concat!("d.status IN ('accepted','held') AND ", live_thread!("t"))
    };
}

macro_rules! receipt_pending {
    () => {
        "json_extract(r.result_json,'$.reply.state')='pending'"
    };
}

macro_rules! live_model_sender {
    () => {
        concat!(
            "sender.id=json_extract(r.sender_json,'$.thread_id') AND ",
            live_thread!("sender"),
            " AND json_extract(r.sender_json,'$.kind')='model'"
        )
    };
}

macro_rules! receipt_sender {
    () => {
        concat!(
            " FROM receipt r JOIN thread t ON t.id=r.target_thread_id JOIN thread sender ON ",
            live_model_sender!(),
            " WHERE t.deleted_at IS NOT NULL AND (",
            receipt_pending!(),
            ") IS NOT TRUE"
        )
    };
}

macro_rules! unpruned_turn_node {
    ($node:literal) => { concat!("NOT EXISTS(SELECT 1 FROM replacement_source ps INDEXED BY replacement_source_reverse
        CROSS JOIN replacement pr ON pr.id=ps.replacement_id
        CROSS JOIN thread_replacement tr ON tr.replacement_id=pr.id AND tr.thread_id=u.thread_id WHERE ps.source_node_id=", $node, " AND pr.state='pruned')") };
}

// Bind a measured Thread before composing the attribution branches.
macro_rules! root_key {
    (all, $thread:literal) => {
        ""
    };
    (thread, $thread:literal) => {
        concat!(" AND ", $thread, "=?1")
    };
}

macro_rules! live_thread_roots {
    ($key:ident) => { concat!(
        "SELECT p.thread_id AS thread_id,p.node_id AS node_id FROM thread_path p JOIN thread t ON t.id=p.thread_id WHERE ", live_thread!("t"), root_key!($key,"p.thread_id"),
        " UNION ALL SELECT u.thread_id,v.id FROM node v JOIN turn u ON u.id=v.turn_id JOIN thread t ON t.id=u.thread_id WHERE ", live_thread!("t"), " AND ", unpruned_turn_node!("v.id"), root_key!($key,"u.thread_id"),
        " UNION ALL SELECT r.target_thread_id,r.message_node_id FROM receipt r JOIN thread t ON t.id=r.target_thread_id WHERE ", live_thread!("t"), root_key!($key,"r.target_thread_id"),
        " UNION ALL SELECT r.target_thread_id,", saved_reply_node!(), " FROM receipt r JOIN thread t ON t.id=r.target_thread_id WHERE ", live_thread!("t"), root_key!($key,"r.target_thread_id"),
        " UNION ALL SELECT sender.id,r.message_node_id", receipt_sender!(), root_key!($key,"sender.id"),
        " UNION ALL SELECT sender.id,", saved_reply_node!(), receipt_sender!(), root_key!($key,"sender.id"),
        " UNION ALL SELECT d.thread_id,d.node_id FROM attachment_delivery d JOIN thread t ON t.id=d.thread_id WHERE ", live_attachment_delivery!(), root_key!($key,"d.thread_id"),
        " UNION ALL SELECT tr.thread_id,r.output_node_id FROM thread_replacement tr JOIN replacement r ON r.id=tr.replacement_id JOIN thread t ON t.id=tr.thread_id WHERE ", live_thread!("t"), root_key!($key,"tr.thread_id")
    ) };
}

pub(crate) const LIVE_THREAD_ROOTS: &str = live_thread_roots!(all);
pub(crate) const MEASURED_THREAD_ROOTS: &str = live_thread_roots!(thread);

macro_rules! receipt_retained {
    () => {
        concat!(
            live_thread!("t"),
            " OR ",
            receipt_pending!(),
            " OR EXISTS(SELECT 1 FROM thread sender WHERE ",
            live_model_sender!(),
            ")"
        )
    };
}

// Each arm seeks by the node's identity and emits one row per holder, with
// eligibility in the projection. GC can stop at the first true row. Preview
// charges the same raw rows, including rejected holders, before testing them.
macro_rules! root_holders {
    ($owner_retained:literal, $node:literal, $reply_key:literal, $turn:literal) => {
        concat!(
            "SELECT ", live_thread!("t"), " AS retained FROM thread_path p INDEXED BY thread_path_node CROSS JOIN thread t ON t.id=p.thread_id WHERE p.node_id=", $node,
            " UNION ALL SELECT ", live_thread!("t"), " AND ", $owner_retained, " AND ", unpruned_turn_node!($node),
            " FROM turn u CROSS JOIN thread t ON t.id=u.thread_id WHERE u.id=", $turn,
            " UNION ALL SELECT ", receipt_retained!(),
            " FROM receipt r INDEXED BY receipt_message_node CROSS JOIN thread t ON t.id=r.target_thread_id WHERE r.message_node_id=", $node,
            " UNION ALL SELECT ", receipt_retained!(),
            " FROM receipt r INDEXED BY receipt_reply_node_lookup CROSS JOIN thread t ON t.id=r.target_thread_id WHERE ", saved_reply_node!(), "=", $reply_key,
            // The message arm already emitted this holder if both keys match.
            " AND r.message_node_id IS NOT ", $node,
            " UNION ALL SELECT ", live_attachment_delivery!(),
            " FROM attachment_delivery d CROSS JOIN thread t ON t.id=d.thread_id WHERE d.node_id=", $node,
            " UNION ALL SELECT TRUE FROM runtime_pin INDEXED BY pins_resource WHERE resource_kind IN ('node','history_node','source_node') AND resource_id=", $node,
            " UNION ALL SELECT t.id IS NOT NULL AND ", live_thread!("t"),
            " FROM replacement r INDEXED BY replacement_output_node
             LEFT JOIN thread_replacement tr INDEXED BY thread_replacement_reverse ON tr.replacement_id=r.id
             LEFT JOIN thread t ON t.id=tr.thread_id WHERE r.output_node_id=", $node
        )
    };
}
pub(crate) const ROOT_PREDICATE: &str = concat!(
    "EXISTS(SELECT 1 FROM (",
    // Strip affinity from n.id so SQLite can seek the saved-reply expression index.
    root_holders!("TRUE", "n.id", "+n.id", "n.turn_id"),
    ") WHERE retained)"
);
const PREVIEW_ROOT_SQL: &str = root_holders!(
    "(?2 IS NULL OR t.id<>?2)",
    "?1",
    "?1",
    "(SELECT turn_id FROM node WHERE id=?1)"
);

// Use alias `r` for the replacement in each traversal. The preview charges
// every raw reverse edge before applying this predicate or the release overlay.
macro_rules! retained_provenance {
    () => {
        "r.state<>'pruned'"
    };
}
pub(crate) const RETAINED_PROVENANCE: &str = retained_provenance!();
pub(crate) const RETAINED_EDGES: &str = concat!(
    "SELECT s.source_node_id AS source,r.output_node_id AS output FROM replacement_source s JOIN replacement r ON r.id=s.replacement_id WHERE ",
    retained_provenance!()
);
macro_rules! consumers {
    () => {
        "WITH RECURSIVE consumers(id) AS(SELECT {seed} UNION SELECT r.output_node_id FROM consumers c JOIN replacement_source s ON s.source_node_id=c.id JOIN replacement r ON r.id=s.replacement_id AND {retained})"
    };
}

// Negative ownership evidence is intentionally narrower than GC eligibility:
// ownerless imported/legacy sources remain searchable until ordinary GC removes
// their payload. A live GC root always takes precedence over a deleted owner.
const DELETED_OWNER: &str = "EXISTS(SELECT 1 FROM thread_path p JOIN thread t ON t.id=p.thread_id WHERE p.node_id=n.id AND t.deleted_at IS NOT NULL) OR EXISTS(SELECT 1 FROM turn u JOIN thread t ON t.id=u.thread_id WHERE u.id=n.turn_id AND t.deleted_at IS NOT NULL) OR EXISTS(SELECT 1 FROM receipt r JOIN thread t ON t.id=r.target_thread_id WHERE r.message_node_id=n.id AND t.deleted_at IS NOT NULL) OR EXISTS(SELECT 1 FROM attachment_delivery d JOIN thread t ON t.id=d.thread_id WHERE d.node_id=n.id AND t.deleted_at IS NOT NULL) OR EXISTS(SELECT 1 FROM replacement r JOIN thread_replacement tr ON tr.replacement_id=r.id JOIN thread t ON t.id=tr.thread_id WHERE r.output_node_id=n.id AND t.deleted_at IS NOT NULL)";

// The node is a source of a replacement that `thread prune` marked (#235).
const PRUNE_SOURCE: &str = "EXISTS(SELECT 1 FROM replacement_source ps INDEXED BY replacement_source_reverse JOIN replacement pr ON pr.id=ps.replacement_id WHERE ps.source_node_id=n.id AND pr.state='pruned')";

/// The node was released by `thread prune` and nothing else currently holds it
/// (path, another Thread's Turn, receipt, pin, adopted unpruned consumer). Its
/// body may still be present until the history GC runs; readers treat it as
/// not retained so a fetch fails the same way before and after collection.
pub(crate) fn released_by_prune(db: &rusqlite::Connection, id: &str) -> rusqlite::Result<bool> {
    let sql = format!(
        "{} SELECT EXISTS(SELECT 1 FROM node n WHERE n.id=?1 AND {PRUNE_SOURCE}) AND NOT EXISTS(SELECT 1 FROM consumers c JOIN node n ON n.id=c.id WHERE {ROOT_PREDICATE})",
        consumer_sql("?1"),
    );
    db.prepare_cached(&sql)?.query_row([id], |row| row.get(0))
}

fn consumer_sql(seed: &str) -> String {
    format!(consumers!(), seed = seed, retained = RETAINED_PROVENANCE)
}

/// Evaluate the shared retention predicate after a proposed release. Charge
/// both visited nodes and reverse edges before admitting them to the walk.
pub(super) fn preview_prune_roots<'a>(
    db: &rusqlite::Connection,
    sources: impl IntoIterator<Item = &'a str>,
    selected: &std::collections::HashSet<&str>,
    selected_sources: &std::collections::HashSet<&str>,
    thread: &str,
    budget: &mut usize,
) -> rusqlite::Result<Option<Vec<String>>> {
    let mut root = db.prepare_cached(PREVIEW_ROOT_SQL)?;
    let mut reverse = db.prepare_cached(&format!("SELECT r.id,r.output_node_id,{RETAINED_PROVENANCE} FROM replacement_source s INDEXED BY replacement_source_reverse CROSS JOIN replacement r ON r.id=s.replacement_id WHERE s.source_node_id=?1"))?;
    let mut kept = Vec::new();
    for source in sources {
        let mut seen = std::collections::HashSet::new();
        let mut stack = vec![source.to_owned()];
        while let Some(node) = stack.pop() {
            if !seen.insert(node.clone()) {
                continue;
            }
            let Some(left) = budget.checked_sub(1) else {
                return Ok(None);
            };
            *budget = left;
            // The Turn root can inspect these same edges; bound them first.
            let mut edges = reverse.query([node.as_str()])?;
            while let Some(row) = edges.next()? {
                let Some(left) = budget.checked_sub(1) else {
                    return Ok(None);
                };
                *budget = left;
                if row.get::<_, bool>(2)? && !selected.contains(row.get::<_, String>(0)?.as_str()) {
                    stack.push(row.get(1)?);
                }
            }
            let released_owner = selected_sources.contains(node.as_str()).then_some(thread);
            let mut holders = root.query(rusqlite::params![node, released_owner])?;
            let mut retained = false;
            while let Some(row) = holders.next()? {
                let Some(left) = budget.checked_sub(1) else {
                    return Ok(None);
                };
                *budget = left;
                if row.get::<_, Option<bool>>(0)?.unwrap_or(false) {
                    retained = true;
                    break;
                }
            }
            if retained {
                kept.push(source.to_owned());
                break;
            }
        }
    }
    Ok(Some(kept))
}

/// Current roots only, without the ownerless-history visibility fallback.
/// `seed` is a SQL expression supplied by the caller, never an external value.
pub(crate) fn live_root_sql(seed: &str) -> String {
    let consumers = consumer_sql(seed);
    format!(
        "{consumers} SELECT EXISTS(SELECT 1 FROM consumers c JOIN node n ON n.id=c.id WHERE {ROOT_PREDICATE})"
    )
}

/// Read-only current visibility. Reverse replacement traversal preserves live
/// summary/spill provenance even when the original node left every selected path.
/// UNION terminates cycles; source reverse indexes bound each adjacency lookup.
///
/// Two stages (#240): a live root on any consumer decides `true` by itself, and
/// the root-only statement lets SQLite stop at the first root instead of
/// materializing the whole closure (the combined statement references the CTE
/// twice and always builds it). Only a false root falls back to the full rule.
pub(crate) fn searchable(db: &rusqlite::Connection, id: &str) -> rusqlite::Result<bool> {
    let root = live_root_sql("?1");
    if db
        .prepare_cached(&root)?
        .query_row([id], |row| row.get(0))?
    {
        return Ok(true);
    }
    searchable_full(db, id)
}

/// The complete rule in one statement; the fallback of `searchable`.
fn searchable_full(db: &rusqlite::Connection, id: &str) -> rusqlite::Result<bool> {
    let sql = format!(
        "{} SELECT EXISTS(SELECT 1 FROM consumers c JOIN node n ON n.id=c.id WHERE {ROOT_PREDICATE}) OR (NOT EXISTS(SELECT 1 FROM consumers c JOIN node n ON n.id=c.id WHERE {DELETED_OWNER}) AND NOT EXISTS(SELECT 1 FROM node n WHERE n.id=?1 AND {PRUNE_SOURCE}))",
        consumer_sql("?1"),
    );
    db.prepare_cached(&sql)?.query_row([id], |row| row.get(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pruned_reverse_edges_charge_the_qualification_budget() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(crate::storage::CURRENT_SCHEMA).unwrap();
        db.execute_batch("INSERT INTO node(id,kind,created_at) VALUES('source','user','t'),('out','summary','t');
            INSERT INTO replacement VALUES('r','out','key','1','1','pruned','t');
            INSERT INTO replacement_source VALUES('r',0,'source',0,NULL);").unwrap();
        let none = std::collections::HashSet::new();
        let mut budget = 1;
        assert!(
            preview_prune_roots(&db, ["source"], &none, &none, "thread", &mut budget)
                .unwrap()
                .is_none()
        );
        let mut budget = 2;
        assert_eq!(
            preview_prune_roots(&db, ["source"], &none, &none, "thread", &mut budget).unwrap(),
            Some(vec![])
        );
    }

    #[test]
    fn preview_charges_distinct_receipt_holders_once() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(crate::storage::CURRENT_SCHEMA).unwrap();
        db.execute_batch(r#"INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at,deleted_at) VALUES
            ('live','/','','p','m','now',NULL),('deleted','/','','p','m','now','now');
            INSERT INTO node(id,kind,created_at) VALUES ('duplicate-node','user','now'),('message','user','now'),('c341ea65-0f37-4bcc-883a-06acc79da2d7','user','now');
            INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at,result_json) VALUES
            ('duplicate','duplicate','{}','deleted','duplicate-node','applied','now','{"reply":{"state":"replied","node_id":"duplicate-node"}}'),
            ('uuid','uuid','{}','live','message','applied','now','{"reply":{"state":"replied","node_id":"c341ea65-0f37-4bcc-883a-06acc79da2d7"}}');"#).unwrap();
        let none = std::collections::HashSet::new();
        let mut budget = 2;
        assert_eq!(
            preview_prune_roots(&db, ["duplicate-node"], &none, &none, "live", &mut budget)
                .unwrap(),
            Some(vec![])
        );
        assert_eq!(budget, 0);
        let uuid = "c341ea65-0f37-4bcc-883a-06acc79da2d7";
        let mut budget = 2;
        assert_eq!(
            preview_prune_roots(&db, [uuid], &none, &none, "live", &mut budget).unwrap(),
            Some(vec![uuid.to_owned()])
        );
        assert_eq!(budget, 0);
    }

    #[test]
    fn searchable_keeps_selected_and_held_sources_but_not_pruned_sources() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(crate::storage::CURRENT_SCHEMA).unwrap();
        db.execute_batch(r#"
            INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/','','p','m','now');
            INSERT INTO node(id,kind,created_at) VALUES('summary','summary','now'),('source','user','now'),('released','user','now'),('old-summary','summary','now');
            INSERT INTO thread_path VALUES('t',0,'summary'),('t',1,'old-summary');
            INSERT INTO replacement(id,output_node_id,input_key,format_version,prompt_version,state,created_at) VALUES ('kept','summary','kept','f','p','completed','now'),('old','old-summary','old','f','p','pruned','now');
            INSERT INTO thread_replacement(thread_id,replacement_id) VALUES('t','kept'),('t','old');
            INSERT INTO replacement_source(replacement_id,ordinal,source_node_id,source_revision) VALUES ('kept',0,'source',0),('old',0,'released',0);
        "#).unwrap();
        assert!(searchable(&db, "summary").unwrap());
        assert!(searchable(&db, "source").unwrap());
        assert!(!searchable(&db, "released").unwrap());
    }
}
