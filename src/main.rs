//! SigmaOS-omarchy-service-deployer — thin CLI entry point.
//!
//! The library lives in `src/lib.rs`; this binary only wires argv/stdout.

use sigmaos_omarchy_service_deployer_lib::Component;

fn main() {
    let mut component = Component::new();
    if let Err(e) = component.init().and_then(|_| component.run()) {
        eprintln!("SigmaOS-omarchy-service-deployer: {e}");
        std::process::exit(1);
    }
    println!("SigmaOS-omarchy-service-deployer: ok");
}
