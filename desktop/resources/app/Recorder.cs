using System;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Speech.Synthesis;
using System.Speech.AudioFormat;
using System.Web.Script.Serialization;

// 整段模式输出 WAV，流式模式连续输出 PCM。音频通过匿名管道发送，不产生录音文件。
internal static class Recorder
{
    private const int Rate = 16000, BytesPerSec = Rate*2, Limit = 180;
    private const uint Mapper = 0xffffffff;
    [StructLayout(LayoutKind.Sequential, Pack=2)]
    private struct Format {
        public ushort tag, channels;
        public uint rate, bytes;
        public ushort block, bits, extra;
    }
    [StructLayout(LayoutKind.Sequential)]
    private struct Header {
        public IntPtr data;
        public uint length, recorded;
        public UIntPtr user;
        public uint flags, loops;
        public IntPtr next;
        public UIntPtr reserved;
    }
    [DllImport("winmm.dll")] private static extern uint waveInOpen(out IntPtr h, uint id, ref Format f, IntPtr callback, IntPtr instance, uint flags);
    [DllImport("winmm.dll")] private static extern uint waveInPrepareHeader(IntPtr h, IntPtr buffer, uint size);
    [DllImport("winmm.dll")] private static extern uint waveInUnprepareHeader(IntPtr h, IntPtr buffer, uint size);
    [DllImport("winmm.dll")] private static extern uint waveInAddBuffer(IntPtr h, IntPtr buffer, uint size);
    [DllImport("winmm.dll")] private static extern uint waveInStart(IntPtr h);
    [DllImport("winmm.dll")] private static extern uint waveInStop(IntPtr h);
    [DllImport("winmm.dll")] private static extern uint waveInReset(IntPtr h);
    [DllImport("winmm.dll")] private static extern uint waveInClose(IntPtr h);
    private static readonly ManualResetEvent Finished = new ManualResetEvent(false);
    private static readonly JavaScriptSerializer Json = new JavaScriptSerializer();
    private static volatile bool accepted;
    private static void Emit(string kind,string content) {
        Console.WriteLine(Json.Serialize(new {type=kind,text=content}));
        Console.Out.Flush();
    }
    private static void OnInput() {
        try { accepted=Console.ReadLine()=="stop"; }
        catch { accepted=false; }
        Finished.Set();
    }
    private static void Check(uint rc) { if(rc!=0)throw new IOException("无法使用默认录音设备"); }
    // 流式模式使用八个 80 毫秒缓冲区，按录音顺序投递，结束时冲刷最后的非整帧。
    private const int FrameSize=BytesPerSec*80/1000, QueueDepth=8;
    private const uint CallbackEvent=0x50000, DoneFlag=1;
    private static void StreamAudio() {
        var ctrl=new Thread(OnInput){IsBackground=true};
        ctrl.Start();
        var fmt=new Format{tag=1,channels=1,rate=Rate,bytes=BytesPerSec,block=2,bits=16,extra=0};
        IntPtr handle=IntPtr.Zero;
        var packets=new IntPtr[QueueDepth];
        var memory=new IntPtr[QueueDepth];
        int prepared=0, index=0, total=0;
        uint size=(uint)Marshal.SizeOf(typeof(Header));
        byte[] frame=new byte[FrameSize];
        using(var ready=new AutoResetEvent(false)){
            try{
                if(Finished.WaitOne(0))return;
                Check(waveInOpen(out handle,Mapper,ref fmt,ready.SafeWaitHandle.DangerousGetHandle(),IntPtr.Zero,CallbackEvent));
                for(int i=0;i<QueueDepth;i++){
                    memory[i]=Marshal.AllocHGlobal(FrameSize);
                    packets[i]=Marshal.AllocHGlobal((int)size);
                    var hdr=new Header{data=memory[i],length=FrameSize};
                    Marshal.StructureToPtr(hdr,packets[i],false);
                    Check(waveInPrepareHeader(handle,packets[i],size));
                    prepared++;
                    Check(waveInAddBuffer(handle,packets[i],size));
                }
                Check(waveInStart(handle));
                Emit("ready","正在录音");
                var start=System.Diagnostics.Stopwatch.StartNew();
                var signals=new WaitHandle[]{Finished,ready};
                bool closing=false;
                while(true){
                    if(!closing){
                        int signal=WaitHandle.WaitAny(signals,1000);
                        if(signal==0||start.ElapsedMilliseconds>=Limit*1000){
                            if(signal==0&&!accepted){Emit("done","cancelled");return;}
                            closing=true;
                            Check(waveInStop(handle));
                            Check(waveInReset(handle));
                        }
                    }
                    for(int i=0;i<QueueDepth;i++){
                        IntPtr ptr=packets[index];
                        var h=(Header)Marshal.PtrToStructure(ptr,typeof(Header));
                        if((h.flags&DoneFlag)==0)break;
                        int n=Math.Min((int)h.recorded,FrameSize)&~1;
                        n=Math.Min(n,BytesPerSec*Limit-total);
                        if(n>0){
                            Marshal.Copy(memory[index],frame,0,n);
                            total+=n;
                            Emit("pcm",Convert.ToBase64String(frame,0,n));
                        }
                        if(!closing)Check(waveInAddBuffer(handle,ptr,size));
                        index=(index+1)%QueueDepth;
                    }
                    if(closing||total>=BytesPerSec*Limit)break;
                    if(start.ElapsedMilliseconds>3500&&total==0)throw new IOException("未收到录音帧");
                }
            }finally{
                if(handle!=IntPtr.Zero){
                    waveInReset(handle);
                    for(int j=0;j<prepared;j++)waveInUnprepareHeader(handle,packets[j],size);
                    waveInClose(handle);
                }
                for(int j=0;j<QueueDepth;j++){
                    if(packets[j]!=IntPtr.Zero)Marshal.FreeHGlobal(packets[j]);
                    if(memory[j]!=IntPtr.Zero)Marshal.FreeHGlobal(memory[j]);
                }
                Array.Clear(frame,0,frame.Length);
            }
        }
        Emit("done","finished");
    }

    private static byte[] Record() {
        var ctrl=new Thread(OnInput){IsBackground=true};
        ctrl.Start();
        var fmt=new Format{tag=1,channels=1,rate=Rate,bytes=BytesPerSec,block=2,bits=16,extra=0};
        IntPtr handle=IntPtr.Zero, audio=IntPtr.Zero, ptr=IntPtr.Zero;
        var size=(uint)Marshal.SizeOf(typeof(Header));
        bool prepared=false;
        try {
            if(Finished.WaitOne(0))return null;
            Check(waveInOpen(out handle,Mapper,ref fmt,IntPtr.Zero,IntPtr.Zero,0));
            audio=Marshal.AllocHGlobal(BytesPerSec*Limit);
            var head=new Header{data=audio,length=BytesPerSec*Limit};
            ptr=Marshal.AllocHGlobal((int)size);
            Marshal.StructureToPtr(head,ptr,false);
            Check(waveInPrepareHeader(handle,ptr,size));prepared=true;
            Check(waveInAddBuffer(handle,ptr,size));
            Check(waveInStart(handle));
            Emit("ready","录音中");
            if(!Finished.WaitOne(Limit*1000)){
               Emit("error","录音已满三分钟，已取消且未上传。");
               return null;
            }
            if(!accepted)return null;
            Check(waveInStop(handle));Check(waveInReset(handle));
            head=(Header)Marshal.PtrToStructure(ptr,typeof(Header));
            var length=(int)Math.Min(head.recorded,(uint)(BytesPerSec*Limit))&~1;
            if(length<BytesPerSec/5){Emit("error","录音太短，请按下麦克风后再开始说话。");return null;}
            var bytes=new byte[length];
            Marshal.Copy(audio,bytes,0,length);
            return bytes;
        } finally {
            if(handle!=IntPtr.Zero){
                waveInReset(handle);
                if(prepared)waveInUnprepareHeader(handle,ptr,size);
                waveInClose(handle);
            }
            if(ptr!=IntPtr.Zero)Marshal.FreeHGlobal(ptr);
            if(audio!=IntPtr.Zero)Marshal.FreeHGlobal(audio);
        }
    }
    private static byte[] Sample() {
        // 自检不访问麦克风。通过和录音相同的 PCM 编码路径生成普通话样本。
        using(var ms=new MemoryStream())
        using(var voice=new SpeechSynthesizer()){
            voice.SelectVoiceByHints(VoiceGender.NotSet, VoiceAge.NotSet, 0, new System.Globalization.CultureInfo("zh-CN"));
            voice.SetOutputToAudioStream(ms,new SpeechAudioFormatInfo(Rate,AudioBitsPerSample.Sixteen,AudioChannel.Mono));
            voice.Speak("今天的天气很好，我们一起去公园散步。");
            voice.SetOutputToNull();
            return ms.ToArray();
        }
    }
    private static byte[] Wav(byte[] pcm) {
        using(var output=new MemoryStream())
        using(var writer=new BinaryWriter(output)){
            writer.Write(Encoding.ASCII.GetBytes("RIFF"));writer.Write(36+pcm.Length);
            writer.Write(Encoding.ASCII.GetBytes("WAVEfmt "));writer.Write(16);
            writer.Write((short)1);writer.Write((short)1);writer.Write(Rate);writer.Write(BytesPerSec);
            writer.Write((short)2);writer.Write((short)16);writer.Write(Encoding.ASCII.GetBytes("data"));
            writer.Write(pcm.Length);writer.Write(pcm);return output.ToArray();
        }
    }
    public static int Main(string[] args) {
        Console.OutputEncoding=new UTF8Encoding(false);
        try{
            if(args.Length==1 && args[0]=="--stream"){StreamAudio();return 0;}
            if(args.Length!=1 || (args[0]!="--record" && args[0]!="--sample"))return 2;
            byte[] pcm;
            if(args[0]=="--sample"){Emit("ready","本地样本");pcm=Sample();}else pcm=Record();
            if(pcm==null){Emit("done","cancelled");return 0;}
            var wav=Wav(pcm);
            for(int i=0;i<wav.Length;i+=24576)Emit("chunk",Convert.ToBase64String(wav,i,Math.Min(24576,wav.Length-i)));
            Emit("done","finished");
            Array.Clear(pcm,0,pcm.Length);Array.Clear(wav,0,wav.Length);
            return 0;
        }catch(Exception){Emit("error","无法录音，请检查默认麦克风和 Windows 的桌面应用麦克风权限。");return 3;}
    }
}
