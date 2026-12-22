use crate::{
    agent::Source,
    attachment::{Attachment, LIMIT},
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<Attachment>,
    pub role: String,
    pub text: String,
    pub time: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens_per_second: Option<f64>,
    pub error: bool,
    pub sources: Vec<Source>,
    pub queries: Vec<String>,
    pub notices: Vec<String>,
    pub rejected: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stopped: bool,
}

impl Message {
    pub fn local_time() -> String {
        jiff::ZonedDateTime::now().strftime("%H:%M:%S").to_string()
    }

    pub fn new(role: &str, text: impl Into<String>) -> Self {
        Self {
            role: role.into(),
            text: text.into(),
            timestamp: (role != "智能助手").then(Self::local_time),
            ..Self::default()
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
pub struct Session {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<Attachment>,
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

    pub fn submit(&mut self, text: &str, vision: bool) -> Vec<Value> {
        if self.title.is_empty() {
            self.title = text
                .lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(24)
                .collect();
        }
        let mut question = Message::new("你", text);
        question.images = std::mem::take(&mut self.images);
        // Retain the most recent image turns within the same bounded vision budget.
        let mut remaining = if vision { LIMIT } else { 0 };
        let mut history = vec![question.user_input(&mut remaining)];
        for pair in self.messages.windows(2).rev() {
            let (q, a) = (&pair[0], &pair[1]);
            if q.role == "你" && a.role == "智能助手" && !a.error && !a.stopped && a.time.is_some()
            {
                history.push(json!({"role":"assistant","content":a.text}));
                history.push(q.user_input(&mut remaining));
            }
        }
        history.reverse();
        self.messages.push(question);
        self.messages.push(Message::new("智能助手", ""));
        history
    }
}

impl Message {
    fn user_input(&self, remaining: &mut usize) -> Value {
        if self.images.is_empty() || self.images.len() > *remaining {
            if !self.images.is_empty() {
                *remaining = 0;
            }
            return json!({"role":"user","content":self.text});
        }
        *remaining -= self.images.len();
        let mut parts: Vec<_> = self
            .images
            .iter()
            .map(|image| json!({"type":"image_url","image_url":{"url":image.data_url()}}))
            .collect();
        parts.push(json!({"type":"text","text":self.text}));
        json!({"role":"user","content":parts})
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
    fn stopped_reply_is_saved_but_not_sent_in_history() -> Result<()> {
        let mut session = Session::default();
        session.submit("第一条", false);
        let reply = session.messages.last_mut().unwrap();
        reply.text = "### 标题\n1. **内容**".into();
        reply.stopped = true;
        reply.time = Some(1.);
        reply.tokens_per_second = Some(9.72);
        let mut restored: Session = serde_json::from_slice(&serde_json::to_vec(&session)?)?;
        assert_eq!(restored.messages[1].text, "### 标题\n1. **内容**");
        assert_eq!(restored.messages[1].tokens_per_second, Some(9.72));
        assert_eq!(
            restored.messages[0].timestamp,
            session.messages[0].timestamp
        );
        assert_eq!(
            restored.submit("继续", false),
            vec![json!({"role":"user","content":"继续"})]
        );
        Ok(())
    }
    fn example() -> Result<Attachment> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("样例.png");
        image::RgbImage::from_pixel(320, 240, image::Rgb([240u8, 10, 12])).save(&path)?;
        Attachment::open(&path)
    }

    #[test]
    fn image_draft_history_and_text_fallback() -> Result<()> {
        let mut session: Session =
            serde_json::from_str(r#"{"messages":[],"draft":"颜色","title":""}"#)?;
        session.images.push(example()?);
        let mut session: Session = serde_json::from_slice(&serde_json::to_vec(&session)?)?;
        let request = session.submit("颜色", true);
        assert!(session.images.is_empty());
        let content = &request[0]["content"];
        assert_eq!(content[1]["text"], "颜色");
        assert!(
            content[0]["image_url"]["url"]
                .as_str()
                .unwrap()
                .starts_with("data:image/jpeg;base64,/9j/")
        );
        let answer = session.messages.last_mut().unwrap();
        answer.text = "红".into();
        answer.time = Some(2.);
        let mut session: Session = serde_json::from_slice(&serde_json::to_vec(&session)?)?;
        assert_eq!(session.submit("再看", true)[0], request[0]);
        assert_eq!(session.submit("继续", false)[0]["content"], "颜色");
        Ok(())
    }

    #[test]
    #[ignore = "requires installed Qwen vision model and local llama-server"]
    fn live_streaming_image() -> Result<()> {
        let settings: Settings = serde_json::from_slice(&std::fs::read(Settings::path()?)?)?;
        settings.validate()?;
        let info = crate::agent::ready(&settings)?;
        ensure!(info.vision, "服务未启用视觉");
        let mut session = Session::default();
        session.images.push(example()?);
        let request = session.submit("图中是什么颜色？仅用中文回答颜色。", true);
        let mut stream = String::new();
        // Test the image text stream, not the model's choice of search tools.
        let (_tx, rx) = async_channel::bounded(1);
        let reply = crate::agent::auto(
            &crate::agent::TurnIo::new(rx)?,
            &request,
            0,
            &settings,
            info.port,
            |s, _| stream.push_str(s),
        )?;
        println!("模型识别：{reply:?}");
        assert!(matches!(reply,crate::agent::Turn::Text(s) if s.contains('红') && s==stream));
        Ok(())
    }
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
            session.submit(q, false);
            let answer = session.messages.last_mut().unwrap();
            answer.text = a.into();
            answer.time = Some(1.);
        }
        let restored = serde_json::to_vec(&session)?;
        let mut session: Session = serde_json::from_slice(&restored)?;
        let history = session.submit("本次会话第一轮提到的代号是什么？只回答代号。", false);
        let settings = Settings::default();
        let (_tx, rx) = async_channel::bounded(1);
        let reply = crate::agent::auto(
            &crate::agent::TurnIo::new(rx)?,
            &history,
            3,
            &settings,
            crate::agent::ready(&settings)?.port,
            |_, _| {},
        )?;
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
            first.submit(&format!("问题{i}"), false);
            let reply = first.messages.last_mut().unwrap();
            reply.text = "**宗教或文化**".into();
            reply.time = Some(1.);
        }
        first.title = "重命名".into();
        first.draft = "继续".into();
        db.create();
        assert_eq!(db.current_mut().submit("独立", false).len(), 1);
        db.current_mut().messages.last_mut().unwrap().role = "PowerShell".into();
        db.active = 1;
        save_json(path.clone(), &db)?;
        let mut db = Sessions::read(&path)?;
        fs::remove_file(path)?;
        assert!(db.items[0].messages.last().unwrap().rejected);
        assert_eq!(db.current().draft, "继续");
        db.delete(0);
        assert_eq!(db.current().name(), "重命名");
        let context = db.current_mut().submit("追问", false);
        assert_eq!(context.len(), 9);
        assert_eq!(context[1]["content"], "**宗教或文化**");
        db.delete(0);
        assert!(db.current().messages.is_empty());
        Ok(())
    }
}
