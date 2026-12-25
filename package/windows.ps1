$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot

$system = "x86_64-pc-windows-msvc"
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "$PSScriptRoot/../target" }
$env:RUSTFLAGS = "-C target-feature=+crt-static"
$env:AWS_LC_SYS_PREBUILT_NASM = "1"
$env:Path += ";${env:ProgramFiles(x86)}\NSIS"
cargo build --release --locked -p tama-agent --bin tama-tray --target $system --target-dir $target
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$version = ((cargo pkgid -p tama-agent) -split "[#@]")[-1]
$packages = (New-Item -ItemType Directory -Force "$target/package").FullName
$program = "$packages\Tama-$version.exe"
$setup = "$packages\Tama-Setup-$version.exe"
Copy-Item "$target\$system\release\tama-tray.exe" $program

function Protect-File($file) {
    if (-not $env:TAMA_SIGNTOOL_ARGUMENTS) { return }
    $certificate = -split $env:TAMA_SIGNTOOL_ARGUMENTS
    signtool sign /fd SHA256 @certificate $file
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

Protect-File $program
makensis -WX "-DPROGRAM=$program" "-DSETUP=$setup" windows.nsi
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Protect-File $setup

Write-Output "wrote $setup and $program"
if (-not $env:TAMA_SIGNTOOL_ARGUMENTS) { Write-Output "NOT SIGNED: TAMA_SIGNTOOL_ARGUMENTS is not set" }
if (-not $env:TAMA_UPDATES_KEY) { Write-Output "NO UPDATES: TAMA_UPDATES_KEY is not set" }
