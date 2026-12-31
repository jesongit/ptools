#Requires -Version 7
param([Parameter(Mandatory)][ValidateSet('applications','capture')][string]$Id,
      [Parameter(Mandatory)][string]$OutputRoot)
$ErrorActionPreference='Stop'
$project=Split-Path -Parent $PSScriptRoot
$output=[IO.Path]::GetFullPath($OutputRoot)
$manifest=Join-Path $project "plugins/$Id/plugin.json"
$m=Get-Content -Raw -LiteralPath $manifest | ConvertFrom-Json
$locked=Get-Content -Raw -LiteralPath (Join-Path $project 'plugins/packages.json')|ConvertFrom-Json
if($Id -cne $m.id -or $m.version -notmatch '^\d+\.\d+\.\d+$' -or [version]$m.version -le [version]$locked.$Id.version){throw "Bump the plugin version before building new contents for $Id"}
$file=Join-Path $output "$Id-$($m.version).ptplugin"
if(Test-Path -LiteralPath $file){throw "Refusing to overwrite $file"}
$crate=if($Id -eq 'applications'){'ptools-applications'}else{'ptools-tools'}
cargo build --manifest-path (Join-Path $project Cargo.toml) --locked --release -p $crate --bin ($m.executable.Replace('.exe',''))
if($LASTEXITCODE){throw "Plugin build failed: $Id"}
& (Join-Path $PSScriptRoot 'update-notices.ps1')
$stage=Join-Path $project ('artifacts/plugin-'+[guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $stage,$output|Out-Null
Copy-Item -LiteralPath $manifest,(Join-Path $project "target/release/$($m.executable)"),(Join-Path $project THIRD_PARTY_NOTICES.txt) -Destination $stage
[IO.Compression.ZipFile]::CreateFromDirectory($stage,$file)
Get-FileHash -Algorithm SHA256 -LiteralPath $file
