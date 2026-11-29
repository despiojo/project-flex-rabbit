//! `flex-scene validate <file>`: validates one scene file without a GPU or
//! physics world. Prints a JSON report; exit 0 valid, 1 invalid, 2 usage/IO.

use std::io::Read;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [command, path] if command == "validate" => validate(path),
        _ => {
            eprintln!("usage: flex-scene validate <file.scene.json>");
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
    let (report, code) = match flex_scene::parse(&data) {
        Ok(scene) => (
            serde_json::json!({
                "valid": true,
                "name": scene.name(),
                "bodies": scene.body_ids().len(),
                "joints": scene.joint_ids().len(),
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
