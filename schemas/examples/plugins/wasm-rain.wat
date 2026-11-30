;; AG-31 example guest (ABI v1): drops a 0.5 m box every 30 ticks for the
;; first 600 ticks, cycling through seven X positions. Needs only
;; `spawn_bodies`; a rejected command (e.g. the box limit) is ignored.
;; `schemas\examples\plugins\wasm-rain.wasm` is this file compiled with
;; `wat 1.263.0`; a root test checks that both stay identical.
(module
  (import "flex" "add_box"
    (func $add_box (param f32 f32 f32 f32 f32 f32 f32 f32 f32 f32) (result i32)))
  (memory (export "memory") 1)
  (data (i32.const 0) "examples.wasm-rain")
  (func (export "flex_api_version") (result i32) (i32.const 1))
  ;; ptr 0 | (len 18 << 32)
  (func (export "flex_name") (result i64) (i64.const 77309411328))
  ;; spawn_bodies = 1 << 6
  (func (export "flex_capabilities") (result i32) (i32.const 64))
  (func (export "flex_on_step") (param $tick i64) (result i32)
    (if (i64.ge_s (local.get $tick) (i64.const 600)) (then (return (i32.const 0))))
    (if (i64.ne (i64.rem_s (local.get $tick) (i64.const 30)) (i64.const 0))
      (then (return (i32.const 0))))
    (drop
      (call $add_box
        ;; x = -3 + (tick / 30) % 7, y = 6, z = 0
        (f32.add
          (f32.const -3)
          (f32.convert_i64_s
            (i64.rem_s (i64.div_s (local.get $tick) (i64.const 30)) (i64.const 7))))
        (f32.const 6) (f32.const 0)
        (f32.const 0.25) (f32.const 0.25) (f32.const 0.25)
        (f32.const 1)
        (f32.const 0) (f32.const 0) (f32.const 0)))
    (i32.const 0)))
