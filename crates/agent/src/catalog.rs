//! Closed, build-time catalog: URIs are identifiers, never filesystem paths.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::{JSONRPC_INVALID_PARAMS, MAX_STEPS_PER_CALL, scenario_json, tool_definitions};
use crate::{ToolError, measurements};

type RpcResult = Result<Value, (i64, String)>;
const RESOURCE_NOT_FOUND: i64 = -32002;
const MAX_PROMPT_ARGUMENT_BYTES: usize = 128;
const SCENE_SCHEMA_URI: &str = "flex://schemas/scene";
const SCENE_EXAMPLE_PREFIX: &str = "flex://scenes/examples/";

struct Document {
    uri: &'static str,
    name: &'static str,
    text: &'static str,
}

const DOCUMENTS: &[Document] = &[
    Document {
        uri: "flex://adr/0001",
        name: "ADR 0001: Rust y bibliotecas",
        text: include_str!("../../../docs/adr/0001-rust-y-bibliotecas.md"),
    },
    Document {
        uri: "flex://adr/0002",
        name: "ADR 0002: Mundo 3D lateral",
        text: include_str!("../../../docs/adr/0002-mundo-3d-lateral.md"),
    },
    Document {
        uri: "flex://adr/0003",
        name: "ADR 0003: Fisicas Rapier",
        text: include_str!("../../../docs/adr/0003-fisicas-rapier.md"),
    },
    Document {
        uri: "flex://adr/0004",
        name: "ADR 0004: Renderizado",
        text: include_str!("../../../docs/adr/0004-renderizado.md"),
    },
    Document {
        uri: "flex://adr/0005",
        name: "ADR 0005: Interfaz agentic",
        text: include_str!("../../../docs/adr/0005-interfaz-agentic.md"),
    },
    Document {
        uri: "flex://adr/0006",
        name: "ADR 0006: Plugins nativos",
        text: include_str!("../../../docs/adr/0006-plugins-nativos.md"),
    },
    Document {
        uri: "flex://experiments/ragdoll",
        name: "Guia del experimento ragdoll (no ejecutable por MCP)",
        text: include_str!("../../ragdoll/README.md"),
    },
    Document {
        uri: "flex://experiments/deformables",
        name: "Guia del experimento deformables (no ejecutable por MCP)",
        text: include_str!("../../deformables/README.md"),
    },
    Document {
        uri: "flex://catalog/availability",
        name: "Disponibilidad y limites del catalogo",
        text: "Catalogo cerrado incorporado al compilar, sin E/S de ficheros ni red. \
flex://schemas/tool-inputs contiene los inputSchema de tools/list. \
flex://schemas/scene es el JSON Schema 2020-12 del formato flex-scene v1 (AG-20) y \
flex://scenes/examples/<id> son los siete ejemplos declarativos incorporados (default, \
stack, bounce, friction, two-link-chain, box-rain, prototype-level), los mismos de la \
galeria F1. Leerlos no modifica la simulacion; sim_load_scene los carga (scene o example) en headless y, \
con --agent-pipe, de forma transaccional en la ventana viva (max. 64 cuerpos y 64 plataformas). \
flex://scenarios/default es el escenario predeterminado de flex-physics en formato \
sim_create, no un fichero guardado ni el estado vivo. \
No hay escenas de usuario ni rutas arbitrarias: el servidor no descubre ficheros. \
Las grabaciones locales del inspector (ScenarioFile version 1: name, seed, parameters) \
no son argumentos de sim_create ni grabaciones sim_record; este servidor no las descubre \
ni convierte. Las guias ragdoll y deformables describen experimentos Rust aislados, no \
formatos de escena MCP. El prompt headless-experiment es una plantilla de instrucciones, \
no ejecuta comandos ni aporta un formato nuevo de experimento. \
En live, measurements://live/pacing y measurements://live/memory son snapshots \
del proceso grafico (F2 y contadores Windows), no ficheros; headless no los anuncia \
ni proporciona sustitutos. Las lecturas no inician mediciones ni avanzan fisica. \
No hay suscripciones, notificaciones de cambios, cursores ni plantillas de URI. \
Para incorporar nuevos activos se requiere modificar este catalogo y recompilar.",
    },
];

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct ListParams {
    cursor: Option<String>,
    #[serde(rename = "_meta")]
    _meta: Option<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadParams {
    uri: String,
    #[serde(rename = "_meta")]
    _meta: Option<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PromptParams {
    name: String,
    #[serde(default)]
    arguments: BTreeMap<String, String>,
    #[serde(rename = "_meta")]
    _meta: Option<Value>,
}

fn params<T: DeserializeOwned>(value: Value) -> Result<T, (i64, String)> {
    serde_json::from_value(value)
        .map_err(|e| (JSONRPC_INVALID_PARAMS, format!("invalid parameters: {e}")))
}

fn validate_list(value: Value) -> Result<(), (i64, String)> {
    let input: ListParams = params(if value.is_null() { json!({}) } else { value })?;
    if input.cursor.is_some() {
        return Err((
            JSONRPC_INVALID_PARAMS,
            "catalog fits in one response; omit cursor".to_owned(),
        ));
    }
    Ok(())
}

fn descriptor(uri: &str, name: &str, mime: &str) -> Value {
    json!({ "uri": uri, "name": name, "mimeType": mime })
}

pub(super) fn list_resources(value: Value, live: bool) -> RpcResult {
    validate_list(value)?;
    let mut resources = vec![
        descriptor(
            "flex://schemas/tool-inputs",
            "Input schemas from tools/list (not a general scene schema)",
            "application/json",
        ),
        descriptor(
            "flex://scenarios/default",
            "Built-in headless scenario: sim_create arguments",
            "application/json",
        ),
        descriptor(
            SCENE_SCHEMA_URI,
            "flex-scene v1 JSON Schema (sim_load_scene documents)",
            "application/schema+json",
        ),
    ];
    resources.extend(flex_scene::EXAMPLES.iter().map(|e| {
        let mut d = descriptor(
            &format!("{SCENE_EXAMPLE_PREFIX}{}", e.id),
            &format!("Scene example: {}", e.label),
            "application/json",
        );
        d["description"] = json!(e.description);
        d
    }));
    resources.extend(
        DOCUMENTS
            .iter()
            .map(|d| descriptor(d.uri, d.name, "text/markdown")),
    );
    if live {
        resources.extend([
            descriptor(
                measurements::PACING_URI,
                "Live F2 pacing snapshot and last report",
                "application/json",
            ),
            descriptor(
                measurements::MEMORY_URI,
                "Live Windows process memory counters (bytes)",
                "application/json",
            ),
        ]);
    }
    Ok(json!({ "resources": resources }))
}

pub(super) fn list_templates(value: Value) -> RpcResult {
    validate_list(value)?;
    Ok(json!({ "resourceTemplates": [] }))
}

pub(super) fn read_resource(
    value: Value,
    live: bool,
    mut measure: impl FnMut(&str) -> Result<Value, ToolError>,
) -> RpcResult {
    let input: ReadParams = params(value)?;
    let (mime, text) = match input.uri.as_str() {
        measurements::PACING_URI | measurements::MEMORY_URI => {
            if !live {
                return Err((
                    -32003,
                    "live_required: measurements require --agent-pipe; no headless substitute"
                        .into(),
                ));
            }
            let snapshot =
                measure(&input.uri).map_err(|e| (-32003, format!("{}: {}", e.code, e.message)))?;
            let text = snapshot.to_string();
            if text.len() > measurements::MAX_RESOURCE_BYTES {
                return Err((
                    -32003,
                    "measurement_limit_exceeded: resource exceeds 64 KiB".into(),
                ));
            }
            ("application/json", text)
        }
        "flex://schemas/tool-inputs" => {
            let schemas: BTreeMap<String, Value> = tool_definitions()
                .as_array()
                .expect("tool definitions are an array")
                .iter()
                .map(|t| {
                    (
                        t["name"].as_str().expect("tool has a name").to_owned(),
                        t["inputSchema"].clone(),
                    )
                })
                .collect();
            ("application/json", json!(schemas).to_string())
        }
        "flex://scenarios/default" => (
            "application/json",
            scenario_json(&flex_physics::Scenario::default()).to_string(),
        ),
        SCENE_SCHEMA_URI => ("application/schema+json", flex_scene::SCHEMA.to_owned()),
        uri if let Some(example) = uri
            .strip_prefix(SCENE_EXAMPLE_PREFIX)
            .and_then(|id| flex_scene::EXAMPLES.iter().find(|e| e.id == id)) =>
        {
            ("application/json", example.source.to_owned())
        }
        uri => {
            let document = DOCUMENTS.iter().find(|d| d.uri == uri).ok_or((
                RESOURCE_NOT_FOUND,
                "resource not found; use an exact URI from resources/list; filesystem paths \
                 and saved inspector scenarios are not supported"
                    .to_owned(),
            ))?;
            ("text/markdown", document.text.to_owned())
        }
    };
    Ok(json!({
        "contents": [{ "uri": input.uri, "mimeType": mime, "text": text }]
    }))
}

pub(super) fn list_prompts(value: Value) -> RpcResult {
    validate_list(value)?;
    Ok(json!({ "prompts": [
        {
            "name": "headless-experiment",
            "description": "Plan a bounded box experiment using existing sim_create/sim_step contracts; does not execute tools.",
            "arguments": [{
                "name": "steps",
                "description": "Decimal integer from 1 to 36000; default 600.",
                "required": false
            }]
        },
        {
            "name": "review-architecture",
            "description": "Review one bundled ADR against a proposed engine change; does not mutate simulation.",
            "arguments": [{
                "name": "adr",
                "description": "Exact ADR identifier: 0001, 0002, 0003, 0004, 0005 or 0006.",
                "required": true
            }]
        }
    ] }))
}

pub(super) fn get_prompt(value: Value) -> RpcResult {
    let input: PromptParams = params(value)?;
    if input
        .arguments
        .iter()
        .any(|(k, v)| k.len() > MAX_PROMPT_ARGUMENT_BYTES || v.len() > MAX_PROMPT_ARGUMENT_BYTES)
    {
        return Err((
            JSONRPC_INVALID_PARAMS,
            format!(
                "prompt argument names and values must be at most {MAX_PROMPT_ARGUMENT_BYTES} bytes"
            ),
        ));
    }
    let text = match input.name.as_str() {
        "headless-experiment" => {
            only_argument(&input.arguments, "steps")?;
            let value = input
                .arguments
                .get("steps")
                .map(String::as_str)
                .unwrap_or("600");
            let steps = value
                .parse::<u32>()
                .ok()
                .filter(|n| {
                    !value.is_empty()
                        && value.bytes().all(|c| c.is_ascii_digit())
                        && (1..=MAX_STEPS_PER_CALL).contains(n)
                })
                .ok_or((
                    JSONRPC_INVALID_PARAMS,
                    format!("steps must be a decimal string from 1 to {MAX_STEPS_PER_CALL}"),
                ))?;
            format!(
                "Prepara un experimento headless de cajas, sin ejecutar nada automaticamente. \
Lee flex://schemas/tool-inputs y flex://scenarios/default. Usa ese escenario como \
argumentos de sim_create, no el formato ScenarioFile del inspector ni una escena general. \
Plantea cambios dentro del contrato publicado y solicita comandos explicitos para aplicarlos. \
La plantilla de llamada sim_step es {{\"steps\":{steps}}}; lee sus metricas \
max_penetration_m, max_abs_z_m, max_speed_mps y diagnostics.fault. \
No afirmes resultados antes de medir. Ante invalid_state, no avances: usa sim_reset \
o sim_create solo mediante comando explicito. Para TEST-003 usa 10000 pasos, \
penetracion <= 0.001 m y deriva Z <= 0.001 m; para TEST-004 usa 20 cajas y \
3600 pasos a 1/60 s, penetracion <= 0.005 m, velocidad <= 50 m/s y sin NaN. \
Una ejecucion de {steps} pasos no demuestra otro horizonte. Registra escenario, \
comandos, toolchain, version del motor, mediciones y limites en el README del \
experimento o docs, sin sobrescribir resultados. Ragdoll y deformables solo \
estan documentados en flex://experiments/ragdoll y flex://experiments/deformables; \
no son herramientas de esta simulacion."
            )
        }
        "review-architecture" => {
            only_argument(&input.arguments, "adr")?;
            let adr = input.arguments.get("adr").ok_or((
                JSONRPC_INVALID_PARAMS,
                "missing required argument adr; use 0001..0006".to_owned(),
            ))?;
            let uri = format!("flex://adr/{adr}");
            let document = DOCUMENTS.iter().find(|d| d.uri == uri).ok_or((
                JSONRPC_INVALID_PARAMS,
                "adr must be one of 0001, 0002, 0003, 0004, 0005, 0006".to_owned(),
            ))?;
            format!(
                "Revisa el cambio propuesto frente a esta ADR. Distingue decisiones \
aceptadas, propuestas y limites no medidos; no ejecutes comandos ni modifiques \
la simulacion. Fuente incorporada: {}.\n\n{}",
                document.uri, document.text
            )
        }
        _ => {
            return Err((
                JSONRPC_INVALID_PARAMS,
                "unknown prompt; use a name from prompts/list".to_owned(),
            ));
        }
    };
    Ok(json!({
        "description": input.name,
        "messages": [{ "role": "user", "content": { "type": "text", "text": text } }]
    }))
}

fn only_argument(arguments: &BTreeMap<String, String>, allowed: &str) -> Result<(), (i64, String)> {
    if arguments.keys().any(|k| k != allowed) {
        return Err((
            JSONRPC_INVALID_PARAMS,
            format!("only prompt argument {allowed} is supported"),
        ));
    }
    Ok(())
}
