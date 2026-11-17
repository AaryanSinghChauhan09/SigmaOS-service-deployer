//! Integration tests for SigmaOS-omarchy-service-deployer.

use sigmaos_omarchy_service_deployer_lib::Component;

#[test]
fn component_initialises_and_runs() {
    let mut c = Component::new();
    c.init().expect("init should succeed");
    c.run().expect("run should succeed after init");
}
