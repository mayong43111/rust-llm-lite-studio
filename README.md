# Rust LLM Lite Studio · Qwen 轻助手

Windows ARM64 / AMD64 原生桌面助手：本地对话、逐次审批的 PowerShell 命令、Bing 网页检索和本地总结。客户端采用 [MIT](./LICENSE) 许可证，不包含模型、推理引擎或个人配置。

## 首次安装

1. 从 [Releases](https://github.com/mayong43111/rust-llm-lite-studio/releases) 选择 Windows `arm64`（骁龙）或 `x64`（Intel / AMD）便携 ZIP，完整解压，保留同目录的 VC++ DLL，运行 `qwen-lite.exe`。也可按文末步骤自行构建。需 Windows 10/11、DirectX 12、微软雅黑及相应显卡驱动，建议预留 6 GB 磁盘空间。
2. 没有默认模型时，选择「自动安装并启动」，或点「指定本地 GGUF」选取文件（也可填写绝对路径）后启动。自动下载的是 [Mungert Qwen3 8B Q4_0](https://huggingface.co/Mungert/Qwen3-8B-GGUF)（4.61 GB）。先查应用目录下 `models\Qwen3-8B-q4_0.gguf`，也会复用 `%USERPROFILE%\.lmstudio\models\Mungert\Qwen3-8B-GGUF\Qwen3-8B-q4_0.gguf`，不要求安装 LM Studio。
3. 程序复用 `%ProgramFiles%\PowerShell\7\pwsh.exe` 和对应后端引擎。缺少时从 GitHub 官方 Release 下载 [PowerShell 7.6.7](https://github.com/PowerShell/PowerShell/releases/tag/v7.6.7) 便携版和 [llama.cpp b13559](https://github.com/ggml-org/llama.cpp/releases/tag/b13559)，校验后解压到 `%LOCALAPPDATA%\Programs\Qwen3-OpenCL`。不需要管理员权限，不全局修改 PATH，不安装驱动。第三方组件与模型遵循各自许可证。

下载默认模型前，并行请求 Hugging Face 和 HF-Mirror 同一版本的前 512 KiB，检验区间、总大小和 GGUF 文件头，按实测吞吐量排序。下载失败则尝试下一个测速成功的源。进度显示在窗口底部，下载中退出后再次启动并确认即可从 `.part` 续传。安装包和自动下载的模型在启用前都要通过固定大小和 SHA-256 校验。网络失败时检查下载代理并重试；如果提示已有目录不完整，请先移走对应残留目录再试。

| Windows 架构 | llama.cpp 压缩包 | `%LOCALAPPDATA%\Programs\Qwen3-OpenCL` 下的目录 |
| --- | --- | --- |
| ARM64（骁龙 Adreno，默认 OpenCL） | `llama-b13559-bin-win-opencl-adreno-arm64.zip` | `llama-b13559-opencl` |
| ARM64（可选 CPU） | `llama-b13559-bin-win-cpu-arm64.zip` | `llama-b13559-cpu-arm64` |
| AMD64（Intel / AMD，默认 CPU） | `llama-b13559-bin-win-cpu-x64.zip` | `llama-x64` |
| AMD64（可选 Vulkan） | `llama-b13559-bin-win-vulkan-x64.zip` | `llama-b13559-vulkan-x64` |

在「设置」切换后端，保存并重启模型，缺少的引擎包会自动下载。AMD64 GPU 需支持 Vulkan 的驱动，程序指定 `Vulkan0`。ARM64 非 Adreno 设备或没有 GPU 驱动时请选择 CPU。CPU 模式始终禁用 GPU 卸载。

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
- 「当前运行」显示连接时核实的模型与引擎完整路径、量化、上下文和可读取的启动参数，可复制路径。展开「运行环境与配置文件」可查看下次启动的引擎、PowerShell 和设置文件位置。
- 在「模型来源」浏览或填写 GGUF 绝对路径，也可切回默认模型。底部「保存设置」后，已运行的模型不会自动更换；检查「下次启动模型」后点「重启模型」并确认。指定的路径无效不会自动替换或下载。自选模型会检查扩展名和 GGUF 文件头，是否能加载及支持工具调用取决于模型、模板与引擎。
- 下载代理仅用于依赖安装和模型下载，独立于网页搜索代理。留空直连，不使用系统代理。
- 上下文、线程、GPU 层数在助手下次启动模型时生效。保存不会重启已有服务。要立即应用，保存后点「重启模型」并确认，这会中断其他客户端对该服务的请求。
- 网页搜索代理默认留空，表示直接联网，不使用系统或环境变量代理。保存后从下一次搜索生效，不影响本地模型。只使用 Bing RSS。

## 构建与启动

在项目目录使用 Rust MSVC 工具链及 Windows SDK（含 `rc.exe`）。构建时将 `app.ico` 和程序版本信息嵌入 EXE，桌面快捷方式直接使用 EXE 的第一个图标：

```powershell
cargo test --locked
cargo build --release --locked
.\target\release\qwen-lite.exe
```

首次启动时，网页搜索和下载代理均为空，默认直连。后续启动使用已保存配置。可用 `--proxy <地址>` 临时覆盖网页搜索代理，点击保存时会一起写入。仅接受不含凭据、路径、查询参数或片段的 HTTP(S) 地址。

搜索结果卡片上的域名链接会在系统浏览器中打开，浏览器使用自己的代理设置。

PowerShell 执行组件编译时嵌入 EXE。交叉编译需安装对应的 Visual Studio C++ MSVC 目标工具链：

```powershell
rustup target add aarch64-pc-windows-msvc x86_64-pc-windows-msvc
cargo build --release --locked --target aarch64-pc-windows-msvc
cargo build --release --locked --target x86_64-pc-windows-msvc
```

准备发布包时，用 PowerShell 运行 `.\package.ps1`。可用 `-RedistRoot` 指定 Visual Studio 的 `VC\Redist\MSVC` 目录。脚本在 `target\packages` 生成两个架构的 ZIP 和 `SHA256SUMS.txt`，不上传或发布。分发前请确认符合 Microsoft Visual C++ 运行库再分发许可。

## 发布

将 `Cargo.toml` 和 `Cargo.lock` 中的版本更新并提交后，推送对应的 `v主版本.次版本.补丁版本` 标签（例如 `v0.1.0`）。[Windows Release](./.github/workflows/release.yml) 会在 Windows ARM64 和 x64 原生运行器上分别测试、打包。仅当标签与项目版本一致且两个架构都通过时，才创建同一个 GitHub Release，附带两个便携 ZIP 和 `SHA256SUMS.txt`。普通分支推送不会触发发布。

如需手动发布已有标签，在 Actions → Windows Release → Run workflow 中选择 `main`，填写尚未发布的版本标签。构建使用该标签的源码，不覆盖已发布版本。
