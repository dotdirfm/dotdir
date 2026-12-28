//! Window-local ownership of package operations. The catalog can be replaced
//! while an installer is running. Its reply and rollback state must survive.
use super::InstallRequest;
use crate::extension_window::Reply;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Ticket(u64);

#[derive(PartialEq, Eq)]
pub(crate) enum InstallSource {
    OpenVsx(String),
    Vsix,
}

enum Pending {
    Server(String),
    Picker,
    Install(InstallSource, Option<Reply>),
    Remove { id: String, was_enabled: bool },
}

#[derive(Default)]
pub(crate) struct Operations {
    generation: u64,
    pending: Option<Pending>,
}

impl Operations {
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn local_package(&self) -> bool {
        matches!(
            self.pending,
            Some(Pending::Picker | Pending::Install(InstallSource::Vsix, _))
        )
    }

    pub fn installing(&self, id: &str) -> bool {
        matches!(&self.pending, Some(Pending::Install(InstallSource::OpenVsx(target), _)) if target == id)
    }

    pub fn removing(&self, id: &str) -> bool {
        matches!(&self.pending, Some(Pending::Remove { id: target, .. }) if target == id)
    }

    fn begin(&mut self, pending: Pending) -> Option<Ticket> {
        if self.busy() {
            if let Pending::Install(_, Some(reply)) = pending {
                reply.error(tr_static!(
                    "operations-begin-another-extension-operation-is-in-progress"
                ));
            }
            return None;
        }
        self.generation += 1;
        self.pending = Some(pending);
        Some(Ticket(self.generation))
    }

    fn finish(
        &mut self,
        ticket: Ticket,
        accepts: impl FnOnce(&Pending) -> bool,
    ) -> Option<Pending> {
        self.pending
            .take_if(|pending| ticket.0 == self.generation && accepts(pending))
    }

    pub fn server_setup(&mut self, id: String) -> Option<Ticket> {
        self.begin(Pending::Server(id))
    }
    pub fn preparing_server(&self, id: &str) -> bool {
        matches!(&self.pending,Some(Pending::Server(key)) if key==id)
    }
    pub fn finish_server(&mut self, ticket: Ticket) -> bool {
        self.finish(ticket, |p| matches!(p, Pending::Server(_)))
            .is_some()
    }

    pub fn pick(&mut self) -> Option<Ticket> {
        self.begin(Pending::Picker)
    }

    pub fn finish_picker(&mut self, ticket: Ticket) -> bool {
        self.finish(ticket, |p| matches!(p, Pending::Picker))
            .is_some()
    }

    pub fn install(&mut self, request: &InstallRequest, reply: Option<Reply>) -> Option<Ticket> {
        let source = match request {
            InstallRequest::Marketplace(entry) => InstallSource::OpenVsx(entry.id()),
            InstallRequest::Vsix(_) | InstallRequest::Import(_) => InstallSource::Vsix,
        };
        self.begin(Pending::Install(source, reply))
    }

    pub fn finish_install(&mut self, ticket: Ticket) -> Option<(InstallSource, Option<Reply>)> {
        match self.finish(ticket, |p| matches!(p, Pending::Install(..)))? {
            Pending::Install(source, reply) => Some((source, reply)),
            _ => None,
        }
    }

    pub fn remove(&mut self, id: String, was_enabled: bool) -> Option<Ticket> {
        self.begin(Pending::Remove { id, was_enabled })
    }

    pub fn finish_removal(&mut self, ticket: Ticket) -> Option<(String, bool)> {
        match self.finish(ticket, |p| matches!(p, Pending::Remove { .. }))? {
            Pending::Remove { id, was_enabled } => Some((id, was_enabled)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{extension_window, open_vsx::Market};
    use std::sync::{Arc, mpsc};

    #[test]
    fn catalog_reset_preserves_request_and_delivers_one_reply() {
        let (tx, rx) = mpsc::channel();
        let host = extension_window::endpoint(move |value| tx.send(value).unwrap());
        let reply = |id| Reply {
            peer: Arc::downgrade(&host),
            id,
        };
        let request = InstallRequest::Vsix("example.vsix".into());
        let mut market = Market::default();
        market.query = "old".into();
        let ticket = market.operations.install(&request, Some(reply(1))).unwrap();
        market.reset_catalog();
        assert!(market.query.is_empty());
        assert!(market.operations.local_package());
        assert!(
            market
                .operations
                .install(&request, Some(reply(2)))
                .is_none()
        );
        let busy = rx.try_recv().unwrap();
        assert_eq!(busy["id"], 2);
        assert!(busy["error"].is_string());
        assert!(market.operations.finish_removal(ticket).is_none());
        let (_, reply) = market.operations.finish_install(ticket).unwrap();
        reply.unwrap().send(serde_json::Value::Null);
        assert_eq!(rx.try_recv().unwrap()["id"], 1);
        assert!(market.operations.finish_install(ticket).is_none());
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn stale_picker_and_removal_cannot_clear_a_new_operation() {
        let mut ops = Operations::default();
        let picker = ops.pick().unwrap();
        assert!(ops.remove("demo".into(), true).is_none());
        assert!(ops.finish_picker(picker));
        let next = ops.pick().unwrap();
        assert!(!ops.finish_picker(picker));
        assert!(ops.finish_picker(next));
        let old = ops.remove("demo".into(), true).unwrap();
        assert_eq!(ops.finish_removal(old), Some(("demo".into(), true)));
        let new = ops.remove("demo".into(), false).unwrap();
        assert!(ops.finish_removal(old).is_none());
        assert!(ops.removing("demo"));
        assert_eq!(ops.finish_removal(new), Some(("demo".into(), false)));
        assert!(!ops.busy());
    }
}
