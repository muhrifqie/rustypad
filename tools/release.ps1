# Builds the program to hand out: needs no Visual C++ runtime, and holds no path of this computer's user.
# The result installs itself when its name has "setup" in it (crates/rustypad/src/setup.rs).
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
$env:CARGO_ENCODED_RUSTFLAGS = @('-Ctarget-feature=+crt-static', "--remap-path-prefix=$env:USERPROFILE=home", "--remap-path-prefix=$PWD=rustypad") -join [char]0x1f
$jobs = [Math]::Max(1, [int]($env:NUMBER_OF_PROCESSORS / 2))
(Get-Process -Id $PID).PriorityClass = 'BelowNormal'
$ErrorActionPreference = 'Continue'
cargo build --release -p rustypad --target x86_64-pc-windows-msvc --target-dir target/dist -j $jobs
if ($LASTEXITCODE) { exit $LASTEXITCODE }
$version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "([^"]+)"').Groups[1].Value
$out = "target/dist/RustyPad-Setup-$version.exe"
Copy-Item target/dist/x86_64-pc-windows-msvc/release/rustypad.exe $out -Force
Write-Output "$out $([int]((Get-Item $out).Length / 1MB)) MB"
