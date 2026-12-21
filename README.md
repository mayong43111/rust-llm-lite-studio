# Rust LLM Lite Studio · Qwen 轻助手

Windows ARM64 / AMD64 原生桌面助手：本地对话、逐次审批的 PowerShell 命令、Bing 网页检索和本地总结。客户端采用 [MIT](./LICENSE) 许可证，不包含模型、推理引擎或个人配置。

## 首次安装

1. 安装 Windows 版 [PowerShell 7](https://github.com/PowerShell/PowerShell/releases) 到 `%ProgramFiles%\PowerShell\7`。系统需有 `curl.exe` 和 DirectX 12。
2. 从 [llama.cpp b13559](https://github.com/ggml-org/llama.cpp/releases/tag/b13559) 下载对应压缩包。将 `llama-server.exe` 和同包 DLL 一起解压到下表目录，确保 EXE 直接位于该目录内。
3. 将 [Qwen3-8B-q4_0.gguf](https://huggingface.co/Mungert/Qwen3-8B-GGUF) 放到 `%USERPROFILE%\.lmstudio\models\Mungert\Qwen3-8B-GGUF\Qwen3-8B-q4_0.gguf`。无需安装 LM Studio。
4. 按下文构建并打开 `qwen-lite.exe`。可自行创建桌面快捷方式。

| Windows 架构 | llama.cpp 压缩包 | `%LOCALAPPDATA%\Programs\Qwen3-OpenCL` 下的目录 |
| --- | --- | --- |
| ARM64（骁龙 Adreno，默认 OpenCL） | `llama-b13559-bin-win-opencl-adreno-arm64.zip` | `llama-b13559-opencl` |
| AMD64（Intel / AMD，默认 CPU） | `llama-b13559-bin-win-cpu-x64.zip` | `llama-x64` |
| AMD64（可选 Vulkan） | `llama-b13559-bin-win-vulkan-x64.zip` | `llama-x64` |

AMD64 二选一。需要 GPU 时使用 Vulkan 包和支持 Vulkan 的驱动，在「设置」选择 Vulkan、保存并重启模型。程序指定 `Vulkan0`，可用 `llama-server.exe --list-devices` 检查设备名。CPU 模式始终禁用 GPU 卸载。更换引擎包前请先关闭模型服务。

## 使用

启动时检查本机 `127.0.0.1:8080`，未运行则在后台直接启动 llama-server，无需单独的控制台。重复打开会激活已有窗口，退出助手不关闭共享模型。

界面使用 [egui / eframe](https://github.com/emilk/egui) 和 [wgpu](https://github.com/gfx-rs/wgpu)，读取 Windows 系统字体。Enter 发送，Shift + Enter 换行。示例卡片只填入草稿。

顶部「智能助手」是唯一对话入口，右上角显示模型状态，点击可重新连接。助手回复支持 Markdown 粗体、标题、列表、链接、表格和代码块。右键点击自己的消息可复制，助手回复使用标题旁的复制按钮，保留 Markdown 原文。

左侧可新建或切换会话。点击会话右侧的「⋯」可重命名或删除该会话，删除需在对应行下方确认。清空对话只影响当前会话。生成回复或等待命令审批时不能切换。会话、草稿、搜索结果和命令记录以明文保存在 `%LOCALAPPDATA%\Programs\Qwen3-OpenCL\Rust` 的 `sessions.json`（ARM64）或 `sessions-x64.json`（AMD64）。重开后恢复上次选中的会话，不恢复待执行任务或审批权限。请注意本地文件可能包含敏感内容。

向上翻阅对话时，输入框右下方的「回到最新」可以跳到最后一条消息；有待审批的命令时改为「查看审批」。复制消息或日志后，顶部短暂显示「已复制」。

手形指针表示可点击，工字形表示可输入或选择文字，禁止指针表示操作暂不可用。输入框和控制台筛选框获得焦点后显示绿色边框。

顶部「运行控制台」显示由新版助手启动的 llama-server 的标准输出和错误，及日志里最近一次生成速度（不含提示词处理）。可在推理时切换、筛选、暂停刷新或复制筛选结果。暂停不影响推理。打开控制台时每 0.5 秒检查一次，显示最近 64 KiB，长行可横向滚动。

控制台用黄色标记警告、红色标记错误、绿色标记推理计时。刷新时若日志无法读取，会清除旧内容及速度。原始日志可能含本机路径和请求信息，复制前请核对。日志文件 `%LOCALAPPDATA%\Programs\Qwen3-OpenCL\llama-console.log` 在模型运行期间会增长，最后一个文件句柄关闭时由 Windows 删除。重开助手可继续读取同一模型的日志；外部启动的模型无法补读输出。

助手使用 llama.cpp 的 OpenAI 兼容 Function Calling 接口。上下文仅取自当前会话已完成的问答，不回传命令和执行结果。每次请求用运行中模型的模板和分词器计算 token 数，预留回复空间，超出容量时从最旧的完整问答开始移除，不删除本地记录。不注入系统提示词，不按关键词分流，不依赖 MCP。模型决定直接回答、联网搜索或提交命令。

- **`web_search`**：每次调用可并行查询 1–2 组关键词。Bing RSS 结果按原顺序交替合并、去重，每次调用最多返回 5 条标题、链接和摘要，不做相关性评分或引用检查。模型自行决定是否再查，每条用户消息最多发出 3 次查询（并行两组计两次），用完后不再提供工具。界面累积展示实际查询、结果及错误。搜索结果可能不相关，点击链接可核实原文。
- **`shell`**：提交单行 PowerShell 7 命令。检查语法后在消息下方逐次审批，Esc 拒绝。点击「仅执行这一次」后以当前用户权限在用户主目录执行，120 秒超时，长输出会截断。语法检查不是沙箱，请核对命令、路径和参数。

模型生成的搜索词可能包含前文信息，会直接发给 Bing。请勿在对话中输入敏感内容。指定代理不可用时显示错误，不回退直连。

## 设置

顶部「设置」中拖动滑块或点击数值编辑。「保存设置」写入 `%LOCALAPPDATA%\Programs\Qwen3-OpenCL\Rust` 下的 `settings.json`（ARM64）或 `settings-x64.json`（AMD64）。「恢复默认」只修改草稿，需再保存。

- 温度、Top P、回复上限从下一次模型请求开始应用。
- 上下文、线程、GPU 层数在助手下次启动模型时生效。保存不会重启已有服务。要立即应用，保存后点「重启模型」并确认，这会中断其他客户端对该服务的请求。
- 网页搜索代理默认留空，表示直接联网，不使用系统或环境变量代理。保存后从下一次搜索生效，不影响本地模型。只使用 Bing RSS。

## 构建与启动

在项目目录使用 Rust MSVC 工具链及 Windows SDK（含 `rc.exe`）。构建时将 `app.ico` 和程序版本信息嵌入 EXE，桌面快捷方式直接使用 EXE 的第一个图标：

```powershell
cargo test --locked
cargo build --release --locked
.\target\release\qwen-lite.exe --proxy http://127.0.0.1:20800
```

示例中的 `--proxy` 可省略。不指定参数时使用已保存配置。新实例的 `--proxy` 优先于配置文件，点击保存时会一起写入。仅接受不含凭据、路径、查询参数或片段的 HTTP(S) 地址。

搜索结果卡片上的域名链接会在系统浏览器中打开，浏览器使用自己的代理设置。

PowerShell 执行组件编译时嵌入 EXE。交叉编译需安装对应的 Visual Studio C++ MSVC 目标工具链：

```powershell
rustup target add aarch64-pc-windows-msvc x86_64-pc-windows-msvc
cargo build --release --locked --target aarch64-pc-windows-msvc
cargo build --release --locked --target x86_64-pc-windows-msvc
```
