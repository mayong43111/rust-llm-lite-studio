use super::{display_error, on_ui};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};
use wry::{ProxyConfig, ProxyEndpoint, WebViewBuilder, WebViewBuilderExtWindows};

#[derive(Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Mode {
    #[default]
    Off,
    All,
    Auto,
}

#[derive(Default, Deserialize, Serialize)]
pub struct BrowserProxy {
    mode: Mode,
    address: String,
    domains: String,
}

fn path() -> Result<PathBuf, String> {
    Ok(crate::settings::base()
        .map_err(display_error)?
        .join(r"Rust\browser-proxy.json"))
}

#[tauri::command]
pub fn browser_proxy() -> Result<BrowserProxy, String> {
    match fs::read(path()?) {
        Ok(data) => serde_json::from_slice(&data).map_err(|e| format!("浏览器代理配置损坏：{e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BrowserProxy::default()),
        Err(e) => Err(format!("无法读取浏览器代理：{e}")),
    }
}

#[tauri::command]
pub async fn save_browser_proxy(app: tauri::AppHandle, config: BrowserProxy) -> Result<(), String> {
    config.route()?;
    on_ui(&app, move |slot| {
        crate::settings::save_json(path()?, &config).map_err(display_error)?;
        *slot = None;
        Ok(())
    })
    .await
}

pub(super) enum Route {
    Off,
    All(ProxyConfig),
    Auto(String),
}

impl BrowserProxy {
    pub(super) fn route(&self) -> Result<Route, String> {
        if self.mode == Mode::Off {
            return Ok(Route::Off);
        }
        let invalid = "请输入不含账号、密码或路径的 HTTP 代理地址，如 http://localhost:8080。";
        let url = url::Url::parse(self.address.trim()).map_err(|_| invalid)?;
        if url.scheme() != "http"
            || !url.username().is_empty()
            || url.password().is_some()
            || url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
            || url.port() == Some(0)
        {
            return Err(invalid.into());
        }
        let host = url.host_str().ok_or(invalid)?;
        let port = url.port_or_known_default().ok_or(invalid)?;
        if self.mode == Mode::All {
            return Ok(Route::All(ProxyConfig::Http(ProxyEndpoint {
                host: host.into(),
                port: port.to_string(),
            })));
        }
        let mut rules = Vec::new();
        for item in self
            .domains
            .split(|c: char| c.is_whitespace() || ",;，；".contains(c))
            .filter(|s| !s.is_empty())
        {
            let domain = item.trim_start_matches("*.").to_ascii_lowercase();
            if domain.len() > 253
                || domain.split('.').any(|label| {
                    label.is_empty()
                        || label.len() > 63
                        || label.starts_with('-')
                        || label.ends_with('-')
                        || !label
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                })
            {
                return Err(format!("域名无效：{item}。请使用 example.com 这样的域名。"));
            }
            rules.push(domain);
        }
        if rules.is_empty() || self.domains.len() > 4096 {
            return Err("自动切换需要至少一个域名，规则总长度不能超过 4096 字节。".into());
        }
        let domains = serde_json::to_string(&rules).map_err(display_error)?;
        let proxy =
            serde_json::to_string(&format!("PROXY {host}:{port}")).map_err(display_error)?;
        let script = format!(
            r#"function FindProxyForURL(url, host) {{
            var rules = {domains};
            host = host.toLowerCase().replace(/\.$/, "");
            for (var i = 0; i < rules.length; i++) {{
                if (host === rules[i] || dnsDomainIs(host, "." + rules[i])) return {proxy};
            }}
            return "DIRECT";
        }}"#
        );
        Ok(Route::Auto(STANDARD.encode(script)))
    }
}

impl Route {
    pub(super) fn apply<'a>(self, builder: WebViewBuilder<'a>) -> WebViewBuilder<'a> {
        match self {
            Self::Off => builder,
            Self::All(proxy) => builder.with_proxy_config(proxy),
            Self::Auto(pac) => builder.with_additional_browser_args(format!(
                "--proxy-pac-url=data:application/x-ns-proxy-autoconfig;base64,{pac}"
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_route_before_replacing_the_browser() {
        let mut config = BrowserProxy::default();
        assert!(matches!(config.route(), Ok(Route::Off)));
        config.mode = Mode::All;
        for raw in [
            "",
            "http://user:pass@localhost",
            "https://example.com",
            "http://localhost:0",
            "http://localhost/x",
        ] {
            config.address = raw.into();
            assert!(config.route().is_err());
        }
        config.address = "http://localhost:8080".into();
        assert!(matches!(config.route(), Ok(Route::All(_))));
        config.mode = Mode::Auto;
        for raw in [
            "",
            "https://example.com",
            "bad..com",
            "example.com/path",
            "*",
        ] {
            config.domains = raw.into();
            assert!(config.route().is_err());
        }
        config.domains = "example.org，*.example.com".into();
        assert!(matches!(config.route(), Ok(Route::Auto(_))));
    }
}
