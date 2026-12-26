use crate::{
    hub::{self, Plan, Provider},
    settings::{Backend, Settings, Weight, base},
};
use anyhow::{Context, Result, bail, ensure};
use reqwest::{
    Proxy, StatusCode,
    blocking::Client,
    header::{CONTENT_RANGE, RANGE},
};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const SAMPLE: u64 = 512 * 1024;
const MIB: u64 = 1024 * 1024;
type Report<'a> = dyn Fn(String) + 'a;

struct Package {
    directory: &'static str,
    file: &'static str,
    url: String,
    size: u64,
    hash: &'static str,
}

fn engine_package(backend: Backend) -> Package {
    let (directory, variant, size, hash) = match backend {
        #[cfg(target_arch = "aarch64")]
        Backend::OpenCL => (
            "llama-b13559-opencl",
            "opencl-adreno-arm64",
            16854799,
            "54794cb96a7edfb238e34212171166fded33d84ae70f8004904da472e93034d3",
        ),
        #[cfg(target_arch = "aarch64")]
        Backend::Cpu => (
            "llama-b13559-cpu-arm64",
            "cpu-arm64",
            15559559,
            "f70430b18f0005572e36eca161ea98446b8ec534d576eba19bdd8195831c28cd",
        ),
        #[cfg(target_arch = "x86_64")]
        Backend::Cpu => (
            "llama-x64",
            "cpu-x64",
            27737702,
            "12006875947be52fd210d0b764162e86838ad7624d6e837f9978f5da8a8c8344",
        ),
        #[cfg(target_arch = "x86_64")]
        Backend::Vulkan => (
            "llama-b13559-vulkan-x64",
            "vulkan-x64",
            31118973,
            "4d21c498e36e6ae685ad5a42deffb3b1824957e4fce7b522069fa341ee137031",
        ),
    };
    Package {
        directory,
        file: "llama-server.exe",
        url: format!(
            "https://github.com/ggml-org/llama.cpp/releases/download/b13559/llama-b13559-bin-win-{variant}.zip"
        ),
        size,
        hash,
    }
}

fn ps_package() -> Package {
    let (arch, size, hash) = if cfg!(target_arch = "aarch64") {
        (
            "arm64",
            99570891,
            "119bd9221254ef3637523cb1990797618f5fd68848b57de40f12b561d743149e",
        )
    } else {
        (
            "x64",
            106364316,
            "d2f952ebdbf24386cb8923553aa58e41a846db35a6155ea04c58142a4b16dbb7",
        )
    };
    Package {
        directory: if cfg!(target_arch = "aarch64") {
            "pwsh-7.6.7-arm64"
        } else {
            "pwsh-7.6.7-x64"
        },
        file: "pwsh.exe",
        url: format!(
            "https://github.com/PowerShell/PowerShell/releases/download/v7.6.7/PowerShell-7.6.7-win-{arch}.zip"
        ),
        size,
        hash,
    }
}

pub fn engine(backend: Backend) -> Result<PathBuf> {
    let pkg = engine_package(backend);
    Ok(base()?.join(pkg.directory).join(pkg.file))
}

pub fn install_engine_only(
    settings: &Settings,
    backend: Backend,
    report: &Report,
) -> Result<PathBuf> {
    let root = base()?;
    fs::create_dir_all(&root)?;
    let target = engine(backend)?;
    if target.is_file() {
        return Ok(target);
    }
    let mut errors = Vec::new();
    for proxy in settings.network.proxies(&settings.download_proxy, false) {
        match client(proxy)
            .and_then(|client| unpack(&client, &root, engine_package(backend), report))
        {
            Ok(()) => return Ok(target),
            Err(error) => errors.push(format!("{error:#}")),
        }
    }
    bail!("安装引擎失败：{}", errors.join("；"))
}

pub fn powershell() -> Result<PathBuf> {
    let system = PathBuf::from(env::var("ProgramFiles")?).join(r"PowerShell\7\pwsh.exe");
    if system.is_file() {
        return Ok(system);
    }
    let pkg = ps_package();
    Ok(base()?.join(pkg.directory).join(pkg.file))
}

pub(crate) fn client(proxy: &str) -> Result<Client> {
    let mut builder = Client::builder()
        .https_only(true)
        .no_proxy()
        .user_agent(concat!("rust-llm-lite-studio/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(600));
    if !proxy.is_empty() {
        builder = builder.proxy(Proxy::all(proxy)?);
    }
    Ok(builder.build()?)
}

pub(crate) fn probe(client: &Client, url: &str, size: u64) -> Result<f64> {
    let sample_size = SAMPLE.min(size);
    let start = Instant::now();
    let mut response = client
        .get(url)
        .header(RANGE, format!("bytes=0-{}", sample_size - 1))
        .timeout(Duration::from_secs(16))
        .send()?
        .error_for_status()?;
    ensure!(
        response.status() == StatusCode::PARTIAL_CONTENT
            && response
                .headers()
                .get(CONTENT_RANGE)
                .is_some_and(|v| v == format!("bytes 0-{}/{size}", sample_size - 1).as_str()),
        "服务器未返回正确的模型区间"
    );
    let mut sample = vec![0; sample_size as usize];
    response.read_exact(&mut sample)?;
    if url.to_ascii_lowercase().ends_with(".safetensors") {
        let header = u64::from_le_bytes(sample.get(..8).context("文件头过短")?.try_into()?);
        ensure!(
            header > 0 && header <= size - 8 && sample.get(8) == Some(&b'{'),
            "无效的 Safetensors 数据"
        );
    } else if url.to_ascii_lowercase().ends_with(".strata") {
        ensure!(sample.starts_with(b"STRATA\0"), "无效的 Strata 数据");
    } else {
        ensure!(sample.starts_with(b"GGUF"), "无效的 GGUF 数据");
    }
    Ok(sample_size as f64 / start.elapsed().as_secs_f64() / MIB as f64)
}

fn mirrors(
    settings: &Settings,
    provider: Provider,
    repo: &str,
    revision: &str,
    file: &hub::File,
    report: &Report,
) -> Result<Vec<(Client, String)>> {
    report("正在并行测速…".into());
    let mut routes = vec![];
    for proxy in settings.network.proxies(&settings.download_proxy, false) {
        let client = client(proxy)?;
        for host in settings.network.hosts(provider) {
            let url = hub::download_url(host, provider, repo, revision, &file.name)?;
            routes.push((
                client.clone(),
                url,
                format!(
                    "{host} · {}",
                    if proxy.is_empty() { "直连" } else { "代理" }
                ),
            ));
        }
    }
    let mut ranked = vec![];
    let mut notes = vec![];
    std::thread::scope(|scope| -> Result<()> {
        let tasks: Vec<_> = routes
            .iter()
            .map(|(client, url, _)| scope.spawn(|| probe(client, url, file.size)))
            .collect();
        for ((client, url, host), task) in routes.iter().zip(tasks) {
            match task.join().map_err(|_| anyhow::anyhow!("测速线程退出"))? {
                Ok(speed) => {
                    notes.push(format!("{host} {speed:.2} MiB/s"));
                    ranked.push((speed, (client.clone(), url.clone())));
                }
                Err(e) => notes.push(format!("{host} 测速失败：{e:#}")),
            }
        }
        Ok(())
    })?;
    ensure!(
        !ranked.is_empty(),
        "{}。请检查下载代理或指定本地模型",
        notes.join("；")
    );
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
    report(notes.join("；"));
    Ok(ranked.into_iter().map(|(_, url)| url).collect())
}

fn verify(path: &Path, size: u64, hash: &str) -> Result<()> {
    let mut file = File::open(path)?;
    ensure!(file.metadata()?.len() == size, "下载文件长度错误");
    let mut digest = Sha256::new();
    std::io::copy(&mut file, &mut digest)?;
    ensure!(
        format!("{:x}", digest.finalize()) == hash,
        "SHA-256 校验失败"
    );
    Ok(())
}

fn download(
    client: &Client,
    url: &str,
    dest: &Path,
    size: u64,
    hash: &str,
    report: &Report,
) -> Result<()> {
    transfer(
        client,
        url,
        dest,
        size,
        hash,
        report,
        &AtomicBool::new(false),
    )
}
fn transfer(
    client: &Client,
    url: &str,
    dest: &Path,
    size: u64,
    hash: &str,
    report: &Report,
    stop: &AtomicBool,
) -> Result<()> {
    let part = dest.with_extension("part");
    use std::os::windows::fs::OpenOptionsExt;
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .share_mode(0)
        .open(&part)?;
    let mut offset = file.metadata()?.len();
    ensure!(offset <= size, "临时文件异常，请移走 {}", part.display());
    let parsed = reqwest::Url::parse(url)?;
    let host = parsed.host_str().context("无下载主机")?;
    let name = dest.file_name().context("无目标文件名")?.to_string_lossy();
    let started = Instant::now();
    let mut last = started;
    let mut received = 0u64;
    let mut buf = vec![0; 256 * 1024];
    report(format!("正在下载 {name} · {host}"));
    while offset < size {
        ensure!(!stop.load(Ordering::Relaxed), "下载暂停");
        let end = offset.saturating_add(64 * MIB).min(size) - 1;
        let mut response = client
            .get(url)
            .header(RANGE, format!("bytes={offset}-{end}"))
            .send()?
            .error_for_status()?;
        let limit = if response.status() == StatusCode::PARTIAL_CONTENT {
            ensure!(
                response
                    .headers()
                    .get(CONTENT_RANGE)
                    .is_some_and(|v| v == format!("bytes {offset}-{end}/{size}").as_str()),
                "下载区间不匹配"
            );
            end + 1
        } else {
            ensure!(
                offset == 0
                    && response.status() == StatusCode::OK
                    && response.content_length() == Some(size),
                "服务器不支持断点续传"
            );
            size
        };
        while offset < limit {
            ensure!(!stop.load(Ordering::Relaxed), "下载暂停");
            let n = response.read(&mut buf)?;
            ensure!(
                n > 0 && offset + n as u64 <= limit,
                "下载数据中断或超出范围"
            );
            file.write_all(&buf[..n])?;
            offset += n as u64;
            received += n as u64;
            if last.elapsed() >= Duration::from_millis(500) {
                report(format!(
                    "{host} · {name} · {:.1}%  {}/{} MiB  {:.2} MiB/s",
                    offset as f64 * 100. / size as f64,
                    offset / MIB,
                    size / MIB,
                    received as f64 / MIB as f64 / started.elapsed().as_secs_f64()
                ));
                last = Instant::now();
            }
        }
    }
    file.sync_all()?;
    drop(file);
    report(format!("校验 SHA-256 · {name}"));
    if let Err(e) = verify(&part, size, hash) {
        fs::remove_file(&part)?;
        return Err(e);
    }
    ensure!(!dest.exists(), "目标文件已存在，未覆盖：{}", dest.display());
    tempfile::TempPath::try_from_path(&part)?.persist_noclobber(dest)?;
    Ok(())
}

fn unpack(client: &Client, root: &Path, pkg: Package, report: &Report) -> Result<()> {
    let target = root.join(pkg.directory);
    ensure!(
        !target.exists(),
        "运行库目录不完整，请移走后重试：{}",
        target.display()
    );
    let archive = root.join(format!("{}.zip", pkg.directory));
    if archive.is_file() {
        verify(&archive, pkg.size, pkg.hash)?;
    } else {
        download(client, &pkg.url, &archive, pkg.size, pkg.hash, report)?;
    }
    report(format!("正在安装 {}", pkg.directory));
    let staging = tempfile::tempdir_in(root)?;
    zip::ZipArchive::new(File::open(&archive)?)?.extract(staging.path())?;
    ensure!(
        staging.path().join(pkg.file).is_file(),
        "压缩包中缺少 {}",
        pkg.file
    );
    fs::rename(staging.path(), target)?;
    fs::remove_file(archive)?;
    Ok(())
}

fn install_model(
    settings: &Settings,
    model: &Path,
    weight: &Weight,
    report: &Report,
) -> Result<()> {
    let file = hub::File {
        name: weight.file.into(),
        size: weight.size,
        hash: weight.sha256.into(),
    };
    let routes = mirrors(
        settings,
        Provider::HuggingFace,
        weight.repo,
        weight.revision,
        &file,
        report,
    )?;
    install_file(routes, model, &file, report, &AtomicBool::new(false))
}

pub(crate) const IMAGE_FILES: [(&str, u64, &str); 3] = [
    (
        "diffusion_models/qwen_image_2.1_int8_convrot.safetensors",
        7256783064,
        "cb74113cb03faecd79611b01fd7fd642f0aa60d6f0b95086abee214d75eaa57d",
    ),
    (
        "text_encoders/qwen3vl_8b_int8_convrot.safetensors",
        9350798360,
        "8bfd0f6e12abf2d2d697ecc888e5e90b0d6741d6708f05799f53afa560452e8f",
    ),
    (
        "vae/qwen_image_2.1_vae_bf16.safetensors",
        675509688,
        "bb21f7473051e1ac368515dd3f2e15cd44d7a11748ee8823e1ddca3e4876b7c9",
    ),
];

pub(crate) fn image_bundle(
    settings: &Settings,
    root: &Path,
    report: &Report,
    stop: &AtomicBool,
) -> Result<()> {
    ensure!(root.is_absolute(), "请选择绘图模型目录");
    fs::create_dir_all(root)?;
    let mut remaining = 0;
    for (name, size, _) in IMAGE_FILES {
        let path = root.join(name);
        if !path.try_exists()? {
            let part = path.with_extension("part");
            remaining += size.saturating_sub(if part.try_exists()? {
                part.metadata()?.len()
            } else {
                0
            });
        }
    }
    check_free(root, remaining)?;
    for (name, size, hash) in IMAGE_FILES {
        ensure!(!stop.load(Ordering::Relaxed), "下载暂停");
        let path = root.join(name);
        if path.try_exists()? {
            report(format!("校验已有文件 · {name}"));
            verify(&path, size, hash)
                .with_context(|| format!("已有文件校验失败，未覆盖：{name}"))?;
            continue;
        }
        let file = hub::File {
            name: name.into(),
            size,
            hash: hash.into(),
        };
        let routes = mirrors(
            settings,
            Provider::HuggingFace,
            "Comfy-Org/Qwen-Image-2.1",
            "aacf31a6d48e707f352ecba714cee0680da3479b",
            &file,
            report,
        )?;
        install_file(routes, &path, &file, report, stop)?;
    }
    Ok(())
}

fn install_file(
    routes: Vec<(Client, String)>,
    model: &Path,
    file: &hub::File,
    report: &Report,
    stop: &AtomicBool,
) -> Result<()> {
    fs::create_dir_all(model.parent().context("模型目录无效")?)?;
    let mut errors = vec![];
    for (client, url) in routes {
        ensure!(!stop.load(Ordering::Relaxed), "下载暂停");
        match transfer(&client, &url, model, file.size, &file.hash, report, stop) {
            Ok(()) => return hub::removal::record(model),
            Err(e) => {
                let error = format!("{url}：{e:#}");
                report(error.clone());
                errors.push(error);
            }
        }
    }
    bail!("模型下载未完成：{}", errors.join("；"))
}

pub fn install_plan(
    settings: &Settings,
    plan: &Plan,
    report: &Report,
    stop: &AtomicBool,
) -> Result<()> {
    plan.validate()?;
    ensure!(
        settings.engine.accepts(&plan.model()),
        "下载计划与引擎不匹配"
    );
    let dir = plan.dir();
    fs::create_dir_all(&dir)?;
    let mut remaining = 0u64;
    for file in &plan.files {
        let dest = dir.join(&file.name);
        ensure!(
            !dest.with_added_extension("aria2").try_exists()?,
            "存在未完成的外部下载：{}",
            dest.display()
        );
        if !dest.try_exists()? {
            let part = dest.with_extension("part");
            let have = if part.try_exists()? {
                part.metadata()?.len()
            } else {
                0
            };
            remaining += file.size.saturating_sub(have);
        }
    }
    check_free(&dir, remaining)?;
    // Publish the entry shard last so an incomplete set cannot appear in the picker.
    for file in plan.files.iter().rev() {
        ensure!(!stop.load(Ordering::Relaxed), "下载暂停");
        let dest = dir.join(&file.name);
        if dest.try_exists()? {
            report(format!("校验已有文件 · {}", file.name));
            verify(&dest, file.size, &file.hash)?;
        } else {
            let routes = mirrors(
                settings,
                plan.provider,
                &plan.id,
                &plan.revision,
                file,
                report,
            )?;
            install_file(routes, &dest, file, report, stop)?;
        }
    }
    Ok(())
}

fn check_space(root: &Path, model: &Path, size: u64) -> Result<()> {
    let part = model.with_extension("part");
    let downloaded = if part.try_exists()? {
        part.metadata()?.len()
    } else {
        0
    };
    check_free(root, size.saturating_sub(downloaded))
}
fn check_free(root: &Path, bytes: u64) -> Result<()> {
    use std::{os::windows::ffi::OsStrExt, ptr::null_mut};
    let path: Vec<_> = root.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0u64;
    // Only the quota available to this user can be used for the download.
    if unsafe {
        winapi::um::fileapi::GetDiskFreeSpaceExW(
            path.as_ptr(),
            (&raw mut free).cast(),
            null_mut(),
            null_mut(),
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error().into());
    }
    let required = bytes.saturating_add(512 * MIB);
    ensure!(
        free >= required,
        "安装磁盘空间不足：需 {} MiB，剩余 {} MiB",
        required / MIB,
        free / MIB
    );
    Ok(())
}

pub fn prepare_vision(settings: &Settings, report: &Report) -> Result<()> {
    let (path, weight) = settings
        .vision_component()?
        .context("此模型没有可用的视觉组件")?;
    if !path.try_exists()? {
        let dir = path.parent().context("视觉组件目录无效")?;
        fs::create_dir_all(dir)?;
        check_space(dir, &path, weight.size)?;
        install_model(settings, &path, weight, report)?;
    }
    verify(&path, weight.size, weight.sha256).context("视觉组件校验失败")
}

pub fn prepare(settings: &Settings, allow_model: bool, report: &Report) -> Result<()> {
    let model = settings.model()?;
    let weight = settings.model_id.weight();
    let missing = !model.try_exists()? && settings.model_path.is_empty();
    if missing {
        ensure!(allow_model, "请选择自动下载或指定本地 GGUF");
    } else {
        settings.check_model()?;
    }
    let library = hub::Library::load()?;
    if let Some(plan) = library.find(&model) {
        for file in plan.files.iter().filter(|f| !f.vision()) {
            let path = plan.dir().join(&file.name);
            let mut magic = [0; 4];
            File::open(&path)
                .with_context(|| format!("缺少文件 {}", file.name))?
                .read_exact(&mut magic)?;
            ensure!(
                &magic == b"GGUF" && !path.with_extension("gguf.aria2").try_exists()?,
                "无效或未完成的模型分片：{}",
                file.name
            );
            ensure!(
                path.metadata()
                    .with_context(|| format!("缺少文件 {}", file.name))?
                    .len()
                    == file.size,
                "模型大小不匹配：{}",
                file.name
            );
        }
    }
    if let Some(path) = library.projector(&model) {
        report("正在校验模型的视觉组件…".into());
        ensure!(
            path.is_absolute()
                && path
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("gguf"))
                && !path.with_extension("gguf.aria2").exists(),
            "视觉组件路径无效或未下载完成"
        );
        let mut magic = [0; 4];
        File::open(&path)
            .with_context(|| format!("无法打开视觉组件：{}", path.display()))?
            .read_exact(&mut magic)?;
        ensure!(&magic == b"GGUF", "视觉组件不是 GGUF");
        if let Some(plan) = library.find(&model)
            && let Some(file) = plan
                .files
                .iter()
                .find(|f| f.vision() && plan.dir().join(&f.name) == path)
        {
            verify(&path, file.size, &file.hash)?;
        }
    } else if !library.overrides_vision(&model)
        && let Some((path, weight)) = settings.vision_component()?
        && path.try_exists()?
    {
        report("正在校验本地视觉组件…".into());
        verify(&path, weight.size, weight.sha256)
            .with_context(|| format!("视觉组件不匹配，请检查 {}", path.display()))?;
    }
    let root = base()?;
    fs::create_dir_all(&root)?;
    if missing {
        let dir = settings.download_dir(settings.model_id)?;
        fs::create_dir_all(&dir).with_context(|| format!("无法创建下载目录：{}", dir.display()))?;
        check_space(&dir, &model, weight.size)?;
    }
    let ps = powershell()?;
    let exe = engine(settings.backend)?;
    if !missing && ps.is_file() && exe.is_file() {
        return Ok(());
    }
    let client = client(settings.network.proxies(&settings.download_proxy, false)[0])?;
    if !ps.is_file() {
        unpack(&client, &root, ps_package(), report).context("安装 PowerShell 7 失败")?;
    }
    if !exe.is_file() {
        unpack(&client, &root, engine_package(settings.backend), report)
            .context("安装 llama.cpp 失败")?;
    }
    if missing {
        install_model(settings, &model, weight, report)?;
    }
    report("正在启动本地模型…".into());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
        process::Command,
    };

    #[test]
    #[ignore = "checks an existing Qwen Image 2.1 bundle without downloading weights"]
    fn verify_image_bundle() -> Result<()> {
        let root = PathBuf::from(env::var("LITE_TEST_IMAGE_DIR")?);
        ensure!(
            IMAGE_FILES
                .iter()
                .all(|(name, _, _)| root.join(name).is_file()),
            "缺少测试权重"
        );
        image_bundle(
            &Settings::default(),
            &root,
            &|text| println!("{text}"),
            &AtomicBool::new(false),
        )
    }

    #[test]
    fn resume_validates_range_and_hash() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let dest = dir.path().join("model.gguf");
        let part = dest.with_extension("part");
        fs::write(&part, b"GG")?;
        let server = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}/model", server.local_addr()?);
        let sender = std::thread::spawn(move || -> Result<()> {
            for (range, body) in [("1-2", "UF"), ("2-3", "XX"), ("0-3", "GGUF")] {
                let (mut socket, _) = server.accept()?;
                let mut request = String::new();
                let mut reader = BufReader::new(&socket);
                while reader.read_line(&mut request)? > 0 && !request.ends_with("\r\n\r\n") {}
                ensure!(
                    request.to_lowercase().contains(if body.len() == 2 {
                        "range: bytes=2-3"
                    } else {
                        "range: bytes=0-3"
                    }),
                    "断点错误"
                );
                write!(
                    socket,
                    "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {range}/4\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )?;
            }
            Ok(())
        });
        let client = Client::builder().no_proxy().build()?;
        let hash = format!("{:x}", Sha256::digest(b"GGUF"));
        assert!(
            transfer(
                &client,
                &url,
                &dest,
                4,
                &hash,
                &|_| {},
                &AtomicBool::new(true)
            )
            .unwrap_err()
            .to_string()
            .contains("暂停")
        );
        assert_eq!(fs::read(&part)?, b"GG");
        assert!(!dest.exists());
        let fetch = || download(&client, &url, &dest, 4, &hash, &|_| {});
        assert!(fetch().is_err());
        assert_eq!(fs::read(&part)?, b"GG");
        assert!(fetch().is_err());
        assert!(!part.exists() && !dest.exists());
        fetch()?;
        assert_eq!(fs::read(dest)?, b"GGUF");
        sender.join().unwrap()
    }

    #[test]
    #[ignore = "downloads official archives and resumes the default model in a temporary directory"]
    fn live_install() -> Result<()> {
        let root = tempfile::tempdir()?;
        let report = |s: String| println!("{s}");
        let client = client("")?;
        for pkg in [engine_package(Backend::default()), ps_package()] {
            let exe = root.path().join(pkg.directory).join(pkg.file);
            unpack(&client, root.path(), pkg, &report)?;
            ensure!(
                Command::new(exe).arg("--version").status()?.success(),
                "程序未能启动"
            );
        }
        let weight = Settings::default().model_id.weight();
        let path = root.path().join(weight.file);
        let original = File::open(Settings::default().check_model()?)?;
        std::io::copy(
            &mut original.take(weight.size - 16 * MIB),
            &mut File::create(path.with_extension("part"))?,
        )?;
        install_model(&Settings::default(), &path, weight, &report)?;
        verify(&path, weight.size, weight.sha256)
    }
}
