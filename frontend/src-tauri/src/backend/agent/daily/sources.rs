use super::*;
use reqwest::Client;

async fn fetch(request: reqwest::RequestBuilder) -> Result<Vec<u8>, String> {
    let response = request
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("数据源请求失败：{}", e.without_url()))?;
    read_bounded(response, 4 * 1024 * 1024).await
}

#[derive(Deserialize)]
struct Place {
    name: String,
    latitude: f64,
    longitude: f64,
    admin1: Option<String>,
    admin2: Option<String>,
    country: Option<String>,
}

async fn geocode(client: &Client, location: &str) -> Result<Place, String> {
    let query = location.trim().replace(' ', "");
    let mut searches = vec![("", query.as_str())];
    if query.chars().count() >= 4
        && query
            .chars()
            .all(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
    {
        let cut = query.find('市').map(|i| i + '市'.len_utf8()).unwrap_or(6);
        let (prefix, suffix) = query.split_at(cut);
        if !suffix.is_empty() {
            searches.push((prefix.trim_end_matches('市'), suffix.trim_end_matches('区')));
        }
    }
    for (prefix, term) in searches {
        let raw = fetch(
            client
                .get("https://geocoding-api.open-meteo.com/v1/search")
                .query(&[("name", term), ("count", "20"), ("language", "zh")]),
        )
        .await?;
        #[derive(Deserialize)]
        struct Locations {
            #[serde(default)]
            results: Vec<Place>,
        }
        let places: Locations =
            serde_json::from_slice(&raw).map_err(|e| format!("位置查询失败：{e}"))?;
        if let Some(place) = places.results.into_iter().find(|place| {
            (prefix.is_empty()
                || [place.admin1.as_deref(), place.admin2.as_deref()]
                    .into_iter()
                    .flatten()
                    .any(|s| s.starts_with(prefix)))
                && (place
                    .name
                    .trim_end_matches(['市', '区'])
                    .eq_ignore_ascii_case(term.trim_end_matches(['市', '区']))
                    || place.name.eq_ignore_ascii_case(&query))
        }) {
            return Ok(place);
        }
    }
    Err(format!(
        "未找到“{location}”，请使用城市名或城市加区名，例如北京通州。"
    ))
}

fn condition(code: u8) -> &'static str {
    match code {
        0 => "晴",
        1 => "大部晴朗",
        2 => "局部多云",
        3 => "阴",
        45 | 48 => "雾",
        51..=55 => "毛毛雨",
        56 | 57 | 66 | 67 => "冻雨",
        61..=65 => "雨",
        71..=77 => "雪",
        80..=82 => "阵雨",
        85 | 86 => "阵雪",
        95 => "雷雨",
        96 | 99 => "雷雨伴冰雹",
        _ => "未知天气",
    }
}

pub(super) async fn weather(
    client: &Client,
    location: &str,
    chapter: &mut Chapter,
) -> Result<(), String> {
    let place = geocode(client, location).await?;
    let raw = fetch(
        client
            .get("https://api.open-meteo.com/v1/forecast")
            .query(&[
            ("latitude", place.latitude.to_string()),
            ("longitude", place.longitude.to_string()),
            (
                "daily",
                "weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max"
                    .into(),
            ),
            ("timezone", "auto".into()),
            ("forecast_days", "1".into()),
        ]),
    )
    .await?;
    #[derive(Deserialize)]
    struct Forecast {
        daily: Day,
    }
    #[derive(Deserialize)]
    struct Day {
        time: [String; 1],
        weather_code: [u8; 1],
        temperature_2m_max: [f64; 1],
        temperature_2m_min: [f64; 1],
        precipitation_probability_max: [Option<u8>; 1],
    }
    let day = serde_json::from_slice::<Forecast>(&raw)
        .map_err(|e| format!("天气数据无效：{e}"))?
        .daily;
    let rain = day.precipitation_probability_max[0]
        .map(|p| format!(" · 降水概率 {p}%"))
        .unwrap_or_default();
    chapter.text = format!(
        "{}　{} ～ {} °C{rain}",
        condition(day.weather_code[0]),
        day.temperature_2m_min[0],
        day.temperature_2m_max[0]
    );
    let area = place.admin1.or(place.country).unwrap_or_default();
    chapter.source = format!(
        "Open-Meteo · {area} {} · {} 当地预报",
        place.name, day.time[0]
    );
    Ok(())
}

pub(super) fn symbol(market: &str, code: &str) -> Result<String, String> {
    let digits = code.bytes().all(|b| b.is_ascii_digit());
    match market {
        "A股" if digits && code.len() == 6 => {
            let prefix = match &code[..1] {
                "6" => "sh",
                "0" | "3" => "sz",
                "4" | "8" | "9" => "bj",
                _ => return Err("无法识别 A 股交易所。".into()),
            };
            Ok(format!("{prefix}{code}"))
        }
        "港股" if digits && (1..=5).contains(&code.len()) => Ok(format!("hk{code:0>5}")),
        "美股"
            if (1..=12).contains(&code.len())
                && code.as_bytes()[0].is_ascii_alphabetic()
                && code
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')) =>
        {
            Ok(format!("us{}", code.to_ascii_uppercase()))
        }
        _ => Err(format!("请检查{market}代码“{code}”。")),
    }
}

fn quote(bytes: &[u8], symbol: &str, market: &str) -> Result<(String, String, String), String> {
    let (raw, _, bad) = encoding_rs::GBK.decode(bytes);
    if bad {
        return Err("股票行情编码错误。".into());
    }
    let data = raw
        .trim()
        .strip_prefix(&format!("v_{symbol}=\""))
        .ok_or("未找到股票，请确认市场和代码。")?;
    let fields: Vec<_> = data.split('~').collect();
    if fields.len() < 33 || fields[1].is_empty() || fields[30].is_empty() {
        return Err("未取得完整的行情数据。".into());
    }
    let price = |i: usize| {
        fields[i]
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or("股票价格数据无效。")
    };
    let unit = match market {
        "港股" => "HKD",
        "美股" => "USD",
        _ => "CNY",
    };
    if price(3)? <= 0.0 {
        return Err("暂无有效成交价。".into());
    }
    let time = fields[30];
    let time = if time.len() == 14 && time.bytes().all(|b| b.is_ascii_digit()) {
        format!(
            "{}-{}-{} {}:{}:{}",
            &time[..4],
            &time[4..6],
            &time[6..8],
            &time[8..10],
            &time[10..12],
            &time[12..]
        )
    } else {
        time.to_owned()
    };
    // US daily bars require the exchange-qualified code returned by the quote.
    let daily_symbol = if market == "美股" {
        format!("us{}", fields[2])
    } else {
        symbol.to_owned()
    };
    Ok((
        fields[1].into(),
        format!(
            "{} {unit}　涨跌 {:+}（{:+.2}%） · {time}",
            fields[3],
            price(31)?,
            price(32)?
        ),
        daily_symbol,
    ))
}

async fn related(client: &Client, name: &str) -> Result<Vec<Entry>, String> {
    let param = json!({"uid":"","keyword":name,"type":["cmsArticleWebOld"],"client":"web","clientType":"web","clientVersion":"curr",
        "param":{"cmsArticleWebOld":{"searchScope":"default","sort":"time","pageIndex":1,"pageSize":10,"preTag":"","postTag":""}}});
    let raw = fetch(
        client
            .get("https://search-api-web.eastmoney.com/search/jsonp")
            .header("Referer", "https://so.eastmoney.com/")
            .query(&[("cb", "callback"), ("param", &param.to_string())]),
    )
    .await?;
    let text = std::str::from_utf8(&raw)
        .map_err(|e| e.to_string())?
        .trim()
        .trim_end_matches(';');
    let json = text
        .strip_prefix("callback(")
        .and_then(|s| s.strip_suffix(')'))
        .ok_or("资讯响应格式异常。")?;
    #[derive(Deserialize)]
    struct Story {
        title: String,
        url: String,
        date: String,
        content: String,
    }
    let response: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let mut stories: Vec<Story> =
        serde_json::from_value(response["result"]["cmsArticleWebOld"].clone())
            .map_err(|e| format!("资讯列表无效：{e}"))?;
    stories.retain(|s| {
        browser::address(&s.url).is_ok() && (s.title.contains(name) || s.content.contains(name))
    });
    stories.sort_by_key(|s| !s.title.contains(name));
    Ok(stories
        .into_iter()
        .take(3)
        .map(|s| Entry {
            title: s.title,
            url: s.url,
            detail: s.date,
            prices: Vec::new(),
            interpretation: String::new(),
        })
        .collect())
}

fn recent_prices(raw: &[u8], ticker: &str) -> Result<Vec<Price>, String> {
    let response: Value = serde_json::from_slice(raw).map_err(|e| format!("日线格式无效：{e}"))?;
    let data = &response["data"][ticker];
    let rows = data["qfqday"]
        .as_array()
        .filter(|v| !v.is_empty())
        .or_else(|| data["day"].as_array())
        .ok_or("未取得日线数据。")?;
    let mut prices = Vec::new();
    for row in &rows[rows.len().saturating_sub(8)..] {
        let date = row[0].as_str().ok_or("缺少交易日期。")?;
        if date.parse::<jiff::civil::Date>().is_err()
            || prices
                .last()
                .is_some_and(|prev: &Price| prev.date.as_str() >= date)
        {
            return Err("日线交易日期无效或顺序异常。".into());
        }
        let close = row[2]
            .as_str()
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|p| p.is_finite() && *p > 0.0)
            .ok_or("日线价格无效。")?;
        prices.push(Price {
            date: date.into(),
            close,
        });
    }
    Ok(prices)
}

async fn daily_prices(client: &Client, ticker: &str) -> Result<Vec<Price>, String> {
    if ticker.starts_with("us") && !ticker.contains('.') {
        return Err("行情缺少美股交易所后缀。".into());
    }
    let raw = fetch(
        client
            .get("https://web.ifzq.gtimg.cn/appstock/app/fqkline/get")
            .query(&[("param", format!("{ticker},day,,,14,qfq"))]),
    )
    .await?;
    recent_prices(&raw, ticker)
}

pub(super) async fn stock(
    client: &Client,
    stock: &Stock,
    chapter: &mut Chapter,
) -> Result<(), String> {
    let ticker = symbol(&stock.market, &stock.code)?;
    let bytes = fetch(client.get("https://qt.gtimg.cn/").query(&[("q", &ticker)])).await?;
    let (name, detail, daily_symbol) = quote(&bytes, &ticker, &stock.market)?;
    let (history, stories) =
        tokio::join!(daily_prices(client, &daily_symbol), related(client, &name));
    let prices = match history {
        Ok(prices) => {
            if prices.len() < 8 {
                chapter.warnings.push(format!(
                    "{name}：日线不足，只能计算 {} 次涨跌。",
                    prices.len().saturating_sub(1)
                ));
            }
            prices
        }
        Err(e) => {
            chapter.warnings.push(format!("{name} 日线：{e}"));
            Vec::new()
        }
    };
    chapter.entries.push(Entry {
        title: format!("{} · {} {}", name, stock.market, stock.code),
        url: String::new(),
        detail,
        prices,
        interpretation: String::new(),
    });
    match stories {
        Ok(links) if !links.is_empty() => chapter.entries.extend(links),
        Ok(_) => chapter.warnings.push(format!("{name}：暂无相关资讯。")),
        Err(e) => chapter.warnings.push(format!("{name} 资讯：{e}")),
    }
    Ok(())
}

pub(super) async fn feed(
    client: &Client,
    url: &str,
) -> Result<Option<Vec<browser::Article>>, String> {
    let parsed = url::Url::parse(url).map_err(|e| e.to_string())?;
    let path = parsed.path().to_ascii_lowercase();
    let endpoint = match (parsed.host_str(), path.as_str()) {
        (Some("www.chinanews.com.cn"), "/scroll-news/news1.html") => {
            "https://www.chinanews.com.cn/rss/scroll-news.xml"
        }
        (Some("www.ithome.com"), "/") => "https://www.ithome.com/rss/",
        (Some("www.expreview.com"), "/") => "https://www.expreview.com/rss.php",
        _ if path.contains("rss")
            || path.ends_with(".xml")
            || path.ends_with("/feed")
            || path.ends_with("/feed/") =>
        {
            url
        }
        _ => return Ok(None),
    };
    let raw = fetch(client.get(endpoint)).await?;
    parse_feed(&raw).map(Some)
}

fn parse_feed(raw: &[u8]) -> Result<Vec<browser::Article>, String> {
    #[derive(Deserialize)]
    struct Rss {
        channel: ChannelData,
    }
    #[derive(Deserialize)]
    struct ChannelData {
        item: Vec<Item>,
    }
    #[derive(Deserialize)]
    struct Item {
        title: String,
        link: String,
    }
    let rss: Rss = quick_xml::de::from_reader(raw).map_err(|e| format!("RSS 格式错误：{e}"))?;
    Ok(rss
        .channel
        .item
        .into_iter()
        .map(|item| browser::Article {
            title: item.title,
            url: item.link,
            preview: String::new(),
        })
        .collect())
}

#[test]
fn us_daily_bars_use_the_exchange_from_the_quote() {
    let mut fields = ["0"; 34];
    fields[1] = "Example";
    fields[2] = "EXAMPLE.OQ";
    fields[3] = "10.5";
    fields[30] = "2026-01-01 16:00:00";
    let raw = format!("v_usEXAMPLE=\"{}\";", fields.join("~"));
    let (_, _, daily_symbol) = quote(raw.as_bytes(), "usEXAMPLE", "美股").unwrap();
    assert_eq!(daily_symbol, "usEXAMPLE.OQ");
}

#[test]
fn latest_eight_prices_include_the_base_for_seven_changes() {
    let rows: Vec<_> = (1..=9)
        .map(|i| json!([format!("2026-01-{i:02}"), "20", i.to_string()]))
        .collect();
    let raw = json!({"data":{"ticker":{"qfqday":rows,"day":[]}}}).to_string();
    let prices = recent_prices(raw.as_bytes(), "ticker").unwrap();
    assert_eq!(prices.len(), 8);
    assert_eq!(prices[0].close, 2.0);
    assert_eq!(prices[7].close, 9.0);
    assert!(
        recent_prices(
            br#"{"data":{"ticker":{"day":[["2026-01-01","20","0"]]}}}"#,
            "ticker"
        )
        .is_err()
    );
}

#[test]
fn feed_ignores_descriptions_and_embedded_bodies() {
    let items = parse_feed(br#"<rss xmlns:content="urn:content"><channel><item>
        <title>CPU prices</title><link>https://example.org/1</link>
        <description>unrelated</description><content:encoded><![CDATA[<p>full story</p>]]></content:encoded>
        </item></channel></rss>"#).unwrap();
    assert_eq!(items[0].title, "CPU prices");
    assert_eq!(items[0].url, "https://example.org/1");
    assert!(items[0].preview.is_empty());
}
