param(
    [switch]$Run,
    [switch]$RsProxy
)

$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot 'frontend')
$originalPath = $env:Path
try {
    $env:Path += ";$env:USERPROFILE\.cargo\bin"
    if (!(Get-Command npm.cmd -ErrorAction SilentlyContinue)) {
        $node = Get-ChildItem "$env:LOCALAPPDATA\LiteAssistantBuildTools\node-*-win-*\npm.cmd" -ErrorAction SilentlyContinue |
            Sort-Object LastWriteTime -Descending | Select-Object -First 1
        if (!$node) { throw 'Install Node.js with npm first.' }
        $env:Path = "$($node.DirectoryName);$env:Path"
    }

    $hostLine = rustc -vV | Select-String '^host: '
    if ($LASTEXITCODE -or !$hostLine) { throw 'Cannot determine Rust host target.' }
    $target = $hostLine.Line.Substring(6)
    $targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $PSScriptRoot 'target' }
    $exe = Join-Path $targetDir "$target\release\lite-assistant.exe"
    if (Get-Process -Name lite-assistant -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }) {
        throw "Close $exe before rebuilding."
    }

    npm.cmd ci --no-audit --no-fund
    if ($LASTEXITCODE) { throw 'Frontend dependency installation failed.' }

    $cargoArgs = @('--locked')
    if ($RsProxy) {
        $cargoArgs += @('--config', "source.crates-io.replace-with='rsproxy'",
                        '--config', "source.rsproxy.registry='sparse+https://rsproxy.cn/index/'",
                        '--config', 'http.multiplexing=false')
    }
    npm.cmd run tauri build -- --no-bundle --target $target -- @cargoArgs
    if ($LASTEXITCODE -or !(Test-Path -LiteralPath $exe -PathType Leaf)) {
        throw 'Tauri release build failed.'
    }
    Write-Output "Built: $exe"
    if ($Run) { Start-Process -FilePath $exe -WorkingDirectory $PSScriptRoot }
} finally {
    $env:Path = $originalPath
    Pop-Location
}
