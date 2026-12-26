use crate::engine::{Engine, PLE_Q4, PLE_Q8, STRATA_REPO, is_ple};
use crate::settings::{Settings, save_json};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
    time::Duration,
};
use url::Url;

const HF: &str = "https://huggingface.co";
const MIRROR: &str = "https://hf-mirror.com";
const MS: &str = "https://modelscope.cn";

pub mod removal;

pub const QUANT_GUIDE: &str = "Q 表示量化，数字是大致位宽，不是参数量。同一模型通常位宽越低越省内存，越高越接近原精度。K 是分块量化系列，S / M / L 表示小、中、大配方，不是模型大小。";

pub fn precision(name: &str) -> Option<String> {
    let name = name.rsplit(['/', '\\']).next()?.to_ascii_uppercase();
    let tokens: Vec<_> = name.split(|c: char| !c.is_ascii_alphanumeric()).collect();
    for (i, &token) in tokens.iter().enumerate().rev() {
        let text = match token {
            "BF16" => "BF16 · 16 位脑浮点，数值范围比 FP16 大，通常比量化版更占内存",
            "F16" | "FP16" => "FP16 · 16 位半精度浮点，常用于视觉组件，体积与 BF16 相近",
            "F32" | "FP32" => "FP32 · 32 位单精度浮点，体积约为 FP16 的两倍",
            "Q2" | "Q3" | "Q4" | "Q5" | "Q6" | "Q8" => {
                let bits = &token[1..];
                let suffix = match tokens.get(i + 1).copied() {
                    Some("K") => match tokens.get(i + 2).copied() {
                        Some("S") => "_K_S · 分块量化，小型配方",
                        Some("M") => "_K_M · 分块量化，中型配方，兼顾体积与精度",
                        Some("L") => "_K_L · 分块量化，大型配方，偏重精度",
                        _ => "_K · 分块量化",
                    },
                    Some("0") => "_0 · 传统量化，0 是格式编号",
                    Some("1") => "_1 · 传统量化，1 是格式编号",
                    _ => " · 量化权重",
                };
                let tradeoff = match token {
                    "Q2" | "Q3" => "更省内存，精度损失可能较大",
                    "Q8" => "精度通常较高，比 Q4 更占内存",
                    _ => "实际占用还包括分块参数等开销",
                };
                return Some(format!("{token}{suffix}（约 {bits} 位，{tradeoff}）"));
            }
            _ => continue,
        };
        return Some(text.into());
    }
    None
}

pub fn memory() -> std::io::Result<(u64, u64)> {
    use winapi::um::sysinfoapi::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok((status.ullTotalPhys, status.ullAvailPhys))
}

pub fn size_label(bytes: u64) -> String {
    if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MiB", bytes as f64 / 1048576.)
    } else {
        format!("{:.2} GiB", bytes as f64 / 1073741824.)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Route {
    #[default]
    Auto,
    Official,
    Mirrors,
    Custom,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProxyMode {
    Direct,
    Metadata,
    #[default]
    All,
    Auto,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Network {
    pub route: Route,
    pub proxy_mode: ProxyMode,
    pub mirrors: Vec<String>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Provider {
    #[default]
    HuggingFace,
    ModelScope,
}
impl Provider {
    pub fn label(self) -> &'static str {
        match self {
            Self::HuggingFace => "Hugging Face",
            Self::ModelScope => "ModelScope",
        }
    }
}

impl Network {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.route != Route::Custom || !self.mirrors.is_empty(),
            "请填写指定镜像地址"
        );
        ensure!(self.mirrors.len() <= 8, "最多配置 8 个镜像");
        for s in &self.mirrors {
            let u = Url::parse(s).context("镜像地址格式错误")?;
            ensure!(
                !u.host_str()
                    .is_some_and(|h| h.trim_end_matches('.') == "huggingface.co"),
                "官方站点不是镜像，请通过线路策略选择官方站点"
            );
            ensure!(
                u.scheme() == "https"
                    && u.has_host()
                    && u.username().is_empty()
                    && u.password().is_none()
                    && u.query().is_none()
                    && u.fragment().is_none()
                    && u.port() != Some(0),
                "镜像必须是无凭据、查询参数或片段的 HTTPS 地址"
            );
        }
        Ok(())
    }
    pub fn hosts(&self, provider: Provider) -> Vec<&str> {
        if provider == Provider::ModelScope {
            return vec![MS];
        }
        let mut hosts = vec![];
        if matches!(self.route, Route::Auto | Route::Official) {
            hosts.push(HF);
        }
        if matches!(self.route, Route::Auto | Route::Mirrors) {
            hosts.push(MIRROR);
        }
        if self.route != Route::Official {
            for host in &self.mirrors {
                if !hosts.contains(&host.as_str()) {
                    hosts.push(host);
                }
            }
        }
        hosts
    }
    pub fn proxies<'a>(&self, proxy: &'a str, metadata: bool) -> Vec<&'a str> {
        match self.proxy_mode {
            ProxyMode::Direct => vec![""],
            ProxyMode::Metadata if !metadata => vec![""],
            ProxyMode::Auto if !proxy.is_empty() => vec!["", proxy],
            _ => vec![proxy],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct File {
    pub name: String,
    pub size: u64,
    pub hash: String,
}
impl File {
    pub fn vision(&self) -> bool {
        self.name.to_ascii_lowercase().contains("mmproj")
    }
    fn validate(&self) -> Result<()> {
        ensure!(
            safe_path(&self.name)
                && (self.name.to_ascii_lowercase().ends_with(".gguf")
                    || Engine::Strata.accepts(Path::new(&self.name))),
            "不支持的模型路径：{}",
            self.name
        );
        ensure!(
            self.size >= 4
                && self.hash.len() == 64
                && self.hash.bytes().all(|b| b.is_ascii_hexdigit()),
            "缺少可信的长度或 SHA-256：{}",
            self.name
        );
        Ok(())
    }
}

fn safe_path(path: &str) -> bool {
    path.len() <= 512
        && path.split('/').all(|s| {
            let stem = s
                .split('.')
                .next()
                .unwrap_or_default()
                .trim_end()
                .to_ascii_uppercase();
            !s.is_empty()
                && !s.ends_with(['.', ' '])
                && !s.starts_with('.')
                && !s
                    .chars()
                    .any(|c| c.is_control() || "\\:*?\"<>|".contains(c))
                && !matches!(
                    stem.as_str(),
                    "NUL" | "CON" | "PRN" | "AUX" | "CONIN$" | "CONOUT$"
                )
                && !(stem.len() >= 4
                    && (stem.starts_with("COM") || stem.starts_with("LPT"))
                    && stem[3..].chars().all(|c| c.is_numeric()))
        })
}
fn valid_repo(id: &str) -> bool {
    id.split('/').count() == 2
        && safe_path(id)
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-._/".contains(&c))
}
fn revision(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|c| c.is_ascii_hexdigit())
}
pub fn managed_path(path: &Path) -> bool {
    path.ancestors().any(|dir| {
        dir.file_name()
            .and_then(|s| s.to_str())
            .is_some_and(revision)
            && dir
                .ancestors()
                .nth(3)
                .and_then(Path::file_name)
                .is_some_and(|s| {
                    [Provider::HuggingFace, Provider::ModelScope]
                        .iter()
                        .any(|p| s.eq_ignore_ascii_case(p.label()))
                })
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Repo {
    pub provider: Provider,
    pub id: String,
    pub revision: String,
    pub variants: Vec<Vec<File>>,
    pub projectors: Vec<File>,
    pub skipped: usize,
}
// Split GGUF is loaded via the first shard, with all siblings beside it.
pub fn shard(name: &str) -> Option<(&str, usize, usize)> {
    let (stem, ext) = name.rsplit_once('.')?;
    if !ext.eq_ignore_ascii_case("gguf") {
        return None;
    }
    let (part, total) = stem.rsplit_once("-of-")?;
    let (base, index) = part.rsplit_once('-')?;
    if index.len() != 5 || total.len() != 5 {
        return None;
    }
    Some((base, index.parse().ok()?, total.parse().ok()?))
}

impl Repo {
    pub fn recommended(&self, budget: u64) -> Option<usize> {
        self.variants
            .iter()
            .enumerate()
            .filter(|(_, files)| {
                files.iter().map(|f| f.size).fold(0u64, u64::saturating_add) <= budget
            })
            .min_by_key(|(_, files)| {
                let name = files[0].name.to_ascii_uppercase();
                ["Q4_K_M", "Q4_0", "Q5_K_M", "Q8_0", "Q3_K_M"]
                    .iter()
                    .position(|q| name.contains(q))
                    .unwrap_or(usize::MAX)
            })
            .filter(|(_, files)| files[0].name.to_ascii_uppercase().contains('Q'))
            .map(|(i, _)| i)
    }
    fn parse(
        engine: Engine,
        provider: Provider,
        id: String,
        rev: String,
        rows: &[Value],
    ) -> Result<Self> {
        ensure!(
            valid_repo(&id) && revision(&rev),
            "仓库或版本无效，无法固定下载版本"
        );
        let mut repo = Self {
            provider,
            id,
            revision: rev,
            variants: vec![],
            projectors: vec![],
            skipped: 0,
        };
        let mut groups = std::collections::BTreeMap::new();
        let mut components = Vec::new();
        for row in rows {
            let (name, size, hash) = match provider {
                Provider::HuggingFace => (&row["rfilename"], &row["size"], &row["lfs"]["sha256"]),
                Provider::ModelScope => (&row["Path"], &row["Size"], &row["Sha256"]),
            };
            let Some(name) = name.as_str().filter(|n| match engine {
                Engine::Llama => n.to_ascii_lowercase().ends_with(".gguf") && !is_ple(n),
                Engine::Strata => {
                    Engine::Strata.accepts(Path::new(n))
                        || Path::new(n).file_name().is_some_and(|s| {
                            s.eq_ignore_ascii_case(PLE_Q4) || s.eq_ignore_ascii_case(PLE_Q8)
                        })
                }
            }) else {
                continue;
            };
            let file = File {
                name: name.into(),
                size: size.as_u64().unwrap_or_default(),
                hash: hash.as_str().unwrap_or_default().to_ascii_lowercase(),
            };
            if file.validate().is_err() {
                repo.skipped += 1;
                continue;
            }
            if engine == Engine::Strata && is_ple(name) {
                components.push(file);
            } else if let Some((key, _, n)) = shard(name) {
                groups.entry((key, n)).or_insert_with(Vec::new).push(file);
            } else if file.vision() {
                repo.projectors.push(file);
            } else {
                repo.variants.push(vec![file]);
            }
        }
        for ((_, n), mut files) in groups {
            files.sort_by(|a, b| a.name.cmp(&b.name));
            if files.len() == n
                && files
                    .iter()
                    .enumerate()
                    .all(|(i, f)| !f.vision() && shard(&f.name).is_some_and(|(_, k, _)| k == i + 1))
            {
                repo.variants.push(files);
            } else {
                repo.skipped += files.len();
            }
        }
        if engine == Engine::Strata {
            components.sort_by_key(|f| !f.name.to_ascii_lowercase().ends_with("ple-q4.gguf"));
            repo.variants.retain_mut(|files| {
                if let Some(ple) = components.iter().find(|p| paired_ple(&files[0], p)) {
                    files.push(ple.clone());
                    true
                } else {
                    repo.skipped += 1;
                    false
                }
            });
            ensure!(
                !repo.variants.is_empty(),
                "没有支持的 Qwen4 Compact、Balanced 或 Ultra 主模型与同目录 PLE 组件，请检查版本和 SHA-256。"
            );
        }
        ensure!(
            !repo.variants.is_empty(),
            "没有完整且有 SHA-256 的 GGUF 主模型（跳过 {} 个文件）。请选择 GGUF 版本的仓库。",
            repo.skipped
        );
        repo.variants
            .sort_by_key(|files| files.iter().map(|f| f.size).fold(0u64, u64::saturating_add));
        Ok(repo)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Catalog {
    Results(Provider, Vec<String>),
    Details(Repo),
}

fn get(client: &reqwest::blocking::Client, url: Url) -> Result<Value> {
    let mut data = Vec::new();
    client
        .get(url)
        .timeout(Duration::from_secs(12))
        .send()?
        .error_for_status()?
        .take(16 * 1024 * 1024)
        .read_to_end(&mut data)?;
    serde_json::from_slice(&data).context("不是有效的仓库 JSON，镜像可能不支持此接口")
}

fn lookup(
    client: &reqwest::blocking::Client,
    host: &str,
    provider: Provider,
    query: &str,
    engine: Engine,
) -> Result<Catalog> {
    let hf = provider == Provider::HuggingFace;
    if valid_repo(query) {
        let api = format!("{host}/api/v1/models/{query}");
        let repo = if hf {
            let info = get(
                client,
                Url::parse(&format!("{host}/api/models/{query}?blobs=true"))?,
            )?;
            ensure!(
                info["id"]
                    .as_str()
                    .is_some_and(|id| id.eq_ignore_ascii_case(query)),
                "仓库 ID 不匹配"
            );
            Repo::parse(
                engine,
                provider,
                query.into(),
                info["sha"].as_str().context("缺少版本号")?.into(),
                info["siblings"].as_array().context("没有文件清单")?,
            )?
        } else {
            let refs = get(client, Url::parse(&format!("{api}/revisions"))?)?;
            let branches = refs["Data"]["RevisionMap"]["Branches"]
                .as_array()
                .context("无法读取 ModelScope 分支")?;
            let rev = branches
                .iter()
                .find(|b| b["Revision"] == "master" || b["Revision"] == "main")
                .or_else(|| branches.first())
                .and_then(|b| b["Sha"].as_str())
                .filter(|s| revision(s))
                .context("无可用版本")?;
            let info = get(
                client,
                Url::parse(&format!("{api}/repo/files?Revision={rev}&Recursive=true"))?,
            )?;
            Repo::parse(
                engine,
                provider,
                query.into(),
                rev.into(),
                info["Data"]["Files"].as_array().context("没有文件清单")?,
            )?
        };
        return Ok(Catalog::Details(repo));
    }
    let mut url = Url::parse(&format!(
        "{host}/{}",
        if hf {
            "api/models"
        } else {
            "openapi/v1/models"
        }
    ))?;
    let term = if engine == Engine::Strata && !query.to_ascii_lowercase().contains("strata") {
        format!("{query}-Strata")
    } else {
        query.to_owned()
    };
    url.query_pairs_mut().append_pair("search", &term);
    if engine == Engine::Llama {
        url.query_pairs_mut()
            .append_pair(if hf { "filter" } else { "filter.library" }, "gguf");
    }
    if hf {
        url.query_pairs_mut()
            .append_pair("sort", "downloads")
            .append_pair("limit", "50");
    } else {
        url.query_pairs_mut().append_pair("page_size", "50");
    }
    let data = get(client, url)?;
    let rows = if hf { &data } else { &data["data"]["models"] };
    let ids = rows
        .as_array()
        .context("镜像不支持模型搜索")?
        .iter()
        .filter(|r| r["private"] != true && r["gated"] != true)
        .filter_map(|r| r["id"].as_str())
        .filter(|id| valid_repo(id))
        .filter(|id| id.to_ascii_lowercase().contains("strata") == (engine == Engine::Strata))
        .take(50)
        .map(String::from)
        .collect();
    Ok(Catalog::Results(provider, ids))
}

fn normalize(mut provider: Provider, raw: &str) -> Result<(Provider, String)> {
    let raw = raw.trim().trim_end_matches('/');
    ensure!(
        !raw.is_empty() && raw.len() <= 256,
        "请输入模型名称或仓库 ID"
    );
    let query = if raw.contains("://") {
        let url = Url::parse(raw)?;
        let host = url.host_str().context("地址缺少主机")?;
        let path = url.path().trim_matches('/');
        match host {
            "huggingface.co" | "hf-mirror.com" => {
                provider = Provider::HuggingFace;
                path
            }
            "modelscope.cn" | "www.modelscope.cn" | "modelscope.ai" => {
                provider = Provider::ModelScope;
                path.strip_prefix("models/").unwrap_or(path)
            }
            _ => bail!("仅支持 Hugging Face、HF-Mirror 或 ModelScope 仓库地址"),
        }
        .to_owned()
    } else {
        raw.split_whitespace().collect::<Vec<_>>().join("-")
    };
    ensure!(
        !(raw.contains('/') && !valid_repo(&query)),
        "请填写完整的 发布者/仓库名，不要包含文件路径"
    );
    Ok((provider, query))
}

pub fn discover(s: &Settings, provider: Provider, raw: &str) -> Result<(Catalog, String)> {
    let (provider, query) = normalize(provider, raw)?;
    let key = format!(
        "{:x}",
        Sha256::digest(format!(
            "{:?}:{provider:?}:{:?}:{query}",
            s.engine,
            s.network.hosts(provider)
        ))
    );
    let cache = Settings::path()?
        .with_file_name("catalog-cache")
        .join(format!("{key}.json"));
    discover_cached(s, provider, query, cache)
}

fn discover_cached(
    s: &Settings,
    provider: Provider,
    query: String,
    cache: PathBuf,
) -> Result<(Catalog, String)> {
    let mut errors = vec![];
    for host in s.network.hosts(provider) {
        for proxy in s.network.proxies(&s.download_proxy, true) {
            let route = format!(
                "{host} · {}",
                if proxy.is_empty() { "直连" } else { "代理" }
            );
            match crate::install::client(proxy)
                .and_then(|client| lookup(&client, host, provider, &query, s.engine))
            {
                Ok(data) => {
                    let mut status = format!("{route} · {query}");
                    if let Err(e) = save_json(cache, &data) {
                        status.push_str(&format!(" · 缓存失败：{e:#}"));
                    }
                    return Ok((data, status));
                }
                Err(e) => errors.push(format!("{route}：{e:#}")),
            }
        }
    }
    let error = errors.join("\n");
    if cache.try_exists()? {
        let cached: Catalog = serde_json::from_slice(&fs::read(&cache)?)?;
        if let Catalog::Details(repo) = &cached {
            ensure!(
                repo.provider == provider
                    && repo.id == query
                    && revision(&repo.revision)
                    && !repo.variants.is_empty()
                    && repo.variants.iter().all(|files| {
                        files
                            .first()
                            .is_some_and(|f| s.engine.accepts(Path::new(&f.name)))
                            && (s.engine != Engine::Strata
                                || (files.len() == 2 && paired_ple(&files[0], &files[1])))
                    }),
                "无效的仓库缓存"
            );
        }
        let date = jiff::Timestamp::try_from(cache.metadata()?.modified()?)?
            .to_zoned_datetime(jiff::tz::TimeZone::system());
        return Ok((
            cached,
            format!(
                "网络不可用，显示 {} 的缓存 · {query}\n{error}",
                date.strftime("%Y-%m-%d %H:%M")
            ),
        ));
    }
    bail!("访问仓库失败，请检查网络与镜像：\n{error}")
}

pub fn download_url(
    host: &str,
    provider: Provider,
    id: &str,
    rev: &str,
    file: &str,
) -> Result<String> {
    ensure!(
        valid_repo(id) && revision(rev) && safe_path(file),
        "仓库路径无效"
    );
    let prefix = if provider == Provider::ModelScope {
        "models/"
    } else {
        ""
    };
    let mut url = Url::parse(&format!("{host}/{prefix}{id}/resolve/{rev}"))?;
    url.path_segments_mut()
        .map_err(|_| anyhow::anyhow!("镜像地址无效"))?
        .extend(file.split('/'));
    Ok(url.into())
}

fn paired_ple(main: &File, ple: &File) -> bool {
    let path = Path::new(&ple.name);
    path.parent() == Path::new(&main.name).parent()
        && path
            .file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case(PLE_Q4) || s.eq_ignore_ascii_case(PLE_Q8))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Plan {
    pub provider: Provider,
    pub id: String,
    pub revision: String,
    pub root: PathBuf,
    pub files: Vec<File>,
}
impl Plan {
    pub fn validate(&self) -> Result<u64> {
        ensure!(
            valid_repo(&self.id) && revision(&self.revision) && self.root.is_absolute(),
            "无效的下载计划"
        );
        ensure!(
            self.files.first().is_some_and(|f| !f.vision()),
            "缺少模型权重"
        );
        let mut names = std::collections::HashSet::new();
        let strata = Engine::Strata.accepts(Path::new(&self.files[0].name));
        if strata {
            ensure!(
                self.files.len() == 2 && paired_ple(&self.files[0], &self.files[1]),
                "Strata 下载计划必须包含对应的 PLE 组件"
            );
        } else {
            ensure!(
                self.files
                    .iter()
                    .all(|f| f.name.to_ascii_lowercase().ends_with(".gguf")),
                "GGUF 下载计划不能混入其他格式"
            );
        }
        let weights =
            self.files.len() - usize::from(strata || self.files.last().is_some_and(File::vision));
        let first = shard(&self.files[0].name);
        for (i, file) in self.files[..weights].iter().enumerate() {
            ensure!(
                !file.vision()
                    && match first {
                        Some((base, _, _)) => shard(&file.name) == Some((base, i + 1, weights)),
                        None => weights == 1,
                    },
                "下载计划包含不完整的分片或多个主模型"
            );
        }
        let mut size = 0u64;
        for f in &self.files {
            f.validate()?;
            ensure!(names.insert(f.name.to_lowercase()), "文件名冲突");
            size = size.checked_add(f.size).context("文件大小溢出")?;
        }
        Ok(size)
    }
    pub fn dir(&self) -> PathBuf {
        self.root
            .join(self.provider.label())
            .join(&self.id)
            .join(&self.revision)
    }
    pub fn model(&self) -> PathBuf {
        self.dir().join(&self.files[0].name)
    }
    pub fn vision(&self) -> Option<PathBuf> {
        self.files
            .iter()
            .find(|f| f.vision())
            .map(|f| self.dir().join(&f.name))
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Library {
    #[serde(default)]
    pub hidden: Vec<PathBuf>,
    pub installed: Vec<Plan>,
    pub pending: Vec<Plan>,
    #[serde(default)]
    pub profiles: std::collections::BTreeMap<PathBuf, Profile>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub projector: Option<PathBuf>,
    pub text_only: bool,
    pub no_tools: bool,
    pub context: Option<u32>,
    pub threads: Option<u32>,
    pub layers: Option<u32>,
}
impl Library {
    pub fn hidden(&self, path: &Path) -> bool {
        self.hidden.iter().any(|p| removal::same(p, path))
    }
    fn path() -> Result<PathBuf> {
        Ok(
            Settings::path()?.with_file_name(if cfg!(target_arch = "x86_64") {
                "models-x64.json"
            } else {
                "models.json"
            }),
        )
    }
    pub fn load() -> Result<Self> {
        let data = match fs::read(Self::path()?) {
            Ok(bytes) => serde_json::from_slice::<Self>(&bytes)?,
            Err(e) if e.kind() == ErrorKind::NotFound => Self::default(),
            Err(e) => return Err(e.into()),
        };
        for plan in data.installed.iter().chain(&data.pending) {
            plan.validate()?;
        }
        Ok(data)
    }
    pub fn save(&self) -> Result<()> {
        save_json(Self::path()?, self)
    }
    pub fn find(&self, path: &Path) -> Option<&Plan> {
        self.installed
            .iter()
            .find(|p| removal::same(&p.model(), path))
    }
    pub fn profile(&self, path: &Path) -> Option<&Profile> {
        self.profiles.get(path).or_else(|| {
            self.profiles
                .iter()
                .find(|(p, _)| removal::same(p, path))
                .map(|(_, v)| v)
        })
    }
    pub fn projector(&self, path: &Path) -> Option<PathBuf> {
        if let Some(profile) = self.profile(path) {
            if profile.text_only {
                return None;
            }
            if profile.projector.is_some() {
                return profile.projector.clone();
            }
        }
        self.find(path).and_then(Plan::vision)
    }
    pub fn overrides_vision(&self, path: &Path) -> bool {
        self.find(path).is_some()
            || self
                .profile(path)
                .is_some_and(|p| p.text_only || p.projector.is_some())
    }
}

pub fn test_routes(settings: &Settings) -> String {
    let mut lines = vec![];
    for provider in [Provider::HuggingFace, Provider::ModelScope] {
        for host in settings.network.hosts(provider) {
            for proxy in settings.network.proxies(&settings.download_proxy, true) {
                let result = (|| -> Result<String> {
                    let c = crate::install::client(proxy)?;
                    let now = std::time::Instant::now();
                    let (term, repo) = match settings.engine {
                        Engine::Llama => ("Qwen3-8B", "Qwen/Qwen3-8B-GGUF"),
                        Engine::Strata => ("Qwen4-35B-A3B", STRATA_REPO),
                    };
                    let search = lookup(&c, host, provider, term, settings.engine);
                    let details = lookup(&c, host, provider, repo, settings.engine);
                    Ok(format!(
                        "搜索 {} · 文件清单 {} · {} ms",
                        if search.is_ok() { "✓" } else { "×" },
                        if details.is_ok() { "✓" } else { "×" },
                        now.elapsed().as_millis()
                    ))
                })();
                lines.push(format!(
                    "{host} · {} · {}",
                    if proxy.is_empty() { "直连" } else { "代理" },
                    result.unwrap_or_else(|e| format!("{e:#}"))
                ));
            }
            for proxy in settings.network.proxies(&settings.download_proxy, false) {
                let result = (|| -> Result<f64> {
                    if settings.engine == Engine::Strata {
                        let c = crate::install::client(proxy)?;
                        let Catalog::Details(repo) =
                            lookup(&c, host, provider, STRATA_REPO, settings.engine)?
                        else {
                            bail!("未找到 Strata 仓库");
                        };
                        let file = &repo.variants[0][0];
                        return crate::install::probe(
                            &c,
                            &download_url(host, provider, &repo.id, &repo.revision, &file.name)?,
                            file.size,
                        );
                    }
                    let revision = if provider == Provider::HuggingFace {
                        "f982a07559d4a2f6c8744d840bf6fccab30eea96"
                    } else {
                        "9837f991e156bf8135941d367244c34de5807b73"
                    };
                    let (repo, file, size) = if provider == Provider::HuggingFace {
                        (
                            "Qwen/Qwen3-VL-8B-Instruct-GGUF",
                            "Qwen3VL-8B-Instruct-Q4_K_M.gguf",
                            5027784800,
                        )
                    } else {
                        ("Qwen/Qwen3-8B-GGUF", "Qwen3-8B-Q4_K_M.gguf", 5027783488)
                    };
                    crate::install::probe(
                        &crate::install::client(proxy)?,
                        &download_url(host, provider, repo, revision, file)?,
                        size,
                    )
                })();
                lines.push(format!(
                    "{host} · {} · Range {}",
                    if proxy.is_empty() { "直连" } else { "代理" },
                    result
                        .map(|v| format!("{v:.2} MiB/s"))
                        .unwrap_or_else(|e| format!("{e:#}"))
                ));
            }
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn explains_precision_not_model_size_or_folder() {
        assert!(
            precision("Qwen3.5-9B-Q4_K_M-00001-of-00003.gguf")
                .unwrap()
                .contains("中型")
        );
        assert!(precision("mmproj.q8_0.gguf").unwrap().contains("8 位"));
        assert!(precision("mmproj-bf16.gguf").unwrap().contains("脑浮点"));
        assert!(precision("Q4_K_M/Qwen3-8B.gguf").is_none());
        assert!(precision("model-IQ4_XS.gguf").is_none());
    }

    #[test]
    fn repository_input_and_routes_do_not_bypass_policy() -> Result<()> {
        assert_eq!(
            normalize(Provider::HuggingFace, "Qwen3.5 27B")?.1,
            "Qwen3.5-27B"
        );
        assert_eq!(
            normalize(
                Provider::HuggingFace,
                "https://modelscope.cn/models/acme/test-70B-GGUF"
            )?,
            (Provider::ModelScope, "acme/test-70B-GGUF".into())
        );
        assert!(normalize(Provider::HuggingFace, "https://other.invalid/models/a/b").is_err());
        let mut net = Network {
            route: Route::Custom,
            mirrors: vec!["https://example.org/hub".into()],
            proxy_mode: ProxyMode::All,
        };
        net.validate()?;
        assert_eq!(
            net.hosts(Provider::HuggingFace),
            ["https://example.org/hub"]
        );
        assert_eq!(net.hosts(Provider::ModelScope), [MS]);
        assert_eq!(net.proxies("proxy", false), ["proxy"]);
        net.proxy_mode = ProxyMode::Metadata;
        assert_eq!(net.proxies("proxy", true), ["proxy"]);
        assert_eq!(net.proxies("proxy", false), [""]);
        net.mirrors = vec!["https://user:secret@example.org".into()];
        assert!(net.validate().is_err());
        Ok(())
    }
    #[test]
    fn offline_search_reports_cache_age_and_rejects_invalid_details() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let cache = temp.path().join("results.json");
        let provider = Provider::HuggingFace;
        let s = Settings {
            download_proxy: "http://[invalid".into(),
            network: Network {
                route: Route::Official,
                ..Default::default()
            },
            ..Default::default()
        };
        save_json(
            cache.clone(),
            &Catalog::Results(provider, vec!["org/test".into()]),
        )?;
        let (data, msg) = discover_cached(&s, provider, "test".into(), cache.clone())?;
        assert!(matches!(data,Catalog::Results(_,ids) if ids==["org/test"]));
        assert!(msg.contains("缓存") && msg.contains("代理"));
        let broken = Repo {
            provider,
            id: "org/test".into(),
            revision: "bad".into(),
            variants: vec![vec![]],
            projectors: vec![],
            skipped: 0,
        };
        save_json(cache.clone(), &Catalog::Details(broken))?;
        assert!(discover_cached(&s, provider, "org/test".into(), cache).is_err());
        Ok(())
    }
    #[test]
    fn catalog_separates_strata_weights_from_gguf_and_components() -> Result<()> {
        let file = |name: &str| json!({"Path":name,"Size":100,"Sha256":"a".repeat(64)});
        let rows = [
            file("Qwen4-35B-A3B-Compact.strata"),
            file("Qwen4-35B-A3B-Compact-abliterated.strata"),
            file("Qwen4-35B-A3B-MTP.strata"),
            file("Qwen4-35B-A3B-Vision.strata"),
            file("other/Qwen4-35B-A3B-Ultra.strata"),
            file(PLE_Q8),
            file(PLE_Q4),
            file("local.gguf"),
        ];
        let parse = |engine| {
            Repo::parse(
                engine,
                Provider::ModelScope,
                STRATA_REPO.into(),
                "a".repeat(40),
                &rows,
            )
        };
        let llama = parse(Engine::Llama)?;
        assert_eq!(llama.variants.len(), 1);
        assert_eq!(llama.variants[0][0].name, "local.gguf");
        let repo = parse(Engine::Strata)?;
        assert_eq!(repo.variants.len(), 2);
        assert!(repo.variants.iter().any(|files| {
            files[0].name == "Qwen4-35B-A3B-Compact-abliterated.strata" && files[1].name == PLE_Q4
        }));
        assert!(repo.variants.iter().any(|files| {
            files[0].name == "Qwen4-35B-A3B-Compact.strata" && files[1].name == PLE_Q4
        }));
        let temp = tempfile::tempdir()?;
        let mut plan = Plan {
            provider: repo.provider,
            id: repo.id,
            revision: repo.revision,
            root: temp.path().into(),
            files: repo.variants[0].clone(),
        };
        assert_eq!(plan.validate()?, 200);
        plan.files[1].name = format!("other/{PLE_Q4}");
        assert!(plan.validate().is_err());
        plan.files.pop();
        assert!(plan.validate().is_err());
        Ok(())
    }

    #[test]
    #[ignore = "queries ModelScope and reads the first 512 KiB of each Strata file"]
    fn live_strata_catalog() -> Result<()> {
        let client = crate::install::client("")?;
        let provider = Provider::ModelScope;
        let Catalog::Results(_, ids) = lookup(&client, MS, provider, "Qwen4", Engine::Strata)?
        else {
            bail!("expected results")
        };
        ensure!(
            ids.iter().any(|id| id == STRATA_REPO),
            "未找到 Qwen4 Strata"
        );
        let Catalog::Details(repo) = lookup(&client, MS, provider, STRATA_REPO, Engine::Strata)?
        else {
            bail!("expected details")
        };
        for files in &repo.variants {
            ensure!(
                files.len() == 2 && paired_ple(&files[0], &files[1]),
                "错误的 Strata 文件组合"
            );
            println!("{} + {}", files[0].name, files[1].name);
        }
        for file in &repo.variants[0] {
            let url = download_url(MS, provider, &repo.id, &repo.revision, &file.name)?;
            crate::install::probe(&client, &url, file.size)?;
        }
        Ok(())
    }

    #[test]
    fn arbitrary_sizes_shards_and_vision_are_separate() -> Result<()> {
        let file = |name: &str| json!({"rfilename":name,"size":30_000_000_000u64,"lfs":{"sha256":"a".repeat(64)}});
        let repo = Repo::parse(
            Engine::Llama,
            Provider::HuggingFace,
            "user/test-120B".into(),
            "b".repeat(40),
            &[
                file("nested/test-Q4_K_M-00002-of-00002.gguf"),
                file("nested/test-Q4_K_M-00001-of-00002.gguf"),
                file("incomplete-00001-of-00003.gguf"),
                file("mmproj-F16.gguf"),
                file("../escape.gguf"),
                file("C:\\escape.gguf"),
                file("AUX.gguf"),
                json!({"rfilename":"unsigned.gguf","size":20}),
            ],
        )?;
        assert_eq!(repo.variants.len(), 1);
        assert_eq!(repo.variants[0].len(), 2);
        assert_eq!(repo.projectors.len(), 1);
        assert_eq!(repo.skipped, 5);
        assert!(repo.variants[0][0].name.ends_with("00001-of-00002.gguf"));
        assert_eq!(repo.recommended(1024), None);
        assert_eq!(repo.recommended(100_000_000_000), Some(0));
        let temp = tempfile::tempdir()?;
        let plan = Plan {
            provider: repo.provider,
            id: repo.id,
            revision: repo.revision,
            root: temp.path().into(),
            files: repo.variants[0]
                .iter()
                .chain(&repo.projectors)
                .cloned()
                .collect(),
        };
        let lib = Library {
            installed: vec![plan.clone()],
            ..Default::default()
        };
        let restored: Library = serde_json::from_slice(&serde_json::to_vec(&lib)?)?;
        assert_eq!(
            restored.projector(&plan.model()),
            Some(plan.dir().join("mmproj-F16.gguf"))
        );
        assert_eq!(plan.validate()?, 90_000_000_000);
        Ok(())
    }
    #[test]
    fn modelscope_uses_its_own_paths_and_checksum() -> Result<()> {
        let repo = Repo::parse(
            Engine::Llama,
            Provider::ModelScope,
            "org/model".into(),
            "a".repeat(40),
            &[json!({"Path":"子目录/a b.gguf","Size":60,"Sha256":"C".repeat(64)})],
        )?;
        let file = &repo.variants[0][0];
        assert_eq!(file.hash, "c".repeat(64));
        let url = download_url(MS, repo.provider, &repo.id, &repo.revision, &file.name)?;
        assert!(url.contains("/models/org/model/resolve/") && url.ends_with("/a%20b.gguf"));
        Ok(())
    }
    #[test]
    #[ignore = "queries two public catalogs and verifies a 1.75 MB GGUF in a temporary folder"]
    fn live_catalog() -> Result<()> {
        let client = crate::install::client("")?;
        for (provider, host) in [(Provider::HuggingFace, HF), (Provider::ModelScope, MS)] {
            let Catalog::Results(_, ids) = lookup(&client, host, provider, "Qwen3", Engine::Llama)?
            else {
                bail!("expected results")
            };
            ensure!(!ids.is_empty(), "没有搜索结果");
            let Catalog::Details(repo) = lookup(
                &client,
                host,
                provider,
                "unsloth/Qwen3.5-9B-GGUF",
                Engine::Llama,
            )?
            else {
                bail!("expected files")
            };
            println!(
                "{}: {} results, {} variants, {} projectors",
                provider.label(),
                ids.len(),
                repo.variants.len(),
                repo.projectors.len()
            );
            ensure!(!repo.projectors.is_empty(), "没有视觉组件");
        }
        let Catalog::Details(repo) = lookup(
            &client,
            HF,
            Provider::HuggingFace,
            "aladar/llama-2-tiny-random-GGUF",
            Engine::Llama,
        )?
        else {
            bail!("expected file")
        };
        let temp = tempfile::tempdir()?;
        let plan = Plan {
            provider: repo.provider,
            id: repo.id,
            revision: repo.revision,
            root: temp.path().into(),
            files: repo.variants[0].clone(),
        };
        ensure!(plan.validate()? <= 2_000_000, "unexpected size");
        let mut s = Settings::default();
        s.network.route = Route::Official;
        crate::install::install_plan(
            &s,
            &plan,
            &|s| println!("{s}"),
            &std::sync::atomic::AtomicBool::new(false),
        )?;
        assert_eq!(fs::metadata(plan.model())?.len(), plan.files[0].size);
        Ok(())
    }
}
