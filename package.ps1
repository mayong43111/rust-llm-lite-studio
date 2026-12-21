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
        cargo build --release --locked --target $target | Out-Host
        if ($LASTEXITCODE) { throw "Build failed for $target" }
        $archive = Join-Path $output.FullName "rust-llm-lite-studio-windows-$arch.zip"
        Compress-Archive -Force -DestinationPath $archive -Path @(
            ".\target\$target\release\qwen-lite.exe", "$crt\*.dll", '.\LICENSE', '.\README.md'
        )
        $digest = (Get-FileHash $archive -Algorithm SHA256).Hash.ToLowerInvariant()
        "$digest  $(Split-Path $archive -Leaf)"
    }
    $hashes | Set-Content -Encoding ascii -Path "$output\SHA256SUMS.txt"
    $hashes
} finally {
    Pop-Location
}
