use anyhow::{anyhow, bail};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Options {
    pub command: Command,
}

#[derive(Debug, Clone)]
pub enum Command {
    Serve(Box<ServeConfig>),
    Mock(MockEvent),
}

#[derive(Debug, Clone)]
pub struct ServeConfig {
    pub listen_addr: SocketAddr,
    pub cert_path: Option<PathBuf>,
    pub key_path: Option<PathBuf>,
    pub static_dir: PathBuf,
    pub state_dir: PathBuf,
    pub dev_http: bool,
    pub mock_fifo: Option<PathBuf>,
    pub pairing_code: Option<String>,
    pub speech: SpeechConfig,
    pub text: TextConfig,
    pub commands: CommandConfig,
}

#[derive(Debug, Clone)]
pub struct SpeechConfig {
    pub whisper_command: PathBuf,
    pub whisper_model: Option<PathBuf>,
    pub whisper_language: String,
    pub mock_transcript: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TextConfig {
    pub wl_copy_command: PathBuf,
    pub wl_paste_command: PathBuf,
    pub dry_run: bool,
}

#[derive(Debug, Clone)]
pub struct CommandConfig {
    pub config_path: Option<PathBuf>,
    pub dry_run: bool,
}

struct ServeArgs {
    listen_host: IpAddr,
    listen_port: u16,
    cert_path: Option<PathBuf>,
    key_path: Option<PathBuf>,
    static_dir: PathBuf,
    state_dir: PathBuf,
    dev_http: bool,
    mock_fifo: Option<PathBuf>,
    pairing_code: Option<String>,
    whisper_command: PathBuf,
    whisper_model: Option<PathBuf>,
    whisper_language: String,
    mock_transcript: Option<String>,
    wl_copy_command: PathBuf,
    wl_paste_command: PathBuf,
    dry_run_text: bool,
    config_path: Option<PathBuf>,
    dry_run_commands: bool,
}

impl ServeArgs {
    fn from_env() -> Self {
        Self {
            listen_host: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            listen_port: 9443,
            cert_path: None,
            key_path: None,
            static_dir: std::env::var_os("YWHISPD_STATIC_DIR")
                .map_or_else(|| PathBuf::from("pwa/dist"), PathBuf::from),
            state_dir: std::env::var_os("YWHISPD_STATE_DIR")
                .map_or_else(default_state_dir, PathBuf::from),
            dev_http: false,
            mock_fifo: None,
            pairing_code: None,
            whisper_command: std::env::var_os("YWHISPD_WHISPER_COMMAND")
                .map_or_else(|| PathBuf::from("whisper-cli"), PathBuf::from),
            whisper_model: std::env::var_os("YWHISPD_WHISPER_MODEL").map(PathBuf::from),
            whisper_language: std::env::var("YWHISPD_WHISPER_LANGUAGE")
                .unwrap_or_else(|_| "ja".to_string()),
            mock_transcript: None,
            wl_copy_command: std::env::var_os("YWHISPD_WL_COPY")
                .map_or_else(|| PathBuf::from("wl-copy"), PathBuf::from),
            wl_paste_command: std::env::var_os("YWHISPD_WL_PASTE")
                .map_or_else(|| PathBuf::from("wl-paste"), PathBuf::from),
            dry_run_text: false,
            config_path: std::env::var_os("YWHISPD_CONFIG").map(PathBuf::from),
            dry_run_commands: false,
        }
    }

    fn into_config(self) -> ServeConfig {
        ServeConfig {
            listen_addr: SocketAddr::new(self.listen_host, self.listen_port),
            cert_path: self.cert_path,
            key_path: self.key_path,
            static_dir: self.static_dir,
            state_dir: self.state_dir,
            dev_http: self.dev_http,
            mock_fifo: self.mock_fifo,
            pairing_code: self.pairing_code,
            speech: SpeechConfig {
                whisper_command: self.whisper_command,
                whisper_model: self.whisper_model,
                whisper_language: self.whisper_language,
                mock_transcript: self.mock_transcript,
            },
            text: TextConfig {
                wl_copy_command: self.wl_copy_command,
                wl_paste_command: self.wl_paste_command,
                dry_run: self.dry_run_text,
            },
            commands: CommandConfig {
                config_path: self.config_path,
                dry_run: self.dry_run_commands,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MockEvent {
    Move { dx: i32, dy: i32 },
    Scroll { dx: i32, dy: i32 },
    Click { button: PointerButton },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerButton {
    Left,
    Right,
}

impl Options {
    pub fn parse(args: impl IntoIterator<Item = String>) -> anyhow::Result<Self> {
        let mut args = args.into_iter();
        let _program = args.next();
        let rest = args.collect::<Vec<_>>();

        if rest.first().is_some_and(|arg| arg == "mock") {
            return parse_mock(&rest[1..]).map(|event| Self {
                command: Command::Mock(event),
            });
        }

        parse_serve(&rest).map(|config| Self {
            command: Command::Serve(Box::new(config)),
        })
    }
}

fn parse_serve(args: &[String]) -> anyhow::Result<ServeConfig> {
    let mut parsed = ServeArgs::from_env();

    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--listen-address" => {
                let value = take_value(args, &mut index, "--listen-address")?;
                parsed.listen_host = value
                    .parse()
                    .map_err(|_| anyhow!("invalid --listen-address value: {value}"))?;
            }
            "--listen-port" => {
                let value = take_value(args, &mut index, "--listen-port")?;
                parsed.listen_port = value
                    .parse()
                    .map_err(|_| anyhow!("invalid --listen-port value: {value}"))?;
            }
            "--cert" => {
                parsed.cert_path = Some(PathBuf::from(take_value(args, &mut index, "--cert")?));
            }
            "--key" => {
                parsed.key_path = Some(PathBuf::from(take_value(args, &mut index, "--key")?));
            }
            "--static-dir" => {
                parsed.static_dir = PathBuf::from(take_value(args, &mut index, "--static-dir")?);
            }
            "--state-dir" => {
                parsed.state_dir = PathBuf::from(take_value(args, &mut index, "--state-dir")?);
            }
            "--dev-http" => {
                parsed.dev_http = true;
            }
            "--mock-fifo" => {
                parsed.mock_fifo =
                    Some(PathBuf::from(take_value(args, &mut index, "--mock-fifo")?));
            }
            "--pairing-code" => {
                let value = take_value(args, &mut index, "--pairing-code")?;
                if value.len() != 6 || !value.chars().all(|character| character.is_ascii_digit()) {
                    bail!("--pairing-code must be 6 digits");
                }
                parsed.pairing_code = Some(value);
            }
            "--whisper-command" => {
                parsed.whisper_command =
                    PathBuf::from(take_value(args, &mut index, "--whisper-command")?);
            }
            "--whisper-model" => {
                parsed.whisper_model = Some(path_value(args, &mut index, "--whisper-model")?);
            }
            "--whisper-language" => {
                parsed.whisper_language = take_value(args, &mut index, "--whisper-language")?;
            }
            "--mock-transcript" => {
                parsed.mock_transcript = Some(take_value(args, &mut index, "--mock-transcript")?);
            }
            "--wl-copy" => {
                parsed.wl_copy_command = PathBuf::from(take_value(args, &mut index, "--wl-copy")?);
            }
            "--wl-paste" => {
                parsed.wl_paste_command =
                    PathBuf::from(take_value(args, &mut index, "--wl-paste")?);
            }
            "--dry-run-text" => {
                parsed.dry_run_text = true;
            }
            "--config" => {
                parsed.config_path = Some(path_value(args, &mut index, "--config")?);
            }
            "--dry-run-commands" => {
                parsed.dry_run_commands = true;
            }
            "--help" | "-h" => {
                bail!(help_text());
            }
            unknown => {
                bail!("unknown argument: {unknown}\n\n{}", help_text());
            }
        }
        index += 1;
    }

    if !parsed.dev_http && (parsed.cert_path.is_none() || parsed.key_path.is_none()) {
        bail!("--cert and --key are required unless --dev-http is set");
    }

    Ok(parsed.into_config())
}

fn parse_mock(args: &[String]) -> anyhow::Result<MockEvent> {
    match args.first().map(String::as_str) {
        Some("move") => Ok(MockEvent::Move {
            dx: parse_i32(args.get(1), "dx")?,
            dy: parse_i32(args.get(2), "dy")?,
        }),
        Some("scroll") => Ok(MockEvent::Scroll {
            dx: parse_i32(args.get(1), "dx")?,
            dy: parse_i32(args.get(2), "dy")?,
        }),
        Some("click") => {
            let button = match args.get(1).map(String::as_str) {
                Some("left") => PointerButton::Left,
                Some("right") => PointerButton::Right,
                Some(value) => bail!("unknown mock click button: {value}"),
                None => bail!("mock click requires a button"),
            };
            Ok(MockEvent::Click { button })
        }
        Some(value) => bail!("unknown mock event: {value}"),
        None => bail!("mock requires an event: move, scroll, or click"),
    }
}

fn parse_i32(value: Option<&String>, name: &str) -> anyhow::Result<i32> {
    let value = value.ok_or_else(|| anyhow!("mock event requires {name}"))?;
    value
        .parse()
        .map_err(|_| anyhow!("invalid {name} value: {value}"))
}

fn take_value(args: &[String], index: &mut usize, name: &str) -> anyhow::Result<String> {
    *index += 1;
    args.get(*index)
        .cloned()
        .ok_or_else(|| anyhow!("{name} requires a value"))
}

fn path_value(args: &[String], index: &mut usize, name: &str) -> anyhow::Result<PathBuf> {
    take_value(args, index, name).map(PathBuf::from)
}

fn default_state_dir() -> PathBuf {
    if let Some(base) = std::env::var_os("XDG_STATE_HOME") {
        return PathBuf::from(base).join("ywhisp");
    }
    std::env::var_os("HOME").map_or_else(
        || PathBuf::from(".ywhisp-state"),
        |home| PathBuf::from(home).join(".local/state/ywhisp"),
    )
}

fn help_text() -> &'static str {
    "usage:
  ywhispd --cert cert.pem --key key.pem [--listen-address 0.0.0.0] [--listen-port 9443] [--static-dir pwa/dist] [--state-dir ~/.local/state/ywhisp] [--mock-fifo /tmp/ywhispd.fifo] [--pairing-code 123456] [--whisper-model model.bin] [--whisper-language ja] [--config ~/.config/ywhisp/config.toml] [--dry-run-text] [--dry-run-commands]
  ywhispd --dev-http [--listen-address 127.0.0.1] [--listen-port 9443]
  ywhispd mock move <dx> <dy>
  ywhispd mock scroll <dx> <dy>
  ywhispd mock click <left|right>"
}
