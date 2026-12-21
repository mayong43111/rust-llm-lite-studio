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
$model = "$HOME\.lmstudio\models\Mungert\Qwen3-8B-GGUF\Qwen3-8B-q4_0.gguf"
foreach ($path in $exe,$model) {
    if (!(Test-Path -LiteralPath $path -PathType Leaf)) { throw "缺少文件：$path" }
}
if (!(Get-Process llama-server -ErrorAction SilentlyContinue | Where-Object Path -eq $exe)) {
    if (Get-NetTCPConnection -State Listen -LocalPort 8080 -ErrorAction SilentlyContinue) {
        throw '8080 已被其他程序占用。'
    }
    return 'QWEN_START_REQUIRED'
}
$api = 'http://127.0.0.1:8080'
for ($i=0; $i -lt 90; $i++) {
    $status = curl.exe --noproxy '*' --max-time 2 -s -o NUL -w '%{http_code}' "$api/health"
    if ($status -eq '200') {
        $owner = (Get-NetTCPConnection -State Listen -LocalAddress 127.0.0.1 -LocalPort 8080).OwningProcess
        $server = Get-Process -Id $owner
        $props = Invoke-RestMethod "$api/props" -NoProxy -TimeoutSec 5
        if ($server.Path -ne $exe -or $props.model_alias -ne $model) {
            throw '8080 不是预期的本地 Qwen3 服务。'
        }
        if ($action -eq 'Restart') {
            Stop-Process -Id $server.Id -ErrorAction Stop
            if (!$server.WaitForExit(8000)) { throw '等待模型退出超时' }
        }
        return
    }
    Start-Sleep 1
}
throw '模型启动超时，请检查 8080 和模型进程。'
