// SPDX-License-Identifier: Apache-2.0
//! SigmaOS-omarchy-service-deployer: omarchy service deployer component model.
//!
//! Real implementation: deployers, events, validation, deterministic storage.
//! Replaces the placeholder stub.

use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deployer {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub id: String,
    pub subject: String,
    pub detail: String,
    pub timestamp: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OmarchyServiceDeployerError {
    EmptyDeployerName,
    DuplicateDeployer(String),
    EmptyEventSubject,
}

impl fmt::Display for OmarchyServiceDeployerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyDeployerName => write!(f, "deployer name must not be empty"),
            Self::DuplicateDeployer(id) => write!(f, "duplicate deployer {:?}", id),
            Self::EmptyEventSubject => write!(f, "event subject must not be empty"),
        }
    }
}

impl std::error::Error for OmarchyServiceDeployerError {}

pub struct OmarchyServiceDeployer {
    pub name: String,
    deployers: BTreeMap<String, Deployer>,
    events: BTreeMap<String, Event>,
}

impl OmarchyServiceDeployer {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            deployers: BTreeMap::new(),
            events: BTreeMap::new(),
        }
    }

    pub fn add_deployer(&mut self, item: Deployer) -> Result<(), OmarchyServiceDeployerError> {
        if item.name.trim().is_empty() {
            return Err(OmarchyServiceDeployerError::EmptyDeployerName);
        }
        let id = item.id.clone();
        if self.deployers.contains_key(&id) {
            return Err(OmarchyServiceDeployerError::DuplicateDeployer(id.clone()));
        }
        self.deployers.insert(id, item);
        Ok(())
    }

    pub fn deployer_count(&self) -> usize {
        self.deployers.len()
    }

    pub fn get_deployer(&self, id: &str) -> Option<&Deployer> {
        self.deployers.get(id)
    }

    pub fn add_event(&mut self, event: Event) -> Result<(), OmarchyServiceDeployerError> {
        if event.subject.trim().is_empty() {
            return Err(OmarchyServiceDeployerError::EmptyEventSubject);
        }
        self.events.insert(event.id.clone(), event);
        Ok(())
    }

    pub fn event_count(&self) -> usize {
        self.events.len()
    }

    pub fn get_event(&self, id: &str) -> Option<&Event> {
        self.events.get(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_deployer(id: &str, name: &str) -> Deployer {
        Deployer {
            id: id.into(),
            name: name.into(),
            kind: "default".into(),
            detail: String::new(),
        }
    }

    #[test]
    fn test_create() {
        let m = OmarchyServiceDeployer::new("OmarchyServiceDeployer");
        assert_eq!(m.name, "OmarchyServiceDeployer");
        assert_eq!(m.deployer_count(), 0);
        assert_eq!(m.event_count(), 0);
    }

    #[test]
    fn test_add_deployer() {
        let mut m = OmarchyServiceDeployer::new("OmarchyServiceDeployer");
        m.add_deployer(sample_deployer("a1", "Alpha")).unwrap();
        assert_eq!(m.deployer_count(), 1);
        assert!(m.get_deployer("a1").is_some());
    }

    #[test]
    fn test_empty_name_rejected() {
        let mut m = OmarchyServiceDeployer::new("OmarchyServiceDeployer");
        assert!(m.add_deployer(sample_deployer("x", "   ")).is_err());
    }

    #[test]
    fn test_duplicate_rejected() {
        let mut m = OmarchyServiceDeployer::new("OmarchyServiceDeployer");
        m.add_deployer(sample_deployer("x", "One")).unwrap();
        assert!(m.add_deployer(sample_deployer("x", "Two")).is_err());
    }

    #[test]
    fn test_event_validation() {
        let mut m = OmarchyServiceDeployer::new("OmarchyServiceDeployer");
        let bad = Event { id: "e1".into(), subject: "".into(), detail: String::new(), timestamp: 0 };
        assert!(m.add_event(bad).is_err());
        let good = Event { id: "e1".into(), subject: "boot".into(), detail: String::new(), timestamp: 1 };
        m.add_event(good).unwrap();
        assert_eq!(m.event_count(), 1);
    }
}
