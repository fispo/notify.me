$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root

Write-Host ""
Write-Host "Companion — Compilador de Instalador Windows" -ForegroundColor Cyan
Write-Host "--------------------------------------------" -ForegroundColor Cyan

# 1. Verificar Rust / Cargo
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Host "Erro: Cargo/Rust nao encontrado. Instale com: winget install Rustlang.Rustup" -ForegroundColor Red
    exit 1
}

# 2. Carregar ambiente MSVC se link.exe nao estiver no PATH
if (-not (Get-Command link.exe -ErrorAction SilentlyContinue)) {
    $vcvars = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
    if (Test-Path $vcvars) {
        Write-Host "Carregando ambiente MSVC (vcvars64.bat)..." -ForegroundColor DarkGray
        cmd /c "call ""$vcvars"" >nul && set" | ForEach-Object {
            if ($_ -match "^([^=]+)=(.*)$") {
                [System.Environment]::SetEnvironmentVariable($matches[1], $matches[2], "Process")
            }
        }
    }
}

# 3. Compilar binario release
Write-Host "Compilando Companion em Rust (release)..." -ForegroundColor Yellow
cargo build --release
if ($LASTEXITCODE -ne 0) {
    Write-Host "Erro na compilacao Rust." -ForegroundColor Red
    exit $LASTEXITCODE
}

# 4. Garantir adb (Android Platform Tools)
$adbExe = Join-Path $Root "tools\platform-tools\adb.exe"
if (-not (Test-Path $adbExe)) {
    Write-Host "Baixando Android Platform Tools (adb)..." -ForegroundColor Yellow
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    $toolsDir = Join-Path $Root "tools"
    New-Item -ItemType Directory -Force -Path $toolsDir | Out-Null
    $zip = Join-Path $toolsDir "pt.zip"
    try {
        Invoke-WebRequest -Uri "https://dl.google.com/android/repository/platform-tools-latest-windows.zip" -OutFile $zip -UseBasicParsing
        if (-not (Test-Path $zip) -or (Get-Item $zip).Length -lt 1000000) {
            throw "Arquivo platform-tools baixado invalido ou incompleto."
        }
        Expand-Archive -Path $zip -DestinationPath $toolsDir -Force
    } finally {
        if (Test-Path $zip) {
            Remove-Item $zip -Force
        }
    }
}

# 5. Localizar Inno Setup 6 (ISCC.exe)
$iscc = $null
$cmd = Get-Command iscc -ErrorAction SilentlyContinue
if ($cmd) {
    $iscc = $cmd.Source
} else {
    foreach ($cand in @(
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "${env:ProgramFiles}\Inno Setup 6\ISCC.exe",
        "${env:LOCALAPPDATA}\Programs\Inno Setup 6\ISCC.exe"
    )) {
        if (Test-Path $cand) {
            $iscc = $cand
            break
        }
    }
}

if (-not $iscc) {
    Write-Host ""
    Write-Host "Inno Setup 6 nao encontrado." -ForegroundColor Red
    Write-Host "Instale com: winget install JRSoftware.InnoSetup" -ForegroundColor Yellow
    exit 1
}

# 6. Gerar instalador e SHA256SUMS.txt
Write-Host "Gerando instalador com Inno Setup..." -ForegroundColor Yellow
& $iscc (Join-Path $PSScriptRoot "Companion.iss")
if ($LASTEXITCODE -ne 0) {
    Write-Host "Erro ao gerar instalador." -ForegroundColor Red
    exit $LASTEXITCODE
}

$distDir = Join-Path $Root "dist"
$setupExe = Join-Path $distDir "CompanionSetup.exe"
if (-not (Test-Path $setupExe)) {
    Write-Host "Erro: dist\CompanionSetup.exe nao foi gerado." -ForegroundColor Red
    exit 1
}

$hash = (Get-FileHash -Algorithm SHA256 -Path $setupExe).Hash.ToLower()
"$hash  CompanionSetup.exe" | Set-Content -Path (Join-Path $distDir "SHA256SUMS.txt") -Encoding ascii

Write-Host ""
Write-Host "Pronto! Instalador gerado em:" -ForegroundColor Green
Write-Host "  $setupExe" -ForegroundColor White
Write-Host "  SHA-256: $hash" -ForegroundColor DarkGray
