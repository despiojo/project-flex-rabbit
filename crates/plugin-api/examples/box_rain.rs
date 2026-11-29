//! Example plugin: drops a box every `interval` steps until `max_boxes`
//! exist. Run with
//! `cargo +1.99.1-x86_64-pc-windows-msvc run --locked --manifest-path crates\plugin-api\Cargo.toml --example box_rain`.

use flex_physics::{BoxSpec, Scenario, Simulation};
use flex_plugin_api::{
    Capability, Plugin, PluginCommand, PluginError, PluginHost, PluginManifest, StepContext,
};

pub struct BoxRain {
    pub interval: u64,
    pub max_boxes: usize,
}

impl Plugin for BoxRain {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new(
            "examples.box-rain",
            &[Capability::ReadBodies, Capability::SpawnBodies],
        )
    }

    fn on_step(&mut self, ctx: &mut StepContext<'_>) -> Result<(), PluginError> {
        let count = ctx.world().box_ids()?.len();
        if ctx.tick() % self.interval != 0 || count >= self.max_boxes {
            return Ok(());
        }
        ctx.submit(PluginCommand::AddBox(BoxSpec {
            center: [(count as f32 - 2.0) * 1.2, 6.0, 0.0],
            half_extents: [0.4; 3],
            ..BoxSpec::default()
        }))
    }
}

fn main() {
    let mut sim = Simulation::new(Scenario {
        boxes: Vec::new(),
        ..Scenario::default()
    })
    .expect("valid scenario");
    let mut host = PluginHost::new();
    host.register(Box::new(BoxRain {
        interval: 30,
        max_boxes: 5,
    }))
    .expect("valid plugin");
    assert!(host.start(&sim).expect("registering phase").is_empty());
    for _ in 0..600 {
        let report = host.step(&mut sim).expect("finite simulation");
        for outcome in report.outcomes {
            println!("tick {}: {:?}", report.tick, outcome.result);
        }
    }
    host.shutdown().expect("running phase");
    let lowest = sim
        .box_ids()
        .map(|id| sim.box_state(id).expect("known box").bottom_y)
        .fold(f32::INFINITY, f32::min);
    println!(
        "boxes={} lowest_bottom_y={lowest:.4} m fault={:?}",
        sim.box_ids().count(),
        sim.diagnostics().fault
    );
}
