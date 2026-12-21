$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$action = $env:QWEN_ACTION
$command = [string]$env:QWEN_INPUT
$env:QWEN_INPUT = $null

if ($action -eq 'Run') {
    $info = [Diagnostics.ProcessStartInfo]::new((Join-Path $PSHOME 'pwsh.exe'))
    $info.WorkingDirectory = $HOME
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardOutput = $info.RedirectStandardError = $true
    $info.StandardOutputEncoding = $info.StandardErrorEncoding = [Text.Encoding]::UTF8
    $script = '[Console]::OutputEncoding=[Text.Encoding]::UTF8; $ErrorActionPreference="Stop"; ' + $command
    foreach ($arg in '-NoProfile','-NonInteractive','-Command',$script) { $info.ArgumentList.Add($arg) }
    $p = [Diagnostics.Process]::Start($info)
    try {
        $out = $p.StandardOutput.ReadToEndAsync()
        $err = $p.StandardError.ReadToEndAsync()
        if (!$p.WaitForExit(120000)) {
            $p.Kill($true)
            throw '命令超过 120 秒，已请求终止。之前产生的更改不会回滚。'
        }
        if (![Threading.Tasks.Task]::WaitAll([Threading.Tasks.Task[]]@($out,$err),3000)) {
            throw '输出流未关闭，请检查是否启动了后台进程。'
        }
        $log = ($out.Result + "`n" + $err.Result).Trim()
        if ($log.Length -gt 16000) { $log = $log.Substring(0,16000) + "`n… 输出已截断" }
        if ($p.ExitCode -ne 0) { throw "退出码 $($p.ExitCode)`n$log" }
        return "PowerShell · 退出码 0`n$log"
    } finally { $p.Dispose() }
}

if ($action -notin 'Ready','Restart') { throw '未知操作' }
$exe = $env:QWEN_ENGINE
$model = $env:QWEN_MODEL
if ($action -eq 'Ready') {
    foreach ($path in $exe,$model) {
        if (!(Test-Path -LiteralPath $path -PathType Leaf)) { throw "缺少文件：$path" }
    }
}
if (!(Get-Process llama-server -ErrorAction SilentlyContinue | Where-Object Path -eq $exe)) {
    if (Get-NetTCPConnection -State Listen -LocalPort 8080 -ErrorAction SilentlyContinue) {
        throw '8080 已被其他程序占用。'
    }
    return 'QWEN_START_REQUIRED'
}
$api = 'http://127.0.0.1:8080'
for ($i=0; $i -lt 90; $i++) {
    try {
        $status = (Invoke-WebRequest "$api/health" -NoProxy -TimeoutSec 2 -SkipHttpErrorCheck).StatusCode
    } catch [System.Net.Http.HttpRequestException], [System.Threading.Tasks.TaskCanceledException] {
        Start-Sleep 1
        continue
    }
    if ($status -eq '200') {
        $owner = (Get-NetTCPConnection -State Listen -LocalAddress 127.0.0.1 -LocalPort 8080).OwningProcess
        $server = Get-Process -Id $owner
        $props = Invoke-RestMethod "$api/props" -NoProxy -TimeoutSec 5
        if ($server.Path -ne $exe -or $props.model_path -ne $model) {
            throw '8080 不是预期的本地模型服务，请检查路径或关闭原服务。'
        }
        if ($action -eq 'Restart') {
            Stop-Process -Id $server.Id -ErrorAction Stop
            if (!$server.WaitForExit(8000)) { throw '等待模型退出超时' }
            return
        }
        $argsText = $server.CommandLine -replace '"[^"]*"', ''
        return [ordered]@{
            model = $props.model_path
            engine = $server.Path
            quantization = $props.model_ftype
            context = $props.default_generation_settings.n_ctx
            device = if ($argsText -match '\s-dev\s+(\S+)') { $Matches[1] }
            threads = if ($argsText -match '\s-t\s+(\d+)') { [int]$Matches[1] }
            gpu_layers = if ($argsText -match '\s-ngl\s+(\d+)') { [int]$Matches[1] }
        } | ConvertTo-Json -Compress
    }
    Start-Sleep 1
}
throw '模型启动超时，请检查 8080 和模型进程。'
