//! Configuration from the environment (the mxl-stack conventions; see the
//! README's table). Invalid values are an error: the process exits with 78.

use std::path::PathBuf;
use std::time::Duration;

use uuid::Uuid;

use crate::channel::{self, ChannelSpec, Direction};
use crate::mxlio::flowdef::VideoFormat;

/// What an OMT input writes while its source is gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum LossMode {
    /// The last frame for `OMT_IN_HOLD_MS`, then black
    Hold,
    /// Black at once
    Black,
}

/// The uncompressed format handed to OMT for sending.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum OutPixel {
    /// 8-bit 4:2:2 (v210 rounded to 8 bits)
    Uyvy,
    /// 16-bit planar 4:2:2: all 10 bits, high-bit-depth VMX
    P216,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub format: VideoFormat,
    /// The OMT inputs and outputs at start (`OMT_CHANNELS_JSON`, else
    /// `OMT_INPUTS` / `OMT_OUTPUTS` as channels `1`, `2`, …)
    pub channels: Vec<ChannelSpec>,
    /// `OMT_CHANNELS_JSON` as given (channel mode); `None`: the numbered
    /// inputs/outputs of `OMT_INPUTS` / `OMT_OUTPUTS`
    pub channels_seed: Option<String>,
    /// Prefix of every NMOS label of this instance (`OMT` → `OMT In 1 Video`)
    pub label: String,
    pub nmos_label: String,
    pub nmos_port: u16,
    pub web_port: u16,
    pub output_domain_dir: PathBuf,
    pub scan_path: PathBuf,
    pub output_domain_id: Uuid,
    pub seed: String,
    pub cleanup_on_exit: bool,
    pub history_ns: u64,
    pub state_dir: PathBuf,
    pub shutdown_timeout: Duration,
    pub audio_channels: usize,
    // OMT in
    pub in_loss: LossMode,
    pub in_hold: Duration,
    /// Added to the delay every input picks at the first frame
    pub in_delay_ns: u64,
    pub in_scale: bool,
    /// `OMTQuality` suggested by the inputs to their senders (0: no suggestion)
    pub in_quality: i32,
    // OMT out
    pub out_pixel: OutPixel,
    pub out_quality: i32,
    pub out_read_offset: u64,
    pub out_hold_max: Duration,
    /// Send black and silence while an output has no route or signal
    pub out_idle_black: bool,
    // libomt
    pub omt_discovery_server: Option<String>,
    pub omt_port_start: Option<i32>,
    pub omt_port_end: Option<i32>,
    pub omt_log_file: Option<String>,
    /// Discovered sources (`OMT_DISCOVERED`): every OMT source found gets a
    /// video and an audio Sender, off until a controller enables one
    /// (IS-05 `master_enable`); only then is it received and converted
    pub discovered: Discovered,
    pub log_level: String,
}

/// Settings of the discovered sources (`OMT_DISCOVERED*`).
#[derive(Debug, Clone)]
pub struct Discovered {
    pub enabled: bool,
    /// `*` globs on the full OMT name (`HOST (Name)`) that are left out
    pub exclude: Vec<String>,
    /// Most sources registered at once
    pub max: usize,
    /// Most of them received at once
    pub max_running: usize,
    /// A source discovery no longer lists is removed after this (an
    /// enabled one stays, marked offline)
    pub grace: Duration,
    /// A disabled source keeps running this long (a quick re-take does not
    /// reconnect)
    pub linger: Duration,
    /// How often the source list is read
    pub interval: Duration,
}

impl Default for Discovered {
    fn default() -> Self {
        Discovered {
            enabled: false,
            exclude: Vec::new(),
            max: 256,
            max_running: 32,
            grace: Duration::from_secs(30),
            linger: Duration::from_secs(10),
            interval: Duration::from_secs(2),
        }
    }
}

fn var(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn parse<T: std::str::FromStr>(name: &str, default: T) -> Result<T, String> {
    match var(name) {
        None => Ok(default),
        Some(v) => v.parse().map_err(|_| format!("{name}={v:?} is not valid")),
    }
}

fn boolean(name: &str, default: bool) -> Result<bool, String> {
    match var(name).as_deref().map(str::to_ascii_lowercase).as_deref() {
        None => Ok(default),
        Some("1" | "true" | "yes" | "on") => Ok(true),
        Some("0" | "false" | "no" | "off") => Ok(false),
        Some(v) => Err(format!("{name}={v:?}: expected true or false")),
    }
}

fn ranged(name: &str, default: usize, lo: usize, hi: usize) -> Result<usize, String> {
    let v: usize = parse(name, default)?;
    if v < lo || v > hi {
        return Err(format!("{name}={v}: must be {lo}–{hi}"));
    }
    Ok(v)
}

fn quality(name: &str, default: &str) -> Result<i32, String> {
    match var(name)
        .unwrap_or_else(|| default.into())
        .to_ascii_lowercase()
        .as_str()
    {
        "default" | "auto" => Ok(0),
        "low" => Ok(1),
        "medium" => Ok(50),
        "high" => Ok(100),
        v => Err(format!(
            "{name}={v:?}: expected default, low, medium or high"
        )),
    }
}

impl Config {
    pub fn from_env() -> Result<Config, String> {
        let format = VideoFormat::parse(&var("VIDEO_FORMAT").unwrap_or_else(|| "1080p50".into()))?;
        let scan_path =
            PathBuf::from(var("MXL_DOMAIN_SCAN_PATH").unwrap_or_else(|| "/Volumes/mxl".into()));
        let output_domain_dir = PathBuf::from(
            var("MXL_OUTPUT_DOMAIN_DIR")
                .unwrap_or_else(|| scan_path.join("omt-bridge").to_string_lossy().into()),
        );
        let seed = var("NMOS_SEED").unwrap_or_else(|| "lm-mxl-omt".into());
        let output_domain_id = mxl_nmos::ids::derive_id(&seed, "mxl-output-domain");
        let label = var("OMT_LABEL_PREFIX").unwrap_or_else(|| "OMT".into());
        let channels_seed = var("OMT_CHANNELS_JSON");
        let channels = match &channels_seed {
            Some(json) => {
                channel::parse_list(json).map_err(|e| format!("OMT_CHANNELS_JSON: {e}"))?
            }
            None => {
                let n_in = ranged("OMT_INPUTS", 1, 0, 32)?;
                let n_out = ranged("OMT_OUTPUTS", 1, 0, 32)?;
                if n_in + n_out == 0 {
                    return Err(
                        "OMT_INPUTS and OMT_OUTPUTS are both 0 (set OMT_CHANNELS_JSON to start without channels)".into(),
                    );
                }
                let mut list: Vec<ChannelSpec> = (1..=n_in)
                    .map(|i| ChannelSpec {
                        id: i.to_string(),
                        label: format!("{label} In {i}"),
                        direction: Direction::Input,
                        enabled: true,
                        source: var(&format!("OMT_IN{i}_SOURCE")).unwrap_or_default(),
                        name: String::new(),
                    })
                    .collect();
                list.extend((1..=n_out).map(|i| {
                    ChannelSpec {
                        id: i.to_string(),
                        label: format!("{label} Out {i}"),
                        direction: Direction::Output,
                        enabled: true,
                        source: String::new(),
                        name: var(&format!("OMT_OUT{i}_NAME"))
                            .unwrap_or_else(|| format!("{label} Out {i}")),
                    }
                }));
                // Input and output ids may be equal here (keys differ).
                for (i, a) in list.iter().enumerate() {
                    if a.direction == Direction::Output
                        && list[..i]
                            .iter()
                            .any(|b| b.direction == Direction::Output && b.name == a.name)
                    {
                        return Err(format!("OMT_OUT{}_NAME {:?} is used twice", a.id, a.name));
                    }
                }
                list
            }
        };
        let in_loss = match var("OMT_IN_LOSS").as_deref() {
            None | Some("hold") => LossMode::Hold,
            Some("black") => LossMode::Black,
            Some(v) => return Err(format!("OMT_IN_LOSS={v:?}: expected hold or black")),
        };
        let out_pixel = match var("OMT_OUT_PIXEL")
            .map(|v| v.to_ascii_lowercase())
            .as_deref()
        {
            None | Some("uyvy") => OutPixel::Uyvy,
            Some("p216") => OutPixel::P216,
            Some(v) => return Err(format!("OMT_OUT_PIXEL={v:?}: expected uyvy or p216")),
        };
        let port = |n: &str| -> Result<Option<i32>, String> {
            var(n)
                .map(|v| {
                    v.parse::<i32>()
                        .map_err(|_| format!("{n}={v:?} is not a port"))
                })
                .transpose()
        };
        Ok(Config {
            format,
            channels,
            channels_seed,
            nmos_label: var("NMOS_LABEL").unwrap_or_else(|| "OMT bridge".into()),
            label,
            nmos_port: parse("NMOS_PORT", 3334)?,
            web_port: parse("WEB_PORT", 8200)?,
            output_domain_dir,
            scan_path,
            output_domain_id,
            seed,
            cleanup_on_exit: boolean("MXL_CLEANUP_ON_EXIT", false)?,
            history_ns: parse::<u64>("MXL_HISTORY_MS", 200)?.clamp(40, 10_000) * 1_000_000,
            state_dir: PathBuf::from(var("OMT_STATE_DIR").unwrap_or_else(|| "/config".into())),
            shutdown_timeout: Duration::from_secs(parse("SHUTDOWN_TIMEOUT_S", 10)?),
            audio_channels: ranged("AUDIO_CHANNELS", 2, 1, 32)?,
            in_loss,
            in_hold: Duration::from_millis(parse("OMT_IN_HOLD_MS", 1000)?),
            in_delay_ns: parse::<u64>("OMT_IN_DELAY_MS", 0)? * 1_000_000,
            in_scale: boolean("OMT_IN_SCALE", true)?,
            in_quality: quality("OMT_IN_QUALITY", "default")?,
            out_pixel,
            out_quality: quality("OMT_OUT_QUALITY", "default")?,
            out_read_offset: parse("OMT_OUT_READ_OFFSET_GRAINS", 1)?,
            out_hold_max: Duration::from_millis(parse("OMT_OUT_HOLD_MS", 1000)?),
            out_idle_black: boolean("OMT_OUT_IDLE_BLACK", true)?,
            omt_discovery_server: var("OMT_DISCOVERY_SERVER"),
            omt_port_start: port("OMT_PORT_START")?,
            omt_port_end: port("OMT_PORT_END")?,
            omt_log_file: var("OMT_LOG_FILE"),
            discovered: Discovered {
                enabled: boolean("OMT_DISCOVERED", false)?,
                exclude: var("OMT_DISCOVERED_EXCLUDE")
                    .map(|v| {
                        v.split(',')
                            .map(|p| p.trim().to_string())
                            .filter(|p| !p.is_empty())
                            .collect()
                    })
                    .unwrap_or_default(),
                max: ranged("OMT_DISCOVERED_MAX", 256, 1, 4096)?,
                max_running: ranged("OMT_DISCOVERED_RUNNING_MAX", 32, 1, 256)?,
                grace: Duration::from_secs(parse("OMT_DISCOVERED_GRACE_S", 30)?),
                linger: Duration::from_secs(parse("OMT_DISCOVERED_LINGER_S", 10)?),
                interval: Duration::from_secs(2),
            },
            log_level: var("LOG_LEVEL").unwrap_or_else(|| "info".into()),
        })
    }

    /// The NMOS node's settings (`NMOS_*`).
    pub fn nmos_settings(&self) -> Result<mxl_nmos::Settings, String> {
        let mut s = mxl_nmos::Settings::new(self.nmos_label.clone(), self.nmos_port);
        s.description = "MXL ⇄ Open Media Transport bridge (lm-mxl-omt)".into();
        s.service_name_prefix = "lm-mxl-omt".into();
        s.apply_env().map_err(|e| e.to_string())?;
        if s.seed.is_none() {
            s.seed = Some(self.seed.clone());
        }
        Ok(s)
    }
}
