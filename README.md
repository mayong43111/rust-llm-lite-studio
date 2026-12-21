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

左侧切换助手，左下角显示模型状态，点击刷新图标可重新连接。右键点击自己的消息可复制，助手回复使用标题旁的复制按钮。右上角「清空对话」会同时清除所有模式的草稿。

向上翻阅对话时，输入框右下方的「回到最新」可以跳到最后一条消息；有待审批的命令时改为「查看审批」。复制消息或日志后，顶部短暂显示「已复制」。

手形指针表示可点击，工字形表示可输入或选择文字，禁止指针表示操作暂不可用。输入框和控制台筛选框获得焦点后显示绿色边框。

顶部「运行控制台」显示由新版助手启动的 llama-server 的标准输出和错误，及日志里最近一次生成速度（不含提示词处理）。可在推理时切换、筛选、暂停刷新或复制筛选结果。暂停不影响推理。打开控制台时每 0.5 秒检查一次，显示最近 64 KiB，长行可横向滚动。

控制台用黄色标记警告、红色标记错误、绿色标记推理计时。刷新时若日志无法读取，会清除旧内容及速度。原始日志可能含本机路径和请求信息，复制前请核对。日志文件 `%LOCALAPPDATA%\Programs\Qwen3-OpenCL\llama-console.log` 在模型运行期间会增长，最后一个文件句柄关闭时由 Windows 删除。重开助手可继续读取同一模型的日志；外部启动的模型无法补读输出。

- **智能助手**：本地规则分流。「搜索」「网页搜索」「联网搜索」「追问搜索」或 `/web ` 开头，以及句首、句尾的 `web search`、`websearch` 都能触发搜索，例如「这句歌词出自哪里？ web search 下」。「列出」「查看」「安装」「卸载」等操作进入命令预览。显式 `/ps `、`>` 优先。其余默认本地对话。手动模式跳过分流；不希望联网时选「本地对话」。没有自主循环或自动执行。

- **对话**：本地流式回答，保留最近两轮上下文。清空会同时清除搜索结果及草稿。
- **PowerShell**：输入「列出桌面文件」或自然语言需求，也可用 `> Write-Output '你好'` 直接预览。检查单行语法后在消息下方逐次审批，Esc 拒绝。点击「仅执行这一次」后以当前用户权限在用户主目录执行，120 秒超时，长输出会截断。语法检查不是沙箱，请核对命令、路径和参数。
- **网页搜索**：直接提问，例如「Windows 怎么安装 PowerShell 7？」。本地模型根据当前问题和上一轮成功检索的问题生成 1–2 组关键词，不读取普通聊天和命令记录。智能助手中点击「继续追问」切到网页搜索，或输入「追问搜索：那 ARM64 呢？」。清空对话可重置搜索上下文。

界面显示实际检索词。两组关键词会并行发送给 Bing，可能包含前一问中的主题信息，请勿在搜索问题中填写敏感内容。指定代理不可用时报错，不回退直连。本地筛选、排序、去重后最多保留五条 RSS 摘要，自动生成带编号的中文回答。点击域名访问原网页，展开「查看来源与原始摘要」核对证据。回答不读取网页全文，编号检查不能保证事实准确。复制回答时会附上来源。

## 设置

顶部「设置」中拖动滑块或点击数值编辑。「保存设置」写入 `%LOCALAPPDATA%\Programs\Qwen3-OpenCL\Rust` 下的 `settings.json`（ARM64）或 `settings-x64.json`（AMD64）。「恢复默认」只修改草稿，需再保存。

- 温度、Top P、回复上限从下一次对话、搜索回答或摘要开始应用。命令生成和搜索词规划仍用固定采样参数。
- 上下文、线程、GPU 层数在助手下次启动模型时生效。保存不会重启已有服务。要立即应用，保存后点「重启模型」并确认，这会中断其他客户端对该服务的请求。
- 网页搜索代理默认留空，表示直接联网，不使用系统或环境变量代理。保存后从下一次搜索生效，不影响本地模型。只使用 Bing RSS；摘要不匹配时显示错误，不据此生成回答。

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
