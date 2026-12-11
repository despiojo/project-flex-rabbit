use flex_physics::ControlInput;
use winit::keyboard::{KeyCode, PhysicalKey};

#[derive(Default)]
pub struct HeldKeys {
    a: bool,
    d: bool,
    left: bool,
    right: bool,
    space: bool,
    down: bool,
    c: bool,
    shift: bool,
    x: bool,
    f: bool,
}

impl HeldKeys {
    pub fn update(&mut self, key: PhysicalKey, pressed: bool, consumed: bool) -> bool {
        let held = match key {
            PhysicalKey::Code(KeyCode::KeyA) => &mut self.a,
            PhysicalKey::Code(KeyCode::KeyD) => &mut self.d,
            PhysicalKey::Code(KeyCode::ArrowLeft) => &mut self.left,
            PhysicalKey::Code(KeyCode::ArrowRight) => &mut self.right,
            PhysicalKey::Code(KeyCode::Space) => &mut self.space,
            PhysicalKey::Code(KeyCode::ArrowDown) => &mut self.down,
            PhysicalKey::Code(KeyCode::KeyC) => &mut self.c,
            PhysicalKey::Code(KeyCode::ShiftLeft) => &mut self.shift,
            PhysicalKey::Code(KeyCode::KeyX) => &mut self.x,
            PhysicalKey::Code(KeyCode::KeyF) => &mut self.f,
            _ => return false,
        };
        // Releases must reach gameplay even when the inspector consumes them.
        if !pressed || !consumed {
            *held = pressed;
            true
        } else {
            false
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn control_input(&self) -> ControlInput {
        ControlInput {
            move_x: i8::from(self.d || self.right) as f32 - i8::from(self.a || self.left) as f32,
            jump: self.space,
            squeeze: self.down || self.c,
            heavy: self.shift || self.x,
            melt: self.f,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_opposites_and_releases_map_to_held_input() {
        let mut keys = HeldKeys::default();
        for key in [KeyCode::KeyA, KeyCode::ArrowLeft] {
            keys.update(PhysicalKey::Code(key), true, false);
        }
        assert_eq!(keys.control_input().move_x, -1.0);
        keys.update(PhysicalKey::Code(KeyCode::KeyA), false, false);
        assert_eq!(keys.control_input().move_x, -1.0);
        keys.update(PhysicalKey::Code(KeyCode::KeyD), true, false);
        assert_eq!(keys.control_input().move_x, 0.0);
        keys.update(PhysicalKey::Code(KeyCode::ArrowLeft), false, true);
        assert_eq!(keys.control_input().move_x, 1.0);
        keys.update(PhysicalKey::Code(KeyCode::ArrowRight), true, false);
        keys.update(PhysicalKey::Code(KeyCode::KeyD), false, false);
        assert_eq!(keys.control_input().move_x, 1.0);
        keys.update(PhysicalKey::Code(KeyCode::Space), true, false);
        assert!(keys.control_input().jump);
        keys.update(PhysicalKey::Code(KeyCode::Space), false, true);
        assert!(!keys.control_input().jump);
        keys.update(PhysicalKey::Code(KeyCode::KeyF), true, false);
        assert!(keys.control_input().melt);
        keys.clear();
        assert_eq!(keys.control_input(), ControlInput::default());
    }

    #[test]
    fn inspector_consumed_presses_do_not_start_movement() {
        let mut keys = HeldKeys::default();
        keys.update(PhysicalKey::Code(KeyCode::ArrowRight), true, true);
        keys.update(PhysicalKey::Code(KeyCode::Space), true, true);
        assert_eq!(keys.control_input(), ControlInput::default());
    }

    #[test]
    fn ability_keys_are_held_independently_and_release_even_when_consumed() {
        let mut keys = HeldKeys::default();
        keys.update(PhysicalKey::Code(KeyCode::ArrowDown), true, false);
        keys.update(PhysicalKey::Code(KeyCode::KeyC), true, false);
        keys.update(PhysicalKey::Code(KeyCode::ShiftLeft), true, false);
        keys.update(PhysicalKey::Code(KeyCode::KeyX), true, false);
        assert!(keys.control_input().squeeze);
        assert!(keys.control_input().heavy);

        keys.update(PhysicalKey::Code(KeyCode::ArrowDown), false, true);
        keys.update(PhysicalKey::Code(KeyCode::ShiftLeft), false, true);
        assert!(keys.control_input().squeeze);
        assert!(keys.control_input().heavy);
        keys.update(PhysicalKey::Code(KeyCode::KeyC), false, false);
        keys.update(PhysicalKey::Code(KeyCode::KeyX), false, false);
        assert!(!keys.control_input().squeeze);
        assert!(!keys.control_input().heavy);
    }
}
