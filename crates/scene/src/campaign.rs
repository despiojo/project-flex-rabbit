use crate::{ErrorCode, MAX_NAME_CHARS, MAX_SCENE_BYTES, SceneError, parse};
use serde_json::Value;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

const FORMAT: &str = "flex-campaign";
const VERSION: u64 = 1;
const MAX_LEVELS: usize = 16;

#[derive(Clone, Debug, PartialEq)]
pub struct Campaign {
    pub name: String,
    /// Validated scene paths resolved relative to the campaign document.
    pub levels: Vec<PathBuf>,
}

fn error(code: ErrorCode, path: impl Into<String>, message: impl Into<String>) -> SceneError {
    SceneError {
        code,
        path: path.into(),
        message: message.into(),
    }
}

fn read_limited(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_SCENE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn pointer_part(part: &str) -> String {
    part.replace('~', "~0").replace('/', "~1")
}

fn level_pointer(index: usize, suffix: &str) -> String {
    format!("/levels/{index}{suffix}")
}

/// Reads and validates a campaign document and each relative scene it names.
pub fn load_campaign(path: &Path) -> Result<Campaign, Vec<SceneError>> {
    let bytes = read_limited(path).map_err(|e| {
        vec![error(
            ErrorCode::FileUnavailable,
            "",
            format!("cannot read campaign: {e}"),
        )]
    })?;
    if bytes.len() > MAX_SCENE_BYTES {
        return Err(vec![error(
            ErrorCode::TooLarge,
            "",
            format!("campaign exceeds {MAX_SCENE_BYTES} bytes"),
        )]);
    }
    let document: Value = serde_json::from_slice(&bytes).map_err(|e| {
        vec![error(
            ErrorCode::InvalidJson,
            "",
            format!("invalid campaign JSON: {e}"),
        )]
    })?;
    let Some(object) = document.as_object() else {
        return Err(vec![error(
            ErrorCode::InvalidJson,
            "",
            "campaign must be a JSON object",
        )]);
    };

    for key in object.keys() {
        if !matches!(key.as_str(), "format" | "version" | "name" | "levels") {
            return Err(vec![error(
                ErrorCode::InvalidJson,
                format!("/{}", pointer_part(key)),
                format!("unknown campaign field {key:?}"),
            )]);
        }
    }

    match object.get("format").and_then(Value::as_str) {
        Some(FORMAT) => {}
        Some(_) => {
            return Err(vec![error(
                ErrorCode::UnsupportedFormat,
                "/format",
                format!("expected {FORMAT:?}"),
            )]);
        }
        None => {
            return Err(vec![error(
                ErrorCode::InvalidJson,
                "/format",
                "format must be a string",
            )]);
        }
    }
    match object.get("version").and_then(Value::as_u64) {
        Some(VERSION) => {}
        Some(_) => {
            return Err(vec![error(
                ErrorCode::UnsupportedVersion,
                "/version",
                format!("expected version {VERSION}"),
            )]);
        }
        None => {
            return Err(vec![error(
                ErrorCode::InvalidJson,
                "/version",
                "version must be a non-negative integer",
            )]);
        }
    }

    let name = object
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty() && name.chars().count() <= MAX_NAME_CHARS)
        .ok_or_else(|| {
            vec![error(
                ErrorCode::InvalidValue,
                "/name",
                format!("name must contain 1 to {MAX_NAME_CHARS} characters"),
            )]
        })?
        .to_owned();

    let levels = object
        .get("levels")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            vec![error(
                ErrorCode::InvalidJson,
                "/levels",
                "levels must be an array",
            )]
        })?;
    if levels.is_empty() || levels.len() > MAX_LEVELS {
        return Err(vec![error(
            ErrorCode::LimitExceeded,
            "/levels",
            format!("campaign must contain 1 to {MAX_LEVELS} levels"),
        )]);
    }

    let base = path.parent().unwrap_or_else(|| Path::new(""));
    let mut resolved_levels = Vec::with_capacity(levels.len());
    for (index, value) in levels.iter().enumerate() {
        let pointer = level_pointer(index, "");
        let Some(relative) = value.as_str() else {
            return Err(vec![error(
                ErrorCode::InvalidJson,
                pointer,
                "level path must be a string",
            )]);
        };
        let relative_path = Path::new(relative);
        if relative.is_empty()
            || relative_path.is_absolute()
            || relative_path
                .components()
                .any(|component| matches!(component, Component::ParentDir | Component::Prefix(_)))
        {
            return Err(vec![error(
                ErrorCode::InvalidValue,
                pointer,
                "level path must be relative and contain no parent component",
            )]);
        }
        let level_path = base.join(relative_path);
        let level_bytes = read_limited(&level_path).map_err(|e| {
            vec![error(
                ErrorCode::FileUnavailable,
                level_pointer(index, ""),
                format!("cannot read level scene: {e}"),
            )]
        })?;
        if level_bytes.len() > MAX_SCENE_BYTES {
            return Err(vec![error(
                ErrorCode::TooLarge,
                level_pointer(index, ""),
                format!("scene exceeds {MAX_SCENE_BYTES} bytes"),
            )]);
        }
        let scene = parse(&level_bytes).map_err(|errors| {
            errors
                .into_iter()
                .map(|scene_error| {
                    error(
                        scene_error.code,
                        level_pointer(index, &scene_error.path),
                        format!("level scene: {}", scene_error.message),
                    )
                })
                .collect::<Vec<_>>()
        })?;
        if scene.player().is_none() || scene.gameplay().is_none() {
            return Err(vec![error(
                ErrorCode::InvalidValue,
                level_pointer(index, ""),
                "each campaign level must declare a player and gameplay rules",
            )]);
        }
        resolved_levels.push(level_path);
    }

    Ok(Campaign {
        name,
        levels: resolved_levels,
    })
}
