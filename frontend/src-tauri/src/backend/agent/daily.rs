use super::*;
use std::{collections::HashSet, fs, path::Path};

mod sources;

#[derive(Clone, Deserialize, Serialize)]
pub struct Stock {
    market: String,
    code: String,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Section {
    Weather {
        location: String,
    },
    Stock {
        stocks: Vec<Stock>,
    },
    News {
        urls: Vec<String>,
        topic: String,
        priority: String,
        count: usize,
    },
}

impl Section {
    fn title(&self) -> String {
        match self {
            Self::Weather { location } => format!("天气 · {location}"),
            Self::Stock { .. } => "股票行情与资讯".into(),
            Self::News { topic, .. } if topic.is_empty() => "新闻摘要".into(),
            Self::News { topic, .. } => format!("新闻摘要 · {topic}"),
        }
    }

    fn validate(&self) -> Result<(), String> {
        match self {
            Self::Weather { location } if location.trim().is_empty() => {
                return Err("请先设置天气位置。".into());
            }
            Self::Stock { stocks } => {
                if stocks.is_empty() {
                    return Err("请至少添加一只股票。".into());
                }
                for stock in stocks {
                    sources::symbol(&stock.market, &stock.code)?;
                }
            }
            Self::News { urls, count, .. } => {
                if urls.is_empty() {
                    return Err("请至少添加一个新闻源。".into());
                }
                for url in urls {
                    browser::address(url)?;
                }
                if *count == 0 {
                    return Err("新闻数量必须是正整数。".into());
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    title: String,
    url: String,
    detail: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    prices: Vec<Price>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    interpretation: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct Price {
    date: String,
    close: f64,
}

fn trend_facts(prices: &[Price]) -> String {
    use std::cmp::Ordering;
    let days: Vec<_> = prices
        .windows(2)
        .map(|pair| match pair[1].close.total_cmp(&pair[0].close) {
            Ordering::Less => "下跌",
            Ordering::Equal => "持平",
            Ordering::Greater => "上涨",
        })
        .collect();
    let stages = days
        .chunk_by(|a, b| a == b)
        .map(|run| {
            if run.len() > 1 {
                format!("连续{}", run[0])
            } else {
                run[0].to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" → ");
    let base = prices[0].close;
    let latest = prices[days.len()].close;
    let position = if days.contains(&"上涨") && prices[1..].iter().all(|p| p.close < base) {
        "始终低于期初，反弹从未收复全部跌幅"
    } else if latest < base {
        "现价低于期初"
    } else if latest == base {
        "现价与期初持平"
    } else if prices.iter().any(|p| p.close < base) {
        "期间曾低于期初，现价已高于期初"
    } else {
        "现价高于期初"
    };
    format!("{stages}。{position}，最新一天{}。", days[days.len() - 1])
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Chapter {
    title: String,
    text: String,
    source: String,
    entries: Vec<Entry>,
    warnings: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Report {
    id: String,
    time: u64,
    chapters: Vec<Chapter>,
    #[serde(default)]
    pending: Vec<Section>,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Daily {
    sections: Vec<Section>,
    history: Vec<Report>,
}

static STORAGE: Mutex<()> = Mutex::new(());

fn load(path: &Path) -> Result<Daily, String> {
    match fs::read(path) {
        Ok(data) => {
            serde_json::from_slice(&data).map_err(|e| format!("日报文件损坏，未覆盖原文件：{e}"))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Daily::default()),
        Err(e) => Err(format!("无法读取日报：{e}")),
    }
}

fn storage<T>(update: impl FnOnce(&mut Daily) -> Result<T, String>) -> Result<T, String> {
    let _lock = STORAGE.lock().map_err(|_| "日报存储不可用。")?;
    let path = path()?;
    let mut daily = load(&path)?;
    let value = update(&mut daily)?;
    crate::settings::save_json(path, &daily).map_err(|e| format!("无法保存日报：{e}"))?;
    Ok(value)
}

fn path() -> Result<PathBuf, String> {
    Ok(crate::settings::base()
        .map_err(|e| e.to_string())?
        .join(r"Rust\daily.json"))
}

#[tauri::command]
pub async fn daily_load() -> Result<Daily, String> {
    load(&path()?)
}

#[tauri::command]
pub async fn daily_configure(sections: Vec<Section>) -> Result<(), String> {
    for (index, section) in sections.iter().enumerate() {
        section
            .validate()
            .map_err(|e| format!("第 {} 章：{e}", index + 1))?;
    }
    storage(|daily| {
        daily.sections = sections;
        Ok(())
    })
}

#[tauri::command]
pub async fn daily_delete(ids: HashSet<String>) -> Result<(), String> {
    if ids.is_empty() {
        return Err("请先选择要删除的日报。".into());
    }
    storage(|daily| {
        daily.history.retain(|report| !ids.contains(&report.id));
        Ok(())
    })
}

impl Daily {
    fn start(&mut self, id: &str, resume: Option<&str>) -> Result<Report, String> {
        let report = if let Some(previous) = resume {
            let report = self
                .history
                .iter()
                .find(|r| r.id == previous)
                .ok_or("找不到要继续的日报。")?;
            if report.pending.is_empty() {
                return Err("这份日报已经完成。".into());
            }
            report.clone()
        } else {
            if self.sections.is_empty() {
                return Err("请先在配置中添加章节。".into());
            }
            if self.history.iter().any(|r| r.id == id) {
                return Err("日报编号重复。".into());
            }
            Report {
                id: id.into(),
                time: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_err(|e| e.to_string())?
                    .as_millis() as u64,
                chapters: Vec::new(),
                pending: self.sections.clone(),
            }
        };
        for section in &report.pending {
            section.validate()?;
        }
        if resume.is_none() {
            self.history.insert(0, report.clone());
        }
        Ok(report)
    }

    fn finish_chapter(&mut self, id: &str, chapter: Chapter) -> Result<Report, String> {
        let report = self
            .history
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or("日报已被删除。")?;
        if report.pending.is_empty() {
            return Err("这份日报已经完成。".into());
        }
        report.pending.remove(0);
        report.chapters.push(chapter);
        Ok(report.clone())
    }
}

#[tauri::command]
pub async fn daily_generate(
    app: tauri::AppHandle,
    request_id: String,
    resume: Option<String>,
    on_event: Channel<AgentEvent>,
    on_report: Channel<Report>,
    backend: State<'_, Backend>,
) -> Result<Report, String> {
    let (service, cancel) = {
        let mut state = backend.inner.lock().map_err(|_| "后台状态不可用。")?;
        if state.active.is_some() || state.transitioning {
            return Err("请先等待当前任务结束。".into());
        }
        let (tx, rx) = oneshot::channel();
        state.active = Some(ActiveRequest {
            id: request_id.clone(),
            cancel: Some(tx),
            approval: None,
        });
        (state.connection.clone(), rx)
    };
    let _guard = RequestGuard {
        backend: &backend,
        id: &request_id,
    };
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(18))
        .user_agent("LiteAssistant/0.2")
        .build()
        .map_err(|e| e.to_string())?;
    let progress = |text| {
        on_event
            .send(AgentEvent::Progress { text })
            .map_err(|e| format!("无法更新日报进度：{e}"))
    };
    let publish = |report: &Report| {
        on_report
            .send(report.clone())
            .map_err(|e| format!("无法显示日报：{e}"))
    };
    let mut report = storage(|daily| daily.start(&request_id, resume.as_deref()))?;
    publish(&report)?;
    let total = report.chapters.len() + report.pending.len();
    let generate = async {
        while let Some(section) = report.pending.first() {
            let title = section.title();
            let prefix = format!("{}/{total} · {title}", report.chapters.len() + 1);
            progress(prefix.clone())?;
            let mut chapter = Chapter {
                title,
                ..Default::default()
            };
            let result = match section {
                Section::Weather { location } => {
                    sources::weather(&client, location, &mut chapter).await
                }
                Section::Stock { stocks } => {
                    chapter.source = "腾讯行情（可能延迟） · 东方财富资讯".into();
                    for stock in stocks {
                        progress(format!("{prefix} · {}", stock.code))?;
                        if let Err(e) = sources::stock(&client, stock, &mut chapter).await {
                            chapter.warnings.push(format!("{}：{e}", stock.code));
                        }
                    }
                    if let Some(service) = &service {
                        let mut workflow =
                            news::Workflow::new(service, &on_event, &backend, &request_id, &app);
                        for entry in chapter.entries.iter_mut().filter(|e| e.prices.len() >= 3) {
                            progress(format!("{prefix} · AI 解读 {}", entry.title))?;
                            match workflow.interpret_trend(&trend_facts(&entry.prices)).await {
                                Ok(text) => entry.interpretation = text,
                                Err(e) => chapter.warnings.push(format!("{}：{e}", entry.title)),
                            }
                        }
                    }
                    Ok(())
                }
                Section::News {
                    urls,
                    topic,
                    priority,
                    count,
                } => {
                    if let Some(service) = &service {
                        let mut workflow =
                            news::Workflow::new(service, &on_event, &backend, &request_id, &app);
                        let mut task = NewsTask {
                            client: &client,
                            workflow: &mut workflow,
                            chapter: &mut chapter,
                        };
                        task.run(urls, topic, priority, *count, |s| {
                            progress(format!("{prefix} · {s}"))
                        })
                        .await
                    } else {
                        Err("新闻摘要需要先连接本地模型。".into())
                    }
                }
            };
            if let Err(error) = result {
                chapter.warnings.push(error);
            }
            report = storage(|daily| daily.finish_chapter(&report.id, chapter))?;
            publish(&report)?;
        }
        Ok::<_, String>(())
    };
    tokio::select! {
        biased;
        _ = cancel => (),
        result = generate => result?,
    };
    Ok(report)
}

struct NewsTask<'a, 'b> {
    client: &'a reqwest::Client,
    workflow: &'a mut news::Workflow<'b>,
    chapter: &'a mut Chapter,
}

impl NewsTask<'_, '_> {
    async fn run(
        &mut self,
        urls: &[String],
        topic: &str,
        priority: &str,
        count: usize,
        progress: impl Fn(String) -> Result<(), String>,
    ) -> Result<(), String> {
        let app = self.workflow.app;
        let mut feeds = Vec::new();
        let mut providers = Vec::new();
        for (index, url) in urls.iter().enumerate() {
            progress(format!("获取来源 {}/{}", index + 1, urls.len()))?;
            let host = url::Url::parse(url)
                .map_err(|e| e.to_string())?
                .host_str()
                .ok_or("网址缺少主机。")?
                .to_owned();
            match sources::feed(self.client, url).await {
                Ok(Some(items)) => {
                    providers.push(format!("{host} (RSS)"));
                    feeds.push(items);
                }
                result => {
                    if let Err(e) = result {
                        self.chapter
                            .warnings
                            .push(format!("{host} 订阅源不可用，改用浏览器：{e}"));
                    }
                    match browser::reader::list(app, url).await {
                        Ok(items) if !items.is_empty() => {
                            providers.push(format!("{host} (浏览器)"));
                            feeds.push(items);
                        }
                        Ok(_) => self
                            .chapter
                            .warnings
                            .push(format!("{host} 未找到文章链接。")),
                        Err(e) => self.chapter.warnings.push(format!("{host}：{e}")),
                    }
                }
            }
        }
        self.chapter.source = providers.join(" · ");
        let mut items = Self::interleave(feeds, priority);
        let mut seen = HashSet::new();
        items.retain_mut(|item| {
            item.title = item
                .title
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(200)
                .collect();
            !item.title.trim().is_empty()
                && browser::address(&item.url).is_ok()
                && seen.insert(item.url.clone())
        });
        if items.is_empty() {
            return Err("未找到可阅读的文章链接。".into());
        }
        let total = items.len();
        for (batch, candidates) in items.chunks(10).enumerate() {
            progress(format!(
                "筛选标题 {}/{}",
                (batch * 10 + candidates.len()).min(total),
                total
            ))?;
            let selected = if topic.is_empty() {
                candidates.to_vec()
            } else {
                self.workflow.filter(candidates, topic).await?
            };
            let remaining = count - self.chapter.entries.len();
            self.chapter
                .entries
                .extend(selected.into_iter().take(remaining).map(|item| Entry {
                    title: item.title,
                    url: item.url,
                    detail: String::new(),
                    prices: Vec::new(),
                    interpretation: String::new(),
                }));
            if self.chapter.entries.len() == count {
                break;
            }
        }
        let matched = self.chapter.entries.len();
        if matched == 0 {
            return Err("未匹配到相关标题，无法生成新闻摘要。".into());
        }
        if matched < count {
            self.chapter
                .warnings
                .push(format!("目标 {count} 条，实际匹配 {matched} 条标题。"));
        }
        progress(format!("根据 {matched} 条标题汇总"))?;
        self.chapter.text = self
            .workflow
            .headlines(
                self.chapter
                    .entries
                    .iter()
                    .map(|entry| entry.title.as_str()),
            )
            .await?;
        Ok(())
    }

    fn interleave(feeds: Vec<Vec<browser::Article>>, priority: &str) -> Vec<browser::Article> {
        let words: Vec<_> = priority.split_whitespace().map(str::to_lowercase).collect();
        let preferred = |item: &browser::Article| {
            let text = item.title.to_lowercase();
            words.iter().any(|word| text.contains(word))
        };
        let mut entries = Vec::new();
        for mut feed in feeds {
            feed.sort_by_key(|item| !preferred(item));
            entries.extend(feed.into_iter().enumerate());
        }
        entries.sort_by_key(|(index, item)| (!preferred(item), *index));
        entries.into_iter().map(|(_, item)| item).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trend_distinguishes_a_rebound_from_a_full_recovery() {
        let prices = [100.0, 95.0, 80.0, 90.0, 90.0].map(|close| Price {
            date: String::new(),
            close,
        });
        let facts = trend_facts(&prices);
        assert!(facts.contains("连续下跌 → 上涨 → 持平"));
        assert!(facts.contains("始终低于期初"));
        assert!(facts.contains("最新一天持平"));
        let recovered = [100.0, 80.0, 110.0].map(|close| Price {
            date: String::new(),
            close,
        });
        assert!(trend_facts(&recovered).contains("现价已高于期初"));
    }

    #[test]
    fn restart_resumes_original_sections_in_place() -> Result<(), String> {
        let weather = |location: &str| Section::Weather {
            location: location.into(),
        };
        let mut daily = Daily {
            sections: vec![weather("上海"), weather("杭州")],
            ..Default::default()
        };
        let initial = daily.start("first", None)?;
        assert_eq!(daily.history[0].pending.len(), 2);
        assert!(daily.history[0].chapters.is_empty());
        daily.finish_chapter(
            "first",
            Chapter {
                text: "晴".into(),
                ..Default::default()
            },
        )?;
        daily.sections = vec![weather("南京")];
        daily.start("second", None)?;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("daily.json");
        crate::settings::save_json(file.clone(), &daily).unwrap();
        let mut reopened = load(&file)?;
        let resumed = reopened.start("retry", Some("first"))?;
        assert_eq!(resumed.time, initial.time);
        assert_eq!(resumed.chapters[0].text, "晴");
        assert_eq!(resumed.pending.len(), 1);
        assert!(matches!(&resumed.pending[0], Section::Weather { location } if location == "杭州"));
        let done = reopened.finish_chapter("first", Chapter::default())?;
        assert!(done.pending.is_empty());
        assert_eq!(done.chapters.len(), 2);
        assert!(reopened.start("retry", Some("first")).is_err());
        assert_eq!(reopened.history.len(), 2);
        assert_eq!(reopened.history[0].id, "second");
        Ok(())
    }

    #[test]
    fn old_reports_are_complete_and_deleted_reports_cannot_resume() {
        let mut daily: Daily = serde_json::from_str(
            r#"{"sections":[],"history":[{"id":"old","time":1,"chapters":[]}]}"#,
        )
        .unwrap();
        assert!(daily.start("new", Some("old")).is_err());
        assert!(daily.start("new", Some("deleted")).is_err());
        assert_eq!(daily.history.len(), 1);
    }
}
