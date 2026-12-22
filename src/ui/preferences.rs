use super::*;
use crate::hub::{Network, ProxyMode, Route};
use anyhow::{Context as _, Result};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};

struct Parameter {
    input: Entity<InputState>,
    slider: Entity<SliderState>,
}
impl Parameter {
    fn new(
        value: f32,
        min: f32,
        max: f32,
        step: f32,
        w: &mut Window,
        cx: &mut Context<Studio>,
    ) -> Self {
        let input = field(&value.to_string(), "", w, cx);
        let slider = cx.new(|_| {
            SliderState::new()
                .min(min)
                .max(max)
                .step(step)
                .default_value(value)
        });
        let text = input.downgrade();
        cx.subscribe_in(&slider, w, move |_, _, event: &SliderEvent, window, cx| {
            if let SliderEvent::Change(v) = event {
                let value = if step < 1. {
                    format!("{:.2}", v.start())
                } else {
                    format!("{:.0}", v.start())
                };
                let _ = text.update(cx, |f, cx| f.set_value(value, window, cx));
            }
        })
        .detach();
        let track = slider.downgrade();
        cx.subscribe_in(
            &input,
            w,
            move |_, field, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change)
                    && let Ok(v) = field.read(cx).value().trim().parse::<f32>()
                    && (min..=max).contains(&v)
                {
                    let _ = track.update(cx, |s, cx| s.set_value(v, window, cx));
                }
            },
        )
        .detach();
        Self { input, slider }
    }
    fn row(&self, label: &'static str) -> Div {
        row()
            .gap_4()
            .child(note().w(px(88.)).child(label))
            .child(
                div()
                    .flex_1()
                    .child(Slider::new(&self.slider).accessibility_label(label)),
            )
            .child(div().w(px(90.)).child(Input::new(&self.input)))
    }
}

pub(super) struct Fields {
    model_id: Model,
    model_dirs: std::collections::BTreeMap<Model, String>,
    backend: Backend,
    path: Entity<InputState>,
    directory: Entity<InputState>,
    download: Entity<InputState>,
    mirrors: Entity<InputState>,
    route: Route,
    proxy_mode: ProxyMode,
    search: Entity<InputState>,
    temperature: Parameter,
    top_p: Parameter,
    limit: Parameter,
    context: Parameter,
    threads: Parameter,
    layers: Parameter,
}

impl Fields {
    pub(super) fn switched(
        &mut self,
        previous: &Settings,
        next: &Settings,
        w: &mut Window,
        cx: &mut Context<Studio>,
    ) {
        self.model_id = next.model_id;
        if self.path.read(cx).value().as_ref() == previous.model_path {
            self.path.update(cx, |input, cx| {
                input.set_value(next.model_path.clone(), w, cx)
            });
        }
    }
    pub(super) fn new(s: &Settings, w: &mut Window, cx: &mut Context<Studio>) -> Self {
        let directory = field(&s.model_dir, "默认目录 · 自动复用已安装权重", w, cx);
        cx.subscribe(&directory, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                this.scan(cx);
            }
            cx.notify();
        })
        .detach();
        Self {
            model_id: s.model_id,
            model_dirs: s.model_dirs.clone(),
            backend: s.backend,
            path: field(&s.model_path, "选择或填写已有 GGUF 的完整路径", w, cx),
            directory,
            download: field(&s.download_proxy, "留空直连", w, cx),
            mirrors: field(
                &s.network.mirrors.join("; "),
                "https://…  多个地址用分号分隔",
                w,
                cx,
            ),
            route: s.network.route,
            proxy_mode: s.network.proxy_mode,
            search: field(&s.proxy, "留空直连", w, cx),
            temperature: Parameter::new(s.temperature, 0., 2., 0.01, w, cx),
            top_p: Parameter::new(s.top_p, 0.01, 1., 0.01, w, cx),
            limit: Parameter::new(s.max_tokens as f32, 64., 65536., 1., w, cx),
            context: Parameter::new(s.context as f32, 4096., 1048576., 1024., w, cx),
            threads: Parameter::new(
                s.threads as f32,
                1.,
                Settings::thread_limit() as f32,
                1.,
                w,
                cx,
            ),
            layers: Parameter::new(s.gpu_layers as f32, 0., 999., 1., w, cx),
        }
    }
    pub(super) fn directories(&self, saved: &Settings, cx: &App) -> Settings {
        let mut s = saved.clone();
        s.model_dir = self
            .directory
            .read(cx)
            .value()
            .trim()
            .trim_matches('"')
            .to_owned();
        s.model_dirs.clone_from(&self.model_dirs);
        s
    }
    fn read(&self, cx: &App) -> Result<Settings> {
        let value = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        let mut s = Settings {
            network: Network {
                route: self.route,
                proxy_mode: self.proxy_mode,
                mirrors: value(&self.mirrors)
                    .split([';', '；'])
                    .map(|v| v.trim().trim_end_matches('/'))
                    .filter(|v| !v.is_empty())
                    .map(String::from)
                    .collect(),
            },
            model_id: self.model_id,
            backend: self.backend,
            model_path: value(&self.path),
            model_dir: value(&self.directory),
            model_dirs: self.model_dirs.clone(),
            download_proxy: value(&self.download),
            proxy: value(&self.search),
            temperature: value(&self.temperature.input)
                .parse()
                .context("温度必须是数字")?,
            top_p: value(&self.top_p.input)
                .parse()
                .context("Top P 必须是数字")?,
            max_tokens: value(&self.limit.input)
                .parse()
                .context("回复上限必须是整数")?,
            context: value(&self.context.input)
                .parse()
                .context("上下文长度必须是整数")?,
            threads: value(&self.threads.input)
                .parse()
                .context("线程数必须是整数")?,
            gpu_layers: value(&self.layers.input)
                .parse()
                .context("GPU 层数必须是整数")?,
        };
        s.trim_fields();
        s.validate()?;
        Ok(s)
    }
}

fn entry(title: &'static str, input: &Entity<InputState>) -> Div {
    row().child(note().w(px(96.)).child(title)).child(
        div()
            .flex_1()
            .min_w_0()
            .child(Input::new(input).cleanable(true)),
    )
}

pub(super) fn browse_path(
    input: &Entity<InputState>,
    directory: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let input = input.downgrade();
    let dialog = rfd::AsyncFileDialog::new().set_parent(window);
    window
        .spawn(cx, async move |cx| {
            let selected = if directory {
                dialog.pick_folder().await
            } else {
                dialog.add_filter("模型权重", &["gguf"]).pick_file().await
            };
            if let Some(file) = selected {
                let _ = input.update_in(cx, |field, window, cx| {
                    field.set_value(file.path().display().to_string(), window, cx);
                });
            }
        })
        .detach();
}

fn path_line(label: &'static str, path: String, cx: &Context<Studio>) -> Div {
    let full = path.clone();
    row()
        .child(note().w(px(96.)).child(label))
        .child(
            note()
                .id(SharedString::from(format!("path-{label}")))
                .min_w_0()
                .flex_1()
                .truncate()
                .cursor_pointer()
                .text_color(rgb(INK))
                .child(path.clone())
                .on_click(move |_, window, cx| {
                    let full = full.clone();
                    window.open_dialog(cx, move |dialog, _, _| {
                        dialog
                            .title(dialog_title(CUBE, label, JADE))
                            .width(px(500.))
                            .child(dialog_path(full.clone()))
                    });
                }),
        )
        .child(
            button(label, true)
                .small()
                .ghost()
                .label("复制")
                .on_click(cx.listener(move |this, _, _, cx| this.copy(path.clone(), cx))),
        )
}

impl Studio {
    fn config(&mut self, cx: &mut Context<Self>) -> Option<Settings> {
        match self.fields.read(cx) {
            Ok(s) => Some(s),
            Err(e) => {
                self.error = Some(format!("请检查设置：{e:#}"));
                cx.notify();
                None
            }
        }
    }
    fn confirm_job(
        &self,
        title: &'static str,
        (detail, path): (String, Option<String>),
        label: &'static str,
        job: impl Fn() -> Job + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let weak = cx.weak_entity();
        let job = std::rc::Rc::new(job);
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let weak = weak.clone();
            let job = job.clone();
            dialog
                .confirm()
                .width(px(480.))
                .title(dialog_title(CUBE, title, JADE))
                .description(
                    col()
                        .gap_3()
                        .pb_2()
                        .when_some(path.clone(), |el, p| el.child(dialog_path(p)))
                        .child(note().line_height(px(21.)).child(detail.clone())),
                )
                .button_props(buttons(label))
                .on_ok(move |_, _, cx| {
                    weak.update(cx, |this, cx| {
                        if !this.idle() {
                            return false;
                        }
                        this.start(job(), "正在准备模型", cx);
                        true
                    })
                    .unwrap_or(false)
                })
        });
    }
    pub(super) fn activate(
        &mut self,
        id: Option<Model>,
        local: Option<&Path>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut s = if self.page == Page::Chat {
            self.saved.clone()
        } else if let Some(s) = self.config(cx) {
            s
        } else {
            return;
        };
        if let Some(id) = id {
            s.model_id = id;
            s.model_path.clear();
        } else if let Some(path) = local {
            s.model_path = path.display().to_string();
            if self.hub.library.find(path).is_none()
                && let Some(id) = Model::ALL.into_iter().find(|id| {
                    path.file_name()
                        .is_some_and(|name| name.eq_ignore_ascii_case(id.weight().file))
                        && s.preset_path(*id).is_ok_and(|p| p == path)
                })
            {
                s.model_id = id;
                s.model_path.clear();
            }
        } else if s.model_path.is_empty() {
            self.error = Some("请先选择本地 GGUF 文件。".into());
            cx.notify();
            return;
        }
        let result = if s.model_path.is_empty() {
            s.model()
        } else {
            s.check_model()
        };
        let path = match result {
            Ok(path) => path,
            Err(e) => {
                self.error = Some(format!("{e:#}"));
                cx.notify();
                return;
            }
        };
        let missing = !path.exists();
        let install = self.setup;
        let mut detail = if missing {
            format!(
                "将下载并校验 {}。\n{}",
                s.model_id.description(),
                crate::hub::precision(s.model_id.weight().file)
                    .as_deref()
                    .unwrap_or(crate::hub::QUANT_GUIDE)
            )
        } else {
            "将加载本地权重。".into()
        };
        if !install {
            detail.push_str("\n将重启模型服务并分配新端口，中断其他客户端请求。会话和草稿会保留。");
        }
        detail.push_str(if self.page == Page::Chat {
            "\n使用已保存的设置，成功后记住模型选择。"
        } else {
            "\n成功后保存当前设置。"
        });
        self.confirm_job(
            if install {
                "准备本地模型"
            } else {
                "切换本地模型"
            },
            (detail, Some(path.display().to_string())),
            if missing {
                "下载并启动"
            } else {
                "确认启动"
            },
            move || {
                if install {
                    Job::Install(s.clone())
                } else {
                    Job::Switch(s.clone())
                }
            },
            window,
            cx,
        );
    }
    fn projector(&self) -> Result<Option<(PathBuf, &'static crate::settings::Weight)>> {
        let Some(info) = &self.runtime else {
            return Ok(None);
        };
        if self.hub.library.overrides_vision(Path::new(&info.model)) {
            return Ok(None);
        }
        let mut s = self.saved.clone();
        s.model_path.clone_from(&info.model);
        s.vision_component()
    }
    pub(super) fn vision_action(&self, cx: &mut Context<Self>) -> Button {
        let supported = !matches!(self.projector(), Ok(None));
        button("vision", self.idle())
            .small()
            .label(if supported {
                "启用图片理解"
            } else {
                "切换模型"
            })
            .on_click(cx.listener(|this, _, window, cx| match this.projector() {
                Ok(Some((path, weight))) => {
                    let action = if path.exists() {
                        "校验并加载本地组件".to_owned()
                    } else {
                        format!(
                            "下载并校验 {}（约 {} MB）\n{}",
                            weight.label,
                            weight.size / 1_000_000,
                            crate::hub::precision(weight.file).unwrap_or_default()
                        )
                    };
                    this.confirm_job(
                        "启用图片理解",
                        (
                            format!(
                                "{action}。\n将使用已保存的下载代理，重启模型服务并分配新端口。"
                            ),
                            Some(path.display().to_string()),
                        ),
                        "确认并重启",
                        || Job::EnableVision,
                        window,
                        cx,
                    );
                }
                Ok(None) => this.navigate(Page::Models, cx),
                Err(e) => {
                    this.error = Some(format!("{e:#}"));
                    cx.notify();
                }
            }))
    }
    fn edit_directory(&self, id: Model, w: &mut Window, cx: &mut Context<Self>) {
        let current = self
            .fields
            .model_dirs
            .get(&id)
            .map(String::as_str)
            .unwrap_or_default();
        let input = field(current, "留空继承通用目录", w, cx);
        let general = self
            .fields
            .directories(&self.saved, cx)
            .general_dir()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|e| format!("{e:#}"));
        let weak = cx.weak_entity();
        w.open_alert_dialog(cx, move |dialog, _, _| {
            let weak = weak.clone();
            let input = input.clone();
            let browse = input.clone();
            let reset = input.clone();
            dialog
                .confirm()
                .width(px(500.))
                .title(dialog_title(CUBE, "模型目录", JADE))
                .description(
                    col()
                        .gap_3()
                        .pb_2()
                        .child(strong().text_color(rgb(INK)).child(id.weight().label))
                        .child(
                            row()
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .child(Input::new(&input).cleanable(true)),
                                )
                                .child(button("pick-dir", true).label("浏览").on_click(
                                    move |_, w, cx| {
                                        browse_path(&browse, true, w, cx);
                                    },
                                )),
                        )
                        .child(
                            col()
                                .gap_1()
                                .p_3()
                                .rounded_lg()
                                .bg(rgb(PAPER))
                                .child(
                                    row()
                                        .justify_between()
                                        .child(note().child("通用目录"))
                                        .child(
                                            button("inherit", true)
                                                .small()
                                                .ghost()
                                                .label("恢复继承")
                                                .on_click(move |_, w, cx| {
                                                    reset.update(cx, |f, cx| f.set_value("", w, cx))
                                                }),
                                        ),
                                )
                                .child(note().child(general.clone())),
                        )
                        .child(note().child("仅修改该模型的查找和下载位置，不移动已有文件。")),
                )
                .button_props(buttons("保存目录"))
                .on_ok(move |_, _, cx| {
                    let value = input.read(cx).value().trim().trim_matches('"').to_owned();
                    weak.update(cx, |this, cx| {
                        if !this.idle() {
                            return false;
                        }
                        if value.is_empty() {
                            this.fields.model_dirs.remove(&id);
                        } else {
                            this.fields.model_dirs.insert(id, value);
                        }
                        this.save_directories(cx);
                        true
                    })
                    .unwrap_or(false)
                })
        });
    }
    fn save_directories(&mut self, cx: &mut Context<Self>) {
        let s = self.fields.directories(&self.saved, cx);
        self.start(Job::SaveDirectories(s), "正在保存模型目录", cx);
    }
    fn location(&self, cx: &mut Context<Self>) -> Div {
        card()
            .child(
                row()
                    .justify_between()
                    .child(strong().child("模型位置"))
                    .child(
                        button("save-directory", self.idle())
                            .small()
                            .label("保存目录")
                            .on_click(cx.listener(|this, _, _, cx| this.save_directories(cx))),
                    ),
            )
            .child(note().child("自动扫描通用目录及其子目录。单独设置的模型目录优先。"))
            .child(
                row()
                    .child(entry("通用目录", &self.fields.directory).flex_1().min_w_0())
                    .child(button("folder", true).label("浏览").on_click(cx.listener(
                        |_, _, w, cx| {
                            let dialog = rfd::AsyncFileDialog::new().set_parent(w);
                            cx.spawn_in(w, async move |view, cx| {
                                if let Some(folder) = dialog.pick_folder().await {
                                    let _ = view.update_in(cx, |this, w, cx| {
                                        this.fields.directory.update(cx, |f, cx| {
                                            f.set_value(folder.path().display().to_string(), w, cx)
                                        });
                                        this.scan(cx);
                                        cx.notify();
                                    });
                                }
                            })
                            .detach();
                        },
                    ))),
            )
            .child(
                row()
                    .child(entry("本地文件", &self.fields.path).flex_1().min_w_0())
                    .child(button("browse", true).label("浏览").on_click(cx.listener(
                        |this, _, w, cx| {
                            browse_path(&this.fields.path, false, w, cx);
                        },
                    ))),
            )
            .child(
                row()
                    .justify_between()
                    .child(
                        note()
                            .flex_1()
                            .child("选择上方内置模型时不使用本地文件栏。"),
                    )
                    .child(
                        button("local", self.idle()).label("使用本地文件").on_click(
                            cx.listener(|this, _, w, cx| this.activate(None, None, w, cx)),
                        ),
                    ),
            )
    }
    pub(super) fn models(&self, cx: &mut Context<Self>) -> Div {
        let mut content = col()
            .w_full()
            .max_w(px(862.))
            .mx_auto()
            .p_6()
            .gap_3()
            .child(strong().text_2xl().child(if self.setup {
                "准备本地模型"
            } else {
                "模型管理"
            }))
            .child(self.catalog_tabs(cx))
            .child(note().child("内置模型仅作推荐。搜索其他规模或量化版本，请打开「发现模型」。"))
            .child(
                row()
                    .py_1()
                    .child(
                        button("all", true)
                            .label("全部模型")
                            .selected(!self.local_only)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.local_only = false;
                                cx.notify();
                            })),
                    )
                    .child(
                        button("installed", true)
                            .label("已安装")
                            .selected(self.local_only)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.local_only = true;
                                this.scan(cx);
                                cx.notify();
                            })),
                    )
                    .child(div().flex_1())
                    .when(!self.hub.library.hidden.is_empty(), |el| {
                        el.child(
                            button("restore-hidden", self.idle())
                                .small()
                                .label(format!("恢复隐藏 ({})", self.hub.library.hidden.len()))
                                .on_click(cx.listener(|this, _, _, cx| this.restore_hidden(cx))),
                        )
                    })
                    .child(
                        button("refresh", true)
                            .ghost()
                            .label("刷新")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.scan(cx);
                                cx.notify();
                            })),
                    ),
            );
        let mut selected = self.fields.directories(&self.saved, cx);
        selected.model_path.clear();
        let mut entries = vec![];
        for id in Model::ALL {
            match selected.resolve_preset(id, Some(&self.installed)) {
                Ok(path) => entries.push((Some(id), path)),
                Err(e) => {
                    content = content.child(note().text_color(rgb(RED)).child(format!("{e:#}")));
                    break;
                }
            }
        }
        for path in &self.installed {
            if !entries
                .iter()
                .any(|(_, p)| p.as_os_str().eq_ignore_ascii_case(path.as_os_str()))
            {
                entries.push((None, path.clone()));
            }
        }
        let mut count = 0;
        for (i, (id, path)) in entries.into_iter().enumerate() {
            if self.hub.library.hidden(&path) {
                continue;
            }
            let available = path.is_file() && !path.with_extension("gguf.aria2").exists();
            if self.local_only && !available {
                continue;
            }
            count += 1;
            let active = self.runtime.as_ref().is_some_and(|r| {
                Path::new(&r.model)
                    .as_os_str()
                    .eq_ignore_ascii_case(path.as_os_str())
            });
            let name = self
                .hub
                .library
                .profile(&path)
                .map(|p| p.name.clone())
                .filter(|s| !s.is_empty())
                .or_else(|| id.map(|id| id.weight().label.to_owned()))
                .unwrap_or_else(|| stem(&path));
            let details = if available {
                path.display().to_string()
            } else if let Some(id) = id {
                format!(
                    "{:.2} GB · {}",
                    id.weight().size as f64 / 1e9,
                    path.display()
                )
            } else {
                "文件不可用".into()
            };
            let mut target = selected.clone();
            target.model_path = path.display().to_string();
            let vision = if self.hub.library.overrides_vision(&path) {
                self.hub.library.projector(&path).is_some()
            } else {
                target.vision_component().is_ok_and(|p| p.is_some())
            };
            let edit = path.clone();
            let remove = path.clone();
            let action = if active {
                "对话"
            } else if !available {
                "下载"
            } else if self.setup {
                "启动"
            } else {
                "选择"
            };
            content = content.child(
                row()
                    .id(("model", i))
                    .flex_shrink_0()
                    .gap_2()
                    .p_3()
                    .rounded_xl()
                    .border_1()
                    .border_color(rgb(if active { 0x78bbaa } else { LINE }))
                    .bg(rgb(if active { 0xf5fcf9 } else { WHITE }))
                    .child(
                        row()
                            .justify_center()
                            .size_10()
                            .flex_shrink_0()
                            .rounded_lg()
                            .bg(rgb(if active { TINT } else { PAPER }))
                            .child(symbol(CUBE, JADE)),
                    )
                    .child(
                        col()
                            .flex_1()
                            .gap_1()
                            .child(strong().truncate().child(name))
                            .child(note().truncate().child(details))
                            .when(available, |el| {
                                el.child(
                                    row()
                                        .flex_wrap()
                                        .child(
                                            button(("profile", i), self.idle())
                                                .small()
                                                .ghost()
                                                .label("配置")
                                                .tooltip("模型配置 · 视觉组件")
                                                .on_click(cx.listener(move |this, _, w, cx| {
                                                    this.edit_profile(edit.clone(), w, cx)
                                                })),
                                        )
                                        .child(
                                            button(("remove-model", i), self.idle() && !active)
                                                .small()
                                                .ghost()
                                                .label("移除…")
                                                .tooltip(if active {
                                                    "请先切换模型"
                                                } else {
                                                    "删除应用下载的模型，外部文件仅隐藏"
                                                })
                                                .on_click(cx.listener(move |this, _, w, cx| {
                                                    this.remove_model(&remove, w, cx)
                                                })),
                                        ),
                                )
                            }),
                    )
                    .child(badge(
                        if active && self.vision() {
                            "图文已启用"
                        } else if vision {
                            "图文候选"
                        } else {
                            "文本"
                        },
                        vision,
                    ))
                    .when_some(id, |el, id| {
                        el.child(
                            button(("directory", i), self.idle())
                                .ghost()
                                .small()
                                .label(if self.fields.model_dirs.contains_key(&id) {
                                    "独立目录"
                                } else {
                                    "通用目录"
                                })
                                .tooltip(path.display().to_string())
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.edit_directory(id, w, cx)
                                })),
                        )
                    })
                    .child(
                        button(("choose", i), self.idle() && (available || id.is_some()))
                            .w(px(78.))
                            .label(action)
                            .on_click(cx.listener(move |this, _, w, cx| {
                                if active {
                                    this.navigate(Page::Chat, cx);
                                } else {
                                    this.activate(id, Some(&path), w, cx);
                                }
                            })),
                    ),
            );
        }
        if count == 0 {
            content = content.child(note().child("尚未发现本地模型。"));
        }
        if !self.vision() && !matches!(self.projector(), Ok(None)) {
            content = content.child(
                row()
                    .child(note().flex_1().child("当前模型尚未启用图片理解。"))
                    .child(self.vision_action(cx)),
            );
        }
        col().flex_1().min_h_0().child(
            div()
                .id("library")
                .size_full()
                .overflow_y_scrollbar()
                .child(content.child(self.location(cx))),
        )
    }
    fn runtime_card(&self, cx: &Context<Self>) -> Div {
        let mut panel = card().child(strong().child("当前运行"));
        if let Some(info) = &self.runtime {
            let mut tags = vec![
                if info.vision {
                    "图文".into()
                } else {
                    "文本".into()
                },
                format!("上下文 {}", info.context),
            ];
            tags.extend(info.device.clone());
            tags.extend(info.quantization.clone());
            if let Some(n) = info.threads {
                tags.push(format!("{n} 线程"));
            }
            if let Some(n) = info.gpu_layers {
                tags.push(format!("GPU 层数 {n}"));
            }
            panel = panel
                .child(note().text_color(rgb(JADE)).child(tags.join("  ·  ")))
                .child(path_line(
                    "服务地址",
                    format!("http://127.0.0.1:{}", info.port),
                    cx,
                ))
                .child(path_line("模型权重", info.model.clone(), cx))
                .child(path_line("运行引擎", info.engine.clone(), cx));
            if let Some(path) = &info.projector {
                panel = panel.child(path_line("视觉组件", path.clone(), cx));
            }
        } else {
            panel = panel.child(note().child("没有连接到本地服务。"));
        }
        for (label, path) in [
            (
                "下次启动模型",
                if self.saved.model_path.is_empty() {
                    self.saved
                        .resolve_preset(self.saved.model_id, Some(&self.installed))
                } else {
                    self.saved.model()
                },
            ),
            ("下次启动引擎", crate::install::engine(self.saved.backend)),
            ("PowerShell", crate::install::powershell()),
            ("配置文件", Settings::path()),
        ] {
            panel = match path {
                Ok(path) => panel.child(path_line(label, path.display().to_string(), cx)),
                Err(e) => panel.child(note().text_color(rgb(RED)).child(format!("{e:#}"))),
            };
        }
        panel.child(note().child("点击路径查看全文，或直接复制完整路径。"))
    }
    pub(super) fn preferences(&self, cx: &mut Context<Self>) -> Div {
        let f = &self.fields;
        #[cfg(target_arch = "aarch64")]
        let gpu = Backend::OpenCL;
        #[cfg(target_arch = "x86_64")]
        let gpu = Backend::Vulkan;
        let mut backend = row().child(note().w(px(96.)).child("推理后端"));
        for b in [Backend::Cpu, gpu] {
            backend = backend.child(
                button(b.device(), true)
                    .selected(b == f.backend)
                    .label(if b == Backend::Cpu { "CPU" } else { b.device() })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.fields.backend = b;
                        cx.notify();
                    })),
            );
        }
        let mut tabs = row();
        for (section, title) in [
            (Section::Runtime, "运行信息"),
            (Section::Inference, "推理与引擎"),
            (Section::Network, "网络与镜像"),
        ] {
            tabs = tabs.child(
                button(title, true)
                    .label(title)
                    .selected(section == self.section)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.section = section;
                        cx.notify();
                    })),
            );
        }
        let body = col()
            .w_full()
            .max_w(px(862.))
            .mx_auto()
            .p_6()
            .gap_4()
            .child(strong().text_2xl().child("设置"))
            .child(tabs)
            .when(self.section == Section::Runtime, |el| {
                el.child(self.runtime_card(cx))
            })
            .when(self.section == Section::Inference, |el| {
                el.child(
                    card()
                        .child(strong().child("推理参数"))
                        .child(note().child("保存后用于下一条消息。"))
                        .child(f.temperature.row("温度"))
                        .child(f.top_p.row("Top P"))
                        .child(f.limit.row("回复上限")),
                )
                .child(
                    card()
                        .child(strong().child("引擎启动参数"))
                        .child(note().child("重启后生效 · GPU 层数 99 表示尽量全部卸载。"))
                        .child(backend)
                        .child(f.context.row("上下文"))
                        .child(f.threads.row("CPU 线程"))
                        .when(f.backend != Backend::Cpu, |el| {
                            el.child(f.layers.row("GPU 层数"))
                        }),
                )
            })
            .when(self.section == Section::Network, |el| {
                el.child(
                    card()
                        .child(strong().child("网络代理"))
                        .child(note().child("留空直连，不读取系统代理。支持 HTTP(S)。"))
                        .child(entry("网页搜索", &f.search))
                        .child(entry("模型代理", &f.download))
                        .child(note().child("策略只影响模型仓库。仅元数据：搜索和清单走代理，文件直连。自动模式允许直连和代理。"))
                        .child(row().flex_wrap().children([(ProxyMode::Direct,"全部直连"),(ProxyMode::Metadata,"仅元数据"),(ProxyMode::All,"全部使用代理"),(ProxyMode::Auto,"自动尝试")].map(|(mode,label)|button(label,true).small().label(label).selected(f.proxy_mode==mode).on_click(cx.listener(move|this,_,_,cx|{this.fields.proxy_mode=mode;cx.notify();}))))),
                )
                .child(card().child(strong().child("Hugging Face 镜像"))
                    .child(note().child("自动：官方、HF-Mirror 和自定义镜像。仅镜像：不访问官方 API。ModelScope 使用独立站点。"))
                    .child(row().flex_wrap().children([(Route::Auto,"自动选择"),(Route::Official,"仅官方"),(Route::Mirrors,"仅镜像"),(Route::Custom,"仅自定义")].map(|(route,label)|button(label,true).small().label(label).selected(f.route==route).on_click(cx.listener(move|this,_,_,cx|{this.fields.route=route;cx.notify();})))))
                    .child(entry("自定义镜像",&f.mirrors))
                    .child(row().child(button("test-routes",!self.hub.testing).label(if self.hub.testing{"测试中…"}else{"测试全部线路"}).on_click(cx.listener(|this,_,_,cx|{if let Some(s)=this.config(cx){this.test_routes(s,cx);}})))
                        .child(note().flex_1().child("检测搜索、清单和下载，每条下载线路读取 512 KiB。")))
                    .when_some(self.hub.test_result.clone(),|el,msg|el.child(note().child(msg))))
            });
        let idle = self.idle();
        col()
            .flex_1()
            .min_h_0()
            .bg(rgb(PAPER))
            .child(
                div()
                    .id(("settings", self.section as usize))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .id(("settings-scroll", self.section as usize))
                    .child(body),
            )
            .child(
                row()
                    .flex_wrap()
                    .flex_shrink_0()
                    .px_4()
                    .py_3()
                    .bg(rgb(WHITE))
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .child(
                        button("reset", idle)
                            .ghost()
                            .label("恢复默认")
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.fields = Fields::new(&Settings::default(), w, cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        button("undo", idle)
                            .ghost()
                            .label("撤销修改")
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.fields = Fields::new(&this.saved, w, cx);
                                cx.notify();
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        button("restart", idle && !self.setup)
                            .label("重启模型")
                            .on_click(cx.listener(|this, _, w, cx| {
                                if let Some(s) = this.config(cx) {
                                    if s != this.saved {
                                        this.error = Some("请先保存设置或撤销修改。".into());
                                        cx.notify();
                                        return;
                                    }
                                    let mut detail =
                                        "将重启模型服务并分配新端口，中断其他客户端的请求。"
                                            .to_owned();
                                    if s.model_path.is_empty()
                                        && s.model().is_ok_and(|p| !p.exists())
                                    {
                                        detail.push_str(&format!(
                                            "\n需先下载 {}\n{}",
                                            s.model_id.description(),
                                            crate::hub::precision(s.model_id.weight().file)
                                                .as_deref()
                                                .unwrap_or(crate::hub::QUANT_GUIDE)
                                        ));
                                    }
                                    this.confirm_job(
                                        "重启模型",
                                        (detail, None),
                                        "确认重启",
                                        || Job::Restart,
                                        w,
                                        cx,
                                    );
                                }
                            })),
                    )
                    .child(
                        button("save", idle)
                            .primary()
                            .label("保存设置")
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(s) = this.config(cx) {
                                    this.start(Job::Save(s), "正在保存", cx);
                                }
                            })),
                    ),
            )
    }
}
