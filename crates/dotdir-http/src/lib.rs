//! Shared HTTPS defaults and bounded response streaming.
use anyhow::{Context, Result, ensure};
use reqwest::{Client, Response};
use std::{io::Write, sync::OnceLock};
// Callers run on synchronous background workers, so block on a single lazily
// created reactor shared by the whole process. Keeping it alive between
// requests lets pooled connections and DNS tasks survive across downloads.
pub fn run<T>(future: impl Future<Output = Result<T>>) -> Result<T> {
    static RUNTIME: OnceLock<std::io::Result<tokio::runtime::Runtime>> = OnceLock::new();
    let runtime = RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("dotdir-downloads")
            .enable_all()
            .build()
    });
    runtime
        .as_ref()
        .map_err(|e| anyhow::anyhow!("Starting downloads: {e}"))?
        .block_on(future)
}

pub fn client() -> reqwest::ClientBuilder {
    // Match the remote extension even when it is disabled or has not started yet.
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
    Client::builder().https_only(true).referer(false)
}

pub async fn copy(mut response: Response, limit: u64, mut output: impl Write) -> Result<()> {
    let response_status = response.status();
    ensure!(
        response_status.is_success(),
        "Download failed ({response_status})"
    );
    ensure!(
        response.content_length().is_none_or(|n| n <= limit),
        "Download exceeds the size limit"
    );
    let mut remaining = limit;
    while let Some(chunk) = response.chunk().await? {
        remaining = remaining
            .checked_sub(chunk.len() as u64)
            .context("Download exceeds the size limit")?;
        output.write_all(&chunk)?;
    }
    Ok(())
}
