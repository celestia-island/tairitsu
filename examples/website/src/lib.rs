//! Tairitsu Website - Documentation and Demo

mod app;
pub mod bootstrap;
mod components;
mod i18n;
mod markdown;
mod pages;
mod theme;

use anyhow::Result;

pub use app::App;
use tracing::{error, info};

pub fn run_app() -> Result<()> {
    info!("Tairitsu Website starting...");

    // The bootstrap order lives in one place (bootstrap::boot_app) so the
    // native lane, the wasm lane and the guides cannot drift apart:
    // register the component, render the first frame inside it, wire the
    // runtime, then store the baseline.
    let mut host = bootstrap::platform_host()?;
    let booted = bootstrap::boot_app(&mut host, || App.render())?;
    info!(
        "component {} bootstrapped ({} mounted root child node(s))",
        booted.component_id,
        booted.vnode.mounted_child_count()
    );

    info!("Tairitsu Website loaded and rendered!");
    Ok(())
}

#[unsafe(no_mangle)]
pub extern "C" fn run() {
    if let Err(err) = run_app() {
        error!("website run failed: {err}");
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn tairitsu_component_bootstrap() {
    run();
}
