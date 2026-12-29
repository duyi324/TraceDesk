# TraceDesk

Windows x64 上的多设备通信监控与串口调试工具。适用于嵌入式联调，例如同时观察同一块开发板的两个串口和一个 USB 调试接口。

**当前基线为 v0.1.0**。主分支保留该版本的功能。[开发分支](https://github.com/duyi324/TraceDesk/tree/feature/monitor-workspace) 用于迭代多会话工作区和报文分析。内核驱动仍处于测试阶段，优先在有快照的虚拟机中验证。

[使用说明](docs/Guide.txt) · [专用测试机安装与回退](docs/Physical-PC.md) · [串口协议示例](Rust/examples)

## 开发分支 · 多会话工作区

本分支在 0.1.0 上持续开发，已移除经典界面。主分支保留基线功能。仅更新本分支的界面和分析工具时，无需重新安装同版本驱动。

| 入口 | 操作 |
|---|---|
| 工作区 | 打开 JSONL 记录、演示数据，或用 JSON 保存和恢复设备、协议、过滤条件及会话布局 |
| 设备 | 刷新设备、查看驱动诊断、管理虚拟串口 |
| 串口调试 | 选择独占端口、打开虚拟设备与自动化测试或波形演示 |
| 视图与布局 | 调整原始数据样式、平铺、上下或左右排列、自由调整子窗口 |
| 左侧与底部状态栏 | 隐藏或展开设备浏览器与设备详情，查看运行状态 |

恢复工作区前请关闭原有会话。恢复后手动启动。历史数据、离线记录、录制任务和定时发送不随工作区保存。运行中的串口与 USB 监控可在原实例和通道重新就绪后重连，串口调试助手不会自动发送指令。

### 第三阶段功能

| 入口 | 使用方法 |
|---|---|
| 会话 → 触发 | 按方向、内容、长度、CRC 错误、间隔或丢帧设置条件，连续标记、停止会话、暂停回放或单次保存 JSONL 快照 |
| 串口调试 → 波形演示 | 在波形上滚轮缩放、拖动平移、放置 A/B 双游标。可切换独立量程或 FFT，频率换算需提供真实采样率 |
| 统一时间轴 | 合并保留中的原始报文，按会话、方向与触发标记筛选，双击查看字节 |
| 工作区 → 打开记录 / 离线回放 | 选择 JSONL 分卷，以 0.1× 到 10× 速度播放，支持单步、暂停和定位，不向设备下发数据 |
| 设备 → 驱动诊断 | 按注册状态与实际通道分组，搜索 COM、VID、PID 或名称，展开设备查看实例、驱动栈和建议 |

触发规则检查原始记录。单次快照包含命中记录及其前面最多 99 条记录。定位到历史位置不会重复执行触发动作。时间轴按记录时间合并，依赖各采集源的时钟一致性。详细行为和限制见 [使用说明](docs/Guide.txt)。

### 第四阶段 · 设备模拟、自动化与协议

1. 在“串口调试 → 虚拟设备 / 自动化测试”中运行内置的温度、连通性和 Modbus RTU 用例。内存模式无需硬件与驱动。使用[示例方案](Rust/examples/Lab/Temperature.suite.json)可运行两轮共 6 步，执行报告可导出 JSON、CSV 或 HTML。
2. 在已连接的串口调试助手中点“模拟 / 测试”。使用一对虚拟串口时，在一端的“设备应答”中开启自动应答，再到另一端执行测试。发送会写入选中的真实端口，连接前确认对端能安全接收这些指令。不要在两端同时开启回显。
3. 在“指令与测试”中添加指令、分组，或导入 [Excel](Rust/examples/Lab/Commands.xlsx) 和 [CSV](Rust/examples/Lab/Commands.csv)。测试可设置超时、重试、轮数和数值范围。文件发送按写入确认更新进度。关闭实验室窗口后任务继续，点“停止任务”或断开连接会取消。
4. 打开[协议示例](Rust/examples/Lab/Protocols.jsonl)，双击记录并选“协议解码”，依次试用 Modbus TCP、CAN、CAN、Protobuf 和 [C 结构体](Rust/examples/Lab/Sensor.h)。实时监控可在会话配置中加入“协议解码”视图，结合分帧使用。

在安装目录下用 PowerShell 运行离线方案。参数路径带空格时请在参数字符串内为路径加双引号。命令行仅使用内存模拟器，采用虚拟时钟，不连接端口。报告文件必须是新文件，支持 .json、.html 和 .csv。退出码 0 表示全部通过，1 表示断言失败或超时，2 表示参数、输入或输出错误。

~~~powershell
$process = Start-Process -FilePath .\TraceDesk.exe -ArgumentList '--run-suite .\Temperature.suite.json .\report.html' -Wait -PassThru
$process.ExitCode
~~~

协议范围与参考资料

- [Modbus TCP](https://www.modbus.org/file/secure/messagingimplementationguide.pdf) 支持 MBAP 与常用读写功能、异常码、同一记录内连续的 ADU。可选从完整以太网帧中提取未分片的 TCP 负载。跨段重组和带扩展首部的 IPv6 暂不支持。
- CAN 解析已有记录中的小端 [SocketCAN](https://docs.kernel.org/networking/can.html) 结构、SLCAN 文本及 ID#数据、ID##标志数据。连接 CAN 总线仍需适配器。
- [Protobuf](https://protobuf.dev/programming-guides/encoding/) 按字段编号和线格式解读 varint、fixed32、fixed64、LEN，展示可能的数值或文本，不依赖 .proto。没有模式时无法确定业务字段名、嵌套层次或类型。旧式 group 字段会提示不支持。
- C 声明按单层 struct 解析，支持 int8_t 至 uint64_t 的固定宽度整数、float、double、char、定长数组、大小端和紧凑或自然对齐。不会执行 C 代码。指针、位域及嵌套结构不在支持范围。

### 报文分析示例

1. 从“工作区”打开演示数据，在原始数据视图切换分栏或合并。勾选 Δt 查看相邻可见报文的时间差。
2. 点“分帧 / 过滤”，选择分隔符并输入 0D 0A。还可按固定长度、帧头帧尾、时间间隔、长度字段或 Modbus RTU 重组。RX 和 TX 分开组帧，已保留的原始数据可随时切回。
3. 设置长度范围、时间范围、偏移字段或 CRC 校验条件。手动导出使用当前显示条件，后台录制仍保存通过采集筛选的原始记录。
4. 双击报文，在数据检查器里点选某个字节，选择 1、2、4 或 8 字节查看大小端整数、二进制及适用的浮点数。选择“设为参考”后再打开另一条报文，橙色表示差异。

组帧仅能使用已有记录的时间戳与载荷，无法恢复驱动未采集的数据。RTU 模式使用 CRC 识别边界，可能误判。排查坏帧请对照原始记录。程序不会将捕获内容上传到本仓库。

## 从哪里开始

| 任务 | 操作 | 需要的组件 |
|---|---|---|
| 先看界面与报文 | 打开演示数据，尝试筛选、查看字节、导出 | 上位机 |
| 主动收发数据 | 在“串口调试”中选择空闲端口，连接后配置协议和波形 | 上位机及设备原有串口驱动 |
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
