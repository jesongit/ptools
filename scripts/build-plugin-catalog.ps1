#Requires -Version 7.0
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$OutputRoot,
    [Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+$')][string]$Revision,
    [string[]]$Packages=@(),
    [string]$PreviousRoot,
    [string]$MinimumHost='0.4.0',
    [string]$Notes=''
)
$ErrorActionPreference='Stop'
$root=[IO.Path]::GetFullPath($OutputRoot)
if(Test-Path -LiteralPath $root){throw "Choose a fresh snapshot directory: $root"}
if($MinimumHost -notmatch '^\d+\.\d+\.\d+$'){throw 'Invalid minimum host version'}
New-Item -ItemType Directory -Path $root | Out-Null
$entries=[ordered]@{}
function Add-PluginFile([string]$File,$Previous) {
    $item=Get-Item -LiteralPath $File
    $hash=(Get-FileHash -LiteralPath $item.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    $zip=[IO.Compression.ZipFile]::OpenRead($item.FullName)
    try {
        $manifest=$zip.GetEntry('plugin.json')
        if(!$manifest -or $manifest.Length -gt 1048576){throw 'Missing or oversized manifest'}
        $reader=[IO.StreamReader]::new($manifest.Open())
        try{$m=$reader.ReadToEnd()|ConvertFrom-Json}finally{$reader.Dispose()}
        if($m.id -cnotmatch '^[a-z0-9_-]{1,64}$' -or $m.version -notmatch '^\d+\.\d+\.\d+$' -or $m.runtime -notin 'config','executable','interactive'){throw 'Invalid plugin metadata'}
        if($m.runtime -ne 'config' -and !$zip.GetEntry($m.executable).Length){throw "Missing plugin executable for $($m.id)"}
    }finally{$zip.Dispose()}
    $name="$($m.id)-$($m.version).ptplugin"
    if($item.Name -cne $name){throw "Expected $name"}
    if($entries.Contains($name)){
        if($entries[$name].sha256 -ne $hash){throw "Version already published with different contents: $name"}
        return
    }
    if($Previous){
        if($Previous.sha256 -ne $hash -or $Previous.file -cne $name -or $Previous.size -ne $item.Length){throw "Invalid previous snapshot: $name"}
        $entries[$name]=$Previous
    }else{
        $entries[$name]=[ordered]@{id=$m.id;name=$m.name;description=[string]$m.description;keywords=@($m.actions.keywords|Where-Object {$_}|Sort-Object -Unique);version=$m.version;min_host=$MinimumHost;platform='windows-x64';runtime=$m.runtime;file=$name;size=$item.Length;sha256=$hash;notes=$Notes}
    }
    Copy-Item -LiteralPath $item.FullName -Destination (Join-Path $root $name)
}
if($PreviousRoot){
    $old=Get-Content -LiteralPath (Join-Path $PreviousRoot 'plugins.json') -Raw | ConvertFrom-Json
    if($old.schema -ne 1 -or [version]$old.revision -ge [version]$Revision){throw 'Expected a newer catalog revision'}
    foreach($p in $old.plugins){
        if($p.file -cnotmatch '^[a-z0-9_-]+-\d+\.\d+\.\d+\.ptplugin$'){throw 'Unexpected previous filename'}
        Add-PluginFile (Join-Path $PreviousRoot $p.file) $p
    }
}
foreach($file in $Packages){Add-PluginFile $file $null}
foreach($id in 'applications','capture'){if($id -notin @($entries.Values | ForEach-Object {$_.id})){throw "No default package: $id"}}
$commit=git -C (Split-Path -Parent $PSScriptRoot) rev-parse HEAD
if($LASTEXITCODE){throw 'Missing source commit'}
[ordered]@{schema=1;revision=$Revision;commit=$commit;plugins=@($entries.Values)} | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath (Join-Path $root 'plugins.json') -Encoding utf8NoBOM
@('plugins.json') + @($entries.Keys) | ForEach-Object { '{0}  {1}' -f (Get-FileHash -LiteralPath (Join-Path $root $_)).Hash.ToLowerInvariant(),$_ } | Set-Content -LiteralPath (Join-Path $root 'SHA256SUMS.txt') -Encoding ascii
Write-Output "Ready: $root"
