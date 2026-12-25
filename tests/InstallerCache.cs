// 与生产助手源码编译在同一临时测试程序中，绝不发布本文件或测试入口。
using System;
using System.IO;
using System.Text.RegularExpressions;
using System.Threading;

internal static partial class OfficialDesktop {
    internal static int TestCache(){
        var root=Path.GetDirectoryName(typeof(OfficialDesktop).Assembly.Location);
        Check(Regex.IsMatch(Path.GetFileName(root),@"^cache-io-[0-9a-f]{12}$")&&
              File.Exists(Path.Combine(root,"sample.txt")),"请从隔离试验脚本启动。");
        string old=Path.Combine(root,"a.txt"),next=Path.Combine(root,"b.txt");
        File.WriteAllText(old,"原缓存");
        File.WriteAllText(next,"新试验数据");
        Phase("发布缓存副本");
        using(var read=File.OpenRead(old)){
            OptionalCache(()=>Replace(next,old),true);
            Check(deferred&&File.ReadAllText(old)=="原缓存"&&File.Exists(next),"只读占用时不应修改旧缓存");
        }
        Replace(next,old);
        Check(File.ReadAllText(old)=="新试验数据","解除占用后应能正常更新");
        int tries=0;
        var result=RetryFile(()=>{
            if(++tries<3)throw new IOException("测试占用",unchecked((int)0x80070020));
            return 1;
        });
        Check(tries==3&&result==1,"临时冲突应短暂等待后重试");
        bool stopped=false;
        try{OptionalCache(()=>{throw new IOException("模拟写入失败");},false);}
        catch(IOException){stopped=true;}
        Check(stopped,"未处理完候选文件时必须报告写入失败");
        stopped=false;
        try{OptionalCache(()=>{throw new Failure("测试完整性失败");},true);}
        catch(Failure){stopped=true;}
        Check(stopped,"签名和完整性校验不能被缓存容错吞掉");
        Phase("提取官方组件");item=7;length=162;
        var error=Diagnostic(new IOException("不应显示的私有目录",unchecked((int)0x80070070)));
        Check(error.Contains("0x80070070")&&error.Contains("提取官方组件")&&error.Contains("第 7 项")&&
            error.Contains("磁盘")&&!error.Contains("私有目录"),"错误提示需要包含阶段和代码且不暴露目录");
        Console.WriteLine("安装缓存回归通过：占用不覆盖、解除后可更新、真实失败仍中止、错误阶段和系统代码可见。");
        return 0;
    }
}
internal static class InstallerCacheTests {
    public static int Main(){
        Console.OutputEncoding=new System.Text.UTF8Encoding(false);
        try{return OfficialDesktop.TestCache();}
        catch(Exception ex){Console.Error.WriteLine("缓存回归未通过："+ex.Message);return 1;}
    }
}
