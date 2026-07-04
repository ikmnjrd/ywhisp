use crate::cli::TextConfig;
use crate::input::PointerController;
use anyhow::Context;
use std::sync::{Arc, Mutex};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::time::{sleep, Duration};
use tracing::{info, warn};
use unicode_segmentation::UnicodeSegmentation;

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

        let previous = self.read_clipboard().await.ok();
        self.write_clipboard(text).await?;
        let paste_result = {
            let mut pointer = pointer
                .lock()
                .map_err(|_| anyhow::anyhow!("pointer controller lock poisoned"))?;
            pointer
                .paste_shortcut()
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

#[must_use]
pub fn grapheme_count(text: &str) -> usize {
    text.graphemes(true).count()
}

#[cfg(test)]
mod tests {
    use super::grapheme_count;

    #[test]
    fn counts_grapheme_clusters() {
        assert_eq!(grapheme_count("a"), 1);
        assert_eq!(grapheme_count("が"), 1);
        assert_eq!(grapheme_count("👨‍👩‍👧‍👦"), 1);
    }
}
