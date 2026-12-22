use super::*;

fn web_link(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "https" | "http") && u.has_host())
}

fn photo(image: &Attachment, index: usize, draft: bool) -> AnyElement {
    let data = match image.image() {
        Ok(data) => data,
        Err(e) => {
            return note()
                .text_color(rgb(RED))
                .child(format!("无法显示图片：{e}"))
                .into_any_element();
        }
    };
    let name = image.name.clone();
    div()
        .id(("image", index))
        .cursor_pointer()
        .rounded_lg()
        .overflow_hidden()
        .bg(rgb(PAPER))
        .child(
            img(data.clone())
                .w(px(if draft { 72. } else { 180. }))
                .h(px(if draft { 56. } else { 128. }))
                .object_fit(ObjectFit::Contain),
        )
        .on_click(move |_, window, cx| {
            let data = data.clone();
            let name = name.clone();
            window.open_dialog(cx, move |dialog, window, _| {
                let size = window.viewport_size();
                dialog
                    .title(
                        row()
                            .gap_3()
                            .child(badge("图片预览", true))
                            .child(strong().flex_1().truncate().child(name.clone())),
                    )
                    .width((size.width - px(80.)).min(px(960.)))
                    .child(
                        img(data.clone())
                            .w_full()
                            .h(size.height - px(200.))
                            .object_fit(ObjectFit::Contain),
                    )
            });
        })
        .into_any_element()
}

impl Studio {
    pub(super) fn reject(&mut self, cx: &mut Context<Self>) {
        if self.pending.take().is_some() {
            self.sessions
                .current_mut()
                .messages
                .last_mut()
                .unwrap()
                .rejected = true;
            self.persist(cx);
        }
    }
    pub(super) fn away(&self) -> bool {
        self.scroll.max_offset().y + self.scroll.offset().y > px(42.)
    }
    pub(super) fn session_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let draft = self.sessions.current().draft.clone();
        self.input
            .update(cx, |input, cx| input.set_value(draft, window, cx));
        self.sources = None;
        self.navigate(Page::Chat, cx);
        self.persist(cx);
    }
    fn remove_session(&self, index: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let weak = weak.clone();
            dialog
                .confirm()
                .width(px(424.))
                .title(dialog_title(
                    CHAT,
                    if index.is_some() {
                        "删除会话？"
                    } else {
                        "清空当前对话？"
                    },
                    RED,
                ))
                .description(note().line_height(px(22.)).pb_2().child(
                    "本次操作将移除会话中的消息、图片和草稿，且无法撤销。原始图片文件不会被删除。",
                ))
                .button_props(buttons("确认移除"))
                .on_ok(move |_, window, cx| {
                    weak.update(cx, |this, cx| {
                        if !this.idle() {
                            return false;
                        }
                        if let Some(i) = index {
                            this.sessions.delete(i);
                        } else {
                            *this.sessions.current_mut() = Session::default();
                        }
                        this.session_changed(window, cx);
                        true
                    })
                    .unwrap_or(false)
                })
        });
    }
    fn rename(&self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let input = field(self.sessions.items[index].name(), "会话名称", window, cx);
        let weak = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let weak = weak.clone();
            let input = input.clone();
            dialog
                .confirm()
                .width(px(424.))
                .title(dialog_title(CHAT, "重命名会话", JADE))
                .description(
                    col()
                        .gap_2()
                        .pb_2()
                        .child(note().child("会话名称"))
                        .child(Input::new(&input)),
                )
                .button_props(buttons("保存"))
                .on_ok(move |_, _, cx| {
                    let title = input.read(cx).value().trim().to_owned();
                    if title.is_empty() {
                        return false;
                    }
                    weak.update(cx, |this, cx| {
                        this.sessions.items[index].title = title;
                        this.session_menu = None;
                        this.persist(cx);
                    })
                    .is_ok()
                })
        });
    }
    pub(super) fn history(&self, cx: &mut Context<Self>) -> Div {
        let mut list = col().id("history").flex_1().min_h_0().pr_2().gap_1();
        let locked = !self.idle() || self.setup;
        for (i, item) in self.sessions.items.iter().enumerate() {
            let active = i == self.sessions.active;
            let draft = !item.draft.is_empty() || !item.images.is_empty();
            list = list.child(
                row()
                    .flex_shrink_0()
                    .gap_0()
                    .rounded_lg()
                    .bg(rgb(if active { WHITE } else { PAPER }))
                    .hover(|s| s.bg(rgb(WHITE)))
                    .child(
                        div()
                            .id(("session", i))
                            .flex_1()
                            .min_w_0()
                            .px_2()
                            .py_2()
                            .truncate()
                            .text_size(px(14.))
                            .text_color(rgb(if active { JADE } else { INK }))
                            .when(!locked, |el| el.cursor_pointer())
                            .child(if draft {
                                format!("· {}", item.name())
                            } else {
                                item.name().to_owned()
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if this.idle() && !this.setup {
                                    this.sessions.active = i;
                                    this.session_changed(window, cx);
                                }
                            })),
                    )
                    .child(
                        button(("menu", i), !locked)
                            .small()
                            .ghost()
                            .label("⋯")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.session_menu = (this.session_menu != Some(i)).then_some(i);
                                cx.notify();
                            })),
                    ),
            );
            if self.session_menu == Some(i) && !locked {
                list = list.child(
                    row()
                        .flex_shrink_0()
                        .justify_end()
                        .child(
                            button(("rename", i), true)
                                .small()
                                .label("重命名")
                                .on_click(cx.listener(move |this, _, w, cx| this.rename(i, w, cx))),
                        )
                        .child(button(("delete", i), true).small().label("删除").on_click(
                            cx.listener(move |this, _, w, cx| this.remove_session(Some(i), w, cx)),
                        )),
                );
            }
        }
        col()
            .flex_1()
            .min_h_0()
            .mt_2()
            .gap_2()
            .child(note().pl_2().child("历史会话"))
            .child(list.overflow_y_scrollbar())
    }
    fn attach(&mut self, files: Option<Vec<PathBuf>>, cx: &mut Context<Self>) {
        if !self.idle() {
            self.error = Some("请等待当前任务完成再添加图片。".into());
            cx.notify();
            return;
        }
        if self.sessions.current().images.len() + files.as_ref().map_or(1, Vec::len) > LIMIT {
            self.error = Some(format!("每条消息最多添加 {LIMIT} 张图片。"));
            cx.notify();
            return;
        }
        self.busy = Some("正在处理图片");
        self.error = None;
        let work = cx.background_executor().spawn(async move {
            match files {
                Some(paths) => paths
                    .iter()
                    .map(|p| Attachment::open(p))
                    .collect::<anyhow::Result<Vec<_>>>(),
                None => Attachment::paste().map(|image| vec![image]),
            }
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |this, cx| {
                this.busy = None;
                match result {
                    Ok(images) => {
                        this.sessions.current_mut().images.extend(images);
                        this.persist(cx);
                    }
                    Err(e) => this.error = Some(format!("添加图片失败：{e:#}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.idle() || self.page != Page::Chat || self.runtime.is_none() {
            return;
        }
        let text = self.input.read(cx).value();
        let mut text = text.trim();
        let vision = self.vision();
        if !self.sessions.current().images.is_empty() {
            if !vision {
                return;
            }
            if text.is_empty() {
                text = "请描述图片内容。";
            }
        }
        if text.is_empty() {
            return;
        }
        if text.chars().count() > 2400 {
            self.error = Some("消息超过 2400 字，请分段发送。".into());
            cx.notify();
            return;
        }
        let history = self.sessions.current_mut().submit(text, vision);
        self.sessions.current_mut().draft.clear();
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.scroll.scroll_to_bottom();
        self.persist(cx);
        let (stop, rx) = async_channel::bounded(1);
        self.stop = Some(stop);
        self.start(Job::Submit(history, rx), "正在生成回复", cx);
    }
    fn message(&self, i: usize, m: &Message, cx: &mut Context<Self>) -> Div {
        let text = if m.sources.is_empty() {
            m.text.clone()
        } else {
            format!("{}\n\n{}", m.text, source_text(&m.sources))
        };
        let copy = button(("copy", i), !text.is_empty())
            .small()
            .ghost()
            .icon(Glyph::Copy)
            .tooltip("复制消息")
            .on_click(cx.listener(move |this, _, _, cx| this.copy(text.clone(), cx)));
        if m.role == "你" {
            let mut bubble = col()
                .max_w(relative(0.90))
                .gap_2()
                .rounded_xl()
                .px_4()
                .py_2()
                .line_height(px(23.))
                .bg(rgb(0xedf4fa));
            for (n, image) in m.images.iter().enumerate() {
                bubble = bubble.child(photo(image, n, false));
            }
            return col()
                .flex_shrink_0()
                .items_end()
                .gap_1()
                .child(bubble.child(label::Label::new(m.text.clone()).selectable(true)))
                .child(
                    row()
                        .gap_1()
                        .when_some(m.timestamp.clone(), |r, time| {
                            r.child(note().text_xs().child(time))
                        })
                        .child(copy),
                );
        }
        let mut content = col().flex_shrink_0().gap_2().child(
            row()
                .child(img(self.logo.clone()).size_5())
                .child(strong().text_size(px(14.)).child(m.role.clone()))
                .when_some(m.timestamp.clone(), |r, time| {
                    r.child(note().text_xs().child(time))
                }),
        );
        if !m.queries.is_empty() {
            content = content.child(
                note()
                    .border_l_2()
                    .border_color(rgb(LINE))
                    .pl_3()
                    .child(format!("搜索 · {}", m.queries.join(" / "))),
            );
        }
        if m.role == "智能助手" {
            // Never resolve model-generated image URLs or local file paths.
            let placeholder = Arc::new(Image::from_bytes(ImageFormat::Svg,br#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="16"><path d="M1 1H19V15H1ZM2 14L8 7L12 12L15 9L18 14" fill="none" stroke="gray"/></svg>"#.to_vec()));
            content = content.child(
                div().line_height(px(25.)).child(
                    TextView::markdown(("reply", i), m.text.clone())
                        .selectable(true)
                        .link(|link, _| web_link(&link.url).then(|| link.clone()))
                        .image_source(move |_| placeholder.clone().into()),
                ),
            );
        } else {
            content = content.child(
                div()
                    .bg(rgb(PAPER))
                    .rounded_lg()
                    .p_3()
                    .text_color(rgb(if m.error { RED } else { INK }))
                    .child(label::Label::new(m.text.clone()).selectable(true)),
            );
        }
        if m.rejected {
            content = content.child(note().child("已拒绝 · 未执行"));
        }
        for n in &m.notices {
            content = content.child(
                note()
                    .when(m.error, |el| el.text_color(rgb(RED)))
                    .child(n.clone()),
            );
        }
        if !m.sources.is_empty() {
            content = content.child(
                row().child(
                    button(("sources", i), true)
                        .small()
                        .label(format!("{} 条搜索来源", m.sources.len()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.sources = (this.sources != Some(i)).then_some(i);
                            cx.notify();
                        })),
                ),
            );
            if self.sources == Some(i) {
                for (n, s) in m.sources.iter().enumerate() {
                    let url = s.url.to_string();
                    content = content.child(
                        col()
                            .gap_1()
                            .child(
                                div()
                                    .id(("link", n))
                                    .cursor_pointer()
                                    .text_color(rgb(JADE))
                                    .child(format!(
                                        "{}. {} · {}",
                                        n + 1,
                                        s.title,
                                        s.url.host_str().unwrap_or_default()
                                    ))
                                    .on_click(move |_, _, cx| {
                                        if web_link(&url) {
                                            cx.open_url(&url)
                                        }
                                    }),
                            )
                            .child(note().child(s.snippet.clone())),
                    );
                }
            }
        }
        content.child(
            row()
                .gap_2()
                .flex_wrap()
                .child(copy)
                .when_some(m.time, |r, t| {
                    r.child(note().text_xs().child(format!("耗时 {t:.1} 秒")))
                })
                .when_some(m.tokens_per_second, |r, rate| {
                    r.child(
                        note()
                            .text_xs()
                            .text_color(rgb(JADE))
                            .child(format!("{rate:.2} tokens/s")),
                    )
                }),
        )
    }
    fn model_picker(&self, cx: &Context<Self>) -> impl IntoElement {
        let display = |p: &Path| {
            self.hub
                .library
                .profile(p)
                .map(|profile| profile.name.clone())
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| stem(p))
        };
        let active = self.runtime.as_ref().map(|r| PathBuf::from(&r.model));
        let name = active
            .as_deref()
            .map(display)
            .unwrap_or_else(|| "选择模型".into());
        let short = if name.chars().count() > 22 {
            format!("{}…", name.chars().take(21).collect::<String>())
        } else {
            name.clone()
        };
        let paths: Vec<_> = self
            .installed
            .iter()
            .map(|p| (p.clone(), display(p)))
            .collect();
        let view = cx.weak_entity();
        popover::Popover::new("model-picker")
            .anchor(Anchor::BottomLeft)
            .offset(px(8.))
            .trigger(
                button("select-model", self.idle())
                    .small()
                    .ghost()
                    .label(short)
                    .dropdown_caret(true)
                    .tooltip(name),
            )
            .content(move |_, _, cx| {
                let mut list = col().max_h(px(248.)).gap_1().pr_2();
                if paths.is_empty() {
                    list = list.child(note().p_2().child("尚未发现本地模型"));
                }
                for (i, (path, label)) in paths.iter().enumerate() {
                    let selected = Some(path) == active.as_ref();
                    let path = path.clone();
                    let view = view.clone();
                    list = list.child(
                        row()
                            .id(("model-item", i))
                            .flex_shrink_0()
                            .cursor_pointer()
                            .rounded_md()
                            .px_2()
                            .py_2()
                            .bg(rgb(if selected { TINT } else { WHITE }))
                            .hover(|s| s.bg(rgb(if selected { TINT } else { PAPER })))
                            .child(
                                col()
                                    .flex_1()
                                    .gap_1()
                                    .child(
                                        strong()
                                            .truncate()
                                            .text_size(px(14.))
                                            .text_color(rgb(if selected { JADE } else { INK }))
                                            .child(label.clone()),
                                    )
                                    .child(note().truncate().child(
                                        path.parent().unwrap_or(&path).display().to_string(),
                                    )),
                            )
                            .when(selected, |el| el.child(badge("当前", true)))
                            .on_click(cx.listener(move |state, _, w, cx| {
                                state.dismiss(w, cx);
                                if !selected {
                                    let _ = view.update(cx, |this, cx| {
                                        if this.idle() {
                                            this.activate(None, Some(&path), w, cx);
                                        }
                                    });
                                }
                            })),
                    );
                }
                let view = view.clone();
                col()
                    .w(px(320.))
                    .gap_2()
                    .p_1()
                    .child(note().pl_2().child("选择本地模型"))
                    .child(list.overflow_y_scrollbar())
                    .child(
                        row().pt_2().border_t_1().border_color(rgb(LINE)).child(
                            button("manage", true)
                                .ghost()
                                .small()
                                .label("管理模型与下载…")
                                .on_click(cx.listener(move |state, _, w, cx| {
                                    state.dismiss(w, cx);
                                    let _ =
                                        view.update(cx, |this, cx| this.navigate(Page::Models, cx));
                                })),
                        ),
                    )
            })
    }
    fn composer(&self, cx: &mut Context<Self>) -> Div {
        let images = &self.sessions.current().images;
        let mut frame = card()
            .border_color(rgb(0xb9c8d4))
            .rounded_lg()
            .gap_2()
            .px_3()
            .pt_3()
            .pb_2();
        if !images.is_empty() {
            let mut strip = row().flex_wrap();
            for (i, image) in images.iter().enumerate() {
                strip = strip.child(photo(image, i, true)).child(
                    button(("remove", i), true)
                        .small()
                        .ghost()
                        .label("×")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.sessions.current_mut().images.remove(i);
                            this.persist(cx);
                        })),
                );
            }
            frame = frame.child(strip);
            if self.runtime.is_some() && !self.vision() {
                frame = frame.child(
                    row()
                        .child(
                            note()
                                .flex_1()
                                .child("当前服务不支持图片，切换后将保留草稿。"),
                        )
                        .child(self.vision_action(cx)),
                );
            }
        } else if self.runtime.is_some()
            && !self.vision()
            && self
                .sessions
                .current()
                .messages
                .iter()
                .any(|m| !m.images.is_empty())
        {
            frame = frame.child(note().child("纯文本模式：历史图片保留在本地，不会传给模型。"));
        }
        let weak = cx.weak_entity();
        let ready = self.idle()
            && self.runtime.is_some()
            && (images.is_empty() || self.vision())
            && (!images.is_empty() || !self.input.read(cx).value().trim().is_empty());
        frame
            .child(
                Textarea::new(&self.input)
                    .appearance(false)
                    .w_full()
                    .on_paste(move |clip, _, cx| {
                        if clip
                            .entries()
                            .iter()
                            .any(|e| matches!(e, ClipboardEntry::Image(_)))
                        {
                            return weak.update(cx, |this, cx| this.attach(None, cx)).is_ok();
                        }
                        false
                    }),
            )
            .child(
                row()
                    .gap_1()
                    .child(
                        button("attach", self.idle())
                            .ghost()
                            .small()
                            .icon(Glyph::Plus)
                            .tooltip("添加图片 · 也可直接拖入文件")
                            .on_click(cx.listener(|this, _, window, cx| {
                                let dialog = rfd::AsyncFileDialog::new()
                                    .set_parent(window)
                                    .add_filter("图片", &["png", "jpg", "jpeg", "webp"]);
                                this.busy = Some("正在选择图片");
                                cx.notify();
                                cx.spawn(async move |view, cx| {
                                    let files = dialog.pick_files().await;
                                    let _ = view.update(cx, |this, cx| {
                                        this.busy = None;
                                        if let Some(files) = files {
                                            let paths = files
                                                .into_iter()
                                                .map(|f| f.path().to_owned())
                                                .collect();
                                            this.attach(Some(paths), cx);
                                        }
                                        cx.notify();
                                    });
                                })
                                .detach();
                            })),
                    )
                    .child(
                        button("paste", self.idle())
                            .ghost()
                            .small()
                            .label("粘贴")
                            .tooltip("粘贴图片 · Ctrl+V")
                            .on_click(cx.listener(|this, _, _, cx| this.attach(None, cx))),
                    )
                    .child(div().w(px(1.)).h_4().mx_1().bg(rgb(LINE)))
                    .child(self.model_picker(cx))
                    .child(div().flex_1())
                    .when(self.away(), |el| {
                        el.child(
                            button("bottom", true)
                                .ghost()
                                .small()
                                .icon(Glyph::ArrowDown)
                                .tooltip("回到最新")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.scroll.scroll_to_bottom();
                                    cx.notify();
                                })),
                        )
                    })
                    .child(if self.stop.is_some() {
                        button("stop", !self.stopping)
                            .danger()
                            .label(if self.stopping {
                                "停止中…"
                            } else {
                                "■ 停止"
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(stop) = &this.stop
                                    && stop.close()
                                {
                                    this.stopping = true;
                                    this.busy = Some("正在停止生成");
                                    cx.notify();
                                }
                            }))
                    } else {
                        button("send", ready)
                            .primary()
                            .tooltip("发送 · Enter，换行 · Shift+Enter")
                            .icon(Glyph::ArrowUp)
                            .on_click(cx.listener(|this, _, w, cx| this.send(w, cx)))
                    }),
            )
    }
    pub(super) fn chat(&self, cx: &mut Context<Self>) -> Div {
        let session = self.sessions.current();
        let mut list = col()
            .id("messages")
            .flex_1()
            .min_h_0()
            .pr_3()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
            .gap_3()
            .py_4();
        if session.messages.is_empty() {
            let mut suggestions = row().justify_center().flex_wrap();
            for (label, prompt) in [
                ("本机操作", "列出桌面文件"),
                ("联网搜索", "查找 PowerShell 7 安装指南"),
                ("日常问答", "如何整理下载目录？"),
            ] {
                suggestions = suggestions.child(button(label, true).label(label).on_click(
                    cx.listener(move |this, _, w, cx| {
                        this.input
                            .update(cx, |input, cx| input.set_value(prompt, w, cx));
                    }),
                ));
            }
            list = list.child(
                col()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_4()
                    .child(img(self.logo.clone()).size_12())
                    .child(strong().text_2xl().child("今天想聊点什么？"))
                    .child(note().child("按需联网搜索 · PowerShell 命令由你逐次确认"))
                    .child(suggestions),
            );
        }
        for (i, m) in session.messages.iter().enumerate() {
            list = list.child(
                div()
                    .id(("message", i))
                    .flex_shrink_0()
                    .child(self.message(i, m, cx)),
            );
        }
        let footer = if let Some(command) = &self.pending {
            card()
                .border_color(rgb(0xe9c996))
                .child(strong().child("确认执行这条 PowerShell 命令？"))
                .child(
                    div()
                        .id("command")
                        .max_h(px(126.))
                        .overflow_y_scrollbar()
                        .child(command.text().to_owned()),
                )
                .child(
                    row()
                        .justify_end()
                        .child(
                            button("reject", true)
                                .label("拒绝")
                                .on_click(cx.listener(|this, _, _, cx| this.reject(cx))),
                        )
                        .child(
                            button("approve", true)
                                .primary()
                                .label("允许执行一次")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(cmd) = this.pending.take() {
                                        this.sessions
                                            .current_mut()
                                            .messages
                                            .push(Message::new("执行结果", ""));
                                        this.persist(cx);
                                        this.start(Job::Run(cmd), "PowerShell 正在执行", cx);
                                    }
                                })),
                        ),
                )
        } else {
            self.composer(cx)
        };
        col()
            .flex_1()
            .min_h_0()
            .on_drop(cx.listener(|this, files: &ExternalPaths, _, cx| {
                this.attach(Some(files.paths().to_vec()), cx)
            }))
            .child(
                row()
                    .flex_shrink_0()
                    .h(px(48.))
                    .px_5()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(
                        strong()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(session.name().to_owned()),
                    )
                    .when(self.turn, |el| {
                        el.when_some(self.busy, |el, status| {
                            el.child(note().child(format!("{status}…")))
                        })
                    })
                    .when(self.runtime.is_some(), |el| {
                        el.child(badge(
                            if self.vision() { "图文" } else { "文本" },
                            self.vision(),
                        ))
                    })
                    .child(
                        button("clear", self.idle())
                            .ghost()
                            .small()
                            .label("清空对话")
                            .tooltip("清空对话")
                            .on_click(
                                cx.listener(|this, _, w, cx| this.remove_session(None, w, cx)),
                            ),
                    ),
            )
            .child(
                col()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .max_w(px(846.))
                    .mx_auto()
                    .px_6()
                    .pb_5()
                    .gap_2()
                    .child(
                        col()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .child(list)
                            .vertical_scrollbar(&self.scroll),
                    )
                    .child(footer),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::web_link;
    #[test]
    fn markdown_only_opens_web_pages() {
        assert!(web_link("https://example.org/page"));
        for link in [
            "file:///C:/private",
            "javascript:alert(1)",
            "data:text/plain,test",
            "relative",
        ] {
            assert!(!web_link(link));
        }
    }
}
