"""对最终 NSIS 文件独立解压并与已核验的清单逐项比对。"""
from pathlib import Path
import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
from payload import sha, validate, VERSION, ROOT

def require(value, message):
    if not value:
        raise ValueError(message)

def check(stage, setup, seven):
    require(setup.name=='Codex-Studio-Setup-'+VERSION+'-x64.exe','发布文件名与 Studio 版本不匹配')
    require(json.loads((stage/'payload/desktop/resources/app/package.json').read_text('utf-8-sig'))['version']==VERSION,'启动器版本与安装器不匹配')
    index=stage/'payload.json'
    payload=json.loads(index.read_text(encoding='utf8'))
    files=payload['files']
    require(payload['version']==VERSION and len(files)>=100,'版本或文件数不正确')
    require(sha(index) in (stage/'BuildInfo.cs').read_text('ascii'),'清单已改变')
    expected=set(files)
    for p in expected:
        validate(p)
        require('..' not in p.split('/') and not p.startswith('/'),'载荷路径越界')
    require({p.relative_to(stage/'payload').as_posix() for p in (stage/'payload').rglob('*') if p.is_file()}==expected,'暂存目录含未登记文件')
    pinned=json.loads((ROOT/'desktop/resources/app/pin.json').read_text('utf8'))
    require(payload['pins']==pinned['pins'],'待装配引擎映射不符')
    for rel,digest in pinned['files'].items():
        require(files.get('engine/'+rel)==digest,'固定运行时摘要错误：'+rel)
    for n in files:
        require(sha(stage/'payload'/n)==files[n],'打包期间文件发生变化：'+n)
    raw=subprocess.check_output([seven,'l','-slt','-sccUTF-8',str(setup)]).decode('utf8')
    items=[line[7:].replace('\\','/') for line in raw.splitlines() if line.startswith('Path = ')][1:]
    prefix='$PLUGINSDIR/payload/'
    aux={'$PLUGINSDIR/'+f for f in ('modern-wizard.bmp','nsDialogs.dll','System.dll','SetupHost.exe','payload.json','Uninstall.exe')}
    actual=[s[len(prefix):] for s in items if s.startswith(prefix)]
    require(len(actual)==len(files) and set(actual)==expected,'安装器内容与文件清单不同')
    require(set(items)-{prefix+k for k in actual}==aux and len(items)==len(actual)+len(aux),'安装器含意外的额外组件')
    with tempfile.TemporaryDirectory(prefix='studio-verify-',dir=str(stage.parent)) as tmp:
        subprocess.run([seven,'x','-y','-bd','-o'+tmp,str(setup)],check=True,stdout=subprocess.DEVNULL)
        extracted=Path(tmp)/'$PLUGINSDIR'
        require(sha(extracted/'SetupHost.exe')==sha(stage/'SetupHost.exe'),'安装辅助程序不匹配')
        require(sha(extracted/'payload.json')==sha(index),'内嵌清单不匹配')
        for name,digest in files.items():
            require(sha(extracted/'payload'/name)==digest,'解压内容校验失败：'+name)
    print('安装包核验通过：共 %d 个载荷文件，固定引擎 %d 项；未携带 MSIX、官方窗口包或 Skydive。'%(len(files),len(pinned['files'])))
    print('SHA-256：'+sha(setup))

def main():
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--stage',type=Path,required=True)
    ap.add_argument('--installer',type=Path,required=True)
    ap.add_argument('--sevenzip',type=Path)
    args=ap.parse_args()
    fallback=Path(os.environ.get('ProgramFiles',''))/'7-Zip/7z.exe'
    exe=args.sevenzip or (fallback if fallback.is_file() else shutil.which('7z'))
    require(exe,'请安装 7-Zip 以便独立校验最终文件')
    check(args.stage.resolve(strict=True),args.installer.resolve(strict=True),str(exe))

if __name__=='__main__':
    try:main()
    except (ValueError,OSError,subprocess.SubprocessError) as exc:
        print('独立校验失败：'+str(exc),file=sys.stderr)
        sys.exit(1)
