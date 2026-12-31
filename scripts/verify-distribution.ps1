#Requires -Version 7
param([Parameter(Mandatory)][string]$PluginSnapshot,[string]$LegacyPlugins)
$ErrorActionPreference='Stop'
$project=Split-Path -Parent $PSScriptRoot
$previous=$env:PTOOLS_TEST_CATALOG
$previousLegacy=$env:PTOOLS_MIGRATE_FROM
$oldTmp=$env:TMP
$oldTemp=$env:TEMP
try {
    $env:PTOOLS_TEST_CATALOG=(Resolve-Path -LiteralPath $PluginSnapshot).Path
    $env:PTOOLS_MIGRATE_FROM=if($LegacyPlugins){(Resolve-Path -LiteralPath $LegacyPlugins).Path}else{$null}
    $dir=Join-Path $project ('artifacts/distributor-test-'+[guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $dir | Out-Null
    $env:TEMP=$dir
    $env:TMP=$dir
    # Run only the fixture test. Its in-memory signed origin never enters production binaries.
    cargo test --manifest-path (Join-Path $project 'Cargo.toml') -p ptools --locked isolated_signed_plugin_flow -- --ignored --nocapture
    if($LASTEXITCODE -ne 0){throw 'Isolated distribution test failed'}
} finally {
    $env:PTOOLS_TEST_CATALOG=$previous
    $env:PTOOLS_MIGRATE_FROM=$previousLegacy
    $env:TMP=$oldTmp
    $env:TEMP=$oldTemp
}
