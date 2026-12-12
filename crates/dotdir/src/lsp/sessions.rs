//! Only this registry may cache or retire language connections. Document
//! buffers can hold an Rc beyond removal, so eviction must stop the transport.
use super::{Connection, Project, SESSION_IDLE_TIMEOUT};
use crate::archive::Location;
use std::{collections::HashMap, rc::Rc, time::Instant};

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) enum Provider {
    Extension(String),
    Native {
        id: String,
        partition: Option<String>,
    },
}

#[derive(Default)]
pub(super) struct Sessions {
    next: u64,
    shared: HashMap<u64, Rc<super::shared::Session>>,
    local: HashMap<(Provider, Project), Rc<Connection>>,
    active: HashMap<String, Project>,
    mounted: HashMap<(Location, String), Rc<Connection>>,
}

impl Sessions {
    pub fn allocate_id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    pub fn local(&self) -> impl Iterator<Item = (&Project, &Rc<Connection>)> {
        self.local
            .iter()
            .map(|((_, project), connection)| (project, connection))
    }

    pub fn all(&self) -> impl Iterator<Item = &Rc<Connection>> {
        self.local.values().chain(self.mounted.values())
    }

    pub fn mounted_at<'a>(
        &'a self,
        root: &'a Location,
    ) -> impl Iterator<Item = &'a Rc<Connection>> {
        self.mounted
            .iter()
            .filter_map(move |((location, _), connection)| {
                (location == root && connection.running()).then_some(connection)
            })
    }

    pub fn track(
        &mut self,
        provider: Provider,
        project: Project,
        session: Rc<super::shared::Session>,
    ) {
        self.local
            .insert((provider, project), session.connection.clone());
        self.shared.insert(session.connection.id, session);
    }
    pub fn connect(
        &mut self,
        provider: Provider,
        project: Project,
        start: impl FnOnce(u64, &Project) -> Rc<Connection>,
    ) -> Rc<Connection> {
        self.expire(Instant::now());
        let key = (provider, project);
        if let Some(connection) = self.local.get(&key) {
            return connection.clone();
        }
        let connection = start(self.allocate_id(), &key.1);
        self.local.insert(key, connection.clone());
        connection
    }

    pub fn connect_virtual(
        &mut self,
        root: Location,
        provider: &str,
        start: impl FnOnce(u64, &Location) -> anyhow::Result<Rc<Connection>>,
    ) -> anyhow::Result<Rc<Connection>> {
        self.expire(Instant::now());
        let key = (root, provider.to_owned());
        if let Some(connection) = self.mounted.get(&key) {
            return Ok(connection.clone());
        }
        let connection = start(self.allocate_id(), &key.0)?;
        self.mounted.insert(key, connection.clone());
        Ok(connection)
    }

    pub fn active(&self, extension: &str) -> Option<&Project> {
        self.active.get(extension)
    }

    pub fn activate(&mut self, extension: &str, project: Project) {
        if let Some(previous) = self.active.insert(extension.to_owned(), project)
            && self.active(extension) != Some(&previous)
        {
            self.release_workspace(extension.to_owned(), previous);
        }
    }

    fn release_workspace(&self, extension: String, project: Project) {
        if let Some(connection) = self.local.get(&(Provider::Extension(extension), project))
            && connection.documents.get() == 0
        {
            connection
                .idle_until
                .set(Some(Instant::now() + SESSION_IDLE_TIMEOUT));
        }
    }

    pub fn leave_workspace(&mut self) {
        for (extension, project) in std::mem::take(&mut self.active) {
            self.release_workspace(extension, project);
        }
    }

    fn pinned(active: &HashMap<String, Project>, provider: &Provider, project: &Project) -> bool {
        matches!(provider, Provider::Extension(id) if active.get(id) == Some(project))
    }

    pub fn expire(&mut self, now: Instant) {
        self.local.retain(|(provider, project), connection| {
            if Self::pinned(&self.active, provider, project) {
                connection.running()
            } else {
                connection.retain_until_idle(now)
            }
        });
        self.shared.retain(|_, s| s.connection.running());
        self.mounted
            .retain(|_, connection| connection.retain_until_idle(now));
    }

    pub fn retire_unused(&mut self, id: u64) {
        self.local.retain(|(provider, project), connection| {
            if connection.id != id
                || connection.documents.get() != 0
                || Self::pinned(&self.active, provider, project)
            {
                return true;
            }
            connection.stop();
            false
        });
    }

    pub fn disconnect_remote(&mut self) {
        self.mounted.retain(|(root, _), connection| {
            if matches!(root, Location::Provider(_)) {
                connection.stop();
                return false;
            }
            true
        });
    }

    pub fn restart(&mut self, id: u64) {
        let shared = self.shared.remove(&id).is_some();
        let keep = |connection: &Rc<Connection>| {
            if connection.id == id {
                if !shared {
                    connection.stop();
                }
                return false;
            }
            true
        };
        self.local.retain(|_, c| keep(c));
        self.mounted.retain(|_, c| keep(c));
    }

    pub fn reset(&mut self) {
        for connection in self.all() {
            if !self.shared.contains_key(&connection.id) {
                connection.stop();
            }
        }
        self.shared.clear();
        self.active.clear();
        self.local.clear();
        self.mounted.clear();
    }
}

impl Drop for Sessions {
    fn drop(&mut self) {
        self.reset();
    }
}
