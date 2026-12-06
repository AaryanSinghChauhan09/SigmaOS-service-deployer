// SPDX-License-Identifier: Apache-2.0
use sigmaos_service_deployer::*;

#[test]
fn end_to_end_deploy_workflow() {
    let mut m = SigmaOSServiceDeployer::new();
    let be = FakeBackend::new();
    // deploy dns pulls in net dep automatically
    m.deploy("sigmaos-dns", &be, 42).unwrap();
    assert_eq!(be.state("sigmaos-net").unwrap(), ServiceState::Active);
    assert_eq!(be.state("sigmaos-dns").unwrap(), ServiceState::Active);
    // health check path
    let mut d = ServiceDef::new("web", "/usr/bin/web");
    d.health_check = Some("true".into());
    m.add_service(d).unwrap();
    m.deploy("web", &be, 43).unwrap();
    // failing health → rollback
    be.health_ok.set(false);
    m.add_service({
        let mut x = ServiceDef::new("bad", "/usr/bin/bad");
        x.health_check = Some("false".into());
        x
    })
    .unwrap();
    assert!(m.deploy("bad", &be, 44).is_err());
    assert_eq!(be.state("bad").unwrap(), ServiceState::Inactive);
}
