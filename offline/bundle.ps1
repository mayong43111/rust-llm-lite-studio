param(
    [Parameter(Mandatory)][ValidateSet('arm64','x64')][string]$Arch,
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][string]$Crt,
    [Parameter(Mandatory)][string]$Archive,
    [string]$StrataSource
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot
$cache = New-Item -Force -ItemType Directory "$repo\target\offline-cache"

function Verify($Path, $Hash) {
    if (!(Test-Path -LiteralPath $Path -PathType Leaf) -or (Get-FileHash -LiteralPath $Path).Hash -ne $Hash) {
        throw "Missing file or SHA-256 mismatch: $Path"
    }
}

function Asset($Name, $Url, $Hash) {
    $path = Join-Path $cache $Name
    if (!(Test-Path -LiteralPath $path)) {
        curl.exe --proto '=https' --proto-redir '=https' -fsSL --retry 3 -o "$path.part" $Url
        if ($LASTEXITCODE) { throw "Download failed: $Name" }
        Verify "$path.part" $Hash
        Move-Item -LiteralPath "$path.part" -Destination $path
    }
    Verify $path $Hash
    return $path
}

function Unpack($Path, $Dest) {
    New-Item -ItemType Directory -Path $Dest -Force | Out-Null
    tar.exe -xf $Path -C $Dest --exclude '*.gguf' --exclude '*.strata' --exclude '*.safetensors'
    if ($LASTEXITCODE) { throw "Extraction failed: $Path" }
}

function Llama($Backend, $Variant, $Hash) {
    $name = "llama-b13559-bin-win-$Variant.zip"
    $zip = Asset $name "https://github.com/ggml-org/llama.cpp/releases/download/b13559/$name" $Hash
    $dest = "$stage\runtime\llama\$Backend"
    Unpack $zip $dest
    if (!(Test-Path "$dest\llama-server.exe")) { throw "Missing $Backend server" }
    Copy-Item "$Crt\*.dll" $dest
}

function Strata {
    if (!$StrataSource) { throw 'Pass -StrataSource with the clean Control and engine archives and tokenizer pack.' }
    $control = Join-Path $StrataSource 'strata-control.zip'
    $engine = Join-Path $StrataSource 'strata-q4-lite-0.1.75.1-windows-x86_64-cuda-cuda13.tar.gz'
    Verify $control 'dbdf09a219a4bd9268a260120a38e49bd502fc1d3633a83bb60361e9c67c46f1'
    Verify $engine '09c07620d847c1baa2b82956fbd83fad15fd3d1831e06f42c0945c7934c5ab10'
    $dest = "$stage\runtime\strata"
    Unpack $control $dest
    Unpack $engine "$dest\components\shapes\q4_lite\engine\cuda13"
    Copy-Item "$PSScriptRoot\portable.py" $dest
    $license = Asset 'strata-license.txt' 'https://raw.githubusercontent.com/Niko1221/Strata/v0.2.28/LICENSE' '949b9b0aada7476006469e58ee4ffb0e0f68c2d9137e90a356757b61a09d37f0'
    Copy-Item $license $dest
    # Control 0.1.75.2 omits q4s from has_vision even when the native engine reports images=1.
    $server = "$dest\serve\server.py"
    $code = [IO.File]::ReadAllText($server)
    $old = 'return bool((self.hy4 or self.inkling or getattr(self, "ling32", False)) and'
    if ([regex]::Matches($code, [regex]::Escape($old)).Count -ne 1) { throw 'Unexpected Control vision detection code' }
    $new = 'return bool((self.hy4 or self.inkling or getattr(self, "ling32", False) or getattr(self, "q4s", False)) and'
    [IO.File]::WriteAllText($server, $code.Replace($old, $new))
    $files = @{
        'chat_template.jinja' = 'fa5c7fb06ab489f810663114f507c0473460162d89721c3b6b85081a1b65da4f'
        'merges.txt' = '080cf95432173729d160346b7882bd2a644b07f7a3813a3eb73f4e66787bfde9'
        'tokenizer.json' = 'efee760b5dc34cf1f1368c3b0585cba21b2c7c99be8696de4fba30215f7c05b1'
        'token_type.json' = '24739ef50021e09da75d23163a5e8f2a64559644d1d0754357adb1a810155e31'
        'vocab.json' = 'b90cc35ccd13a6a76e0604fb9c4f8deb7fd561a4160287dc05e14ef49920b65a'
    }
    $tokenizer = New-Item -ItemType Directory "$dest\tokenizer"
    foreach ($name in $files.Keys) {
        $file = Join-Path $StrataSource "packs\qwen4-35b-a3b-compact\tokenizer\$name"
        Verify $file $files[$name]
        Copy-Item -LiteralPath $file -Destination $tokenizer
    }
    $apache = Asset 'apache-2.0.txt' 'https://www.apache.org/licenses/LICENSE-2.0.txt' 'cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30'
    Copy-Item $apache $tokenizer
    'Qwen4-35B-A3B tokenizer, Qwen Team, Alibaba. Source: strata-engine/Qwen4-35B-A3B-Strata. Apache-2.0.' |
        Set-Content "$tokenizer\NOTICE.txt" -Encoding ascii
}

$stage = New-Item -ItemType Directory "$repo\target\offline-$([guid]::NewGuid().ToString('N'))"
try {
    Copy-Item $Exe "$stage\qwen-lite.exe"
    Copy-Item "$Crt\*.dll","$repo\LICENSE","$repo\README.md","$repo\frontend\src-tauri\LICENSE-legacy-models","$PSScriptRoot\check.cmd" $stage
    New-Item -ItemType Directory "$stage\models","$stage\runtime" | Out-Null
    Set-Content "$stage\runtime\portable.flag" -Encoding ascii -Value $Arch
    $license = Asset 'llama-license.txt' 'https://raw.githubusercontent.com/ggml-org/llama.cpp/b13559/LICENSE' '94f29bbed6a22c35b992c5c6ebf0e7c92f13b836b90f36f461c9cf2f0f1d010d'
    Copy-Item $license "$stage\runtime"
    if ($Arch -eq 'x64') {
        Llama CPU cpu-x64 '12006875947be52fd210d0b764162e86838ad7624d6e837f9978f5da8a8c8344'
        Llama Vulkan vulkan-x64 '4d21c498e36e6ae685ad5a42deffb3b1824957e4fce7b522069fa341ee137031'
        Strata
    } else {
        Llama CPU cpu-arm64 'f70430b18f0005572e36eca161ea98446b8ec534d576eba19bdd8195831c28cd'
        Llama OpenCL opencl-adreno-arm64 '54794cb96a7edfb238e34212171166fded33d84ae70f8004904da472e93034d3'
    }
    tar.exe -a -cf $Archive -C $stage .
    if ($LASTEXITCODE) { throw "Could not create $Archive" }
} finally {
    Remove-Item -LiteralPath $stage.FullName -Force -Recurse
}
