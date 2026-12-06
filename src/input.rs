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
    shift_left: bool,
    x: bool,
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
            PhysicalKey::Code(KeyCode::ShiftLeft) => &mut self.shift_left,
            PhysicalKey::Code(KeyCode::KeyX) => &mut self.x,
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
            heavy: self.shift_left || self.x,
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
    fn ability_aliases_have_independent_held_states_and_leave_s_free() {
        let mut keys = HeldKeys::default();
        for (first, second, is_held) in [
            (
                KeyCode::ArrowDown,
                KeyCode::KeyC,
                (|input: ControlInput| input.squeeze) as fn(ControlInput) -> bool,
            ),
            (KeyCode::ShiftLeft, KeyCode::KeyX, |input: ControlInput| {
                input.heavy
            }),
        ] {
            assert!(!keys.update(PhysicalKey::Code(first), true, true));
            assert!(!is_held(keys.control_input()));
            assert!(keys.update(PhysicalKey::Code(first), true, false));
            assert!(is_held(keys.control_input()));
            assert!(keys.update(PhysicalKey::Code(second), true, false));
            assert!(keys.update(PhysicalKey::Code(first), false, true));
            assert!(is_held(keys.control_input()));
            assert!(keys.update(PhysicalKey::Code(second), false, true));
            assert!(!is_held(keys.control_input()));
        }
        assert!(!keys.update(PhysicalKey::Code(KeyCode::KeyS), true, false));
        assert_eq!(keys.control_input(), ControlInput::default());
    }
}
