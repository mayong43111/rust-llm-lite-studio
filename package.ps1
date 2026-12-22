param(
    [string]$RedistRoot = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\2022\BuildTools\VC\Redist\MSVC",
    [ValidateSet('arm64','x64')]
    [string[]]$Architecture = @('arm64','x64')
)
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    $output = New-Item -Force -ItemType Directory -Path '.\target\packages'
    $hashes = foreach ($arch in $Architecture) {
        $target = if ($arch -eq 'arm64') { 'aarch64-pc-windows-msvc' } else { 'x86_64-pc-windows-msvc' }
        $crt = Get-ChildItem "$RedistRoot\*\$arch\Microsoft.VC*.CRT" -Directory |
            Where-Object { (Test-Path "$_\msvcp140.dll") -and (Test-Path "$_\vcruntime140.dll") } |
            Sort-Object FullName -Descending | Select-Object -First 1
        if (!$crt) { throw "Missing MSVC app-local redistributables for $arch under $RedistRoot" }
        Push-Location .\frontend
        try {
            npm run tauri build -- --no-bundle --target $target -- --locked | Out-Host
            if ($LASTEXITCODE) { throw "Build failed for $target" }
        } finally {
            Pop-Location
        }
        $portable = Join-Path $output.FullName $arch
        New-Item -Force -ItemType Directory -Path $portable | Out-Null
        Copy-Item ".\target\$target\release\lite-assistant.exe" "$portable\qwen-lite.exe" -Force
        $archive = Join-Path $output.FullName "rust-llm-lite-studio-windows-$arch.zip"
        Compress-Archive -Force -DestinationPath $archive -Path @(
            "$portable\qwen-lite.exe", "$crt\*.dll", '.\LICENSE', '.\README.md', '.\frontend\src-tauri\LICENSE-legacy-models'
        )
        $digest = (Get-FileHash $archive -Algorithm SHA256).Hash.ToLowerInvariant()
        "$digest  $(Split-Path $archive -Leaf)"
    }
    $hashes | Set-Content -Encoding ascii -Path "$output\SHA256SUMS.txt"
    $hashes
} finally {
    Pop-Location
}
