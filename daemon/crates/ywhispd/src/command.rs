use crate::cli::CommandConfig;
use crate::config::{AppConfig, CommandAction, VoiceCommand};
use crate::input::PointerController;
use anyhow::{anyhow, Context};
use std::sync::{Arc, Mutex};
use tokio::process::Command;
use tokio::time::{timeout, Duration};
use tracing::info;

const ACTION_TIMEOUT: Duration = Duration::from_secs(5);

pub struct CommandRunner {
    config: CommandConfig,
    commands: Vec<VoiceCommand>,
}

#[derive(Debug, Clone)]
pub struct CommandOutcome {
    pub phrase: String,
    pub action: String,
    pub dry_run: bool,
}

#[derive(Debug)]
pub enum CommandExecution {
    Succeeded(CommandOutcome),
    Failed {
        outcome: CommandOutcome,
        message: String,
    },
    NotMatched,
}

impl CommandRunner {
    #[must_use]
    pub fn new(config: CommandConfig, app_config: AppConfig) -> Self {
        Self {
            config,
            commands: app_config.commands,
        }
    }

    pub async fn execute(
        &self,
        pointer: &Arc<Mutex<PointerController>>,
        phrase: &str,
    ) -> CommandExecution {
        let normalized = normalize_phrase(phrase);
        let Some(command) = self
            .commands
            .iter()
            .find(|command| normalize_phrase(&command.phrase) == normalized)
        else {
            return CommandExecution::NotMatched;
        };

        let action = action_name(&command.action).to_string();
        let outcome = CommandOutcome {
            phrase: command.phrase.clone(),
            action,
            dry_run: self.config.dry_run,
        };
        if self.config.dry_run {
            info!(
                phrase = command.phrase,
                action = outcome.action,
                "dry-run command execution"
            );
            return CommandExecution::Succeeded(outcome);
        }

        match run_action(pointer, &command.action).await {
            Ok(()) => CommandExecution::Succeeded(outcome),
            Err(error) => CommandExecution::Failed {
                outcome,
                message: error.to_string(),
            },
        }
    }
}

async fn run_action(
    pointer: &Arc<Mutex<PointerController>>,
    action: &CommandAction,
) -> anyhow::Result<()> {
    match action {
        CommandAction::Launch { desktop_id } => {
            let status = timeout(
                ACTION_TIMEOUT,
                Command::new("gio").arg("launch").arg(desktop_id).status(),
            )
            .await
            .context("gio launch timed out")?
            .context("failed to run gio launch")?;
            if !status.success() {
                anyhow::bail!("gio launch failed with status {status}");
            }
        }
        CommandAction::Shortcut { keys } => {
            let mut pointer = pointer
                .lock()
                .map_err(|_| anyhow!("pointer controller lock poisoned"))?;
            pointer.shortcut(keys)?;
        }
        CommandAction::Dbus {
            destination,
            path,
            interface,
            method,
        } => {
            let connection = zbus::Connection::session()
                .await
                .context("failed to connect to session bus")?;
            timeout(
                ACTION_TIMEOUT,
                connection.call_method(
                    Some(destination.as_str()),
                    path.as_str(),
                    Some(interface.as_str()),
                    method.as_str(),
                    &(),
                ),
            )
            .await
            .context("D-Bus command timed out")?
            .with_context(|| format!("failed to call {interface}.{method}"))?;
        }
        CommandAction::Spawn { command, args } => {
            let status = timeout(ACTION_TIMEOUT, Command::new(command).args(args).status())
                .await
                .with_context(|| format!("{command} timed out"))?
                .with_context(|| format!("failed to run {command}"))?;
            if !status.success() {
                anyhow::bail!("{command} failed with status {status}");
            }
        }
    }
    Ok(())
}

fn action_name(action: &CommandAction) -> &'static str {
    match action {
        CommandAction::Launch { .. } => "launch",
        CommandAction::Shortcut { .. } => "shortcut",
        CommandAction::Dbus { .. } => "dbus",
        CommandAction::Spawn { .. } => "spawn",
    }
}

fn normalize_phrase(phrase: &str) -> String {
    phrase
        .trim()
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{normalize_phrase, CommandRunner};
    use crate::cli::CommandConfig;
    use crate::config::{AppConfig, CommandAction, VoiceCommand};
    use crate::input::PointerController;
    use std::sync::{Arc, Mutex};

    #[test]
    fn normalizes_spaces() {
        assert_eq!(normalize_phrase(" ブラウザ を 開く "), "ブラウザを開く");
    }

    #[tokio::test]
    async fn dry_run_matches_phrase() {
        let runner = CommandRunner::new(
            CommandConfig {
                config_path: None,
                dry_run: true,
            },
            AppConfig {
                commands: vec![VoiceCommand {
                    phrase: "このタブを閉じる".to_string(),
                    action: CommandAction::Shortcut {
                        keys: vec!["ctrl".to_string(), "w".to_string()],
                    },
                }],
            },
        );
        let pointer = Arc::new(Mutex::new(PointerController::new()));

        let outcome = runner.execute(&pointer, " このタブ を 閉じる ").await;

        let super::CommandExecution::Succeeded(outcome) = outcome else {
            panic!("command should match");
        };

        assert_eq!(outcome.action, "shortcut");
        assert!(outcome.dry_run);
    }

    #[tokio::test]
    async fn failure_keeps_matched_outcome() {
        let runner = CommandRunner::new(
            CommandConfig {
                config_path: None,
                dry_run: false,
            },
            AppConfig {
                commands: vec![VoiceCommand {
                    phrase: "壊れたコマンド".to_string(),
                    action: CommandAction::Spawn {
                        command: "/definitely/missing/ywhisp-command".to_string(),
                        args: Vec::new(),
                    },
                }],
            },
        );
        let pointer = Arc::new(Mutex::new(PointerController::new()));

        let outcome = runner.execute(&pointer, "壊れたコマンド").await;

        let super::CommandExecution::Failed { outcome, message } = outcome else {
            panic!("command should fail after matching");
        };
        assert_eq!(outcome.phrase, "壊れたコマンド");
        assert_eq!(outcome.action, "spawn");
        assert!(message.contains("failed to run"));
    }
}
