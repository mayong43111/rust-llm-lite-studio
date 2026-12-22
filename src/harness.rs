use crate::Update;
use crate::agent::{self, Preview, Source, Turn};
use crate::settings::Settings;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

const SEARCH_LIMIT: usize = 3;

pub enum Job {
    Ready,
    Install(Settings),
    Switch(Settings),
    Save(Settings),
    SaveDirectories(Settings),
    Restart,
    EnableVision,
    Submit(Vec<Value>, async_channel::Receiver<()>),
    Run(Preview),
}
pub enum Output {
    Ready(agent::RuntimeInfo),
    Installed(Box<Settings>, agent::RuntimeInfo),
    Saved {
        settings: Settings,
        directories_only: bool,
    },
    Text(String),
    Streamed,
    Review(Preview),
}
pub struct Agent {
    settings: Settings,
    active: Settings,
    port: Option<u16>,
}

impl Agent {
    pub fn new(settings: Settings) -> Self {
        Self {
            active: settings.clone(),
            port: None,
            settings,
        }
    }
    pub fn execute(&mut self, job: Job, emit: impl Fn(Update)) -> Result<Output> {
        let switching = matches!(job, Job::Switch(_));
        let directories_only = matches!(job, Job::SaveDirectories(_));
        let output = match job {
            Job::Ready => {
                crate::install::prepare(&self.settings, false, &|text| {
                    emit(Update::Progress(text))
                })?;
                emit(Update::Progress("正在连接本地模型…".into()));
                let info = agent::ready(&self.settings)?;
                self.active = self.settings.clone();
                self.active.model_path = info.model.clone();
                Output::Ready(info)
            }
            Job::Install(settings) | Job::Switch(settings) => {
                settings.validate()?;
                settings.validate_directories()?;
                crate::install::prepare(&settings, true, &|text| emit(Update::Progress(text)))?;
                emit(Update::Progress("正在启动本地模型…".into()));
                let info = if switching {
                    emit(Update::Restarting);
                    agent::restart(&settings, &self.active)?
                } else {
                    agent::ready(&settings)?
                };
                self.active = settings.clone();
                self.active.model_path = info.model.clone();
                settings.save()?;
                self.settings = settings.clone();
                Output::Installed(Box::new(settings), info)
            }
            Job::Save(settings) | Job::SaveDirectories(settings) => {
                settings.save()?;
                self.active.model_dirs.clone_from(&settings.model_dirs);
                self.active.model_dir.clone_from(&settings.model_dir);
                self.settings = settings.clone();
                Output::Saved {
                    settings,
                    directories_only,
                }
            }
            Job::Restart => {
                crate::install::prepare(&self.settings, true, &|text| {
                    emit(Update::Progress(text))
                })?;
                emit(Update::Restarting);
                let info = agent::restart(&self.settings, &self.active)?;
                self.active = self.settings.clone();
                self.active.model_path = info.model.clone();
                Output::Ready(info)
            }
            Job::EnableVision => {
                self.active.check_model()?;
                let mut settings = self.active.clone();
                settings.network.clone_from(&self.settings.network);
                settings
                    .download_proxy
                    .clone_from(&self.settings.download_proxy);
                crate::install::prepare_vision(&settings, &|text| emit(Update::Progress(text)))?;
                emit(Update::Restarting);
                let info = agent::restart(&settings, &self.active)?;
                ensure!(info.vision, "服务未启用图片输入，请查看运行控制台");
                Output::Ready(info)
            }
            Job::Submit(messages, stop) => {
                let port = self.port.context("尚未连接本地模型")?;
                let io = agent::TurnIo::new(stop)?;
                let mut settings = self.settings.clone();
                settings.model_path.clone_from(&self.active.model_path);
                let no_tools = crate::hub::Library::load()?
                    .profile(&settings.model()?)
                    .is_some_and(|p| p.no_tools);
                let result = run_turn(
                    messages,
                    |messages, remaining| {
                        agent::auto(
                            &io,
                            messages,
                            if no_tools { 0 } else { remaining },
                            &settings,
                            port,
                            |s, rate| emit(Update::Delta(s.into(), rate)),
                        )
                        .context("智能助手请求失败")
                    },
                    |queries| agent::search_all(&io, &self.settings.proxy, queries),
                    &emit,
                )?;
                match result {
                    Turn::Text(answer) => {
                        ensure!(!answer.is_empty(), "模型未返回文字");
                        Output::Streamed
                    }
                    Turn::Shell(command) => Output::Review(Preview::checked(&command)?),
                    Turn::Search { .. } => unreachable!("搜索结果已交回模型"),
                }
            }
            Job::Run(cmd) => Output::Text(cmd.run_approved()?),
        };
        if let Output::Ready(info) | Output::Installed(_, info) = &output {
            self.port = Some(info.port);
        }
        Ok(output)
    }
}

fn run_turn(
    mut messages: Vec<Value>,
    mut model: impl FnMut(&[Value], usize) -> Result<Turn>,
    mut search: impl FnMut(&[String]) -> Result<(Vec<Source>, Vec<String>)>,
    emit: impl Fn(Update),
) -> Result<Turn> {
    let mut remaining = SEARCH_LIMIT;
    let mut offset = 0;
    loop {
        let turn = model(&messages, remaining)?;
        ensure!(
            remaining > 0 || matches!(turn, Turn::Text(_)),
            "本轮已达搜索上限，未执行额外工具"
        );
        let Turn::Search {
            id,
            arguments,
            queries,
        } = turn
        else {
            return Ok(turn);
        };
        ensure!(
            (1..=remaining).contains(&queries.len()),
            "本轮剩余搜索次数：{remaining}，未发出请求"
        );
        remaining -= queries.len();
        emit(Update::Queries(queries.clone()));
        let (sources, warnings) = search(&queries)?;
        let results: Vec<_> = sources
            .iter()
            .enumerate()
            .map(|(i, s)| {
                json!({
                    "index":offset+i+1,"title":s.title,"url":s.url.as_str(),"snippet":s.snippet
                })
            })
            .collect();
        offset += sources.len();
        messages.push(json!({"role":"assistant","content":null,"tool_calls":[{
            "type":"function","id":id,"function":{"name":"web_search","arguments":arguments}
        }]}));
        messages.push(json!({"role":"tool","tool_call_id":id,"content":json!({"results":results,"errors":warnings}).to_string()}));
        emit(Update::Sources(sources, warnings));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_receives_unrelated_results_and_controls_retries() {
        let mut calls = 0;
        let result = run_turn(
            vec![json!({"role":"user","content":"查 EVE"})],
            |messages, left| {
                assert_eq!(messages.len(), 1 + 2 * (3 - left));
                if left < 3 {
                    let tool = messages.last().unwrap();
                    assert_eq!(tool["role"], "tool");
                    assert_eq!(tool["tool_call_id"], (left + 1).to_string());
                    assert!(tool["content"].as_str().unwrap().contains("餐饮"));
                }
                if left == 0 {
                    return Ok(Turn::Text("无相关信息".into()));
                }
                Ok(Turn::Search {
                    id: left.to_string(),
                    arguments: r#"{"queries":["EVE"]}"#.into(),
                    queries: vec!["EVE".into()],
                })
            },
            |_| {
                calls += 1;
                Ok((
                    vec![Source {
                        title: "餐饮".into(),
                        url: "https://example.org".parse().unwrap(),
                        snippet: "无关".into(),
                    }],
                    vec![],
                ))
            },
            |_| {},
        )
        .unwrap();
        assert_eq!(calls, 3);
        assert!(matches!(result, Turn::Text(_)));
    }

    #[test]
    fn parallel_queries_count_against_the_same_limit() {
        let mut calls = 0;
        let result = run_turn(
            vec![],
            |_, _| {
                Ok(Turn::Search {
                    id: "call".into(),
                    arguments: r#"{"queries":["a","b"]}"#.into(),
                    queries: vec!["a".into(), "b".into()],
                })
            },
            |queries| {
                calls += queries.len();
                Ok((vec![], vec!["网络超时".into()]))
            },
            |_| {},
        );
        assert!(result.is_err());
        assert_eq!(calls, 2);
    }

    #[test]
    fn no_automatic_retry_or_tool_on_plain_answer() {
        let result = run_turn(
            vec![],
            |_, _| Ok(Turn::Text("你好".into())),
            |_| panic!(),
            |_| panic!(),
        )
        .unwrap();
        assert!(matches!(result, Turn::Text(_)));
    }

    #[test]
    #[ignore = "requires local Qwen and Bing"]
    fn live_auto_search() {
        let mut settings = Settings {
            max_tokens: 1024,
            ..Settings::default()
        };
        if let Ok(proxy) = std::env::var("QWEN_TEST_PROXY") {
            settings.proxy = proxy;
        }
        let mut agent = Agent::new(settings);
        agent.execute(Job::Ready, |_| {}).unwrap();
        let (_tx, rx) = async_channel::bounded(1);
        let count = std::cell::Cell::new(0);
        let sources = std::cell::Cell::new(0);
        let result = agent
            .execute(
                Job::Submit(
                    vec![
                        json!({"role":"user","content":"帮我搜索下最新的 EVE 是什么？从互联网上"}),
                    ],
                    rx,
                ),
                |event| match event {
                    Update::Queries(q) => {
                        println!("{q:?}");
                        count.set(count.get() + q.len());
                    }
                    Update::Sources(s, _) => {
                        sources.set(sources.get() + s.len());
                        println!(
                            "来源：{:?}",
                            s.iter().map(|item| &item.title).collect::<Vec<_>>()
                        )
                    }
                    Update::Delta(text, _) => print!("{text}"),
                    _ => {}
                },
            )
            .unwrap();
        assert!(matches!(result, Output::Streamed));
        assert!((1..=3).contains(&count.get()));
        assert!(sources.get() > 0);
    }
}
