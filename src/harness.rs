use crate::Update;
use crate::agent::{self, Preview};
use crate::settings::Settings;
use anyhow::{Context, Result};
use serde_json::{Value, json};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Auto,
    Chat,
    Shell,
    Search,
}

impl Mode {
    pub const ALL: [Self; 4] = [Self::Auto, Self::Chat, Self::Shell, Self::Search];
    pub fn name(self) -> &'static str {
        ["智能助手", "本地对话", "PowerShell", "网页搜索"][self as usize]
    }

    pub fn route(self, text: &str) -> (Self, &str) {
        if self != Self::Auto {
            return (self, text);
        }
        let mut request = text;
        for prefix in ["请", "帮我"] {
            request = request.strip_prefix(prefix).unwrap_or(request).trim_start();
        }
        if let Some(cmd) = request.strip_prefix("/ps ") {
            return (Self::Shell, cmd.trim());
        }
        if request.starts_with('>') {
            return (Self::Shell, request);
        }
        let lower = request.to_ascii_lowercase();
        let separator = |c: char| c.is_whitespace() || "：:，,。.!！?？；;".contains(c);
        for prefix in [
            "web search",
            "websearch",
            "/web",
            "联网搜索",
            "联网查一下",
            "上网查一下",
            "网上查一下",
            "追问搜索",
            "网页搜索",
            "搜索一下",
            "搜索",
            "查一下网上",
        ] {
            if let Some(tail) = lower.strip_prefix(prefix) {
                if prefix.is_ascii() && tail.starts_with(|c: char| c.is_ascii_alphanumeric()) {
                    continue;
                }
                let q = request[prefix.len()..].trim_start();
                let query = q
                    .strip_prefix("一下")
                    .or_else(|| q.strip_prefix('下').filter(|s| s.starts_with(separator)))
                    .unwrap_or(q)
                    .trim_start_matches([' ', '：', ':', '，', ',']);
                if !query.is_empty() {
                    return (Self::Search, query);
                }
            }
        }
        let tail = lower.trim_end_matches(separator);
        let tail = tail
            .strip_suffix("一下")
            .or_else(|| tail.strip_suffix('下'))
            .unwrap_or(tail)
            .trim_end();
        for suffix in [
            "web search",
            "websearch",
            "联网搜索",
            "网页搜索",
            "上网查",
            "网上查",
            "搜索",
        ] {
            if let Some(head) = tail.strip_suffix(suffix) {
                if head.ends_with(|c: char| c.is_ascii_alphanumeric()) && suffix.is_ascii() {
                    continue;
                }
                let head = head.trim_end();
                let head = head
                    .strip_suffix("帮我")
                    .or_else(|| head.strip_suffix('请'))
                    .unwrap_or(head)
                    .trim_end();
                let before = head.trim_end_matches(separator);
                if [
                    "不",
                    "不要",
                    "不用",
                    "别",
                    "禁止",
                    "取消",
                    "无需",
                    "不要用",
                    "不能",
                    "不想",
                    "不需要",
                    "不支持",
                    "不允许",
                    "请勿",
                    "勿",
                    "无法",
                    "怎么",
                    "如何",
                    "什么是",
                    "什么叫",
                    "what is",
                    "do not",
                    "don't",
                ]
                .iter()
                .any(|s| before.ends_with(s))
                {
                    break;
                }
                if suffix == "搜索"
                    && !head.ends_with(separator)
                    && tail == lower.trim_end_matches(separator)
                {
                    break;
                }
                let query = request[..head.len()].trim_end_matches(separator);
                if !query.is_empty() {
                    return (Self::Search, query);
                }
            }
        }
        if [
            "列出",
            "查看",
            "显示桌面",
            "安装",
            "卸载",
            "复制",
            "查找文件",
            "找文件",
            "执行命令",
            "运行命令",
            "下载到",
        ]
        .iter()
        .any(|p| request.starts_with(p))
        {
            return (Self::Shell, request);
        }
        (Self::Chat, text)
    }
}

pub enum Job {
    Ready,
    Save(Settings),
    Restart,
    Submit(Mode, String),
    Summary(String),
    Run(Preview),
    Clear,
}
pub enum Output {
    Ready,
    Saved(Settings),
    Text(String),
    Streamed,
    Review(Preview),
    Cleared,
}
pub struct Agent {
    history: Vec<Value>,
    previous_search: Option<String>,
    settings: Settings,
}
impl Agent {
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            history: vec![],
            previous_search: None,
        }
    }
    pub fn execute(&mut self, job: Job, emit: impl Fn(Update)) -> Result<Output> {
        let delta = |text: &str| emit(Update::Delta(text.to_owned()));
        Ok(match job {
            Job::Ready => {
                agent::ready(&self.settings)?;
                Output::Ready
            }
            Job::Save(settings) => {
                settings.save()?;
                self.settings = settings.clone();
                Output::Saved(settings)
            }
            Job::Restart => {
                agent::restart(&self.settings)?;
                Output::Ready
            }
            Job::Submit(Mode::Chat, text) => {
                let answer = agent::chat(&text, &self.history, false, &self.settings, delta)?;
                self.history.push(json!({"role":"user","content":text}));
                self.history
                    .push(json!({"role":"assistant","content":answer}));
                if self.history.len() > 4 {
                    self.history.drain(..2);
                }
                Output::Streamed
            }
            Job::Submit(Mode::Auto, _) => anyhow::bail!("请先选择处理方式"),
            Job::Submit(Mode::Shell, text) => Output::Review(Preview::generate(&text)?),
            Job::Submit(Mode::Search, text) => {
                let previous = self.previous_search.as_deref();
                let queries =
                    agent::plan_search(&text, previous).context("本地提炼搜索词失败，未联网")?;
                emit(Update::Queries(queries.clone()));
                let (sources, warnings) = agent::search_all(&self.settings.proxy, &queries)?;
                let count = sources.len();
                emit(Update::Sources(sources.clone(), warnings));
                let answer = agent::answer_search(&text, previous, &sources, &self.settings, delta);
                self.previous_search = Some(text);
                let answer = answer.context("本地回答未完成，可展开下方来源查看摘要")?;
                if !has_valid_citations(&answer, count) {
                    emit(Update::Notice(
                        "回答缺少有效出处或含越界编号，请核对原始摘要。".into(),
                    ));
                }
                Output::Streamed
            }
            Job::Summary(text) => {
                agent::chat(&text, &[], true, &self.settings, delta)?;
                Output::Streamed
            }
            Job::Run(cmd) => Output::Text(cmd.run_approved()?),
            Job::Clear => {
                self.history.clear();
                self.previous_search = None;
                Output::Cleared
            }
        })
    }
}
fn has_valid_citations(text: &str, count: usize) -> bool {
    let mut found = false;
    for part in text.split('[').skip(1) {
        if let Some((number, _)) = part.split_once(']')
            && let Ok(index) = number.parse::<usize>()
        {
            if !(1..=count).contains(&index) {
                return false;
            }
            found = true;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::Mode::*;
    #[test]
    fn explicit_tools_and_local_fallback() {
        assert_eq!(Auto.route("请帮我搜索：Rust"), (Search, "Rust"));
        assert_eq!(Auto.route("追问搜索：ARM64 呢？"), (Search, "ARM64 呢？"));
        assert_eq!(Auto.route("帮我列出桌面文件"), (Shell, "列出桌面文件"));
        assert_eq!(Auto.route("> pwd"), (Shell, "> pwd"));
        assert_eq!(Auto.route("怎么搜索文件？").0, Chat);
        assert_eq!(Chat.route("搜索：私有内容").0, Chat);
        assert_eq!(Search.route("> pwd").0, Search);
    }

    #[test]
    fn recognizes_trailing_web_requests_without_sending_commands_or_negations() {
        let phrase = "我穿上大头皮鞋，想起我的爷爷";
        for s in [
            "。  web search 下",
            "，WEB Search 一下！",
            " web search.",
            "，帮我联网搜索一下",
            " 搜索下",
        ] {
            assert_eq!(Auto.route(&format!("{phrase}{s}")), (Search, phrase));
        }
        assert_eq!(Auto.route("Web Search: Rust"), (Search, "Rust"));
        assert_eq!(Auto.route("搜索下载地址"), (Search, "下载地址"));
        for q in [
            "不要 web search",
            "我不想 web search 下",
            "What is Web Search?",
            "什么是 web search？",
            "我不能联网搜索",
            "不要联网搜索一下",
            "如何搜索",
            "web searcher",
        ] {
            assert_eq!(Auto.route(q).0, Chat, "{q}");
        }
        assert_eq!(Chat.route("例子 web search 下").0, Chat);
        assert_eq!(Auto.route("> echo web search").0, Shell);
    }

    #[test]
    fn citations_need_real_source_numbers() {
        assert!(super::has_valid_citations("结论 [1] [2]", 2));
        for bad in ["无来源", "[0]", "[1] [3]"] {
            assert!(!super::has_valid_citations(bad, 2));
        }
    }

    #[test]
    #[ignore = "requires local Qwen and Bing proxy"]
    fn live_search_and_follow_up() {
        use super::*;
        let mut agent = Agent::new(Settings::default());
        for question in [
            "Windows 怎么安装 PowerShell 7？",
            "那 ARM64 应该选哪个安装包？",
        ] {
            let start = std::time::Instant::now();
            let answer = std::cell::RefCell::new(String::new());
            let count = std::cell::Cell::new(0);
            agent
                .execute(
                    Job::Submit(Search, question.to_owned()),
                    |event| match event {
                        Update::Queries(q) => {
                            println!("queries {:?} {q:?}", start.elapsed());
                            if question.contains("ARM64") {
                                assert!(q.iter().any(|s| s.to_lowercase().contains("powershell")))
                            }
                        }
                        Update::Sources(results, warnings) => {
                            assert!(
                                results
                                    .iter()
                                    .any(|s| s.title.to_lowercase().contains("powershell"))
                            );
                            println!(
                                "results {:?} {:?} {warnings:?}",
                                start.elapsed(),
                                results.iter().map(|s| &s.title).collect::<Vec<_>>()
                            );
                            count.set(results.len());
                        }
                        Update::Delta(s) => answer.borrow_mut().push_str(&s),
                        Update::Notice(w) => println!("{w}"),
                        Update::Done(_, _) => unreachable!(),
                    },
                )
                .unwrap();
            println!("answer {:?} {}", start.elapsed(), answer.borrow());
            assert!((1..=5).contains(&count.get()));
            assert!(!answer.borrow().is_empty());
        }
        agent.execute(Job::Clear, |_| {}).unwrap();
        assert!(agent.previous_search.is_none());
    }
}
