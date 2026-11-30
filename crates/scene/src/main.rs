//! `flex-scene validate <file>` and `validate-campaign <file>` validate scene
//! files without a GPU or physics world. Model references resolve relative to
//! the scene file.
//! Prints a JSON report; exit 0 valid, 1 invalid, 2 usage/IO.

use std::io::Read;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [command, path] if command == "validate" => validate(path),
        [command, path] if command == "validate-campaign" => validate_campaign(path),
        _ => {
            eprintln!(
                "usage: flex-scene validate <file.scene.json> | validate-campaign <file.campaign.json>"
            );
            ExitCode::from(2)
        }
    }
}

fn validate(path: &str) -> ExitCode {
    let mut data = Vec::new();
    let read = std::fs::File::open(path).and_then(|file| {
        file.take(flex_scene::MAX_SCENE_BYTES as u64 + 1)
            .read_to_end(&mut data)
    });
    if let Err(e) = read {
        eprintln!("cannot read {path}: {e}");
        return ExitCode::from(2);
    }
    let dir = std::path::Path::new(path)
        .parent()
        .unwrap_or(std::path::Path::new(""))
        .to_path_buf();
    let mut loader = |model: &str| flex_model::load_file(&dir.join(model));
    let (report, code) = match flex_scene::parse_with_models(&data, &mut loader) {
        Ok(scene) => (
            serde_json::json!({
                "valid": true,
                "name": scene.name(),
                "bodies": scene.body_ids().len(),
                "joints": scene.joint_ids().len(),
                "meshes": scene.scenario().static_meshes.len(),
            }),
            ExitCode::SUCCESS,
        ),
        Err(errors) => (
            serde_json::json!({ "valid": false, "errors": errors }),
            ExitCode::from(1),
        ),
    };
    println!("{report}");
    code
}

fn validate_campaign(path: &str) -> ExitCode {
    let (report, code) = match flex_scene::load_campaign(std::path::Path::new(path)) {
        Ok(campaign) => (
            serde_json::json!({
                "valid": true,
                "name": campaign.name,
                "levels": campaign.levels.len(),
            }),
            ExitCode::SUCCESS,
        ),
        Err(errors) => (
            serde_json::json!({ "valid": false, "errors": errors }),
            ExitCode::from(1),
        ),
    };
    println!("{report}");
    code
}
