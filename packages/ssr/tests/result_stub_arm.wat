;; A guest that calls one imported WIT op typed `result<string, string>` and
;; hands back the arm it received. Used by result_stub_arm.rs.
;;
;; Layout this file relies on (one 64 KiB page, offsets chosen by hand):
;;   0..12   the canonical-ABI return area for the CALLED import
;;           (discriminant @0, then payload: ptr @4, len @8)
;;   1024    the `src` string handed to the import
;;   2048+   what `realloc` hands out (the host parks the err string here)
;;   64..72  the return area for THIS component's exported `run`
;;   4096    the `ok`-arm sentinel bytes
(component
  ;; The runtime module owns the linear memory the canonical ABI uses, so the
  ;; lowered import's memory (and the realloc it needs) exist up front.
  (core module $rt
    (memory (export "memory") 1)
    (global $bump (mut i32) (i32.const 2048))
    (func (export "realloc") (param i32 i32 i32 i32) (result i32)
      (local $ret i32)
      (local.set $ret (global.get $bump))
      (global.set $bump (i32.add (global.get $bump) (local.get 3)))
      (local.get $ret))
    (data (i32.const 1024) "hi")
    (data (i32.const 4096) "ok-arm"))

  (core instance $rt_inst (instantiate $rt))
  (alias core export $rt_inst "memory" (core memory $memory))
  (alias core export $rt_inst "realloc" (core func $realloc))

  (type $imark-ty (instance
    (type $render-ty (func (param "src" string) (result (result string (error string)))))
    (export "render" (func (type $render-ty)))))
  (import "tairitsu-browser:full/island-markdown@0.2.0" (instance $imark (type $imark-ty)))
  (alias export $imark "render" (func $render))
  (core func $render_lowered (canon lower (func $render) (memory $memory) (realloc $realloc)))

  (core module $guest
    (import "env" "memory" (memory 1))
    ;; A `result<string, string>` return does not flatten into the single result
    ;; the canonical ABI allows, so the lowered import takes a return-area
    ;; pointer as its third argument instead of returning anything. MUT:result-stub-arm
    (import "env" "render" (func $render (param i32 i32 i32)))
    (func (export "run") (result i32)
      (call $render (i32.const 1024) (i32.const 2) (i32.const 0))
      (if (i32.eq (i32.load (i32.const 0)) (i32.const 1))
        (then
          ;; err arm: hand the host's string straight back to the caller
          (i32.store (i32.const 64) (i32.load (i32.const 4)))
          (i32.store (i32.const 68) (i32.load (i32.const 8))))
        (else
          ;; ok arm: the arm the host must NOT take — return a sentinel
          (i32.store (i32.const 64) (i32.const 4096))
          (i32.store (i32.const 68) (i32.const 6))))
      (i32.const 64)))

  ;; The guest needs its own memory and the lowered import: assemble them into
  ;; one core instance and instantiate the guest against it.
  (core instance $env
    (export "memory" (memory $memory))
    (export "render" (func $render_lowered)))
  (core instance $guest_inst (instantiate $guest (with "env" (instance $env))))
  (alias core export $guest_inst "run" (core func $run_core))
  ;; A lifted export whose result does not fit the flat result limit therefore
  ;; RETURNS the return-area pointer. MUT:result-stub-arm
  (func $run (result string) (canon lift (core func $run_core) (memory $memory) (realloc $realloc)))
  (export "run" (func $run))
)