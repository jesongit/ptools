param([string]$PluginPackages='', [switch]$SkipTests, [string]$OutputRoot = '')
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$distributionRoot = if ($OutputRoot) { [IO.Path]::GetFullPath($OutputRoot) } else { Join-Path $projectRoot 'dist' }
Push-Location $projectRoot
try {
    $metadata = cargo metadata --no-deps --format-version 1 --locked | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw 'Cannot read package version' }
    $releaseVersion = ($metadata.packages | Where-Object name -eq 'ptools').version
    if (-not $SkipTests) {
        cargo test --workspace --locked
        if ($LASTEXITCODE -ne 0) { throw 'Tests failed' }
    }
    cargo build --workspace --release --locked
    if ($LASTEXITCODE -ne 0) { throw 'Build failed' }
    & (Join-Path $PSScriptRoot 'update-notices.ps1')
    $packageRoot = Join-Path $projectRoot ('artifacts/build-' + [guid]::NewGuid().ToString('N') + '/ptools')
    New-Item -ItemType Directory -Force -Path $distributionRoot | Out-Null
    New-Item -ItemType Directory -Force -Path $packageRoot | Out-Null
    $lock=Get-Content -Raw -LiteralPath (Join-Path $projectRoot 'plugins/packages.json') | ConvertFrom-Json
    $plugins=@()
    foreach($id in 'applications','capture'){
        $pin=$lock.$id
        $name="$id-$($pin.version).ptplugin"
        $inputDir=if($PluginPackages){$PluginPackages}else{Join-Path $projectRoot "dist/release-$($pin.release)"}
        $original=Join-Path $inputDir $name
        if(!(Test-Path -LiteralPath $original) -and !$PluginPackages){
            $original=Join-Path (Split-Path -Parent $packageRoot) $name
            Invoke-WebRequest -Uri "https://github.com/jesongit/ptools/releases/download/v$($pin.release)/$name" -OutFile $original
        }
        if((Get-FileHash -LiteralPath $original).Hash -ne $pin.sha256){throw "Wrong immutable plugin package: $name"}
        $out=Join-Path $distributionRoot $name
        if([IO.Path]::GetFullPath($original) -ne [IO.Path]::GetFullPath($out)){Copy-Item -LiteralPath $original -Destination $out -Force}
        $dir=Join-Path $packageRoot "plugins/$id"
        [IO.Compression.ZipFile]::ExtractToDirectory($out,$dir)
        $m=Get-Content -LiteralPath (Join-Path $dir 'plugin.json') -Raw | ConvertFrom-Json
        if($m.id -cne $id -or $m.version -ne $pin.version){throw "Wrong plugin identity: $name"}
        $plugins+=$out
    }
    Copy-Item -LiteralPath (Join-Path $projectRoot 'target/release/ptools.exe') -Destination $packageRoot -Force
    Copy-Item -LiteralPath (Join-Path $projectRoot 'README.md') -Destination $packageRoot -Force
    Copy-Item -LiteralPath (Join-Path $projectRoot 'docs/plugin-development.md') -Destination $packageRoot -Force
    Copy-Item -LiteralPath (Join-Path $projectRoot 'LICENSE') -Destination $packageRoot -Force
    Copy-Item -LiteralPath (Join-Path $projectRoot 'THIRD_PARTY_NOTICES.txt') -Destination $packageRoot -Force
    Copy-Item -LiteralPath (Join-Path $projectRoot 'docs/native-tools.md') -Destination $packageRoot -Force
    Copy-Item -LiteralPath (Join-Path $projectRoot 'docs/windows-launcher.md') -Destination $packageRoot -Force
    Copy-Item -LiteralPath (Join-Path $projectRoot 'docs/quick-input.md') -Destination $packageRoot -Force
    Copy-Item -LiteralPath (Join-Path $projectRoot 'docs/updating.md') -Destination $packageRoot -Force
    Copy-Item -LiteralPath (Join-Path $projectRoot 'docs/ui-style-guide.md') -Destination $packageRoot -Force
    $readmePath=Join-Path $packageRoot 'README.md'
    $releaseNotes=Get-Content -LiteralPath (Join-Path $projectRoot "docs/releases/v$releaseVersion.md") -Raw
    $readme=(Get-Content -LiteralPath $readmePath -Raw).Replace('docs/releases/v0.2.0.md','#更新说明').Replace("docs/releases/v$releaseVersion.md",'#更新说明').Replace('docs/','')
    ($readme+"`n`n## 更新说明`n`n"+$releaseNotes) | Set-Content -LiteralPath $readmePath -Encoding utf8NoBOM
    $stylePath=Join-Path $packageRoot 'ui-style-guide.md'
    # Reuse a file already owned by deployed updaters; extra root documents break old clients.
    Get-Content -LiteralPath (Join-Path $projectRoot 'DESIGN.md') -Raw | Set-Content -LiteralPath $stylePath -Encoding utf8NoBOM
    $verification=Join-Path $projectRoot 'docs/verification.md'
    if(Test-Path -LiteralPath $verification) { Copy-Item -LiteralPath $verification -Destination $packageRoot -Force }
    $archive = Join-Path $distributionRoot "ptools-$releaseVersion-windows-x64.zip"
    # Explicit input paths keep user-created portable data out of distribution archives.
    $packageFiles=@((Join-Path $packageRoot 'ptools.exe'), (Join-Path $packageRoot 'plugins'), (Join-Path $packageRoot 'README.md'), (Join-Path $packageRoot 'plugin-development.md'), (Join-Path $packageRoot 'native-tools.md'), (Join-Path $packageRoot 'windows-launcher.md'), (Join-Path $packageRoot 'quick-input.md'), (Join-Path $packageRoot 'ui-style-guide.md'), (Join-Path $packageRoot 'LICENSE'), (Join-Path $packageRoot 'THIRD_PARTY_NOTICES.txt'))
    if(Test-Path -LiteralPath $verification) { $packageFiles+=(Join-Path $packageRoot 'verification.md') }
    $packageFiles+=(Join-Path $packageRoot 'updating.md')
    Compress-Archive -Path $packageFiles -DestinationPath $archive -Force
    $single=Join-Path $distributionRoot 'ptools.exe'
    Copy-Item -LiteralPath (Join-Path $packageRoot 'ptools.exe') -Destination $single -Force
    $checksumFiles=@($archive,$single)+$plugins
    $checksums=$checksumFiles | ForEach-Object { '{0}  {1}' -f (Get-FileHash -LiteralPath $_ -Algorithm SHA256).Hash.ToLowerInvariant(), (Split-Path -Leaf $_) }
    $checksums | Set-Content -LiteralPath (Join-Path $distributionRoot 'SHA256SUMS.txt') -Encoding ascii
    Write-Output "Ready: $distributionRoot"
    Get-Item -LiteralPath $archive | Select-Object FullName, Length
} finally { Pop-Location }
