use crate::{
    agent::Source,
    settings::{Settings, save_json},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize, Default)]
pub struct Message {
    pub role: String,
    pub text: String,
    pub time: Option<f32>,
    pub error: bool,
    pub sources: Vec<Source>,
    pub queries: Vec<String>,
    pub notices: Vec<String>,
    pub rejected: bool,
}

impl Message {
    pub fn new(role: &str, text: impl Into<String>) -> Self {
        Self {
            role: role.into(),
            text: text.into(),
            ..Self::default()
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
pub struct Session {
    pub title: String,
    pub messages: Vec<Message>,
    pub draft: String,
}

impl Session {
    pub fn name(&self) -> &str {
        if self.title.is_empty() {
            "新会话"
        } else {
            &self.title
        }
    }

    pub fn submit(&mut self, text: &str) -> Vec<Value> {
        if self.title.is_empty() {
            self.title = text
                .lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(24)
                .collect();
        }
        let mut history = Vec::new();
        for pair in self.messages.windows(2) {
            let (q, a) = (&pair[0], &pair[1]);
            if q.role == "你" && a.role == "智能助手" && !a.error && a.time.is_some() {
                history.push(json!({"role":"user","content":q.text}));
                history.push(json!({"role":"assistant","content":a.text}));
            }
        }
        history.push(json!({"role":"user","content":text}));
        self.messages.push(Message::new("你", text));
        self.messages.push(Message::new("智能助手", ""));
        history
    }
}

#[derive(Serialize, Deserialize)]
pub struct Sessions {
    pub items: Vec<Session>,
    pub active: usize,
}

impl Sessions {
    fn path() -> Result<PathBuf> {
        Ok(
            Settings::path()?.with_file_name(if cfg!(target_arch = "x86_64") {
                "sessions-x64.json"
            } else {
                "sessions.json"
            }),
        )
    }
    pub fn load() -> Result<Self> {
        Self::read(&Self::path()?)
    }
    fn read(path: &Path) -> Result<Self> {
        let mut sessions: Self = match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .with_context(|| format!("无法读取会话：{}", path.display()))?,
            Err(e) if e.kind() == ErrorKind::NotFound => Self {
                items: vec![Session::default()],
                active: 0,
            },
            Err(e) => return Err(e.into()),
        };
        ensure!(
            sessions.active < sessions.items.len(),
            "会话索引无效：{}",
            path.display()
        );
        for session in &mut sessions.items {
            if let Some(last) = session.messages.last_mut() {
                if last.role == "PowerShell" {
                    last.rejected = true;
                }
                if !last.error
                    && last.time.is_none()
                    && (last.role == "智能助手" || last.role == "执行结果")
                {
                    last.error = true;
                    last.notices.push("上次会话中断，未恢复任务。".into());
                }
            }
        }
        Ok(sessions)
    }
    pub fn save(&self) -> Result<()> {
        save_json(Self::path()?, self)
    }
    pub fn current(&self) -> &Session {
        &self.items[self.active]
    }
    pub fn current_mut(&mut self) -> &mut Session {
        &mut self.items[self.active]
    }
    pub fn create(&mut self) {
        self.items.insert(0, Session::default());
        self.active = 0;
    }
    pub fn delete(&mut self, index: usize) {
        self.items.remove(index);
        if self.items.is_empty() {
            self.create();
        } else if index < self.active || self.active == self.items.len() {
            self.active -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires running local Qwen"]
    fn live_recall_beyond_two_turns() -> Result<()> {
        let mut session = Session::default();
        for (q, a) in [
            ("请记住本次会话的代号是海棠732。", "好的。"),
            ("一加一？", "二。"),
            ("三加四？", "七。"),
            ("五加六？", "十一。"),
        ] {
            session.submit(q);
            let answer = session.messages.last_mut().unwrap();
            answer.text = a.into();
            answer.time = Some(1.);
        }
        let restored = serde_json::to_vec(&session)?;
        let mut session: Session = serde_json::from_slice(&restored)?;
        let history = session.submit("本次会话第一轮提到的代号是什么？只回答代号。");
        let reply = crate::agent::auto(&history, 3, &Settings::default(), |_| {})?;
        println!("{reply:?}");
        assert!(matches!(reply,crate::agent::Turn::Text(s) if s.contains("海棠732")));
        Ok(())
    }
    #[test]
    fn restore_isolated_sessions_and_only_complete_turns() -> Result<()> {
        let path = std::env::temp_dir().join(format!(
            "qwen-session-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        let mut db = Sessions::read(&path)?;
        let first = db.current_mut();
        for i in 0..4 {
            first.submit(&format!("问题{i}"));
            let reply = first.messages.last_mut().unwrap();
            reply.text = "**宗教或文化**".into();
            reply.time = Some(1.);
        }
        first.title = "重命名".into();
        first.draft = "继续".into();
        db.create();
        assert_eq!(db.current_mut().submit("独立").len(), 1);
        db.current_mut().messages.last_mut().unwrap().role = "PowerShell".into();
        db.active = 1;
        save_json(path.clone(), &db)?;
        let mut db = Sessions::read(&path)?;
        fs::remove_file(path)?;
        assert!(db.items[0].messages.last().unwrap().rejected);
        assert_eq!(db.current().draft, "继续");
        db.delete(0);
        assert_eq!(db.current().name(), "重命名");
        let context = db.current_mut().submit("追问");
        assert_eq!(context.len(), 9);
        assert_eq!(context[1]["content"], "**宗教或文化**");
        db.delete(0);
        assert!(db.current().messages.is_empty());
        Ok(())
    }
}
