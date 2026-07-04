mod cli;
mod command;
mod config;
mod input;
mod mock;
mod server;
mod speech;
mod text;

use anyhow::Context;
use cli::{Command, Options};
use command::CommandRunner;
use config::AppConfig;
use input::PointerController;
use speech::Transcriber;
use std::sync::{Arc, Mutex};
use text::TextInjector;
use tracing::{info, warn};
use ywhisp_protocol::{DictationMode, PROTOCOL_VERSION};

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "ywhispd=info,tower_http=info".into()),
        )
        .init();

    if let Err(error) = run().await {
        eprintln!("ywhispd: {error:#}");
        std::process::exit(2);
    }
}

async fn run() -> anyhow::Result<()> {
    let options = Options::parse(std::env::args())?;

    match options.command {
        Command::Serve(config) => {
            let config = *config;
            let pointer = Arc::new(Mutex::new(PointerController::new()));
            let transcriber = Arc::new(Transcriber::new(config.speech.clone()));
            let text_injector = Arc::new(TextInjector::new(config.text.clone()));
            let app_config = AppConfig::load(&config.commands).await?;
            let command_runner = Arc::new(CommandRunner::new(config.commands.clone(), app_config));

            if let Some(path) = config.mock_fifo.clone() {
                let pointer = Arc::clone(&pointer);
                tokio::spawn(async move {
                    if let Err(error) = mock::run_fifo(path, pointer).await {
                        warn!(%error, "mock fifo stopped");
                    }
                });
            }

            info!(
                protocol_version = PROTOCOL_VERSION,
                default_mode = DictationMode::Draft.as_str(),
                listen = %config.listen_addr,
                static_dir = %config.static_dir.display(),
                "starting ywhispd"
            );

            server::serve(config, pointer, transcriber, text_injector, command_runner).await
        }
        Command::Mock(event) => {
            let mut pointer = PointerController::new();
            mock::apply_event(&mut pointer, &event).context("failed to apply mock event")?;
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::cli::{Command, Options};

    #[test]
    fn parses_listen_port_argument() {
        let options = Options::parse([
            "ywhispd".to_string(),
            "--dev-http".to_string(),
            "--listen-port".to_string(),
            "9444".to_string(),
        ])
        .expect("options should parse");

        let Command::Serve(config) = options.command else {
            panic!("expected serve command");
        };

        assert_eq!(config.listen_addr.port(), 9444);
    }

    #[test]
    fn rejects_missing_listen_port_argument() {
        let error = Options::parse(["ywhispd".to_string(), "--listen-port".to_string()])
            .expect_err("missing value should fail");

        assert!(error.to_string().contains("--listen-port requires a value"));
    }

    #[test]
    fn rejects_invalid_listen_port_argument() {
        let error = Options::parse([
            "ywhispd".to_string(),
            "--listen-port".to_string(),
            "not-a-port".to_string(),
        ])
        .expect_err("invalid port should fail");

        assert!(error.to_string().contains("invalid --listen-port value"));
    }

    #[test]
    fn defaults_listen_port_when_argument_is_absent() {
        let options = Options::parse(["ywhispd".to_string(), "--dev-http".to_string()])
            .expect("options should parse");

        let Command::Serve(config) = options.command else {
            panic!("expected serve command");
        };

        assert_eq!(config.listen_addr.port(), 9443);
    }
}
