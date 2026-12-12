use std::{
    ffi::OsString,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use serde::Serialize;

pub const POLL_INTERVAL: Duration = Duration::from_millis(250);
const DEBOUNCE: Duration = Duration::from_millis(250);

#[derive(Default)]
pub struct Options {
    pub scene: Option<PathBuf>,
    pub campaign: Option<PathBuf>,
    pub watch_scene: bool,
    pub agent_pipe: Option<String>,
    pub renderer_probe: bool,
    pub tools: bool,
    pub plugin_demo_gravity: bool,
    pub plugin_demo_balance_damper: bool,
    pub trace: Option<PathBuf>,
    /// Sandboxed WASM modules (AG-31), in registration order.
    pub plugin_wasm: Vec<PathBuf>,
    /// Capabilities granted to every WASM module; none unless listed.
    pub plugin_wasm_allow: flex_plugin_api::Capabilities,
    pub plugin_wasm_fuel: Option<u64>,
    /// Starts with physics paused, so no automatic step (or plugin hook)
    /// runs before an agent or the user resumes it.
    pub start_paused: bool,
    /// Optional render-only theme override (`--theme classic|diorama`).
    pub theme_override: Option<flex_scene::VisualTheme>,
}

/// Upper bound of `--plugin-wasm` modules per run, shared with `flex-mcp`.
pub use flex_agent::wasm::MAX_WASM_PLUGINS;

fn parse_capabilities(list: &str) -> Result<flex_plugin_api::Capabilities, String> {
    flex_agent::wasm::parse_capabilities(list).map_err(|name| {
        format!(
            "--plugin-wasm-allow: capacidad desconocida '{name}'; válidas: {}",
            flex_agent::wasm::capability_codes()
        )
    })
}

impl Options {
    pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Self, String> {
        let mut options = Self::default();
        let mut allow_seen = false;
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            if arg == "--scene" {
                if options.scene.is_some() {
                    return Err("--scene duplicado".into());
                }
                let path = args.next().ok_or("--scene requiere una ruta")?;
                if path.is_empty() || path.to_string_lossy().starts_with("--") {
                    return Err("--scene requiere una ruta".into());
                }
                options.scene = Some(path.into());
            } else if arg == "--campaign" {
                if options.campaign.is_some() {
                    return Err("--campaign duplicado".into());
                }
                let path = args.next().ok_or("--campaign requiere una ruta")?;
                if path.is_empty() || path.to_string_lossy().starts_with("--") {
                    return Err("--campaign requiere una ruta".into());
                }
                options.campaign = Some(path.into());
            } else if arg == "--watch-scene" {
                options.watch_scene = true;
            } else if arg == "--agent-pipe" {
                if options.agent_pipe.is_some() {
                    return Err("--agent-pipe duplicado".into());
                }
                options.agent_pipe = Some(
                    args.next()
                        .ok_or("--agent-pipe requiere un nombre")?
                        .into_string()
                        .map_err(|_| "--agent-pipe requiere un nombre Unicode")?,
                );
            } else if arg == "--renderer-probe" {
                options.renderer_probe = true;
            } else if arg == "--tools" {
                options.tools = true;
            } else if arg == "--plugin-demo-gravity" {
                options.plugin_demo_gravity = true;
            } else if arg == "--plugin-demo-balance-damper" {
                options.plugin_demo_balance_damper = true;
            } else if arg == "--trace" {
                if options.trace.is_some() {
                    return Err("--trace duplicado".into());
                }
                let path = args.next().ok_or("--trace requiere una ruta")?;
                if path.is_empty() || path.to_string_lossy().starts_with("--") {
                    return Err("--trace requiere una ruta".into());
                }
                options.trace = Some(path.into());
            } else if arg == "--start-paused" {
                options.start_paused = true;
            } else if arg == "--theme" {
                if options.theme_override.is_some() {
                    return Err("--theme duplicado".into());
                }
                let value = args
                    .next()
                    .and_then(|value| value.into_string().ok())
                    .ok_or("--theme requiere classic o diorama")?;
                options.theme_override = Some(match value.as_str() {
                    "classic" => flex_scene::VisualTheme::Classic,
                    "diorama" => flex_scene::VisualTheme::Diorama,
                    _ => return Err("--theme debe ser classic o diorama".into()),
                });
            } else if arg == "--plugin-wasm" {
                let path = args.next().ok_or("--plugin-wasm requiere una ruta")?;
                if path.is_empty() || path.to_string_lossy().starts_with("--") {
                    return Err("--plugin-wasm requiere una ruta".into());
                }
                if options.plugin_wasm.len() == MAX_WASM_PLUGINS {
                    return Err(format!(
                        "--plugin-wasm admite como máximo {MAX_WASM_PLUGINS} módulos"
                    ));
                }
                options.plugin_wasm.push(path.into());
            } else if arg == "--plugin-wasm-allow" {
                if allow_seen {
                    return Err("--plugin-wasm-allow duplicado".into());
                }
                allow_seen = true;
                let list = args
                    .next()
                    .ok_or("--plugin-wasm-allow requiere una lista de capacidades")?
                    .into_string()
                    .map_err(|_| "--plugin-wasm-allow requiere texto Unicode")?;
                options.plugin_wasm_allow = parse_capabilities(&list)?;
            } else if arg == "--plugin-wasm-fuel" {
                if options.plugin_wasm_fuel.is_some() {
                    return Err("--plugin-wasm-fuel duplicado".into());
                }
                let fuel = args
                    .next()
                    .and_then(|value| value.into_string().ok())
                    .and_then(|value| value.parse::<u64>().ok())
                    .filter(|fuel| *fuel > 0)
                    .ok_or("--plugin-wasm-fuel requiere un entero positivo")?;
                options.plugin_wasm_fuel = Some(fuel);
            }
        }
        if (allow_seen || options.plugin_wasm_fuel.is_some()) && options.plugin_wasm.is_empty() {
            return Err(
                "--plugin-wasm-allow y --plugin-wasm-fuel requieren --plugin-wasm PATH".into(),
            );
        }
        if options.watch_scene && options.scene.is_none() {
            return Err("--watch-scene requiere --scene PATH".into());
        }
        if options.campaign.is_some()
            && (options.scene.is_some() || options.watch_scene || options.renderer_probe)
        {
            return Err(
                "--campaign es incompatible con --scene, --watch-scene y --renderer-probe".into(),
            );
        }
        if options.renderer_probe
            && (options.scene.is_some()
                || options.campaign.is_some()
                || options.agent_pipe.is_some()
                || options.plugin_demo_gravity
                || options.plugin_demo_balance_damper
                || !options.plugin_wasm.is_empty()
                || options.start_paused
                || options.trace.is_some())
        {
            return Err(
                "--renderer-probe es incompatible con --scene, --campaign, --agent-pipe, --plugin-demo-*, --plugin-wasm y --trace".into(),
            );
        }
        Ok(options)
    }
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum ReportError {
    Scene(flex_scene::SceneError),
    File {
        code: &'static str,
        path: &'static str,
        message: String,
    },
}

#[derive(Debug, Serialize)]
pub struct ErrorReport {
    pub file: PathBuf,
    pub errors: Vec<ReportError>,
}

impl ErrorReport {
    pub fn scene(path: &Path, errors: Vec<flex_scene::SceneError>) -> Self {
        Self {
            file: path.into(),
            errors: errors.into_iter().map(ReportError::Scene).collect(),
        }
    }

    pub fn json(&self) -> String {
        serde_json::to_string(self).expect("scene error report serializes")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Observation {
    Bytes(Vec<u8>),
    IoError(String),
}

impl Observation {
    fn read(path: &Path) -> Self {
        let read = || {
            let mut bytes = Vec::new();
            File::open(path)?
                .take(flex_scene::MAX_SCENE_BYTES as u64 + 1)
                .read_to_end(&mut bytes)?;
            Ok::<_, std::io::Error>(bytes)
        };
        match read() {
            Ok(bytes) => Self::Bytes(bytes),
            Err(error) => Self::IoError(error.to_string()),
        }
    }

    fn parse(&self, path: &Path) -> Result<flex_scene::Scene, ErrorReport> {
        match self {
            Self::Bytes(bytes) => {
                // Model references resolve relative to the scene file; the scene crate
                // rejects absolute paths and `..` before calling the loader.
                let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
                let mut loader = |model: &str| flex_model::load_file(&dir.join(model));
                flex_scene::parse_with_models(bytes, &mut loader)
                    .map_err(|errors| ErrorReport::scene(path, errors))
            }
            Self::IoError(message) => Err(ErrorReport {
                file: path.into(),
                errors: vec![ReportError::File {
                    code: "io_error",
                    path: "",
                    message: message.clone(),
                }],
            }),
        }
    }
}

/// Content polling also detects same-size writes and atomic editor replacements.
/// No I/O occurs unless the host explicitly creates this source.
pub struct SceneFile {
    path: PathBuf,
    observed: Observation,
    pending_since: Option<Instant>,
    next_poll: Instant,
}

impl SceneFile {
    pub fn open(path: PathBuf, now: Instant) -> (Self, Result<flex_scene::Scene, ErrorReport>) {
        let observed = Observation::read(&path);
        let parsed = observed.parse(&path);
        (
            Self {
                path,
                observed,
                pending_since: None,
                next_poll: now + POLL_INTERVAL,
            },
            parsed,
        )
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn deadline(&self) -> Instant {
        self.next_poll
    }

    pub fn poll(&mut self, now: Instant) -> Option<Result<flex_scene::Scene, ErrorReport>> {
        if now < self.next_poll {
            return None;
        }
        self.next_poll = now + POLL_INTERVAL;
        let observed = Observation::read(&self.path);
        if observed != self.observed {
            self.observed = observed;
            self.pending_since = Some(now);
            return None;
        }
        if self
            .pending_since
            .is_some_and(|since| now.saturating_duration_since(since) >= DEBOUNCE)
        {
            self.pending_since = None;
            return Some(self.observed.parse(&self.path));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(args: &[&str]) -> Result<Options, String> {
        Options::parse(args.iter().map(OsString::from))
    }

    #[test]
    fn wasm_plugins_are_opt_in_deny_by_default_and_validated() {
        use flex_plugin_api::{Capabilities, Capability};
        let default = options(&[]).unwrap();
        assert!(default.plugin_wasm.is_empty());
        assert_eq!(default.plugin_wasm_allow, Capabilities::NONE);
        assert!(default.plugin_wasm_fuel.is_none());
        assert!(!default.start_paused);
        assert!(options(&["--start-paused"]).unwrap().start_paused);
        assert!(options(&["--start-paused", "--renderer-probe"]).is_err());

        let denied = options(&["--plugin-wasm", "a.wasm"]).unwrap();
        assert_eq!(denied.plugin_wasm, vec![PathBuf::from("a.wasm")]);
        assert_eq!(denied.plugin_wasm_allow, Capabilities::NONE);

        let granted = options(&[
            "--plugin-wasm",
            "a.wasm",
            "--plugin-wasm",
            "b.wasm",
            "--plugin-wasm-allow",
            "spawn_bodies, read_world",
            "--plugin-wasm-fuel",
            "5000",
        ])
        .unwrap();
        assert_eq!(granted.plugin_wasm.len(), 2);
        assert_eq!(
            granted.plugin_wasm_allow,
            Capabilities::of(&[Capability::SpawnBodies, Capability::ReadWorld])
        );
        assert_eq!(granted.plugin_wasm_fuel, Some(5000));

        let too_many: Vec<&str> =
            std::iter::repeat_n(["--plugin-wasm", "m.wasm"], MAX_WASM_PLUGINS + 1)
                .flatten()
                .collect();
        for args in [
            vec!["--plugin-wasm"],
            vec!["--plugin-wasm", "--tools"],
            vec!["--plugin-wasm-allow", "read_world"],
            vec!["--plugin-wasm-fuel", "10"],
            vec![
                "--plugin-wasm",
                "a.wasm",
                "--plugin-wasm-allow",
                "write_files",
            ],
            vec!["--plugin-wasm", "a.wasm", "--plugin-wasm-allow"],
            vec![
                "--plugin-wasm",
                "a.wasm",
                "--plugin-wasm-allow",
                "read_world",
                "--plugin-wasm-allow",
                "read_world",
            ],
            vec!["--plugin-wasm", "a.wasm", "--plugin-wasm-fuel", "0"],
            vec!["--plugin-wasm", "a.wasm", "--plugin-wasm-fuel", "-1"],
            vec![
                "--plugin-wasm",
                "a.wasm",
                "--plugin-wasm-fuel",
                "1",
                "--plugin-wasm-fuel",
                "2",
            ],
            vec!["--plugin-wasm", "a.wasm", "--renderer-probe"],
            too_many,
        ] {
            assert!(options(&args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn scene_flags_are_opt_in_and_require_physics_and_a_path() {
        let default = options(&[]).unwrap();
        assert!(default.scene.is_none() && default.campaign.is_none() && !default.watch_scene);
        assert!(!default.plugin_demo_gravity);
        assert!(!default.plugin_demo_balance_damper && default.trace.is_none());
        let views = options(&["--plugin-demo-balance-damper", "--trace", "t.json"]).unwrap();
        assert!(views.plugin_demo_balance_damper);
        assert_eq!(views.trace.unwrap(), PathBuf::from("t.json"));
        let enabled = options(&["--watch-scene", "--scene", "my scene.json", "--tools"]).unwrap();
        assert_eq!(enabled.scene.unwrap(), PathBuf::from("my scene.json"));
        assert!(enabled.watch_scene && enabled.tools);
        assert!(
            options(&["--agent-pipe", "demo", "--plugin-demo-gravity"])
                .unwrap()
                .plugin_demo_gravity
        );
        let campaign = options(&["--campaign", "campaign.json", "--tools"]).unwrap();
        assert_eq!(campaign.campaign.unwrap(), PathBuf::from("campaign.json"));
        assert!(campaign.tools);
        for args in [
            vec!["--watch-scene"],
            vec!["--scene"],
            vec!["--scene", "--tools"],
            vec!["--scene", "a", "--scene", "b"],
            vec!["--scene", "a", "--renderer-probe"],
            vec!["--agent-pipe", "a", "--renderer-probe"],
            vec!["--plugin-demo-gravity", "--renderer-probe"],
            vec!["--plugin-demo-balance-damper", "--renderer-probe"],
            vec!["--trace", "t.json", "--renderer-probe"],
            vec!["--trace"],
            vec!["--trace", "--tools"],
            vec!["--trace", "a", "--trace", "b"],
            vec!["--campaign"],
            vec!["--campaign", "--tools"],
            vec!["--campaign", "a", "--campaign", "b"],
            vec!["--campaign", "a", "--scene", "b"],
            vec!["--campaign", "a", "--watch-scene"],
            vec!["--campaign", "a", "--renderer-probe"],
        ] {
            assert!(options(&args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn watcher_debounces_latest_content_and_recovers_from_errors_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        let source = flex_scene::EXAMPLES[0].source;
        std::fs::write(&path, source).unwrap();
        let now = Instant::now();
        let (mut watcher, initial) = SceneFile::open(path.clone(), now);
        initial.unwrap();
        assert!(watcher.poll(now + POLL_INTERVAL).is_none());
        std::fs::write(&path, "{").unwrap();
        assert!(watcher.poll(now + POLL_INTERVAL * 2).is_none());
        std::fs::write(&path, source.replace("\"version\": 1", "\"version\": 2")).unwrap();
        assert!(watcher.poll(now + POLL_INTERVAL * 3).is_none());
        let error = watcher.poll(now + POLL_INTERVAL * 4).unwrap().unwrap_err();
        let json: serde_json::Value = serde_json::from_str(&error.json()).unwrap();
        assert_eq!(json["errors"][0]["code"], "unsupported_version");
        assert_eq!(json["errors"][0]["path"], "/version");
        assert!(watcher.poll(now + POLL_INTERVAL * 5).is_none());
        std::fs::remove_file(&path).unwrap();
        assert!(watcher.poll(now + POLL_INTERVAL * 6).is_none());
        let error = watcher.poll(now + POLL_INTERVAL * 7).unwrap().unwrap_err();
        assert_eq!(
            serde_json::to_value(error).unwrap()["errors"][0]["code"],
            "io_error"
        );
        std::fs::write(&path, flex_scene::EXAMPLES[1].source).unwrap();
        assert!(watcher.poll(now + POLL_INTERVAL * 8).is_none());
        let restored = watcher.poll(now + POLL_INTERVAL * 9).unwrap().unwrap();
        assert_eq!(restored.scenario().boxes.len(), 8);
        assert!(watcher.poll(now + POLL_INTERVAL * 10).is_none());
    }

    #[test]
    fn reads_are_bounded_and_missing_files_report_document_pointer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        let (_, result) = SceneFile::open(path.clone(), Instant::now());
        let report = serde_json::to_value(result.unwrap_err()).unwrap();
        assert_eq!(report["errors"][0]["path"], "");
        std::fs::write(&path, vec![b' '; flex_scene::MAX_SCENE_BYTES + 10]).unwrap();
        let (_, result) = SceneFile::open(path, Instant::now());
        let report = serde_json::to_value(result.unwrap_err()).unwrap();
        assert_eq!(report["errors"][0]["code"], "too_large");
    }

    #[test]
    fn blender_models_resolve_next_to_the_scene_file() {
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("schemas/examples");
        let (_, result) =
            SceneFile::open(examples.join("blender-model.scene.json"), Instant::now());
        let scene = result.unwrap();
        assert_eq!(scene.scenario().static_meshes.len(), 1);
        assert!(scene.scenario().boxes.iter().any(|b| b.mesh.is_some()));

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        std::fs::copy(examples.join("blender-model.scene.json"), &path).unwrap();
        let (_, result) = SceneFile::open(path, Instant::now());
        let report = serde_json::to_value(result.unwrap_err()).unwrap();
        assert_eq!(report["errors"][0]["code"], "model_unavailable");
    }
}
