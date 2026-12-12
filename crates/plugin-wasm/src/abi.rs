//! Guest ABI, version 1. Everything a module may import lives in the
//! [`IMPORT_MODULE`] namespace; there are no other imports (no WASI, clock,
//! randomness, files, network or logging).

use flex_plugin_api::{Capabilities, Capability};

/// Namespace of every allowed import.
pub const IMPORT_MODULE: &str = "flex";

/// Host functions a guest may import, with their Wasm signatures.
pub const IMPORTS: [(&str, &str); 11] = [
    ("gravity", "(out: i32) -> i32; writes 3 x f32"),
    ("timestep", "(out: i32) -> i32; writes f64 seconds"),
    ("is_paused", "() -> i32; 1 paused, 0 running"),
    ("box_count", "() -> i32"),
    (
        "box_state",
        "(index: i32, out: i32) -> i32; writes 13 x f32",
    ),
    ("contact_count", "() -> i32"),
    ("set_gravity", "(x: f32, y: f32, z: f32) -> i32"),
    (
        "add_box",
        "(cx, cy, cz, hx, hy, hz, mass, vx, vy, vz: f32) -> i32; returns 0, the id is reported by the host",
    ),
    ("set_box_locks", "(index: i32, mask: i32) -> i32"),
    (
        "set_box_properties",
        "(index: i32, friction, restitution, linear_damping, angular_damping: f32, ccd: i32) -> i32",
    ),
    (
        "apply_box_impulse",
        "(index: i32, x, y, z: f32) -> i32; impulse in world-space N*s",
    ),
];

/// Required: `() -> i32`, must return [`flex_plugin_api::API_VERSION`].
pub const EXPORT_API_VERSION: &str = "flex_api_version";
/// Required: `() -> i64`, `ptr | (len << 32)` of the UTF-8 name in `memory`.
pub const EXPORT_NAME: &str = "flex_name";
/// Required: `() -> i32`, capability bit mask (see [`capability_bit`]).
pub const EXPORT_CAPABILITIES: &str = "flex_capabilities";
/// Optional: `() -> i32`, 0 on success.
pub const EXPORT_INIT: &str = "flex_init";
/// Required: `(tick: i64) -> i32`, 0 on success.
pub const EXPORT_ON_STEP: &str = "flex_on_step";
/// Optional: `() -> ()`.
pub const EXPORT_SHUTDOWN: &str = "flex_shutdown";
/// Required linear memory export.
pub const EXPORT_MEMORY: &str = "memory";

/// Status codes returned by host functions. Never traps for guest mistakes.
pub mod status {
    pub const OK: i32 = 0;
    pub const CAPABILITY_DENIED: i32 = -1;
    pub const COMMAND_BUDGET_EXCEEDED: i32 = -2;
    pub const UNKNOWN_BOX: i32 = -3;
    /// Out-of-bounds pointer or out-of-range argument.
    pub const INVALID_ARGUMENT: i32 = -4;
    /// Reads outside `flex_init`/`flex_on_step`, or commands outside `flex_on_step`.
    pub const INVALID_PHASE: i32 = -5;
}

/// Bits of `flex_capabilities`, fixed by this ABI version.
pub const fn capability_bit(capability: Capability) -> i32 {
    match capability {
        Capability::ReadWorld => 1 << 0,
        Capability::ReadBodies => 1 << 1,
        Capability::ReadContacts => 1 << 2,
        Capability::ReadDiagnostics => 1 << 3,
        Capability::CommandWorld => 1 << 4,
        Capability::CommandBodies => 1 << 5,
        Capability::SpawnBodies => 1 << 6,
    }
}

/// Decodes a capability mask; `None` if it sets unknown bits.
pub fn capabilities_from_mask(mask: i32) -> Option<Capabilities> {
    let mut set = Capabilities::NONE;
    let mut known = 0;
    for capability in Capability::ALL {
        let bit = capability_bit(capability);
        known |= bit;
        if mask & bit != 0 {
            set = set.with(capability);
        }
    }
    (mask & !known == 0).then_some(set)
}

/// Bits of the `set_box_locks` mask: translation X, Y, Z, then rotation X, Y, Z.
pub const LOCK_MASK_BITS: i32 = 0b11_1111;
