# SZU Network Guardian 2.0

[English](README.md) · [旧版 Python 使用说明](README_v1_zh.md) · [Linux 服务部署](packaging/linux/README.md)

深圳大学校园网守护工具。当前版本 **2.0.0-alpha.1** 优先提供 Windows x64 预览，教学区实测和连续运行验收待完成。宿舍区、Linux 和 macOS 处于实验阶段。

![概览页，使用模拟数据](assets/guardian-v2.png)

## 开始使用

1. Windows 用户运行安装包，或完整解压便携版后打开 `szu-net-desktop.exe`。便携版的桌面程序、后台进程、命令行和 WebView2 加载器需要放在同一个目录中。
2. 首次打开默认暂停。选择网络区域，输入本人账号，或从设置页导入可信的旧版 `.env`。导入会把密码保存到系统凭据库、暂停守护、重置宿舍区明文授权，旧文件保留用于回退。
3. 在「网络诊断」中检查连接。诊断本身不会提交账号。保存成功只表示设置已写入，实际认证后还需要通过外网复检。
4. 停止旧版守护后，点击「恢复」。需要下次自动运行时，在设置中分别开启开机启动、隐藏窗口和自动守护。

支持托盘的桌面关闭窗口后会继续运行。可在托盘选择仅退出界面，或同时退出后台。回退时先关闭新版自启并退出守护，再启动原 Python 版本。卸载前请完整退出。

## 安全与诊断

- 默认密码仅在本次守护进程内存中使用。开启保存后使用 Windows 凭据管理器、macOS 钥匙串或 Linux Secret Service。Linux 无头设备可使用 systemd 加密凭据。
- 宿舍区旧接口使用明文 HTTP，密码可能被截获。仅在可信宿舍网络上确认风险并授权。更换网络后需要重新确认，可随时在设置页撤销。
- 正常使用 MIUI 连通性探测，异常时再检查 Microsoft 探测页。DNS 失败、单点超时、陌生重定向均不会直接触发认证。无法识别的认证页、虚拟网卡或网关信息缺失时可能需要手动登录。
- 统计按本机时区分日。在线率衡量已观测时段的互联网连通性，排除暂停、休眠和其他未知时段。仅凭外网正常无法确认当前属于校园网。
- 配置和 SQLite 记录保存在系统配置目录的 `szu-net` 子目录。Windows 路径为 `%APPDATA%\szu-net`。活动记录保留 7 天，统计样本保留 90 天。分享问题请使用「导出脱敏报告」，完整 JSON 状态包含本机账号及网络标识。

## 常用命令

| 命令 | 用途 |
| --- | --- |
| `szu-net setup --zone teaching --remember` | 交互输入账号密码并保存 |
| `szu-net doctor` | 运行诊断 |
| `szu-net start` | 启动守护 |
| `szu-net status --json` | 查询后台状态 |
| `szu-net pause` / `resume` | 临时暂停或恢复 |
| `szu-net stop` | 持久停止，下次启动仍有效 |
| `szu-net shutdown` | 退出后台进程 |
| `szu-net stats --days 7` | 最近七个自然日统计 |
| `szu-net logs --limit 20` | 最近二十条活动 |

Windows PowerShell 在程序目录下使用 `.\szu-net.exe`。其余命令、构建步骤和退出码见 [English README](README.md)。
