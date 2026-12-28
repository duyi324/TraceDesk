# TraceDesk 0.1.0

Windows x64 设备监控与串口调试工具。当前版本供 Windows 10 2004 及以上版本的测试虚拟机使用。驱动为实验版，安装前请保留虚拟机快照。

## 项目结构

- Rust 包含桌面应用、设备树、会话视图、串口调试助手和协议示例。
- Drivers 包含 TraceSerial 和 TraceUSB 过滤驱动，以及 TracePair 虚拟串口驱动。虚拟串口使用自己的监控通道。
- Installer 包含单文件安装器及管理员权限清单。
- [使用说明](docs/Guide.txt) 介绍安装、操作及故障排查。
- [验收脚本](Tests/Test-TracePair.ps1) 核对虚拟端口配对、双向收发和监控数据。

## 构建

使用 PowerShell 7 和 x64 Visual Studio 开发者环境。需安装 MSVC C++ 工具、Rust 2024 edition 对应的稳定版 MSVC 工具链、Windows SDK 与 WDK 10.0.26100.0、KMDF 1.31 和 .NET Framework 4.x。未初始化开发者环境时，驱动脚本尝试加载 Visual Studio 18 Enterprise。

~~~powershell
.\Build.ps1
~~~

默认执行 Rust 测试、发布构建、驱动编译、InfVerif 和 Inf2Cat。输出位于 out 目录。首次构建需要下载 Cargo.lock 锁定的依赖，已缓存时可加 -Offline。WDK 单独安装时可用 -WdkRoot 指定根目录。

如需生成测试安装包，请在当前用户的个人证书库中准备带私钥的代码签名证书。省略 -Certificate 时使用原测试证书指纹。仓库不含证书私钥，克隆仓库不会复制签名能力。

~~~powershell
.\Build.ps1 -Package -Certificate '替换为证书指纹'
~~~

## 虚拟机验收

1. 关闭串口应用与旧版 TraceDesk，安装上位机和 TracePair，重启测试虚拟机。
2. 创建 COM11 ↔ COM12 和 COM13 ↔ COM14。设备树应显示虚拟标识和对端。最多可管理 16 对。关闭所有占用这些端口及监控的会话。
3. 在管理员 PowerShell 中运行下列第一条命令。重启后，在打开 TraceDesk 前执行第二条命令核对恢复情况。

~~~powershell
.\Tests\Test-TracePair.ps1 -Ports 11,12,13,14
.\Tests\Test-TracePair.ps1 -Ports 11,12,13,14 -CheckOnly
~~~

脚本先核对虚拟端口映射，再向每个测试端口写入一个字节并验证对端、TX 和 RX。仅检查模式不会发送数据。请选用空闲的专用测试端口。端口号冲突时请先处理占用，再到虚拟串口管理中重试。
