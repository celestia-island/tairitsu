//! A guest that calls a `result<...>` op on an SSR host must get its WIT `err`
//! arm, not a host-call trap.
//!
//! The auto-stubs the build script generates are `func_wrap` closures whose
//! return type is `Result<T, wasmtime::Error>`. That OUTER `Result` is the
//! host-call channel: an `Err` there traps the guest. When the WIT return type is
//! itself `result<T, E>`, the stub has to answer on the VALUE channel --
//! `Ok((Err(msg),))` -- so the guest's own `err` arm sees the message. Returning
//! the outer `Err` instead makes a call the guest typed as fallible abort with a
//! trap it cannot match on (issue #232).
//!
//! The guest below is the smallest component that can observe which channel a
//! stub used: it calls `island-markdown.render` (the first non-manual
//! `-> result<..>` interface in the composed world), and returns whichever arm
//! the host wrote into the canonical-ABI return area. `ok` produces a sentinel
//! string; `err` returns the host's message verbatim. A trapping stub never gets
//! as far as writing anything. MUT:result-stub-arm

use tairitsu_ssr::linker::register_ssr_imports_direct;
use tairitsu_ssr::{SsrConfig, SsrHostState};
use wasmtime::component::{Component, Linker, Val};
use wasmtime::{Engine, Store};

/// The guest component: imports `island-markdown.render`, calls it from an
/// exported `run`, and hands back the arm it received.
const GUEST: &str = include_str!("result_stub_arm.wat");

/// What the guest returns when the stub took the `ok` arm.
const OK_SENTINEL: &str = "ok-arm";

#[test]
fn a_result_op_answers_the_guests_err_arm_instead_of_trapping() {
    let engine = Engine::new(&component_config()).expect("engine should build");
    let component = Component::new(&engine, GUEST).expect("guest component should compile");

    let mut store = Store::new(
        &engine,
        SsrHostState::with_config(SsrConfig::default()).expect("host state should build"),
    );
    let mut linker = Linker::new(&engine);
    linker.allow_shadowing(true);
    register_ssr_imports_direct(&mut linker).expect("SSR imports should register");

    let instance = linker
        .instantiate(&mut store, &component)
        .expect("guest should instantiate against the SSR host");
    let run = instance
        .get_func(&mut store, "run")
        .expect("the guest exports `run`");

    let mut results = [Val::String(String::new())];
    run.call(&mut store, &[], &mut results)
        // A stub on the outer `Err` channel traps here; the message is the
        // trap text, so this line is the exact failure the issue describes.
        .expect("a browser-only stub must answer, not trap");

    let Val::String(answer) = &results[0] else {
        panic!("`run` returns a string, got {:?}", results[0]);
    };
    assert_ne!(
        answer, OK_SENTINEL,
        "the stub answered the ok arm: a browser-only op must report its failure"
    );
    assert_eq!(
        answer, "island-markdown.render is browser-only, not available in SSR",
        "the guest must receive the stub's message on its own err arm"
    );
}

/// Component-model support is off in wasmtime's defaults.
fn component_config() -> wasmtime::Config {
    let mut config = wasmtime::Config::new();
    config.wasm_component_model(true);
    config
}
