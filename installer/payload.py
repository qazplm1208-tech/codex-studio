"""以明确清单装配可发布部分。不要把已装配好的 dist 或商店窗口当作安装包来源。"""
from pathlib import Path
import argparse
import hashlib
import json
import re
import shutil
import stat
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
APP = ROOT / 'desktop/resources/app'
VERSION = json.loads((APP/'package.json').read_text('utf-8-sig'))['version']
if not re.fullmatch(r'0\.177\.4-c[1-9][0-9]{0,4}',VERSION) or int(VERSION.split('-c')[1])>65535:
    raise ValueError('Studio 版本与固定 0.177.4 引擎不匹配')
RUNTIME = ('chrome_100_percent.pak','chrome_200_percent.pak','d3dcompiler_47.dll','dxcompiler.dll',
           'electron_wer.dll','ffmpeg.dll','icudtl.dat','LICENSE','LICENSES.chromium.html',
           'resources.pak','snapshot_blob.bin','v8_context_snapshot.bin','version',
           'vk_swiftshader_icd.json','vk_swiftshader.dll','vulkan-1.dll')
MODULES = ('@jitl/quickjs-ffi-types','@jitl/quickjs-wasmfile-release-sync','quickjs-emscripten-core')

def sha(p):
    with p.open('rb') as f:
        return hashlib.file_digest(f, 'sha256').hexdigest()

def load(p):
    return json.loads(p.read_text('utf-8-sig'))

def validate(name):
    if not re.fullmatch(r'(desktop/|engine/|licenses/|docs/|live-compact\.json|README\.md|THIRD_PARTY\.md|查看今日用量\.cmd|接续任务\.cmd|更新和备份\.cmd).*',name):
        raise ValueError('非发布路径：'+name)
    if re.search(r'(^|/)(?:\.{1,2}|\.git|\.env|\.codex|auth\.json|credentials\.json|app\.asar\.unpacked|Skydive|ChatGPT\.exe|Skydive\w*\.(exe|dll)|archive\.key|runtime\.sqlite|sessions|debug\.log|usage-v1)(/|$)|\.(asar|log|sqlite.*|pem|pfx|key|jsonl|lnk|dmp|bak|pdb|tmp|zip|7z)$|[\\:]',name,re.I):
        raise ValueError('发现不允许发布的路径：'+name)
    if name.lower().startswith('app/') or name.lower().endswith(('.msix','.msixbundle','.appx','.appxbundle','.p7x')):
        raise ValueError('禁止装入原版界面目录')

def main():
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--engine',required=True,type=Path,help='已解压的 0.177.4 引擎')
    ap.add_argument('--electron',required=True,type=Path,help='已解压的 Electron 45.4.1 x64')
    ap.add_argument('--binaries',type=Path,default=ROOT/'build/target/release')
    ap.add_argument('--helpers',type=Path,default=ROOT/'build/helpers')
    ap.add_argument('--modules',type=Path,default=APP/'compact/node_modules')
    ap.add_argument('--service',type=Path)
    ap.add_argument('--output',type=Path,required=True)
    ap.add_argument('--nsis-license',type=Path,required=True)
    args=ap.parse_args()
    out=args.output.resolve()
    dest=out/'payload'
    if dest.exists():
        raise ValueError('暂存目录已存在，改用新的构建目录')
    dest.mkdir(parents=True)
    records={}
    def put(rel,source=None,content=None,expect=None):
        validate(rel)
        if rel in records:
            raise ValueError('重复文件：'+rel)
        p=dest/rel
        if not p.resolve().is_relative_to(dest):
            raise ValueError('输出位置无效')
        p.parent.mkdir(exist_ok=True,parents=True)
        if source is not None:
            if not source.is_file() or source.is_symlink() or (getattr(source.lstat(),'st_file_attributes',0)&stat.FILE_ATTRIBUTE_REPARSE_POINT):
                raise ValueError('缺少普通文件：'+str(source))
            expect=expect or sha(source)
            shutil.copyfile(source,p)
        elif content is not None:
            p.write_bytes(content)
        else:
            raise ValueError('文件内容为空')
        digest=sha(p)
        if expect and digest!=expect:
            raise ValueError('文件摘要与固定值不符：'+rel)
        records[rel]=digest

    pinned=load(APP/'pin.json')
    if pinned['version']!='0.177.4' or len(pinned['files'])!=46:
        raise ValueError('固定引擎清单不符')
    for name,h in pinned['files'].items():
        src=args.service if args.service and name.endswith('/codex-windows-sandbox-service.exe') else args.engine/name
        put('engine/'+name,src,expect=h)
    if (args.electron/'version').read_text('utf-8-sig').strip()!='45.4.1':
        raise ValueError('需要 Electron 45.4.1')
    for f in RUNTIME:
        put('desktop/'+f,args.electron/f)
    put('desktop/Codex Studio.exe',args.electron/'electron.exe')
    for f in sorted((args.electron/'locales').glob('*.pak')):
        if not re.fullmatch(r'[a-z]{2,3}(?:-(?:[A-Za-z]{2,4}|\d{3}))?\.pak',f.name):raise ValueError('区域包名称无效：'+f.name)
        put('desktop/locales/'+f.name,f)
    if not (dest/'desktop/locales/zh-CN.pak').is_file():
        raise ValueError('缺少中文资源')

    # 只使用已经受 Git 版本管理的桌面源文件，不递归收集个人目录。
    tracked=subprocess.check_output(['git','-C',str(ROOT),'ls-files','-z','--','desktop/resources/app']).decode('utf8')
    for rel in sorted(tracked.strip('\0').split('\0')):
        if not rel.startswith('desktop/resources/app/') or rel.endswith(('.cs','.exe','.dll','.sha256')):
            continue
        put(rel,ROOT/rel)
    deps=load(APP/'compact/package-lock.json')['packages']
    for mod in MODULES:
        src=args.modules/mod
        meta=load(src/'package.json')
        if meta['name']!=mod or meta['version']!=deps['node_modules/'+mod]['version']:
            raise ValueError('依赖包与锁文件不一致：'+mod)
        for f in sorted(src.rglob('*')):
            if not f.is_file():continue
            rel=f.relative_to(src).as_posix()
            if not (rel in ['package.json','LICENSE','README.md','README.template.md'] or rel.startswith('dist/')):
                raise ValueError('未列入依赖清单：'+rel)
            if f.suffix in ('.exe','.dll','.ps1','.bat','.cmd'):raise ValueError('依赖包包含可执行文件：'+rel)
            put('desktop/resources/app/compact/node_modules/'+mod+'/'+rel,f)
    for name,short in [('codex-studio-native','native'),('codex-studio-app-server','server')]:
        exe='engine/bin/'+name+'.exe'
        put(exe,args.binaries/(name+'.exe'))
        put('desktop/resources/app/compact/'+short+'.sha256',content=(records[exe]+'\n').encode('ascii'))
    for name in ['studio-transcribe.exe','studio-dictation-stream.exe']:
        put('desktop/resources/app/'+name,args.binaries/name)
    for name in ['Recorder.exe','Dictation.exe','VaultKey.exe','OfficialDesktop.exe']:
        folder='desktop/resources/app/compact/' if name=='VaultKey.exe' else 'desktop/resources/app/'
        put(folder+name,args.helpers/name)
    put('live-compact.json',ROOT/'live-compact.json')
    for name in ['README.md','THIRD_PARTY.md','docs/usage.md','docs/build.md','docs/install.md']:
        # 只在安装目录的文档中把源码链接指回相同版本的公开仓库。
        def released_link(match):
            value=match.group(1)
            if value.startswith(('https://','http://','#')):return match.group(0)
            ref=((ROOT/name).parent/value).resolve()
            if not ref.exists() or not ref.is_relative_to(ROOT):raise ValueError('文档链接无效：'+name)
            relative=ref.relative_to(ROOT).as_posix()
            if relative=='scripts/usage.cmd':return '](../查看今日用量.cmd)'
            if relative.startswith('docs/') or relative in ('live-compact.json','README.md','THIRD_PARTY.md'):return match.group(0)
            kind='tree' if ref.is_dir() else 'blob'
            return '](https://github.com/qazplm1208-tech/codex-studio/'+kind+'/v'+VERSION+'/'+relative+')'
        text=re.sub(r'\]\(([^)]+)\)',released_link,(ROOT/name).read_text('utf-8-sig'))
        put(name,content=text.encode('utf8'))
    for name in ['LICENSE','NOTICE']:
        put('licenses/codex/'+name,ROOT/'third_party/codex'/name)
    put('licenses/nsis/COPYING',args.nsis_license)
    for script,title in [('usage','查看今日用量'),('resume','接续任务'),('updates','更新和备份')]:
        cmd=(ROOT/'scripts'/(script+'.cmd')).read_text('utf-8-sig').replace(r'%~dp0..\dist\Codex-0.177.4\desktop',r'%~dp0desktop')
        put(title+'.cmd',content=cmd.replace('\n','\r\n').encode())
    # 静态顶层目录白名单和固定程序清单防止误发布本机内容。
    allow={'engine/'+name for name in pinned['files'] if name.endswith('.exe')}
    allow.update({'engine/bin/codex-studio-app-server.exe','engine/bin/codex-studio-native.exe',
        'desktop/Codex Studio.exe','desktop/resources/app/Recorder.exe','desktop/resources/app/Dictation.exe',
        'desktop/resources/app/studio-dictation-stream.exe','desktop/resources/app/studio-transcribe.exe',
        'desktop/resources/app/compact/VaultKey.exe','desktop/resources/app/OfficialDesktop.exe'})
    if {n for n in records if n.lower().endswith('.exe')}!=allow:
        raise ValueError('可执行文件不在清单内')
    index={'version':VERSION,'files':dict(sorted(records.items())),'pins':pinned['pins']}
    manifest=out/'payload.json'
    manifest.write_bytes((json.dumps(index,ensure_ascii=False,indent=2)+'\n').encode())
    (out/'BuildInfo.cs').write_text('internal static class BuildInfo { public const string Version = "'+VERSION+'"; public const string Digest = "'+sha(manifest)+'"; }\n',encoding='ascii')
    print('已生成',len(records),'个文件，共',sum((dest/n).stat().st_size for n in records),'字节。不包含官方原包或窗口目录。')

if __name__=='__main__':
    try:main()
    except (ValueError,OSError,subprocess.SubprocessError) as e:
        print('整理安装文件失败：'+str(e),file=sys.stderr)
        sys.exit(1)
