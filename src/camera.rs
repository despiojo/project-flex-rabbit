use flex_scene::CameraConfig;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraFollow {
    focus_x: f32,
}

impl CameraFollow {
    pub fn snap(player_x: f32, bounds_x: [f32; 2], half_width: f32) -> Self {
        Self {
            focus_x: clamp_focus(player_x, bounds_x, half_width),
        }
    }

    pub fn update(&mut self, player_x: f32, config: CameraConfig, half_width: f32) -> f32 {
        if player_x > self.focus_x + config.dead_zone_x {
            self.focus_x = player_x - config.dead_zone_x;
        } else if player_x < self.focus_x - config.dead_zone_x {
            self.focus_x = player_x + config.dead_zone_x;
        }
        self.focus_x = clamp_focus(self.focus_x, config.bounds_x, half_width);
        self.focus_x
    }
}

fn clamp_focus(focus_x: f32, bounds_x: [f32; 2], half_width: f32) -> f32 {
    let [minimum, maximum] = bounds_x;
    if maximum - minimum <= 2.0 * half_width {
        (minimum + maximum) * 0.5
    } else {
        focus_x.clamp(minimum + half_width, maximum - half_width)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(bounds_x: [f32; 2], dead_zone_x: f32) -> CameraConfig {
        CameraConfig {
            follow: true,
            bounds_x,
            dead_zone_x,
        }
    }

    #[test]
    fn follow_stays_still_inside_dead_zone_and_tracks_only_the_excess() {
        let mut camera = CameraFollow::snap(0.0, [-100.0, 100.0], 10.0);
        assert_eq!(camera.update(1.0, config([-100.0, 100.0], 2.0), 10.0), 0.0);
        assert_eq!(camera.update(5.0, config([-100.0, 100.0], 2.0), 10.0), 3.0);
        assert_eq!(
            camera.update(-3.0, config([-100.0, 100.0], 2.0), 10.0),
            -1.0
        );
    }

    #[test]
    fn follow_clamps_to_both_level_edges_and_centers_narrow_levels() {
        let camera_config = config([-20.0, 20.0], 1.5);
        let mut camera = CameraFollow::snap(-100.0, camera_config.bounds_x, 5.0);
        assert_eq!(camera.focus_x, -15.0);
        assert_eq!(camera.update(-100.0, camera_config, 5.0), -15.0);
        assert_eq!(camera.update(100.0, camera_config, 5.0), 15.0);

        let mut narrow = CameraFollow::snap(100.0, [-3.0, 5.0], 6.0);
        assert_eq!(narrow.update(0.0, config([-3.0, 5.0], 1.5), 6.0), 1.0);
    }
}
