# TraceDesk 0.1.0 物理机安装、验收与回退

## 1. 选择测试范围

日常办公机建议只测上位机。双击 TraceDesk.exe，核对来源后允许 UAC 提权，直接测试设备树、演示、已有串口直连、波形和协议解析。无需安装测试证书、监控驱动、Rust 或 WDK。使用串口调试助手会独占 COM 口，打开串口或切换 DTR / RTS 可能令开发板复位。请使用空闲的实验设备。要用安装器创建快捷方式，手动取消所有驱动和测试证书选项，只选上位机及快捷方式。

以下内核测试仅建议在可重装、有本地控制台的专用测试机执行。建议 Windows 10 2004（内部版本 19041）及以上或 Windows 11 x64。测试驱动未经微软生产签名，可能蓝屏、导致设备不可用或启动异常。测试签名模式影响整台机器，导入根证书和受信任发布者也扩大系统信任范围。公司管理的电脑、生产环境和唯一工作电脑建议继续使用虚拟机。

## 2. 准备和核验

1. 将本目录复制到测试机本地，例如 C:\TraceDeskTest，勿从网络盘运行安装器。退出调试软件，拔下非必要 USB 设备。准备可离线恢复的完整系统映像和恢复介质，先确认能进入恢复环境。核实 BitLocker 恢复密钥可在另一台设备上取到，勿把密钥发给他人。
2. 打开管理员 PowerShell，逐行运行。记录原来的启动、加密、安全启动、证书及驱动状态，便于回退。安全启动检查在传统 BIOS 上可能不受支持。

~~~powershell
Set-Location C:\TraceDeskTest
Get-CimInstance Win32_OperatingSystem | Select-Object Caption,BuildNumber,OSArchitecture
Confirm-SecureBootUEFI
manage-bde.exe -status C:
bcdedit.exe /enum '{current}'
pnputil.exe /enum-drivers | Out-File .\drivers-before.txt
$thumb = 'E4CC0E01EE7C60C74B8712D3E8F23C1252998534'
Test-Path "Cert:\LocalMachine\Root\$thumb"
Test-Path "Cert:\LocalMachine\TrustedPublisher\$thumb"
$setup = '.\TraceDesk-Setup-0.1.0-Lab.exe'
(Get-FileHash $setup -Algorithm SHA256).Hash
(Get-AuthenticodeSignature $setup).SignerCertificate.Thumbprint
~~~

仅本指南配套基线安装器 SHA256 为 464C3561CD8C6076AC9553FD067BC07F724003F6BCD3B93C707481929D32C3E3。签名者应与上面的指纹相同。未导入时系统可能显示不受信任。文件或指纹不符请停止，先核对来源。只需安装器中的公钥证书，勿复制私钥或 PFX。

## 3. 专用测试机启用测试签名

已启用时跳过。管理员终端执行下列命令，成功后手动重启。

~~~powershell
bcdedit.exe /set testsigning on
~~~

如果提示受 Secure Boot 策略保护，建议改用虚拟机。只有明确允许更改安全策略的专用测试机才考虑由设备管理员按机型说明在 UEFI 临时关闭安全启动，确认恢复密钥和加密保护方案后再操作。不要清空 TPM、删除安全启动密钥、关闭内存完整性或使用 nointegritychecks。无法满足要求就停止驱动测试。重启后再次运行 bcdedit.exe /enum '{current}'，确认 testsigning 为 Yes。安装证书本身无法代替这一步。

## 4. 分组件安装，每次只增加一个驱动

1. 右键 TraceDesk-Setup-0.1.0-Lab.exe，以管理员身份运行。首次勾选上位机、桌面快捷方式、测试证书和虚拟串口，取消串口监控与 USB 监控。原证书已受信任则跳过导入。核对证书指纹再确认，安装后重启。
2. 在管理员 PowerShell 运行 sc.exe query TracePair，预期为 RUNNING。打开上位机，创建两对空闲虚拟串口，例如 COM11 ↔ COM12 和 COM13 ↔ COM14。关闭占用这些端口及监控通道的会话。执行脚本，脚本核对虚拟映射后才会发送测试字节。若脚本受策略限制，请用下面的手动测试，不必降低全局脚本执行策略。

~~~powershell
.\Test-TracePair.ps1 -Ports 11,12,13,14
~~~

重启后先不要启动 TraceDesk，在管理员 PowerShell 进入同一目录验证自动恢复。

~~~powershell
.\Test-TracePair.ps1 -Ports 11,12,13,14 -CheckOnly
~~~

手动测试可开两个串口调试助手，分别连接 COM11 和 COM12，双击 COM11 另开串口监控。COM11 发送 HEX 01 02 03 04，核对 COM12 收到相同字节及 COM11 监控显示 TX。反向发送并核对 RX。虚拟串口仅需 TracePair。

3. 实体串口监控。连接 MicroLink，确认设备管理器中 COM 口工作正常、没有黄色感叹号。复用安装器，只选串口监控 TraceSerial。安装后按提示重启或重插。分别核对 VID_0D28、PID_0202 的 MI_02 和 MI_04，物理机的 COM 编号可能与虚拟机不同。双击设备启动串口监控，再用串口助手驱动已知可回环或应答的测试设备。只发不回时先确认外设本身会应答。
4. USB 监控最后安装。TraceUSB 同时匹配 MicroLink MI_00 和通用 USB\MS_COMP_WINUSB 兼容 ID，可能影响多台 WinUSB 设备。先断开其他非必要设备，确认目标接口的原 WinUSB 驱动正常。仅选 USB 监控，安装后按提示重启或重插。选择对应的 MI_00 通道开始监控。用已验证的 CMSIS-DAP 调试工具读取探针版本。若使用之前的 ProbeInfo.exe（需另备），预期 TX 00 04，RX 以 00 开始，具体版本取决于固件。
5. 只要已有对应驱动，后续开发版直接运行即可，无需再次装驱动。两版共用端口和通道，请先退出另一版。

## 5. 排查

~~~powershell
sc.exe query TracePair
sc.exe query TraceSerial
sc.exe query TraceUSB
Get-PnpDevice -PresentOnly | Where-Object InstanceId -like 'USB\VID_0D28&PID_0202*' | Format-Table Status,FriendlyName,InstanceId -AutoSize
pnputil.exe /enum-drivers
~~~

PowerShell 请用 sc.exe。过滤驱动按需启动，目标未连接时服务可能未注册或停止。驱动包已入库、服务注册、挂载到指定设备、通道可用要分别核对。259 可能表示没有匹配设备，或已有优先级更高或更新的驱动。检查接口 ID、设备详情、驱动栈和监控通道，查看 C:\Windows\INF\setupapi.dev.log 及事件查看器中 Microsoft / Windows / CodeIntegrity / Operational。遇到代码 52 或安全策略拦截先停止安装。拒绝访问时确认管理员权限及通道未被其他进程占用。

## 6. 回退

1. 关闭所有会话，移除测试创建的虚拟串口对，退出程序，断开受测设备。保留安装前的驱动清单。在管理员终端执行 pnputil.exe /enum-drivers，将原始名称、供应商 TraceDesk Lab、版本与安装前清单逐项核对，记下本次新增的发布名称 oem数字.inf。
2. 按 TraceUSB、TraceSerial、TracePair 的顺序逐项卸载本次新增包。将下例 oemNN.inf 替换为实际发布名称。绝不可照搬其他电脑的编号，不要加 /force，不要删除系统自带的 WinUSB 或 usbser。

~~~powershell
pnputil.exe /delete-driver oemNN.inf /uninstall
~~~

3. 按提示重启。确认原设备正常，驱动包及开机启动依赖已解除。若卸载失败，先保留原测试环境排查，必要时恢复系统映像。不要直接删除 SYS 或服务注册表项。
4. 仅当本次新导入且没有其他程序依赖时，使用 certlm.msc 在“受信任的发布者”和“受信任的根证书颁发机构”中按上述指纹逐项删除本次新增证书。不要删除个人证书库的签名密钥。
5. 仅当测试前未启用测试签名时，执行下面的命令并重启。若临时更改过固件或加密保护，按原计划恢复 Secure Boot 和 BitLocker 保护并重新核验。保留恢复密钥直至确认正常启动。

~~~powershell
bcdedit.exe /set testsigning off
~~~

6. 如不保留上位机，备份个人记录后清理本次安装的 C:\Program Files\TraceDesk 及公用桌面的 TraceDesk 快捷方式。测试期间若无法启动，请先使用 Windows 恢复环境和之前制作的系统映像恢复。

## 微软参考资料

- [测试签名启动选项与安全启动](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/the-testsigning-boot-configuration-option)
- [PnPUtil 驱动管理命令](https://learn.microsoft.com/en-us/windows-hardware/drivers/devtest/pnputil-command-syntax)
- [PnPUtil 返回码](https://learn.microsoft.com/en-us/windows-hardware/drivers/devtest/pnputil-return-values)
