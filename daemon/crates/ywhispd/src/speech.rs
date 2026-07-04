use crate::cli::SpeechConfig;
use anyhow::{anyhow, bail, Context};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

const SAMPLE_RATE: u32 = 16_000;
const CHANNELS: u16 = 1;
const BITS_PER_SAMPLE: u16 = 16;

pub struct Transcriber {
    config: SpeechConfig,
}

impl Transcriber {
    #[must_use]
    pub const fn new(config: SpeechConfig) -> Self {
        Self { config }
    }

    pub async fn recognize(&self, pcm: &[i16]) -> anyhow::Result<String> {
        if pcm.is_empty() {
            return Ok(String::new());
        }

        if let Some(text) = &self.config.mock_transcript {
            return Ok(text.clone());
        }

        let model = self.config.whisper_model.as_ref().ok_or_else(|| {
            anyhow!("--whisper-model is required unless --mock-transcript is set")
        })?;
        let wav_path = write_temp_wav(pcm).await?;
        let result = run_whisper(&self.config.whisper_command, model, &wav_path).await;
        let _ = tokio::fs::remove_file(&wav_path).await;
        result
    }
}

async fn run_whisper(command: &Path, model: &Path, wav_path: &Path) -> anyhow::Result<String> {
    let output = Command::new(command)
        .arg("-m")
        .arg(model)
        .arg("-f")
        .arg(wav_path)
        .arg("-l")
        .arg("auto")
        .arg("-nt")
        .arg("-np")
        .output()
        .await
        .with_context(|| format!("failed to run {}", command.display()))?;

    if !output.status.success() {
        bail!(
            "whisper failed with status {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }

    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

async fn write_temp_wav(pcm: &[i16]) -> anyhow::Result<PathBuf> {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("system clock is before UNIX_EPOCH")?
        .as_millis();
    let path = std::env::temp_dir().join(format!("ywhispd-{millis}-{}.wav", std::process::id()));
    let mut file = tokio::fs::File::create(&path)
        .await
        .with_context(|| format!("failed to create {}", path.display()))?;

    file.write_all(&wav_bytes(pcm)).await?;
    file.flush().await?;
    Ok(path)
}

fn wav_bytes(pcm: &[i16]) -> Vec<u8> {
    let data_len = u32::try_from(pcm.len() * 2).expect("PCM too large for WAV");
    let byte_rate = SAMPLE_RATE * u32::from(CHANNELS) * u32::from(BITS_PER_SAMPLE / 8);
    let block_align = CHANNELS * (BITS_PER_SAMPLE / 8);
    let mut output = Vec::with_capacity(44 + pcm.len() * 2);

    output.extend_from_slice(b"RIFF");
    output.extend_from_slice(&(36 + data_len).to_le_bytes());
    output.extend_from_slice(b"WAVEfmt ");
    output.extend_from_slice(&16_u32.to_le_bytes());
    output.extend_from_slice(&1_u16.to_le_bytes());
    output.extend_from_slice(&CHANNELS.to_le_bytes());
    output.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    output.extend_from_slice(&byte_rate.to_le_bytes());
    output.extend_from_slice(&block_align.to_le_bytes());
    output.extend_from_slice(&BITS_PER_SAMPLE.to_le_bytes());
    output.extend_from_slice(b"data");
    output.extend_from_slice(&data_len.to_le_bytes());

    for sample in pcm {
        output.extend_from_slice(&sample.to_le_bytes());
    }

    output
}

#[cfg(test)]
mod tests {
    use super::{wav_bytes, SAMPLE_RATE};

    #[test]
    fn wav_header_contains_expected_format() {
        let wav = wav_bytes(&[0, 1, -1]);

        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(
            u32::from_le_bytes(wav[24..28].try_into().unwrap()),
            SAMPLE_RATE
        );
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 6);
    }
}
