//! Seguimiento horizontal de cámara, solo de render: nunca muta la física.

/// Foco X de la cámara lateral con zona muerta y límites de nivel.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CameraFollow {
    pub focus_x: f32,
}

impl CameraFollow {
    /// Coloca el foco sobre el jugador, respetando los límites.
    pub fn snap(&mut self, player_x: f32, bounds: [f32; 2], half_width: f32) {
        if valid(player_x, bounds, half_width) {
            self.focus_x = clamp_focus(player_x, bounds, half_width);
        }
    }

    /// Mueve el foco solo lo que el jugador sale de la zona muerta y lo
    /// limita para que la vista no salga de `bounds`.
    pub fn update(&mut self, player_x: f32, dead_zone: f32, bounds: [f32; 2], half_width: f32) {
        if !valid(player_x, bounds, half_width) || !dead_zone.is_finite() || dead_zone < 0.0 {
            return;
        }
        let offset = player_x - self.focus_x;
        let mut focus = self.focus_x;
        if offset > dead_zone {
            focus += offset - dead_zone;
        } else if offset < -dead_zone {
            focus += offset + dead_zone;
        }
        self.focus_x = clamp_focus(focus, bounds, half_width);
    }
}

fn valid(player_x: f32, bounds: [f32; 2], half_width: f32) -> bool {
    player_x.is_finite()
        && bounds.iter().all(|bound| bound.is_finite())
        && bounds[1] > bounds[0]
        && half_width.is_finite()
        && half_width > 0.0
}

fn clamp_focus(focus: f32, [min, max]: [f32; 2], half_width: f32) -> f32 {
    if max - min <= 2.0 * half_width {
        (min + max) * 0.5
    } else {
        focus.clamp(min + half_width, max - half_width)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOUNDS: [f32; 2] = [-20.0, 40.0];
    const HALF: f32 = 7.0;

    #[test]
    fn dead_zone_holds_then_moves_by_excess() {
        let mut camera = CameraFollow::default();
        camera.update(1.5, 1.5, BOUNDS, HALF);
        assert_eq!(camera.focus_x, 0.0);
        camera.update(-1.0, 1.5, BOUNDS, HALF);
        assert_eq!(camera.focus_x, 0.0);
        camera.update(4.0, 1.5, BOUNDS, HALF);
        assert_eq!(camera.focus_x, 2.5);
        camera.update(0.0, 1.5, BOUNDS, HALF);
        assert_eq!(camera.focus_x, 1.5);
    }

    #[test]
    fn focus_is_clamped_to_both_bounds() {
        let mut camera = CameraFollow::default();
        camera.update(100.0, 1.5, BOUNDS, HALF);
        assert_eq!(camera.focus_x, 33.0);
        camera.update(-100.0, 1.5, BOUNDS, HALF);
        assert_eq!(camera.focus_x, -13.0);
    }

    #[test]
    fn narrow_level_is_centered() {
        let mut camera = CameraFollow::default();
        camera.update(3.0, 0.0, [-2.0, 6.0], HALF);
        assert_eq!(camera.focus_x, 2.0);
        camera.snap(-50.0, [-2.0, 6.0], HALF);
        assert_eq!(camera.focus_x, 2.0);
        camera.snap(0.0, [-7.0, 7.0], HALF);
        assert_eq!(camera.focus_x, 0.0);
    }

    #[test]
    fn snap_places_focus_on_player_and_ignores_invalid_input() {
        let mut camera = CameraFollow::default();
        camera.snap(10.0, BOUNDS, HALF);
        assert_eq!(camera.focus_x, 10.0);
        camera.snap(f32::NAN, BOUNDS, HALF);
        camera.update(20.0, 1.5, BOUNDS, 0.0);
        camera.update(20.0, f32::NAN, BOUNDS, HALF);
        assert_eq!(camera.focus_x, 10.0);
    }
}
