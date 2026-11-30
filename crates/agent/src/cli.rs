//! Command-line options of `flex-mcp`.

use std::path::PathBuf;

use flex_plugin_api::Capabilities;

use crate::wasm::{MAX_WASM_PLUGINS, capability_codes, parse_capabilities};

pub const USAGE: &str = "usage: flex-mcp [--agent-pipe NAME | [--plugin-demo-gravity | --plugin-demo-tools] \
[--plugin-wasm PATH]... [--plugin-wasm-allow CAPS] [--plugin-wasm-fuel N]]";

/// Statically linked example plugin selected at startup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DemoPlugin {
    Gravity,
    Tools,
}

/// Parsed `flex-mcp` arguments. Every plugin is opt-in; WASM modules get no
/// capability beyond `wasm_allow`, which defaults to none.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub pipe: Option<String>,
    pub demo: Option<DemoPlugin>,
    pub wasm: Vec<PathBuf>,
    pub wasm_allow: Capabilities,
    pub wasm_fuel: Option<u64>,
}

impl Options {
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut options = Self::default();
        let mut allow_seen = false;
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let mut value = |what: &str| {
                args.next()
                    .filter(|value| !value.is_empty() && !value.starts_with("--"))
                    .ok_or(format!("{arg} requires {what}"))
            };
            match arg.as_str() {
                "--agent-pipe" => {
                    if options.pipe.is_some() {
                        return Err("duplicate --agent-pipe".into());
                    }
                    options.pipe = Some(value("a name")?);
                }
                "--plugin-demo-gravity" | "--plugin-demo-tools" => {
                    if options.demo.is_some() {
                        return Err("only one --plugin-demo-* flag is allowed".into());
                    }
                    options.demo = Some(if arg == "--plugin-demo-gravity" {
                        DemoPlugin::Gravity
                    } else {
                        DemoPlugin::Tools
                    });
                }
                "--plugin-wasm" => {
                    let path = value("a path")?;
                    if options.wasm.len() == MAX_WASM_PLUGINS {
                        return Err(format!(
                            "--plugin-wasm accepts at most {MAX_WASM_PLUGINS} modules"
                        ));
                    }
                    options.wasm.push(path.into());
                }
                "--plugin-wasm-allow" => {
                    if allow_seen {
                        return Err("duplicate --plugin-wasm-allow".into());
                    }
                    allow_seen = true;
                    let list = value("a capability list")?;
                    options.wasm_allow = parse_capabilities(&list).map_err(|name| {
                        format!(
                            "--plugin-wasm-allow: unknown capability '{name}'; valid: {}",
                            capability_codes()
                        )
                    })?;
                }
                "--plugin-wasm-fuel" => {
                    if options.wasm_fuel.is_some() {
                        return Err("duplicate --plugin-wasm-fuel".into());
                    }
                    let fuel = value("a positive integer")?
                        .parse::<u64>()
                        .ok()
                        .filter(|fuel| *fuel > 0)
                        .ok_or("--plugin-wasm-fuel requires a positive integer")?;
                    options.wasm_fuel = Some(fuel);
                }
                _ => return Err(format!("unexpected argument '{arg}'\n{USAGE}")),
            }
        }
        if (allow_seen || options.wasm_fuel.is_some()) && options.wasm.is_empty() {
            return Err(
                "--plugin-wasm-allow and --plugin-wasm-fuel require --plugin-wasm PATH".into(),
            );
        }
        if options.pipe.is_some() && (options.demo.is_some() || !options.wasm.is_empty()) {
            return Err(
                "--agent-pipe is incompatible with plugin flags; the live application loads its own"
                    .into(),
            );
        }
        Ok(options)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flex_plugin_api::Capability;

    fn parse(args: &[&str]) -> Result<Options, String> {
        Options::parse(args.iter().map(|arg| arg.to_string()))
    }

    #[test]
    fn plugins_are_opt_in_and_deny_by_default() {
        assert_eq!(parse(&[]).unwrap(), Options::default());
        let denied = parse(&["--plugin-wasm", "a.wasm"]).unwrap();
        assert_eq!(denied.wasm, vec![PathBuf::from("a.wasm")]);
        assert_eq!(denied.wasm_allow, Capabilities::NONE);
        assert_eq!(denied.wasm_fuel, None);
        let granted = parse(&[
            "--plugin-demo-tools",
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
        assert_eq!(granted.demo, Some(DemoPlugin::Tools));
        assert_eq!(granted.wasm.len(), 2);
        assert_eq!(
            granted.wasm_allow,
            Capabilities::of(&[Capability::SpawnBodies, Capability::ReadWorld])
        );
        assert_eq!(granted.wasm_fuel, Some(5000));
        assert_eq!(
            parse(&["--agent-pipe", "flex"]).unwrap().pipe.as_deref(),
            Some("flex")
        );
    }

    #[test]
    fn invalid_combinations_are_rejected() {
        let too_many: Vec<_> =
            std::iter::repeat_n(["--plugin-wasm", "m.wasm"], MAX_WASM_PLUGINS + 1)
                .flatten()
                .collect();
        assert!(parse(&too_many).is_err());
        for args in [
            vec!["--plugin-wasm"],
            vec!["--plugin-wasm", ""],
            vec!["--plugin-wasm", "--plugin-wasm-fuel"],
            vec!["--plugin-wasm-allow", "read_world"],
            vec!["--plugin-wasm-fuel", "10"],
            vec!["--plugin-wasm", "a.wasm", "--plugin-wasm-allow", "fly"],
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
                "1",
            ],
            vec!["--plugin-demo-gravity", "--plugin-demo-tools"],
            vec!["--agent-pipe", "flex", "--plugin-wasm", "a.wasm"],
            vec!["--agent-pipe", "flex", "--plugin-demo-gravity"],
            vec!["--agent-pipe"],
            vec!["--tools"],
        ] {
            assert!(parse(&args).is_err(), "{args:?}");
        }
    }
}
