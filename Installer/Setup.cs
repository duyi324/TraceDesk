using System;
using System.IO;
using System.Linq;
using System.Drawing;
using System.Windows.Forms;
using System.Reflection;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using System.Security.Principal;
using Microsoft.Win32;
using System.Diagnostics;
[assembly: AssemblyVersion("0.1.0.0")]
[assembly: AssemblyFileVersion("0.1.0.0")]
class Setup:Form{
 const string thumb="E4CC0E01EE7C60C74B8712D3E8F23C1252998534";
 const string pub="TraceDesk-Lab.cer";
 static string path=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles),"TraceDesk");
 static string[] drivers={"TraceSerial","TraceUSB","TracePair"};
 CheckBox[] choices=new CheckBox[6];
 Button run=new Button();
 TextBox log=new TextBox();
 [DllImport("newdev.dll",CharSet=CharSet.Unicode,SetLastError=true)]
 static extern bool DiInstallDriver(IntPtr hwnd,string file,uint flags,out bool restart);
 static byte[] Resource(string name){
 using(var stream=Assembly.GetExecutingAssembly().GetManifestResourceStream(name))
 using(var mem=new MemoryStream()){
 if(stream==null)throw new Exception("缺少组件 "+name);
 stream.CopyTo(mem);return mem.ToArray();}
 }
 static X509Certificate2 Cert(){
 var c=new X509Certificate2(Resource(pub));
 if(c.Thumbprint!=thumb || c.HasPrivateKey)throw new Exception("证书校验失败");
 return c;
 }
 static bool Trust(StoreName name,bool add){
 using(var store=new X509Store(name,StoreLocation.LocalMachine)){
 store.Open(add?OpenFlags.ReadWrite:OpenFlags.ReadOnly);
 if(store.Certificates.Find(X509FindType.FindByThumbprint,thumb,false).Count>0)return true;
 if(add)store.Add(Cert());return add;}
 }
 static bool Trusted(){return Trust(StoreName.Root,false)&&Trust(StoreName.TrustedPublisher,false);}
 static bool SameApp(){try{return File.ReadAllBytes(Path.Combine(path,"App","TraceDesk.exe")).SequenceEqual(Resource("TraceDesk.exe"));}catch{return false;}}
 static bool Installed(string d){
 using(var k=Registry.LocalMachine.OpenSubKey(@"SYSTEM\CurrentControlSet\Services\"+d))return k!=null;
 }
 static void Put(string file,string dir,string target){
 Directory.CreateDirectory(dir);string dest=Path.Combine(dir,target);
 if(File.Exists(dest)&&File.ReadAllBytes(dest).SequenceEqual(Resource(file)))return;
 File.WriteAllBytes(dest,Resource(file));
 }
 static void Check(){
 Cert();
 foreach(var d in drivers){
 foreach(var ext in new[]{".inf",".sys",".cat"})if(Resource(d+ext).Length<128)throw new Exception("组件不完整");
 }
 Resource("Guide.txt");Resource("TraceDesk.exe");
 }
 [STAThread]static int Main(string[] args){
 try{Check();if(args.Contains("--check"))return 0;
 Application.EnableVisualStyles();Application.Run(new Setup());return 0;
 }catch(Exception e){MessageBox.Show(e.Message,"TraceDesk");return 1;}
 }
 void LabelAt(string s,int y,int h,float size,Color c){
 var l=new Label{Text=s,Left=24,Top=y,Width=550,Height=h,ForeColor=c,Font=new Font("Microsoft YaHei UI",size)}; Controls.Add(l);}
 Setup(){
 Text="TraceDesk 安装器 0.1.0 · 测试环境";Font=new Font("Microsoft YaHei UI",10);
 Icon=System.Drawing.Icon.ExtractAssociatedIcon(Application.ExecutablePath);BackColor=Color.White;ClientSize=new Size(600,586);StartPosition=FormStartPosition.CenterScreen;
 FormBorderStyle=FormBorderStyle.FixedDialog;MaximizeBox=false;AutoScaleMode=AutoScaleMode.Dpi;
 LabelAt("TraceDesk    /    选择安装组件",17,39,16,Color.MidnightBlue);
 LabelAt("仅供 Windows 10 / 11 x64 测试虚拟机。请先创建快照，关闭采集及串口工具。",62,47,10,Color.DarkSlateGray);
 bool trusted=Trusted();
 string[] titles={"TraceDesk 上位机 0.1.0    "+path,"串口监控    常见串口芯片及 MicroLink","USB 监控    WinUSB 兼容 ID 及 MicroLink 调试接口","虚拟串口    TracePair · 多对、开机恢复、监控","测试证书    本机受信任根和受信任发布者","创建或修复桌面快捷方式    TraceDesk（所有用户）"};
 for(int i=0;i<6;i++){
 bool exists=i==0?SameApp():i==4?trusted:i==5?File.Exists(LinkPath()):Installed(drivers[i-1])&&SamePackage(drivers[i-1]);
 bool staged=(i==1||i==2)&&!exists&&SamePackage(drivers[i-1]);
 var cb=new CheckBox{Text=titles[i]+(exists?"   [已检测到]":staged?"   [已预装]":""),Left=26,Top=105+i*35,Width=552,Height=32,Checked=i==5||(i==0&&!exists)||(i==1&&!staged&&!Installed("TraceSerial"))};
 choices[i]=cb;Controls.Add(cb);
 }
 choices[4].Enabled=!trusted;
 LabelAt("驱动需要测试签名环境。安装器不会修改启动策略。已有服务只表示已注册，不保证已加载。未连接设备时可能只预装驱动包。",325,52,9,Color.SaddleBrown);
 log.SetBounds(24,380,550,135);log.Multiline=true;log.ReadOnly=true;log.ScrollBars=ScrollBars.Vertical;log.BackColor=Color.AliceBlue;
 Controls.Add(log);
 Log(trusted?"已检测到原测试证书，无需再次导入。":"当前未检测到完整证书信任。只装上位机可不选证书。");
 Log("证书指纹 "+thumb);
 run.Text="安装所选组件";run.SetBounds(408,530,166,41);run.BackColor=Color.RoyalBlue;run.ForeColor=Color.White;run.FlatStyle=FlatStyle.Flat;
 run.Click+=Install;Controls.Add(run);
 }
 void Log(string s){log.AppendText(s+Environment.NewLine);log.Refresh();}

 static string LinkPath(){return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.CommonDesktopDirectory),"TraceDesk.lnk");}
 static void Shortcut(string app,string link){
   if(!File.Exists(app))throw new FileNotFoundException("未找到上位机，请勾选上位机组件。",app);
   dynamic shell=Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell",true));
   dynamic sc=shell.CreateShortcut(link);
   sc.TargetPath=app;sc.Arguments="";sc.WorkingDirectory=Path.GetDirectoryName(app);
   sc.Description="TraceDesk 设备监视器";sc.IconLocation=app+",0";sc.Save();
   dynamic check=shell.CreateShortcut(link);
   if(!File.Exists(link)||!String.Equals((string)check.TargetPath,app,StringComparison.OrdinalIgnoreCase))throw new IOException("快捷方式验证失败");
 }
 static bool SamePackage(string name){
   string root=Path.Combine(Environment.SystemDirectory,@"DriverStore\FileRepository");
   try{
     foreach(var folder in Directory.EnumerateDirectories(root,name+".inf_amd64_*")){
       try{if(new[]{".inf",".cat",".sys"}.All(ext=>File.ReadAllBytes(Path.Combine(folder,name+ext)).SequenceEqual(Resource(name+ext))))return true;}
       catch(IOException){}catch(UnauthorizedAccessException){}
     }
   }catch(IOException){}catch(UnauthorizedAccessException){}
   return false;
 }
 static int ActiveLegacyPair(){
   using(var serial=Registry.LocalMachine.OpenSubKey(@"HARDWARE\DEVICEMAP\SERIALCOMM")){
     if(serial==null)return 0;
     string a=serial.GetValue(@"\Device\TracePair0") as string,b=serial.GetValue(@"\Device\TracePair1") as string;
     int x,y;
     if(a!=null&&b!=null&&a.StartsWith("COM")&&b.StartsWith("COM")&&int.TryParse(a.Substring(3),out x)&&int.TryParse(b.Substring(3),out y)&&x!=y&&x>=1&&y>=1&&x<=999&&y<=999)return x|(y<<16);
     return 0;
   }
 }
 static int Submit(IntPtr window,string driver,string inf, out bool restart){
    restart=false;
    if(driver=="TracePair"){
       if(DiInstallDriver(window,inf,0,out restart))return 0;
       return Marshal.GetLastWin32Error();
    }
    return Pnp(inf,true,out restart);
 }
 static int Pnp(string inf,bool bind,out bool restart){
    restart=false;
    var info=new ProcessStartInfo(Path.Combine(Environment.SystemDirectory,"pnputil.exe"),"/add-driver \""+inf+"\""+(bind?" /install":"")){UseShellExecute=false,CreateNoWindow=true};
    using(var p=Process.Start(info)){
       p.WaitForExit();
       if(p.ExitCode==3010){restart=true;return 0;}
       return p.ExitCode;
    }
 }
 static bool NeedsBindingCheck(string driver,int code,bool stored,bool registered){
    return (driver=="TraceSerial"||driver=="TraceUSB") &&
           ((code==259&&stored)||(code==0&&!registered));
 }
 void Install(object o,EventArgs e){
 if(!choices.Any(c=>c.Checked)){Log("请先勾选组件。");return;}
 if(!new WindowsPrincipal(WindowsIdentity.GetCurrent()).IsInRole(WindowsBuiltInRole.Administrator)){
    Log("请以管理员身份运行本安装器。");return;}
 run.Enabled=false;
 try{
 bool reboot=false;int errors=0,pending=0;
 string app=Path.Combine(path,"App","TraceDesk.exe");
 if(choices[0].Checked){
    try{Put("TraceDesk.exe",Path.Combine(path,"App"),"TraceDesk.exe");Put("Guide.txt",path,"使用说明.txt");Log("上位机已安装至 "+app);}
    catch(Exception ex){errors++;Log("上位机安装失败："+ex.Message);}
 }
 if(!choices[0].Checked&&!File.Exists(app))app=Path.Combine(path,"App","TraceDesk-Rust.exe");
 if(choices[5].Checked){
    try{Shortcut(app,LinkPath());Log("已创建并核对桌面快捷方式："+LinkPath());}
    catch(Exception ex){errors++;Log("快捷方式创建失败："+ex.Message);}
 }
 if(choices[4].Checked&&!Trusted()){
    if(MessageBox.Show("将证书加入本机受信任根和受信任发布者，系统会信任用它签名的代码。仅在隔离测试虚拟机中继续。请核对指纹："+Environment.NewLine+thumb,"确认系统信任变更",MessageBoxButtons.YesNo,MessageBoxIcon.Warning,MessageBoxDefaultButton.Button2)==DialogResult.Yes){
       Trust(StoreName.Root,true);Trust(StoreName.TrustedPublisher,true);Log("测试证书已导入。");
    }else{errors++;Log("已取消证书导入。");}
 }
 for(int i=0;i<3;i++)if(choices[i+1].Checked){
    string d=drivers[i],dir=Path.Combine(path,"Drivers",d);
    try{
       if(Installed(d)&&SamePackage(d)){Log(d+" 已注册且驱动仓库存在相同包，跳过。");continue;}
       if(!Trusted())throw new Exception("未检测到完整的测试证书信任，已跳过。");
       foreach(string ext in new[]{".inf",".cat",".sys"})Put(d+ext,dir,d+ext);
       bool req;Log("正在安装 "+d);
       int previous=d=="TracePair"?ActiveLegacyPair():0;
       int err=Submit(Handle,d,Path.Combine(dir,d+".inf"),out req);
       reboot|=req;
       if(d=="TracePair"&&err==0){
         reboot=true;
         if(previous!=0){
           using(var k=Registry.LocalMachine.CreateSubKey(@"SYSTEM\CurrentControlSet\Services\TracePair\Parameters")){
             if(k.GetValue("Pair00")==null){k.SetValue("Pair00",previous,RegistryValueKind.DWord);Log("已保存旧版正在运行的串口对。");}
           }
         }
         Log("TracePair 升级后请重启 Windows，以便启动多对管理服务。");
       }
       bool stored=err==259&&SamePackage(d);
       if(err==259&&d!="TracePair"&&!stored){
         int stage=Pnp(Path.Combine(dir,d+".inf"),false,out req);
         reboot|=req;
         stored=stage==0||SamePackage(d);
         if(!stored)throw new Exception("设备匹配返回 259，单独预装也未确认成功，返回码 "+stage+"。请检查 Windows\\INF\\setupapi.dev.log。");
       }
       bool registered=Installed(d);
       if(NeedsBindingCheck(d,err,stored,registered)){
         pending++;
         Log(d+" 驱动包已入库，尚未确认挂载到目标设备。"+(registered?"服务已注册。":"服务尚未注册。"));
         if(err==259)Log("Windows 返回 259，当前没有匹配设备，或系统已选用优先级更高或更新的驱动。");
         Log(d=="TraceSerial"?"连接支持的实体串口后检查监控通道。虚拟串口只需 TracePair。":"连接支持的 USB 接口后检查监控通道。");
         continue;
       }
       if(err==259&&registered&&stored){Log(d+" 返回 259，已核对同一驱动包和服务，无需重复安装。");continue;}
       if(err!=0)throw new Exception("错误 "+err+" "+new Win32Exception(err).Message+"  请核对设备连接和 Windows\\INF\\setupapi.dev.log。");
       Log(d+" 驱动包已提交。"+(Installed(d)?"已检测到服务。":"未检测到服务，可能仅预装，请核对目标设备。"));
    }catch(Exception ex){errors++;Log(d+"："+ex.Message);}
 }
 if(pending>0)Log("有 "+pending+" 个驱动包已入库，设备挂载待确认。");
 if(errors>0)Log("有 "+errors+" 项未完成，其他已完成的组件已保留。");
 else if(pending==0)Log("所选步骤完成。");
 if(reboot)Log("请手动重启虚拟机。");
 }catch(Exception ex){Log("未完成："+ex.Message);}
 finally{run.Enabled=true;}
 }
}
