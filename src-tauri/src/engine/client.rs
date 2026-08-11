//! HTTP 客户端构建（代理 / HTTP 版本 / 连接复用）与建连耗时测量。

use std::sync::Arc;
use std::time::Duration;

use tokio::time::Instant;

use crate::error::AppResult;
use crate::models::{HttpVersion, TestConfig};

/// 按测试配置构建 reqwest 客户端。
/// 超时不设在 client 上——引擎用 tokio timeout 分段控制（首包超时 / 总超时）。
pub fn build_client(cfg: &TestConfig) -> AppResult<reqwest::Client> {
    let mut b = reqwest::Client::builder()
        .use_rustls_tls()
        .connect_timeout(Duration::from_secs(30))
        .pool_idle_timeout(Duration::from_secs(90));

    match cfg.http_version {
        HttpVersion::Auto => {}
        HttpVersion::Http1Only => b = b.http1_only(),
        // prior knowledge：绕过 ALPN 直接 h2（用于排查中转层协议问题）
        HttpVersion::Http2Only => b = b.http2_prior_knowledge(),
    }
    if !cfg.connection_reuse {
        // 每请求新建连接（测建连开销）
        b = b.pool_max_idle_per_host(0);
    }
    if let Some(proxy) = cfg.proxy.as_deref() {
        if !proxy.trim().is_empty() {
            b = b.proxy(reqwest::Proxy::all(proxy.trim())?);
        }
    }
    Ok(b.build()?)
}

/// 独立测量一次 TCP(+TLS) 握手耗时（ms）。
/// 仅在"每请求新建连接"且未走代理时有意义；失败返回 None，绝不影响主请求。
pub async fn measure_conn(url: &str, proxy: Option<&str>) -> Option<f64> {
    if proxy.is_some_and(|p| !p.trim().is_empty()) {
        return None;
    }
    let parsed = url::Url::parse(url).ok()?;
    let host = parsed.host_str()?.to_string();
    let port = parsed.port_or_known_default()?;
    let start = Instant::now();
    let tcp = tokio::time::timeout(
        Duration::from_secs(10),
        tokio::net::TcpStream::connect((host.as_str(), port)),
    )
    .await
    .ok()?
    .ok()?;
    if parsed.scheme() == "https" {
        let mut roots = rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let config = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .ok()?
        .with_root_certificates(roots)
        .with_no_client_auth();
        let connector = tokio_rustls::TlsConnector::from(Arc::new(config));
        let server_name = rustls::pki_types::ServerName::try_from(host).ok()?;
        tokio::time::timeout(Duration::from_secs(10), connector.connect(server_name, tcp))
            .await
            .ok()?
            .ok()?;
    }
    Some(start.elapsed().as_secs_f64() * 1000.0)
}

/// 测试用最小配置工厂（engine 内多个测试模块共用）
#[cfg(test)]
pub(crate) fn tests_cfg() -> TestConfig {
    use crate::models::{BreakerPolicy, LoadMode, PromptSource, Protocol, RetryPolicy};
    TestConfig {
        preset_id: None,
        protocol: Protocol::OpenAI,
        base_url: "https://api.example.com/v1".into(),
        api_key: "sk-test".into(),
        model: "m".into(),
        custom_headers: vec![],
        request_id_response_header: "x-oneapi-request-id".into(),
        upstream_request_id_response_header: None,
        endpoint_override: None,
        price_input: None,
        price_output: None,
        mode: LoadMode::FixedN,
        total_requests: Some(1),
        duration_secs: None,
        concurrency: 1,
        rpm_target: None,
        jitter_ms: None,
        warmup_requests: 0,
        stream_pct: 100,
        prompt_source: PromptSource::Builtin,
        max_tokens: 16,
        temperature: None,
        top_p: None,
        system_prompt: None,
        extra_body: None,
        timeout_secs: 120,
        first_token_timeout_secs: 30,
        retry: RetryPolicy::default(),
        breaker: BreakerPolicy::default(),
        token_cap: None,
        cost_cap: None,
        proxy: None,
        http_version: HttpVersion::Auto,
        connection_reuse: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> TestConfig {
        tests_cfg()
    }

    #[test]
    fn build_client_variants() {
        assert!(build_client(&cfg()).is_ok());
        let mut c = cfg();
        c.http_version = HttpVersion::Http1Only;
        c.connection_reuse = false;
        assert!(build_client(&c).is_ok());
        c.proxy = Some("socks5://127.0.0.1:1080".into());
        assert!(build_client(&c).is_ok());
        c.proxy = Some("not a url".into());
        assert!(build_client(&c).is_err());
    }
}
