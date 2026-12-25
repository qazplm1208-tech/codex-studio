# 在 PowerShell 7 的 x64 开发环境中运行。全部产物写入 build 目录。
[CmdletBinding()]
param(
    [ValidateRange(1,32)] [int]$Jobs=3,
    [switch]$Offline,
    [switch]$HelpersOnly,
    [switch]$ReleasePaths,
    [string]$Csc,
    [string]$Speech
)
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
$build=Join-Path $root 'build'
if(!$IsWindows -or ![Environment]::Is64BitProcess){throw '需要 Windows x64 和 64 位 PowerShell 7'}
if((Get-Item -LiteralPath $build -ErrorAction SilentlyContinue).LinkType){throw '构建目录不允许使用链接'}
if(!$Csc){$Csc=Join-Path $env:SystemRoot 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'}
if(!$Speech){
    $speechDir=Join-Path $env:SystemRoot 'Microsoft.NET\assembly\GAC_MSIL\System.Speech'
    $Speech=(Get-ChildItem -LiteralPath $speechDir -Recurse -File -Filter 'System.Speech.dll' | Sort-Object FullName -Descending | Select-Object -First 1).FullName
}
if(!(Test-Path -LiteralPath $Csc -PathType Leaf) -or !$Speech -or !(Test-Path -LiteralPath $Speech -PathType Leaf)){throw '没有找到 .NET Framework 4.x 编译器或 System.Speech'}
$helpers=New-Item -ItemType Directory -Path (Join-Path $build 'helpers') -Force
$ui=Join-Path $root 'desktop\resources\app'
foreach($name in 'Recorder','Dictation','VaultKey'){
    $src=if($name -eq 'VaultKey'){Join-Path $ui 'compact\VaultKey.cs'}else{Join-Path $ui "$name.cs"}
    $dest=Join-Path $helpers.FullName "$name.exe"
    [string[]]$refs=if($name -eq 'VaultKey'){'/reference:System.Security.dll'}else{@("/reference:$Speech",'/reference:System.Web.Extensions.dll')}
    & $Csc /nologo /codepage:65001 /target:exe /optimize+ /platform:x64 @refs "/out:$dest" $src
    if($LASTEXITCODE -ne 0){throw "辅助程序构建失败：$name"}
    Write-Output "已生成 $name.exe"
}
& $Csc /nologo /utf8output /codepage:65001 /target:exe /optimize+ /platform:x64 /reference:System.Web.Extensions.dll /reference:System.IO.Compression.dll /reference:System.Xml.Linq.dll "/win32manifest:$root\installer\SetupHost.manifest" "/out:$($helpers.FullName)\OfficialDesktop.exe" "$root\installer\OfficialDesktop.cs"
if($LASTEXITCODE){throw '官方原包助手编译失败。'}
Write-Output '已生成 OfficialDesktop.exe'
& $Csc /nologo /utf8output /codepage:65001 /target:exe /optimize+ /platform:x64 /reference:System.Management.dll /reference:System.Web.Extensions.dll "/out:$($helpers.FullName)\StudioMemory.exe" "$ui\StudioMemory.cs"
if($LASTEXITCODE){throw '后台内存助手编译失败。'}
Write-Output '已生成 StudioMemory.exe'
if($HelpersOnly){return}
if($ReleasePaths){
    # 发布构建将诊断中的绝对目录重映射为通用名称，不把开发机目录带入分发文件。
    if([string]::IsNullOrWhiteSpace($env:CARGO_HOME)){$env:CARGO_HOME=Join-Path $env:USERPROFILE '.cargo'}
    $env:CARGO_ENCODED_RUSTFLAGS=@("--remap-path-prefix=$env:USERPROFILE=/build/local","--remap-path-prefix=$env:CARGO_HOME=/build/cargo","--remap-path-prefix=$root=/build/codex-studio") -join [char]31
    # MSVC 的宽字符文件名来自本机 C 组件，和 Rust 诊断路径分开处理。
    $env:_CL_=(($env:_CL_+' /experimental:deterministic "/pathmap:'+$env:USERPROFILE+'=studio-build"').Trim())
    if($env:USERPROFILE -match '\s'){
        $env:CC_SHELL_ESCAPED_FLAGS='1'
        $env:AWS_LC_SYS_CFLAGS='/experimental:deterministic "/pathmap:'+$env:USERPROFILE+'=studio-build"'
    }else{
        $env:AWS_LC_SYS_CFLAGS="/experimental:deterministic /pathmap:$env:USERPROFILE=studio-build"
    }
}
$env:RUST_MIN_STACK='33554432'
$env:CARGO_INCREMENTAL='0'
$env:CARGO_TARGET_DIR=Join-Path $build 'target'
$flags=@('build','--release','--locked','--jobs',"$Jobs")
if($Offline){$flags+='--offline'}
foreach($crate in 'custom\compact-rs','official\native-rs','voice\stream-rs','voice\voice-rs'){
    $manifest=Join-Path $build "$crate\Cargo.toml"
    if(!(Test-Path -LiteralPath $manifest -PathType Leaf)){throw '缺少源码工作树，请先运行 scripts/prepare.py'}
    & cargo.exe @flags --manifest-path $manifest
    if($LASTEXITCODE -ne 0){throw "Rust 模块构建失败：$crate"}
}
Write-Output '引擎和听写构建完成。下一步运行 scripts/package.cjs 装配到本地。'
