use crate::cli::{MockEvent, PointerButton};
use crate::input::PointerController;
use anyhow::{anyhow, bail, Context};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::fs::OpenOptions;
use tokio::io::{AsyncBufReadExt, BufReader};
use tracing::{info, warn};

pub async fn run_fifo(path: PathBuf, pointer: Arc<Mutex<PointerController>>) -> anyhow::Result<()> {
    info!(path = %path.display(), "opening mock fifo");
    let file = OpenOptions::new()
        .read(true)
        .open(&path)
        .await
        .with_context(|| format!("failed to open mock fifo {}", path.display()))?;
    let mut lines = BufReader::new(file).lines();

    while let Some(line) = lines.next_line().await? {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        match parse_line(line) {
            Ok(event) => {
                let mut pointer = pointer
                    .lock()
                    .map_err(|_| anyhow!("pointer controller lock poisoned"))?;
                apply_event(&mut pointer, &event)?;
            }
            Err(error) => {
                warn!(%error, line, "invalid mock fifo command");
            }
        }
    }

    Ok(())
}

pub fn apply_event(pointer: &mut PointerController, event: &MockEvent) -> anyhow::Result<()> {
    match event {
        MockEvent::Move { dx, dy } => pointer.move_relative(*dx, *dy)?,
        MockEvent::Scroll { dx, dy } => pointer.scroll(*dx, *dy)?,
        MockEvent::Click { button } => pointer.click(*button)?,
    }
    Ok(())
}

fn parse_line(line: &str) -> anyhow::Result<MockEvent> {
    let parts = line.split_whitespace().collect::<Vec<_>>();
    match parts.as_slice() {
        ["move", dx, dy] => Ok(MockEvent::Move {
            dx: dx.parse().context("invalid move dx")?,
            dy: dy.parse().context("invalid move dy")?,
        }),
        ["scroll", dx, dy] => Ok(MockEvent::Scroll {
            dx: dx.parse().context("invalid scroll dx")?,
            dy: dy.parse().context("invalid scroll dy")?,
        }),
        ["click", "left"] => Ok(MockEvent::Click {
            button: PointerButton::Left,
        }),
        ["click", "right"] => Ok(MockEvent::Click {
            button: PointerButton::Right,
        }),
        _ => bail!("expected: move dx dy | scroll dx dy | click left|right"),
    }
}

#[cfg(test)]
mod tests {
    use super::parse_line;
    use crate::cli::{MockEvent, PointerButton};

    #[test]
    fn parses_move_line() {
        assert_eq!(
            parse_line("move 12 -4").expect("line should parse"),
            MockEvent::Move { dx: 12, dy: -4 }
        );
    }

    #[test]
    fn parses_click_line() {
        assert_eq!(
            parse_line("click right").expect("line should parse"),
            MockEvent::Click {
                button: PointerButton::Right
            }
        );
    }
}
