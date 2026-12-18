use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, session::local::LocalSessionManager,
};
use std::sync::Arc;

pub(crate) fn http_config() -> StreamableHttpServerConfig {
    // External reverse proxy and Cloudflare Access own host routing and auth;
    // rmcp's default loopback-only Host allowlist rejects public hostnames with 403.
    StreamableHttpServerConfig::default()
        .with_json_response(true)
        .disable_allowed_hosts()
}

pub(crate) fn sessions() -> Arc<LocalSessionManager> {
    let mut manager = LocalSessionManager::default();
    manager.session_config.keep_alive = Some(std::time::Duration::from_secs(15 * 60));
    Arc::new(manager)
}
