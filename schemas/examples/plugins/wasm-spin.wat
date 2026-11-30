;; AG-31 example guest (ABI v1): behaves for 120 ticks and then enters an
;; infinite loop. The sandbox runs it out of fuel, the host marks only this
;; plugin `Faulted` (`wasm_trap: out_of_fuel`) and physics and other plugins
;; continue. Requests no capabilities.
;; `schemas\examples\plugins\wasm-spin.wasm` is this file compiled with
;; `wat 1.263.0`; a root test checks that both stay identical.
(module
  (memory (export "memory") 1)
  (data (i32.const 0) "examples.wasm-spin")
  (func (export "flex_api_version") (result i32) (i32.const 1))
  ;; ptr 0 | (len 18 << 32)
  (func (export "flex_name") (result i64) (i64.const 77309411328))
  (func (export "flex_capabilities") (result i32) (i32.const 0))
  (func (export "flex_on_step") (param $tick i64) (result i32)
    (if (i64.ge_s (local.get $tick) (i64.const 120))
      (then (loop $forever (br $forever))))
    (i32.const 0)))
