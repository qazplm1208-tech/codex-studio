"""生成两套独立的 0.177.4 构建树，并验证补丁链可逆。只读取本机已有的 Git 对象。"""
from pathlib import Path, PurePosixPath
from tempfile import TemporaryDirectory
import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import zipfile

ROOT = Path(__file__).resolve().parents[1]
REVISION = json.loads((ROOT / 'scripts/runtime-sources.json').read_text(encoding='utf8'))['commit']
if REVISION != '50c90d2e9294930c2a5ee77eb106498f1e2a096e':
    raise RuntimeError('固定提交号不符')
LAYOUT = {
    'official': ('cx', ['native-rs'], ['01-live-compact.patch', '02-instructions.patch', '03-native.patch', '04-context-official.patch', '05-compact-prefix.patch', '06-request-diagnostics.patch', '07-checkpoint-import.patch', '08-local-studio-plugin.patch', '09-studio-full-access.patch', '10-route-signals.patch', '11-archive-lifetime.patch', '12-lazy-archive-usage.patch', '13-context-health.patch', '14-budget-official.patch']),
    'custom': ('cx', ['compact-rs'], ['01-live-compact.patch', '02-instructions.patch', '04-context-custom.patch', '05-compact-prefix.patch', '06-request-diagnostics.patch', '07-checkpoint-import.patch', '10-route-signals.patch', '11-archive-lifetime.patch', '13-context-health.patch', '14-budget-custom.patch']),
    'voice': ('upstream', ['voice-rs', 'stream-rs'], []),
}

def git(cwd, *args):
    env = dict(os.environ, GIT_NO_LAZY_FETCH='1', GIT_TERMINAL_PROMPT='0')
    p = subprocess.run(['git', '-c', 'core.autocrlf=false', '-c', 'core.longpaths=true',
                        '-C', str(cwd), *map(str,args)], stdout=subprocess.PIPE,
                       stderr=subprocess.PIPE, env=env)
    if p.returncode:
        raise RuntimeError('Git 操作失败：'+p.stderr.decode('utf8','replace')[:540])
    return p.stdout

def patch_paths(patches):
    paths = set()
    for name in patches:
        content = (ROOT/'patches'/name).read_text(encoding='utf8')
        for f in re.findall(r'(?m)^\+\+\+ b/([^\t\r\n]+)', content):
            if not f.startswith('codex-rs/') or '..' in f.split('/') or '\\' in f:
                raise ValueError('补丁路径超出源码目录')
            paths.add(f)
    return sorted(paths)

def extract(archive, dst):
    # ZIP 内部的源码链接作为普通文件解出，Windows 无需开发者模式或管理员权限。
    with zipfile.ZipFile(archive) as z:
        for item in z.infolist():
            rel = PurePosixPath(item.filename)
            if rel.is_absolute() or '..' in rel.parts or '\\' in item.filename or ':' in item.filename:
                raise ValueError('源码归档包含非相对路径')
            if item.is_dir():
                continue
            out = dst / Path(*rel.parts)
            out.parent.mkdir(parents=True, exist_ok=True)
            with z.open(item) as source, out.open('xb') as target:
                shutil.copyfileobj(source, target)

def check(src, dest, patches):
    git(dest, 'init', '--quiet', '-b', 'codex/check-patches')
    names = patch_paths(patches)
    adds = {'studio_compact.rs', 'studio_instructions.rs', 'studio_usage.rs', 'studio_diagnostics.rs', 'studio_signals.rs', 'studio_budget.rs'}
    for name in names:
        if Path(name).name in adds:
            continue
        target = dest/name
        target.parent.mkdir(exist_ok=True,parents=True)
        target.write_bytes(git(src,'cat-file','blob',REVISION+':'+name))
    for p in patches:
        git(dest,'apply','--check',ROOT/'patches'/p)
        git(dest,'apply',ROOT/'patches'/p)
    manifest = {name:hashlib.sha256((dest/name).read_bytes()).hexdigest() for name in names}
    for p in reversed(patches):
        git(dest,'apply','--reverse',ROOT/'patches'/p)
    for name in names:
        f=dest/name
        if f.name in adds:
            if f.exists():raise RuntimeError('反向重放后有新增文件残留')
        elif f.read_bytes()!=git(src,'cat-file','blob',REVISION+':'+name):
            raise RuntimeError('反向重放不一致：'+name)
    return manifest

def main():
    cli=argparse.ArgumentParser(description=__doc__)
    cli.add_argument('--upstream',type=Path,required=True,help='本机 openai/codex Git 仓库，必须包含固定提交')
    cli.add_argument('--check',action='store_true',help='只验证补丁，不生成构建目录')
    cli.add_argument('--variant',choices=['all',*LAYOUT],default='all')
    args=cli.parse_args()
    src=args.upstream.resolve(strict=True)
    if git(src,'rev-parse','--verify',REVISION+'^{commit}').decode().strip()!=REVISION:
        raise RuntimeError('找不到固定提交')
    choices=list(LAYOUT) if args.variant=='all' else [args.variant]
    build=ROOT/'build'
    if not args.check:
        if build.is_symlink() or (build.exists() and build.resolve()!=build):
            raise RuntimeError('构建路径不能指向其他位置')
        if any((build/name).exists() for name in choices):
            raise RuntimeError('已有同名构建目录。请保留它并换用新的工作副本，或复用已准备好的源码。')
        build.mkdir(exist_ok=True)
    with TemporaryDirectory(prefix='codex-studio-check-') as tmp:
        scratch=Path(tmp)
        if not args.check:
            archive=scratch/'codex.zip'
            # 限定到 Rust 子树，稀疏检出的其他目录无需下载。
            git(src,'archive','--format=zip','--output='+str(archive),'--prefix=codex-rs/',REVISION+':codex-rs')
        for variant in choices:
            sub,crates,patches=LAYOUT[variant]
            if patches:
                test=scratch/variant
                test.mkdir()
                expected=check(src,test,patches)
                print(f'{variant}：顺序应用及逆向恢复 {len(patches)} 份补丁，覆盖 {len(expected)} 个文件。',flush=True)
            if args.check:
                continue
            target=build/variant
            tree=target/sub
            tree.mkdir(parents=True)
            extract(archive,tree)
            for f in ('LICENSE','NOTICE'):
                (tree/f).write_bytes(git(src,'cat-file','blob',REVISION+':'+f))
            if patches:
                git(tree,'init','--quiet','-b','codex/studio-build')
                for p in patches:
                    git(tree,'apply',ROOT/'patches'/p)
                for name,digest in expected.items():
                    if hashlib.sha256((tree/name).read_bytes()).hexdigest()!=digest:
                        raise RuntimeError('已解出源码和补丁验证结果不一致：'+name)
            for crate in crates:
                shutil.copytree(ROOT/'crates'/crate,target/crate)
            print('已准备 '+variant,flush=True)

if __name__=='__main__':
    try:main()
    except (ValueError,RuntimeError,OSError,zipfile.BadZipFile) as exc:
        print('源码准备失败：'+str(exc),file=sys.stderr)
        sys.exit(1)
