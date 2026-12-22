use super::*;
use crate::hub::{self, Catalog, Library, Plan, Profile, Provider};
use preferences::browse_path;
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) struct Hub {
    pub library: Library,
    load_error: Option<String>,
    query: Entity<InputState>,
    root: Entity<InputState>,
    provider: Provider,
    searching: bool,
    status: String,
    results: Vec<String>,
    detail: Option<hub::Repo>,
    projector: Option<usize>,
    pub testing: bool,
    pub test_result: Option<String>,
    transfer: Option<Arc<AtomicBool>>,
    progress: String,
}

impl Hub {
    pub fn new(window: &mut Window, cx: &mut Context<Studio>) -> (Self, Option<String>) {
        let (library, error) = match Library::load() {
            Ok(data) => (data, None),
            Err(e) => (
                Library::default(),
                Some(format!("模型库无法读取，已禁止覆盖：{e:#}")),
            ),
        };
        let query = field("", "模型名称、作者/仓库名或仓库地址", window, cx);
        cx.subscribe(&query, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) && !this.hub.searching {
                this.lookup(input.read(cx).value().to_string(), cx);
            }
        })
        .detach();
        (
            Self {
                library,
                load_error: error.clone(),
                query,
                root: field("", "留空使用已保存的通用目录", window, cx),
                provider: Provider::default(),
                searching: false,
                status: String::new(),
                results: vec![],
                detail: None,
                projector: None,
                testing: false,
                test_result: None,
                transfer: None,
                progress: String::new(),
            },
            error,
        )
    }
}

enum Event {
    Progress(String),
    Done(anyhow::Result<()>),
}

impl Studio {
    pub(super) fn restore_hidden(&mut self, cx: &mut Context<Self>) {
        let mut lib = self.hub.library.clone();
        lib.hidden.clear();
        if self.store_library(lib, cx) {
            self.scan(cx);
        }
    }

    fn removal(&self, path: &Path) -> anyhow::Result<hub::removal::Removal> {
        anyhow::ensure!(
            self.idle() && self.hub.load_error.is_none(),
            "请等待模型操作完成，并确认模型库已正常加载"
        );
        hub::removal::Removal::preview(
            &self.hub.library,
            path,
            &self.saved,
            &self.installed,
            self.runtime.as_ref().map(|r| r.model.as_str()),
        )
    }

    pub(super) fn remove_model(&mut self, path: &Path, w: &mut Window, cx: &mut Context<Self>) {
        let removal = match self.removal(path) {
            Ok(r) => r,
            Err(e) => {
                self.error = Some(format!("{e:#}"));
                cx.notify();
                return;
            }
        };
        let hide = removal.hide_only();
        let description = removal.description();
        let view = cx.weak_entity();
        w.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            let removal = removal.clone();
            dialog
                .confirm()
                .width(px(510.))
                .title(dialog_title(
                    CUBE,
                    if hide {
                        "隐藏外部模型？"
                    } else {
                        "删除本地模型？"
                    },
                    if hide { JADE } else { RED },
                ))
                .description(
                    note()
                        .max_h(px(240.))
                        .overflow_y_scrollbar()
                        .child(description.clone()),
                )
                .button_props(buttons(if hide { "仅隐藏" } else { "永久删除" }))
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        let mut lib = this.hub.library.clone();
                        let result = this.removal(&removal.model).and_then(|current| {
                            anyhow::ensure!(current == removal, "文件或关联已变化，请重新确认");
                            removal.apply(&mut lib)
                        });
                        match result {
                            Ok(()) => {
                                if this.store_library(lib, cx) {
                                    this.notice = Some(
                                        if hide {
                                            "已隐藏，原文件保留。"
                                        } else {
                                            "已删除所列文件。"
                                        }
                                        .into(),
                                    );
                                }
                            }
                            Err(e) => this.error = Some(format!("{e:#}")),
                        }
                        this.scan(cx);
                        cx.notify();
                    });
                    true
                })
        });
    }

    pub(super) fn edit_profile(&self, path: PathBuf, w: &mut Window, cx: &mut Context<Self>) {
        let p = self.hub.library.profile(&path).cloned().unwrap_or_default();
        let name = field(&p.name, "显示名称（留空使用文件名）", w, cx);
        let vision = field(
            &p.projector
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            "留空使用关联组件，填 - 禁用视觉",
            w,
            cx,
        );
        if p.text_only {
            vision.update(cx, |f, cx| f.set_value("-", w, cx));
        }
        let value = |n: Option<u32>| n.map(|v| v.to_string()).unwrap_or_default();
        let context = field(&value(p.context), "上下文", w, cx);
        let threads = field(&value(p.threads), "CPU 线程", w, cx);
        let layers = field(&value(p.layers), "GPU 层数", w, cx);
        let tools = cx.new(|_| !p.no_tools);
        let view = cx.weak_entity();
        w.open_alert_dialog(cx, move |dialog, _, cx| {
            let (name, vision, context, threads, layers, tools, view, path) = (
                name.clone(),
                vision.clone(),
                context.clone(),
                threads.clone(),
                layers.clone(),
                tools.clone(),
                view.clone(),
                path.clone(),
            );
            let browse = vision.clone();
            let toggle = tools.clone();
            let enabled = *tools.read(cx);
            dialog
                .confirm()
                .width(px(520.))
                .title(dialog_title(CUBE, "模型配置", JADE))
                .description(
                    col()
                        .gap_2()
                        .child(note().truncate().child(path.display().to_string()))
                        .child(Input::new(&name).cleanable(true))
                        .child(note().child("视觉组件 · 仅关联可信且匹配的 mmproj GGUF"))
                        .child(
                            row()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(Input::new(&vision).cleanable(true)),
                                )
                                .child(
                                    button("select-projector", true).label("浏览").on_click(
                                        move |_, w, cx| browse_path(&browse, false, w, cx),
                                    ),
                                ),
                        )
                        .child(note().child("启动参数 · 留空继承全局，重新启动模型后生效"))
                        .child(
                            row()
                                .children([&context, &threads, &layers].map(|input| {
                                    div().flex_1().min_w_0().child(Input::new(input))
                                })),
                        )
                        .child(
                            row().child(
                                button("tools", true)
                                    .small()
                                    .selected(enabled)
                                    .label(if enabled {
                                        "工具调用：开启"
                                    } else {
                                        "工具调用：关闭"
                                    })
                                    .on_click(move |_, w, cx| {
                                        toggle.update(cx, |active, _| *active = !*active);
                                        w.refresh();
                                    }),
                            ),
                        ),
                )
                .button_props(buttons("保存配置"))
                .on_ok(move |_, _, cx| {
                    let read = |f: &Entity<InputState>| f.read(cx).value().trim().to_owned();
                    let parse = |f: &Entity<InputState>| {
                        let v = read(f);
                        if v.is_empty() {
                            Ok(None)
                        } else {
                            v.parse::<u32>().map(Some)
                        }
                    };
                    let build = || -> anyhow::Result<Profile> {
                        let mm = read(&vision);
                        let projector = (!mm.is_empty() && mm != "-")
                            .then(|| PathBuf::from(mm.trim_matches('"')));
                        if let Some(file) = &projector {
                            anyhow::ensure!(
                                file.is_absolute()
                                    && file.is_file()
                                    && file != &path
                                    && file
                                        .extension()
                                        .is_some_and(|e| e.eq_ignore_ascii_case("gguf"))
                                    && !file.with_extension("gguf.aria2").exists(),
                                "请指定有效的视觉组件文件"
                            );
                        }
                        let profile = Profile {
                            name: read(&name),
                            projector,
                            text_only: mm == "-",
                            no_tools: !*tools.read(cx),
                            context: parse(&context)?,
                            threads: parse(&threads)?,
                            layers: parse(&layers)?,
                        };
                        anyhow::ensure!(
                            profile
                                .context
                                .is_none_or(|n| n >= 4096 && n <= i32::MAX as u32)
                                && profile
                                    .threads
                                    .is_none_or(|n| (1..=Settings::thread_limit()).contains(&n))
                                && profile.layers.is_none_or(|n| n <= 999),
                            "上下文至少 4096，线程数 1–{}，GPU 层数 0–999",
                            Settings::thread_limit()
                        );
                        Ok(profile)
                    };
                    let result = build();
                    let _ = view.update(cx, |this, cx| {
                        match result {
                            Ok(profile) => {
                                let mut lib = this.hub.library.clone();
                                lib.profiles.insert(path.clone(), profile);
                                if this.store_library(lib, cx) {
                                    this.notice = Some(
                                        "已保存，重新加载模型后应用启动参数和视觉组件。".into(),
                                    );
                                }
                            }
                            Err(e) => this.error = Some(format!("模型配置无效：{e:#}")),
                        }
                        cx.notify();
                    });
                    true
                })
        });
    }
    pub(super) fn catalog_tabs(&self, cx: &Context<Self>) -> Div {
        row().children(
            [
                (Page::Models, "我的模型"),
                (Page::Discover, "发现模型"),
                (Page::Downloads, "下载任务"),
            ]
            .map(|(page, label)| {
                let title = if page == Page::Downloads && !self.hub.library.pending.is_empty() {
                    format!("下载任务 · {}", self.hub.library.pending.len())
                } else {
                    label.into()
                };
                button(label, true)
                    .label(title)
                    .selected(self.page == page)
                    .on_click(cx.listener(move |this, _, _, cx| this.navigate(page, cx)))
            }),
        )
    }

    pub(super) fn test_routes(&mut self, s: Settings, cx: &mut Context<Self>) {
        self.hub.testing = true;
        self.hub.test_result = None;
        let task = cx
            .background_executor()
            .spawn(async move { hub::test_routes(&s) });
        cx.spawn(async move |view, cx| {
            let msg = task.await;
            let _ = view.update(cx, |this, cx| {
                this.hub.testing = false;
                this.hub.test_result = Some(msg);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn lookup(&mut self, query: String, cx: &mut Context<Self>) {
        let provider = self.hub.provider;
        let s = self.saved.clone();
        self.hub.searching = true;
        self.hub.status = "正在读取仓库…".into();
        self.hub.detail = None;
        self.hub.projector = None;
        let task = cx
            .background_executor()
            .spawn(async move { hub::discover(&s, provider, &query) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                let h = &mut this.hub;
                h.searching = false;
                match result {
                    Ok((data, status)) => {
                        h.status = status;
                        match data {
                            Catalog::Results(provider, ids) => {
                                h.provider = provider;
                                h.results = ids;
                                if h.results.is_empty() {
                                    h.status.push_str(" · 没有找到公开 GGUF 仓库");
                                }
                            }
                            Catalog::Details(repo) => {
                                if h.provider != repo.provider {
                                    h.results.clear();
                                }
                                h.provider = repo.provider;
                                h.detail = Some(repo);
                            }
                        }
                    }
                    Err(e) => {
                        h.status = format!("{e:#}");
                        h.results.clear();
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn confirm_files(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let h = &self.hub;
        let Some(repo) = &h.detail else { return };
        let mut files = repo.variants[index].clone();
        let vision = if let Some(i) = h.projector {
            let file = repo.projectors[i].clone();
            let name = file.name.clone();
            files.push(file);
            name
        } else {
            "不下载".into()
        };
        let mut settings = self.saved.clone();
        let root = h.root.read(cx).value();
        if !root.trim().is_empty() {
            settings.model_dir = root.trim().trim_matches('"').into();
        }
        let build = || -> anyhow::Result<_> {
            let plan = Plan {
                provider: repo.provider,
                id: repo.id.clone(),
                revision: repo.revision.clone(),
                root: settings.general_dir()?,
                files,
            };
            let bytes = plan.validate()?;
            anyhow::ensure!(
                !h.library.pending.iter().any(|p| p.model() == plan.model()),
                "该模型已在下载队列中"
            );
            Ok((plan, bytes))
        };
        let (plan, size) = match build() {
            Ok(p) => p,
            Err(e) => {
                self.error = Some(format!("{e:#}"));
                cx.notify();
                return;
            }
        };
        let mut description = format!(
            "{} · {} 个文件 · {}\n视觉组件：{vision}\n下载后校验并加入本地库，不自动切换模型。",
            plan.id,
            plan.files.len(),
            hub::size_label(size)
        );
        for file in plan
            .files
            .iter()
            .take(1)
            .chain(plan.files.iter().filter(|f| f.vision()))
        {
            if let Some(info) = hub::precision(&file.name) {
                description.push_str(&format!(
                    "\n{}：{info}",
                    if file.vision() { "视觉" } else { "主模型" }
                ));
            }
        }
        let view = cx.weak_entity();
        w.open_alert_dialog(cx, move |dialog, _, _| {
            let plan = plan.clone();
            let view = view.clone();
            dialog
                .confirm()
                .width(px(510.))
                .title(dialog_title(CUBE, "确认下载", JADE))
                .description(
                    col()
                        .gap_3()
                        .child(dialog_path(plan.model().display().to_string()))
                        .child(
                            note()
                                .max_h(px(124.))
                                .overflow_y_scrollbar()
                                .child(description.clone()),
                        ),
                )
                .button_props(buttons("加入下载队列"))
                .on_ok(move |_, _, cx| {
                    view.update(cx, |this, cx| {
                        let mut library = this.hub.library.clone();
                        let start = library.pending.is_empty();
                        library.pending.push(plan.clone());
                        if this.store_library(library, cx) {
                            this.navigate(Page::Downloads, cx);
                            if start {
                                this.start_download(cx);
                            }
                        }
                        true
                    })
                    .unwrap_or(false)
                })
        });
    }
    fn store_library(&mut self, library: Library, cx: &mut Context<Self>) -> bool {
        if let Some(error) = &self.hub.load_error {
            self.error = Some(error.clone());
        } else if let Err(e) = library.save() {
            self.error = Some(format!("模型库保存失败：{e:#}"));
        } else {
            self.hub.library = library;
            cx.notify();
            return true;
        }
        cx.notify();
        false
    }
    fn start_download(&mut self, cx: &mut Context<Self>) {
        if self.hub.transfer.is_some() {
            return;
        }
        let Some(plan) = self.hub.library.pending.first().cloned() else {
            return;
        };
        let settings = self.saved.clone();
        let stop = Arc::new(AtomicBool::new(false));
        self.hub.transfer = Some(stop.clone());
        self.hub.progress = "正在准备…".into();
        let (tx, rx) = async_channel::unbounded();
        std::thread::spawn(move || {
            let result = crate::install::install_plan(
                &settings,
                &plan,
                &|msg| {
                    let _ = tx.try_send(Event::Progress(msg));
                },
                &stop,
            );
            let _ = tx.try_send(Event::Done(result));
        });
        cx.spawn(async move |view, cx| {
            while let Ok(event) = rx.recv().await {
                if view
                    .update(cx, |this, cx| {
                        match event {
                            Event::Progress(msg) => this.hub.progress = msg,
                            Event::Done(result) => {
                                let paused = this
                                    .hub
                                    .transfer
                                    .take()
                                    .is_some_and(|s| s.load(Ordering::Relaxed));
                                match result {
                                    Ok(()) => {
                                        let mut library = this.hub.library.clone();
                                        let plan = library.pending.remove(0);
                                        library.installed.retain(|p| p.model() != plan.model());
                                        library.hidden.retain(|p| {
                                            !p.as_os_str()
                                                .eq_ignore_ascii_case(plan.model().as_os_str())
                                        });
                                        this.hub.progress =
                                            format!("已校验并安装：{}", plan.files[0].name);
                                        library.installed.push(plan);
                                        if this.store_library(library, cx) {
                                            this.scan(cx);
                                            if !paused {
                                                this.start_download(cx);
                                            }
                                        }
                                    }
                                    Err(_) if paused => {
                                        this.hub.progress = "已暂停，可继续下载".into()
                                    }
                                    Err(e) => this.hub.progress = format!("下载失败：{e:#}"),
                                }
                            }
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }
    fn downloads(&self, mut body: Div, cx: &Context<Self>) -> Div {
        let h = &self.hub;
        let running = h.transfer.is_some();
        body = body
            .child(
                note().child("按顺序下载，退出后保留任务。取消仅移除任务，已下载文件和断点保留。"),
            )
            .when(!h.progress.is_empty(), |el| {
                el.child(note().child(h.progress.clone()))
            });
        if h.library.pending.is_empty() {
            body = body.child(note().child("暂无待下载任务"));
        }
        for (i, plan) in h.library.pending.iter().enumerate() {
            body = body.child(
                card()
                    .child(
                        row()
                            .child(
                                strong()
                                    .flex_1()
                                    .truncate()
                                    .child(plan.files[0].name.clone()),
                            )
                            .when(i == 0, |r| {
                                r.child(
                                    button("resume", true)
                                        .small()
                                        .label(if running { "暂停" } else { "继续下载" })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(stop) = &this.hub.transfer {
                                                stop.store(true, Ordering::Relaxed);
                                                this.hub.progress = "正在暂停…".into();
                                                cx.notify();
                                            } else {
                                                this.start_download(cx);
                                            }
                                        })),
                                )
                            })
                            .child(
                                button(("cancel", i), i > 0 || !running)
                                    .small()
                                    .label("取消")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let mut library = this.hub.library.clone();
                                        library.pending.remove(i);
                                        if this.store_library(library, cx) && i == 0 {
                                            this.hub.progress.clear();
                                        }
                                    })),
                            ),
                    )
                    .child(note().child(format!(
                        "{} · {} 个文件 · {}",
                        plan.id,
                        plan.files.len(),
                        plan.dir().display()
                    ))),
            );
        }
        for (i, plan) in h
            .library
            .installed
            .iter()
            .rev()
            .filter(|p| !h.library.hidden(&p.model()))
            .enumerate()
        {
            let path = plan.model();
            body = body.child(
                row()
                    .child(
                        note()
                            .flex_1()
                            .truncate()
                            .child(format!("{} · {}", plan.id, plan.files[0].name)),
                    )
                    .child(
                        button(("use-download", i), self.idle() && path.is_file())
                            .label("启用")
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.activate(None, Some(&path), w, cx)
                            })),
                    ),
            );
        }
        body
    }
    pub(super) fn catalog(&self, cx: &Context<Self>) -> Div {
        let h = &self.hub;
        let mut body = col()
            .w_full()
            .max_w(px(862.))
            .mx_auto()
            .p_6()
            .gap_3()
            .child(strong().text_2xl().child("模型管理"))
            .child(self.catalog_tabs(cx));
        if self.page == Page::Downloads {
            body = self.downloads(body, cx);
        } else {
            body=body.child(row().children([Provider::HuggingFace,Provider::ModelScope].map(|p|
                button(p.label(),!h.searching).small().label(p.label()).selected(h.provider==p).on_click(cx.listener(move|this,_,_,cx|{
                    this.hub.provider=p;this.hub.detail=None;this.hub.results.clear();this.hub.status.clear();cx.notify();
                }))))
                .child(div().flex_1()).child(button("network",true).small().ghost().label("网络与镜像").on_click(cx.listener(|this,_,_,cx|{this.section=Section::Network;this.navigate(Page::Settings,cx);}))))
                .child(row().child(div().min_w_0().flex_1().child(Input::new(&h.query).cleanable(true)))
                    .child(button("lookup",!h.searching).primary().label("搜索").on_click(cx.listener(|this,_,_,cx|this.lookup(this.hub.query.read(cx).value().to_string(),cx)))))
                .child(note().child("按名称搜索公开 GGUF，或粘贴仓库地址。不限参数规模，能否运行取决于本机资源和引擎支持。"))
                .when(!h.status.is_empty(),|el|el.child(note().max_h(px(90.)).overflow_y_scrollbar().child(h.status.clone())));
            if let Some(repo) = &h.detail {
                body = body
                    .child(
                        row()
                            .child(
                                strong()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .child(repo.id.clone()),
                            )
                            .child(
                                button("back-results", true)
                                    .small()
                                    .label("返回列表")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.hub.detail = None;
                                        this.hub.status.clear();
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(note().child(format!(
                        "版本 {} · {} 种权重 · 跳过 {} 个不可验证或不完整文件",
                        &repo.revision[..10],
                        repo.variants.len(),
                        repo.skipped
                    )))
                    .child(
                        row()
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .child(Input::new(&h.root).cleanable(true)),
                            )
                            .child(button("root", true).label("下载目录").on_click(cx.listener(
                                |this, _, w, cx| browse_path(&this.hub.root, true, w, cx),
                            ))),
                    );
                body = body.child(note().child(hub::QUANT_GUIDE));
                if !repo.projectors.is_empty() {
                    body=body.child(note().child("发现视觉组件候选，请核对模型系列后选择。实际图文能力以引擎加载结果为准。"))
                        .child(row().flex_wrap()
                            .child(button("text-only",true).small().label("仅主模型").selected(h.projector.is_none()).on_click(cx.listener(|this,_,_,cx|{this.hub.projector=None;cx.notify();})))
                            .children(repo.projectors.iter().enumerate().map(|(i,f)|button(("mm",i),true).small().label(format!("{} · {:.0} MB",f.name,f.size as f64/1e6)).selected(h.projector==Some(i)).on_click(cx.listener(move|this,_,_,cx|{this.hub.projector=Some(i);cx.notify();})))));
                    if let Some(info) = h
                        .projector
                        .and_then(|i| hub::precision(&repo.projectors[i].name))
                    {
                        body = body.child(note().child(info));
                    }
                }
                let extra = h.projector.map_or(0, |i| repo.projectors[i].size);
                let recommended = match hub::memory() {
                    Ok((total, free)) => {
                        body=body.child(note().child(format!("本机内存 {} · 当前可用 {}。推荐仅按量化与文件体积估算，未计入上下文、显存和引擎开销。",hub::size_label(total),hub::size_label(free))));
                        repo.recommended((free / 4 * 3).saturating_sub(extra))
                    }
                    Err(e) => {
                        body = body.child(note().child(format!("无法读取本机内存：{e}")));
                        None
                    }
                };
                for (i, files) in repo.variants.iter().enumerate() {
                    let size = files.iter().map(|f| f.size).fold(0u64, u64::saturating_add);
                    body = body.child(
                        row()
                            .flex_shrink_0()
                            .bg(rgb(WHITE))
                            .border_1()
                            .border_color(rgb(LINE))
                            .rounded_lg()
                            .p_3()
                            .child(
                                col()
                                    .flex_1()
                                    .child(strong().text_size(px(14.)).child(files[0].name.clone()))
                                    .when_some(hub::precision(&files[0].name), |el, info| {
                                        el.child(note().child(info))
                                    })
                                    .child(note().child(format!(
                                        "{} · {} 个文件",
                                        hub::size_label(size),
                                        files.len()
                                    ))),
                            )
                            .when(recommended == Some(i), |r| r.child(badge("推荐", true)))
                            .child(button(("download", i), true).label("下载").on_click(
                                cx.listener(move |this, _, w, cx| this.confirm_files(i, w, cx)),
                            )),
                    );
                }
            } else if !h.searching {
                for (i, id) in h.results.iter().enumerate() {
                    let id = id.clone();
                    body = body.child(
                        row()
                            .flex_shrink_0()
                            .p_3()
                            .rounded_lg()
                            .bg(rgb(WHITE))
                            .child(strong().flex_1().min_w_0().child(id.clone()))
                            .child(button(("repo", i), true).label("查看版本").on_click(
                                cx.listener(move |this, _, _, cx| this.lookup(id.clone(), cx)),
                            )),
                    );
                }
            }
        }
        col().flex_1().min_h_0().bg(rgb(PAPER)).child(
            div()
                .size_full()
                .overflow_y_scrollbar()
                .id(if self.page == Page::Downloads {
                    "download-list"
                } else if h.detail.is_some() {
                    "versions"
                } else {
                    "results"
                })
                .child(body),
        )
    }
}
