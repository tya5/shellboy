//! Opt-in real-TUI preview fixture. Only a new marked synthetic directory is accepted.
//! An external loopback connection releases the gated preview RPCs.
use clap::Parser;
use serde_json::json;
use shellboy::{
    app::DataOwner,
    cli::Cli,
    control::Control,
    history::append_node,
    ipc::{Invocation, LocalServer},
    protocol::Command,
    tui_client,
    tui_terminal::TerminalSession,
};
use std::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;
#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let config = cli.config.ok_or("fixture requires explicit --config")?;
    let root = config.parent().ok_or("missing fixture root")?.to_path_buf();
    let data = cli.data_dir.ok_or("fixture requires explicit --data-dir")?;
    if cli.command.is_some()
        || data != root.join("data")
        || data.exists()
        || std::fs::read_to_string(root.join(".preview-fixture"))? != "synthetic-preview-v1\n"
    {
        return Err("only a fresh marked synthetic fixture is accepted".into());
    }
    let settings = shellboy::config::Config::parse(&std::fs::read_to_string(&config)?)?;
    if settings.ui.copy_backend != shellboy::config::CopyBackend::Osc52
        || settings.connections.values().any(|c| {
            let Some(c) = c.http() else { return true };
            !c.base_url.starts_with("http://127.0.0.1:")
                || c.api_key_env.is_some()
                || !c.headers.is_empty()
        })
    {
        return Err("fixture requires OSC52 and unauthenticated loopback configuration".into());
    }
    let owner = DataOwner::start(Some(config), Some(data), root.clone()).await?;
    owner.db.call(|db| {
        let tx=db.transaction()?;
        let now="2026-10-31T00:00:00Z";
        tx.execute_batch("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at)VALUES('preview-thread','Gated preview','/','/fixture/AGENTS.md','fixture','offline-fixture','2026-10-31T00:00:00Z');
          INSERT INTO run(id,thread_id,state,created_at,ended_at)VALUES('preview-run','preview-thread','completed','2026-10-31T00:00:00Z','2026-10-31T00:00:01Z');
          INSERT INTO turn(id,thread_id,run_id,state,created_at,ended_at)VALUES('preview-turn','preview-thread','preview-run','completed','2026-10-31T00:00:00Z','2026-10-31T00:00:01Z');
          INSERT INTO model_attempt(id,turn_id,kind,thread_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)VALUES('00000000-0000-4000-8000-000000000001','preview-turn','conversation','preview-thread',0,0,'fixture','offline-fixture',0,'completed','{}','2026-10-31T00:00:00Z');
          INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at)VALUES('preview-group','00000000-0000-4000-8000-000000000001','preview-turn','completed','2026-10-31T00:00:00Z');")?;
        let call=json!({"group_id":"preview-group","output":[{"type":"function_call","call_id":"preview-call","name":"shell","arguments":"{\"command\":\"printf GATED_OUTPUT_END\"}"}]});
        let result=json!({"group_id":"preview-group","item":{"type":"function_call_output","call_id":"preview-call","output":"{\"execution_id\":\"preview-execution\",\"status\":\"exited\",\"exit_code\":1,\"output_complete\":true}"}});
        append_node(&tx,"preview-thread","preview-call-node",Some("preview-turn"),"assistant_response",&call,now)?;
        append_node(&tx,"preview-thread","preview-result-node",Some("preview-turn"),"tool_result",&result,now)?;
        tx.execute("INSERT INTO output_item(attempt_id,ordinal,item_type,status,payload_json,node_id)VALUES('00000000-0000-4000-8000-000000000001',0,'function_call','completed',?1,'preview-call-node')",[json!({"call_id":"preview-call"}).to_string()])?;
        tx.execute_batch("INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state,operation_id)VALUES('preview-group','preview-call',0,'shell','{\"command\":\"printf GATED_OUTPUT_END\"}','completed','preview-execution');
          INSERT INTO tool_result(group_id,call_id,node_id,status)VALUES('preview-group','preview-call','preview-result-node','exited');
          INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,saved_sequence,exit_code,output_complete,started_at,ended_at)VALUES('preview-execution','preview-run','preview-turn','preview-execution','exited','/','{\"completion\":{\"elapsed_ms\":1}}','UTF-8','UTF-8','closed',1,1,1,strftime('%Y-%m-%dT%H:%M:%fZ','now'),strftime('%Y-%m-%dT%H:%M:%fZ','now'));")?;
        tx.execute("INSERT INTO output_chunk(execution_id,sequence,stream,stream_offset,bytes,received_at)VALUES('preview-execution',0,'stdout',0,?1,?2)",rusqlite::params![b"GATED_OUTPUT_END\n".as_slice(),now])?;
        tx.commit()?;Ok(())
    }).await?;
    let control = Control::new(&owner, root.clone());
    let settings = control.store.config.clone();
    let (rpc, mut invocations) = mpsc::channel::<Invocation>(16);
    let server = LocalServer::bind(&owner, rpc).await?;
    let (dispatch, requests) = mpsc::channel(16);
    let dispatcher = tokio::spawn(control.clone().serve(requests));
    let (input, actions) = shellboy_tui::action_channel::channel(32);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let (release, mut released) = oneshot::channel();
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = listener.local_addr()?;
    std::fs::write(root.join("preview-gate-address"), address.to_string())?;
    let gate_server = std::thread::spawn(move || {
        let _ = listener.accept();
        let _ = release.send(());
    });
    let relay = tokio::spawn(async move {
        let mut pending = Some(Vec::<Invocation>::new());
        let mut observations = 0;
        loop {
            tokio::select! {
                _ = &mut released, if pending.is_some() => {
                    for invocation in pending.take().unwrap() {
                        if !invocation.disconnected.is_cancelled() && dispatch.send(invocation).await.is_err() {
                            return Ok::<_, std::io::Error>(());
                        }
                    }
                }
                invocation = invocations.recv() => {
                    let Some(invocation) = invocation else { break };
                    // HistoryWindow observation uses a separate inspection connection;
                    // a stalled writer cannot hold this read.
                    if matches!(&invocation.request.command, Command::HistoryWindow(args)
                        if args.thread_id == "preview-thread" && args.include_observation
                            && !args.items && args.observe_node_ids.len() == 1)
                    {
                        observations += 1;
                        std::fs::write(root.join("preview-read-requests"), observations.to_string())?;
                        if let Some(held) = &mut pending {
                            if held.len() == 2 {
                                return Err(std::io::Error::other("too many gated preview reads"));
                            }
                            held.push(invocation);
                            continue;
                        }
                    }
                    if dispatch.send(invocation).await.is_err() { break; }
                }
            }
        }
        Ok(())
    });
    let loaded = shellboy::config::LoadedConfig {
        config: owner.loaded.config.clone(),
        config_path: owner.loaded.config_path.clone(),
        data_dir: owner.loaded.data_dir.clone(),
    };
    let welcome = shellboy::serve::attach_or_start(&loaded, &CancellationToken::new())
        .await?
        .ok_or("fixture attachment cancelled")?;
    if welcome.instance_id != owner.instance_id {
        return Err("fixture attached to another owner".into());
    }
    let bridge = tokio::spawn(tui_client::run_attached(
        loaded,
        welcome,
        std::env::current_dir()?,
        actions,
        updates,
    ));
    let result = TerminalSession::enter()
        .and_then(|mut session| session.run(&settings, input, incoming, None));
    let _ = TcpStream::connect(address);
    gate_server.join().map_err(|_| "gate thread panicked")?;
    let joined = bridge.await;
    let core = control.shutdown().await;
    let transport = server.shutdown().await;
    relay.await??;
    dispatcher.await?;
    let database = owner.shutdown().await;
    joined??;
    core.and(transport).and(database)?;
    result?;
    Ok(())
}
