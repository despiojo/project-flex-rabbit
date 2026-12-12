//! AG-12 en Vulkan: la aplicación real rechaza capturar en marcha y, pausada,
//! renderiza y lee color y profundidad sin avanzar la física.
#![cfg(windows)]

use serde_json::{Value, json};
use std::{
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// Color de limpieza del renderer (0.035, 0.055, 0.09) codificado en sRGB.
const CLEAR_SRGB: [u8; 3] = [53, 66, 85];

struct App(Child);

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn request(pipe: &str, tool: &str, arguments: Value) -> std::io::Result<Value> {
    let message = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": tool, "arguments": arguments}});
    let reply = flex_agent::pipe::exchange(pipe, message)?
        .ok_or_else(|| std::io::Error::other("sin respuesta"))?;
    Ok(reply["result"].clone())
}

fn text(result: &Value, index: usize) -> Value {
    serde_json::from_str(result["content"][index]["text"].as_str().unwrap()).unwrap()
}

fn error_code(result: &Value) -> Option<String> {
    (result["isError"] == true).then(|| text(result, 0)["error"]["code"].as_str().unwrap().into())
}

fn steps(pipe: &str) -> u64 {
    text(&request(pipe, "sim_state", json!({})).unwrap(), 0)["diagnostics"]["steps"]
        .as_u64()
        .unwrap()
}

fn base64_decode(text: &str) -> Vec<u8> {
    let value = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => panic!("base64 inválido: {c}"),
    };
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    for quad in text.as_bytes().chunks(4) {
        let data: Vec<u8> = quad.iter().copied().filter(|&c| c != b'=').collect();
        let n = data
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &c)| n | u32::from(value(c)) << (18 - 6 * i));
        out.extend((0..data.len() - 1).map(|i| (n >> (16 - 8 * i)) as u8));
    }
    out
}

/// Decodifica el PNG que emite `encode_png_rgba`: IDAT con bloques deflate
/// almacenados y filtro 0 en cada fila.
fn decode_png(png: &[u8]) -> (u32, u32, Vec<u8>) {
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let (mut at, mut size, mut zlib) = (8, (0, 0), Vec::new());
    while at < png.len() {
        let len = u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
        let data = &png[at + 8..at + 8 + len];
        match &png[at + 4..at + 8] {
            b"IHDR" => {
                assert_eq!(&data[8..], [8, 6, 0, 0, 0], "RGBA8 sin entrelazado");
                size = (
                    u32::from_be_bytes(data[..4].try_into().unwrap()),
                    u32::from_be_bytes(data[4..8].try_into().unwrap()),
                );
            }
            b"IDAT" => zlib.extend_from_slice(data),
            _ => {}
        }
        at += 12 + len;
    }
    let (mut at, mut raw) = (2, Vec::new());
    loop {
        let last = zlib[at] & 1 == 1;
        assert_eq!(zlib[at] & 6, 0, "bloque deflate almacenado");
        let len = u16::from_le_bytes([zlib[at + 1], zlib[at + 2]]) as usize;
        raw.extend_from_slice(&zlib[at + 5..at + 5 + len]);
        at += 5 + len;
        if last {
            break;
        }
    }
    let row = size.0 as usize * 4;
    assert_eq!(raw.len(), (row + 1) * size.1 as usize);
    let rgba = raw
        .chunks_exact(row + 1)
        .flat_map(|line| {
            assert_eq!(line[0], 0, "filtro PNG");
            line[1..].to_vec()
        })
        .collect();
    (size.0, size.1, rgba)
}

#[test]
#[ignore = "necesita Vulkan y un escritorio interactivo"]
fn sponge_changes_paused_vulkan_pixels_without_changing_physics() {
    let pipe = format!("flex-sponge-test-{}", std::process::id());
    let _app = App(Command::new(env!("CARGO_BIN_EXE_project-flex-rabbit"))
        .args(["--agent-pipe", &pipe, "--start-paused"])
        .stdout(Stdio::null())
        .spawn()
        .unwrap());
    let deadline = Instant::now() + Duration::from_secs(30);
    while request(&pipe, "sim_state", json!({})).is_err() {
        assert!(Instant::now() < deadline, "aplicación live no disponible");
        thread::sleep(Duration::from_millis(100));
    }
    let call = |tool: &str, arguments: Value| {
        let result = request(&pipe, tool, arguments).unwrap();
        assert!(error_code(&result).is_none(), "{tool}: {result}");
        result
    };
    let capture = || {
        let result = call("frame_capture", json!({"max_side": 256}));
        decode_png(&base64_decode(
            result["content"][0]["data"].as_str().unwrap(),
        ))
    };
    let run = |appearance| {
        call(
            "sim_load_scene",
            json!({"scene": {
                "format": "flex-scene", "version": 1,
                "bodies": [{"id": "player", "center": [0.0, 0.5, 0.0]}],
                "player": {"body": "player", "appearance": appearance, "start_abilities": ["squeeze"]}
            }}),
        );
        call("sim_step", json!({"steps": 30}));
        let before = capture();
        call(
            "sim_control",
            json!({"move_x": 0.0, "jump": false, "squeeze": true}),
        );
        call("sim_step", json!({"steps": 20}));
        let state = call("sim_state", json!({}));
        let after = capture();
        assert_eq!(call("sim_state", json!({})), state);
        (state, before, after)
    };
    let (box_state, _, rigid) = run("box");
    let (sponge_state, rest, squeezed) = run("sponge");
    assert_eq!(
        text(&box_state, 0)["boxes"],
        text(&sponge_state, 0)["boxes"]
    );
    assert_eq!(
        text(&box_state, 0)["controller"],
        text(&sponge_state, 0)["controller"]
    );
    let purple_height = |image: &(u32, u32, Vec<u8>)| {
        image
            .2
            .chunks_exact(image.0 as usize * 4)
            .filter(|row| {
                row.as_chunks::<4>()
                    .0
                    .iter()
                    .any(|&[r, g, b, _]| r > g.saturating_add(12) && b > r.saturating_add(12))
            })
            .count()
    };
    let (rest, squeezed) = (purple_height(&rest), purple_height(&squeezed));
    assert_eq!(purple_height(&rigid), 0);
    assert!(
        squeezed > 0 && squeezed + 3 < rest,
        "rest={rest}, squeezed={squeezed}"
    );
    println!("filas lila: reposo={rest}, squeeze={squeezed}");
    if let Ok(path) = std::env::var("FLEX_SPONGE_RECORD") {
        call(
            "frame_record",
            json!({"action": "start", "path": path, "every_steps": 2, "max_side": 640}),
        );
        for (ticks, jump, squeeze) in [
            (30, false, false),
            (18, true, false),
            (60, false, false),
            (24, false, true),
        ] {
            call(
                "sim_control",
                json!({"move_x": 0.0, "jump": jump, "squeeze": squeeze}),
            );
            call("sim_step", json!({"steps": ticks}));
            let state = text(&call("sim_state", json!({})), 0);
            assert_eq!(state["controller"]["jumps"], json!(u64::from(ticks != 30)));
            assert_eq!(state["controller"]["grounded"], json!(!jump), "{state}");
        }
        call("frame_record", json!({"action": "stop"}));
    }
}

#[test]
#[ignore = "necesita Vulkan y un escritorio interactivo"]
fn jelly_skin_lands_and_melts_in_vulkan_from_rapier_particles() {
    let pipe = format!("flex-jelly-test-{}", std::process::id());
    let _app = App(Command::new(env!("CARGO_BIN_EXE_project-flex-rabbit"))
        .args(["--agent-pipe", &pipe, "--start-paused"])
        .stdout(Stdio::null())
        .spawn()
        .unwrap());
    let deadline = Instant::now() + Duration::from_secs(30);
    while request(&pipe, "sim_state", json!({})).is_err() {
        assert!(Instant::now() < deadline, "aplicación live no disponible");
        thread::sleep(Duration::from_millis(100));
    }
    let call = |tool: &str, arguments: Value| {
        let result = request(&pipe, tool, arguments).unwrap();
        assert!(error_code(&result).is_none(), "{tool}: {result}");
        result
    };
    let advance = |mut ticks: u32| {
        while ticks > 0 {
            let chunk = ticks.min(60);
            call("sim_step", json!({"steps": chunk}));
            ticks -= chunk;
        }
    };
    let capture = || {
        let result = call("frame_capture", json!({"max_side": 256}));
        decode_png(&base64_decode(
            result["content"][0]["data"].as_str().unwrap(),
        ))
    };
    // Filas y columnas con píxeles del color de la piel (verde o azul).
    let extent = |image: &(u32, u32, Vec<u8>), liquid: bool| {
        let width = image.0 as usize;
        let skin = |&[r, g, b, _]: &[u8; 4]| {
            if liquid {
                b > g.saturating_add(20) && b > r.saturating_add(60)
            } else {
                g > r.saturating_add(40) && g > b.saturating_add(20)
            }
        };
        let rows = image
            .2
            .chunks_exact(width * 4)
            .filter(|row| row.as_chunks::<4>().0.iter().any(skin))
            .count();
        let columns = (0..width)
            .filter(|&x| {
                image
                    .2
                    .chunks_exact(width * 4)
                    .any(|row| skin(&row[x * 4..x * 4 + 4].try_into().unwrap()))
            })
            .count();
        (rows, columns)
    };
    let load = |appearance: &str| {
        call(
            "sim_load_scene",
            json!({"scene": {
                "format": "flex-scene", "version": 1,
                "bodies": [{"id": "player", "center": [0.0, 2.5, 0.0],
                    "shape": {"type": "box", "half_extents": [0.3, 0.5, 0.3]}, "ccd": true}],
                "player": {"body": "player", "appearance": appearance},
                "camera": {"follow": true, "bounds_x": [-20.0, 20.0], "dead_zone_x": 0.5}
            }}),
        );
    };
    load("box");
    advance(120);
    assert_eq!(extent(&capture(), false).0, 0);
    load("jelly");
    advance(36);
    let mut squash = usize::MAX;
    for _ in 0..14 {
        advance(1);
        squash = squash.min(extent(&capture(), false).0);
    }
    advance(120);
    let rest = extent(&capture(), false);
    let state = text(&call("sim_state", json!({})), 0);
    let touching = state["soft_body"]["particles"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["touching"] == true)
        .count();
    assert!(touching >= 3, "{state}");
    call("sim_set_abilities", json!({"melt": true}));
    call(
        "sim_control",
        json!({"move_x": 0.0, "jump": false, "melt": true}),
    );
    advance(150);
    let state = text(&call("sim_state", json!({})), 0);
    assert_eq!(state["controller"]["liquid"], true);
    let puddle = extent(&capture(), true);
    println!(
        "piel: reposo filas={} columnas={}, aplastada filas={squash}, charco filas={} columnas={}",
        rest.0, rest.1, puddle.0, puddle.1
    );
    assert!(
        rest.0 > 0 && squash + 3 < rest.0,
        "rest={rest:?} squash={squash}"
    );
    assert!(
        puddle.0 * 2 < rest.0 && puddle.1 > rest.1 + 5,
        "{puddle:?} {rest:?}"
    );
    if let Ok(path) = std::env::var("FLEX_JELLY_RECORD") {
        load("jelly");
        call("sim_set_abilities", json!({"melt": true}));
        call(
            "frame_record",
            json!({"action": "start", "path": path, "every_steps": 2, "max_side": 640}),
        );
        for (ticks, move_x, jump, melt) in [
            (90, 0.0, false, false),
            (45, 1.0, false, false),
            (40, 1.0, true, false),
            (50, 0.0, false, false),
            (100, 0.0, false, true),
            (50, -1.0, false, true),
            (80, 0.0, false, false),
        ] {
            call(
                "sim_control",
                json!({"move_x": move_x, "jump": jump, "melt": melt}),
            );
            advance(ticks);
        }
        call("frame_record", json!({"action": "stop"}));
    }
}

#[test]
#[ignore = "necesita Vulkan y un escritorio interactivo"]
fn live_plugin_is_opt_in_and_runs_during_recorded_steps() {
    let dir = tempfile::tempdir().unwrap();
    for enabled in [false, true] {
        let pipe = format!("flex-plugin-test-{}-{enabled}", std::process::id());
        let mut command = Command::new(env!("CARGO_BIN_EXE_project-flex-rabbit"));
        command
            .args(["--agent-pipe", &pipe])
            .current_dir(dir.path())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit());
        if enabled {
            command.arg("--plugin-demo-gravity");
        }
        let app = App(command.spawn().unwrap());
        let deadline = Instant::now() + Duration::from_secs(30);
        while request(&pipe, "sim_state", json!({})).is_err() {
            assert!(Instant::now() < deadline, "aplicación live no disponible");
            thread::sleep(Duration::from_millis(100));
        }
        let call = |tool: &str, arguments: Value| {
            let result = request(&pipe, tool, arguments).unwrap();
            assert!(error_code(&result).is_none(), "{tool}: {result}");
            text(&result, 0)
        };
        call("sim_pause", json!({"paused": true}));
        call("sim_configure", json!({"gravity": [0.0, -7.0, 0.0]}));
        let before = steps(&pipe);
        let report = call("sim_step", json!({"steps": 2}));
        assert_eq!(report["steps_completed"], 2);
        assert_eq!(steps(&pipe), before + 2);
        let state = call("sim_state", json!({}));
        assert_eq!(
            state["gravity"],
            if enabled {
                json!([0.0, -4.0, 0.0])
            } else {
                json!([0.0, -7.0, 0.0])
            }
        );
        if enabled {
            assert_eq!(report["plugin_events"], json!([]));
            assert_eq!(report["plugin_events_omitted"], 0);

            call("sim_reset", json!({}));
            assert_eq!(steps(&pipe), 0);
            call("sim_configure", json!({"gravity": [0.0, -7.0, 0.0]}));
            let deadline = Instant::now() + Duration::from_secs(30);
            loop {
                let result = request(
                    &pipe,
                    "frame_record",
                    json!({"action": "start", "path": "plugin-live.png", "every_steps": 2, "max_side": 128}),
                )
                .unwrap();
                match error_code(&result).as_deref() {
                    None => break,
                    Some("window_not_visible") if Instant::now() < deadline => {
                        thread::sleep(Duration::from_millis(100));
                    }
                    Some(code) => panic!("no se pudo iniciar la grabación: {code}: {result}"),
                }
            }
            let before = steps(&pipe);
            let recorded = call("sim_step", json!({"steps": 4}));
            assert_eq!(steps(&pipe), before + 4);
            assert_eq!(recorded["plugin_events"], json!([]));
            assert_eq!(recorded["plugin_events_omitted"], 0);
            assert_eq!(recorded["recording"]["frames"], 3);
            assert_eq!(
                call("sim_state", json!({}))["gravity"],
                json!([0.0, -4.0, 0.0])
            );
            let finished = call("frame_record", json!({"action": "stop"}));
            assert_eq!(finished["format"], "apng");
            assert_eq!(finished["frames"], 3);
            let bytes = std::fs::read(dir.path().join("plugin-live.png")).unwrap();
            assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
            assert!(bytes.windows(4).any(|chunk| chunk == b"acTL"));
        } else {
            assert!(report.get("plugin_events").is_none());
            assert!(report.get("plugin_events_omitted").is_none());
        }
        drop(app);
    }
}

#[test]
#[ignore = "necesita Vulkan y un escritorio interactivo"]
fn live_measurements_read_actual_memory_without_starting_pacing_or_stepping() {
    let pipe = format!("flex-measurements-test-{}", std::process::id());
    let app = App(Command::new(env!("CARGO_BIN_EXE_project-flex-rabbit"))
        .args(["--agent-pipe", &pipe])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap());
    let deadline = Instant::now() + Duration::from_secs(30);
    while request(&pipe, "sim_state", json!({})).is_err() {
        assert!(Instant::now() < deadline, "aplicación live no disponible");
        thread::sleep(Duration::from_millis(100));
    }
    request(&pipe, "sim_pause", json!({"paused": true})).unwrap();
    let before = text(&request(&pipe, "sim_state", json!({})).unwrap(), 0);
    for method in ["resources/list", "resources/templates/list"] {
        let reply =
            flex_agent::pipe::exchange(&pipe, json!({"jsonrpc": "2.0", "id": 2, "method": method}))
                .unwrap()
                .unwrap();
        assert!(reply.get("error").is_none(), "{reply}");
        if method == "resources/list" {
            assert_eq!(
                reply["result"]["resources"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|r| r["uri"].as_str().unwrap().starts_with("measurements://"))
                    .count(),
                2
            );
        } else {
            assert_eq!(reply["result"]["resourceTemplates"], json!([]));
        }
    }
    let read =
        |uri: &str| {
            let reply = flex_agent::pipe::exchange(&pipe,
            json!({"jsonrpc": "2.0", "id": 3, "method": "resources/read", "params": {"uri": uri}}))
            .unwrap().unwrap();
            assert!(reply.get("error").is_none(), "{reply}");
            let content = &reply["result"]["contents"][0];
            assert_eq!(content["uri"], uri);
            assert_eq!(content["mimeType"], "application/json");
            let text = content["text"].as_str().unwrap();
            assert!(text.len() <= flex_agent::measurements::MAX_RESOURCE_BYTES);
            serde_json::from_str::<Value>(text).unwrap()
        };
    for _ in 0..3 {
        let pacing = read(flex_agent::measurements::PACING_URI);
        assert_eq!(pacing["status"], "not_started");
        assert!(pacing["active"].is_null() && pacing["last_report"].is_null());
        assert_eq!(pacing["process_id"], app.0.id());
        let memory = read(flex_agent::measurements::MEMORY_URI);
        assert_eq!(memory["source"], "live");
        assert_eq!(memory["process_id"], app.0.id(), "no mide el proxy MCP");
        assert_eq!(memory["units"], "bytes");
        assert!(memory["working_set_bytes"].as_u64().unwrap() > 0);
        assert!(memory["private_commit_bytes"].as_u64().unwrap() > 0);
        eprintln!("AG-13: {memory}");
    }
    assert_eq!(
        text(&request(&pipe, "sim_state", json!({})).unwrap(), 0),
        before
    );
    drop(app);
}

#[test]
#[ignore = "necesita Vulkan y un escritorio interactivo"]
fn live_scene_load_updates_render_and_rebuilds_joints_over_the_pipe() {
    let pipe = format!("flex-live-scene-test-{}", std::process::id());
    let _app = App(Command::new(env!("CARGO_BIN_EXE_project-flex-rabbit"))
        .args(["--agent-pipe", &pipe])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap());
    let deadline = Instant::now() + Duration::from_secs(30);
    while request(&pipe, "sim_state", json!({})).is_err() {
        assert!(Instant::now() < deadline, "aplicación live no disponible");
        thread::sleep(Duration::from_millis(100));
    }
    let paused = request(&pipe, "sim_pause", json!({"paused": true})).unwrap();
    assert_eq!(paused["isError"], false, "{paused}");
    let state = || text(&request(&pipe, "sim_state", json!({})).unwrap(), 0);
    let capture = || loop {
        let result = request(
            &pipe,
            "frame_capture",
            json!({"max_side": 128, "include_depth": false}),
        )
        .unwrap();
        match error_code(&result).as_deref() {
            None => {
                let png = base64_decode(result["content"][0]["data"].as_str().unwrap());
                break decode_png(&png);
            }
            Some("window_not_visible") if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(100));
            }
            Some(code) => panic!("captura live falló con {code}: {result}"),
        }
    };
    let before = capture();
    let loaded = request(
        &pipe,
        "sim_load_scene",
        json!({"example": "two-link-chain"}),
    )
    .unwrap();
    assert_eq!(loaded["isError"], false, "{loaded}");
    let loaded = text(&loaded, 0);
    assert_eq!(loaded["scene"]["body_ids"], json!(["link_a", "link_b"]));
    assert_eq!(loaded["scene"]["joint_ids"], json!(["shoulder", "elbow"]));
    assert_eq!(loaded["scene"]["joint_count"], 2);
    let initial = state();
    let after = capture();
    assert_eq!((before.0, before.1), (after.0, after.1));
    let changed_pixels = before
        .2
        .as_chunks::<4>()
        .0
        .iter()
        .zip(after.2.as_chunks::<4>().0.iter())
        .filter(|(a, b)| (0..3).any(|i| a[i].abs_diff(b[i]) >= 8))
        .count();
    assert!(
        changed_pixels >= 25,
        "solo cambiaron {changed_pixels} píxeles"
    );
    assert_eq!(state(), initial, "capturar no avanza la física");

    let rejected = request(
        &pipe,
        "sim_load_scene",
        json!({"scene": {"format": "flex-scene", "version": 2}}),
    )
    .unwrap();
    assert_eq!(error_code(&rejected).as_deref(), Some("invalid_scene"));
    assert_eq!(state(), initial, "la escena inválida no cambia el mundo");
    let stepped = request(&pipe, "sim_step", json!({"steps": 60})).unwrap();
    assert_eq!(stepped["isError"], false, "{stepped}");
    let report = text(&stepped, 0);
    assert_eq!(report["steps_completed"], 60);
    assert_eq!(report["diagnostics"]["fault"], Value::Null);
    let stepped_state = state();
    assert!(
        stepped_state["boxes"][0]["pose"]["translation"][1]
            .as_f64()
            .unwrap()
            > 2.9
    );
    request(&pipe, "sim_reset", json!({})).unwrap();
    assert_eq!(state(), initial, "reset reconstruye la escena y sus joints");
    let repeated = request(&pipe, "sim_step", json!({"steps": 60})).unwrap();
    assert_eq!(repeated["isError"], false, "{repeated}");
    assert_eq!(
        state(),
        stepped_state,
        "reset conserva el movimiento articulado"
    );
    eprintln!(
        "AG-24: {changed_pixels} píxeles diferentes a {}x{}; informe de 60 pasos: {report}",
        after.0, after.1
    );
}

#[test]
#[ignore = "necesita Vulkan y un escritorio interactivo: cargo test --test live_capture -- --ignored"]
fn scene_file_startup_and_paused_hot_reload_are_transactional() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("editable.scene.json");
    let stderr = dir.path().join("stderr.jsonl");
    let document = |count: usize| {
        serde_json::to_vec(&json!({
            "format": "flex-scene", "version": 1,
            "bodies": (0..count).map(|i| json!({
                "id": format!("box{i}"), "center": [i as f32 * 2.0, 3.0, 0.0]
            })).collect::<Vec<_>>()
        }))
        .unwrap()
    };
    std::fs::write(&path, document(2)).unwrap();
    let pipe = format!("flex-scene-test-{}", std::process::id());
    let spawn = |watch: bool| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_project-flex-rabbit"));
        command.args(["--agent-pipe", &pipe, "--scene"]);
        command.arg(&path);
        if watch {
            command.args(["--watch-scene", "--tools"]);
        }
        App(command
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .stdout(Stdio::null())
            .stderr(std::fs::File::create(&stderr).unwrap())
            .spawn()
            .unwrap())
    };
    let state = || text(&request(&pipe, "sim_state", json!({})).unwrap(), 0);
    let wait_for = |predicate: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !predicate() {
            assert!(Instant::now() < deadline, "el estado live no llegó");
            thread::sleep(Duration::from_millis(100));
        }
    };
    let app = spawn(true);
    wait_for(&|| request(&pipe, "sim_state", json!({})).is_ok());
    request(&pipe, "sim_pause", json!({"paused": true})).unwrap();
    assert_eq!(state()["box_count"], 2, "--scene carga al arrancar");
    std::fs::write(&path, document(3)).unwrap();
    wait_for(&|| state()["box_count"] == 3);
    thread::sleep(Duration::from_millis(800));
    let valid = state();
    assert_eq!(valid["diagnostics"]["steps"], 0, "conserva la pausa");
    std::fs::write(&path, br#"{"format":"flex-scene","version":2}"#).unwrap();
    wait_for(&|| {
        std::fs::read_to_string(&stderr)
            .unwrap()
            .contains("unsupported_version")
    });
    thread::sleep(Duration::from_millis(800));
    assert_eq!(state(), valid, "el archivo inválido no cambia el mundo");
    let reports = std::fs::read_to_string(&stderr).unwrap();
    let errors: Vec<Value> = reports
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .collect();
    assert_eq!(errors.len(), 1, "el mismo error no se repite");
    assert_eq!(errors[0]["errors"][0]["code"], "unsupported_version");
    assert_eq!(errors[0]["errors"][0]["path"], "/version");
    std::fs::write(&path, document(4)).unwrap();
    wait_for(&|| state()["box_count"] == 4);
    thread::sleep(Duration::from_millis(800));
    assert_eq!(state()["diagnostics"]["steps"], 0);
    drop(app);

    let app = spawn(false);
    wait_for(&|| request(&pipe, "sim_state", json!({})).is_ok());
    request(&pipe, "sim_pause", json!({"paused": true})).unwrap();
    assert_eq!(state()["box_count"], 4);
    std::fs::write(&path, document(5)).unwrap();
    thread::sleep(Duration::from_millis(1000));
    assert_eq!(state()["box_count"], 4, "sin watcher no hay recarga");
    drop(app);
}

#[test]
#[ignore = "necesita Vulkan y un escritorio interactivo: cargo test --test live_capture -- --ignored"]
fn paused_live_capture_reads_back_rendered_color_and_depth() {
    let pipe = format!("flex-capture-test-{}", std::process::id());
    let _app = App(Command::new(env!("CARGO_BIN_EXE_project-flex-rabbit"))
        .args(["--agent-pipe", &pipe])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap());
    let deadline = Instant::now() + Duration::from_secs(30);
    while request(&pipe, "sim_state", json!({})).is_err() {
        assert!(Instant::now() < deadline, "la tubería live no apareció");
        thread::sleep(Duration::from_millis(100));
    }

    request(&pipe, "sim_pause", json!({"paused": false})).unwrap();
    let running = request(&pipe, "frame_capture", json!({})).unwrap();
    assert_eq!(error_code(&running).as_deref(), Some("simulation_running"));

    request(&pipe, "sim_pause", json!({"paused": true})).unwrap();
    let before = steps(&pipe);
    let result = loop {
        let result = request(&pipe, "frame_capture", json!({})).unwrap();
        match error_code(&result).as_deref() {
            None => break result,
            Some("window_not_visible") if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(100));
            }
            Some(code) => panic!("la captura pausada falló con {code}: {result}"),
        }
    };
    assert_eq!(steps(&pipe), before, "la captura no debe avanzar la física");

    let summary = text(&result, 1);
    assert_eq!(summary["source"], "live");
    assert_eq!(summary["physics"]["paused"], true);
    assert_eq!(summary["physics"]["steps"], before);
    assert_eq!(result["content"][0]["mimeType"], "image/png");
    let (width, height, rgba) = decode_png(&base64_decode(
        result["content"][0]["data"].as_str().unwrap(),
    ));
    assert_eq!(summary["width"], width);
    assert_eq!(summary["height"], height);
    assert!(width.max(height) <= 256 && width.min(height) > 0);

    let depth_bytes = base64_decode(summary["depth"]["data"].as_str().unwrap());
    let (depth_words, rest) = depth_bytes.as_chunks::<4>();
    assert!(rest.is_empty());
    let depth: Vec<f32> = depth_words.iter().map(|b| f32::from_le_bytes(*b)).collect();
    let pixels = (width * height) as usize;
    assert_eq!(depth.len(), pixels);
    assert!(depth.iter().all(|d| (0.0..=1.0).contains(d)));
    let covered: Vec<usize> = (0..pixels).filter(|&i| depth[i] < 1.0).collect();
    assert_eq!(summary["depth"]["covered_pixels"], covered.len());
    assert!(
        !covered.is_empty() && covered.len() < pixels,
        "deben verse geometría y fondo"
    );

    let is_clear = |i: usize| {
        rgba[i * 4..i * 4 + 3]
            .iter()
            .zip(CLEAR_SRGB)
            .all(|(&c, e)| c.abs_diff(e) <= 1)
    };
    assert!(
        (0..pixels).any(|i| depth[i] == 1.0 && is_clear(i)),
        "el fondo sin profundidad tiene el color de limpieza"
    );
    assert!(
        covered.iter().all(|&i| !is_clear(i)),
        "toda la geometría con profundidad se dibuja con color propio"
    );
}

#[test]
#[ignore = "necesita Vulkan y un escritorio interactivo"]
fn diorama_theme_renders_level_4_in_vulkan_and_supports_depth_capture() {
    let pipe = format!("flex-diorama-test-{}", std::process::id());
    let scene_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("schemas")
        .join("examples")
        .join("campaign-2")
        .join("level-4.scene.json");
    let record_name = std::env::var("FLEX_DIORAMA_RECORD").ok();
    let out_dir = std::env::var_os("FLEX_DIORAMA_CAPTURE_DIR").map(std::path::PathBuf::from);
    if let Some(dir) = &out_dir {
        let _ = std::fs::remove_dir_all(dir);
        std::fs::create_dir_all(dir).unwrap();
    }
    let work_dir = if record_name.is_some() {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("docs")
            .join("album")
    } else if let Some(dir) = &out_dir {
        dir.clone()
    } else {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
    };
    let _app = App(Command::new(env!("CARGO_BIN_EXE_project-flex-rabbit"))
        .args([
            "--agent-pipe",
            &pipe,
            "--start-paused",
            "--scene",
            scene_path.to_str().unwrap(),
        ])
        .current_dir(&work_dir)
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap());
    let deadline = Instant::now() + Duration::from_secs(30);
    while request(&pipe, "sim_state", json!({})).is_err() {
        assert!(Instant::now() < deadline, "aplicación live no disponible");
        thread::sleep(Duration::from_millis(100));
    }
    let call = |tool: &str, arguments: Value| {
        let result = request(&pipe, tool, arguments).unwrap();
        assert!(error_code(&result).is_none(), "{tool}: {result}");
        result
    };
    let capture_depth = || loop {
        let result = request(
            &pipe,
            "frame_capture",
            json!({"max_side": 256, "include_depth": true}),
        )
        .unwrap();
        match error_code(&result).as_deref() {
            None => break result,
            Some("window_not_visible") if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(100));
            }
            Some(code) => panic!("captura diorama falló con {code}: {result}"),
        }
    };
    let advance = |mut ticks: u32| {
        while ticks > 0 {
            let chunk = ticks.min(60);
            call("sim_step", json!({"steps": chunk}));
            ticks -= chunk;
        }
    };

    // Frame 1: initial start view (player jelly, cyan pickup orb, grates, ruins)
    let start_cap = capture_depth();
    let start_summary = text(&start_cap, 1);
    assert!(start_summary["depth"]["covered_pixels"].as_u64().unwrap() > 1_000);
    let (w, h, rgba) = decode_png(&base64_decode(
        start_cap["content"][0]["data"].as_str().unwrap(),
    ));
    assert!(w > 0 && h > 0);
    let distinct = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .any(|&[r, g, b, _]| (r as i32 - CLEAR_SRGB[0] as i32).abs() > 20 && g > 30 && b < 250);
    assert!(distinct, "el render diorama debe superar el fondo plano");

    if out_dir.is_some() {
        call(
            "frame_screenshot",
            json!({"path": "level4_start.png", "max_side": 1280}),
        );
    }

    if let Some(name) = &record_name {
        call(
            "frame_record",
            json!({"action": "start", "path": name, "every_steps": 6, "max_side": 400}),
        );
    }

    // Drive Level 4 route through pickup, vertical grate, crate push, floor grate, and climb to goal
    let mut melted_grate_shot = false;
    let mut floor_melt_shot = false;
    let mut goal_shot = false;
    for iter in 0..380_u32 {
        let sim_step = iter * 4;
        let state = text(&call("sim_state", json!({})), 0);
        let px = state["boxes"][0]["pose"]["translation"][0].as_f64().unwrap() as f32;
        let py = state["boxes"][0]["pose"]["translation"][1].as_f64().unwrap() as f32;
        let bx = state["boxes"][1]["pose"]["translation"][0].as_f64().unwrap() as f32;
        let (move_x, jump, heavy, melt) = if px < 7.0 {
            (1.0, false, false, false)
        } else if px < 9.5 && py > 2.0 {
            (1.0, false, false, true)
        } else if py > 2.0 && px < 19.0 && bx < 15.6 {
            (1.0, (px - 12.7).abs() < 0.05, true, false)
        } else if py > 2.0 && px < 19.0 {
            (if px > 13.8 { -1.0 } else { 0.0 }, false, false, px <= 14.3)
        } else if px < 23.8 {
            (1.0, false, false, true)
        } else {
            (1.0, (sim_step % 72) < 36, false, false)
        };
        call(
            "sim_control",
            json!({"move_x": move_x, "jump": jump, "heavy": heavy, "melt": melt}),
        );
        advance(4);
        if out_dir.is_some() && record_name.is_none() {
            if !melted_grate_shot && melt && px >= 7.7 && py > 2.0 {
                melted_grate_shot = true;
                call(
                    "frame_screenshot",
                    json!({"path": "level4_melt_grate.png", "max_side": 1280}),
                );
            } else if !floor_melt_shot
                && bx >= 15.6
                && melt
                && (12.8..=14.8).contains(&px)
                && py <= 2.8
            {
                floor_melt_shot = true;
                call(
                    "frame_screenshot",
                    json!({"path": "level4_floor_melt.png", "max_side": 1280}),
                );
            } else if !goal_shot && px >= 27.5 && py > 2.0 {
                goal_shot = true;
                call(
                    "frame_screenshot",
                    json!({"path": "level4_near_goal.png", "max_side": 1280}),
                );
            }
        }
        if px >= 31.5 || (sim_step >= 1200 && goal_shot) {
            break;
        }
    }
    if record_name.is_some() {
        call("frame_record", json!({"action": "stop"}));
    }
}

#[test]
#[ignore = "necesita Vulkan y un escritorio interactivo"]
fn diorama_theme_renders_all_campaign_2_levels() {
    let pipe = format!("flex-diorama-levels-{}", std::process::id());
    let levels_dir = std::env::var_os("FLEX_DIORAMA_LEVELS_DIR").map(std::path::PathBuf::from);
    if let Some(dir) = &levels_dir {
        let _ = std::fs::remove_dir_all(dir);
        std::fs::create_dir_all(dir).unwrap();
    }
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_project-flex-rabbit"));
    cmd.args(["--start-paused", "--agent-pipe", &pipe])
        .stdout(Stdio::null())
        .stderr(Stdio::inherit());
    if let Some(dir) = &levels_dir {
        cmd.current_dir(dir);
    }
    let _app = App(cmd.spawn().expect("failed to launch application"));
    let deadline = Instant::now() + Duration::from_secs(30);
    while request(&pipe, "sim_state", json!({})).is_err() {
        assert!(Instant::now() < deadline, "aplicación live no disponible");
        thread::sleep(Duration::from_millis(100));
    }
    let call = |tool: &str, arguments: Value| {
        let result = request(&pipe, tool, arguments).unwrap();
        assert!(error_code(&result).is_none(), "{tool}: {result}");
        result
    };
    let capture_depth = || loop {
        let result = request(
            &pipe,
            "frame_capture",
            json!({"max_side": 256, "include_depth": true}),
        )
        .unwrap();
        match error_code(&result).as_deref() {
            None => break result,
            Some("window_not_visible") if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(100));
            }
            Some(code) => panic!("captura diorama falló con {code}: {result}"),
        }
    };

    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    for level in 1..=4 {
        let path = manifest_dir.join(format!("schemas/examples/campaign-2/level-{level}.scene.json"));
        let doc: Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).expect("valid level json");
        call("sim_load_scene", json!({"scene": doc}));
        call("sim_step", json!({"steps": 12}));
        let cap = capture_depth();
        let summary = text(&cap, 1);
        assert!(
            summary["depth"]["covered_pixels"].as_u64().unwrap() > 1_000,
            "nivel {level} sin profundidad cubierta"
        );
        let (w, h, rgba) = decode_png(&base64_decode(cap["content"][0]["data"].as_str().unwrap()));
        assert!(w > 0 && h > 0);
        let distinct = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|&[r, g, _, _]| (r as i32 - CLEAR_SRGB[0] as i32).abs() > 20 && g > 30);
        assert!(distinct, "nivel {level} sin colores diorama");
        if levels_dir.is_some() {
            call(
                "frame_screenshot",
                json!({"path": format!("level{level}.png"), "max_side": 1280}),
            );
        }
    }
    drop(_app);
}

#[test]
#[ignore = "necesita Vulkan y un escritorio interactivo"]
fn campaign_2_scripted_route_records_diorama_apng() {
    let pipe = format!("flex-campaign2-{}", std::process::id());
    let record_name = std::env::var("FLEX_CAMPAIGN2_RECORD").ok();
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let level1 = manifest_dir.join("schemas/examples/campaign-2/level-1.scene.json");
    let work_dir = if record_name.is_some() {
        manifest_dir.join("docs").join("album")
    } else {
        manifest_dir.to_path_buf()
    };
    let _app = App(Command::new(env!("CARGO_BIN_EXE_project-flex-rabbit"))
        .args([
            "--agent-pipe",
            &pipe,
            "--start-paused",
            "--scene",
            level1.to_str().unwrap(),
        ])
        .current_dir(&work_dir)
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap());
    let deadline = Instant::now() + Duration::from_secs(30);
    while request(&pipe, "sim_state", json!({})).is_err() {
        assert!(Instant::now() < deadline, "aplicación live no disponible");
        thread::sleep(Duration::from_millis(100));
    }
    let call = |tool: &str, arguments: Value| {
        let result = request(&pipe, tool, arguments).unwrap();
        assert!(error_code(&result).is_none(), "{tool}: {result}");
        result
    };
    loop {
        let result = request(&pipe, "frame_capture", json!({"max_side": 128})).unwrap();
        match error_code(&result).as_deref() {
            None => break,
            Some("window_not_visible") if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(100));
            }
            Some(code) => panic!("captura inicial falló con {code}: {result}"),
        }
    }
    if let Some(name) = &record_name {
        call(
            "frame_record",
            json!({"action": "start", "path": name, "every_steps": 12, "max_side": 400}),
        );
    }

    for level in 1..=4_usize {
        if level > 1 {
            let path = manifest_dir.join(format!("schemas/examples/campaign-2/level-{level}.scene.json"));
            let doc: Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).expect("valid level json");
            call("sim_load_scene", json!({"scene": doc}));
        }
        let max_steps = if level == 4 { 1200_u32 } else { 700_u32 };
        let mut won_step = None;
        for step in (0..max_steps).step_by(2) {
            let state = text(&call("sim_state", json!({})), 0);
            let px = state["boxes"][0]["pose"]["translation"][0].as_f64().unwrap() as f32;
            let py = state["boxes"][0]["pose"]["translation"][1].as_f64().unwrap() as f32;
            let (move_x, jump, squeeze, heavy, melt) = if level == 4 {
                let bx = state["boxes"][1]["pose"]["translation"][0].as_f64().unwrap() as f32;
                if px < 7.0 {
                    (1.0, false, false, false, false)
                } else if px < 9.5 && py > 2.0 {
                    (1.0, false, false, false, true)
                } else if py > 2.0 && px < 19.0 && bx < 15.6 {
                    (1.0, (px - 12.7).abs() < 0.05, false, true, false)
                } else if py > 2.0 && px < 19.0 {
                    (
                        if px > 13.8 { -1.0 } else { 0.0 },
                        false,
                        false,
                        false,
                        px <= 14.3,
                    )
                } else if px < 23.8 {
                    (1.0, false, false, false, true)
                } else {
                    (1.0, (step % 72) < 36, false, false, false)
                }
            } else {
                let jump = match level {
                    2 => step >= 160 && (step - 160) % 64 < 24,
                    3 => step >= 250 && (step - 250) % 72 < 36,
                    _ => false,
                };
                (1.0, jump, true, true, false)
            };
            call(
                "sim_control",
                json!({
                    "move_x": move_x,
                    "jump": jump,
                    "squeeze": squeeze,
                    "heavy": heavy,
                    "melt": melt
                }),
            );
            call("sim_step", json!({"steps": 2}));
            let state = text(&call("sim_state", json!({})), 0);
            let px = state["boxes"][0]["pose"]["translation"][0].as_f64().unwrap() as f32;
            let py = state["boxes"][0]["pose"]["translation"][1].as_f64().unwrap() as f32;
            let in_goal = match level {
                1 => px >= 28.2 && py <= 1.6,
                2 | 3 => px >= 28.2 && py >= 2.3,
                _ => px >= 31.7 && py >= 2.7,
            };
            if in_goal {
                won_step = Some(step + 2);
                break;
            }
        }
        assert!(
            won_step.is_some(),
            "nivel {level} de campaign-2 no alcanzó la meta en {max_steps} pasos"
        );
        eprintln!("campaign-2 live level {level}: won_step={}", won_step.unwrap());
        call("sim_control", json!({"move_x": 0.0, "jump": false}));
        call("sim_step", json!({"steps": 16}));
    }

    if record_name.is_some() {
        call("frame_record", json!({"action": "stop"}));
    }
}

#[test]
#[ignore = "necesita Vulkan y un escritorio interactivo"]
fn spring_cluster_trace_replay_renders_and_records_apng() {
    let trace_path = std::env::var_os("FLEX_SPRING_TRACE_PATH")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(r"F:\Temp\Gemini\blob-springs-2026-12-12.flex-trace.json")
        });
    if !trace_path.exists() {
        eprintln!("omitiendo replay spring-cluster: falta {}", trace_path.display());
        return;
    }
    let pipe = format!("flex-spring-trace-{}", std::process::id());
    let record_name = std::env::var("FLEX_SPRING_TRACE_RECORD").ok();
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let scene_path = manifest_dir.join("schemas/examples/trace-replay.scene.json");
    let work_dir = if record_name.is_some() {
        manifest_dir.join("docs").join("album")
    } else {
        manifest_dir.to_path_buf()
    };
    let _app = App(Command::new(env!("CARGO_BIN_EXE_project-flex-rabbit"))
        .args([
            "--agent-pipe",
            &pipe,
            "--start-paused",
            "--scene",
            scene_path.to_str().unwrap(),
            "--trace",
            trace_path.to_str().unwrap(),
        ])
        .current_dir(&work_dir)
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap());
    let deadline = Instant::now() + Duration::from_secs(30);
    while request(&pipe, "sim_state", json!({})).is_err() {
        assert!(Instant::now() < deadline, "aplicación live no disponible");
        thread::sleep(Duration::from_millis(100));
    }
    let call = |tool: &str, arguments: Value| {
        let result = request(&pipe, tool, arguments).unwrap();
        assert!(error_code(&result).is_none(), "{tool}: {result}");
        result
    };
    loop {
        let result = request(
            &pipe,
            "frame_capture",
            json!({"max_side": 256, "include_depth": true}),
        )
        .unwrap();
        match error_code(&result).as_deref() {
            None => {
                let summary = text(&result, 1);
                if std::env::var_os("FLEX_SPRING_TRACE_LINES_ONLY").is_none() {
                    assert!(summary["depth"]["covered_pixels"].as_u64().unwrap() > 100);
                }
                break;
            }
            Some("window_not_visible") if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(100));
            }
            Some(code) => panic!("captura spring-cluster falló con {code}: {result}"),
        }
    }
    if let Some(name) = &record_name {
        let chunks = std::env::var("FLEX_SPRING_TRACE_CHUNKS")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|&c| c > 0)
            .unwrap_or(15);
        call(
            "frame_record",
            json!({"action": "start", "path": name, "every_steps": 3, "max_side": 640}),
        );
        for _ in 0..chunks {
            call("sim_step", json!({"steps": 60}));
        }
        call("frame_record", json!({"action": "stop"}));
    }
}
