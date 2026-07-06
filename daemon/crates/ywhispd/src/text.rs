use crate::cli::TextConfig;
use crate::input::PointerController;
use anyhow::Context;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::time::{sleep, timeout, Duration};
use tracing::{debug, info, warn};
use unicode_segmentation::UnicodeSegmentation;
use zbus::zvariant::OwnedValue;

/// Ctrl+Shift+V で貼り付けるターミナル系アプリの wmClass / appId(小文字比較)。
const TERMINAL_WM_CLASSES: &[&str] = &[
    "org.gnome.terminal",
    "gnome-terminal-server",
    "org.gnome.console",
    "kgx",
    "alacritty",
    "kitty",
    "foot",
    "footclient",
    "org.wezfurlong.wezterm",
    "wezterm",
    "org.kde.konsole",
    "konsole",
    "xterm",
    "urxvt",
    "st",
    "com.mitchellh.ghostty",
    "ghostty",
    "tilix",
    "terminator",
    "xfce4-terminal",
];

const FOCUS_QUERY_TIMEOUT: Duration = Duration::from_millis(800);

pub struct TextInjector {
    config: TextConfig,
}

impl TextInjector {
    #[must_use]
    pub const fn new(config: TextConfig) -> Self {
        Self { config }
    }

    pub async fn insert_text(
        &self,
        pointer: &Arc<Mutex<PointerController>>,
        text: &str,
    ) -> anyhow::Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        if self.config.dry_run {
            info!(text, "dry-run text insertion");
            return Ok(());
        }

        // GNOME拡張が使えない環境では従来どおり Ctrl+V にフォールバックする。
        let terminal = match focused_window_is_terminal().await {
            Ok(value) => value,
            Err(error) => {
                debug!(%error, "focused window query failed; using default paste shortcut");
                false
            }
        };
        debug!(terminal, "sending paste shortcut");

        let previous = self.read_clipboard().await.ok();
        self.write_clipboard(text).await?;
        let paste_result = {
            let mut pointer = pointer
                .lock()
                .map_err(|_| anyhow::anyhow!("pointer controller lock poisoned"))?;
            pointer
                .paste_shortcut(terminal)
                .context("failed to send paste shortcut")
        };
        if paste_result.is_ok() {
            sleep(Duration::from_millis(80)).await;
        }

        if let Some(previous) = previous {
            if let Err(error) = self.write_clipboard(&previous).await {
                warn!(%error, "failed to restore clipboard after text insertion");
            }
        }
        paste_result?;
        Ok(())
    }

    pub fn delete_graphemes(
        &self,
        pointer: &Arc<Mutex<PointerController>>,
        count: usize,
    ) -> anyhow::Result<()> {
        if self.config.dry_run {
            info!(count, "dry-run text deletion");
            return Ok(());
        }
        let mut pointer = pointer
            .lock()
            .map_err(|_| anyhow::anyhow!("pointer controller lock poisoned"))?;
        pointer.backspace(count)?;
        Ok(())
    }

    async fn read_clipboard(&self) -> anyhow::Result<String> {
        let output = Command::new(&self.config.wl_paste_command)
            .arg("-n")
            .output()
            .await
            .with_context(|| format!("failed to run {}", self.config.wl_paste_command.display()))?;
        if !output.status.success() {
            anyhow::bail!("wl-paste failed with status {}", output.status);
        }
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }

    async fn write_clipboard(&self, text: &str) -> anyhow::Result<()> {
        let mut child = Command::new(&self.config.wl_copy_command)
            .stdin(std::process::Stdio::piped())
            .spawn()
            .with_context(|| format!("failed to run {}", self.config.wl_copy_command.display()))?;
        let mut stdin = child.stdin.take().context("wl-copy stdin unavailable")?;
        stdin.write_all(text.as_bytes()).await?;
        drop(stdin);
        let status = child.wait().await?;
        if !status.success() {
            anyhow::bail!("wl-copy failed with status {status}");
        }
        Ok(())
    }
}

/// GNOME拡張(dev.ywhisp.Shell)にウィンドウ一覧を問い合わせ、
/// フォーカス中のウィンドウがターミナル系かを返す。
async fn focused_window_is_terminal() -> anyhow::Result<bool> {
    let connection = zbus::Connection::session()
        .await
        .context("failed to connect to session bus")?;
    let reply = timeout(
        FOCUS_QUERY_TIMEOUT,
        connection.call_method(
            Some("dev.ywhisp.Shell"),
            "/dev/ywhisp/Shell",
            Some("dev.ywhisp.Shell"),
            "ListWindows",
            &(),
        ),
    )
    .await
    .context("ListWindows timed out")?
    .context("failed to call dev.ywhisp.Shell.ListWindows")?;

    let windows: Vec<HashMap<String, OwnedValue>> = reply
        .body()
        .deserialize()
        .context("failed to parse ListWindows reply")?;
    for window in &windows {
        let focused = window
            .get("focused")
            .and_then(|value| bool::try_from(value).ok())
            .unwrap_or(false);
        if !focused {
            continue;
        }
        let wm_class = window
            .get("wmClass")
            .and_then(|value| <&str>::try_from(value).ok())
            .unwrap_or("");
        let app_id = window
            .get("appId")
            .and_then(|value| <&str>::try_from(value).ok())
            .unwrap_or("");
        return Ok(is_terminal_app(wm_class, app_id));
    }
    Ok(false)
}

fn is_terminal_app(wm_class: &str, app_id: &str) -> bool {
    let matches = |name: &str| {
        let name = name.trim_end_matches(".desktop").to_ascii_lowercase();
        TERMINAL_WM_CLASSES.contains(&name.as_str())
    };
    matches(wm_class) || matches(app_id)
}

#[must_use]
pub fn grapheme_count(text: &str) -> usize {
    text.graphemes(true).count()
}

#[cfg(test)]
mod tests {
    use super::{grapheme_count, is_terminal_app};

    #[test]
    fn counts_grapheme_clusters() {
        assert_eq!(grapheme_count("a"), 1);
        assert_eq!(grapheme_count("が"), 1);
        assert_eq!(grapheme_count("👨‍👩‍👧‍👦"), 1);
    }

    #[test]
    fn detects_terminal_apps() {
        assert!(is_terminal_app("org.gnome.Console", ""));
        assert!(is_terminal_app("Alacritty", ""));
        assert!(is_terminal_app("", "org.gnome.Terminal.desktop"));
        assert!(is_terminal_app("kgx", "org.gnome.Console.desktop"));
        assert!(!is_terminal_app("firefox", ""));
        assert!(!is_terminal_app("", ""));
        // "st" は完全一致のみ(部分一致で誤検知しない)
        assert!(is_terminal_app("st", ""));
        assert!(!is_terminal_app("stremio", ""));
    }
}
