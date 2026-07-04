use crate::cli::CommandConfig;
use crate::input::validate_shortcut_keys;
use anyhow::Context;
use serde::Deserialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Deserialize)]
pub struct AppConfig {
    #[serde(default = "default_commands")]
    pub commands: Vec<VoiceCommand>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct VoiceCommand {
    pub phrase: String,
    pub action: CommandAction,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CommandAction {
    Launch {
        desktop_id: String,
    },
    Shortcut {
        keys: Vec<String>,
    },
    Dbus {
        #[serde(default = "default_dbus_destination")]
        destination: String,
        #[serde(default = "default_dbus_path")]
        path: String,
        #[serde(default = "default_dbus_interface")]
        interface: String,
        method: String,
    },
    Spawn {
        command: String,
        #[serde(default)]
        args: Vec<String>,
    },
}

impl AppConfig {
    pub async fn load(config: &CommandConfig) -> anyhow::Result<Self> {
        let Some(path) = config.config_path.clone() else {
            let Some(path) = user_config_path() else {
                return Self::default().validated();
            };
            if !path.exists() {
                return Self::default().validated();
            }
            return Self::load_path(&path).await?.validated();
        };
        if !path.exists() {
            anyhow::bail!("explicit config file does not exist: {}", path.display());
        }
        Self::load_path(&path).await?.validated()
    }

    async fn load_path(path: &Path) -> anyhow::Result<Self> {
        let text = tokio::fs::read_to_string(path)
            .await
            .with_context(|| format!("failed to read config {}", path.display()))?;
        toml::from_str(&text).with_context(|| format!("failed to parse config {}", path.display()))
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            commands: default_commands(),
        }
    }
}

impl AppConfig {
    fn validated(self) -> anyhow::Result<Self> {
        let mut phrases = HashSet::new();
        for command in &self.commands {
            let normalized = normalized_phrase(&command.phrase);
            if !phrases.insert(normalized.clone()) {
                anyhow::bail!("duplicate command phrase after normalization: {normalized}");
            }
            if let CommandAction::Shortcut { keys } = &command.action {
                validate_shortcut_keys(keys)
                    .with_context(|| format!("invalid shortcut for phrase {}", command.phrase))?;
            }
        }
        Ok(self)
    }
}

pub fn user_config_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("YWHISPD_CONFIG") {
        return Some(PathBuf::from(path));
    }
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(base.join("ywhisp").join("config.toml"))
}

fn default_commands() -> Vec<VoiceCommand> {
    vec![
        VoiceCommand {
            phrase: "ブラウザを開く".to_string(),
            action: CommandAction::Launch {
                desktop_id: "firefox.desktop".to_string(),
            },
        },
        VoiceCommand {
            phrase: "このタブを閉じる".to_string(),
            action: CommandAction::Shortcut {
                keys: vec!["ctrl".to_string(), "w".to_string()],
            },
        },
        VoiceCommand {
            phrase: "このウィンドウを閉じる".to_string(),
            action: CommandAction::Dbus {
                destination: default_dbus_destination(),
                path: default_dbus_path(),
                interface: default_dbus_interface(),
                method: "CloseFocusedWindow".to_string(),
            },
        },
    ]
}

fn normalized_phrase(phrase: &str) -> String {
    phrase
        .trim()
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect()
}

fn default_dbus_destination() -> String {
    "dev.ywhisp.Shell".to_string()
}

fn default_dbus_path() -> String {
    "/dev/ywhisp/Shell".to_string()
}

fn default_dbus_interface() -> String {
    "dev.ywhisp.Shell".to_string()
}

#[cfg(test)]
mod tests {
    use super::{AppConfig, CommandAction};
    use crate::cli::CommandConfig;
    use std::path::PathBuf;

    #[test]
    fn parses_command_config() {
        let config: AppConfig = toml::from_str(
            r#"
            [[commands]]
            phrase = "このタブを閉じる"

            [commands.action]
            type = "shortcut"
            keys = ["ctrl", "w"]
            "#,
        )
        .expect("config should parse");

        assert_eq!(config.commands.len(), 1);
        assert!(matches!(
            config.commands[0].action,
            CommandAction::Shortcut { .. }
        ));
    }

    #[test]
    fn rejects_duplicate_normalized_phrases() {
        let config = AppConfig {
            commands: vec![
                super::VoiceCommand {
                    phrase: "このタブを閉じる".to_string(),
                    action: CommandAction::Shortcut {
                        keys: vec!["ctrl".to_string(), "w".to_string()],
                    },
                },
                super::VoiceCommand {
                    phrase: "この タブ を 閉じる".to_string(),
                    action: CommandAction::Shortcut {
                        keys: vec!["ctrl".to_string(), "w".to_string()],
                    },
                },
            ],
        };

        assert!(config.validated().is_err());
    }

    #[test]
    fn parses_all_action_kinds() {
        let config: AppConfig = toml::from_str(
            r#"
            [[commands]]
            phrase = "ブラウザを開く"
            [commands.action]
            type = "launch"
            desktop_id = "firefox.desktop"

            [[commands]]
            phrase = "このウィンドウを閉じる"
            [commands.action]
            type = "dbus"
            method = "CloseFocusedWindow"

            [[commands]]
            phrase = "テスト"
            [commands.action]
            type = "spawn"
            command = "true"
            args = []
            "#,
        )
        .expect("config should parse");

        assert_eq!(config.commands.len(), 3);
        assert!(config.validated().is_ok());
    }

    #[tokio::test]
    async fn explicit_missing_config_is_error() {
        let path = PathBuf::from(format!(
            "/tmp/ywhisp-missing-config-{}-{}.toml",
            std::process::id(),
            42
        ));
        let error = AppConfig::load(&CommandConfig {
            config_path: Some(path),
            dry_run: true,
        })
        .await
        .expect_err("explicit missing config should fail");

        assert!(error
            .to_string()
            .contains("explicit config file does not exist"));
    }
}
