//! Visual traces (`flex-trace` v1 JSON) of the measured runs, for the opt-in
//! `--trace` replay of the live application. Exporting only observes the
//! measured worlds; the lateral camera shows XY, so the impact trace adds a
//! top-down XZ panel to make the Z drift visible.

use crate::destruction::{
    BondedFrame, FRAGMENT_HALF, PROJECTILE_HALF, WALL_BREAK_THRESHOLD, WALL_IMPACT_SPEED,
    measure_bonded_impact_observed, measure_wall_impact_observed,
};
use crate::lateral::measure_rigid_impact_observed;
use rapier3d::prelude::*;
use std::fmt::Write;

type Rgba = [f32; 4];

const GREY: Rgba = [0.45, 0.45, 0.5, 1.0];
const WHITE: Rgba = [1.0, 1.0, 1.0, 1.0];
const RED: Rgba = [1.0, 0.15, 0.1, 1.0];
const BLUE: Rgba = [0.3, 0.55, 1.0, 1.0];
const YELLOW: Rgba = [1.0, 0.8, 0.12, 1.0];

#[derive(Clone, Default)]
pub struct Frame {
    boxes: Vec<(Vector, [f32; 4], f32, Rgba)>,
    lines: Vec<(Rgba, Vec<[f32; 6]>)>,
}

impl Frame {
    fn line(&mut self, color: Rgba, a: Vector, b: Vector) {
        let segment = [a.x, a.y, a.z, b.x, b.y, b.z];
        match self.lines.iter_mut().find(|(c, _)| *c == color) {
            Some((_, segments)) => segments.push(segment),
            None => self.lines.push((color, vec![segment])),
        }
    }
}

/// Records actual bridge worlds in two vertically separated comparison rows.
pub fn bridge_frames() -> Result<Vec<Frame>, String> {
    use crate::bridge::{
        BREAK_TENSION, Bridge, Config, HEAVY_MASS, LIGHT_MASS, PLANK_HALF, SPHERE_RADIUS,
    };
    let mut rows = Vec::new();
    for (mass, dy) in [(LIGHT_MASS, 4.0), (HEAVY_MASS, -4.0)] {
        let mut frames = Vec::new();
        Bridge::new(Config {
            mass,
            break_tension: Some(BREAK_TENSION),
            drive: true,
        })?
        .run(&mut |bridge| {
            let mut frame = Frame::default();
            let offset = Vector::new(0.0, dy, 0.0);
            for &handle in &bridge.planks {
                let body = &bridge.world.bodies[handle];
                let corners: [Vector; 8] = std::array::from_fn(|i| {
                    let sign = |bit| if i & bit == 0 { -1.0 } else { 1.0 };
                    *body.position() * (PLANK_HALF * Vector::new(sign(1), sign(2), sign(4)))
                        + offset
                });
                for (a, b) in CUBE_EDGES {
                    frame.line(YELLOW, corners[a], corners[b]);
                }
            }
            for link in &bridge.links {
                let [a, b] = bridge.endpoints(link);
                frame.line(if link.intact { GREY } else { RED }, a + offset, b + offset);
            }
            let sphere = &bridge.world.bodies[bridge.sphere];
            for axis in 0..3 {
                for i in 0..24 {
                    let point = |i: usize| {
                        let angle = i as f32 * std::f32::consts::TAU / 24.0;
                        let mut v = [0.0; 3];
                        v[(axis + 1) % 3] = SPHERE_RADIUS * angle.cos();
                        v[(axis + 2) % 3] = SPHERE_RADIUS * angle.sin();
                        *sphere.position() * Vector::from(v) + offset
                    };
                    frame.line(BLUE, point(i), point(i + 1));
                }
            }
            frame.line(
                GREY,
                Vector::new(-6.0, -2.0 + dy, 0.0),
                Vector::new(6.0, -2.0 + dy, 0.0),
            );
            frames.push(frame);
        })?;
        rows.push(frames);
    }
    combine(rows, &[])
}

impl Frame {
    fn merge(&mut self, other: Frame) {
        self.boxes.extend(other.boxes);
        for (color, segments) in other.lines {
            for s in segments {
                let a = Vector::new(s[0], s[1], s[2]);
                let b = Vector::new(s[3], s[4], s[5]);
                self.line(color, a, b);
            }
        }
    }
}

fn number(out: &mut String, value: f32) {
    // Traces come from worlds validated finite after every step.
    let rounded = (value * 10_000.0).round() / 10_000.0;
    let _ = write!(out, "{}", if rounded == 0.0 { 0.0 } else { rounded });
}

fn array(out: &mut String, values: &[f32]) {
    out.push('[');
    for (i, &v) in values.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        number(out, v);
    }
    out.push(']');
}

/// Serializes frames as `flex-trace` v1; frame `n` is the state after `n` steps.
pub fn to_json(name: &str, frames: &[Frame]) -> String {
    let mut out = String::new();
    let _ = write!(
        out,
        "{{\"format\":\"flex-trace\",\"version\":1,\"name\":\"{name}\",\"frames\":["
    );
    for (i, frame) in frames.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("\n{\"boxes\":[");
        for (j, (center, rotation, half, color)) in frame.boxes.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            out.push_str("{\"center\":");
            array(&mut out, &[center.x, center.y, center.z]);
            out.push_str(",\"rotation\":");
            array(&mut out, rotation);
            out.push_str(",\"half_extents\":");
            array(&mut out, &[*half; 3]);
            out.push_str(",\"color\":");
            array(&mut out, color);
            out.push('}');
        }
        out.push_str("],\"lines\":[");
        for (j, (color, segments)) in frame.lines.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            out.push_str("{\"color\":");
            array(&mut out, color);
            out.push_str(",\"segments\":[");
            for (k, segment) in segments.iter().enumerate() {
                if k > 0 {
                    out.push(',');
                }
                array(&mut out, segment);
            }
            out.push_str("]}");
        }
        out.push_str("]}");
    }
    out.push_str("\n]}\n");
    out
}

fn quaternion(body: &RigidBody) -> [f32; 4] {
    let r = body.rotation();
    [r.x, r.y, r.z, r.w]
}

fn cuboid_corners(body: &RigidBody, half: f32) -> [Vector; 8] {
    let mut corners = [Vector::ZERO; 8];
    for (i, corner) in corners.iter_mut().enumerate() {
        let sign = |bit: usize| if i & bit == 0 { -half } else { half };
        *corner = *body.position() * Vector::new(sign(1), sign(2), sign(4));
    }
    corners
}

const CUBE_EDGES: [(usize, usize); 12] = [
    (0, 1),
    (2, 3),
    (4, 5),
    (6, 7),
    (0, 2),
    (1, 3),
    (4, 6),
    (5, 7),
    (0, 4),
    (1, 5),
    (2, 6),
    (3, 7),
];

/// TASK-022 layout: one row per run (no Z control above, control below); the
/// left panel is the lateral XY view, the right one the top-down XZ view with
/// world Z drawn upwards around the row centre.
pub const IMPACT_ROWS: [(bool, f32); 2] = [(false, 2.3), (true, -0.7)];
const XY_DX: f32 = -3.6;
const XZ_DX: f32 = 3.4;
const SOFT_CENTER_Y: f32 = 1.5;

fn impact_row(controlled: bool, dy: f32) -> Result<Vec<Frame>, String> {
    let color = if controlled {
        [0.25, 0.9, 0.45, 1.0]
    } else {
        [1.0, 0.5, 0.1, 1.0]
    };
    let top = |p: Vector| Vector::new(p.x + XZ_DX, SOFT_CENTER_Y + dy + p.z, 0.0);
    let side = |p: Vector| Vector::new(p.x + XY_DX, p.y + dy, p.z);
    let mut frames = Vec::new();
    measure_rigid_impact_observed(controlled, &mut |world, soft, projectile| {
        let mut frame = Frame::default();
        for z in [-0.5, 0.5] {
            frame.line(
                GREY,
                Vector::new(0.6, SOFT_CENTER_Y + dy + z, -0.1),
                Vector::new(7.0, SOFT_CENTER_Y + dy + z, -0.1),
            );
        }
        let body = &world.soft_bodies[soft];
        for edge in body.edges() {
            if !matches!(edge.kind, SoftBodyEdgeKind::Structural) {
                continue;
            }
            let [a, b] = edge.vertices.map(|i| body.particle_position(i as usize));
            frame.line(color, side(a), side(b));
            frame.line(color, top(a), top(b));
        }
        let rigid = &world.bodies[projectile];
        let center = rigid.translation();
        frame
            .boxes
            .push((side(center), quaternion(rigid), 0.3, BLUE));
        let corners = cuboid_corners(rigid, 0.3);
        for (a, b) in CUBE_EDGES {
            frame.line(BLUE, top(corners[a]), top(corners[b]));
        }
        frames.push(frame);
    })?;
    Ok(frames)
}

fn combine(rows: Vec<Vec<Frame>>, dividers: &[[f32; 6]]) -> Result<Vec<Frame>, String> {
    let count = rows.first().map_or(0, Vec::len);
    if rows.iter().any(|row| row.len() != count) {
        return Err("rows recorded different frame counts".into());
    }
    let mut frames = vec![Frame::default(); count];
    for row in rows {
        for (frame, part) in frames.iter_mut().zip(row) {
            frame.merge(part);
        }
    }
    for frame in &mut frames {
        for d in dividers {
            frame.line(
                GREY,
                Vector::new(d[0], d[1], d[2]),
                Vector::new(d[3], d[4], d[5]),
            );
        }
    }
    Ok(frames)
}

/// TASK-022: the off-centre rigid impact, without and with Z control.
pub fn impact_frames() -> Result<Vec<Frame>, String> {
    let rows = IMPACT_ROWS
        .iter()
        .map(|&(controlled, dy)| impact_row(controlled, dy))
        .collect::<Result<Vec<_>, _>>()?;
    combine(
        rows,
        &[
            [0.0, -1.9, -0.1, 0.0, 5.9, -0.1],
            [-7.0, 2.3, -0.1, 7.0, 2.3, -0.1],
        ],
    )
}

/// TASK-023 rows: (impact speed, break threshold, vertical offset).
pub const BONDED_ROWS: [(f32, Option<f32>, f32); 3] = [
    (0.4, Some(0.1), 3.4),
    (6.0, Some(0.1), 0.9),
    (6.0, None, -1.6),
];
const BONDED_DX: f32 = -4.0;

fn bonded_row(
    speed: f32,
    threshold: Option<f32>,
    dy: f32,
    color: Rgba,
) -> Result<Vec<Frame>, String> {
    let shift = |p: Vector| Vector::new(p.x + BONDED_DX, p.y + dy, p.z);
    let mut frames = Vec::new();
    measure_bonded_impact_observed(speed, threshold, &mut |f: BondedFrame<'_>| {
        frames.push(bonded_frame(f, color, shift));
    })?;
    Ok(frames)
}

fn bonded_frame(f: BondedFrame<'_>, color: Rgba, shift: impl Fn(Vector) -> Vector) -> Frame {
    let mut frame = Frame::default();
    for &handle in f.fragments {
        let body = &f.world.bodies[handle];
        frame.boxes.push((
            shift(body.translation()),
            quaternion(body),
            FRAGMENT_HALF,
            color,
        ));
    }
    let projectile = &f.world.bodies[f.projectile];
    frame.boxes.push((
        shift(projectile.translation()),
        quaternion(projectile),
        PROJECTILE_HALF,
        YELLOW,
    ));
    // Front face (+Z): white while intact, red on both sides after fracture.
    let h = FRAGMENT_HALF;
    let front = Vector::Z * (h + 0.01);
    for bond in f.bonds {
        let tangent = bond.local_anchors[0].cross(Vector::Z).normalize() * h;
        let face = |i: usize| {
            let body = &f.world.bodies[f.fragments[i]];
            let anchor = bond.local_anchors[i].normalize() * h + front;
            (
                shift(*body.position() * (anchor - tangent)),
                shift(*body.position() * (anchor + tangent)),
            )
        };
        if bond.joint.is_some() {
            let (a, b) = face(0);
            frame.line(WHITE, a, b);
        } else {
            for (a, b) in [face(0), face(1)] {
                frame.line(RED, a, b);
            }
        }
    }
    frame
}

/// Records the calibrated wall impact, including its initial frame.
pub fn wall_frames() -> Result<Vec<Frame>, String> {
    let mut frames = Vec::new();
    measure_wall_impact_observed(
        WALL_IMPACT_SPEED,
        Some(WALL_BREAK_THRESHOLD),
        true,
        &mut |f| frames.push(bonded_frame(f, [1.0, 0.5, 0.1, 1.0], |p| p)),
    )?;
    Ok(frames)
}

/// TASK-023: gentle impact, breaking impact and the same impact without threshold.
pub fn bonded_frames() -> Result<Vec<Frame>, String> {
    let colors = [
        [0.55, 0.6, 0.7, 1.0],
        [1.0, 0.5, 0.1, 1.0],
        [0.6, 0.4, 0.9, 1.0],
    ];
    let rows = BONDED_ROWS
        .iter()
        .zip(colors)
        .map(|(&(speed, threshold, dy), color)| bonded_row(speed, threshold, dy, color))
        .collect::<Result<Vec<_>, _>>()?;
    combine(
        rows,
        &[
            [-7.0, 3.65, -0.5, 7.0, 3.65, -0.5],
            [-7.0, 1.15, -0.5, 7.0, 1.15, -0.5],
        ],
    )
}
