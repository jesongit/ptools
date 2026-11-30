$ErrorActionPreference='Stop'
$projectRoot=Split-Path -Parent $PSScriptRoot
$metadata=cargo metadata --format-version 1 --locked --filter-platform x86_64-pc-windows-gnu | ConvertFrom-Json
if($LASTEXITCODE -ne 0) { throw 'Dependency metadata failed' }
$resolved=@{}; foreach($node in $metadata.resolve.nodes) { $resolved[$node.id]=$true }
$lines=[Collections.Generic.List[string]]::new()
$releaseVersion=($metadata.packages | Where-Object name -eq 'ptools').version
$lines.Add("ptools v$releaseVersion - third-party notices")
$lines.Add('License texts from the locked Windows x64 GNU dependencies, including build dependencies.')
foreach($package in ($metadata.packages | Where-Object { $_.source -and $resolved.ContainsKey($_.id) } | Sort-Object name,version)) {
    $directory=Split-Path -Parent $package.manifest_path
    $licenses=@(Get-ChildItem -LiteralPath $directory -File | Where-Object { $_.Name -match '^(LICENSE|COPYING|UNLICENSE)' } | Sort-Object Name)
    if($package.license_file) {
        $declared=Join-Path $directory $package.license_file
        if(Test-Path -LiteralPath $declared -PathType Leaf) { $licenses+=Get-Item -LiteralPath $declared }
    }
    if($licenses.Count -eq 0 -and -not $package.license) { throw "No license text found: $($package.name)" }
    $lines.Add(''); $lines.Add('============================================================')
    $lines.Add("$($package.name) $($package.version) - $($package.license)")
    $lines.Add("https://crates.io/crates/$($package.name)/$($package.version)")
    if($licenses.Count -eq 0) {
        $lines.Add(''); $lines.Add("Declared SPDX license: $($package.license) (no standalone license file bundled in crate archive).")
    }
    foreach($file in ($licenses | Sort-Object FullName -Unique)) {
        $lines.Add(''); $lines.Add("--- $($file.Name) ---")
        $license=[IO.File]::ReadAllText($file.FullName).Replace("`r`n","`n")
        $lines.Add([regex]::Replace($license,'(?m)[\t ]+$',''))
    }
}
foreach($font in @(
    @{name='Plus Jakarta Sans';source='https://github.com/google/fonts/tree/main/ofl/plusjakartasans';license='PlusJakartaSans-OFL.txt'},
    @{name='JetBrains Mono';source='https://github.com/JetBrains/JetBrainsMono';license='JetBrainsMono-OFL.txt'}
)) {
    $licensePath=Join-Path $projectRoot "crates/ui/assets/fonts/$($font.license)"
    if(-not (Test-Path -LiteralPath $licensePath -PathType Leaf)) { throw "Missing embedded font license: $($font.name)" }
    $lines.Add(''); $lines.Add('============================================================')
    $lines.Add("$($font.name) - SIL Open Font License 1.1")
    $lines.Add($font.source)
    $lines.Add('Embedded, unmodified typeface.')
    $lines.Add([regex]::Replace([IO.File]::ReadAllText($licensePath).Replace("`r`n","`n"),'(?m)[\t ]+$',''))
}
$destination=Join-Path $projectRoot 'THIRD_PARTY_NOTICES.txt'
$temporary=Join-Path $projectRoot 'THIRD_PARTY_NOTICES.txt.tmp'
[IO.File]::WriteAllText($temporary, ($lines -join "`n"), [Text.UTF8Encoding]::new($false))
[IO.File]::Move($temporary,$destination,$true)
