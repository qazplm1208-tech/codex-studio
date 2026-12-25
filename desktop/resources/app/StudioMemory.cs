// 仅管理这份 Studio 的桌面渲染子进程。无任意路径、进程号、远程或提权入口。
// 检查后如果窗口已恢复、进程正在工作、内存压力解除或句柄不匹配，立即停止。
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Management;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Web.Script.Serialization;

internal static class StudioMemory {
    [StructLayout(LayoutKind.Sequential)]
    struct MemoryStatus {
        public uint Size, Load;
        public ulong Total, Available, PageTotal, PageFree, VirtualTotal, VirtualFree, Extended;
    }
    [DllImport("kernel32.dll")] static extern bool GlobalMemoryStatusEx(ref MemoryStatus value);
    [DllImport("kernel32.dll")] static extern IntPtr OpenProcess(uint access, bool inherit, int id);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);
    [DllImport("kernel32.dll")] static extern bool GetExitCodeProcess(IntPtr handle,out uint code);
    [DllImport("kernel32.dll")] static extern bool GetProcessTimes(IntPtr handle, out long start, out long end, out long kernel, out long user);
    [DllImport("kernel32.dll",CharSet=CharSet.Unicode)] static extern bool QueryFullProcessImageName(IntPtr handle,int flags,StringBuilder path,ref int length);
    [DllImport("kernel32.dll")] static extern bool K32EmptyWorkingSet(IntPtr handle);
    delegate bool WindowProc(IntPtr window,IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumWindows(WindowProc fn,IntPtr data);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] static extern bool IsIconic(IntPtr window);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window,out int process);

    const long MiB=1024*1024;
    internal sealed class Result {
        public string state="skip";
        public int candidates,trimmed;
        public long before,after;
    }
    sealed class Item {
        public int Id, Parent;
        public bool Main, Renderer;
        public long Bytes, Born, Cpu;
    }
    static bool Pressure() {
        var status=new MemoryStatus();
        status.Size=(uint)Marshal.SizeOf(status);
        return GlobalMemoryStatusEx(ref status) && status.Total>0 &&
            status.Available<Math.Min(status.Total/8,(ulong)(3*1024*MiB));
    }
    static string Image() {
        string origin=Path.GetDirectoryName(typeof(StudioMemory).Assembly.Location);
        if(!origin.EndsWith(@"\desktop\resources\app",StringComparison.OrdinalIgnoreCase))return null;
        var root=Directory.GetParent(origin).Parent.Parent;
        var path=Path.Combine(root.FullName,@"app\ChatGPT.exe");
        if(!File.Exists(path))return null;
        foreach(var x in new[]{root.FullName,Path.GetDirectoryName(path),path}){
            if((File.GetAttributes(x)&FileAttributes.ReparsePoint)!=0)return null;
        }
        return path;
    }
    static bool Same(IntPtr handle,string expected) {
        var s=new StringBuilder(32768);
        int size=s.Capacity;
        return QueryFullProcessImageName(handle,0,s,ref size)&&String.Equals(s.ToString(),expected,StringComparison.OrdinalIgnoreCase);
    }
    static bool Read(IntPtr handle,Item item,bool initial) {
        long born,end,kernel,user;
        uint code;
        if(!GetExitCodeProcess(handle,out code)||code!=259||!GetProcessTimes(handle,out born,out end,out kernel,out user))return false;
        if(initial){
            item.Born=born;item.Cpu=user+kernel;
            return true;
        }
        return item.Born==born && user+kernel>=item.Cpu && user+kernel-item.Cpu<=160000;
    }
    static Dictionary<int,Item> Own(string image) {
        var all=new Dictionary<int,Item>();
        int session;
        using(var process=Process.GetCurrentProcess())session=process.SessionId;
        const string select="SELECT Name, ProcessId, ParentProcessId, CommandLine, ExecutablePath FROM Win32_Process WHERE Name='ChatGPT.exe' AND SessionId=";
        using(var search=new ManagementObjectSearcher(select+session))
        using(var matches=search.Get()){
            foreach(ManagementObject row in matches)using(row){
                if(!String.Equals(row["ExecutablePath"] as string,image,StringComparison.OrdinalIgnoreCase))continue;
                var line=row["CommandLine"] as string;
                if(String.IsNullOrEmpty(line))continue;
                var item=new Item{Id=Convert.ToInt32(row["ProcessId"]),Parent=Convert.ToInt32(row["ParentProcessId"]),
                    Renderer=(" "+line+" ").Contains(" --type=renderer "),Main=!line.Contains("--type=")};
                all[item.Id]=item;
            }
        }
        return all;
    }
    // 必须至少见到一个属于本程序的顶层窗口，且全部隐藏或最小化。
    static bool Hidden(Dictionary<int,Item> all) {
        bool seen=false,visible=false;
        int foreground;
        GetWindowThreadProcessId(GetForegroundWindow(),out foreground);
        if(all.ContainsKey(foreground))return false;
        bool complete=EnumWindows(delegate(IntPtr win,IntPtr data){
            int pid; GetWindowThreadProcessId(win,out pid);
            Item process;
            if(all.TryGetValue(pid,out process)){
                if(process.Main)seen=true;
                if(IsWindowVisible(win)&&!IsIconic(win))visible=true;
            }
            return true;
        },IntPtr.Zero);
        return complete&&seen&&!visible;
    }
    static long Bytes(int id) {
        try{using(var p=Process.GetProcessById(id))return p.WorkingSet64;}catch{return -1;}
    }
    internal static Result Run(bool apply,Func<bool> pressure,Func<bool> quiet,TimeSpan minAge) {
        var result=new Result();
        if(!pressure()||!quiet()){result.state="busy";return result;}
        var image=Image();
        if(image==null)return result;
        var all=Own(image);
        if(!Hidden(all)){result.state="visible";return result;}
        var cold=new List<Item>();
        foreach(var item in all.Values){
            Item parent;
            if(!item.Renderer||!all.TryGetValue(item.Parent,out parent)||!parent.Main)continue;
            item.Bytes=Bytes(item.Id);
            if(item.Bytes<160*MiB)continue;
            IntPtr h=OpenProcess(0x1000,false,item.Id);
            if(h==IntPtr.Zero)continue;
            try{
                if(!Same(h,image)||!Read(h,item,true)||DateTime.UtcNow-DateTime.FromFileTimeUtc(item.Born)<minAge)continue;
                cold.Add(item);
            }finally{CloseHandle(h);}
        }
        result.candidates=cold.Count;
        if(cold.Count==0){result.state="small";return result;}
        result.state="hidden";
        if(!apply)return result;
        cold.Sort((x,y)=>y.Bytes.CompareTo(x.Bytes));
        Thread.Sleep(650);
        // 仅申请查询和整理工作集所需权限，不读取进程正文或改变用户窗口状态。
        var checkedAgain=Own(image);
        foreach(var item in cold) {
            if(result.trimmed>=2||!pressure()||!quiet()||!Hidden(checkedAgain))break;
            Item now,parent;
            if(!checkedAgain.TryGetValue(item.Id,out now)||!now.Renderer||now.Parent!=item.Parent||
               !checkedAgain.TryGetValue(now.Parent,out parent)||!parent.Main)continue;
            IntPtr h=OpenProcess(0x1100,false,item.Id);
            if(h==IntPtr.Zero)continue;
            try{
                if(!Same(h,image)||!Read(h,item,false))continue;
                long before=Bytes(item.Id);
                if(before<160*MiB||!Hidden(checkedAgain)||!K32EmptyWorkingSet(h))continue;
                long after=Bytes(item.Id);
                // 空闲进程在整理后可能暂为零页。用单独的失败值区分查询错误。
                if(after<0)continue;
                result.before+=before;result.after+=after;result.trimmed++;
            }finally{CloseHandle(h);}
        }
        result.state=result.trimmed==0?"busy":"trimmed";
        return result;
    }

    static bool Quiet() {
        var dir=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
            @"CodexPinned-0.177.4\live-compact\usage-v1");
        if(!Directory.Exists(dir))return false;
        bool seen=false;
        foreach(string p in Directory.EnumerateFiles(dir,"usage-*.jsonl")){
            if(DateTime.UtcNow-File.GetLastWriteTimeUtc(p)<TimeSpan.FromMinutes(5))return false;
            seen=true;
        }
        return seen;
    }

    static int Main(string[] args) {
        if(args.Length!=1||(args[0]!="--observe"&&args[0]!="--trim"))return 2;
        try{
            var result=Run(args[0]=="--trim",Pressure,Quiet,TimeSpan.FromMinutes(5));
            Console.WriteLine(new JavaScriptSerializer().Serialize(result));
            return 0;
        }catch{Console.Error.WriteLine("无法核对后台状态，未继续回收。");return 1;}
    }
}
