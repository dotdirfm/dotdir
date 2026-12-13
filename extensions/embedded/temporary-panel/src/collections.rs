//! Collection policy is independent of the host's database and location encoding.
use anyhow::{Context, Result, ensure};
use dotdir_provider_api::panel::NamedRecords;

pub trait Collections: NamedRecords {
    fn collections(&self) -> Result<Vec<(i64, String)>> {
        let mut names = self.names()?;
        names.sort_by_cached_key(|(id, name)| (name.to_lowercase(), *id));
        Ok(names)
    }
    fn create_collection(&self, name: &str, entries: &[Self::Item]) -> Result<i64> {
        let name = name.trim();
        ensure!(
            !name.is_empty() && !name.chars().any(char::is_control),
            "Enter a collection name"
        );
        self.insert(name, entries)?
            .context("A collection with that name already exists")
    }
    fn update_collection(&self, id: i64, entries: &[Self::Item]) -> Result<()> {
        ensure!(self.replace(id, entries)?, "Collection no longer exists");
        Ok(())
    }
    fn delete_collection(&self, id: i64, name: &str, confirmation: &str) -> Result<()> {
        ensure!(
            confirmation.trim() == name,
            "Enter the collection name to confirm"
        );
        ensure!(
            self.remove_named(id, name)?,
            "Collection changed or no longer exists"
        );
        Ok(())
    }
    fn collection(&self, id: i64) -> Result<(String, Vec<Self::Item>)> {
        self.read_named(id)
            .context("Could not open saved collection")
    }
}
impl<S: NamedRecords> Collections for S {}

// Named tabs subscribe to a persistent collection. Unnamed tabs keep their
// references in the window session and never create database records.
pub enum Checkpoint<T> {
    Named(i64),
    Inline(Vec<T>),
}
pub fn checkpoint<T>(id: Option<i64>, entries: impl FnOnce() -> Vec<T>) -> Checkpoint<T> {
    match id {
        Some(id) => Checkpoint::Named(id),
        None => Checkpoint::Inline(entries()),
    }
}

#[test]
fn named_tabs_do_not_snapshot_stale_copies() {
    assert!(matches!(
        checkpoint::<()>(Some(42), || panic!("must not snapshot")),
        Checkpoint::Named(42)
    ));
    assert!(matches!(checkpoint(None,||vec![1,2]),Checkpoint::Inline(entries) if entries==[1,2]));
}
