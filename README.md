# Rust LLM Lite Studio · Qwen 轻助手

Windows ARM64 / AMD64 原生桌面助手：本地对话、逐次审批的 PowerShell 命令、Bing 网页检索和本地总结。客户端采用 [MIT](./LICENSE) 许可证，不包含模型、推理引擎或个人配置。

## 首次安装

1. 从 [Releases](https://github.com/mayong43111/rust-llm-lite-studio/releases) 选择 Windows `arm64`（骁龙）或 `x64`（Intel / AMD）便携 ZIP，完整解压，保留同目录的 VC++ DLL，运行 `qwen-lite.exe`。也可按文末步骤自行构建。需 Windows 10/11、Direct3D 11、微软雅黑及相应显卡驱动，建议预留至少 8 GB 磁盘空间。
2. 首次启动进入「准备本地模型」，选择内置模型下载，或在「模型位置」浏览已有 `.gguf` 文件（也可填写绝对路径），点击「使用本地文件」。默认目录为 `%LOCALAPPDATA%\Programs\Qwen3-OpenCL\models`，也会复用 `%USERPROFILE%\.lmstudio\models\Mungert\Qwen3-8B-GGUF\Qwen3-8B-q4_0.gguf`，不要求安装 LM Studio。
3. 程序复用 `%ProgramFiles%\PowerShell\7\pwsh.exe` 和对应后端引擎。缺少时从 GitHub 官方 Release 下载 [PowerShell 7.6.7](https://github.com/PowerShell/PowerShell/releases/tag/v7.6.7) 便携版和 [llama.cpp b13559](https://github.com/ggml-org/llama.cpp/releases/tag/b13559)，校验后解压到 `%LOCALAPPDATA%\Programs\Qwen3-OpenCL`。不需要管理员权限，不全局修改 PATH，不安装驱动。第三方组件与模型遵循各自许可证。

## 模型管理

「发现模型」支持在 Hugging Face 或 ModelScope 输入名称（如 `Qwen3.5 27B`）、`作者/仓库名` 或公开仓库主页地址。选择版本、量化、可选视觉组件和下载目录，确认大小和路径后加入队列。下表仅为快捷推荐，不限制模型品牌、参数规模或量化。推荐标记参考当前可用内存和文件大小，不是性能保证；请为上下文和引擎预留空间。

- 仅下载有明确版本、大小和 SHA-256 的公开 GGUF，自动组合完整分片。暂不支持私有或需登录授权的仓库、Safetensors、ONNX 或执行仓库脚本。请自行核对发布者与许可；校验值来自所选站点，请仅配置可信镜像。
- 「下载任务」独立于聊天，逐个下载，支持暂停、继续、取消。暂停可能需等待网络读取结束；取消保留文件和断点。退出后任务保存在 `models.json`（AMD64 为 `models-x64.json`），下次手动继续。下载按来源、仓库、版本分目录，成功后加入模型库，不自动切换。
- 「我的模型 → 配置」可设置显示名、手动关联本地 mmproj、关闭工具调用或覆盖上下文、线程和 GPU 层数。启动参数及视觉变更需重启模型。图文与工具能力取决于模型、聊天模板、组件及 llama.cpp 的支持；同仓库组件也不保证匹配。
- 「我的模型 → 移除…」会在确认前列出文件和大小。正在运行的模型需先切换。仅永久删除本应用有下载记录且文件信息未变化的主模型、分片及未共享的关联视觉组件，不经过回收站。外部文件、复用的文件和旧版无法确认归属的模型只能隐藏，可用「恢复隐藏」重新显示。
- 版本列表和下载确认框会解释常见 GGUF 标记。`Q4_K_M` 表示以 4 位为主的 K 系列分块量化，中型配方；`Q8_0` 是传统 8 位量化，通常精度更高、体积更大。`BF16` 和 `F16` 都是 16 位浮点格式，前者数值范围更大，后者尾数精度更高。位宽不同于 `9B` 这样的模型参数量，实际内存占用还取决于上下文和引擎。

| 内置推荐 | 大小 |
| --- | ---: |
| [Qwen3 8B Q4_0](https://huggingface.co/Mungert/Qwen3-8B-GGUF)（默认） | 4.61 GB |
| [Qwen3.5 9B Q4_0](https://huggingface.co/unsloth/Qwen3.5-9B-GGUF) | 5.38 GB |
| [Qwen3-VL 8B Instruct Q4_K_M](https://huggingface.co/Qwen/Qwen3-VL-8B-Instruct-GGUF) | 5.03 GB |

下载前并行请求允许的线路上同一版本的前 512 KiB，检验区间、总大小和 GGUF 文件头，按实测吞吐量排序。下载失败则尝试下一个测速成功的源。网络中断后选同一版本和目录重试即可从 `.part` 续传。安装包和自动下载的模型都要通过大小和 SHA-256 校验。

Qwen3 8B 仅支持文字。Qwen3.5 9B 和 Qwen3-VL 8B 需要对应的视觉组件（约 918 MB / 752 MB）。保留内置权重文件名时，启动会复用并校验同目录或已安装的匹配组件。若缺少组件，可先进行文字对话，再通过「启用图片理解」确认下载并重启。以对话顶部服务实际报告的「图文」状态为准。

| Windows 架构 | llama.cpp 压缩包 | `%LOCALAPPDATA%\Programs\Qwen3-OpenCL` 下的目录 |
| --- | --- | --- |
| ARM64（骁龙 Adreno，默认 OpenCL） | `llama-b13559-bin-win-opencl-adreno-arm64.zip` | `llama-b13559-opencl` |
| ARM64（可选 CPU） | `llama-b13559-bin-win-cpu-arm64.zip` | `llama-b13559-cpu-arm64` |
| AMD64（Intel / AMD，默认 CPU） | `llama-b13559-bin-win-cpu-x64.zip` | `llama-x64` |
| AMD64（可选 Vulkan） | `llama-b13559-bin-win-vulkan-x64.zip` | `llama-b13559-vulkan-x64` |

在「设置」切换后端，保存并重启模型，缺少的引擎包会自动下载。AMD64 GPU 需支持 Vulkan 的驱动，程序指定 `Vulkan0`。ARM64 非 Adreno 设备或没有 GPU 驱动时请选择 CPU。CPU 模式始终禁用 GPU 卸载。

## 使用

每次启动或重启 llama-server 时由系统在 `127.0.0.1` 动态分配空闲端口，端口冲突最多尝试 5 次。实际地址可在「设置 → 运行信息」查看。退出助手不关闭共享模型；重新打开会核验进程、监听端口和权重后复用运行中的服务。重复打开会激活已有窗口。

界面使用 [GPUI Kit 和 GPUI Component](https://github.com/longbridge/gpui-kit)，读取 Windows 系统字体。Enter 发送，Shift + Enter 换行。示例只填入草稿。

左侧「对话」进入聊天，侧栏底部可以重新连接。发送后点击「停止」可取消当前模型请求或联网检索，不关闭模型服务。已生成的部分保留在会话中，不作为完整问答发给模型。中断或报错的助手回复仍按 Markdown 渲染；消息旁的「复制」保留 Markdown 原文。

新消息显示本地时间。回复下方实时显示 llama.cpp 报告的生成速度（tokens/s），完成后显示整轮耗时（包含搜索等等待）。旧消息和引擎未提供的数据不补估。

点击输入框下方的「＋」、拖入文件或粘贴剪贴板图片，点击缩略图查看大图，发送前用 × 移除。每条最多 3 张 PNG、JPEG 或 WebP；单个文件最多 20 MiB、3200 万像素。图片会转成最长边不超过 1536 像素的 JPEG 副本，随草稿和消息保存在本地会话文件，不改变原文件。只发图时默认请求描述图片。图片数据仅发给本机模型；模型生成的搜索词仍可能包含图片信息。图文上下文优先保留最近的整轮图片，合计最多 3 张；纯文本模型仅使用历史文字。

左侧可新建或切换会话。点击会话右侧的「⋯」可重命名或删除该会话，删除需确认。清空对话只影响当前会话。生成回复或等待命令审批时不能切换。会话、草稿、搜索结果和命令记录以明文保存在 `%LOCALAPPDATA%\Programs\Qwen3-OpenCL\Rust` 的 `sessions.json`（ARM64）或 `sessions-x64.json`（AMD64）。重开后恢复上次选中的会话，不恢复待执行任务或审批权限。请注意本地文件可能包含敏感内容。

向上翻阅对话时，输入框右下方的「回到最新」可以跳到最后一条消息。待审批命令固定在对话区下方。

左侧「运行控制台」显示由新版助手启动的 llama-server 的标准输出和错误，及日志里最近一次生成速度（不含提示词处理）。可在推理时切换、筛选、暂停刷新或复制筛选结果。暂停不影响推理。打开控制台时每 0.5 秒检查一次，显示最近 64 KiB，长行可横向滚动。

控制台用黄色标记警告、红色标记错误、绿色标记推理计时。刷新时若日志无法读取，会清除旧内容及速度。原始日志可能含本机路径和请求信息，复制前请核对。日志文件 `%LOCALAPPDATA%\Programs\Qwen3-OpenCL\llama-console.log` 在模型运行期间会增长，最后一个文件句柄关闭时由 Windows 删除。重开助手可继续读取同一模型的日志；外部启动的模型无法补读输出。

助手使用 llama.cpp 的 OpenAI 兼容 Function Calling 接口。上下文仅取自当前会话已完成的问答，不回传命令和执行结果。每次请求用运行中模型的模板和分词器计算 token 数，预留回复空间，超出容量时从最旧的完整问答开始移除，不删除本地记录。不注入系统提示词，不按关键词分流，不依赖 MCP。模型决定直接回答、联网搜索或提交命令。

- **`web_search`**：每次调用可并行查询 1–2 组关键词。Bing RSS 结果按原顺序交替合并、去重，每次调用最多返回 5 条标题、链接和摘要，不做相关性评分或引用检查。模型自行决定是否再查，每条用户消息最多发出 3 次查询（并行两组计两次），用完后不再提供工具。界面累积展示实际查询、结果及错误。搜索结果可能不相关，点击链接可核实原文。
- **`shell`**：提交单行 PowerShell 7 命令。检查语法后在消息下方逐次审批，Esc 拒绝。点击「允许执行一次」后以当前用户权限在用户主目录执行，120 秒超时，长输出会截断。语法检查不是沙箱，请核对命令、路径和参数。

模型生成的搜索词可能包含前文信息，会直接发给 Bing。请勿在对话中输入敏感内容。指定代理不可用时显示错误，不回退直连。

## 设置

在左侧「设置」中切换「运行信息」「推理与引擎」「网络与镜像」。点击路径查看全文，推理参数支持拖动滑块或直接输入数值。「保存设置」写入 `%LOCALAPPDATA%\Programs\Qwen3-OpenCL\Rust` 下的 `settings.json`（ARM64）或 `settings-x64.json`（AMD64）。「恢复默认」只修改草稿，需再保存。

- 温度、Top P、回复上限从下一次模型请求开始应用。
- 「当前运行」显示连接时核实的模型与引擎完整路径、量化、上下文和可读取的启动参数，可复制路径。下方可查看下次启动的模型、引擎、PowerShell 和设置文件位置。
- 点击输入框下方工具栏中的模型名，向上展开本地模型列表。可直接选择模型，或进入「管理模型与下载」。确认切换会重启共享服务，保留当前会话与草稿，成功后记住选择。
- 「模型管理 → 模型位置」可设置通用目录，点击「保存目录」后递归发现其中的 GGUF。应用默认模型目录、LM Studio 目录和各独立目录也会扫描；同一路径只显示一次，跳过目录联接、`mmproj` 和带 `.aria2` 断点的文件。外部新增文件后可点击「刷新」。
- 点击内置模型卡片的「通用目录」或「独立目录」，可为该模型指定查找和下载位置。留空或「恢复继承」并保存即可重新使用通用目录。修改目录不搬动文件，也不重启当前服务；手动指定的 GGUF 文件优先。
- 「模型管理」可选择内置模型并更改下载目录，或浏览、填写已有 GGUF 的绝对路径。自选下载目录按文件名复用已有权重，不移动原文件。缺少内置模型时点「下载」并确认，下载成功后再重启服务。指定本地文件无效时不会改为下载。自选模型能否加载及使用工具取决于模型、模板与引擎。
- 「设置 → 网络与镜像」：Hugging Face 可自动尝试官方、HF-Mirror 和自定义 HTTPS 镜像，也可仅用官方、仅镜像或仅自定义。ModelScope 是独立来源，不跨站续传。测试线路会分别请求搜索、文件清单和小段模型数据；部分镜像仅支持文件下载。查询失败时显示同来源、同线路配置下的本地 `catalog-cache` 缓存及时间。
- 模型代理与网页搜索代理独立，留空直连，不读取系统代理。可选全部直连、仅元数据走代理、全部使用代理或自动尝试。填写代理并选「全部使用代理」时不回退直连；仅在允许直连的模式下直接访问。修改后保存，下一次查询、下载或继续时生效。
- 上下文、线程、GPU 层数在助手下次启动模型时生效。保存不会重启已有服务。要立即应用，保存后点「重启模型」并确认，这会中断其他客户端对该服务的请求。
- 网页搜索代理默认留空，表示直接联网，不使用系统或环境变量代理。保存后从下一次搜索生效，不影响本地模型。只使用 Bing RSS。

## 构建与启动

在项目目录使用 rustup、Rust 1.100.1 MSVC 工具链及 Windows SDK（含 `rc.exe`）。`rust-toolchain.toml` 只为该项目选择工具链。构建时将 `app.ico` 和程序版本信息嵌入 EXE，桌面快捷方式直接使用 EXE 的第一个图标：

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
