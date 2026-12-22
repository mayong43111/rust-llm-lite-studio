use super::SearchOptions;
use futures_util::StreamExt;
use scraper::{Html, Selector};
use serde::Deserialize;
use std::time::Duration;
use url::Url;

pub(super) fn validate(options: &SearchOptions) -> Result<(), String> {
    if !options.proxy.trim().is_empty() {
        let proxy = Url::parse(options.proxy.trim())
            .map_err(|error| format!("网页搜索代理无效：{error}"))?;
        if !matches!(proxy.scheme(), "http" | "https")
            || !proxy.username().is_empty()
            || proxy.password().is_some()
            || proxy.host_str().is_none()
            || proxy.path() != "/"
            || proxy.query().is_some()
            || proxy.fragment().is_some()
        {
            return Err("网页搜索代理必须是不含凭据或路径的 HTTP(S) 地址。".into());
        }
    }
    destination(options).map(|_| ())
}

pub(super) fn destination(options: &SearchOptions) -> Result<String, String> {
    let url = match options.provider.as_str() {
        "Bing" => "https://www.bing.com/search".to_owned(),
        "DuckDuckGo" => "https://html.duckduckgo.com/html/".to_owned(),
        "SearXNG" => {
            let url = Url::parse(options.custom_url.trim())
                .map_err(|error| format!("自定义搜索地址无效：{error}"))?;
            let local = matches!(
                url.host_str(),
                Some("localhost" | "127.0.0.1" | "[::1]" | "::1")
            );
            if !(url.scheme() == "https" || url.scheme() == "http" && local)
                || !url.username().is_empty()
                || url.password().is_some()
                || url.host_str().is_none()
                || url.query().is_some()
                || url.fragment().is_some()
            {
                return Err(
                    "自定义搜索地址须为不含凭据和参数的 HTTPS 地址，或本机 HTTP 地址。".into(),
                );
            }
            url.to_string()
        }
        _ => return Err("网页搜索服务无效。".into()),
    };
    Ok(url)
}

#[derive(Deserialize)]
struct SearxResponse {
    results: Vec<SearxResult>,
}
#[derive(Deserialize)]
struct SearxResult {
    title: String,
    url: String,
    #[serde(default)]
    content: String,
}

pub(super) async fn run(query: &str, options: &SearchOptions) -> Result<String, String> {
    validate(options)?;
    let mut url =
        Url::parse(&destination(options)?).map_err(|error| format!("搜索地址无效：{error}"))?;
    url.query_pairs_mut().append_pair("q", query);
    if options.provider == "Bing" {
        url.query_pairs_mut().append_pair("mkt", "zh-CN");
    }
    if options.provider == "SearXNG" {
        url.query_pairs_mut().append_pair("format", "json");
    }
    let mut builder = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("Mozilla/5.0 (compatible; LiteAssistant/0.1)")
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30));
    if !options.proxy.trim().is_empty() {
        builder = builder.proxy(
            reqwest::Proxy::all(options.proxy.trim())
                .map_err(|error| format!("网页搜索代理无效：{error}"))?,
        );
    }
    let response = builder
        .build()
        .map_err(|error| format!("无法创建搜索客户端：{error}"))?
        .get(url)
        .send()
        .await
        .map_err(|error| format!("网页搜索失败：{error}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "搜索服务返回 {}；请检查网络、代理或搜索服务设置。",
            response.status()
        ));
    }
    let mut body = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|error| format!("读取搜索结果失败：{error}"))?;
        if body.len().saturating_add(chunk.len()) > 2 * 1024 * 1024 {
            return Err("搜索结果过大。".into());
        }
        body.extend_from_slice(&chunk);
    }
    let results = if options.provider == "SearXNG" {
        let data: SearxResponse = serde_json::from_slice(&body)
            .map_err(|error| format!("自定义搜索结果不是有效的 SearXNG JSON：{error}"))?;
        data.results
            .into_iter()
            .map(|r| (r.title, r.url, r.content))
            .collect()
    } else {
        let html = String::from_utf8(body).map_err(|error| format!("搜索结果编码无效：{error}"))?;
        parse_html(&html, &options.provider)?
    };
    format_results(results)
}

fn parse_html(html: &str, provider: &str) -> Result<Vec<(String, String, String)>, String> {
    let (item, link, snippet) = if provider == "Bing" {
        ("li.b_algo", "h2 a", ".b_caption p")
    } else {
        (".result", ".result__a", ".result__snippet")
    };
    let item = Selector::parse(item).map_err(|error| format!("搜索解析器无效：{error}"))?;
    let link = Selector::parse(link).map_err(|error| format!("搜索解析器无效：{error}"))?;
    let snippet = Selector::parse(snippet).map_err(|error| format!("搜索解析器无效：{error}"))?;
    let document = Html::parse_document(html);
    Ok(document
        .select(&item)
        .filter_map(|entry| {
            let link = entry.select(&link).next()?;
            let href = link.value().attr("href")?;
            let base = if provider == "DuckDuckGo" {
                "https://html.duckduckgo.com/"
            } else {
                "https://cn.bing.com/"
            };
            let parsed = Url::parse(base).ok()?.join(href).ok()?;
            let url = if provider == "DuckDuckGo"
                && parsed.host_str().is_some_and(|host| {
                    host == "duckduckgo.com" || host.ends_with(".duckduckgo.com")
                }) {
                parsed
                    .query_pairs()
                    .find(|(key, _)| key == "uddg")
                    .map(|(_, value)| value.into_owned())
                    .unwrap_or_else(|| parsed.to_string())
            } else {
                parsed.to_string()
            };
            Some((
                link.text().collect::<Vec<_>>().join(" "),
                url,
                entry
                    .select(&snippet)
                    .next()
                    .map(|s| s.text().collect::<Vec<_>>().join(" "))
                    .unwrap_or_default(),
            ))
        })
        .collect())
}

fn format_results(results: Vec<(String, String, String)>) -> Result<String, String> {
    let mut lines = Vec::new();
    for (title, url, snippet) in results {
        let Ok(parsed) = Url::parse(&url) else {
            continue;
        };
        if !matches!(parsed.scheme(), "http" | "https")
            || parsed.host_str().is_none()
            || title.trim().is_empty()
        {
            continue;
        }
        let clean = |text: &str, limit| {
            text.split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(limit)
                .collect::<String>()
        };
        lines.push(format!(
            "{}. {}\n{}\n{}",
            lines.len() + 1,
            clean(&title, 200),
            parsed,
            clean(&snippet, 500)
        ));
        if lines.len() == 6 {
            break;
        }
    }
    if lines.is_empty() {
        return Err("搜索服务未返回可用结果，可能要求验证或不支持当前请求。".into());
    }
    Ok(lines.join("\n\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_bing_and_duckduckgo_results() {
        let bing = r#"<li class="b_algo"><h2><a href="https://example.com/a">Title</a></h2><div class="b_caption"><p>Summary</p></div></li>"#;
        let ddg = r#"<div class="result"><a class="result__a" href="/l/?uddg=https%3A%2F%2Fexample.com%2Fa">Title</a><p class="result__snippet">Summary</p></div>"#;
        for (html, provider) in [(bing, "Bing"), (ddg, "DuckDuckGo")] {
            let result = format_results(parse_html(html, provider).unwrap()).unwrap();
            assert!(result.contains("https://example.com/a") && result.contains("Summary"));
        }
        assert!(format_results(vec![]).is_err());
    }

    #[tokio::test]
    #[ignore = "queries a public search service"]
    async fn live_bing_search() {
        let options = SearchOptions {
            provider: "Bing".into(),
            custom_url: String::new(),
            proxy: String::new(),
        };
        let result = run("Rust programming language", &options).await.unwrap();
        assert!(result.contains("http"));
    }
}
