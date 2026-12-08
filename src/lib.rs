#![forbid(unsafe_code)]
// SPDX-License-Identifier: GPL-3.0-or-later
//!
//! SigmaOS-service-deployer — service deployment manager.
//!
//! Manages SigmaOS services end-to-end:
//! - service definitions (name, exec start/stop, restart policy,
//!   environment, dependencies, resource hints)
//! - unit-file rendering (systemd-style .service / SigmaOS-native .svc)
//! - deployment lifecycle: install → enable → start → health-check →
//!   rollback on failure
//! - runtime state tracking via injectable `DeployBackend`
//!
//! Backend abstraction keeps tests deterministic; HostBackend shells
//! out to `systemctl`/`rc-service` style commands.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

/// Restart policy for a service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RestartPolicy {
    /// Never auto-restart.
    No,
    /// Restart on clean exit too.
    Always,
    /// Restart only on non-zero exit.
    OnFailure,
    /// Restart only on signals.
    OnAbnormal,
}
impl RestartPolicy {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::No => "no",
            Self::Always => "always",
            Self::OnFailure => "on-failure",
            Self::OnAbnormal => "on-abnormal",
        }
    }
    pub fn parse(s: &str) -> Result<Self, DeployError> {
        match s {
            "no" => Ok(Self::No),
            "always" => Ok(Self::Always),
            "on-failure" => Ok(Self::OnFailure),
            "on-abnormal" => Ok(Self::OnAbnormal),
            other => Err(DeployError::BadRestart(other.into())),
        }
    }
}

/// Service runtime state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ServiceState {
    Inactive,
    Activating,
    Active,
    Deactivating,
    Failed,
}
impl ServiceState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Inactive => "inactive",
            Self::Activating => "activating",
            Self::Active => "active",
            Self::Deactivating => "deactivating",
            Self::Failed => "failed",
        }
    }
}

/// Service definition (declarative).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ServiceDef {
    /// Unique service name e.g. "sigmaos-net".
    pub name: String,
    /// Human description.
    pub description: String,
    /// ExecStart command line (split on whitespace for unit file).
    pub exec_start: String,
    /// ExecStop command (optional; default SIGTERM).
    pub exec_stop: Option<String>,
    /// Working directory.
    pub working_dir: Option<String>,
    /// User to run as.
    pub user: Option<String>,
    /// Environment variables KEY=VAL.
    pub env: Vec<String>,
    /// Services that must be active first.
    pub after: Vec<String>,
    /// Services that must be stopped before this one stops.
    pub requires: Vec<String>,
    /// Restart policy.
    pub restart: RestartPolicy,
    /// Restart delay seconds.
    pub restart_sec: u32,
    /// Start timeout seconds (0 = default).
    pub timeout_start: u32,
    /// Health check: command that must exit 0 while active.
    pub health_check: Option<String>,
    /// Health check interval seconds.
    pub health_interval: u32,
    /// Auto-start at boot.
    pub enabled: bool,
}

impl ServiceDef {
    pub fn new(name: &str, exec: &str) -> Self {
        Self {
            name: name.into(),
            description: String::new(),
            exec_start: exec.into(),
            exec_stop: None,
            working_dir: None,
            user: None,
            env: vec![],
            after: vec![],
            requires: vec![],
            restart: RestartPolicy::OnFailure,
            restart_sec: 5,
            timeout_start: 30,
            health_check: None,
            health_interval: 30,
            enabled: true,
        }
    }
}

/// Rendered unit file content.
pub fn render_unit(def: &ServiceDef) -> String {
    let mut s = String::new();
    s.push_str("[Unit]\n");
    if !def.description.is_empty() {
        s.push_str(&format!("Description={}\n", def.description));
    }
    if !def.after.is_empty() {
        s.push_str(&format!("After={}\n", def.after.join(" ")));
    }
    if !def.requires.is_empty() {
        s.push_str(&format!("Requires={}\n", def.requires.join(" ")));
    }
    s.push_str("\n[Service]\n");
    s.push_str("Type=simple\n");
    s.push_str(&format!("ExecStart={}\n", def.exec_start));
    if let Some(stop) = &def.exec_stop {
        s.push_str(&format!("ExecStop={}\n", stop));
    }
    if let Some(wd) = &def.working_dir {
        s.push_str(&format!("WorkingDirectory={}\n", wd));
    }
    if let Some(u) = &def.user {
        s.push_str(&format!("User={}\n", u));
    }
    for e in &def.env {
        s.push_str(&format!("Environment={}\n", e));
    }
    s.push_str(&format!("Restart={}\n", def.restart.as_str()));
    s.push_str(&format!("RestartSec={}\n", def.restart_sec));
    if def.timeout_start > 0 {
        s.push_str(&format!("TimeoutStartSec={}\n", def.timeout_start));
    }
    if let Some(hc) = &def.health_check {
        s.push_str(&format!("ExecStartPost={}\n", hc)); // simple health wiring
    }
    s.push_str("\n[Install]\n");
    if def.enabled {
        s.push_str("WantedBy=multi-user.target\n");
    }
    s
}

#[derive(Debug, Clone, PartialEq)]
pub enum DeployError {
    DuplicateService(String),
    NoSuchService(String),
    BadRestart(String),
    CycleDetected(String),
    Backend(String),
    HealthCheckFailed(String),
    DeployFailed(String),
}
impl fmt::Display for DeployError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateService(n) => write!(f, "service {n} exists"),
            Self::NoSuchService(n) => write!(f, "no service {n}"),
            Self::BadRestart(r) => write!(f, "bad restart policy {r}"),
            Self::CycleDetected(c) => write!(f, "dependency cycle at {c}"),
            Self::Backend(e) => write!(f, "backend: {e}"),
            Self::HealthCheckFailed(s) => write!(f, "health check failed for {s}"),
            Self::DeployFailed(s) => write!(f, "deploy failed for {s}"),
        }
    }
}
impl std::error::Error for DeployError {}

/// Backend for service manager interaction.
pub trait DeployBackend {
    /// Install unit file content at path.
    fn install_unit(&self, name: &str, content: &str) -> Result<PathBuf, String>;
    /// Remove unit file.
    fn remove_unit(&self, name: &str) -> Result<(), String>;
    /// Start service.
    fn start(&self, name: &str) -> Result<(), String>;
    /// Stop service.
    fn stop(&self, name: &str) -> Result<(), String>;
    /// Restart service.
    fn restart(&self, name: &str) -> Result<(), String>;
    /// Enable at boot.
    fn enable(&self, name: &str) -> Result<(), String>;
    /// Disable at boot.
    fn disable(&self, name: &str) -> Result<(), String>;
    /// Current state.
    fn state(&self, name: &str) -> Result<ServiceState, String>;
    /// Run health check command; Ok(()) = healthy.
    fn health_check(&self, cmd: &str) -> Result<(), String>;
    /// Recent log lines.
    fn logs(&self, name: &str, lines: u32) -> Result<String, String>;
}

/// Host backend: writes unit files + invokes systemctl when present.
pub struct HostBackend {
    pub unit_dir: PathBuf,
    pub use_systemctl: bool,
}
impl HostBackend {
    pub fn new() -> Self {
        Self {
            unit_dir: PathBuf::from("/etc/systemd/system"),
            use_systemctl: which_exists("systemctl"),
        }
    }
    fn svc(&self, args: &[&str]) -> Result<String, String> {
        let out = std::process::Command::new("systemctl")
            .args(args)
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).to_string())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    }
}
fn which_exists(cmd: &str) -> bool {
    std::env::var("PATH")
        .unwrap_or_default()
        .split(':')
        .any(|d| Path::new(d).join(cmd).exists())
}
impl DeployBackend for HostBackend {
    fn install_unit(&self, name: &str, content: &str) -> Result<PathBuf, String> {
        let path = self.unit_dir.join(format!("{}.service", name));
        if let Some(par) = path.parent() {
            std::fs::create_dir_all(par).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, content).map_err(|e| e.to_string())?;
        if self.use_systemctl {
            let _ = self.svc(&["daemon-reload"]);
        }
        Ok(path)
    }
    fn remove_unit(&self, name: &str) -> Result<(), String> {
        let path = self.unit_dir.join(format!("{}.service", name));
        let _ = std::fs::remove_file(&path);
        if self.use_systemctl {
            let _ = self.svc(&["daemon-reload"]);
        }
        Ok(())
    }
    fn start(&self, n: &str) -> Result<(), String> {
        if self.use_systemctl {
            self.svc(&["start", n]).map(|_| ())
        } else {
            Err("systemctl unavailable".into())
        }
    }
    fn stop(&self, n: &str) -> Result<(), String> {
        if self.use_systemctl {
            self.svc(&["stop", n]).map(|_| ())
        } else {
            Err("systemctl unavailable".into())
        }
    }
    fn restart(&self, n: &str) -> Result<(), String> {
        if self.use_systemctl {
            self.svc(&["restart", n]).map(|_| ())
        } else {
            Err("systemctl unavailable".into())
        }
    }
    fn enable(&self, n: &str) -> Result<(), String> {
        if self.use_systemctl {
            self.svc(&["enable", n]).map(|_| ())
        } else {
            Err("systemctl unavailable".into())
        }
    }
    fn disable(&self, n: &str) -> Result<(), String> {
        if self.use_systemctl {
            self.svc(&["disable", n]).map(|_| ())
        } else {
            Err("systemctl unavailable".into())
        }
    }
    fn state(&self, n: &str) -> Result<ServiceState, String> {
        if !self.use_systemctl {
            return Ok(ServiceState::Inactive);
        }
        let out = self.svc(&["is-active", n]).unwrap_or_default();
        Ok(match out.trim() {
            "active" => ServiceState::Active,
            "activating" => ServiceState::Activating,
            "deactivating" => ServiceState::Deactivating,
            "failed" => ServiceState::Failed,
            _ => ServiceState::Inactive,
        })
    }
    fn health_check(&self, cmd: &str) -> Result<(), String> {
        let out = std::process::Command::new("sh")
            .arg("-c")
            .arg(cmd)
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    }
    fn logs(&self, n: &str, lines: u32) -> Result<String, String> {
        if self.use_systemctl {
            self.svc(&["status", n, "--no-pager", "-n", &lines.to_string()])
        } else {
            Ok(format!("(logs unavailable for {n})"))
        }
    }
}
impl Default for HostBackend {
    fn default() -> Self {
        Self::new()
    }
}

/// In-memory backend for tests.
pub struct FakeBackend {
    pub units: std::cell::RefCell<BTreeMap<String, String>>,
    pub states: std::cell::RefCell<BTreeMap<String, ServiceState>>,
    pub enabled: std::cell::RefCell<BTreeSet<String>>,
    pub start_fails: std::cell::RefCell<BTreeSet<String>>,
    pub health_ok: std::cell::Cell<bool>,
}
impl Default for FakeBackend {
    fn default() -> Self {
        Self {
            units: std::cell::RefCell::new(BTreeMap::new()),
            states: std::cell::RefCell::new(BTreeMap::new()),
            enabled: std::cell::RefCell::new(BTreeSet::new()),
            start_fails: std::cell::RefCell::new(BTreeSet::new()),
            health_ok: std::cell::Cell::new(true),
        }
    }
}
impl FakeBackend {
    pub fn new() -> Self {
        Self::default()
    }
}
impl DeployBackend for FakeBackend {
    fn install_unit(&self, n: &str, c: &str) -> Result<PathBuf, String> {
        self.units.borrow_mut().insert(n.into(), c.into());
        self.states
            .borrow_mut()
            .insert(n.into(), ServiceState::Inactive);
        Ok(PathBuf::from(format!("/fake/{}.service", n)))
    }
    fn remove_unit(&self, n: &str) -> Result<(), String> {
        self.units.borrow_mut().remove(n);
        self.states.borrow_mut().remove(n);
        self.enabled.borrow_mut().remove(n);
        Ok(())
    }
    fn start(&self, n: &str) -> Result<(), String> {
        if self.start_fails.borrow().contains(n) {
            self.states
                .borrow_mut()
                .insert(n.into(), ServiceState::Failed);
            return Err("start failed".into());
        }
        self.states
            .borrow_mut()
            .insert(n.into(), ServiceState::Active);
        Ok(())
    }
    fn stop(&self, n: &str) -> Result<(), String> {
        self.states
            .borrow_mut()
            .insert(n.into(), ServiceState::Inactive);
        Ok(())
    }
    fn restart(&self, n: &str) -> Result<(), String> {
        self.stop(n)?;
        self.start(n)
    }
    fn enable(&self, n: &str) -> Result<(), String> {
        self.enabled.borrow_mut().insert(n.into());
        Ok(())
    }
    fn disable(&self, n: &str) -> Result<(), String> {
        self.enabled.borrow_mut().remove(n);
        Ok(())
    }
    fn state(&self, n: &str) -> Result<ServiceState, String> {
        Ok(*self
            .states
            .borrow()
            .get(n)
            .unwrap_or(&ServiceState::Inactive))
    }
    fn health_check(&self, _cmd: &str) -> Result<(), String> {
        if self.health_ok.get() {
            Ok(())
        } else {
            Err("unhealthy".into())
        }
    }
    fn logs(&self, n: &str, _l: u32) -> Result<String, String> {
        Ok(format!("fake logs for {}", n))
    }
}

/// Service deployer: registry + deploy orchestration.
pub struct SigmaOSServiceDeployer {
    pub services: BTreeMap<String, ServiceDef>,
    /// Deployment history (name → last deploy result).
    pub history: Vec<DeployRecord>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DeployRecord {
    pub service: String,
    pub action: String,
    pub ok: bool,
    pub detail: String,
    pub unix: u64,
}

impl SigmaOSServiceDeployer {
    pub fn new() -> Self {
        let mut m = Self {
            services: BTreeMap::new(),
            history: vec![],
        };
        m.seed();
        m
    }

    fn seed(&mut self) {
        let seeds = [
            (
                "sigmaos-net",
                "SigmaOS networking",
                "/usr/bin/sigmaos-netd",
                vec!["network.target"],
                true,
            ),
            (
                "sigmaos-dns",
                "SigmaOS DNS resolver",
                "/usr/bin/sigmaos-dnsd",
                vec!["sigmaos-net"],
                true,
            ),
            (
                "sigmaos-log",
                "SigmaOS log daemon",
                "/usr/bin/sigmaos-logd",
                vec![],
                true,
            ),
        ];
        for (name, desc, exec, after, enabled) in seeds {
            let mut d = ServiceDef::new(name, exec);
            d.description = desc.into();
            d.after = after.iter().map(|s| s.to_string()).collect();
            d.enabled = enabled;
            self.services.insert(name.into(), d);
        }
    }

    pub fn add_service(&mut self, def: ServiceDef) -> Result<(), DeployError> {
        if self.services.contains_key(&def.name) {
            return Err(DeployError::DuplicateService(def.name.clone()));
        }
        // validate dependency graph acyclic
        let mut g: BTreeMap<String, Vec<String>> = self
            .services
            .iter()
            .map(|(k, v)| (k.clone(), v.after.clone()))
            .collect();
        g.insert(def.name.clone(), def.after.clone());
        if has_cycle(&g) {
            return Err(DeployError::CycleDetected(def.name.clone()));
        }
        self.services.insert(def.name.clone(), def);
        Ok(())
    }

    pub fn remove_service(&mut self, name: &str) -> Result<(), DeployError> {
        // can't remove if others depend on it
        for s in self.services.values() {
            if s.after.iter().any(|a| a == name) || s.requires.iter().any(|r| r == name) {
                return Err(DeployError::DeployFailed(format!(
                    "{name} is a dependency of {}",
                    s.name
                )));
            }
        }
        if self.services.remove(name).is_none() {
            return Err(DeployError::NoSuchService(name.into()));
        }
        Ok(())
    }

    pub fn service(&self, name: &str) -> Option<&ServiceDef> {
        self.services.get(name)
    }
    pub fn services(&self) -> impl Iterator<Item = &ServiceDef> {
        self.services.values()
    }

    /// Topological order of services (after-deps first).
    pub fn deploy_order(&self) -> Result<Vec<String>, DeployError> {
        let mut order = vec![];
        let mut visited: BTreeSet<String> = BTreeSet::new();
        let mut temp: BTreeSet<String> = BTreeSet::new();
        let mut g: BTreeMap<String, Vec<String>> = self
            .services
            .iter()
            .map(|(k, v)| (k.clone(), v.after.clone()))
            .collect();
        // only include deps that exist as services
        for v in g.values_mut() {
            v.retain(|d| self.services.contains_key(d));
        }
        fn visit(
            n: &str,
            g: &BTreeMap<String, Vec<String>>,
            visited: &mut BTreeSet<String>,
            temp: &mut BTreeSet<String>,
            order: &mut Vec<String>,
        ) -> Result<(), DeployError> {
            if visited.contains(n) {
                return Ok(());
            }
            if !temp.insert(n.into()) {
                return Err(DeployError::CycleDetected(n.into()));
            }
            if let Some(deps) = g.get(n) {
                for d in deps {
                    visit(d, g, visited, temp, order)?;
                }
            }
            temp.remove(n);
            visited.insert(n.into());
            order.push(n.into());
            Ok(())
        }
        let names: Vec<String> = self.services.keys().cloned().collect();
        for n in &names {
            visit(n, &g, &mut visited, &mut temp, &mut order)?;
        }
        Ok(order)
    }

    /// Deploy a service: install unit → enable → start deps → start → health check.
    /// Rolls back (stop+remove) on failure.
    pub fn deploy<B: DeployBackend>(
        &mut self,
        name: &str,
        be: &B,
        now: u64,
    ) -> Result<(), DeployError> {
        let def = self
            .services
            .get(name)
            .ok_or_else(|| DeployError::NoSuchService(name.into()))?
            .clone();
        // 1. install unit
        let unit = render_unit(&def);
        be.install_unit(name, &unit).map_err(DeployError::Backend)?;
        // 2. enable
        if def.enabled {
            be.enable(name).map_err(DeployError::Backend)?;
        }
        // 3. start dependencies first
        let order = self.deploy_order()?;
        for dep in &order {
            if dep == name {
                break;
            }
            if def.after.contains(dep) || def.requires.contains(dep) {
                if let Ok(ServiceState::Active) | Ok(ServiceState::Activating) = be.state(dep) {
                    continue; // already running
                }
                be.start(dep).map_err(|e| {
                    self.rollback(name, be);
                    DeployError::DeployFailed(format!("dep {dep}: {e}"))
                })?;
            }
        }
        // 4. start self
        be.start(name).map_err(|e| {
            self.rollback(name, be);
            DeployError::DeployFailed(format!("start: {e}"))
        })?;
        // 5. health check
        if let Some(hc) = &def.health_check {
            std::thread::sleep(std::time::Duration::from_millis(50)); // let service settle
            if be.health_check(hc).is_err() {
                self.rollback(name, be);
                return Err(DeployError::HealthCheckFailed(name.into()));
            }
        }
        self.history.push(DeployRecord {
            service: name.into(),
            action: "deploy".into(),
            ok: true,
            detail: "deployed+healthy".into(),
            unix: now,
        });
        Ok(())
    }

    fn rollback<B: DeployBackend>(&self, name: &str, be: &B) {
        let _ = be.stop(name);
        let _ = be.disable(name);
        let _ = be.remove_unit(name);
    }

    /// Stop + disable + remove unit.
    pub fn undeploy<B: DeployBackend>(
        &mut self,
        name: &str,
        be: &B,
        now: u64,
    ) -> Result<(), DeployError> {
        if !self.services.contains_key(name) {
            return Err(DeployError::NoSuchService(name.into()));
        }
        // stop dependents first
        let dependents: Vec<String> = self
            .services
            .values()
            .filter(|s| {
                s.after.contains(&name.to_string()) || s.requires.contains(&name.to_string())
            })
            .map(|s| s.name.clone())
            .collect();
        for d in dependents {
            let _ = be.stop(&d);
        }
        be.stop(name).map_err(DeployError::Backend)?;
        be.disable(name).map_err(DeployError::Backend)?;
        be.remove_unit(name).map_err(DeployError::Backend)?;
        self.history.push(DeployRecord {
            service: name.into(),
            action: "undeploy".into(),
            ok: true,
            detail: "removed".into(),
            unix: now,
        });
        Ok(())
    }

    /// Restart a running service.
    pub fn restart<B: DeployBackend>(
        &mut self,
        name: &str,
        be: &B,
        now: u64,
    ) -> Result<(), DeployError> {
        if !self.services.contains_key(name) {
            return Err(DeployError::NoSuchService(name.into()));
        }
        be.restart(name).map_err(DeployError::Backend)?;
        self.history.push(DeployRecord {
            service: name.into(),
            action: "restart".into(),
            ok: true,
            detail: "restarted".into(),
            unix: now,
        });
        Ok(())
    }

    /// All services with their runtime state.
    pub fn status<B: DeployBackend>(&self, be: &B) -> Vec<(String, ServiceState, bool)> {
        self.services
            .values()
            .map(|s| {
                let st = be.state(&s.name).unwrap_or(ServiceState::Inactive);
                let en = be.state(&s.name).is_ok(); // enabled tracked separately
                let _ = en;
                (s.name.clone(), st, s.enabled)
            })
            .collect()
    }

    pub fn status_line(&self) -> String {
        format!(
            "deployer: {} services, {} deploy records",
            self.services.len(),
            self.history.len()
        )
    }
}

fn has_cycle(g: &BTreeMap<String, Vec<String>>) -> bool {
    let mut visited = BTreeSet::new();
    let mut temp = BTreeSet::new();
    fn visit(
        n: &str,
        g: &BTreeMap<String, Vec<String>>,
        v: &mut BTreeSet<String>,
        t: &mut BTreeSet<String>,
    ) -> bool {
        if v.contains(n) {
            return false;
        }
        if !t.insert(n.into()) {
            return true;
        }
        if let Some(deps) = g.get(n) {
            for d in deps {
                if visit(d, g, v, t) {
                    return true;
                }
            }
        }
        t.remove(n);
        v.insert(n.into());
        false
    }
    for n in g.keys() {
        if visit(n, g, &mut visited, &mut temp) {
            return true;
        }
    }
    false
}

impl Default for SigmaOSServiceDeployer {
    fn default() -> Self {
        Self::new()
    }
}

// ---- persistence ----
#[derive(serde::Serialize, serde::Deserialize)]
struct Persist {
    services: Vec<ServiceDef>,
    history: Vec<DeployRecord>,
}
impl SigmaOSServiceDeployer {
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let p = Persist {
            services: self.services.values().cloned().collect(),
            history: self.history.clone(),
        };
        let j = serde_json::to_string_pretty(&p).map_err(|e| e.to_string())?;
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(path, j).map_err(|e| e.to_string())
    }
    pub fn load(path: &Path) -> Result<Self, String> {
        let txt = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let p: Persist = serde_json::from_str(&txt).map_err(|e| e.to_string())?;
        let mut m = Self {
            services: BTreeMap::new(),
            history: p.history,
        };
        for s in p.services {
            m.services.insert(s.name.clone(), s);
        }
        Ok(m)
    }
    pub fn default_path() -> PathBuf {
        if let Ok(p) = std::env::var("SIGMAOS_DEPLOY_FILE") {
            return PathBuf::from(p);
        }
        PathBuf::from(std::env::var("XDG_DATA_HOME").unwrap_or_else(|_| {
            format!(
                "{}/.local/share",
                std::env::var("HOME").unwrap_or_else(|_| "/tmp".into())
            )
        }))
        .join("sigmaos/deployer.json")
    }
}

impl SigmaOSServiceDeployer {
    #[cfg(test)]
    fn deploy_record_only(&mut self) {
        self.history.push(DeployRecord {
            service: "x".into(),
            action: "deploy".into(),
            ok: true,
            detail: "t".into(),
            unix: 0,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_render() {
        let mut d = ServiceDef::new("test-svc", "/usr/bin/test --flag");
        d.description = "Test service".into();
        d.after = vec!["network.target".into()];
        d.env = vec!["FOO=bar".into()];
        d.restart = RestartPolicy::Always;
        let u = render_unit(&d);
        assert!(u.contains("ExecStart=/usr/bin/test --flag"));
        assert!(u.contains("After=network.target"));
        assert!(u.contains("Environment=FOO=bar"));
        assert!(u.contains("Restart=always"));
        assert!(u.contains("WantedBy=multi-user.target"));
    }

    #[test]
    fn restart_policy_parse() {
        assert_eq!(
            RestartPolicy::parse("always").unwrap(),
            RestartPolicy::Always
        );
        assert_eq!(RestartPolicy::parse("no").unwrap(), RestartPolicy::No);
        assert!(RestartPolicy::parse("bogus").is_err());
    }

    #[test]
    fn add_service_and_deps() {
        let mut m = SigmaOSServiceDeployer::new();
        assert_eq!(m.services.len(), 3);
        // dependency order: sigmaos-dns after sigmaos-net
        let order = m.deploy_order().unwrap();
        let ni = order.iter().position(|s| s == "sigmaos-net").unwrap();
        let di = order.iter().position(|s| s == "sigmaos-dns").unwrap();
        assert!(ni < di);
        // duplicate rejected
        let dup = ServiceDef::new("sigmaos-net", "/x");
        assert!(m.add_service(dup).is_err());
        // cycle rejected
        let mut a = ServiceDef::new("svc-a", "/a");
        a.after = vec!["svc-b".into()];
        m.add_service(a).unwrap();
        let mut b = ServiceDef::new("svc-b", "/b");
        b.after = vec!["svc-a".into()];
        assert!(m.add_service(b).is_err());
    }

    #[test]
    fn deploy_success() {
        let mut m = SigmaOSServiceDeployer::new();
        let be = FakeBackend::new();
        m.deploy("sigmaos-dns", &be, 1000).unwrap();
        // unit installed, enabled, active
        assert!(be.units.borrow().contains_key("sigmaos-dns"));
        assert!(be.enabled.borrow().contains("sigmaos-dns"));
        assert_eq!(be.state("sigmaos-dns").unwrap(), ServiceState::Active);
        // dependency sigmaos-net also started
        assert_eq!(be.state("sigmaos-net").unwrap(), ServiceState::Active);
        assert_eq!(m.history.len(), 1);
    }

    #[test]
    fn deploy_health_check_failure_rolls_back() {
        let mut m = SigmaOSServiceDeployer::new();
        let be = FakeBackend::new();
        be.health_ok.set(false);
        let mut d = ServiceDef::new("hc-svc", "/usr/bin/hc");
        d.health_check = Some("curl -f localhost".into());
        m.add_service(d).unwrap();
        let r = m.deploy("hc-svc", &be, 1000);
        assert!(matches!(r, Err(DeployError::HealthCheckFailed(_))));
        // rolled back: not active, unit removed
        assert_eq!(be.state("hc-svc").unwrap(), ServiceState::Inactive);
        assert!(!be.units.borrow().contains_key("hc-svc"));
    }

    #[test]
    fn deploy_start_failure_rolls_back() {
        let mut m = SigmaOSServiceDeployer::new();
        let be = FakeBackend::new();
        be.start_fails.borrow_mut().insert("bad-svc".into());
        m.add_service(ServiceDef::new("bad-svc", "/usr/bin/bad"))
            .unwrap();
        assert!(m.deploy("bad-svc", &be, 1000).is_err());
        assert!(!be.units.borrow().contains_key("bad-svc"));
    }

    #[test]
    fn undeploy_stops_dependents() {
        let mut m = SigmaOSServiceDeployer::new();
        let be = FakeBackend::new();
        m.deploy("sigmaos-net", &be, 1000).unwrap();
        m.deploy("sigmaos-dns", &be, 1001).unwrap();
        // undeploy net → dns (dependent) stopped too
        m.undeploy("sigmaos-net", &be, 1002).unwrap();
        assert_eq!(be.state("sigmaos-net").unwrap(), ServiceState::Inactive);
        assert_eq!(be.state("sigmaos-dns").unwrap(), ServiceState::Inactive);
    }

    #[test]
    fn remove_service_blocked_by_dependents() {
        let mut m = SigmaOSServiceDeployer::new();
        assert!(m.remove_service("sigmaos-net").is_err()); // dns depends on it
        m.remove_service("sigmaos-dns").unwrap();
        m.remove_service("sigmaos-log").unwrap();
        m.remove_service("sigmaos-net").unwrap();
        assert!(m.remove_service("sigmaos-net").is_err());
    }

    #[test]
    fn restart_and_status() {
        let mut m = SigmaOSServiceDeployer::new();
        let be = FakeBackend::new();
        m.deploy("sigmaos-log", &be, 1000).unwrap();
        m.restart("sigmaos-log", &be, 1001).unwrap();
        assert_eq!(be.state("sigmaos-log").unwrap(), ServiceState::Active);
        let st = m.status(&be);
        assert_eq!(st.len(), 3);
        assert!(st
            .iter()
            .any(|(n, s, _)| n == "sigmaos-log" && *s == ServiceState::Active));
    }

    #[test]
    fn persistence_roundtrip() {
        let dir = std::env::temp_dir().join(format!("sigmaos-dep-test-{}", std::process::id()));
        let p = dir.join("dep.json");
        let mut m = SigmaOSServiceDeployer::new();
        m.deploy_record_only();
        m.save(&p).unwrap();
        let m2 = SigmaOSServiceDeployer::load(&p).unwrap();
        assert_eq!(m2.services.len(), 3);
        assert!(m2.service("sigmaos-net").is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
