//! Background refresh for the shared SchemaStore catalog.

use std::{sync::Once, time::Duration};

pub(crate) use dotdir_schema_store::Store;

const RETRY: Duration = Duration::from_secs(15 * 60);

static START: Once = Once::new();

/// Refresh the catalog once at startup and then periodically. Language
/// services only read the cache, so they never block on this request.
pub(crate) fn start_refresh() {
    START.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("schema-store".into())
            .spawn(|| {
                let store = Store::default();
                loop {
                    match dotdir_http::run(store.refresh_catalog()) {
                        Ok(_) => std::thread::sleep(dotdir_schema_store::CATALOG_TTL),
                        Err(error) => {
                            eprintln!("SchemaStore: {error:#}");
                            std::thread::sleep(RETRY);
                        }
                    }
                }
            });
    });
}
