use clap::FromArgMatches;
use shellboy::{
    cli::{
        CLI_CONTRACT_VERSION, Cli, CliCommand, DiagnosticFamily, ProtocolCommand,
        command_with_stability,
    },
    config::{PathEnvironment, resolve_cli_data_dir},
    ipc,
    protocol::{ApiError, ErrorCode, Origin, Response},
};
use shellboy_tui::ui_action::UiAction;
use std::{io::IsTerminal, path::Path, process::ExitCode};

fn print_error(error: ApiError, operation: Option<String>) -> ExitCode {
    let operation = operation.filter(|id| !id.trim().is_empty()).or_else(|| {
        error
            .details
            .as_ref()?
            .get("operation_id")?
            .as_str()
            .filter(|id| !id.trim().is_empty())
            .map(str::to_owned)
    });
    // Before handshake an owner operation may not exist. The CLI contract
    // allows omitting its ID; owner wire responses still require a real ID.
    let known_operation = operation.is_some();
    let response = Response::<serde_json::Value>::failure(operation.unwrap_or_default(), error);
    let mut value = serde_json::to_value(response).expect("error JSON");
    if !known_operation {
        value
            .as_object_mut()
            .expect("error object")
            .remove("operation_id");
    }
    println!("{}", serde_json::to_string(&value).expect("error JSON"));
    ExitCode::FAILURE
}
fn cli_parse_error(error: &clap::Error, words: &[String]) -> ApiError {
    use clap::error::{ContextKind, ContextValue};
    use std::collections::BTreeSet;
    fn names(command: &clap::Command, output: &mut BTreeSet<String>) {
        for arg in command.get_arguments() {
            if let Some(long) = arg.get_long() {
                output.insert(format!("--{long}"));
            }
            if let Some(short) = arg.get_short() {
                output.insert(format!("-{short}"));
            }
        }
        for child in command.get_subcommands() {
            names(child, output);
        }
    }
    let mut known = BTreeSet::new();
    names(&command_with_stability(), &mut known);
    let candidates: Vec<&str> = match error.get(ContextKind::InvalidArg) {
        Some(ContextValue::String(value)) => vec![value.as_str()],
        Some(ContextValue::Strings(values)) => values.iter().map(String::as_str).collect(),
        _ => Vec::new(),
    };
    let arguments: BTreeSet<&str> = candidates
        .iter()
        .filter_map(|value| value.split_whitespace().next())
        .filter(|name| known.contains(*name))
        .collect();
    // Value-parser errors do not always carry command-specific usage. Fall
    // back to the declared root command, never to a message containing input.
    let usage = error
        .get(ContextKind::Usage)
        .map(ToString::to_string)
        .or_else(|| Some(command_with_stability().render_usage().to_string()));
    let kind = format!("{:?}", error.kind());
    let scheduled =
        shellboy::cli::scheduled_command_argument_error(command_with_stability(), error, words);
    let hint = match &usage {
        Some(usage) => format!("{usage}\nUse shellboy <command> --help for available arguments"),
        None => "Run shellboy --help or shellboy <command> --help for syntax".into(),
    };
    ApiError::new(
        ErrorCode::InvalidArgument,
        scheduled.unwrap_or_else(|| format!("Invalid command line ({kind})")),
    )
    .hint(hint)
    .details(serde_json::json!({"parser_kind":kind,"arguments":arguments,"usage":usage}))
}

fn main() -> ExitCode {
    let mut argv = std::env::args_os().skip(1);
    if argv.next().as_deref() == Some(std::ffi::OsStr::new(shellboy::control::FILE_READ_CHILD_ARG))
        && argv.next().is_none()
    {
        return shellboy::control::run_file_read_child();
    }
    let cli = match command_with_stability()
        .try_get_matches()
        .and_then(|matches| Cli::from_arg_matches(&matches))
    {
        Ok(cli) => cli,
        Err(error)
            if matches!(
                error.kind(),
                clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion
            ) =>
        {
            let _ = error.print();
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            let words: Vec<_> = std::env::args_os()
                .skip(1)
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect();
            return cli_argument_error(
                cli_parse_error(&error, &words),
                DiagnosticFamily::rejected(command_with_stability(), &words),
            );
        }
    };
    if let Some(required) = cli.require_cli_contract
        && required != CLI_CONTRACT_VERSION
    {
        return cli_argument_error(
            ApiError::new(
                ErrorCode::InvalidArgument,
                format!("CLI contract mismatch: required {required}, this executable supports {CLI_CONTRACT_VERSION}"),
            )
            .details(serde_json::json!({
                "required_cli_contract": required,
                "current_cli_contract": CLI_CONTRACT_VERSION,
                "request_may_have_been_applied": false,
            })),
            DiagnosticFamily::parsed(cli.command.as_ref()),
        );
    }
    if matches!(
        cli.command,
        Some(CliCommand::Protocol {
            command: ProtocolCommand::CliContract
        })
    ) {
        println!("{CLI_CONTRACT_VERSION}");
        return ExitCode::SUCCESS;
    }
    if matches!(cli.command, Some(CliCommand::Serve(_)))
        && cli
            .data_dir
            .as_ref()
            .is_none_or(|p| p.as_os_str().is_empty())
    {
        return shellboy::serve::startup_error(ApiError::new(
            ErrorCode::InvalidArgument,
            "serve requires an explicit --data-dir DIR",
        ));
    }
    if matches!(cli.command, Some(CliCommand::Shutdown))
        && cli
            .data_dir
            .as_ref()
            .is_none_or(|p| p.as_os_str().is_empty())
    {
        return print_error(
            ApiError::new(
                ErrorCode::InvalidArgument,
                "shutdown requires an explicit --data-dir DIR",
            ),
            cli.operation_id,
        );
    }
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(value) => value,
        Err(_) => {
            if matches!(&cli.command, Some(CliCommand::Serve(_))) {
                return shellboy::serve::startup_error(ApiError::new(
                    ErrorCode::IoFailed,
                    "Cannot start async runtime",
                ));
            }
            if matches!(&cli.command, Some(CliCommand::Exec(_))) {
                return emit_exec(shellboy::exec_client::Outcome {
                    code: 6,
                    result: None,
                    diagnostics: serde_json::json!({"command":"exec","status":"client_error","message":"Cannot start async runtime"}),
                });
            }
            return print_error(
                ApiError::new(ErrorCode::IoFailed, "Cannot start async runtime"),
                cli.operation_id,
            );
        }
    };
    let cwd = if cli.command.is_none() || matches!(cli.command, Some(CliCommand::Serve(_))) {
        std::path::PathBuf::new()
    } else {
        match std::env::current_dir() {
            Ok(value) => value,
            Err(_) => {
                if matches!(&cli.command, Some(CliCommand::Exec(_))) {
                    return emit_exec(shellboy::exec_client::Outcome::input(
                        "Cannot determine startup cwd",
                    ));
                }
                return print_error(
                    ApiError::new(ErrorCode::IoFailed, "Cannot determine startup cwd"),
                    cli.operation_id,
                );
            }
        }
    };
    let mut cli = cli;
    match cli.command.take() {
        Some(CliCommand::Serve(options)) => {
            let Some(data) = cli.data_dir else {
                return shellboy::serve::startup_error(ApiError::new(
                    ErrorCode::InvalidArgument,
                    "serve requires an explicit --data-dir DIR",
                ));
            };
            match runtime.block_on(shellboy::serve::run(cli.config, data, options)) {
                Ok(true) => ExitCode::SUCCESS,
                Ok(false) => ExitCode::FAILURE,
                Err(error) => shellboy::serve::startup_error(error),
            }
        }
        Some(CliCommand::Handler {
            command: shellboy::cli::HandlerCommand::Connect,
        }) => {
            if cli.data_dir.is_some() || cli.config.is_some() || cli.operation_id.is_some() {
                return print_error(
                    ApiError::new(
                        ErrorCode::InvalidArgument,
                        "handler connect selects its owner from the launch environment and reads operation IDs from stdin",
                    ),
                    None,
                );
            }
            match runtime.block_on(ipc::relay_handler_stdio()) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("{}", error.message);
                    ExitCode::FAILURE
                }
            }
        }
        Some(CliCommand::Shutdown) => {
            let data = match resolve_cli_data_dir(
                cli.data_dir.as_deref(),
                &PathEnvironment::current(),
                &cwd,
            ) {
                Ok(data) => data,
                Err(_) => {
                    return print_error(
                        ApiError::new(
                            ErrorCode::InvalidArgument,
                            "Cannot resolve shutdown data directory",
                        ),
                        cli.operation_id,
                    );
                }
            };
            match runtime.block_on(ipc::shutdown_owner(&data, cli.operation_id.clone())) {
                Ok(response) => match serde_json::to_value(response) {
                    Ok(value) => standalone_response(value),
                    Err(_) => print_error(
                        ApiError::new(ErrorCode::IoFailed, "Cannot encode shutdown response"),
                        cli.operation_id,
                    ),
                },
                Err(error) => print_error(error, cli.operation_id),
            }
        }
        Some(CliCommand::Exec(options)) => {
            let data = match resolve_cli_data_dir(
                cli.data_dir.as_deref(),
                &PathEnvironment::current(),
                &cwd,
            ) {
                Ok(data) => data,
                Err(_) => {
                    return emit_exec(shellboy::exec_client::Outcome::input(
                        "Cannot resolve owner data directory",
                    ));
                }
            };
            emit_exec(runtime.block_on(shellboy::exec_client::execute(
                options,
                &data,
                &cwd,
                origin(&data),
            )))
        }
        Some(CliCommand::Chat(mut options)) => {
            let data = match resolve_cli_data_dir(
                cli.data_dir.as_deref(),
                &PathEnvironment::current(),
                &cwd,
            ) {
                Ok(data) => data,
                Err(_) => {
                    eprintln!("Cannot resolve owner data directory");
                    return ExitCode::from(2);
                }
            };
            let (signal, interrupts) = tokio::sync::mpsc::channel(4);
            let stdin_is_tty = std::io::stdin().is_terminal();
            let origin = origin(&data);
            if let Err(error) = runtime.block_on(shellboy::cli::resolve_conversation_ids(
                &data,
                origin.as_ref(),
                &mut options.thread_id,
                &mut options.create.parent_thread_id,
            )) {
                return print_error(error, None);
            }
            let result = runtime.block_on(async {
                let relay = tokio::spawn(async move {
                    while tokio::signal::ctrl_c().await.is_ok() {
                        if signal.send(()).await.is_err() {
                            break;
                        }
                    }
                });
                let mut stdout = std::io::stdout();
                let result = shellboy::chat_client::run(
                    options,
                    &data,
                    &cwd,
                    origin,
                    tokio::io::BufReader::new(tokio::io::stdin()),
                    &mut stdout,
                    shellboy::chat_client::ChatEnv {
                        stdin_is_tty,
                        interrupts,
                    },
                )
                .await;
                relay.abort();
                result
            });
            // A blocking stdin read cannot be cancelled; do not wait for it.
            let code = match result {
                Ok(code) => code,
                Err(error) => {
                    eprintln!("shellboy chat: {}", error.message);
                    error.code
                }
            };
            runtime.shutdown_background();
            ExitCode::from(code)
        }
        Some(CliCommand::Config {
            command: shellboy::cli::ConfigCliCommand::Setup(command),
        }) => {
            match runtime.block_on(shellboy::config_setup::execute(
                command,
                cli.config,
                cli.data_dir,
                &cwd,
            )) {
                Ok(result) => standalone_response(
                    serde_json::json!({"protocol_version":shellboy::protocol::PROTOCOL_VERSION,"ok":true,"result":result}),
                ),
                Err(error) => print_error(error, None),
            }
        }
        Some(CliCommand::Storage {
            command: shellboy::cli::StorageCommand::Check,
        }) => {
            let result = shellboy::storage::manual_check(
                cli.config.as_deref(),
                cli.data_dir.as_deref(),
                &cwd,
            );
            match result {
                Ok(()) => standalone_response(
                    serde_json::json!({"protocol_version":shellboy::protocol::PROTOCOL_VERSION,"ok":true,"result":{"quick_check":"ok","foreign_key_check":"ok"}}),
                ),
                Err(error) => print_error(error, None),
            }
        }
        Some(CliCommand::Storage {
            command: shellboy::cli::StorageCommand::Vacuum(options),
        }) => {
            let result = shellboy::storage::vacuum(
                cli.config.as_deref(),
                cli.data_dir.as_deref(),
                &cwd,
                options.dry_run,
            );
            match result {
                Ok(result) => standalone_response(
                    serde_json::json!({"protocol_version":shellboy::protocol::PROTOCOL_VERSION,"ok":true,"result":result}),
                ),
                Err(error) => print_error(error, None),
            }
        }
        Some(CliCommand::Storage {
            command:
                shellboy::cli::StorageCommand::Clear(shellboy::cli::ScratchClearOptions {
                    logs: true,
                    ..
                }),
        }) => {
            match shellboy::storage::clear_rotated_logs(
                cli.config.as_deref(),
                cli.data_dir.as_deref(),
                &cwd,
            ) {
                Ok(result) => standalone_response(
                    serde_json::json!({"protocol_version":shellboy::protocol::PROTOCOL_VERSION,"ok":true,"result":result}),
                ),
                Err(error) => print_error(error, None),
            }
        }
        Some(CliCommand::Storage {
            command: shellboy::cli::StorageCommand::Clear(options),
        }) => match match options.group.expect("clear requires a selector") {
            shellboy::cli::StorageClearTarget::EndpointTemps => {
                if options.file.is_some() || options.confirm_no_install {
                    Err(ApiError::new(
                        ErrorCode::InvalidArgument,
                        "Endpoint temp cleanup accepts neither --file nor --confirm-no-install",
                    ))
                } else {
                    shellboy::storage::clear_endpoint_temps(
                        cli.config.as_deref(),
                        cli.data_dir.as_deref(),
                        &cwd,
                    )
                }
            }
            shellboy::cli::StorageClearTarget::Scratch(group) => shellboy::storage::clear_scratch(
                cli.data_dir.as_deref(),
                cli.config.as_deref(),
                &cwd,
                group,
                options.file.as_deref(),
                options.confirm_no_install,
            ),
        } {
            Ok(result) => standalone_response(
                serde_json::json!({"protocol_version":shellboy::protocol::PROTOCOL_VERSION,"ok":true,"result":result}),
            ),
            Err(error) => print_error(error, None),
        },
        Some(CliCommand::Protocol {
            command: ProtocolCommand::Schema,
        }) => {
            println!("{}", shellboy::protocol::schema_json());
            ExitCode::SUCCESS
        }
        Some(CliCommand::Docs {
            command:
                shellboy::docs::DocsCommand::Index {
                    sources,
                    all,
                    dry_run,
                },
        }) => standalone_response(runtime.block_on(shellboy::docs::index(
            sources,
            all,
            dry_run,
            cli.config,
            cli.data_dir,
            &cwd,
        ))),
        Some(CliCommand::Docs {
            command: shellboy::docs::DocsCommand::Read(command),
        }) => {
            let data =
                resolve_cli_data_dir(cli.data_dir.as_deref(), &PathEnvironment::current(), &cwd)
                    .map_err(|error| ApiError::new(ErrorCode::ConfigInvalid, error.to_string()));
            let caller = data.as_ref().ok().and_then(|data| origin(data));
            standalone_response(
                runtime.block_on(shellboy::docs::read_from_owner(command, data, caller)),
            )
        }
        Some(CliCommand::Startup(options)) => standalone_response(runtime.block_on(
            shellboy::startup::execute(options, cli.config, cli.data_dir, &cwd),
        )),
        Some(CliCommand::Thread {
            command: shellboy::cli::ThreadCommand::Export(options),
        }) => {
            match runtime.block_on(async {
                let data_dir = resolve_cli_data_dir(
                    cli.data_dir.as_deref(),
                    &PathEnvironment::current(),
                    &cwd,
                )
                .map_err(|error| ApiError::new(ErrorCode::ConfigInvalid, error.to_string()))?;
                shellboy::thread_export::execute(options, &data_dir, origin(&data_dir)).await
            }) {
                Ok(result) => standalone_response(
                    serde_json::json!({"protocol_version":shellboy::protocol::PROTOCOL_VERSION,"ok":true,"result":result}),
                ),
                Err(error) => print_error(error, None),
            }
        }
        Some(CliCommand::Thread {
            command: shellboy::cli::ThreadCommand::Request(options),
        }) => standalone_response(runtime.block_on(shellboy::request_inspect::execute(
            options,
            cli.config,
            cli.data_dir,
            &cwd,
        ))),
        Some(CliCommand::Rag(options)) => standalone_response(runtime.block_on(
            shellboy::rag::execute(options, cli.config, cli.data_dir, &cwd),
        )),
        command @ Some(_) => {
            cli.command = command;
            runtime.block_on(run_owner(cli, &cwd))
        }
        None => run_tui(cli, runtime),
    }
}
fn cli_argument_error(error: ApiError, family: DiagnosticFamily) -> ExitCode {
    match family {
        DiagnosticFamily::Serve => shellboy::serve::startup_error(error),
        DiagnosticFamily::Exec => {
            let mut outcome = shellboy::exec_client::Outcome::input(&error.message);
            outcome.diagnostics["error"] =
                serde_json::to_value(error).expect("argument error JSON");
            emit_exec(outcome)
        }
        DiagnosticFamily::Json => print_error(error, None),
    }
}

fn emit_exec(outcome: shellboy::exec_client::Outcome) -> ExitCode {
    use std::io::Write;
    let mut code = outcome.code;
    let mut diagnostics = outcome.diagnostics;
    if let Some(value) = outcome.result {
        let body = format!("{}\n", value.trim());
        if std::io::stdout().lock().write_all(body.as_bytes()).is_err() {
            code = 6;
            diagnostics["status"] = serde_json::json!("output_error");
            diagnostics["message"] = serde_json::json!("Cannot write validated result to stdout");
        }
    }
    let _ = writeln!(std::io::stderr().lock(), "{diagnostics}");
    ExitCode::from(code)
}
fn standalone_response(response: serde_json::Value) -> ExitCode {
    println!(
        "{}",
        serde_json::to_string(&response).expect("local response JSON")
    );
    if response["ok"].as_bool() == Some(true) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
async fn stream_layer(
    data_dir: &Path,
    mut args: shellboy::protocol::LayerReadArgs,
    operation_id: Option<String>,
    origin: Option<Origin>,
) -> Result<Response<serde_json::Value>, ApiError> {
    use shellboy::protocol::{Command, LayerReadResult};
    use std::io::Write;
    let endpoint = ipc::ReadEndpoint::select(data_dir).await?;
    let mut facts = None;
    loop {
        let reply = endpoint
            .call(
                Command::LayerRead(args.clone()),
                operation_id.clone(),
                origin.clone(),
            )
            .await?;
        let page = serde_json::from_value::<LayerReadResult>(reply.result.ok_or_else(|| {
            reply.error.unwrap_or_else(|| {
                ApiError::new(
                    ErrorCode::InvalidState,
                    "Owner did not return an instruction layer page",
                )
            })
        })?)
        .map_err(|_| ApiError::new(ErrorCode::InvalidState, "Invalid instruction layer page"))?;
        let expected_offset = args.cursor.as_ref().map_or(0, |cursor| cursor.offset);
        let end = expected_offset.checked_add(page.text.len());
        if page.offset != expected_offset
            || facts
                .as_ref()
                .is_some_and(|(bytes, hash)| page.bytes != *bytes || page.hash != *hash)
            || !end.is_some_and(|end| match &page.next_cursor {
                Some(next) => {
                    end < page.bytes
                        && next.offset == end
                        && next.offset > page.offset
                        && next.hash == page.hash
                }
                None => end == page.bytes,
            })
        {
            return Err(ApiError::new(
                ErrorCode::InvalidState,
                "Inconsistent instruction layer page; restart the read",
            ));
        }
        let mut stdout = std::io::stdout().lock();
        stdout
            .write_all(page.text.as_bytes())
            .and_then(|_| stdout.flush())
            .map_err(|error| {
                ApiError::new(
                    ErrorCode::IoFailed,
                    format!("Cannot write instruction layer: {error}"),
                )
            })?;
        let Some(next) = page.next_cursor else {
            return Ok(Response::success(
                reply.operation_id,
                serde_json::Value::Null,
            ));
        };
        facts = Some((page.bytes, page.hash));
        args.cursor = Some(next);
    }
}

async fn run_owner(cli: Cli, cwd: &Path) -> ExitCode {
    let layer_read = matches!(
        cli.command,
        Some(CliCommand::Layer {
            command: shellboy::cli::LayerCommand::Read(_)
        })
    );
    let settings = matches!(
        cli.command,
        Some(
            CliCommand::Config { .. }
                | CliCommand::Credentials { .. }
                | CliCommand::Connection { .. }
        )
    );
    let result = async {
        let data_dir =
            resolve_cli_data_dir(cli.data_dir.as_deref(), &PathEnvironment::current(), cwd)
                .map_err(|e| ApiError::new(ErrorCode::ConfigInvalid, e.to_string()))?;
        let result = async {
            let caller_origin = origin(&data_dir);
            if let Some(CliCommand::Message {
                command: shellboy::cli::MessageCommand::Send(options),
            }) = &cli.command
                && (options.stdin_json || !options.attach_file.is_empty())
            {
                return shellboy::cli::send_with_attachments(
                    options.clone(),
                    &data_dir,
                    caller_origin.as_ref(),
                    cli.operation_id.clone(),
                )
                .await;
            }
            if let Some(CliCommand::File {
                command: shellboy::cli::FileCommand::Read(options),
            }) = &cli.command
                && let Some(thread_id) = options.thread_id
            {
                use shellboy::protocol::{Command, ThreadGetArgs};
                let endpoint = ipc::ReadEndpoint::select(&data_dir).await?;
                let reply = endpoint
                    .call(
                        Command::ThreadGet(ThreadGetArgs {
                            thread_id: Some(thread_id.to_string()),
                            display: false,
                        }),
                        None,
                        caller_origin.clone(),
                    )
                    .await?;
                if !reply.ok {
                    return Ok(reply);
                }
                let thread = reply.result.ok_or_else(|| {
                    ApiError::new(ErrorCode::InvalidState, "Missing Thread details")
                })?;
                let id = thread_id.to_string();
                if thread["thread_id"].as_str() != Some(id.as_str())
                    || !thread["archived_at"].is_null()
                {
                    return Err(ApiError::new(
                        ErrorCode::ThreadNotFound,
                        "File read requires the exact live Thread",
                    ));
                }
                let cwd = thread["cwd"].as_str().map(Path::new);
                let args = options.args(cwd)?;
                return endpoint
                    .call(
                        Command::FileRead(args),
                        cli.operation_id.clone(),
                        caller_origin,
                    )
                    .await;
            }
            let command = cli
                .clone()
                .into_command(cwd)
                .await?
                .ok_or_else(|| ApiError::new(ErrorCode::InvalidArgument, "Missing command"))?;
            let include_pending_duties =
                matches!(command, shellboy::protocol::Command::MessageReply(_));
            let resolved = shellboy::cli::resolve_id_arguments(command, |kind, prefix| {
                shellboy::cli::resolve_owner_prefix(
                    &data_dir,
                    caller_origin.as_ref(),
                    kind,
                    prefix,
                    include_pending_duties,
                )
            })
            .await?;
            match resolved {
                shellboy::protocol::Command::LayerRead(args) => {
                    stream_layer(&data_dir, args, cli.operation_id.clone(), caller_origin).await
                }
                shellboy::protocol::Command::Wait(args) => {
                    ipc::call_cli_wait(&data_dir, args, cli.operation_id.clone(), caller_origin)
                        .await
                }
                other => ipc::call(&data_dir, other, cli.operation_id.clone(), caller_origin).await,
            }
        }
        .await;
        if let Err(mut error) = result {
            if matches!(cli.command, Some(CliCommand::Status(_)))
                && error.code == ErrorCode::AppNotRunning
                && let Some(stage) = shellboy::app::startup_stage::read(&data_dir).await
            {
                error.details = Some(serde_json::json!({"last_startup_stage": stage}));
            }
            Err(error)
        } else {
            result
        }
    }
    .await;
    if layer_read {
        return match result {
            Ok(_) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!(
                    "{}",
                    serde_json::to_string(&error).expect("layer read error JSON")
                );
                ExitCode::FAILURE
            }
        };
    }
    match result {
        Ok(response) => {
            let code = if response.ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            };
            println!(
                "{}",
                serde_json::to_string(&response).expect("response JSON")
            );
            code
        }
        // No standalone edit path: without an owner there is no receipt or record.
        Err(error) if settings && error.code == ErrorCode::AppNotRunning => print_error(
            error.hint("config get, config set, config adopt, credentials and connection test need a running owner of this --data-dir, and nothing was changed. Start it, or edit the files by hand and run shellboy config check"),
            cli.operation_id,
        ),
        Err(error) => print_error(error, cli.operation_id),
    }
}
fn run_tui(cli: Cli, runtime: tokio::runtime::Runtime) -> ExitCode {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        let count = std::env::args_os().skip(1).count();
        let received = if count == 0 {
            "none".into()
        } else {
            count.to_string()
        };
        return print_error(
            ApiError::new(
                ErrorCode::InvalidState,
                format!("No subcommand was given, and the TUI needs an interactive terminal. Arguments received: {received}"),
            )
            .hint("Use a subcommand to connect to an already running owner"),
            None,
        );
    }
    let termination = match shellboy::tui_termination::Termination::install(runtime.handle()) {
        Ok(termination) => termination,
        Err(error) => {
            eprintln!("Cannot observe OS termination: {error}");
            return ExitCode::FAILURE;
        }
    };
    let mut session = match shellboy::tui_terminal::TerminalSession::enter() {
        Ok(session) => session,
        Err(error) => {
            eprintln!("Terminal error: {error}");
            return ExitCode::FAILURE;
        }
    };
    let cancel = tokio_util::sync::CancellationToken::new();
    let (progress, stages) =
        tokio::sync::watch::channel(shellboy::shared::startup::StartupProgress {
            stage: shellboy::shared::startup::StartupStage::Configuration,
            ..Default::default()
        });
    let (send, pending) = std::sync::mpsc::sync_channel(1);
    let token = cancel.clone();
    let startup_started = std::time::Instant::now();
    let initializer = runtime.spawn(async move {
        let result = async {
            let configuration = tokio::task::spawn_blocking(move || {
                let cwd = std::env::current_dir().map_err(|error| {
                    ApiError::new(
                        ErrorCode::IoFailed,
                        format!("Cannot read startup directory: {error}"),
                    )
                })?;
                let loaded = shellboy::config::Config::load_with_overrides(
                    cli.config.as_deref(),
                    cli.data_dir.as_deref(),
                    &cwd,
                    &shellboy::config::PathEnvironment::current(),
                )
                .map_err(|error| ApiError::new(ErrorCode::InvalidArgument, error.to_string()))?;
                Ok::<_, ApiError>((cwd, loaded))
            });
            let (cwd, loaded) = tokio::select! {
                biased;
                _ = token.cancelled() => return Ok(None),
                loaded = configuration => loaded
                    .map_err(|_| ApiError::new(ErrorCode::IoFailed, "TUI configuration worker failed"))??,
            };
            progress.send_replace(shellboy::shared::startup::StartupProgress {
                stage: shellboy::shared::startup::StartupStage::Endpoint,
                language: loaded.config.ui.language,
                motion: loaded.config.ui.motion,
                ..Default::default()
            });
            shellboy::serve::attach_or_start(&loaded, &token)
                .await
                .map(|welcome| welcome.map(|welcome| (cwd, loaded, welcome)))
        }
        .await;
        let _ = send.try_send(result);
    });
    let ready = shellboy::startup::terminal::wait_with_termination(
        &mut session,
        &stages,
        &pending,
        &cancel,
        &termination,
        startup_started,
    );
    let (cwd, loaded, welcome) = match ready {
        Ok(Ok(Some(ready))) if !cancel.is_cancelled() => ready,
        Ok(Ok(_)) => {
            drop(session);
            cancel.cancel();
            let _ = runtime.block_on(initializer);
            runtime.shutdown_background();
            return ExitCode::SUCCESS;
        }
        Ok(Err(error)) => {
            drop(session);
            runtime.shutdown_background();
            return print_error(error, None);
        }
        Err(error) => {
            drop(session);
            cancel.cancel();
            let _ = runtime.block_on(initializer);
            eprintln!("{}", shellboy::startup::terminal::terminal_error(error));
            runtime.shutdown_background();
            return ExitCode::FAILURE;
        }
    };
    termination.configure_shutdown(&loaded.config);
    let config = loaded.config.clone();
    let (actions_send, actions_receive) = shellboy_tui::action_channel::channel(128);
    let (updates_send, updates_receive) = std::sync::mpsc::sync_channel(128);
    let bridge = runtime.spawn(shellboy::tui_client::run_attached(
        loaded,
        welcome,
        cwd,
        actions_receive,
        updates_send,
    ));
    let terminal_result = session.run(
        &config,
        actions_send.clone(),
        updates_receive,
        Some(&termination),
    );
    drop(session);
    if matches!(
        &terminal_result,
        Ok(shellboy_tui::terminal_session::UiExitReason::Forced)
    ) {
        eprintln!("{}", shellboy::startup::terminal::forced_exit_notice());
        std::process::exit(1);
    }
    if terminal_result.is_err() {
        let _ = actions_send.try_send(UiAction::Quit);
    }
    drop(actions_send);
    let result = runtime.block_on(bridge);
    termination.complete();
    if let Err(error) = terminal_result {
        eprintln!("{}", shellboy::startup::terminal::terminal_error(error));
        runtime.shutdown_background();
        return ExitCode::FAILURE;
    }
    let exit_code = match result {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(error)) => {
            eprintln!("{}", shellboy::startup::terminal::shutdown_error(error));
            ExitCode::FAILURE
        }
        Err(_) => {
            eprintln!("{}", shellboy::startup::terminal::runtime_adapter_failed());
            ExitCode::FAILURE
        }
    };
    runtime.shutdown_background();
    exit_code
}

fn origin(data_dir: &Path) -> Option<Origin> {
    if std::env::var_os("SHELLBOY_DATA_DIR")
        .as_deref()
        .map(Path::new)
        != Some(data_dir)
    {
        return None;
    }
    Some(Origin {
        instance_id: std::env::var("SHELLBOY_INSTANCE_ID").ok()?,
        thread_id: std::env::var("SHELLBOY_THREAD_ID").ok()?,
        run_id: std::env::var("SHELLBOY_RUN_ID").ok()?,
        turn_id: std::env::var("SHELLBOY_TURN_ID").ok()?,
        execution_id: std::env::var("SHELLBOY_EXECUTION_ID").ok()?,
        token: std::env::var("SHELLBOY_ORIGIN_TOKEN")
            .ok()
            .filter(|token| !token.is_empty())?,
    })
}
