# TraceDesk

Windows x64 上的多设备通信监控与串口调试工具。适用于嵌入式联调，例如同时观察同一块开发板的两个串口和一个 USB 调试接口。

**当前基线为 v0.1.0**。主分支保留该版本的功能。[开发分支](https://github.com/duyi324/TraceDesk/tree/feature/monitor-workspace) 用于迭代多会话工作区和报文分析。内核驱动仍处于测试阶段，优先在有快照的虚拟机中验证。

[使用说明](docs/Guide.txt) · [专用测试机安装与回退](docs/Physical-PC.md) · [串口协议示例](Rust/examples)

## 从哪里开始

| 任务 | 操作 | 需要的组件 |
|---|---|---|
| 先看界面与报文 | 打开演示数据，尝试筛选、查看字节、导出 | 上位机 |
| 主动收发数据 | 在串口调试助手中选择空闲端口，连接后配置协议和波形 | 上位机及设备原有串口驱动 |
| 观察其他程序的串口读写 | 双击串口，选择串口监控 | 实体设备需 TraceSerial，虚拟端口用 TracePair |
| 观察 USB 传输 | 选择匹配的 USB 接口，核对监控通道 | TraceUSB 和原功能驱动 |
| 创建虚拟串口对 | 在虚拟串口管理中选择两个空闲 COM 号，最多 16 对 | TracePair |
| 监控网卡 | 选择流量统计或以太网帧 | 统计使用系统计数器，抓帧另需 Npcap |

监控驱动仅适用于 INF 中匹配的设备。一个 USB 复合设备可有多个接口，请按 VID、PID、接口编号和通道选择。只监控你有权访问的设备和流量。抓包、导出文件和诊断信息可能含敏感内容，请勿提交至仓库。

## 只构建上位机

安装 Windows x64 MSVC Rust 工具链、Visual Studio C++ 构建工具及 Windows SDK。在仓库根目录执行以下命令。首次运行 Cargo 需要下载依赖，启动上位机会请求管理员权限。

~~~powershell
cargo test --manifest-path Rust/Cargo.toml --release --locked
cargo run --manifest-path Rust/Cargo.toml --release --locked
~~~

## 项目结构

| 路径 | 内容 |
|---|---|
| [Rust/src](Rust/src) | 桌面界面、设备枚举、数据监控与解析 |
| [Drivers](Drivers) | TraceSerial、TraceUSB 和 TracePair 的源码、INF 及构建脚本 |
| [Installer](Installer) | Windows 安装器与 UAC 清单 |
| [Tests](Tests) | 安装包自检及虚拟串口验收脚本 |
| [Build.ps1](Build.ps1) | 构建、验证、可选签名与打包 |

## 完整构建与签名

使用 PowerShell 7 和 x64 Visual Studio 开发者环境。需安装 MSVC C++ 工具、Rust 2024 edition 对应的稳定版 MSVC 工具链、Windows SDK 与 WDK 10.0.26100.0、KMDF 1.31 和 .NET Framework 4.x。未初始化开发者环境时，驱动脚本尝试加载 Visual Studio 18 Enterprise。

~~~powershell
.\Build.ps1
~~~

默认执行 Rust 测试、发布构建、驱动编译、InfVerif 和 Inf2Cat。输出位于 out 目录。首次构建需要下载 Cargo.lock 锁定的依赖，已缓存时可加 -Offline。WDK 单独安装时可用 -WdkRoot 指定根目录。

如需生成测试安装包，请在当前用户的个人证书库中准备带私钥的代码签名证书。省略 -Certificate 时使用原测试证书指纹。仓库不含证书私钥，克隆仓库不会复制签名能力。

~~~powershell
.\Build.ps1 -Package -Certificate '替换为证书指纹'
~~~

生成的安装器位于 out/TraceDesk-Setup-0.1.0-Lab.exe。可使用 Windows PowerShell 运行 Tests/Test-Installer.ps1 检查安装器资源和状态判断，不会安装组件。

## 虚拟机验收

1. 关闭串口应用与旧版 TraceDesk，安装上位机和 TracePair，重启测试虚拟机。
2. 创建 COM11 ↔ COM12 和 COM13 ↔ COM14。设备树应显示虚拟标识和对端。最多可管理 16 对。关闭所有占用这些端口及监控的会话。
3. 在管理员 PowerShell 中运行下列第一条命令。重启后，在打开 TraceDesk 前执行第二条命令核对恢复情况。

~~~powershell
.\Tests\Test-TracePair.ps1 -Ports 11,12,13,14
.\Tests\Test-TracePair.ps1 -Ports 11,12,13,14 -CheckOnly
~~~

脚本先核对虚拟端口映射，再向每个测试端口写入一个字节并验证对端、TX 和 RX。仅检查模式不会发送数据。请选用空闲的专用测试端口。端口号冲突时请先处理占用，再到虚拟串口管理中重试。

