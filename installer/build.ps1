# 仅以独立的源码、运行时和已编译模块为输入。不得把商店 app 或已安装目录递归打进发行包。
[CmdletBinding()]
param(
    [Parameter(Mandatory=$true)][string]$Engine,
    [Parameter(Mandatory=$true)][string]$Electron,
    [string]$Service,
    [string]$MakeNSIS,
    [string]$Python='python.exe',
    [string]$Binaries,
    [string]$Helpers,
    [string]$Modules,
    [string]$OutputDirectory
)
$ErrorActionPreference='Stop'
$repo=Split-Path -Parent $PSScriptRoot
if(!$IsWindows -or ![Environment]::Is64BitProcess){throw '打包需要 Windows x64、PowerShell 7 与 NSIS 3 Unicode。'}
if(!$MakeNSIS){
    $cmd=Get-Command -Name 'makensis.exe' -ErrorAction SilentlyContinue
    $MakeNSIS=if($cmd){$cmd.Source}else{Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'NSIS\makensis.exe'}
}
$exe=(Resolve-Path -LiteralPath $MakeNSIS).Path
$nsDir=Split-Path -Parent $exe
if((Split-Path -Leaf $nsDir) -eq 'Bin'){$nsDir=Split-Path -Parent $nsDir}
$license=(Resolve-Path -LiteralPath (Join-Path $nsDir 'COPYING')).Path
if(!$OutputDirectory){$OutputDirectory=Join-Path $repo 'dist\release'}
$dest=[IO.Path]::GetFullPath($OutputDirectory)
if(Test-Path -LiteralPath $dest){throw '请指定尚不存在的打包目录，已有版本不会被覆盖。'}
$stage=Join-Path $dest 'stage'
$version=(Get-Content -LiteralPath (Join-Path $repo 'desktop\resources\app\package.json') -Raw -Encoding UTF8 | ConvertFrom-Json).version
if($version -cnotmatch '^0\.177\.4-c([1-9][0-9]{0,4})$' -or [int]$Matches[1] -gt 65535){throw 'Studio 版本号无效，不能生成安装器。'}
$fileVersion=$version.Replace('-c','.')
$stem="Codex-Studio-Setup-$version-x64.exe"
$setup=Join-Path $dest $stem
$tool=Join-Path $env:SystemRoot 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
$env:PYTHONUTF8='1'
if(!$Helpers){
    & (Join-Path $repo 'scripts\build.ps1') -HelpersOnly
    if($LASTEXITCODE){throw '本机辅助程序重新编译失败。'}
}
$parts=@((Join-Path $PSScriptRoot 'payload.py'),'--engine',(Resolve-Path -LiteralPath $Engine).Path,'--electron',(Resolve-Path -LiteralPath $Electron).Path,'--output',$stage,'--nsis-license',$license)
foreach($pair in @(@('service',$Service),@('binaries',$Binaries),@('modules',$Modules),@('helpers',$Helpers))){
    if($pair[1]){$parts+=@(('--'+$pair[0]),(Resolve-Path -LiteralPath $pair[1]).Path)}
}
& $Python @parts
if($LASTEXITCODE){throw '不能生成安装材料。'}
& $tool /nologo /utf8output /codepage:65001 /platform:x64 /target:winexe /optimize+ /reference:System.Web.Extensions.dll /reference:System.Windows.Forms.dll /reference:Microsoft.CSharp.dll "/win32manifest:$PSScriptRoot\SetupHost.manifest" "/out:$stage\SetupHost.exe" "$stage\BuildInfo.cs" "$PSScriptRoot\SetupHost.cs" "$PSScriptRoot\Rollback.cs"
if($LASTEXITCODE){throw '装配程序编译失败。'}
& $exe /INPUTCHARSET UTF8 /V3 "/DVERSION=$version" "/DFILEVERSION=$fileVersion" "/DSTAGE=$stage" "/DOUTPUT=$setup" (Join-Path $PSScriptRoot 'Studio.nsi')
if($LASTEXITCODE -or !(Test-Path -LiteralPath $setup -PathType Leaf)){throw '未生成完整安装包。'}
& $Python (Join-Path $PSScriptRoot 'verify.py') --stage $stage --installer $setup
if($LASTEXITCODE){throw '发行文件未通过解压与校验，禁止上传。'}
$sum=(Get-FileHash -Algorithm SHA256 -LiteralPath $setup).Hash.ToLowerInvariant()
[IO.File]::WriteAllText((Join-Path $dest 'SHA256SUMS.txt'),($sum+'  '+$stem+[Environment]::NewLine),[Text.Encoding]::ASCII)
Write-Output "安装包：$setup"
Write-Output "SHA-256：$sum"
