#![forbid(unsafe_code)]
//! SigmaOS-service-deployer — service deployment CLI.
//!
//! Usage:
//!   sigmaos-deploy status | list | unit <name>
//!   sigmaos-deploy add <name> <exec> [--desc d] [--after a,b] [--restart always|on-failure|no]
//!                     [--env K=V] [--user u] [--health cmd] [--no-enable]
//!   sigmaos-deploy deploy <name> | undeploy <name> | restart <name> | logs <name> [n]
//!   sigmaos-deploy history
//!
//! Writes systemd unit files under /etc/systemd/system (needs root for
//! install/start); use SIGMAOS_DEPLOY_FILE to relocate state.

use sigmaos_service_deployer::{
    DeployBackend, HostBackend, RestartPolicy, ServiceDef, SigmaOSServiceDeployer,
};
use std::process::exit;

fn usage() -> ! {
    eprintln!(
        "usage: sigmaos-deploy <status|list|unit|add|deploy|undeploy|restart|logs|history> [args]"
    );
    exit(2);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        usage();
    }
    let db = SigmaOSServiceDeployer::default_path();
    let mut m = SigmaOSServiceDeployer::load(&db).unwrap_or_else(|_| SigmaOSServiceDeployer::new());
    let be = HostBackend::new();
    let cmd = args[0].as_str();
    let rest = &args[1..];
    let arg = |i: usize| -> &str { rest.get(i).map(|s| s.as_str()).unwrap_or_else(|| usage()) };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let result: Result<(), String> = (|| -> Result<(), String> {
        match cmd {
            "status" => {
                println!("{}", m.status_line());
                for (n, st, en) in m.status(&be) {
                    println!(
                        "{:<18} {:<12} boot={}",
                        n,
                        st.as_str(),
                        if en { "yes" } else { "no" }
                    );
                }
                Ok(())
            }
            "list" => {
                for s in m.services() {
                    println!(
                        "{:<18} {:<40} restart={} enabled={} after={}",
                        s.name,
                        s.exec_start,
                        s.restart.as_str(),
                        s.enabled,
                        s.after.join(",")
                    );
                }
                Ok(())
            }
            "unit" => {
                let s = m
                    .service(arg(0))
                    .ok_or_else(|| format!("no service {}", arg(0)))?;
                print!("{}", sigmaos_service_deployer::render_unit(s));
                Ok(())
            }
            "add" => {
                let name = arg(0);
                let exec = arg(1);
                let mut d = ServiceDef::new(name, exec);
                if let Some(i) = rest.iter().position(|a| a == "--desc") {
                    d.description = rest[i + 1].clone();
                }
                if let Some(i) = rest.iter().position(|a| a == "--after") {
                    d.after = rest[i + 1]
                        .split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                }
                if let Some(i) = rest.iter().position(|a| a == "--restart") {
                    d.restart = RestartPolicy::parse(&rest[i + 1]).map_err(|e| e.to_string())?;
                }
                for e in rest
                    .iter()
                    .filter(|a| a.starts_with("--env="))
                    .map(|s| &s[6..])
                {
                    d.env.push(e.to_string());
                }
                if let Some(i) = rest.iter().position(|a| a == "--user") {
                    d.user = Some(rest[i + 1].clone());
                }
                if let Some(i) = rest.iter().position(|a| a == "--health") {
                    d.health_check = Some(rest[i + 1].clone());
                }
                if rest.iter().any(|a| a == "--no-enable") {
                    d.enabled = false;
                }
                m.add_service(d).map_err(|e| e.to_string())?;
                println!("added {}", name);
                Ok(())
            }
            "deploy" => {
                m.deploy(arg(0), &be, now).map_err(|e| e.to_string())?;
                println!("deployed {}", arg(0));
                Ok(())
            }
            "undeploy" => {
                m.undeploy(arg(0), &be, now).map_err(|e| e.to_string())?;
                println!("undeployed {}", arg(0));
                Ok(())
            }
            "restart" => {
                m.restart(arg(0), &be, now).map_err(|e| e.to_string())?;
                println!("restarted {}", arg(0));
                Ok(())
            }
            "logs" => {
                let n = arg(0);
                let lines: u32 = rest.get(1).and_then(|s| s.parse().ok()).unwrap_or(20);
                print!("{}", be.logs(n, lines).map_err(|e| e.to_string())?);
                Ok(())
            }
            "history" => {
                for h in m.history.iter().rev().take(20) {
                    println!("{} {:<10} {:<10} {}", h.unix, h.service, h.action, h.detail);
                }
                if m.history.is_empty() {
                    println!("(empty)");
                }
                Ok(())
            }
            _ => usage(),
        }
    })();

    match result {
        Ok(()) => {
            if let Err(e) = m.save(&db) {
                eprintln!("sigmaos-deploy: warn: save: {e}");
            }
        }
        Err(e) => {
            eprintln!("sigmaos-deploy: {e}");
            exit(1);
        }
    }
}
