# 临时验证只用本测试新建的两份小文件，不改用户的官方原包、缓存或安装目录。
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
$directory=Join-Path $PSScriptRoot '.tmp'
New-Item -Path $directory -ItemType Directory -Force |Out-Null
if((Get-Item -LiteralPath $directory).Attributes -band [IO.FileAttributes]::ReparsePoint){throw '试验目录不允许使用链接'}
$trial=New-Item -ItemType Directory -Path (Join-Path $directory ('cache-io-'+[Guid]::NewGuid().ToString('N').Substring(0,12)))
Set-Content -LiteralPath (Join-Path $trial.FullName 'sample.txt') -Encoding utf8NoBOM -Value '仅供本次试验'
$exe=Join-Path $trial.FullName 'cache-test.exe'
$compiler=Join-Path $env:SystemRoot 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
& $compiler /nologo /utf8output /codepage:65001 /target:exe /platform:x64 /optimize+ /main:InstallerCacheTests /reference:System.Web.Extensions.dll /reference:System.IO.Compression.dll /reference:System.Xml.Linq.dll "/out:$exe" "$root\installer\OfficialDesktop.cs" "$PSScriptRoot\InstallerCache.cs"
if($LASTEXITCODE){throw '编译缓存回归程序失败'}
& $exe
if($LASTEXITCODE){throw '缓存占用测试失败'}
