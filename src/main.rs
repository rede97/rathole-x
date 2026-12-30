use std::ffi::OsString;
use std::process::ExitCode;

use rathole::output::{self, requests_json, Style};
use rathole::{run, Cli};
use tokio::{signal, sync::broadcast};
use tracing_subscriber::EnvFilter;

fn exit_after_parse_error(error: clap::Error, json: bool) -> ! {
    if json && error.use_stderr() {
        println!(
            "{}",
            serde_json::json!({"ok": false, "error": { "message": error.to_string().trim() }})
        );
        std::process::exit(2);
    }
    error.exit()
}

#[tokio::main]
async fn main() -> ExitCode {
    let raw_args: Vec<OsString> = std::env::args_os().collect();
    let json = requests_json(&raw_args[1..]);
    let args =
        Cli::parse_argv(raw_args).unwrap_or_else(|error| exit_after_parse_error(error, json));
    // The UAC elevation relay: the elevated child runs hidden and writes all
    // its output into a log file that the waiting parent replays.
    if let Some(path) = &args.elevated_log {
        rathole::platform::redirect_stdio_to_file(path);
    }
    if args.confirmed {
        // The elevation relay re-runs the command line in a hidden child
        // with no TTY; the parent's interactive confirmation carries over
        // through this flag (environment inheritance is not guaranteed
        // across the UAC boundary).
        std::env::set_var(rathole::CONFIRMED_ENV, "1");
    }
    let (shutdown_tx, shutdown_rx) = broadcast::channel::<bool>(1);
    tokio::spawn(async move {
        // `docker stop`, `systemctl stop` and OpenRC's supervise-daemon all
        // deliver SIGTERM; catch it in addition to ctrl-c so containers and
        // services shut down cleanly instead of waiting for the SIGKILL
        // fallback.
        #[cfg(unix)]
        let terminated = {
            use tokio::signal::unix::{signal, SignalKind};
            match signal(SignalKind::terminate()) {
                Ok(mut sigterm) => {
                    async move {
                        let _ = sigterm.recv().await;
                    }
                }
                Err(e) => panic!("Failed to listen for the SIGTERM signal: {:?}", e),
            }
        };
        #[cfg(not(unix))]
        let terminated = std::future::pending::<()>();

        tokio::select! {
            r = signal::ctrl_c() => {
                if let Err(e) = r {
                    // Something really weird happened. So just panic
                    panic!("Failed to listen for the ctrl-c signal: {:?}", e);
                }
            }
            _ = terminated => {}
        }

        if let Err(e) = shutdown_tx.send(true) {
            // shutdown signal must be catched and handle properly
            // `rx` must not be dropped
            panic!("Failed to send shutdown signal: {:?}", e);
        }
    });

    #[cfg(feature = "console")]
    {
        console_subscriber::init();

        tracing::info!("console_subscriber enabled");
    }
    #[cfg(not(feature = "console"))]
    {
        // The `service run` entry point installs its own file subscriber in
        // service_main_inner; installing the stdout subscriber here first
        // would silently shadow it (try_init fails when a global default
        // exists) and every service log line would be lost to the void.
        if !args.is_service_run() {
            // Management commands already describe their progress. Keep verbose
            // diagnostics opt-in and separate from the JSON stdout envelope.
            let foreground = matches!(args.command, Some(rathole::Commands::Run(_)));
            let level = if foreground { "info" } else { "warn" };
            let subscriber = tracing_subscriber::fmt().with_env_filter(
                EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::from(level)),
            );
            if foreground {
                subscriber.with_ansi(output::stdout_color()).init();
            } else {
                subscriber
                    .with_writer(std::io::stderr)
                    .with_ansi(output::stderr_color())
                    .init();
            }
        }
    }

    match run(args, shutdown_rx).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if !json {
                eprintln!("{}", Style::Error.stderr(format_args!("Error: {error:?}")));
            }
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_argv_detects_json_before_clap_reports_an_error() {
        assert!(requests_json(&[
            OsString::from("config"),
            OsString::from("list"),
            OsString::from("--json"),
            OsString::from("--unknown"),
        ]));
        assert!(!requests_json(&[
            OsString::from("config"),
            OsString::from("list")
        ]));
    }
}
