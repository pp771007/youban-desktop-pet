//! 連網的共用設定（辦公日曆、檢查更新、下載桌寵、天氣都從這裡開始）。
//!
//! 憑證用 Windows 的憑證庫驗：有 HTTPS 檢查代理的網路，代理憑證只裝在系統裡，
//! 用內建的 Mozilla 根憑證會回 `UnknownIssuer`（實測）；氣象署的憑證鏈也過不了 OpenSSL 3 的檢查，Windows 驗得過。

use std::time::Duration;

use ureq::config::ConfigBuilder;
use ureq::typestate::AgentScope;

/// 各自再接 `user_agent`、`http_status_as_error` 這類只有自己需要的設定，最後 `.build().into()`。
pub fn config(timeout: Duration) -> ConfigBuilder<AgentScope> {
    let tls = ureq::tls::TlsConfig::builder()
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .tls_config(tls)
}
