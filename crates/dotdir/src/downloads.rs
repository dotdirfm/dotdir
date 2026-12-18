//! HTTPS downloads for the extension registry, Node distributions and README media.
use anyhow::{Result, ensure};
use reqwest::{Response, StatusCode};
use std::{io::Write, time::Duration};

// Open VSX rejects non-ASCII User-Agent values, even for localized clients.
const MARKET_USER_AGENT: &str = concat!("DotDir/", env!("CARGO_PKG_VERSION"));

pub use dotdir_http::{client, copy, run};
async fn response(
    url: &str,
    allowed: impl Fn() -> Result<()> + Send + Sync + 'static,
) -> Result<Response> {
    allowed()?;
    let client = client()
        .user_agent("DotDir")
        .connect_timeout(Duration::from_secs(12))
        .read_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(180))
        .redirect(reqwest::redirect::Policy::custom(move |a| {
            if a.previous().len() >= 10 || a.url().scheme() != "https" || allowed().is_err() {
                a.stop()
            } else {
                a.follow()
            }
        }))
        .build()?;
    Ok(client.get(url).send().await?)
}

pub fn download(
    allowed: impl Fn() -> Result<()> + Send + Sync + 'static,
    url: &str,
    limit: u64,
    output: impl Write,
) -> Result<()> {
    run(async { copy(response(url, allowed).await?, limit, output).await })
}

pub(crate) async fn market_response(raw: &str) -> Result<Response> {
    let url = url::Url::parse(raw)?;
    ensure!(
        crate::open_vsx::known_origin(&url),
        "Marketplace disabled by organization policy"
    );
    let initial = url.origin();
    let managed = crate::open_vsx::managed_sources();
    let builder = client();
    #[cfg(test)]
    let builder = if let Ok(path) = std::env::var("DOTDIR_TEST_CATALOG_CA") {
        builder
            .no_proxy()
            .add_root_certificate(reqwest::Certificate::from_pem(&std::fs::read(path)?)?)
    } else {
        builder
    };
    let client = builder
        .user_agent(MARKET_USER_AGENT)
        .connect_timeout(Duration::from_secs(12))
        .timeout(Duration::from_secs(180))
        .redirect(reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= 10
                || attempt.url().scheme() != "https"
                || !attempt.url().username().is_empty()
                || attempt.url().password().is_some()
            {
                return attempt.stop();
            }
            if (managed || crate::open_vsx::managed_sources())
                && (attempt.url().origin() != initial
                    || !crate::open_vsx::known_origin(attempt.url()))
            {
                return attempt.stop();
            }
            attempt.follow()
        }))
        .build()?;
    Ok(client
        .get(url)
        .send()
        .await
        .map_err(reqwest::Error::without_url)?)
}
pub fn market_download(url: &str, limit: u64, output: impl Write) -> Result<()> {
    run(async { copy(market_response(url).await?, limit, output).await })
}
pub fn optional(url: &str, limit: u64) -> Result<Option<Vec<u8>>> {
    run(async {
        let response = market_response(url).await?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let mut bytes = Vec::new();
        copy(response, limit, &mut bytes).await?;
        Ok(Some(bytes))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marketplace_agent_is_an_ascii_product_token() {
        assert!(MARKET_USER_AGENT.bytes().all(|b| b.is_ascii_graphic()));
        assert!(MARKET_USER_AGENT.starts_with("DotDir/"));
    }

    fn reply(status: u16) -> Response {
        wry::http::Response::builder()
            .status(status)
            .body("abc")
            .unwrap()
            .into()
    }

    #[test]
    fn limits_and_status_are_checked_before_writing() {
        let mut bytes = Vec::new();
        assert!(run(copy(reply(500), 3, &mut bytes)).is_err());
        assert!(run(copy(reply(200), 2, &mut bytes)).is_err());
        assert!(bytes.is_empty());
        run(copy(reply(200), 3, &mut bytes)).unwrap();
        assert_eq!(bytes, b"abc");
    }

    #[test]
    fn rejects_plain_http_before_connecting() {
        let err = run(response("http://example.invalid", || Ok(()))).unwrap_err();
        assert!(err.downcast_ref::<reqwest::Error>().unwrap().is_builder());
    }
}
