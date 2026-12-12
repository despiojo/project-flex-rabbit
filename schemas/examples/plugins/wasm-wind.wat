;; Bounded wind and vortex, tuned for 60 fixed steps per second.
;; Compile with wat 1.263.0; the sandbox tests check byte-for-byte parity.
(module
  (import "flex" "box_count" (func $box_count (result i32)))
  (import "flex" "box_state" (func $box_state (param i32 i32) (result i32)))
  (import "flex" "apply_box_impulse" (func $apply_box_impulse (param i32 f32 f32 f32) (result i32)))
  (memory (export "memory") 1 1)
  (data (i32.const 0) "examples.wasm-wind")
  (func (export "flex_api_version") (result i32) (i32.const 1))
  ;; ptr 0 | (len 18 << 32)
  (func (export "flex_name") (result i64) (i64.const 77309411328))
  ;; read_bodies | command_bodies
  (func (export "flex_capabilities") (result i32) (i32.const 34))

  (func $gust (param $tick i64) (result f32)
    (local $phase i32) (local $x f32) (local $y f32)
    (local.set $phase (i32.wrap_i64 (i64.rem_u (local.get $tick) (i64.const 120))))
    (if (i32.ge_u (local.get $phase) (i32.const 60))
      (then (local.set $phase (i32.sub (local.get $phase) (i32.const 120)))))
    (local.set $x (f32.div (f32.convert_i32_s (local.get $phase)) (f32.const 60)))
    ;; Parabolic sine approximation with a polynomial correction.
    (local.set $y (f32.mul (f32.mul (f32.const 4) (local.get $x))
      (f32.sub (f32.const 1) (f32.abs (local.get $x)))))
    (f32.mul (f32.const 0.08)
      (f32.add (local.get $y) (f32.mul (f32.const 0.225)
        (f32.sub (f32.mul (local.get $y) (f32.abs (local.get $y))) (local.get $y))))))

  (func (export "flex_on_step") (param $tick i64) (result i32)
    (local $count i32) (local $index i32) (local $status i32)
    (local $wind f32) (local $x f32) (local $y f32) (local $r2 f32)
    (local $jx f32) (local $jy f32) (local $scale f32)
    (local.set $count (call $box_count))
    (if (i32.lt_s (local.get $count) (i32.const 0)) (then (return (local.get $count))))
    (local.set $wind (call $gust (local.get $tick)))
    (block $done
      (loop $next
        (br_if $done (i32.ge_u (local.get $index) (local.get $count)))
        (br_if $done (i32.ge_u (local.get $index) (i32.const 64)))
        (local.set $status (call $box_state (local.get $index) (i32.const 32)))
        (if (i32.eqz (local.get $status))
          (then
            (local.set $x (f32.load (i32.const 32)))
            (local.set $y (f32.sub (f32.load (i32.const 36)) (f32.const 3)))
            (local.set $r2 (f32.add (f32.mul (local.get $x) (local.get $x))
              (f32.mul (local.get $y) (local.get $y))))
            (local.set $jx (local.get $wind))
            (local.set $jy (f32.const 0))
            ;; Tangent (-y, x) about (0, 3), fading to zero at radius 4 m.
            (if (f32.lt (local.get $r2) (f32.const 16))
              (then
                (local.set $scale (f32.mul (f32.const 0.025)
                  (f32.sub (f32.const 1) (f32.mul (local.get $r2) (f32.const 0.0625)))))
                (local.set $jx (f32.sub (local.get $jx) (f32.mul (local.get $y) (local.get $scale))))
                (local.set $jy (f32.mul (local.get $x) (local.get $scale)))))
            ;; Clamp the combined impulse to 0.10 N*s without changing direction.
            (local.set $r2 (f32.add (f32.mul (local.get $jx) (local.get $jx))
              (f32.mul (local.get $jy) (local.get $jy))))
            (if (f32.gt (local.get $r2) (f32.const 0.01))
              (then
                (local.set $scale (f32.div (f32.const 0.10) (f32.sqrt (local.get $r2))))
                (local.set $jx (f32.mul (local.get $jx) (local.get $scale)))
                (local.set $jy (f32.mul (local.get $jy) (local.get $scale)))))
            ;; Do not wake a box with a zero impulse.
            (if (f32.gt (local.get $r2) (f32.const 0))
              (then
                (local.set $status (call $apply_box_impulse (local.get $index)
                  (local.get $jx) (local.get $jy) (f32.const 0)))
                (if (local.get $status) (then (return (local.get $status)))))))
          (else
            (if (i32.ne (local.get $status) (i32.const -3))
              (then (return (local.get $status))))))
        (local.set $index (i32.add (local.get $index) (i32.const 1)))
        (br $next)))
    (i32.const 0)))
